// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InsetsAnimationThreadControlRunner. It owns the same ControlImpl
//! and private callback receiver, and posts to AOSP's InsetsAnimations Handler.
//! No UI substitution, additional worker, shared error slot or dummy control.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
use crate::native_insets_controller::{InsetsController, animation::{AnimationRunner, ControlListener,
    InternalAnimationController}, control::{ControlCallbacks, ControlMap, InsetsAnimationControlImpl}};
use native_application_abi::SourceLease;
use native_handler_runtime::{CallbackFailure, CallbackToken, Handler, HandlerError,
    MessageOptions, TypedEventDispatcher};
use crate::native_insets_state::InsetsState;
use native_interpolator_client::Interpolator;
use crate::native_rect::Rect;
use crate::native_surface_control_client::{SurfaceControl, Transaction};
use crate::native_sync_rt_surface_transaction_applier::{apply_params, SurfaceParams};
use crate::native_window_insets_animation::{Bounds, WindowInsetsAnimation};
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, Weak};

enum EventKind {
    Ready(Arc<dyn ControlListener>, i32),
    Cancel,
    Finish(bool),
    Perceptible(i32, bool),
}
struct Event {
    runner: Arc<InsetsAnimationThreadControlRunner>,
    kind: EventKind,
    // A queued original lambda/method reference retains the same enclosing
    // Controller/Root, independently of resident inward callback links.
    source: SourceLease,
}
struct Dispatcher;
impl TypedEventDispatcher<Event> for Dispatcher {
    fn dispatch(&self, event: Event) {
        self.try_dispatch(event).expect("original Insets Runnable unchecked failure");
    }
    fn try_dispatch(&self, event: Event) -> Result<(), CallbackFailure> {
        let result = (|| match &event.kind {
            EventKind::Ready(listener, types) => {
                let control = event.runner.control();
                if control.is_cancelled() { return Ok(()); }
                native_trace_client::async_trace_begin(1 << 3,
                    Some(&format!("InsetsAsyncAnimation: {}", crate::native_window_insets::types_to_string(*types))), *types);
                let actual: Arc<dyn AnimationRunner> = control.clone();
                // Original RT constructor does not set mReadyDispatched here.
                listener.on_ready(&actual, *types)
            }
            EventKind::Cancel => event.runner.control().cancel(),
            EventKind::Finish(shown) => {
                let actual: Arc<dyn AnimationRunner> = event.runner.clone();
                event.runner.outer().animations.notify_finished(&actual, *shown)
            }
            EventKind::Perceptible(types, perceptible) => {
                event.runner.outer().report_perceptible(*types, *perceptible)
            }
        })();
        // Preserve this actual old runner/listener, even if the callback has
        // removed it from Root's current running list. Targets precede source.
        result
    }
}

