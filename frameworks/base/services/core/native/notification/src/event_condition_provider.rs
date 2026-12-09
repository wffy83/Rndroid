// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/EventConditionProvider.java
// Copyright (C) 2015 The Android Open Source Project

//! Original EventConditionProvider: one background HandlerThread, per-user CalendarTrackers,
//! subscribed URI set, receiver, and reevaluation alarm. Calendar authority remains in Content.

#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::notification_manager_service::calendar_tracker::{CalendarTracker, Changed};
use crate::native_condition_providers::SystemProvider;
use binder::{ExceptionCode, Strong};
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, NativeRegisteredReceiver,
    NativeSystemActivityThread, ReceiverCallbackError, ReceiverRegistrationSpec};
use native_condition_provider_aidl::aidl::android::service::notification::IConditionProvider::IConditionProvider;
use native_framework::native_condition_provider_service::{ConditionProviderService, ProviderCallbacks};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextAlarmManager};
use native_framework::native_handler_runtime::{CallbackFailure, CallbackToken, HandlerError, HandlerThread,
    MessageOptions, TypedEventDispatcher, TypedHandler};
use native_framework::native_intent::{Intent, IntentFilter, Utf16ComponentName};
use native_framework::native_notification_condition::Condition;
use native_framework::native_uri::StringUri;
use parking_lot::ReentrantMutex;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc, Mutex, Weak};

const TAG: &str = "ConditionProviders.ECP";
const ACTION_EVALUATE: &str = "EventConditionProvider.EVALUATE";
const EXPORTED_UNAUDITED: u32 = 0x2;
const FLAG_RECEIVER_FOREGROUND: u32 = 0x1000_0000;
const CHANGE_DELAY_MILLIS: u64 = 2_000;

fn calendar_diag(message: impl FnOnce() -> String) {
    if native_framework::native_log_output::is_loggable("NativeCalendarDiag", 3) {
        let _ = native_framework::native_log_output::debug(
            native_framework::native_log_output::SYSTEM, "NativeCalendarDiag", &message());
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
fn failure(message: &str) -> CallbackFailure {
    CallbackFailure::new(binder::Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
        Some(message)))
}
fn parse_error(message: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
fn uri_hash(uri: &StringUri) -> i32 {
    uri.as_utf16().iter().fold(0_i32, |hash, unit|
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit)))
}
fn condition(id: Option<StringUri>, state: i32) -> Result<Condition, CallbackFailure> {
    let text: Vec<u16> = "...".to_utf16_vec();
    Condition::new(id, Some(text.clone()), Some(text.clone()), Some(text), 0, state, 2)
        .map_err(|message| CallbackFailure::new(binder::Status::new_exception_str(
            ExceptionCode::ILLEGAL_ARGUMENT, Some(&message))))
}

struct State {
    activity_thread: Arc<NativeSystemActivityThread>,
    context: Mutex<Option<NativeApplicationContext>>,
    base: Mutex<Option<Weak<ConditionProviderService>>>,
    worker_thread: Mutex<Option<HandlerThread>>,
    worker: Mutex<Option<TypedHandler<Work>>>,
    evaluate_token: CallbackToken,
    tracker_callback: Arc<Changed>,
    receiver_object: NativeBroadcastReceiverObject,
    profile_receiver_object: NativeBroadcastReceiverObject,
    receiver: Mutex<Option<NativeRegisteredReceiver>>,
    profile_receiver: Mutex<Option<NativeRegisteredReceiver>>,
    boot_complete: AtomicBool,
    #[allow(dead_code)] // Original dump state; no separate dump ingress is active yet.
    connected: AtomicBool,
    registered: Mutex<bool>,
    subscriptions_monitor: ReentrantMutex<()>,
    subscriptions: Mutex<Vec<StringUri>>,
    trackers: Mutex<Vec<(i32, Arc<CalendarTracker>)>>,
    next_alarm_time: Mutex<i64>,
}

enum Work { Evaluate }
struct Dispatch { owner: Weak<State> }
impl TypedEventDispatcher<Work> for Dispatch {
    fn dispatch(&self, event: Work) {
        self.try_dispatch(event).expect("EventConditionProvider worker callback failed");
    }
    fn try_dispatch(&self, _: Work) -> Result<(), CallbackFailure> {
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        let result = owner.evaluate_subscriptions_worker();
        calendar_diag(|| format!("phase=event.worker.return ecp_local={} result={}",
            Arc::as_ptr(&owner) as usize, if result.is_ok() { "ok" } else { "error" }));
        result
    }
}

