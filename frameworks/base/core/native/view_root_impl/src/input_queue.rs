// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original same-Root pending QueuedInputEvent list and recycler. Q is the
//! same mutable object through synchronous and asynchronous InputStages; its
//! links are never replaced by a timestamp sort or an event/value snapshot.
#[cfg(native_framework_libcore)]
use crate::{native_event_log_client, native_trace_client};
use super::*;
use crate::native_input_event::InputEventReference;
use crate::native_input_event_receiver::InputEventReceiver;
use crate::native_key_event::KeyEvent;
use crate::native_some_args::SomeArgs;

const INPUT_TRACE: u64 = 1 << 2;

pub(super) const DELIVER_POST_IME: i32 = 1;
pub(super) const DEFERRED: i32 = 1 << 1;
pub(super) const FINISHED: i32 = 1 << 2;
pub(super) const FINISHED_HANDLED: i32 = 1 << 3;
pub(super) const RESYNTHESIZED: i32 = 1 << 4;
pub(super) const UNHANDLED: i32 = 1 << 5;
pub(super) const MODIFIED_FOR_COMPATIBILITY: i32 = 1 << 6;

struct ImeKeyMessage {
    event: Arc<KeyEvent>,
    identity: native_handler_runtime::ObjectToken,
}

impl crate::native_message::RustMessageObject for ImeKeyMessage {
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn identity(&self) -> native_handler_runtime::ObjectToken { self.identity }
    unsafe fn to_string_utf16(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        Ok(Some(self.event.to_string_utf16()))
    }
}

impl ViewRootImpl {
    pub(super) fn post_dispatched_input_event(&self, event: InputEventReference) -> Result<(), CallbackFailure> {
        let message = native_message_client::Message::obtain();
        message.set_what(7);
        message.set_asynchronous(true);
        let args = SomeArgs::obtain();
        args.with_fields(|fields| fields.objects[0] = Some(Arc::new(event)));
        unsafe { crate::native_message::set_rust_object(message.as_raw(), Some(args.message_object())); }
        let _posted = message.send_to_handler(&self.outward_handler()?)?;
        Ok(())
    }

    pub(super) unsafe fn handle_dispatched_input_event(&self, message: &native_message_client::Message)
        -> Result<(), CallbackFailure> {
        let object = crate::native_message::rust_object(message.as_raw())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let args = SomeArgs::from_message_object(object.as_ref())
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let event = args.with_fields(|fields| fields.objects[0].clone())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let event = event.downcast_ref::<InputEventReference>()
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        self.enqueue_input_event(event.clone(), None, 0, true)?;
        args.recycle()
    }

    pub(super) fn post_key_from_ime(&self, event: Option<Arc<KeyEvent>>) -> Result<(), CallbackFailure> {
        let message = native_message_client::Message::obtain();
        message.set_what(11);
        message.set_asynchronous(true);
        if let Some(event) = event {
            let object = Arc::new(ImeKeyMessage { event, identity: native_handler_runtime::ObjectToken::new() });
            unsafe { crate::native_message::set_rust_object(message.as_raw(), Some(object)); }
        }
        let _posted = message.send_to_handler(&self.outward_handler()?)?;
        Ok(())
    }

    pub(super) unsafe fn handle_key_from_ime(&self, message: &native_message_client::Message)
        -> Result<(), CallbackFailure> {
        let object = crate::native_message::rust_object(message.as_raw())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let event = object.as_any().downcast_ref::<ImeKeyMessage>()
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        const FLAG_FROM_SYSTEM: i32 = 0x8;
        let flags = event.event.flags();
        let event = if flags & FLAG_FROM_SYSTEM != 0 {
            event.event.change_flags(flags & !FLAG_FROM_SYSTEM)
        } else {
            event.event.clone()
        };
        self.enqueue_input_event(InputEventReference::new(event), None, DELIVER_POST_IME, true)
    }
}

