// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InsetsResizeAnimationRunner. Its copied source states and animation
//! remain the same objects passed by the Controller's traversal. No surface is
//! synthesized: this original runner changes only the callback InsetsState.
use crate::native_insets_controller::{InsetsController, animation::{AnimationRunner, InternalAnimationController}};
use crate::native_graphics_insets::Insets;
use native_handler_runtime::CallbackFailure;
use crate::native_insets_state::InsetsState;
use crate::native_rect::Rect;
use crate::native_value_animator::{AnimatorListener, AnimatorUpdateListener, ValueAnimator};
use crate::native_window_insets_animation::{Bounds, WindowInsetsAnimation};
use std::sync::{Arc, Mutex, Weak};

struct Fields {
    animator: Option<Arc<ValueAnimator>>,
    cancelled: bool,
    finished: bool,
}
pub(in crate::native_insets_controller) struct InsetsResizeAnimationRunner {
    same: Weak<Self>,
    from_state: InsetsState,
    to_state: Option<Arc<Mutex<InsetsState>>>,
    types: i32,
    animation: Arc<WindowInsetsAnimation>,
    controller: Weak<InsetsController>,
    fields: Mutex<Fields>,
}
impl InsetsResizeAnimationRunner {
    pub(in crate::native_insets_controller) fn new(frame: Rect, from_state: InsetsState, to_state: Option<Arc<Mutex<InsetsState>>>,
        types: i32, controller: &Arc<InsetsController>) -> Result<Arc<Self>, CallbackFailure> {
        let animation = WindowInsetsAnimation::new(types,
            Some(crate::native_insets_controller::animation::initialize_class()?.resize.clone()), 300);
        animation.set_alpha(1.0);
        let runner = Arc::new_cyclic(|same| Self { same: same.clone(),
            from_state, to_state, types, animation, controller: Arc::downgrade(controller),
            fields: Mutex::new(Fields { animator: None, cancelled: false, finished: false }) });
        let from = Insets::of_array(runner.from_state.calculate_insets(frame, types, false));
        // A cancellation callback may have reentered the resident traversal
        // and reset its mToState. The original constructor commits its fields
        // and computes fromInsets before dereferencing that nullable argument.
        let to = Insets::of_array(runner.to_state.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .calculate_insets(frame, types, false));
        let bounds = Bounds::new(Some(Insets::min(&from, &to)), Some(Insets::max(&from, &to)));
        let actual: Arc<dyn AnimationRunner> = runner.clone();
        // The real constructor calls startAnimation BEFORE the controller adds
        // its RunningAnimation. A prepare failure does not publish that entry.
        controller.animations.start_animation(actual, runner.clone(), types,
            runner.animation.clone(), bounds)?;
        Ok(runner)
    }
    fn controller(&self) -> Arc<InsetsController> {
        self.controller.upgrade().expect("active original resize whole Root source")
    }
    pub(in crate::native_insets_controller) fn on_ready(&self) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cancelled {
            return Ok(());
        }
        let animator = ValueAnimator::of_float_pair(0.0, 1.0);
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).animator, Some(animator.clone()));
        drop(previous);
        animator.set_duration(self.animation.duration_millis())?;
        animator.add_update_listener(Arc::new(ResizeUpdate { runner: self.same.clone() }));
        animator.add_listener(Arc::new(ResizeEnd { runner: self.same.clone() }));
        // Original animator keeps its default accelerate/decelerate curve;
        // WindowInsetsAnimation's independent resize interpolator is linear.
        let controller = self.controller();
        let source = match controller.host.source_reference() {
            Ok(source) => source,
            Err(error) => return Err(error.clone()),
        };
        // Both exits retire these selected targets before their same-Root pair.
        match animator.start(&source) {
            Ok(()) => { drop((animator, controller, source)); Ok(()) },
            Err(error) => Err(error),
        }
    }
    fn update_fraction(&self, animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        self.animation.set_fraction(animator.animated_fraction());
        let actual: Arc<dyn AnimationRunner> = self.same.upgrade().expect("active resize runner");
        self.controller().animations.schedule_apply_change_insets(&actual)
    }
    fn animation_ended(&self) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).finished = true;
        let actual: Arc<dyn AnimationRunner> = self.same.upgrade().expect("active resize runner");
        self.controller().animations.schedule_apply_change_insets(&actual)
    }
}
impl AnimationRunner for InsetsResizeAnimationRunner {
    fn types(&self) -> i32 { self.types }
    fn controlling_types(&self) -> i32 { self.types }
    fn animation(&self) -> Arc<WindowInsetsAnimation> { self.animation.clone() }
    fn animation_type(&self) -> i32 { 3 }
    fn is_cancelled(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cancelled
    }
    fn stats_token(&self) -> Option<Arc<crate::native_ime_tracker::Token>> { None }
    fn internal_controller(&self) -> Option<&dyn InternalAnimationController> { Some(self) }
    fn cancel(&self) -> Result<(), CallbackFailure> {
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.cancelled || fields.finished { return Ok(()); }
            fields.cancelled = true;
        }
        let animator = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animator.clone();
        if let Some(animator) = animator { animator.cancel()?; }
        Ok(())
    }
    // The original Resize class implements both these methods with empty bodies.
    fn notify_control_revoked(&self, _types: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn update_surface_position(&self, _controller: &InsetsController)
        -> Result<(), CallbackFailure> { Ok(()) }
}
impl InternalAnimationController for InsetsResizeAnimationRunner {
    // The original Resize class implements the public control methods with
    // these exact NONE/zero/false values and empty setter/finish bodies.
    fn hidden_state_insets(&self) -> Arc<Insets> { Insets::none() }
    fn shown_state_insets(&self) -> Arc<Insets> { Insets::none() }
    fn current_insets(&self) -> Arc<Insets> { Insets::none() }
    fn current_fraction(&self) -> f32 { 0.0 }
    fn current_alpha(&self) -> f32 { 0.0 }
    fn has_zero_insets_ime(&self) -> bool { false }
    fn is_finished(&self) -> bool { false }
    fn set_insets_and_alpha(&self, _insets: Option<Arc<Insets>>, _alpha: f32,
        _fraction: f32) -> Result<(), CallbackFailure> { Ok(()) }
    fn finish(&self, _shown: bool) -> Result<(), CallbackFailure> { Ok(()) }
    fn set_ready_dispatched(&self, _dispatched: bool) {}
    fn apply_change_insets(&self, out: &mut InsetsState) -> Result<bool, CallbackFailure> {
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).cancelled {
            return Ok(false);
        }
        let fraction = self.animation.interpolated_fraction();
        // InsetsState.traverse matches in ascending source ID. Copy only the
        // original newly constructed source's id/type/frame/visible fields.
        for index in 0..self.from_state.source_size() {
            let from = self.from_state.source_at(index);
            let id = unsafe { crate::native_insets_source::source_id(from.as_handle()) };
            // Retain the same source allocation, not a copy of its mutable
            // fields. Release the temporary storage guard before source reads
            // and the original outState insertion/notification callbacks.
            let to = self.to_state.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .lock().unwrap_or_else(std::sync::PoisonError::into_inner).peek_source(id).cloned();
            let Some(to) = to else { continue; };
            let first = unsafe { crate::native_insets_source::source_frame(from.as_handle()) };
            let second = unsafe { crate::native_insets_source::source_frame(to.as_handle()) };
            let frame: [i32; 4] = std::array::from_fn(|axis|
                (first[axis] as f32 + fraction * second[axis].wrapping_sub(first[axis]) as f32) as i32);
            let source = crate::native_insets_source_client::InsetsSource::new(id, from.source_type());
            source.set_frame(frame[0], frame[1], frame[2], frame[3]);
            unsafe { crate::native_insets_source::source_set_visible(source.as_handle(),
                crate::native_insets_source::source_is_visible(to.as_handle())); }
            out.add_source(source);
        }
        if self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).finished {
            let actual: Arc<dyn AnimationRunner> = self.same.upgrade().expect("active resize runner");
            self.controller().animations.notify_finished(&actual, true)?;
        }
        Ok(self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).finished)
    }
}
struct ResizeUpdate { runner: Weak<InsetsResizeAnimationRunner> }
impl AnimatorUpdateListener for ResizeUpdate {
    fn on_update(&self, animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        self.runner.upgrade().expect("registered animation retains original running runner")
            .update_fraction(animator)
    }
}
struct ResizeEnd { runner: Weak<InsetsResizeAnimationRunner> }
impl AnimatorListener for ResizeEnd {
    // Original AnimatorListenerAdapter's two inherited empty methods.
    fn on_start(&self, _animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_cancel(&self, _animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_end(&self, _animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        self.runner.upgrade().expect("registered animation retains original running runner")
            .animation_ended()
    }
}