struct EvaluateReceiver { owner: Weak<State>, profile: bool }
impl NativeBroadcastReceiver for EvaluateReceiver {
    fn on_receive(&mut self, _delivery: &BroadcastDelivery,
        _result: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        if self.profile { owner.reload_trackers().map_err(ReceiverCallbackError::Original) }
        else { owner.evaluate_subscriptions().map_err(ReceiverCallbackError::Original) }
    }
}

impl State {
    fn context(&self) -> Result<NativeApplicationContext, CallbackFailure> {
        lock(&self.context).clone().ok_or_else(|| failure("EventConditionProvider has no Context"))
    }
    fn base(&self) -> Result<Arc<ConditionProviderService>, CallbackFailure> {
        lock(&self.base).as_ref().and_then(Weak::upgrade)
            .ok_or_else(|| failure("EventConditionProvider base was released"))
    }
    fn worker(&self) -> Result<TypedHandler<Work>, CallbackFailure> {
        lock(&self.worker).clone().ok_or_else(|| failure("EventConditionProvider worker is not constructed"))
    }
    fn send_work(&self, delay: Option<u64>) -> Result<(), CallbackFailure> {
        let worker = self.worker()?;
        let options = MessageOptions { callback_token: Some(self.evaluate_token),
            ..MessageOptions::default() };
        let result = if let Some(delay) = delay {
            worker.send_delayed(Work::Evaluate, delay, options)
        } else { worker.send(Work::Evaluate, options) };
        calendar_diag(|| format!("phase=event.worker.post_return ecp_local={} delay_ms={} result={}",
            self as *const Self as usize, delay.unwrap_or(0), match &result {
                Ok(()) => "accepted", Err(HandlerError::QueueClosed) => "queue_closed", Err(_) => "error",
            }));
        match result {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn evaluate_subscriptions(&self) -> Result<(), CallbackFailure> {
        let worker = self.worker()?;
        let pending = worker.handler().has_callback(self.evaluate_token, None);
        calendar_diag(|| format!("phase=event.worker.post_decision ecp_local={} already_pending={pending}",
            self as *const Self as usize));
        if !pending {
            self.send_work(None)?;
        }
        Ok(())
    }
    fn tracker_changed(&self) -> Result<(), CallbackFailure> {
        let worker = self.worker()?;
        worker.handler().remove_callbacks(self.evaluate_token, None);
        self.send_work(Some(CHANGE_DELAY_MILLIS))
    }
    fn reload_trackers(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        // SparseArray.valueAt order is ascending user ID. Detach every old observer before
        // clearing its tracker; a live worker may still retain a completed query reference.
        let old = lock(&self.trackers).clone();
        calendar_diag(|| format!("phase=event.reload.enter ecp_local={} old_trackers={}",
            Arc::as_ptr(self) as usize, old.len()));
        for (_, tracker) in old { tracker.set_callback(None)?; }
        lock(&self.trackers).clear();
        let context = self.context()?;
        let users = context.user_manager().map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
            .ok_or_else(|| CallbackFailure::new(binder::Status::new_exception_str(
                ExceptionCode::NULL_POINTER, Some("EventConditionProvider UserManager is null"))))?;
        let profiles = users.user_profiles()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        calendar_diag(|| format!("phase=event.reload.profiles ecp_local={} profiles={}",
            Arc::as_ptr(self) as usize, profiles.len()));
        for user_id in profiles {
            let user_context = if user_id == 0 { Some(context.clone()) }
            else { context.create_package_context_as_user(&context.package_name(), 0, user_id)? };
            let Some(user_context) = user_context else {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("Unable to create context for user {user_id}"));
                continue;
            };
            let tracker = CalendarTracker::new(context.clone(), user_context);
            let mut trackers = lock(&self.trackers);
            let at = trackers.iter().position(|(existing, _)| *existing > user_id)
                .unwrap_or(trackers.len());
            trackers.insert(at, (user_id, tracker));
            calendar_diag(|| format!("phase=event.reload.tracker ecp_local={} tracker_local={} user={user_id} trackers={}",
                Arc::as_ptr(self) as usize, Arc::as_ptr(&trackers[at].1) as usize, trackers.len()));
        }
        let result = self.evaluate_subscriptions();
        calendar_diag(|| format!("phase=event.reload.return ecp_local={} result={}",
            Arc::as_ptr(self) as usize, if result.is_ok() { "ok" } else { "error" }));
        result
    }
    fn set_registered(&self, desired: bool,
        context: &NativeApplicationContext) -> Result<(), CallbackFailure> {
        let mut registered = lock(&self.registered);
        if *registered == desired { return Ok(()); }
        *registered = desired;
        drop(registered);
        if desired {
            let receiver = self.activity_thread.broadcast_receiver_in_context(
                context, &self.receiver_object, None).map_err(CallbackFailure::new)?;
            let mut filter = IntentFilter::default();
            for action in ["android.intent.action.TIME_SET", "android.intent.action.TIMEZONE_CHANGED",
                ACTION_EVALUATE] { filter.add_action(action); }
            let registration = receiver.register_filter(ReceiverRegistrationSpec { filter,
                package_name: context.package_name(), feature_id: None, receiver_id: None,
                required_permission: None, user_id: context.registration_user_id(),
                flags: EXPORTED_UNAUDITED });
            // LoadedApk retains the dispatcher before AMS accepts the registration.  Keep the
            // local handle even when the remote registration throws: a later unregister still
            // follows the original mRegistered=true path instead of becoming a no-op.
            *lock(&self.receiver) = Some(receiver);
            registration.map_err(CallbackFailure::new)?;
        } else if let Some(receiver) = lock(&self.receiver).take() {
            receiver.unregister_typed().map_err(CallbackFailure::new)?;
        }
        Ok(())
    }
    fn require_alarm(context: &NativeApplicationContext)
        -> Result<NativeContextAlarmManager, CallbackFailure> {
        context.alarm_manager().map_err(CallbackFailure::new)?.ok_or_else(||
            CallbackFailure::new(binder::Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("AlarmManager is null"))))
    }
    fn reschedule_alarm(&self, context: &NativeApplicationContext,
        now: i64, time: i64) -> Result<(), CallbackFailure> {
        *lock(&self.next_alarm_time) = time;
        let alarms = Self::require_alarm(context)?;
        let intent = Intent { action: Some(ACTION_EVALUATE.to_owned()),
            package_name: Some("android".to_owned()), flags: FLAG_RECEIVER_FOREGROUND,
            extra_time: Some(time), ..Intent::default() };
        let pending = native_framework::native_pending_intent_client::get_broadcast_notification_update_current(
            &context.for_application_attach(), 1, intent)?;
        let pending = pending.ok_or_else(|| CallbackFailure::new(
            binder::Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("cancel() called with a null PendingIntent"))))?;
        alarms.cancel_pending_intent(&pending).map_err(CallbackFailure::new)?;
        if time != 0 && time >= now {
            alarms.set_exact_rtc_wakeup(time, &pending).map_err(CallbackFailure::new)?;
        }
        Ok(())
    }
    fn evaluate_subscriptions_worker(&self) -> Result<(), CallbackFailure> {
        let boot_complete = self.boot_complete.load(Ordering::Relaxed);
        calendar_diag(|| format!("phase=event.worker.enter ecp_local={} boot_complete={boot_complete} branch={}",
            self as *const Self as usize, if boot_complete { "evaluate" } else { "not_booted" }));
        if !boot_complete { return Ok(()); }
        let now = native_system_time::current_time_millis();
        let context = self.context()?;
        let _monitor = self.subscriptions_monitor.lock();
        // The original reentrant mSubscriptions monitor spans the evaluation, but its Java
        // collection does not add a second, non-reentrant lock across Binder/Content calls.
        let subscriptions = lock(&self.subscriptions).clone();
        let trackers = lock(&self.trackers).clone();
        calendar_diag(|| format!("phase=event.worker.snapshot ecp_local={} subscriptions={} trackers={} query_branch={}",
            self as *const Self as usize, subscriptions.len(), trackers.len(),
            if subscriptions.is_empty() { "no_subscriptions" } else { "evaluate_events" }));
        for (_, tracker) in &trackers {
            tracker.set_callback(if subscriptions.is_empty() { None }
                else { Some(self.tracker_callback.clone()) })?;
        }
        self.set_registered(!subscriptions.is_empty(), &context)?;
        let mut next = 0;
        let mut conditions = Vec::new();
        for id in subscriptions.iter() {
            let Some(event) = native_framework::native_zen_mode_config::condition_ids::event(Some(id))
                .map_err(parse_error)? else {
                calendar_diag(|| format!("phase=event.worker.skip ecp_local={} reason=invalid_event",
                    self as *const Self as usize));
                conditions.push(condition(Some(id.clone()), 0)?);
                continue;
            };
            let result = if event.calendar_name.is_none() {
                let mut joined: Option<crate::notification_manager_service::calendar_tracker::CheckEventResult> = None;
                for (_, tracker) in &trackers {
                    let value = tracker.check_event(&event, now)?;
                    if let Some(joined) = joined.as_mut() {
                        joined.in_event |= value.in_event;
                        joined.recheck_at = joined.recheck_at.min(value.recheck_at);
                    } else { joined = Some(value); }
                }
                // UserManager.getUserProfiles normally includes the current user. Its empty
                // result leaves the original later dereference failure, not a fake false.
                joined.ok_or_else(|| CallbackFailure::new(binder::Status::new_exception_str(
                    ExceptionCode::NULL_POINTER, Some("EventConditionProvider has no calendar tracker"))))?
            } else {
                let user_id = if event.user_id == -10_000 {
                    native_framework::native_activity_manager_framework_client::current_user_id()
                        .map_err(CallbackFailure::new)?
                } else { event.user_id };
                let Some((_, tracker)) = trackers.iter().find(|(id, _)| *id == user_id) else {
                    calendar_diag(|| format!("phase=event.worker.skip ecp_local={} reason=missing_tracker user={user_id}",
                        self as *const Self as usize));
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                        &format!("No calendar tracker found for user {user_id}"));
                    conditions.push(condition(Some(id.clone()), 0)?);
                    continue;
                };
                tracker.check_event(&event, now)?
            };
            if result.recheck_at != 0 && (next == 0 || result.recheck_at < next) {
                next = result.recheck_at;
            }
            conditions.push(condition(Some(id.clone()), i32::from(result.in_event))?);
        }
        self.reschedule_alarm(&context, now, next)?;
        drop(_monitor);
        let base = self.base()?;
        for condition in &conditions {
            base.notify_condition(&context.package_name(), Some(condition))?;
        }
        Ok(())
    }
}

