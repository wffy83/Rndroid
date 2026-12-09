// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! KeyguardUpdateMonitor's provisioning, SIM and clock callbacks.
mod security;
pub(crate) use security::KeyguardUpdateMonitor;
use crate::{concurrency::executor_impl::{ExecutorImpl, Runnable}, keyguard_view_mediator::KeyguardViewMediator};
use crate::settings::{user_tracker::UserTracker, user_tracker_impl::{Callback as UserCallback, UserTrackerImpl}};
use native_application_abi::SourceBinding;
use native_context_sdk::{ContentObserverChange, ContentResolver, ContentUri, Context, Error, NativeContentObserverTransport};
use native_count_down_latch_client::CountDownLatch;
use native_handler_runtime::{CallbackFailure, Handler, ObjectToken};
use native_subscription_listener_sdk::OnSubscriptionsChangedListener;
use std::sync::{Arc, Mutex, PoisonError, Weak, atomic::{AtomicBool, Ordering}};

/// The foreground user and the particular period during which that user can authenticate.
/// An asynchronous completion from before A → B → A still carries the old session.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct UserSession {
    pub(crate) user: i32,
    generation: ObjectToken,
}

struct UserSelection {
    session: UserSession,
    wm_switching: bool,
    tracker_switching_to: Option<i32>,
}

impl UserSelection {
    fn new(user: i32) -> Self {
        Self { session: UserSession { user, generation: ObjectToken::new() },
            wm_switching: false, tracker_switching_to: None }
    }

    fn select_for_authentication(&self, active: i32) -> Option<UserSession> {
        (self.session.user == active && !self.wm_switching
            && self.tracker_switching_to.is_none()).then_some(self.session)
    }

    fn set_current_user(&mut self, user: i32) {
        if self.session.user != user {
            self.session = UserSession { user, generation: ObjectToken::new() };
        }
    }

    fn set_window_manager_switching(&mut self, switching: bool) -> Option<UserSession> {
        if self.wm_switching == switching { return None; }
        self.wm_switching = switching;
        if switching && self.tracker_switching_to.is_none() {
            self.session.generation = ObjectToken::new();
        }
        self.select_for_authentication(self.session.user)
    }

    fn start_tracker_switch(&mut self, incoming: i32) -> UserSession {
        if self.tracker_switching_to != Some(incoming) || self.session.user != incoming {
            self.session = UserSession { user: incoming, generation: ObjectToken::new() };
            self.tracker_switching_to = Some(incoming);
        }
        self.session
    }

    fn complete_tracker_switch(&mut self, expected: UserSession) -> Option<UserSession> {
        if self.tracker_switching_to != Some(expected.user) || self.session != expected { return None; }
        self.tracker_switching_to = None;
        self.select_for_authentication(expected.user)
    }
}

pub(crate) struct KeyguardUsers {
    tracker: Arc<UserTrackerImpl>,
    main: Arc<ExecutorImpl>,
    state: Mutex<UserSelection>,
    mediator: Mutex<Weak<KeyguardViewMediator>>,
    callback: Arc<dyn UserCallback>,
}

impl KeyguardUsers {
    pub(crate) fn new(tracker: Arc<UserTrackerImpl>, main: Arc<ExecutorImpl>)
        -> Result<Arc<Self>, CallbackFailure> {
        let user = tracker.user_id()?;
        Ok(Arc::new_cyclic(|same| Self {
            tracker, main,
            state: Mutex::new(UserSelection::new(user)),
            mediator: Mutex::new(Weak::new()), callback: Arc::new(UserChanges(same.clone())),
        }))
    }

    pub(crate) fn bind_mediator(&self, mediator: Weak<KeyguardViewMediator>) {
        let mut bound = self.mediator.lock().unwrap_or_else(PoisonError::into_inner);
        if bound.ptr_eq(&mediator) { return; }
        self.tracker.remove_callback(&self.callback);
        *bound = mediator;
        self.tracker.add_callback(&self.callback, self.main.clone());
    }

