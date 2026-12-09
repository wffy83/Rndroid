// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original controlAnimationUnchecked and collectSourceControls, on the same
//! Controller. The admitted system caller's CancellationSignal is literal null;
//! no fake signal, readiness gate or successful user-control API is introduced.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{AnimationRunner, ControllerAnimations, ControlListener, Interpolator,
    PendingControlRequest, RunningAnimation};
use crate::native_insets_controller::{ANIMATION_TYPE_USER, IME, control::{ControlCallbacks, ControlMap,
    InsetsAnimationControlImpl}, thread_runner::InsetsAnimationThreadControlRunner};
use native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions};
use crate::native_ime_tracker::Token;
use crate::native_rect::Rect;
use std::sync::{Arc, Mutex};

impl ControllerAnimations {
    pub(in crate::native_insets_controller) fn has_pending_control_request(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_ime_control_request.is_some()
    }
    pub(in crate::native_insets_controller) fn pending_control_request(&self) -> Option<Arc<PendingControlRequest>> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_ime_control_request.clone()
    }
    pub(in crate::native_insets_controller) fn handle_pending_control_request(&self, stats_token: Option<Arc<Token>>)
        -> Result<(), CallbackFailure> {
        let pending = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending_ime_control_request.take();
        // The original clears the field and removes timeout BEFORE any new
        // unchecked animation. A failed restart does not restore the old request.
        let controller = self.controller();
        controller.handler.remove_callbacks(self.pending_control_timeout, None);
        let pending = pending.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let types = *pending.types.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        self.system_control_animation_unchecked(types, pending.listener.clone(), None,
            true, pending.duration, pending.interpolator.clone(), pending.animation_type,
            pending.layout, pending.use_animation_thread, stats_token)
    }
    fn post_pending_control_timeout(&self) -> Result<(), CallbackFailure> {
        let controller = self.controller();
        let event = super::Event { kind: super::EventKind::PendingTimeout,
            source: controller.host.source_reference()? };
        let resident = controller.handler.clone().into_owned_native_handle();
        let handler = unsafe { native_handler_runtime::Handler::from_owned_native_handle(
            crate::native_handler_runtime_owner::handler_with_source_lease(resident, event.source.clone())) };
        // Same resident Runnable, with the original 2000ms delayed post. The
        // false/closed-queue return is ignored, not converted into cancellation.
        let result = match handler.typed(Arc::new(super::EventDispatcher(self.controller.clone())))
            .send_delayed(event, 2000, MessageOptions {
                callback_token: Some(self.pending_control_timeout), ..MessageOptions::default()
            }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        };
        drop(controller);
        result
    }
    /// Original private system caller path: no signal is supplied by
    /// applyAnimation or by a pending request originating from that caller.
    #[allow(clippy::too_many_arguments)] // Preserve the original controlAnimationUnchecked call arguments.
    pub(in crate::native_insets_controller) fn system_control_animation_unchecked(&self, types: i32,
        listener: Arc<dyn ControlListener>, frame: Option<Rect>, from_ime: bool,
        duration: i64, interpolator: Option<Interpolator>, animation_type: i32,
        layout: i32, use_animation_thread: bool, stats_token: Option<Arc<Token>>)
        -> Result<(), CallbackFailure> {
        let controller = self.controller();
        controller.set_requested_visible_types(if layout == 0 { types } else { 0 }, types);
        self.control_animation_unchecked_inner(types, listener, frame, from_ime,
            duration, interpolator, animation_type, layout, use_animation_thread, stats_token)?;
        // Normal-only report, never finally: preserve failed consumer/constructor
        // partial commits and any replacement made by a synchronous callback.
        controller.report_requested_visible_types()
    }
    #[allow(clippy::too_many_arguments)] // Original controlAnimationUncheckedInner parameters and reads.
    fn control_animation_unchecked_inner(&self, mut types: i32,
        listener: Arc<dyn ControlListener>, frame: Option<Rect>, from_ime: bool,
        duration: i64, interpolator: Option<Interpolator>, animation_type: i32,
        layout: i32, use_animation_thread: bool, stats_token: Option<Arc<Token>>)
        -> Result<(), CallbackFailure> {
        let tracker = crate::native_ime_tracker::for_logging()?;
        tracker.on_progress(stats_token.as_deref(), 33)?;
        let cancelled = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .types_being_cancelled;
        if types & cancelled != 0 {
            if (animation_type == 0 || animation_type == 1) && types & IME != 0 {
                let latency = crate::native_ime_tracker_metrics::for_latency()?;
                if animation_type == 0 { latency.on_show_cancelled(stats_token.as_deref(), 40)?; }
                else { latency.on_hide_cancelled(stats_token.as_deref(), 40)?; }
            }
            // Latency can reenter before the original formatter rereads the
            // current cancellation field. Do not freeze the earlier mask here.
            let cancelled = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .types_being_cancelled;
            return Err(native_throwable_sdk::illegal_state_message(Some(&format!(
                "Cannot start a new insets animation of {} while an existing {} is being cancelled.",
                crate::native_window_insets::types_to_string(types),
                crate::native_window_insets::types_to_string(cancelled)).to_utf16_vec())));
        }
        let controller = self.controller();
        if animation_type == ANIMATION_TYPE_USER {
            let disabled = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .disabled_user_animation_types;
            let disabled_types = types & disabled;
            types &= !disabled;
            if disabled_types & IME != 0 {
                tracker.on_failed(stats_token.as_deref(), 34)?;
                let ime = controller.ime_source_consumer.get().expect("original final IME consumer");
                if from_ime && !controller.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .is_source_or_default_visible(ime.id(), IME) {
                    controller.set_requested_visible_types(0, IME);
                    if ime.on_animation_state_changed(false)? { controller.notify_visibility_changed()?; }
                }
            }
        }
        if types == 0 {
            listener.on_cancelled(None)?;
            end("IC.showRequestFromApi");
            end("IC.showRequestFromApiToImeReady");
            return Ok(());
        }
        tracker.on_progress(stats_token.as_deref(), 34)?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_started_animation_types |= types;
        let controls = ControlMap::new();
        let (types_ready, ime_ready) = self.collect_source_controls(from_ime, types,
            &controls, animation_type, stats_token.as_ref())?;
        if !ime_ready {
            self.abort_pending_ime_control_request()?;
            let pending = Arc::new(PendingControlRequest { types: Mutex::new(types),
                listener, duration, interpolator, animation_type, layout, use_animation_thread });
            let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .pending_ime_control_request.replace(pending);
            drop(previous);
            self.post_pending_control_timeout()?;
            let reported = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .reported_requested_visible_types;
            controller.set_requested_visible_types(reported, types);
            end("IC.showRequestFromApi");
            if !from_ime { end("IC.showRequestFromApiToImeReady"); }
            return Ok(());
        }
        if types_ready == 0 {
            listener.on_cancelled(None)?;
            end("IC.showRequestFromApi");
            if !from_ime { end("IC.showRequestFromApiToImeReady"); }
            return Ok(());
        }
        self.cancel_existing_controllers(types_ready)?;
        // getTranslator is the original last constructor argument (then H in
        // the RT constructor). Neither is read before cancellation callbacks.
        let translator = controller.host.translator();
        let runner: Arc<dyn AnimationRunner> = if use_animation_thread {
            let handler = controller.host.handler();
            InsetsAnimationThreadControlRunner::new(controls, frame, &controller.state, listener, types_ready,
                &controller, duration, interpolator, animation_type, layout, translator,
                handler, stats_token.clone())?
        } else {
            let callbacks: Arc<dyn ControlCallbacks> = controller.clone();
            InsetsAnimationControlImpl::new(controls, frame, &controller.state, listener, types_ready,
                &callbacks, duration, interpolator, animation_type, layout, translator,
                stats_token.clone())?
        };
        if types_ready & IME != 0 {
            let tracing = crate::native_ime_tracing::get_instance()?;
            let imm = controller.host.input_method_manager()?;
            tracing.trigger_client_dump(Some(&"InsetsAnimationControlImpl".to_utf16_vec()),
                imm.as_deref().map(|imm| imm as &dyn crate::native_ime_tracing::ClientDump), None)?;
            if animation_type == 1 { crate::native_ime_tracker_metrics::for_latency()?.on_hidden(stats_token.as_deref())?; }
        }
        tracker.on_progress(stats_token.as_deref(), 39)?;
        controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .running_animations.push(RunningAnimation { runner, animation_type, start_dispatched: false });
        native_trace_client::async_trace_begin(1 << 3, Some("IC.pendingAnim"), 0);
        self.on_animation_state_changed(types, true)?;
        if from_ime {
            if animation_type == 0 { end("IC.showRequestFromIme"); }
            else if animation_type == 1 { end("IC.hideRequestFromIme"); }
        } else if animation_type == 1 { end("IC.hideRequestFromApi"); }
        Ok(())
    }
    fn collect_source_controls(&self, from_ime: bool, types: i32, controls: &Arc<ControlMap>,
        animation_type: i32, stats_token: Option<&Arc<Token>>) -> Result<(i32, bool), CallbackFailure> {
        crate::native_ime_tracker::for_logging()?.on_progress(stats_token.map(Arc::as_ref), 35)?;
        let controller = self.controller();
        let count = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .source_consumers.len();
        let mut types_ready = 0;
        let mut ime_ready = true;
        for index in (0..count).rev() {
            let consumer = controller.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .source_consumers[index].1.clone();
            if consumer.source_type() & types == 0 { continue; }
            let show = animation_type == 0 || animation_type == ANIMATION_TYPE_USER;
            if show {
                match consumer.request_show(from_ime, stats_token)? {
                    1 => { ime_ready = false; }
                    2 => { controller.set_requested_visible_types(0, consumer.source_type()); continue; }
                    _ => {}
                }
            } else { consumer.request_hide(from_ime, stats_token)?; }
            if let Some(control) = consumer.control() {
                if control.leash().is_some() {
                    let id = control.id();
                    let copy = crate::native_insets_source_control::InsetsSourceControl::copy_of(&control)?;
                    controls.put(id, Some(Arc::new(copy)));
                    types_ready |= consumer.source_type();
                }
            }
        }
        Ok((types_ready, ime_ready))
    }
}
fn end(name: &str) { native_trace_client::async_trace_end(1 << 3, Some(name), 0); }
