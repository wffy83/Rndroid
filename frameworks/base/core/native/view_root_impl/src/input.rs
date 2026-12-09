// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original WindowInputEventReceiver and the two same-Root batching Runnables.
//! Receiver installation, input stages and die remain in the actual setView
//! group; no borrowed transport event or main-local projection is enqueued.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_sdk;

use super::*;
use crate::native_input_event::InputEventReference;
use crate::native_input_event_receiver::{InputEventReceiver, InputEventReceiverCallbacks};

pub(super) struct WindowInputEventReceiver {
    root: Weak<ViewRootImpl>,
    receiver: OnceCell<Arc<InputEventReceiver>>,
}
impl WindowInputEventReceiver {
    pub(super) unsafe fn new(root: &Arc<ViewRootImpl>, channel: Arc<crate::native_framework_input_channel::InputChannel>)
        -> Result<Arc<Self>, CallbackFailure> {
        let instance = Arc::new(Self { root: Arc::downgrade(root), receiver: OnceCell::new() });
        let callbacks: Arc<dyn InputEventReceiverCallbacks> = instance.clone();
        let receiver = InputEventReceiver::new(Some(channel),
            native_handler_runtime::Looper::current_queue(), &callbacks)?;
        assert!(instance.receiver.set(receiver).is_ok());
        Ok(instance)
    }
    fn root(&self) -> Arc<ViewRootImpl> {
        self.root.upgrade().expect("native callback holds this same complete Root source")
    }
    pub(super) unsafe fn dispose(&self) -> Result<(), CallbackFailure> {
        self.root().unschedule_consume_batched_input()?;
        self.receiver.get().expect("completed Window receiver superclass").dispose();
        Ok(())
    }
    pub(super) unsafe fn consume(&self, frame: i64) -> Result<bool, CallbackFailure> {
        self.receiver.get().expect("completed Window receiver superclass")
            .consume_batched_input_events(frame)
    }
    unsafe fn report_timeline(&self, id: i32, gpu: i64, present: i64)
        -> Result<(), CallbackFailure> {
        self.receiver.get().expect("completed Window receiver superclass")
            .report_timeline(id, gpu, present)
    }
}