    pub(crate) fn selected(&self) -> UserSession {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).session
    }

    pub(crate) fn for_authentication(&self) -> Option<UserSession> {
        let active = self.tracker.user_id().ok()?;
        let choice = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        choice.select_for_authentication(active)
    }

    pub(crate) fn set_current_user(&self, user: i32) {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).set_current_user(user);
    }

    /// WindowManager notifies on Binder. Invalidate input immediately, before MAIN can run
    /// another credential result. UserTracker independently holds its part of the switch gate.
    pub(crate) fn on_window_manager_switching(&self, switching: bool) -> Option<UserSession> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
            .set_window_manager_switching(switching)
    }

    fn start_tracker_switch(&self, incoming: i32) -> Option<UserSession> {
        if self.tracker.user_id().ok()? != incoming { return None; }
        Some(self.state.lock().unwrap_or_else(PoisonError::into_inner).start_tracker_switch(incoming))
    }

    fn complete_tracker_switch(&self, expected: UserSession) -> Option<UserSession> {
        if self.tracker.user_id().ok()? != expected.user { return None; }
        self.state.lock().unwrap_or_else(PoisonError::into_inner).complete_tracker_switch(expected)
    }

    fn mediator(&self) -> Option<Arc<KeyguardViewMediator>> {
        self.mediator.lock().unwrap_or_else(PoisonError::into_inner).upgrade()
    }
}

impl Drop for KeyguardUsers {
    fn drop(&mut self) { self.tracker.remove_callback(&self.callback); }
}

// This latch entry belongs to the accepted MAIN message. It is also released if that
// message is retired or fails to queue, so UserController cannot wait on a dead callback.
struct UserChangeAcknowledgement(Arc<CountDownLatch>);
impl Drop for UserChangeAcknowledgement {
    fn drop(&mut self) { self.0.count_down(); }
}

struct UserChanges(Weak<KeyguardUsers>);
impl UserCallback for UserChanges {
    fn on_user_changing_with_latch(&self, incoming: i32, _context: &Context, latch: &Arc<CountDownLatch>)
        -> Result<(), CallbackFailure> {
        let acknowledgement = UserChangeAcknowledgement(latch.clone());
        let Some(users) = self.0.upgrade() else { return Ok(()); };
        let Some(session) = users.start_tracker_switch(incoming) else { return Ok(()); };
        let owner = self.0.clone();
        users.main.post_callback(Runnable::new(move || {
            let _acknowledgement = &acknowledgement;
            if let Some(users) = owner.upgrade().filter(|users| users.selected() == session) {
                if let Some(mediator) = users.mediator() { mediator.on_user_switching(session)?; }
            }
            Ok(())
        }), false)
    }

    fn on_user_changed(&self, incoming: i32, _: &Context) -> Result<(), CallbackFailure> {
        let Some(users) = self.0.upgrade() else { return Ok(()); };
        let expected = users.selected();
        if expected.user != incoming { return Ok(()); }
        let owner = self.0.clone();
        users.main.post_callback(Runnable::new(move || {
            if let Some(users) = owner.upgrade() {
                if let Some(session) = users.complete_tracker_switch(expected) {
                    if let Some(mediator) = users.mediator() { mediator.on_user_switch_complete(session)?; }
                }
            }
            Ok(())
        }), false)
    }
}

#[cfg(test)]
mod user_switch_tests {
    use super::UserSelection;

    #[test]
    fn authentication_waits_for_both_switch_sources() {
        let mut selection = UserSelection::new(0);
        selection.set_window_manager_switching(true);
        selection.set_current_user(10);
        let incoming = selection.start_tracker_switch(10);
        assert!(selection.complete_tracker_switch(incoming).is_none());
        assert!(selection.select_for_authentication(10).is_none());
        assert!(selection.set_window_manager_switching(false) == Some(incoming));

        let incoming = selection.start_tracker_switch(20);
        selection.set_window_manager_switching(true);
        assert!(selection.session == incoming);
        assert!(selection.set_window_manager_switching(false).is_none());
        assert!(selection.complete_tracker_switch(incoming) == Some(incoming));
    }

