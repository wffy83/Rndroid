// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/inputmethod/InputMethodManager.java
// Copyright (C) 2007-2008 The Android Open Source Project

//! InputMethodManager's original pending input events and H dispatch.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
use super::InputMethodManager;
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError, MessageOptions,
    ObjectToken, TypedEventDispatcher};
use crate::native_input_event::InputEventReference;
use crate::native_input_event_receiver::{InputEventSender, InputEventSenderCallbacks};
use crate::native_key_event::KeyEvent;
use native_message_client::Message;
use std::sync::{Arc, Mutex};

pub(super) const SEND_INPUT_EVENT: i32 = 5;
pub(super) const TIMEOUT_INPUT_EVENT: i32 = 6;
pub(super) const FLUSH_INPUT_EVENT: i32 = 7;
const INPUT_METHOD_NOT_RESPONDING_TIMEOUT: i64 = 2500;
const DISPATCH_IN_PROGRESS: i32 = -1;
const DISPATCH_NOT_HANDLED: i32 = 0;
const DISPATCH_HANDLED: i32 = 1;

/// One completion with the caller's original token captured by the closure.
pub type FinishedInputEvent = Box<dyn FnOnce(bool) -> Result<(), CallbackFailure> + Send>;

pub(super) struct PendingEvent {
    identity: ObjectToken,
    event: InputEventReference,
    input_method_id: Option<Vec<u16>>,
    callback: Mutex<Option<FinishedInputEvent>>,
    handler: Handler,
}

// The Message obj and the pending SparseArray entry retain the same allocation.
struct PendingEventObject(Arc<PendingEvent>);
impl crate::native_message::RustMessageObject for PendingEventObject {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn identity(&self) -> ObjectToken { self.0.identity }
    unsafe fn to_string_utf16(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        Ok(Some(format!("android.view.inputmethod.InputMethodManager$PendingEvent@{:x}",
            self.0.identity.as_raw()).encode_utf16().collect()))
    }
}

struct FinishInputEvent;
impl TypedEventDispatcher<(FinishedInputEvent, bool)> for FinishInputEvent {
    fn dispatch(&self, _: (FinishedInputEvent, bool)) { unreachable!("fallible IME completion") }

    fn try_dispatch(&self, (callback, handled): (FinishedInputEvent, bool))
        -> Result<(), CallbackFailure> {
        callback(handled)
    }
}

impl InputMethodManager {
    /// Original dispatchInputEvent with the caller's event, completion and Handler.
    /// # Safety
    /// Caller preserves the event and its original component/queue ownership until completion.
    pub unsafe fn dispatch_input_event(self: &Arc<Self>, event: InputEventReference,
        callback: FinishedInputEvent, handler: Handler) -> Result<i32, CallbackFailure> {
        let _monitor = self.h_monitor.lock();
        let binding = self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_bind_state.clone();
        let Some(binding) = binding.filter(|binding| binding.method.is_some()) else {
            return Ok(DISPATCH_NOT_HANDLED);
        };
        if let Some(key) = event.event().as_any().downcast_ref::<KeyEvent>() {
            if key.action() == 0 && key.key_code() == 63 && key.repeat_count() == 0 {
                // This reserved key goes to the original picker instead of the input channel.
                self.show_input_method_picker_locked()?;
                return Ok(DISPATCH_HANDLED);
            }
        }
        let pending = Arc::new(PendingEvent { identity: ObjectToken::new(), event,
            input_method_id: binding.id.clone(), callback: Mutex::new(Some(callback)), handler });
        if self.main_queue.get().and_then(Option::as_ref).expect("original mMainLooper")
            .is_current_thread() {
            self.send_input_event_on_main_looper_locked(pending)
        } else {
            self.post_input_message(SEND_INPUT_EVENT, 0, Some(pending), 0)?;
            Ok(DISPATCH_IN_PROGRESS)
        }
    }