impl ProviderCallbacks for State {
    fn on_connected(&self) -> Result<(), CallbackFailure> {
        self.connected.store(true, Ordering::Relaxed);
        Ok(())
    }
    fn on_subscribe(&self, id: Option<StringUri>) -> Result<(), CallbackFailure> {
        let valid = native_framework::native_zen_mode_config::condition_ids::event(id.as_ref())
            .map_err(parse_error)?.is_some();
        calendar_diag(|| format!("phase=event.subscribe.parsed ecp_local={} valid={valid}",
            self as *const Self as usize));
        if !valid {
            return self.base()?.notify_condition(&self.context()?.package_name(),
                Some(&condition(id, 0)?));
        }
        let id = id.expect("validated non-null Event condition ID");
        {
            let _monitor = self.subscriptions_monitor.lock();
            let mut values = lock(&self.subscriptions);
            let added = !values.contains(&id);
            if added {
                let at = values.iter().position(|other| uri_hash(other) > uri_hash(&id))
                    .unwrap_or(values.len());
                values.insert(at, id);
                calendar_diag(|| format!("phase=event.subscribe.commit ecp_local={} added=true subscriptions={}",
                    self as *const Self as usize, values.len()));
                // Java calls evaluateSubscriptions before leaving synchronized(mSubscriptions).
                self.evaluate_subscriptions()?;
            } else {
                calendar_diag(|| format!("phase=event.subscribe.commit ecp_local={} added=false subscriptions={}",
                    self as *const Self as usize, values.len()));
            }
        }
        Ok(())
    }
    fn on_unsubscribe(&self, id: Option<StringUri>) -> Result<(), CallbackFailure> {
        {
            let _monitor = self.subscriptions_monitor.lock();
            let mut values = lock(&self.subscriptions);
            if let Some(id) = id {
                let before = values.len();
                values.retain(|value| *value != id);
                calendar_diag(|| format!("phase=event.unsubscribe.commit ecp_local={} before={before} subscriptions={}",
                    self as *const Self as usize, values.len()));
                if values.len() != before {
                    self.evaluate_subscriptions()?;
                }
            }
        }
        Ok(())
    }
}

