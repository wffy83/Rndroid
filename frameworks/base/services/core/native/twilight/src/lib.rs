// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 TwilightService, at its original SystemServer/LocalServices position.
//! Phase 1000 preserves both nullable Context lookups before boot publication.
//! Location-driven listening is conditional on the original Handler-owned flag;
//! unpaired positive Location requests are not a prerequisite for zero listeners.

#![allow(missing_docs)]

use native_framework::native_context_impl::{NativeApplicationContext, NativeContextAlarmManager,
    NativeContextLocationManager};
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use native_monitor_client::Monitor;
use crate::native_system_service::{SystemService, SystemServicePhaseFailure};
use crate::native_twilight_manager_client::{RetainedTwilightListener, TwilightListenerRegistration,
    TwilightManagerTable, TwilightState};
use std::{ffi::c_void, io, sync::{Arc, Mutex, MutexGuard}};

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn unfinished(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported, message))
}

#[derive(Clone, Copy)]
enum MessageKind { StartListening, StopListening }

struct Message { owner: Arc<TwilightService>, kind: MessageKind }

struct MessageDispatcher;
impl TypedEventDispatcher<Message> for MessageDispatcher {
    fn dispatch(&self, message: Message) {
        self.try_dispatch(message).expect("TwilightService main Handler failed");
    }
    fn try_dispatch(&self, message: Message) -> Result<(), CallbackFailure> {
        let Message { owner, kind } = message;
        owner.handle_message(kind)
    }
}

struct State {
    // These reached methods use only default-Object listener identity and
    // membership/empty transitions. No ArrayMap iteration order is projected by
    // this storage; positive location/state notification is still unpaired.
    listeners: Vec<RetainedTwilightListener>,
    last_twilight_state: Option<TwilightState>,
    has_listeners: bool,
    boot_completed: bool,
    alarm_manager: Option<NativeContextAlarmManager>,
    location_manager: Option<NativeContextLocationManager>,
}

/// One original owner; no second process/global twilight cache.
pub struct TwilightService {
    context: NativeApplicationContext,
    listeners_monitor: Monitor,
    state: Mutex<State>,
    // `new Handler(Looper.getMainLooper(), this)` in the original constructor.
    handler: TypedHandler<Message>,
}

impl TwilightService {
    fn new(context: NativeApplicationContext, main_handler: Handler)
        -> Result<Arc<Self>, CallbackFailure> {
        // SystemService.super receives the attribution Context, not the plain SystemServer one.
        let context = context.create_attribution_context(Some("TwilightService"))?;
        let handler = main_handler.queue().create_handler(false, false)
            .typed(Arc::new(MessageDispatcher));
        Ok(Arc::new(Self { context, listeners_monitor: Monitor::new(),
                state: Mutex::new(State { listeners: Vec::new(), last_twilight_state: None,
                    has_listeners: false, boot_completed: false, alarm_manager: None,
                    location_manager: None }),
                handler }))
    }

    fn register_listener(self: &Arc<Self>, listener: RetainedTwilightListener)
        -> Result<(), CallbackFailure> {
        let _monitor = self.listeners_monitor.enter();
        let (was_empty, is_empty, replaced) = {
            let mut state = lock(&self.state);
            let was_empty = state.listeners.is_empty();
            let replaced = if let Some(index) = state.listeners.iter()
                .position(|item| item.identity() == listener.identity()) {
                Some(std::mem::replace(&mut state.listeners[index], listener))
            } else {
                state.listeners.push(listener);
                None
            };
            (was_empty, state.listeners.is_empty(), replaced)
        };
        // Release the replaced callback outside the additional Rust state mutex, still under
        // the original listener monitor. The original ArrayMap key stays in the same position.
        drop(replaced);
        if was_empty && !is_empty {
            self.send_message(MessageKind::StartListening)?;
        }
        Ok(())
    }

    fn unregister_listener(self: &Arc<Self>, identity: usize) -> Result<(), CallbackFailure> {
        let _monitor = self.listeners_monitor.enter();
        let (was_empty, is_empty, removed) = {
            let mut state = lock(&self.state);
            let was_empty = state.listeners.is_empty();
            let removed = state.listeners.iter().position(|item| item.identity() == identity)
                .map(|index| state.listeners.remove(index));
            (was_empty, state.listeners.is_empty(), removed)
        };
        drop(removed);
        if !was_empty && is_empty {
            self.send_message(MessageKind::StopListening)?;
        }
        Ok(())
    }

    fn get_last_twilight_state(&self) -> Option<TwilightState> {
        let _monitor = self.listeners_monitor.enter();
        lock(&self.state).last_twilight_state
    }

