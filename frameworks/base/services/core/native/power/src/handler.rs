// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PMS's one asynchronous Handler on its original display-priority ServiceThread.
use crate::native_power::{NativePowerAuthority, PowerError, POWER_HANDLER_ALLOW_IO,
    POWER_HANDLER_THREAD_NAME, POWER_HANDLER_THREAD_PRIORITY_DISPLAY};
use native_framework::native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use crate::native_service_thread::ServiceThread;
use std::sync::Arc;

const MSG_CHECK_FOR_LONG_WAKELOCKS: i32 = 4;
const MSG_SCREEN_BRIGHTNESS_BOOST_TIMEOUT: i32 = 3;
const MSG_USER_ACTIVITY_TIMEOUT: i32 = 1;
const MSG_ATTENTIVE_TIMEOUT: i32 = 5;
const MSG_SANDMAN: i32 = 2;

enum PowerMessage {
    CheckLongWakeLocks(Arc<NativePowerAuthority>),
    BrightnessBoostTimeout(Arc<NativePowerAuthority>),
    ActivityTimeout(Arc<NativePowerAuthority>, bool),
    Sandman(Arc<NativePowerAuthority>, i32),
}

struct PowerManagerHandlerCallback;
impl TypedEventDispatcher<PowerMessage> for PowerManagerHandlerCallback {
    fn dispatch(&self, event: PowerMessage) {
        self.try_dispatch(event).expect("Power Handler callback failed");
    }
    fn try_dispatch(&self, event: PowerMessage) -> Result<(), CallbackFailure> {
        match event {
            PowerMessage::Sandman(owner, group) => owner.handle_sandman(group).map_err(PowerError::into_callback_failure),
            PowerMessage::ActivityTimeout(owner, attentive) => owner.handle_activity_timeout(attentive)
                .map_err(PowerError::into_callback_failure),
            PowerMessage::BrightnessBoostTimeout(owner) => owner.handle_brightness_boost_timeout()
                .map_err(PowerError::into_callback_failure),
            PowerMessage::CheckLongWakeLocks(owner) => owner.check_long_wake_locks()
                .map_err(PowerError::into_callback_failure),
        }
    }
}

pub(in crate::native_power) struct PowerHandler {
    _thread: ServiceThread,
    events: TypedHandler<PowerMessage>,
}

impl PowerHandler {
    pub(in crate::native_power) fn enqueue_sandman(&self, owner: Arc<NativePowerAuthority>, group: i32, when: i64) -> Result<(), PowerError> {
        match self.events.send_at_time(PowerMessage::Sandman(owner, group), when as u64,
            MessageOptions { what: MSG_SANDMAN, asynchronous: true, ..MessageOptions::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(PowerError::Construction(CallbackFailure::new(error))),
        }
    }
    pub(in crate::native_power) fn remove_activity_timeout(&self, attentive: bool) {
        self.events.handler().remove_messages(if attentive { MSG_ATTENTIVE_TIMEOUT } else { MSG_USER_ACTIVITY_TIMEOUT });
    }
    pub(in crate::native_power) fn enqueue_activity_timeout(&self, owner: Arc<NativePowerAuthority>, when: i64,
        attentive: bool) -> Result<(), PowerError> {
        let options = MessageOptions { what: if attentive { MSG_ATTENTIVE_TIMEOUT } else { MSG_USER_ACTIVITY_TIMEOUT },
            asynchronous: true, ..MessageOptions::default() };
        match self.events.send_at_time(PowerMessage::ActivityTimeout(owner, attentive), when as u64, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(PowerError::Construction(CallbackFailure::new(error))),
        }
    }
    pub(in crate::native_power) fn remove_brightness_boost_timeout(&self) {
        self.events.handler().remove_messages(MSG_SCREEN_BRIGHTNESS_BOOST_TIMEOUT);
    }
    pub(in crate::native_power) fn enqueue_brightness_boost_timeout(&self, owner: Arc<NativePowerAuthority>, when: i64)
        -> Result<(), PowerError> {
        let options = MessageOptions { what: MSG_SCREEN_BRIGHTNESS_BOOST_TIMEOUT,
            asynchronous: true, ..MessageOptions::default() };
        match self.events.send_at_time(PowerMessage::BrightnessBoostTimeout(owner), when as u64, options) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(PowerError::Construction(CallbackFailure::new(error))),
        }
    }
    pub(in crate::native_power) fn handler(&self) -> native_framework::native_handler_runtime::Handler {
        self.events.handler().clone()
    }