struct InputMetricsListener {
    root: Weak<ViewRootImpl>,
    data: Arc<crate::native_hardware_renderer_observer::FrameMetricsData>,
}
impl crate::native_hardware_renderer_observer::OnFrameMetricsAvailableListener for InputMetricsListener {
    fn callback_source(&self) -> Result<Option<native_application_abi::SourceLease>, CallbackFailure> {
        self.root.upgrade().map(|root| root.source_reference()).transpose()
    }
    unsafe fn on_frame_metrics_available(&self, _: i32) -> Result<(), CallbackFailure> {
        let root = self.root.upgrade().expect("metrics Runnable retains this same complete Root");
        // Original array reads occur in this order; no whole-array snapshot is substituted.
        let id = self.data.get(4) as i32;
        if id == 0 { return Ok(()); }
        let present = self.data.get(21);
        if present <= 0 { return Ok(()); }
        let gpu = self.data.get(19);
        if root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_receiver.is_none() { return Ok(()); }
        if gpu >= present {
            let discrepancy = gpu.wrapping_sub(present) as f64 * 1e-6;
            let vsync = self.data.get(1);
            let message = format!("Not reporting timeline because gpuCompletedTime is {}ms ahead of presentTime. FRAME_TIMELINE_VSYNC_ID={vsync}, INPUT_EVENT_ID={id}",
                native_float_sdk::to_string_double(discrepancy));
            crate::native_log_output::warning(crate::native_log_output::MAIN, "ViewRootImpl", &message);
            return Ok(());
        }
        let receiver = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .input_receiver.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        receiver.report_timeline(id, gpu, present)
    }
}
impl InputEventReceiverCallbacks for WindowInputEventReceiver {
    fn callback_source(&self) -> Result<Option<native_application_abi::SourceLease>, CallbackFailure> {
        self.root.upgrade().map(|root| root.source_reference()).transpose()
    }
    unsafe fn on_input_event(&self, receiver: &Arc<InputEventReceiver>, event: InputEventReference)
        -> Result<(), CallbackFailure> {
        let root = self.root();
        native_trace_client::trace_begin(8, Some("processInputEventForCompatibility"));
        let processed = (|| {
            let compat = root.input_compat_processor.get().expect("constructor processor field")
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            Ok::<_, CallbackFailure>(compat.process_input_event_for_compatibility(event.clone()))
        })();
        native_trace_client::trace_end(8); // Original finally, including null processor failure.
        match processed? {
            Some(events) if events.is_empty() => receiver.finish_input_event(Some(&event), true),
            Some(events) => {
                let mut index = 0;
                // Original live List.size/get, with no list guard across stages
                // which may reenter the same compatibility processor.
                while index < events.len() {
                    root.enqueue_input_event(events.get(index)?, Some(receiver.clone()), 1 << 6, true)?;
                    index += 1;
                }
                Ok(())
            }
            None => root.enqueue_input_event(event, Some(receiver.clone()), 0, true),
        }
    }
    unsafe fn on_focus_event(&self, focus: bool) -> Result<(), CallbackFailure> {
        self.root().window_focus_changed(focus)
    }
    unsafe fn on_pointer_capture_event(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.root().dispatch_pointer_capture_changed(enabled)
    }
    unsafe fn on_drag_event(&self, exiting: bool, x: f32, y: f32) -> Result<(), CallbackFailure> {
        self.root().dispatch_input_drag_event(exiting, x, y)
    }
    unsafe fn on_touch_mode_changed(&self, mode: bool) -> Result<(), CallbackFailure> {
        self.root().touch_mode_changed(mode)
    }
    unsafe fn on_batched_input_event_pending(&self, receiver: &Arc<InputEventReceiver>, source: i32)
        -> Result<(), CallbackFailure> {
        let root = self.root();
        let (unbuffered, scheduled) = {
            let fields = root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.unbuffered_input_dispatch || source & fields.unbuffered_input_source != 0,
                fields.consume_batched_scheduled)
        };
        if unbuffered {
            if scheduled { root.unschedule_consume_batched_input()?; }
            receiver.consume_batched_input_events(-1)?;
            Ok(())
        } else { root.schedule_consume_batched_input() }
    }
}
impl ViewRootImpl {
    pub(super) unsafe fn install_input_metrics_observer(&self) -> Result<(), CallbackFailure> {
        if self.current_renderer().is_none() { return Ok(()); }
        let data = crate::native_hardware_renderer_observer::FrameMetricsData::new(
            crate::native_hardware_renderer_observer::FRAME_STATS_COUNT);
        let listener: Arc<dyn crate::native_hardware_renderer_observer::OnFrameMetricsAvailableListener> =
            Arc::new(InputMetricsListener { root: self.same.clone(), data: data.clone() });
        let observer = crate::native_hardware_renderer_observer::HardwareRendererObserver::new(
            Some(listener), Some(data), Some(&self.handler), true)?;
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .hardware_renderer_observer.replace(observer);
        drop(previous);
        // Re-read both original fields at the actual addObserver call.
        let renderer = self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let observer = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .hardware_renderer_observer.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        renderer.add_observer(&observer);
        Ok(())
    }
    unsafe fn window_focus_changed(&self, focus: bool) -> Result<(), CallbackFailure> {
        {
            let _monitor = self.monitor.enter();
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.window_focus_changed = true;
            fields.upcoming_window_focus = focus;
        }
        // The pending live Root fields, not the Message's scalar payload, carry
        // focus. Each original message is posted after releasing this monitor.
        let message = native_message_client::Message::obtain();
        message.set_what(6);
        let _posted = message.send_to_handler(&self.outward_handler()?)?;
        Ok(())
    }
    pub(super) unsafe fn touch_mode_changed(&self, mode: bool) -> Result<(), CallbackFailure> {
        {
            let _monitor = self.monitor.enter();
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .upcoming_in_touch_mode = mode;
        }
        let message = native_message_client::Message::obtain();
        message.set_what(34);
        let _posted = message.send_to_handler(&self.outward_handler()?)?;
        Ok(())
    }
    unsafe fn dispatch_pointer_capture_changed(&self, enabled: bool) -> Result<(), CallbackFailure> {
        self.handler.remove_messages(28);
        let message = native_message_client::Message::obtain();
        message.set_what(28);
        message.set_arg1(i32::from(enabled));
        let _posted = message.send_to_handler(&self.outward_handler()?)?;
        Ok(())
    }
    pub(super) unsafe fn schedule_consume_batched_input(&self) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.consume_batched_scheduled || fields.consume_batched_immediately_scheduled { return Ok(()); }
            fields.consume_batched_scheduled = true;
        }
        self.choreographer.get().expect("constructor Choreographer field")
            .post_callback_with_source(0, &self.consume_batched_runnable, &self.rooted().source_reference()?)?;
        self.notify_renderer_callback_pending()
    }
    unsafe fn unschedule_consume_batched_input(&self) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if !fields.consume_batched_scheduled { return Ok(()); }
            fields.consume_batched_scheduled = false;
        }
        self.choreographer.get().expect("constructor Choreographer field")
            .remove_callbacks(0, &self.consume_batched_runnable)
    }
    unsafe fn do_consume_batched_input(&self, frame: i64) -> Result<bool, CallbackFailure> {
        let receiver = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).input_receiver.clone();
        let consumed = match receiver { Some(receiver) => receiver.consume(frame)?, None => false };
        self.do_process_input_events()?;
        Ok(consumed)
    }
    pub(super) unsafe fn run_consume_batched_input(&self) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).consume_batched_scheduled = false;
        let frame = self.choreographer.get().expect("constructor Choreographer field").frame_time_nanos()?;
        if self.do_consume_batched_input(frame)? { self.schedule_consume_batched_input()?; }
        Ok(())
    }
    pub(super) unsafe fn schedule_consume_batched_input_immediately(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .consume_batched_immediately_scheduled { return Ok(()); }
        self.unschedule_consume_batched_input()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .consume_batched_immediately_scheduled = true;
        struct Immediate;
        struct ImmediateRoot { root: Arc<ViewRootImpl>, _source: SourceLease }
        impl TypedEventDispatcher<ImmediateRoot> for Immediate {
            fn dispatch(&self, root: ImmediateRoot) { self.try_dispatch(root).expect("original input Runnable"); }
            fn try_dispatch(&self, root: ImmediateRoot) -> Result<(), CallbackFailure> {
                let result = unsafe {
                    root.root.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .consume_batched_immediately_scheduled = false;
                    root.root.do_consume_batched_input(-1).map(|_| ())
                };
                result
            }
        }
        // Same Runnable identity, same actual H, complete Root on each queue
        // record. Rejection/dispatch/cancel release through the shared Runtime.
        let root = self.rooted();
        let source = root.source_reference()?;
        match self.outward_handler()?.typed(Arc::new(Immediate)).send(ImmediateRoot { root, _source: source }, MessageOptions {
            callback_token: Some(self.consume_batched_immediate_token), ..MessageOptions::default() }) {
            Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_handler_runtime::HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}