    fn send_message(self: &Arc<Self>, kind: MessageKind) -> Result<(), CallbackFailure> {
        // sendEmptyMessage's false return after Looper quit is ignored by the Java caller.
        let message = Message { owner: Arc::clone(self), kind };
        match self.handler.send(message, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error @ HandlerError::NullTokenOnSharedHandler) =>
                Err(CallbackFailure::new(error)),
        }
    }

    fn handle_message(&self, message: MessageKind) -> Result<(), CallbackFailure> {
        let boot_completed = {
            let mut state = lock(&self.state);
            match message {
                MessageKind::StartListening if !state.has_listeners => state.has_listeners = true,
                MessageKind::StopListening if state.has_listeners => state.has_listeners = false,
                _ => return Ok(()),
            }
            state.boot_completed
        };
        if boot_completed {
            match message {
                MessageKind::StartListening => self.start_listening()?,
                MessageKind::StopListening => self.stop_listening()?,
            }
        }
        Ok(())
    }

    fn start_listening(&self) -> Result<(), CallbackFailure> {
        native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM,
            "TwilightService", "startListening");
        // Original first call is mLocationManager.requestLocationUpdates(null,
        // this, Looper.getMainLooper()). A real absent service is dereferenced
        // HERE, not rejected by onBootPhase or replaced with a dummy manager.
        let manager = { lock(&self.state).location_manager.clone() };
        manager.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        Err(unfinished("LocationManager.requestLocationUpdates positive listener path is unpaired"))
    }

    fn stop_listening(&self) -> Result<(), CallbackFailure> {
        native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM,
            "TwilightService", "stopListening");
        // This bounded producer has not registered a time receiver, assigned a
        // last Location, or published a non-null TwilightState: none can be
        // fabricated before the real positive Location path is paired. Thus
        // its reached original stop path first dereferences removeUpdates(this).
        let manager = { lock(&self.state).location_manager.clone() };
        manager.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        Err(unfinished("LocationManager.removeUpdates positive listener path is unpaired"))
    }

    fn on_phase_1000(self: &Arc<Self>) -> Result<(), SystemServicePhaseFailure> {
        // Original assignment order: Alarm first, Location second, then mBootCompleted=true.
        let result: Result<(), CallbackFailure> = (|| {
            let alarm = self.context.alarm_manager().map_err(CallbackFailure::new)?;
            let retired = {
                let mut state = lock(&self.state);
                std::mem::replace(&mut state.alarm_manager, alarm)
            };
            drop(retired);
            // This is the original Context-cached getter, including its real
            // ServiceManager lookup/ServiceNotFound/WTF/null and retry rules.
            let location = self.context.location_manager()?;
            let retired = {
                let mut state = lock(&self.state);
                std::mem::replace(&mut state.location_manager, location)
            };
            drop(retired);
            lock(&self.state).boot_completed = true;
            // Do not derive this from current map length: queued START/STOP
            // messages may not yet have changed the original mHasListeners.
            let has_listeners = { lock(&self.state).has_listeners };
            if has_listeners { self.start_listening()?; }
            Ok(())
        })();
        result.map_err(|failure| SystemServicePhaseFailure::Original(failure))
    }
}

struct LocalOwner(Arc<TwilightService>);
unsafe extern "C" fn release(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<LocalOwner>()));
}
fn outcome(result: Result<(), CallbackFailure>) -> *mut c_void {
    match result { Ok(()) => std::ptr::null_mut(),
        Err(failure) => failure.into_owned_handle() }
}
unsafe extern "C" fn register(context: *mut c_void,
    listener: TwilightListenerRegistration) -> *mut c_void {
    let owner = &(*context.cast::<LocalOwner>()).0;
    outcome(owner.register_listener(RetainedTwilightListener::from_owned(listener)))
}
unsafe extern "C" fn unregister(context: *mut c_void, identity: usize) -> *mut c_void {
    outcome((*context.cast::<LocalOwner>()).0.unregister_listener(identity))
}
unsafe extern "C" fn get_last(context: *mut c_void, present: *mut bool,
    output: *mut TwilightState) -> *mut c_void {
    let state = (*context.cast::<LocalOwner>()).0.get_last_twilight_state();
    *present = state.is_some();
    if let Some(state) = state { *output = state; }
    std::ptr::null_mut()
}
static TABLE: TwilightManagerTable = TwilightManagerTable {
    register_listener: register,
    unregister_listener: unregister,
    get_last_twilight_state: get_last,
};

/// SystemServiceManager retains this exact owner and dispatches its boot phases in order.
pub struct TwilightLifecycle { owner: Arc<TwilightService> }
impl TwilightLifecycle {
    pub fn new(context: NativeApplicationContext, main_handler: Handler)
        -> Result<Self, CallbackFailure> {
        Ok(Self { owner: TwilightService::new(context, main_handler)? })
    }
}
impl SystemService for TwilightLifecycle {
    fn name(&self) -> &'static str { "com.android.server.twilight.TwilightService" }
    fn on_start(&self) -> Result<(), String> {
        self.on_start_typed().map_err(|error| format!("{error:?}"))
    }
    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        let context = Box::into_raw(Box::new(LocalOwner(Arc::clone(&self.owner)))).cast();
        unsafe { crate::native_twilight_manager_client::publish(context, &TABLE, release) }
            .map_err(|error| SystemServicePhaseFailure::Original(CallbackFailure::new(error)))
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), String> {
        self.on_boot_phase_typed(phase).map_err(|error| format!("{error:?}"))
    }
    fn on_boot_phase_typed(&self, phase: i32) -> Result<(), SystemServicePhaseFailure> {
        if phase == 1000 { self.owner.on_phase_1000() } else { Ok(()) }
    }
}