pub(in crate::native_insets_controller) struct InsetsAnimationThreadControlRunner {
    same: Weak<Self>,
    control: OnceCell<Arc<InsetsAnimationControlImpl>>,
    outer: Weak<InsetsController>,
    main_handler: Handler,
    callbacks: Arc<Callbacks>,
}
impl InsetsAnimationThreadControlRunner {
    #[allow(clippy::too_many_arguments)] // Original constructor arguments and same main Handler.
    pub(in crate::native_insets_controller) fn new(controls: Arc<ControlMap>, frame: Option<Rect>, state: &Mutex<InsetsState>,
        listener: Arc<dyn ControlListener>, types: i32, controller: &Arc<InsetsController>,
        duration: i64, interpolator: Option<Interpolator>, animation_type: i32,
        layout: i32, translator: Option<Arc<crate::native_compatibility_info_translator::Translator>>,
        main_handler: Handler, stats_token: Option<Arc<crate::native_ime_tracker::Token>>)
        -> Result<Arc<Self>, CallbackFailure> {
        let runner = Arc::new_cyclic(|same| Self { same: same.clone(), control: OnceCell::new(),
            outer: Arc::downgrade(controller), main_handler,
            callbacks: Arc::new(Callbacks { runner: same.clone(), temporary_values: Mutex::new([0.0; 9]) }) });
        let callbacks: Arc<dyn ControlCallbacks> = runner.callbacks.clone();
        let control = InsetsAnimationControlImpl::new(controls, frame, state, listener.clone(),
            types, &callbacks, duration, interpolator, animation_type, layout, translator, stats_token)?;
        assert!(runner.control.set(control).is_ok(), "original final mControl assigned once");
        let handler = crate::native_insets_animation_thread::get_handler()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        runner.post(&handler, EventKind::Ready(listener, types))?;
        Ok(runner)
    }
    fn outer(&self) -> Arc<InsetsController> {
        self.outer.upgrade().expect("active same Root/posted source preserves original outer Controller")
    }
    fn control(&self) -> &Arc<InsetsAnimationControlImpl> {
        self.control.get().expect("original final mControl assignment precedes all active callbacks")
    }
    fn post(&self, handler: &Handler, kind: EventKind) -> Result<(), CallbackFailure> {
        let runner = self.same.upgrade().expect("active original RT runner");
        let source = match self.outer().host.source_reference() {
            Ok(source) => source,
            Err(error) => return Err(error.clone()),
        };
        let event = Event { runner, kind, source: source.clone() };
        let resident = handler.clone().into_owned_native_handle();
        let handler = unsafe { Handler::from_owned_native_handle(
            crate::native_handler_runtime_owner::handler_with_source_lease(resident, event.source.clone())) };
        // Each lambda/method reference is a fresh Runnable, not a what-message.
        let result = match handler.typed(Arc::new(Dispatcher)).send(event, MessageOptions {
            callback_token: Some(CallbackToken::new()), ..MessageOptions::default()
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()), // Original post false ignored.
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        };
        result
    }
    fn release_controls(&self) -> Result<(), CallbackFailure> {
        let controls = self.control().controls();
        let count = controls.len();
        for index in (0..count).rev() {
            // This original method has no null-control guard, unlike
            // ControlImpl.releaseLeashes. Preserve that nullable dereference.
            controls.at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .release(SurfaceControl::release)?;
        }
        Ok(())
    }
}
struct Callbacks {
    runner: Weak<InsetsAnimationThreadControlRunner>,
    temporary_values: Mutex<[f32; 9]>,
}
impl Callbacks {
    fn runner(&self) -> Arc<InsetsAnimationThreadControlRunner> {
        self.runner.upgrade().expect("active original callback/whole RT runner source")
    }
}
impl ControlCallbacks for Callbacks {
    // This exact inner callback's original startAnimation is empty: the RT
    // runner constructor itself posts the real onReady to InsetsAnimations.
    fn start_animation(&self, _runner: Arc<dyn AnimationRunner>, _listener: Arc<dyn ControlListener>,
        _types: i32, _animation: Arc<WindowInsetsAnimation>, _bounds: Arc<Bounds>)
        -> Result<(), CallbackFailure> { Ok(()) }
    fn schedule_apply(&self, _runner: &Arc<dyn AnimationRunner>) -> Result<(), CallbackFailure> {
        let runner = self.runner();
        let control = runner.control();
        control.with_monitor(|| control.apply_change(None)).map(|_| ())
    }
    fn notify_finished(&self, runner: &Arc<dyn AnimationRunner>, shown: bool)
        -> Result<(), CallbackFailure> {
        native_trace_client::async_trace_end(1 << 3,
            Some(&format!("InsetsAsyncAnimation: {}", crate::native_window_insets::types_to_string(runner.types()))),
            runner.types());
        let actual = self.runner();
        actual.release_controls()?;
        actual.post(&actual.main_handler, EventKind::Finish(shown))
    }
    fn apply_surface_params(&self, params: Vec<SurfaceParams>) -> Result<(), CallbackFailure> {
        let mut transaction = Transaction::new();
        {
            let mut values = self.temporary_values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            for params in params.iter().rev() { apply_params(&mut transaction, params, &mut values)?; }
        }
        transaction.set_frame_timeline_vsync(crate::native_choreographer::Choreographer::get_sf_instance()?.vsync_id());
        transaction.apply();
        transaction.close(); // Original normal-only explicit close, not moved into finally.
        Ok(())
    }
    fn release_surface_control(&self, surface: &SurfaceControl) -> Result<(), CallbackFailure> {
        surface.release()
    }
    fn report_perceptible(&self, types: i32, perceptible: bool) -> Result<(), CallbackFailure> {
        let actual = self.runner();
        actual.post(&actual.main_handler, EventKind::Perceptible(types, perceptible))
    }
}
impl AnimationRunner for InsetsAnimationThreadControlRunner {
    fn types(&self) -> i32 { self.control().types() }
    fn controlling_types(&self) -> i32 { self.control().controlling_types() }
    fn animation(&self) -> Arc<WindowInsetsAnimation> { self.control().animation() }
    fn animation_type(&self) -> i32 { self.control().animation_type() }
    fn is_cancelled(&self) -> bool { self.control().is_cancelled() }
    fn stats_token(&self) -> Option<Arc<crate::native_ime_tracker::Token>> { self.control().stats_token() }
    // Original instanceof is false for this outer runner, although its actual
    // mControl separately implements the public/internal controller interfaces.
    fn internal_controller(&self) -> Option<&dyn InternalAnimationController> { None }
    fn notify_control_revoked(&self, types: i32) -> Result<(), CallbackFailure> {
        self.control().notify_control_revoked(types)
    }
    fn update_surface_position(&self, controller: &InsetsController) -> Result<(), CallbackFailure> {
        let control = self.control();
        control.with_monitor(|| control.update_surface_position(controller))
    }
    fn cancel(&self) -> Result<(), CallbackFailure> {
        let handler = crate::native_insets_animation_thread::get_handler()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.post(&handler, EventKind::Cancel)
    }
}
