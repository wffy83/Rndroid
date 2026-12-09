// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original OneHandedTouchHandler constructor, mutable bounds and enable ordering.
//! Gesture monitor and receiver use the original Framework API owners.
use crate::{
    handler_executor::{BlockingFailure, HandlerExecutor, Runnable},
    one_handed_timeout_handler::OneHandedTimeoutHandler,
    one_handed_transition_callback::{OneHandedTransitionCallback, TransitionBounds},
};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::{CallbackFailure, Looper, MessageQueue};
use native_input_manager_global_client::InputManagerGlobal;
use native_input_monitor_sdk::InputMonitor;
use native_input_event_receiver_sdk::{
    Event, InputEventHandler, InputEventReceiver as FrameworkReceiver,
};
use once_cell::sync::OnceCell;
use std::{
    sync::{Arc, Mutex, MutexGuard, Weak},
};

/// Original touch stop callback, not a substituted gesture monitor.
pub trait OneHandedTouchEventCallback: Send + Sync {
    /// Called at the original outside-region stop admission point.
    fn on_stop(&self) -> Result<(), CallbackFailure>;
}
struct Fields {
    bounds: [i32; 4],
    enabled: bool,
    stop_transitioning: bool,
    _outside_region: bool,
    callback: Option<Arc<dyn OneHandedTouchEventCallback>>,
}
/// Same original touch owner; the controller passes its same timeout/executor.
pub struct OneHandedTouchHandler {
    _timeout: Arc<OneHandedTimeoutHandler>,
    _executor: Arc<HandlerExecutor>,
    fields: Mutex<Fields>,
    source: SourceBinding,
    receiver: Mutex<Option<Arc<EventReceiver>>>,
    monitor: Mutex<Option<InputMonitor>>,
}
impl OneHandedTouchHandler {
    /// Original zero Rect, three false flags, null callback and disabled update.
    pub fn new(
        timeout: Arc<OneHandedTimeoutHandler>,
        executor: Arc<HandlerExecutor>,
        source: SourceBinding,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new(Self {
            _timeout: timeout,
            _executor: executor,
            source,
            receiver: Mutex::new(None),
            monitor: Mutex::new(None),
            fields: Mutex::new(Fields {
                bounds: [0; 4],
                enabled: false,
                stop_transitioning: false,
                _outside_region: false,
                callback: None,
            }),
        });
        owner.update_is_enabled()?;
        Ok(owner)
    }
    /// Original setting commits before dispose/recreation; it is not forced false.
    pub fn on_one_handed_enabled(self: &Arc<Self>, enabled: bool) -> Result<(), CallbackFailure> {
        lock(&self.fields).enabled = enabled;
        self.update_is_enabled()
    }
    /// Original nullable callback assignment; inverse controller callback is inward.
    pub fn register_touch_event_listener(
        &self,
        callback: Option<Arc<dyn OneHandedTouchEventCallback>>,
    ) {
        let previous = std::mem::replace(&mut lock(&self.fields).callback, callback);
        drop(previous);
    }
    fn update_is_enabled(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.dispose_receiver()?;
        if lock(&self.fields).enabled {
            let manager = InputManagerGlobal::get_instance_original()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let monitor = manager.monitor_gesture_input(
                Some(&"onehanded-touch".encode_utf16().collect::<Vec<_>>()), 0)?;
            let previous = std::mem::replace(&mut *lock(&self.monitor), monitor);
            drop(previous);
            // The original Runnable reads mInputMonitor when it EXECUTES. Its
            // accepted queue/source lease survives an ignored await timeout or
            // interruption; neither path rolls back the committed monitor.
            let owner = self.clone();
            self._executor.execute_blocking(Runnable::new(move || {
                let monitor = lock(&owner.monitor).clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let channel = monitor.input_channel()?;
                let queue = Looper::current_queue();
                owner.create_event_receiver(&channel, queue.as_ref())
            })).map_err(|failure| match failure {
                BlockingFailure::Original(original) => original,
                BlockingFailure::Interrupted(original) => {
                    match native_throwable_sdk::retained_cause(&original) {
                        Some(cause) => native_throwable_sdk::runtime_exception_message_cause(
                            Some(&"Failed to create input event receiver".encode_utf16().collect::<Vec<_>>()), cause),
                        None => original,
                    }
                }
            })?;
        }
        Ok(())
    }
    fn dispose_receiver(&self) -> Result<(), CallbackFailure> {
        let receiver = { lock(&self.receiver).clone() };
        if let Some(receiver) = receiver {
            receiver.base.get().expect("original constructed superclass").dispose()?;
            // Original field is cleared only AFTER dispose completes normally.
            let retired = lock(&self.receiver).take();
            drop(retired);
        }
        let monitor = { lock(&self.monitor).clone() };
        if let Some(monitor) = monitor {
            monitor.dispose()?;
            // A host RemoteException escapes before this original null write.
            let retired = lock(&self.monitor).take();
            drop(retired);
        }
        Ok(())
    }
    /// Original inner EventReceiver(channel, Looper.myLooper) constructor; caller
    /// is the accepted executeBlocking Runnable, not a fresh worker or queue.
    pub(crate) fn create_event_receiver(
        self: &Arc<Self>,
        channel: &Reference,
        queue: Option<&MessageQueue>,
    ) -> Result<(), CallbackFailure> {
        let receiver = Arc::new(EventReceiver {
            owner: Arc::downgrade(self),
            base: OnceCell::new(),
        });
        let base = FrameworkReceiver::new(Some(channel), queue,
            EventReceiverBinding(Arc::downgrade(&receiver)), &self.source)?;
        assert!(
            receiver.base.set(base).is_ok(),
            "original final receiver superclass"
        );
        let retired = lock(&self.receiver).replace(receiver);
        drop(retired);
        Ok(())
    }
    fn on_motion_event(
        &self,
        event: &Event<'_>,
        motion: &native_input_event_receiver_client::MotionEventView<'_>,
    ) -> Result<(), CallbackFailure> {
        // Both original getters execute against the same owned Frame event,
        // with its actual pointer-index exception. The old borrowed view is
        // read-only and does not substitute Option/error semantics for them.
        let _x = event.motion_x()?;
        let y = event.motion_y()?;
        let outside = native_java_math_sdk::round_float(y) < lock(&self.fields).bounds[1];
        lock(&self.fields)._outside_region = outside;
        match motion.action() {
            0 | 2 => {
                if !lock(&self.fields)._outside_region {
                    self._timeout.reset_timer()?;
                }
            }
            1 | 3 => {
                self._timeout.reset_timer()?;
                let stop = {
                    let fields = lock(&self.fields);
                    fields._outside_region && !fields.stop_transitioning
                };
                if stop {
                    let callback = { lock(&self.fields).callback.clone() }
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    callback.on_stop()?;
                    lock(&self.fields).stop_transitioning = true;
                }
                lock(&self.fields)._outside_region = false;
            }
            _ => (),
        }
        Ok(())
    }
}
struct EventReceiver {
    owner: Weak<OneHandedTouchHandler>,
    base: OnceCell<FrameworkReceiver>,
}
struct EventReceiverBinding(Weak<EventReceiver>);
struct ReceiverRoot {
    _receiver: Arc<EventReceiver>,
    _owner: Arc<OneHandedTouchHandler>,
    // Original source is released LAST, after all APP callbacks/state/destructors.
    _source: SharedReference,
}
impl InputEventHandler for EventReceiverBinding {
    fn callback_source(&self) -> Option<SharedReference> {
        let receiver = self.0.upgrade()?;
        let owner = receiver.owner.upgrade()?;
        let source = owner.source.rooted_shared()?;
        Some(FrameworkReceiver::retain_callback_source(Arc::new(ReceiverRoot {
            _receiver: receiver,
            _owner: owner,
            _source: source,
        })))
    }

    fn on_input_event(&self, _receiver: &FrameworkReceiver, event: Event<'_>) -> Result<(), CallbackFailure> {
        let receiver = self.0.upgrade().ok_or_else(retired)?;
        let owner = receiver.owner.upgrade().ok_or_else(retired)?;
        if let Some(motion) = event.motion() {
            owner.on_motion_event(&event, &motion)?;
        }
        event.finish(true)
    }
}
impl OneHandedTransitionCallback for OneHandedTouchHandler {
    fn on_start_finished(&self, bounds: TransitionBounds) -> Result<(), CallbackFailure> {
        let values = *lock(&bounds);
        lock(&self.fields).bounds = values;
        Ok(())
    }
    fn on_stop_finished(&self, bounds: TransitionBounds) -> Result<(), CallbackFailure> {
        let values = *lock(&bounds);
        lock(&self.fields).bounds = values;
        lock(&self.fields).stop_transitioning = false;
        Ok(())
    }
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: original OneHanded touch enclosing source retired",
    ))
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
