// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InternalAnimationControlListener. Its animator, controller and
//! per-listener ThreadLocal handler are the original objects, not a new clock.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
use super::{AnimationRunner, ControlListener, ControllerAnimations, Interpolator};
use crate::native_insets_controller::{InsetsController, IME};
use crate::native_animation_handler::AnimationHandler;
use crate::native_graphics_insets::Insets;
use native_handler_runtime::CallbackFailure;
use crate::native_value_animator::{AnimatorListener, AnimatorUpdateListener, ValueAnimator};
use std::cell::RefCell;
use std::sync::{Arc, Mutex, Weak};

struct SfHandlerKey;
thread_local! {
    // This is the implementation of each listener's own ThreadLocal key,
    // not AnimationHandler's process/thread default singleton. As in the
    // original ThreadLocalMap, a dead weak key is retired during access.
    static SF_HANDLERS: RefCell<Vec<(Weak<SfHandlerKey>, Arc<AnimationHandler>)>> =
        RefCell::new(Vec::new());
}
struct Fields {
    controller: Option<Weak<dyn AnimationRunner>>,
    animator: Option<Arc<ValueAnimator>>,
}
struct InternalAnimationControlListener {
    same: Weak<Self>,
    outer: Weak<InsetsController>,
    fields: Mutex<Fields>,
    show: bool,
    has_animation_callbacks: bool,
    requested_types: i32,
    behavior: i32,
    duration: i64,
    disable: bool,
    floating_ime_bottom_inset: i32,
    logging: Option<Arc<dyn ControlListener>>,
    jank_context: Arc<ControllerJankContext>,
    sf_key: Arc<SfHandlerKey>,
}
impl InternalAnimationControlListener {
    #[allow(clippy::too_many_arguments)] // Original listener constructor and implicit outer reference.
    fn new(outer: &Arc<InsetsController>, show: bool, callbacks: bool, types: i32,
        behavior: i32, disable: bool, bottom: i32, logging: Option<Arc<dyn ControlListener>>)
        -> Arc<Self> {
        // Original field initializer precedes constructor assignments. The
        // ThreadLocal's initialValue is not executed here or on a UI substitute.
        let sf_key = Arc::new(SfHandlerKey);
        let duration = if types & IME != 0 {
            if callbacks { 285 } else { 200 }
        } else if behavior == 2 { if show { 275 } else { 340 } }
        else if show { 500 } else { 1500 };
        Arc::new_cyclic(|same| Self { same: same.clone(), outer: Arc::downgrade(outer),
            fields: Mutex::new(Fields { controller: None, animator: None }),
            show, has_animation_callbacks: callbacks, requested_types: types,
            behavior, duration, disable, floating_ime_bottom_inset: bottom, logging,
            jank_context: outer.animations.jank_context.clone(), sf_key })
    }
    fn actual_controller(&self) -> Arc<dyn AnimationRunner> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .controller.as_ref().and_then(Weak::upgrade)
            .expect("active original Running/queued frame retains same controller")
    }
    fn sf_animation_handler(&self) -> Result<Arc<AnimationHandler>, CallbackFailure> {
        let cached = SF_HANDLERS.with(|entries| {
            let entries = entries.borrow();
            entries.iter().find(|(key, _)| key.upgrade()
                .map_or(false, |key| Arc::ptr_eq(&key, &self.sf_key)))
                .map(|(_, handler)| handler.clone())
        });
        if let Some(handler) = cached { return Ok(handler); }
        let handler = AnimationHandler::new()?;
        handler.set_sf_provider()?;
        // Do not hold a ThreadLocal borrow across class initialization,
        // Choreographer construction, callbacks or final reference retirement.
        let retired = SF_HANDLERS.with(|entries| {
            let mut entries = entries.borrow_mut();
            let mut retired = Vec::new();
            let mut index = 0;
            while index < entries.len() {
                if entries[index].0.upgrade().is_none() { retired.push(entries.remove(index)); }
                else { index += 1; }
            }
            entries.push((Arc::downgrade(&self.sf_key), handler.clone()));
            retired
        });
        drop(retired);
        Ok(handler)
    }
    fn insets_interpolator(&self) -> Result<Interpolator, CallbackFailure> {
        let class = super::initialize_class()?;
        Ok(if self.requested_types & IME != 0 {
            if self.has_animation_callbacks { class.sync_ime.clone() }
            else if self.show { class.linear_out_slow_in.clone() }
            else { class.fast_out_linear_in.clone() }
        } else if self.behavior == 2 { class.system_bars_insets.clone() }
        else {
            let show = self.show;
            crate::native_interpolator_owner::functional(move |_| if show { 1.0 } else { 0.0 })
        })
    }
    fn alpha_interpolator(&self) -> Result<Interpolator, CallbackFailure> {
        let class = super::initialize_class()?;
        Ok(if self.requested_types & IME != 0 {
            if self.has_animation_callbacks { crate::native_interpolator_owner::functional(|_| 1.0) }
            else if self.show { crate::native_interpolator_owner::functional(|input| {
                let alpha = 2.0_f32 * input;
                // Java Math.min propagates NaN, unlike Rust f32::min.
                if alpha.is_nan() || alpha < 1.0 { alpha } else { 1.0 }
            }) } else { class.fast_out_linear_in.clone() }
        } else if self.behavior == 2 { crate::native_interpolator_owner::functional(|_| 1.0) }
        else if self.show { class.system_bars_alpha.clone() }
        else { class.system_bars_dim.clone() })
    }
    fn on_animation_finish(&self) -> Result<(), CallbackFailure> {
        self.actual_controller().internal_controller()
            .expect("original onReady receives InternalInsetsAnimationController").finish(self.show)
    }
}
impl ControlListener for InternalAnimationControlListener {
    fn on_ready(&self, controller: &Arc<dyn AnimationRunner>, types: i32)
        -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .controller = Some(Arc::downgrade(controller));
        if let Some(logging) = &self.logging { logging.on_ready(controller, types)?; }
        if self.disable { self.on_animation_finish()?; return Ok(()); }
        let animator = ValueAnimator::of_float_pair(0.0, 1.0);
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).animator, Some(animator));
        drop(retired);
        // Keep the original member rereads: a logging/listener reentry may
        // replace fields. No guard spans animator or controller virtual calls.
        let animator = || self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animator.clone().ok_or_else(native_throwable_sdk::null_pointer_failure);
        animator()?.set_duration(self.duration)?;
        animator()?.set_interpolator(Some(crate::native_interpolator_owner::linear()));
        let actual = controller.internal_controller().expect("original internal controller interface");
        let hidden = actual.hidden_state_insets();
        let hidden = if actual.has_zero_insets_ime() {
            Insets::of(hidden.left, hidden.top, hidden.right, self.floating_ime_bottom_inset)
        } else { hidden };
        let start = if self.show { hidden.clone() } else { actual.shown_state_insets() };
        let end = if self.show { actual.shown_state_insets() } else { hidden };
        let insets_interpolator = self.insets_interpolator()?;
        let alpha_interpolator = self.alpha_interpolator()?;
        animator()?.add_update_listener(Arc::new(Update { controller: Arc::downgrade(controller),
            start, end, show: self.show, insets_interpolator, alpha_interpolator }));
        animator()?.add_listener(Arc::new(Listener { listener: self.same.clone() }));
        if !self.has_animation_callbacks {
            // Receiver mAnimator is evaluated before ThreadLocal.get.
            let actual = animator()?;
            actual.set_animation_handler(Some(self.sf_animation_handler()?));
        }
        let outer = self.outer.upgrade().expect("same original queued/controller Root source");
        let animator = animator()?;
        let source = match outer.host.source_reference() {
            Ok(source) => source,
            Err(error) => return Err(error.clone()),
        };
        // Both exits retire these selected targets before their same-Root pair.
        match animator.start(&source) {
            Ok(()) => { drop((animator, outer, source)); Ok(()) },
            Err(error) => Err(error),
        }
    }
    fn on_finished(&self, controller: &Arc<dyn AnimationRunner>) -> Result<(), CallbackFailure> {
        if let Some(logging) = &self.logging { logging.on_finished(controller)?; }
        Ok(())
    }
    fn on_cancelled(&self, controller: Option<&Arc<dyn AnimationRunner>>) -> Result<(), CallbackFailure> {
        let animator = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).animator.clone();
        if let Some(animator) = animator { animator.cancel()?; }
        if let Some(logging) = &self.logging { logging.on_cancelled(controller)?; }
        Ok(())
    }
}
struct Update {
    controller: Weak<dyn AnimationRunner>,
    start: Arc<Insets>, end: Arc<Insets>, show: bool,
    insets_interpolator: Interpolator, alpha_interpolator: Interpolator,
}
impl AnimatorUpdateListener for Update {
    fn on_update(&self, animation: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        let raw = animation.animated_fraction();
        let alpha = if self.show { raw } else { 1.0 - raw };
        let fraction = self.insets_interpolator.get_interpolation(raw);
        let evaluate = |start: i32, end: i32|
            (start as f32 + fraction * end.wrapping_sub(start) as f32) as i32;
        let insets = Insets::of(evaluate(self.start.left, self.end.left),
            evaluate(self.start.top, self.end.top), evaluate(self.start.right, self.end.right),
            evaluate(self.start.bottom, self.end.bottom));
        let controller = self.controller.upgrade().expect("active original animation/Root source");
        controller.internal_controller().expect("original internal controller interface")
            .set_insets_and_alpha(Some(insets), self.alpha_interpolator.get_interpolation(alpha), raw)
    }
}
struct Listener { listener: Weak<InternalAnimationControlListener> }
impl Listener {
    fn actual(&self) -> Arc<InternalAnimationControlListener> {
        self.listener.upgrade().expect("original Running runner/active whole Root source")
    }
}
impl AnimatorListener for Listener {
    fn on_start(&self, _animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        let listener = self.actual();
        crate::native_ime_tracker_metrics::for_jank()?.on_request_animation(listener.jank_context.as_ref(),
            if listener.show { 0 } else { 1 }, !listener.has_animation_callbacks)
    }
    fn on_cancel(&self, _animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        crate::native_ime_tracker_metrics::for_jank()?.on_cancel_animation()
    }
    fn on_end(&self, _animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        self.actual().on_animation_finish()?;
        crate::native_ime_tracker_metrics::for_jank()?.on_finish_animation()
    }
}