    pub(in crate::native_power) fn new() -> Result<Self, PowerError> {
        let thread = ServiceThread::start(POWER_HANDLER_THREAD_NAME,
            POWER_HANDLER_THREAD_PRIORITY_DISPLAY, POWER_HANDLER_ALLOW_IO)
            .map_err(|error| PowerError::Environment(error.to_string()))?;
        // Injector.createHandler uses async=true, and does not create a shared Handler.
        let events = thread.create_handler(true).typed(Arc::new(PowerManagerHandlerCallback));
        Ok(Self { _thread: thread, events })
    }

    pub(in crate::native_power) fn enqueue_long_check(&self, owner: Arc<NativePowerAuthority>, when: i64)
        -> Result<(), PowerError> {
        let options = MessageOptions { what: MSG_CHECK_FOR_LONG_WAKELOCKS,
            asynchronous: true, ..MessageOptions::default() };
        match self.events.send_at_time(PowerMessage::CheckLongWakeLocks(owner), when as u64, options) {
            // AOSP ignores Handler.sendMessageAtTime's false result; it does not roll back
            // mNotifyLongScheduled or invent a retry. Callback failures are not false.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(PowerError::Environment(error.to_string())),
        }
    }

    pub(in crate::native_power) fn remove_long_checks(&self) {
        self.events.handler().remove_messages(MSG_CHECK_FOR_LONG_WAKELOCKS);
    }
}

/// Original PMS child owner. Its new Handler() uses the constructing thread's Looper,
/// not the Power ServiceThread. StatusBar is a lazy dependency of the posted operation.
pub(in crate::native_power) struct InattentiveSleepWarningController {
    handler: TypedHandler<WarningMessage>,
    shown: std::sync::atomic::AtomicBool,
}
enum WarningMessage {
    Show(Arc<InattentiveSleepWarningController>),
    Dismiss(Arc<InattentiveSleepWarningController>, bool),
}
struct WarningCallback;
impl TypedEventDispatcher<WarningMessage> for WarningCallback {
    fn dispatch(&self, event: WarningMessage) { self.try_dispatch(event).expect("Inattentive warning callback failed"); }
    fn try_dispatch(&self, event: WarningMessage) -> Result<(), CallbackFailure> {
        // UI delivery remains outside this core recovery batch; it must not report success.
        let operation = match event {
            WarningMessage::Show(_owner) => "IStatusBarService.showInattentiveSleepWarning",
            WarningMessage::Dismiss(_owner, _animated) => "IStatusBarService.dismissInattentiveSleepWarning",
        };
        Err(CallbackFailure::new(PowerError::NotReady(operation)))
    }
}
impl InattentiveSleepWarningController {
    pub(in crate::native_power) fn new() -> Result<Arc<Self>, PowerError> {
        let queue = native_framework::native_handler_runtime::Looper::current_queue().ok_or_else(||
            PowerError::IllegalState("Can't create handler inside thread without Looper.prepare()".into()))?;
        Ok(Arc::new(Self { handler: queue.create_handler(false, false).typed(Arc::new(WarningCallback)),
            shown: std::sync::atomic::AtomicBool::new(false) }))
    }
    pub(in crate::native_power) fn is_shown(&self) -> bool { self.shown.load(std::sync::atomic::Ordering::SeqCst) }
    pub(in crate::native_power) fn show(self: &Arc<Self>) -> Result<(), PowerError> {
        if self.is_shown() { return Ok(()); }
        self.post(WarningMessage::Show(self.clone()))?;
        self.shown.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
    pub(in crate::native_power) fn dismiss(self: &Arc<Self>, animated: bool) -> Result<(), PowerError> {
        if !self.is_shown() { return Ok(()); }
        self.post(WarningMessage::Dismiss(self.clone(), animated))?;
        self.shown.store(false, std::sync::atomic::Ordering::SeqCst);
        Ok(())
    }
    fn post(&self, event: WarningMessage) -> Result<(), PowerError> {
        match self.handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(PowerError::Construction(CallbackFailure::new(error))),
        }
    }
}