    #[test]
    fn returning_to_the_same_user_rejects_old_completion_and_authentication() {
        let mut selection = UserSelection::new(10);
        let before_switch = selection.select_for_authentication(10).unwrap();
        let first_switch = selection.start_tracker_switch(20);
        assert!(selection.complete_tracker_switch(first_switch).is_some());
        let second_switch = selection.start_tracker_switch(10);

        assert!(selection.complete_tracker_switch(before_switch).is_none());
        assert!(selection.select_for_authentication(10).is_none());
        assert!(selection.complete_tracker_switch(second_switch) == Some(second_switch));
        assert!(selection.select_for_authentication(10) != Some(before_switch));
        assert!(selection.select_for_authentication(20).is_none());
    }
}

const DEVICE_PROVISIONED: &str = "device_provisioned";

pub(crate) struct Provisioning {
    resolver: ContentResolver,
    main: Arc<ExecutorImpl>,
    provisioned: AtomicBool,
    observer: Mutex<Option<Arc<NativeContentObserverTransport>>>,
    mediator: Mutex<Weak<KeyguardViewMediator>>,
}
impl Provisioning {
    pub(crate) fn new(resolver: ContentResolver, handler: Handler, source: SourceBinding)
        -> Result<Arc<Self>, CallbackFailure> {
        let provisioned = read_device_provisioned(&resolver)?;
        let executor = ExecutorImpl::from_handler(handler.clone(), source.clone());
        let monitor = Arc::new(Self {
            resolver, main: executor, provisioned: AtomicBool::new(provisioned),
            observer: Mutex::new(None), mediator: Mutex::new(Weak::new()),
        });
        if !provisioned {
            monitor.watch(handler, source)?;
        }
        Ok(monitor)
    }

    pub(crate) fn is_device_provisioned(&self) -> bool {
        self.provisioned.load(Ordering::Acquire)
    }

    pub(crate) fn register_mediator(&self, mediator: Weak<KeyguardViewMediator>) {
        *self.mediator.lock().unwrap_or_else(PoisonError::into_inner) = mediator;
    }

    fn watch(self: &Arc<Self>, handler: Handler, source: SourceBinding) -> Result<(), CallbackFailure> {
        let weak = Arc::downgrade(self);
        let callback_source = source.clone();
        let acquire = Arc::new(move || {
            let root = callback_source.rooted_shared().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let monitor = weak.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let dispatch: Arc<dyn Fn(ContentObserverChange) -> Result<(), CallbackFailure> + Send + Sync> =
                Arc::new(move |_| {
                    let _root = &root;
                    monitor.observe_change()
                });
            Ok(dispatch)
        });
        let observer = NativeContentObserverTransport::new_fallible_handler_rooted(
            handler, acquire, source.reference()).map_err(Error::into_callback_failure)?;
        let uri = ContentUri::from_uri(&native_settings_app_sdk::global_uri_for(DEVICE_PROVISIONED))
            .map_err(Error::into_callback_failure)?;
        self.resolver.register_content_observer(&uri, false, observer.clone())
            .map_err(Error::into_callback_failure)?;
        *self.observer.lock().unwrap_or_else(PoisonError::into_inner) = Some(observer);
        // Re-read after registration to cover a change between construction and watch.
        let result = self.observe_change();
        if result.is_err() {
            if let Err(cleanup) = self.unregister_observer() {
                native_log_output::warning(native_log_output::MAIN, "KeyguardUpdateMonitor",
                    &format!("Failed to remove device provisioned observer: {cleanup}"));
            }
        }
        result
    }

    fn observe_change(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let active = self.observer.lock().unwrap_or_else(PoisonError::into_inner).is_some();
        if !active {
            return Ok(());
        }
        let current = read_device_provisioned(&self.resolver)?;
        self.provisioned.store(current, Ordering::Release);
        if current {
            let monitor = self.clone();
            self.main.post_callback(Runnable::new(move || monitor.handle_provisioned()), false)?;
        }
        Ok(())
    }