#[derive(Default)]
struct QueuedFields {
    next: Option<Arc<QueuedInputEvent>>,
    event: Option<InputEventReference>,
    receiver: Option<Arc<InputEventReceiver>>,
    flags: i32,
}
#[derive(Default)]
pub(super) struct QueuedInputEvent { fields: Mutex<QueuedFields> }
impl QueuedInputEvent {
    pub(super) fn event(&self) -> Result<InputEventReference, CallbackFailure> {
        let event = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .event.clone();
        event.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(super) fn receiver(&self) -> Option<Arc<InputEventReceiver>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).receiver.clone()
    }
    pub(super) fn flags(&self) -> i32 {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags
    }
    pub(super) fn add_flags(&self, flags: i32) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags |= flags;
    }
    pub(super) fn clear_flags(&self, flags: i32) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).flags &= !flags;
    }
    pub(super) fn should_skip_ime(&self) -> Result<bool, CallbackFailure> {
        if self.flags() & DELIVER_POST_IME != 0 { return Ok(true); }
        let event = self.event()?;
        Ok(event.event().as_any().is::<crate::native_motion_event::MotionEvent>()
            && (event.is_from_source(2) || event.is_from_source(0x0040_0000)))
    }
    pub(super) fn should_send_to_synthesizer(&self) -> bool { self.flags() & UNHANDLED != 0 }
    pub(super) fn take_next(&self) -> Option<Arc<Self>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next.take()
    }
    pub(super) fn next(&self) -> Option<Arc<Self>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).next.clone()
    }
    pub(super) fn set_next(&self, next: Option<Arc<Self>>) {
        let old = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).next, next);
        drop(old);
    }
}

impl ViewRootImpl {
    pub(super) unsafe fn get_updated_frame_info(&self) -> Arc<Mutex<crate::native_frame_info::FrameInfo>> {
        let frame = self.choreographer.get().expect("original constructor Choreographer field")
            .frame_info();
        {
            let mut view = self.view_frame_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            view.populate_frame_info(&mut frame.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
            view.reset();
        }
        self.input_event_assigner.notify_frame_processed();
        frame
    }
    fn obtain_queued_input_event(&self, event: InputEventReference,
        receiver: Option<Arc<InputEventReceiver>>, flags: i32) -> Arc<QueuedInputEvent> {
        let pooled = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.queued_input_event_pool.take().map(|q| {
                fields.queued_input_event_pool_size = fields.queued_input_event_pool_size.wrapping_sub(1);
                fields.queued_input_event_pool = q.take_next();
                q
            })
        };
        let q = pooled.unwrap_or_else(|| Arc::new(QueuedInputEvent::default()));
        {
            let mut fields = q.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // Pool entries have already cleared these references at the original
            // recycle point; no receiver or event is destroyed under this guard.
            fields.event = Some(event);
            fields.receiver = receiver;
            fields.flags = flags;
        }
        q
    }