    fn send_input_event_on_main_looper_locked(self: &Arc<Self>, pending: Arc<PendingEvent>)
        -> Result<i32, CallbackFailure> {
        let (channel, sender) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.cur_channel.clone(), fields.cur_sender.clone())
        };
        let Some(channel) = channel else { return Ok(DISPATCH_NOT_HANDLED); };
        let sender = match sender {
            Some(sender) => sender,
            None => {
                let owner: Arc<dyn InputEventSenderCallbacks> = self.clone();
                let sender = Arc::new(unsafe { InputEventSender::new(&channel,
                    self.handler().queue(), &owner)? });
                self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_sender = Some(sender.clone());
                sender
            }
        };
        let sequence = pending.event.sequence_number();
        if unsafe { sender.send_input_event(sequence, &pending.event)? } {
            let (count, retired) = {
                let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                let retired = fields.pending_events.insert(sequence, pending.clone());
                (fields.pending_events.len(), retired)
            };
            drop(retired);
            native_trace_client::trace_counter(4, Some("aq:imm"), count as i64);
            self.post_input_message(TIMEOUT_INPUT_EVENT, sequence, Some(pending),
                INPUT_METHOD_NOT_RESPONDING_TIMEOUT)?;
            return Ok(DISPATCH_IN_PROGRESS);
        }

        let description = format!("event id=0x{:x} sequence={sequence}", pending.event.id());
        if super::PREVENT_IME_STARTUP_UNLESS_TEXT_EDITOR.load(std::sync::atomic::Ordering::Relaxed) {
            crate::native_log_output::debug_record(crate::native_log_output::MAIN, "InputMethodManager",
                &format!("Dropping event because IME is evicted: {description}"));
        } else {
            let id = pending.input_method_id.as_ref().map_or_else(|| "null".to_owned(),
                |id| String::from_utf16_lossy(id));
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "InputMethodManager",
                &format!("Unable to send input event to IME: {id} dropping: {description}"));
        }
        Ok(DISPATCH_NOT_HANDLED)
    }

    fn post_input_message(self: &Arc<Self>, what: i32, sequence: i32,
        pending: Option<Arc<PendingEvent>>, delay_millis: i64) -> Result<(), CallbackFailure> {
        let message = Message::obtain();
        message.set_what(what);
        message.set_arg1(sequence);
        message.set_asynchronous(true);
        unsafe {
            if let Some(pending) = pending {
                crate::native_message::set_rust_object(message.as_raw(), Some(Arc::new(PendingEventObject(pending))));
            }
            crate::native_message::send_to_handler_delayed(message.as_raw(),
                self.outward_handler().into_owned_native_handle(), delay_millis)
                .map(|_| ()).map_err(|failure| CallbackFailure::from_owned_handle(failure))
        }
    }

    pub(super) unsafe fn handle_send_input_event(self: &Arc<Self>, message: &Message)
        -> Result<(), CallbackFailure> {
        let object = crate::native_message::rust_object(message.as_raw())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let pending = object.as_any().downcast_ref::<PendingEventObject>()
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?.0.clone();
        let result = {
            let _monitor = self.h_monitor.lock();
            self.send_input_event_on_main_looper_locked(pending.clone())?
        };
        if result != DISPATCH_IN_PROGRESS {
            pending.invoke_finished_callback(result == DISPATCH_HANDLED)?;
        }
        Ok(())
    }

    pub(super) fn finished_input_event(&self, sequence: i32, handled: bool, timeout: bool)
        -> Result<(), CallbackFailure> {
        let pending = {
            let _monitor = self.h_monitor.lock();
            let (pending, count) = {
                let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                (fields.pending_events.remove(&sequence), fields.pending_events.len())
            };
            let Some(pending) = pending else { return Ok(()); };
            native_trace_client::trace_counter(4, Some("aq:imm"), count as i64);
            if timeout {
                let id = pending.input_method_id.as_ref().map_or_else(|| "null".to_owned(),
                    |id| String::from_utf16_lossy(id));
                crate::native_log_output::warning_record(crate::native_log_output::MAIN, "InputMethodManager",
                    &format!("Timeout waiting for IME to handle input event after \
                        {INPUT_METHOD_NOT_RESPONDING_TIMEOUT} ms: {id}"));
            } else {
                self.handler().remove_messages_with_token(TIMEOUT_INPUT_EVENT, Some(pending.identity))
                    .map_err(handler_failure)?;
            }
            pending
        };
        pending.invoke_finished_callback(handled)
    }

    pub(super) fn flush_pending_input_events_locked(&self) -> Result<(), CallbackFailure> {
        self.handler().remove_messages(FLUSH_INPUT_EVENT);
        let sequences: Vec<i32> = self.fields.lock().unwrap_or_else(|e| e.into_inner())
            .pending_events.keys().copied().collect();
        let owner = self.same.upgrade().expect("live IMM while replacing the input channel");
        for sequence in sequences {
            owner.post_input_message(FLUSH_INPUT_EVENT, sequence, None, 0)?;
        }
        Ok(())
    }

    /// Original picker entry from a client of this InputMethodManager.
    pub fn show_input_method_picker_locked(&self) -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "IInputMethodManager.showInputMethodPickerFromClient picker authority is not paired")))
    }
}

impl InputEventSenderCallbacks for InputMethodManager {
    fn on_input_event_finished(&self, sequence: i32, handled: bool) -> Result<(), CallbackFailure> {
        self.finished_input_event(sequence, handled, false)
    }
}

impl PendingEvent {
    fn invoke_finished_callback(&self, handled: bool) -> Result<(), CallbackFailure> {
        let callback = self.callback.lock().unwrap_or_else(|e| e.into_inner()).take()
            .expect("each IMM pending event completes once");
        if self.handler.is_current_thread() {
            return callback(handled);
        }
        let result = self.handler.typed(Arc::new(FinishInputEvent)).send((callback, handled),
            MessageOptions { asynchronous: true, callback_token: Some(CallbackToken::new()),
                ..MessageOptions::default() });
        match result {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(handler_failure(error)),
        }
    }
}

fn handler_failure(error: HandlerError) -> CallbackFailure {
    match error {
        HandlerError::CallbackFailed(failure) => failure,
        error => CallbackFailure::new(error),
    }
}