// The same non-null resident anonymous mJankContext is shared by every listener,
// including system-bars animations. It never invents a null IME leash.
pub(super) struct ControllerJankContext { controller: Weak<InsetsController> }
impl ControllerJankContext {
    pub(super) fn new(controller: Weak<InsetsController>) -> Arc<Self> { Arc::new(Self { controller }) }
    fn controller(&self) -> Arc<InsetsController> {
        self.controller.upgrade().expect("active original listener Root source")
    }
}
impl crate::native_ime_tracker_metrics::InputMethodJankContext for ControllerJankContext {
    fn display_context(&self) -> Option<Arc<dyn crate::native_view::ViewContext>> {
        self.controller().host.root_view_context()
    }
    fn target_surface_control(&self) -> Option<Arc<crate::native_surface_control_client::SurfaceControl>> {
        self.controller().ime_source_consumer.get().expect("original final IME source")
            .control().and_then(|control| control.leash())
    }
    fn host_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.controller().host.root_view_context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.package_name()
    }
}

impl ControllerAnimations {
    pub(in crate::native_insets_controller) fn apply_animation(&self, types: i32, show: bool, from_ime: bool,
        stats_token: Option<Arc<crate::native_ime_tracker::Token>>) -> Result<(), CallbackFailure> {
        let controller = self.controller();
        let mut skip = false;
        if types & IME != 0 {
            let consumer = controller.ime_source_consumer.get().expect("original final IME consumer");
            if let Some(control) = consumer.control() {
                skip = control.get_and_clear_skip_animation_once() && show
                    && consumer.base().has_view_focus_when_window_focus_gain();
            }
        }
        if types == 0 {
            native_trace_client::async_trace_end(8, Some("IC.showRequestFromApi"), 0);
            if !from_ime { native_trace_client::async_trace_end(8, Some("IC.showRequestFromApiToImeReady"), 0); }
            return Ok(());
        }
        let callbacks = unsafe { controller.host.has_animation_callbacks()? };
        let behavior = controller.host.system_bars_behavior();
        let disabled = skip || self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animations_disabled;
        let bottom = unsafe { controller.host.dip_to_px(-80)? };
        let logging = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .logging_listener.clone();
        let listener = InternalAnimationControlListener::new(&controller, show, callbacks,
            types, behavior, disabled, bottom, logging);
        let duration = listener.duration;
        let interpolator = listener.insets_interpolator()?;
        self.system_control_animation_unchecked(types, listener, None, from_ime, duration,
            Some(interpolator), if show { 0 } else { 1 }, if show { 0 } else { 1 },
            !callbacks, stats_token)
    }
}