    fn handle_provisioned(&self) -> Result<(), CallbackFailure> {
        let mediator = self.mediator.lock().unwrap_or_else(PoisonError::into_inner).upgrade();
        if let Some(mediator) = mediator {
            mediator.on_device_provisioned()?;
        }
        self.unregister_observer()
    }

    fn unregister_observer(&self) -> Result<(), CallbackFailure> {
        let observer = self.observer.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some(observer) = observer {
            self.resolver.unregister_content_observer(&observer).map_err(Error::into_callback_failure)?;
            let retired = self.observer.lock().unwrap_or_else(PoisonError::into_inner).take();
            drop(retired);
        }
        Ok(())
    }
}

fn read_device_provisioned(resolver: &ContentResolver) -> Result<bool, CallbackFailure> {
    native_settings_app_sdk::global_int(&resolver.resolver_client(), DEVICE_PROVISIONED, 0)
        .map(|value| value != 0)
}

pub(crate) const SIM_UNKNOWN: i32 = 0;
pub(crate) const SIM_ABSENT: i32 = 1;
pub(crate) const SIM_PIN_REQUIRED: i32 = 2;
pub(crate) const SIM_PUK_REQUIRED: i32 = 3;
pub(crate) const SIM_READY: i32 = 5;
pub(crate) const SIM_NOT_READY: i32 = 6;
pub(crate) const SIM_PERM_DISABLED: i32 = 7;
const SIM_STATE_CHANGED: &str = "android.intent.action.SIM_STATE_CHANGED";

/// SIM information in KeyguardUpdateMonitor, shared by the Mediator and security screen choice.
/// Snapshot publication runs on MAIN. Binder callbacks can read the same completed state.
pub(crate) struct SimState {
    context: native_application_client::InwardApplicationContext,
    handler: Handler,
    broadcasts: Arc<crate::broadcast_dispatcher::BroadcastDispatcher>,
    slots: Mutex<Vec<SubscriptionState>>,
    mediator: Mutex<Weak<KeyguardViewMediator>>,
    registration: Mutex<Option<SimRegistration>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SubscriptionState {
    id: i32,
    slot: i32,
    state: i32,
}

struct SimRegistration {
    broadcast: Arc<crate::broadcast_dispatcher::Registration>,
    subscription: OnSubscriptionsChangedListener,
}

impl SimState {
    pub(crate) fn new(context: native_application_client::InwardApplicationContext, handler: Handler,
        broadcasts: Arc<crate::broadcast_dispatcher::BroadcastDispatcher>) -> Result<Arc<Self>, CallbackFailure> {
        let monitor = Arc::new(Self {
            context, handler, broadcasts, slots: Mutex::new(Vec::new()),
            mediator: Mutex::new(Weak::new()), registration: Mutex::new(None),
        });
        monitor.refresh(false)?;
        Ok(monitor)
    }

    pub(crate) fn is_pin_secure(&self) -> bool {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner).iter().any(|sim| {
            matches!(sim.state, SIM_PIN_REQUIRED | SIM_PUK_REQUIRED | SIM_PERM_DISABLED)
        })
    }