    fn recycle_queued_input_event(&self, q: Arc<QueuedInputEvent>) {
        let event = q.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).event.take();
        drop(event);
        let receiver = q.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).receiver.take();
        drop(receiver);
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.queued_input_event_pool_size < 10 {
            fields.queued_input_event_pool_size += 1;
            q.set_next(fields.queued_input_event_pool.take());
            fields.queued_input_event_pool = Some(q);
        }
    }

    /// # Safety
    /// Runs on this actual Root's original main owner, with the complete Root
    /// and same event/receiver retained through callbacks and exception release.
    pub(super) unsafe fn enqueue_input_event(&self, event: InputEventReference,
        receiver: Option<Arc<InputEventReceiver>>, flags: i32, immediately: bool)
        -> Result<(), CallbackFailure> {
        let q = self.obtain_queued_input_event(event.clone(), receiver, flags);
        let canceled = if let Some(motion) = event.event().as_any().downcast_ref::<crate::native_motion_event::MotionEvent>() {
            if motion.action() == 3 { Some("Motion - Cancel") } else { None }
        } else if let Some(key) = event.event().as_any().downcast_ref::<crate::native_key_event::KeyEvent>() {
            if key.is_canceled() { Some("Key - Cancel") } else { None }
        } else { None };
        if let Some(kind) = canceled {
            let title = self.window_attributes.attributes().get_title();
            let _written = native_event_log_client::write_event_array(62002, Some(&[
                native_event_log_client::EventItem::String(kind),
                native_event_log_client::EventItem::StringUtf16(&title),
            ]));
        }
        let tracing = native_trace_client::is_tag_enabled(INPUT_TRACE);
        let (counter, retired_tail) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            match fields.pending_input_event_tail.as_ref() {
                None => fields.pending_input_event_head = Some(q.clone()),
                Some(last) => last.set_next(Some(q.clone())),
            }
            let old = fields.pending_input_event_tail.replace(q);
            fields.pending_input_event_count = fields.pending_input_event_count.wrapping_add(1);
            let counter = tracing.then(|| {
                (fields.pending_input_event_counter_name.clone(), fields.pending_input_event_count)
            });
            (counter, old)
        };
        drop(retired_tail);
        if let Some((name, count)) = counter {
            native_trace_client::trace_counter_utf16(INPUT_TRACE, Some(&name), i64::from(count));
        }
        if immediately { self.do_process_input_events() } else { self.schedule_process_input_events() }
    }

    unsafe fn schedule_process_input_events(&self) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.process_input_events_scheduled { return Ok(()); }
            fields.process_input_events_scheduled = true;
        }
        let message = native_message_client::Message::obtain();
        message.set_what(19);
        message.set_asynchronous(true);
        let _posted = message.send_to_handler(&self.outward_handler()?)?;
        Ok(()) // Original sendMessage false is ignored, without undoing the flag.
    }

    pub(super) unsafe fn do_process_input_events(&self) -> Result<(), CallbackFailure> {
        loop {
            let tracing = native_trace_client::is_tag_enabled(INPUT_TRACE);
            let pending = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.pending_input_event_head.take().map(|q| {
                    fields.pending_input_event_head = q.take_next();
                    let tail = if fields.pending_input_event_head.is_none() {
                        fields.pending_input_event_tail.take()
                    } else { None };
                    fields.pending_input_event_count = fields.pending_input_event_count.wrapping_sub(1);
                    let counter = tracing.then(|| {
                        (fields.pending_input_event_counter_name.clone(), fields.pending_input_event_count)
                    });
                    (q, tail, counter)
                })
            };
            let Some((q, retired_tail, counter)) = pending else { break; };
            drop(retired_tail);
            if let Some((name, count)) = counter {
                native_trace_client::trace_counter_utf16(INPUT_TRACE, Some(&name), i64::from(count));
            }
            let input_id = self.input_event_assigner.process_event(&q.event()?);
            self.view_frame_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .set_input_event(input_id);
            self.deliver_input_event(q)?;
        }
        // Not a finally: an event/stage failure retains the original scheduled
        // flag and queued suffix. Clear/remove only after the normal empty tail.
        let scheduled = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let scheduled = fields.process_input_events_scheduled;
            if scheduled { fields.process_input_events_scheduled = false; }
            scheduled
        };
        if scheduled { self.handler.remove_messages(19); }
        Ok(())
    }

    pub(super) unsafe fn finish_input_event(&self, q: Arc<QueuedInputEvent>)
        -> Result<(), CallbackFailure> {
        native_trace_client::async_trace_end(8, Some("deliverInputEvent"), q.event()?.id());
        if q.receiver().is_some() {
            let handled = q.flags() & FINISHED_HANDLED != 0;
            let modified = q.flags() & MODIFIED_FOR_COMPATIBILITY != 0;
            if modified {
                native_trace_client::trace_begin(8, Some("processInputEventBeforeFinish"));
                let result = (|| {
                    let compat = self.input_compat_processor.get().expect("original constructor processor field")
                        .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    Ok::<_, CallbackFailure>(compat.process_input_event_before_finish(q.event()?))
                })();
                native_trace_client::trace_end(8);
                if let Some(event) = result? {
                    q.receiver().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .finish_input_event(Some(&event), handled)?;
                }
            } else {
                q.receiver().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .finish_input_event(Some(&q.event()?), handled)?;
            }
        } else { q.event()?.recycle_if_needed_after_dispatch()?; }
        self.recycle_queued_input_event(q); // Original normal-only recycle.
        Ok(())
    }

    unsafe fn deliver_input_event(&self, q: Arc<QueuedInputEvent>) -> Result<(), CallbackFailure> {
        native_trace_client::async_trace_begin(8, Some("deliverInputEvent"), q.event()?.id());
        if native_trace_client::is_tag_enabled(8) {
            let source = q.event()?.source();
            let time = q.event()?.event_time_nanos();
            let id = q.event()?.id();
            let name = format!("deliverInputEvent src=0x{:x} eventTimeNano={time} id=0x{:x}",
                source as u32, id as u32);
            native_trace_client::trace_begin(8, Some(&name));
        }
        let result = (|| {
            // The original Build.IS_ENG constructor and verifier remain a real
            // same-Root edge, not an unconditional default/no-op verifier.
            self.verify_input_event_if_instrumented(&q.event()?)?;
            let stage = if q.should_send_to_synthesizer() {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .synthetic_input_stage.clone()
            } else if q.should_skip_ime()? {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .first_post_ime_input_stage.clone()
            } else {
                self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .first_input_stage.clone()
            };
            let event = q.event()?;
            if let Some(key) = event.event().as_any().downcast_ref::<crate::native_key_event::KeyEvent>() {
                native_trace_client::trace_begin(8, Some("preDispatchToUnhandledKeyManager"));
                let result = self.pre_dispatch_unhandled_key(key);
                native_trace_client::trace_end(8);
                result?;
            }
            match stage {
                Some(stage) => {
                    self.handle_window_focus_changed()?;
                    stage.deliver(q)
                }
                None => self.finish_input_event(q),
            }
        })();
        native_trace_client::trace_end(8); // Original finally, not an async-end.
        result
    }
}