/// Retained by ConditionProviders' one system-provider ArraySet entry and Binder callback.
pub(in crate::notification_manager_service) struct EventConditionProvider {
    state: Arc<State>,
    base: Arc<ConditionProviderService>,
    identity_hash: i32,
}
impl EventConditionProvider {
    pub(in crate::notification_manager_service) fn new(activity_thread: Arc<NativeSystemActivityThread>)
        -> Result<Arc<Self>, CallbackFailure> {
        calendar_diag(|| "phase=event.construct.enter".to_owned());
        let state = Arc::new_cyclic(|weak: &Weak<State>| {
            let changed = weak.clone();
            let tracker_callback: Arc<Changed> = Arc::new(move || {
                changed.upgrade().map_or(Ok(()), |owner| owner.tracker_changed())
            });
            State { activity_thread,
                context: Mutex::new(None), base: Mutex::new(None), worker_thread: Mutex::new(None),
                worker: Mutex::new(None), evaluate_token: CallbackToken::new(), tracker_callback,
                receiver_object: NativeBroadcastReceiverObject::new(Box::new(EvaluateReceiver {
                    owner: weak.clone(), profile: false })),
                profile_receiver_object: NativeBroadcastReceiverObject::new(Box::new(EvaluateReceiver {
                    owner: weak.clone(), profile: true })),
                receiver: Mutex::new(None), profile_receiver: Mutex::new(None),
                boot_complete: AtomicBool::new(false), connected: AtomicBool::new(false),
                registered: Mutex::new(false), subscriptions_monitor: ReentrantMutex::new(()),
                subscriptions: Mutex::new(Vec::new()), trackers: Mutex::new(Vec::new()),
                next_alarm_time: Mutex::new(0) }
        });
        // Java superclass constructs its main-Looper H before this subclass starts ECP's
        // background HandlerThread. Do not replace either with an ad-hoc thread.
        let base = Arc::new(ConditionProviderService::new("EventConditionProvider",
            state.clone()).map_err(parse_error)?);
        *lock(&state.base) = Some(Arc::downgrade(&base));
        let thread = HandlerThread::start(TAG, 10).map_err(CallbackFailure::new)?;
        let worker = thread.create_handler(false, false)
            .typed(Arc::new(Dispatch { owner: Arc::downgrade(&state) }));
        *lock(&state.worker_thread) = Some(thread);
        *lock(&state.worker) = Some(worker);
        extern "C" { fn arc4random() -> u32; }
        let identity_hash = (unsafe { arc4random() } & 0x7fff_ffff) as i32;
        calendar_diag(|| format!("phase=event.construct.return ecp_local={}", Arc::as_ptr(&state) as usize));
        Ok(Arc::new(Self { state, base, identity_hash }))
    }
}
impl SystemProvider for EventConditionProvider {
    fn identity_hash_code(&self) -> i32 { self.identity_hash }
    fn component(&self) -> Utf16ComponentName {
        Utf16ComponentName::from_utf16("android".to_utf16_vec(),
            "com.android.server.notification.EventConditionProvider".to_utf16_vec())
    }
    fn is_valid_condition_id(&self, id: &StringUri) -> bool {
        native_framework::native_zen_mode_config::condition_ids::event(Some(id)).map_or(false, |event| event.is_some())
    }
    fn attach_base(&self, context: NativeApplicationContext) {
        *lock(&self.state.context) = Some(context);
    }
    fn as_interface(&self) -> Strong<dyn IConditionProvider> { self.base.on_bind() }
    fn on_boot_complete(&self) -> binder::Result<()> {
        let already_boot = self.state.boot_complete.swap(true, Ordering::Relaxed);
        calendar_diag(|| format!("phase=event.boot.enter ecp_local={} already_boot={already_boot}",
            Arc::as_ptr(&self.state) as usize));
        if already_boot { return Ok(()); }
        let context = self.state.context()
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
        let receiver = self.state.activity_thread.broadcast_receiver_in_context(
            &context, &self.state.profile_receiver_object, None)
            .map_err(|error| native_framework::native_binder_death::failure::callback_failure_to_status(
                CallbackFailure::new(error)))?;
        let mut filter = IntentFilter::default();
        filter.add_action("android.intent.action.MANAGED_PROFILE_ADDED");
        filter.add_action("android.intent.action.MANAGED_PROFILE_REMOVED");
        receiver.register_filter(ReceiverRegistrationSpec { filter,
            package_name: context.package_name(), feature_id: None, receiver_id: None,
            required_permission: None, user_id: context.registration_user_id(), flags: 0 })
            .map_err(|error| native_framework::native_binder_death::failure::callback_failure_to_status(
                CallbackFailure::new(error)))?;
        *lock(&self.state.profile_receiver) = Some(receiver);
        let result = self.state.reload_trackers();
        calendar_diag(|| format!("phase=event.boot.return ecp_local={} result={}",
            Arc::as_ptr(&self.state) as usize, if result.is_ok() { "ok" } else { "error" }));
        result.map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
}