    pub(crate) fn next_subscription(&self, state: i32) -> i32 {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner).iter()
            .filter(|sim| sim.state == state)
            .min_by_key(|sim| sim.slot).map_or(-1, |sim| sim.id)
    }

    pub(crate) fn bind_mediator(self: &Arc<Self>, mediator: Weak<KeyguardViewMediator>)
        -> Result<(), CallbackFailure> {
        if self.registration.lock().unwrap_or_else(PoisonError::into_inner).is_some() { return Ok(()); }
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let manager = context.subscription_manager().map_err(Error::into_callback_failure)?;
        let weak = Arc::downgrade(self);
        let subscription = OnSubscriptionsChangedListener::new(move || {
            weak.upgrade().map_or(Ok(()), |monitor| monitor.refresh_if_registered())
        })?;
        manager.add_on_subscriptions_changed_listener_with_handler_post(&self.handler, &subscription)
            .map_err(Error::into_callback_failure)?;

        let main = ExecutorImpl::from_handler(self.handler.clone(), self.context.source_binding().clone());
        let weak = Arc::downgrade(self);
        let broadcast = self.broadcasts.register(&[SIM_STATE_CHANGED], true, main, Arc::new(move |_| {
            // This protected broadcast is sent after Telephony updates the slot.
            // The security decision reads that same slot/active-subscription state.
            weak.upgrade().map_or(Ok(()), |monitor| monitor.refresh_if_registered())
        }));
        let broadcast = match broadcast {
            Ok(registration) => registration,
            Err(failure) => {
                if let Err(cleanup) = manager.remove_on_subscriptions_changed_listener(Some(&subscription)) {
                    native_log_output::warning(native_log_output::MAIN, "KeyguardUpdateMonitor",
                        &format!("Failed to remove SIM subscription listener: {cleanup}"));
                }
                return Err(failure);
            }
        };
        self.mediator.lock().unwrap_or_else(PoisonError::into_inner).clone_from(&mediator);
        self.registration.lock().unwrap_or_else(PoisonError::into_inner)
            .replace(SimRegistration { broadcast, subscription });
        if let Err(failure) = self.refresh(true) {
            self.retire();
            return Err(failure);
        }
        Ok(())
    }

    fn refresh_if_registered(&self) -> Result<(), CallbackFailure> {
        if self.registration.lock().unwrap_or_else(PoisonError::into_inner).is_none() { return Ok(()); }
        self.refresh(false)
    }

    fn refresh(&self, notify_initial: bool) -> Result<(), CallbackFailure> {
        let source = self.context.rooted()?;
        let context = Context::from_borrowed(source.as_abi());
        let manager = context.subscription_manager().map_err(Error::into_callback_failure)?;
        let active = manager.complete_active_subscription_slots().map_err(Error::into_callback_failure)?;
        let phone = context.telephony_manager().map_err(Error::into_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let read_state = |slot| phone.sim_state_for_slot(slot).map_err(Error::into_callback_failure);
        let mut updated = Vec::with_capacity(active.len());
        for entry in active {
            let (id, slot) = entry.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            updated.push(SubscriptionState { id, slot, state: read_state(slot)? });
        }
        let previous = self.slots.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mediator = self.mediator.lock().unwrap_or_else(PoisonError::into_inner).upgrade();
        let mut changes = Vec::new();
        if mediator.is_some() {
            for sim in &updated {
                let old = previous.iter().find(|old| old.slot == sim.slot);
                if notify_initial || old != Some(sim) {
                    changes.push((sim.slot, old.map_or(SIM_UNKNOWN, |old| old.state), sim.state));
                }
            }
            for old in previous.iter().filter(|old| !updated.iter().any(|sim| sim.slot == old.slot)) {
                changes.push((old.slot, old.state, read_state(old.slot)?));
            }
        }
        *self.slots.lock().unwrap_or_else(PoisonError::into_inner) = updated;
        if let Some(mediator) = mediator {
            for (slot, old, state) in changes {
                mediator.on_sim_state_changed(slot, old, state)?;
            }
        }
        Ok(())
    }

    fn retire(&self) {
        let registration = self.registration.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(registration) = registration {
            let receiver = self.broadcasts.unregister(registration.broadcast);
            let listener = (|| {
                let source = self.context.rooted()?;
                let context = Context::from_borrowed(source.as_abi());
                context.subscription_manager().map_err(Error::into_callback_failure)?
                    .remove_on_subscriptions_changed_listener(Some(&registration.subscription))
                    .map_err(Error::into_callback_failure)
            })();
            if let Err(failure) = receiver.and(listener) {
                native_log_output::warning(native_log_output::MAIN, "KeyguardUpdateMonitor",
                    &format!("Failed to retire SIM state callbacks: {failure}"));
            }
        }
    }
}

impl Drop for SimState {
    fn drop(&mut self) { self.retire(); }
}

// Clock events are part of the original KeyguardUpdateMonitor broadcast and
// MAIN message path. Only the state read by the lock screen clock lives here.
pub(crate) trait ClockCallback: Send + Sync {
    fn on_time_changed(&self) -> Result<(), CallbackFailure>;
    fn on_time_zone_changed(&self);
}

const TIME_TICK: &str = "android.intent.action.TIME_TICK";
const TIME_SET: &str = "android.intent.action.TIME_SET";
const TIME_ZONE_CHANGED: &str = "android.intent.action.TIMEZONE_CHANGED";

pub(crate) struct ClockEvents {
    context: native_application_client::InwardApplicationContext,
    main: Arc<ExecutorImpl>,
    callbacks: parking_lot::ReentrantMutex<std::cell::RefCell<Vec<Weak<dyn ClockCallback>>>>,
}

impl ClockEvents {
    pub(crate) fn new(
        context: native_application_client::InwardApplicationContext, handler: Handler,
        broadcasts: &Arc<crate::broadcast_dispatcher::BroadcastDispatcher>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let main = ExecutorImpl::from_handler(handler.clone(), context.source_binding().clone());
        let monitor = Arc::new(Self {
            context,
            main: main.clone(),
            callbacks: parking_lot::ReentrantMutex::new(std::cell::RefCell::new(Vec::new())),
        });
        let weak = Arc::downgrade(&monitor);
        broadcasts.register(&[TIME_TICK, TIME_SET, TIME_ZONE_CHANGED], false, main, Arc::new(move |intent| {
            let Some(clock) = weak.upgrade() else { return Ok(()); };
            let zone = match intent.action.as_deref() {
                Some(TIME_TICK | TIME_SET) => false,
                Some(TIME_ZONE_CHANGED) => true,
                _ => return Ok(()),
            };
            clock.enqueue(zone)
        }))?;
        Ok(monitor)
    }

    /// The original monitor keeps callbacks weak and replays the time immediately.
    pub(crate) fn register_callback(&self, callback: &Arc<dyn ClockCallback>)
        -> Result<(), CallbackFailure> {
        let callbacks = self.callbacks.lock();
        let weak = Arc::downgrade(callback);
        {
            let mut callbacks = callbacks.borrow_mut();
            if callbacks.iter().any(|entry| entry.ptr_eq(&weak)) {
                native_log_output::warning_record(native_log_output::MAIN, "KeyguardUpdateMonitor",
                    "Object tried to add another callback");
                return Ok(());
            }
            callbacks.push(weak);
            callbacks.retain(|entry| entry.strong_count() != 0);
        }
        callback.on_time_changed()
    }

    pub(crate) fn remove_callback(&self, callback: &Arc<dyn ClockCallback>) {
        let weak = Arc::downgrade(callback);
        self.callbacks.lock().borrow_mut().retain(|entry| !entry.ptr_eq(&weak));
    }

    fn enqueue(self: &Arc<Self>, zone_changed: bool) -> Result<(), CallbackFailure> {
        let owner = self.clone();
        self.main.post_callback(Runnable::new(move || owner.dispatch(zone_changed)), false)
    }

    fn dispatch(&self, zone_changed: bool) -> Result<(), CallbackFailure> {
        // Keep the same Application through formatter and subscriber calls.
        let _live = self.context.rooted()?;
        let list = self.callbacks.lock();
        let mut index = 0;
        loop {
            let next = list.borrow().get(index).cloned();
            let Some(next) = next else { return Ok(()); };
            if let Some(callback) = next.upgrade() {
                if zone_changed { callback.on_time_zone_changed(); }
                callback.on_time_changed()?;
            }
            index += 1;
        }
    }
}
