// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LightBarTransitionsController's original display, app transition and doze ordering.
use crate::{
    command_queue::{CommandCallback, CommandQueue},
    concurrency::executor_impl::{ExecutionToken, ExecutorImpl, Runnable},
};
use native_application_abi::SourceBinding;
use native_handler_runtime::{CallbackFailure, MessageQueue};
use native_interpolator_client::Interpolator;
use native_system_clock_client::uptime_millis;
use native_throwable_sdk::null_pointer_failure;
use native_value_animator_client::{ValueAnimator, ValueUpdateListener};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

#[derive(Clone, Copy)]
struct DeferredTransition {
    start: i64,
    duration: i64,
}

struct Fields {
    intensity: f32,
    next_intensity: f32,
    doze_amount: f32,
    pending: bool,
    pending_intensity: Option<f32>,
    deferred: Option<DeferredTransition>,
    reset: Option<Weak<ExecutionToken>>,
    animator: Option<ValueAnimator>,
}

/// The original KeyguardStateController's going-away query and status-bar doze amount.
/// Callers supply these from the existing owners for their actual SystemUI display.
pub trait TransitionState: Send + Sync {
    fn keyguard_going_away(&self) -> bool;
    fn doze_amount(&self) -> f32;
    /// Original BiometricUnlockController mode allows tint animation outside wake-and-unlock.
    fn animate_tint_change(&self) -> bool;
}

/// The status-bar and navigation-bar owners implement their own original tint target.
pub trait DarkIntensityApplier: Send + Sync {
    fn apply_dark_intensity(&self, intensity: f32) -> Result<(), CallbackFailure>;
    fn tint_animation_duration(&self) -> i64;
}

/// One transition controller per original tint target. Pending Handler and animation
/// work roots the Application through its own Framework queues.
pub struct LightBarTransitionsController {
    fields: Mutex<Fields>,
    display: i32,
    applier: Arc<dyn DarkIntensityApplier>,
    state: Arc<dyn TransitionState>,
    source: SourceBinding,
    handler: Arc<ExecutorImpl>,
    callback: Arc<dyn CommandCallback>,
    command_queue: Weak<CommandQueue>,
}

struct AppTransitionCallback(Weak<LightBarTransitionsController>);

impl LightBarTransitionsController {
    /// Original controller bound to the display, its CommandQueue and MAIN Handler.
    pub fn new(display: i32, applier: Arc<dyn DarkIntensityApplier>, state: Arc<dyn TransitionState>,
        command_queue: &Arc<CommandQueue>, queue: &MessageQueue, source: SourceBinding)
        -> Result<Arc<Self>, CallbackFailure> {
        let doze_amount = state.doze_amount();
        let value = Arc::new_cyclic(|same| Self {
            fields: Mutex::new(Fields {
                intensity: 0.0, next_intensity: 0.0, doze_amount, pending: false,
                pending_intensity: None, deferred: None, reset: None, animator: None,
            }),
            display, applier, state,
            handler: ExecutorImpl::new(queue, source.clone()),
            source,
            callback: Arc::new(AppTransitionCallback(same.clone())),
            command_queue: Arc::downgrade(command_queue),
        });
        command_queue.add_callback(value.callback.clone())?;
        Ok(value)
    }

    fn lock(&self) -> MutexGuard<'_, Fields> {
        self.fields.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_icons_dark(self: &Arc<Self>, dark: bool, animate: bool) -> Result<(), CallbackFailure> {
        let target = if dark { 1.0 } else { 0.0 };
        if !animate {
            self.set_intensity(target)?;
            self.lock().next_intensity = target;
            return Ok(());
        }
        let deferred = {
            let mut fields = self.lock();
            if fields.pending {
                fields.pending_intensity = Some(target);
                return Ok(());
            }
            fields.deferred
        };
        if let Some(deferred) = deferred {
            self.animate_tint(target, deferred.start.saturating_sub(uptime_millis()).max(0), deferred.duration)
        } else {
            self.animate_tint(target, 0, self.applier.tint_animation_duration())
        }
    }

    fn animate_tint(self: &Arc<Self>, target: f32, delay: i64, duration: i64)
        -> Result<(), CallbackFailure> {
        let previous = {
            let fields = self.lock();
            if fields.next_intensity == target { return Ok(()); }
            fields.animator.clone()
        };
        if let Some(previous) = previous {
            previous.cancel()?;
        }
        let from = {
            let mut fields = self.lock();
            fields.next_intensity = target;
            fields.intensity
        };
        let animator = ValueAnimator::of_float_pair(from, target)?;
        let owner = Arc::downgrade(self);
        animator.add_update_listener(ValueUpdateListener::shared(Arc::new(move |animator: &ValueAnimator| {
            if let Some(owner) = owner.upgrade() {
                owner.set_intensity(animator.animated_value()?)?;
            }
            Ok(())
        })))?;
        animator.set_duration(duration)?;
        animator.set_start_delay(delay)?;
        let interpolator = Interpolator::cubic(0.0, 0.0, 0.2, 1.0).map_err(CallbackFailure::new)?;
        animator.set_interpolator(Some(&interpolator))?;
        self.lock().animator = Some(animator.clone());
        let source = self.source.rooted().ok_or_else(null_pointer_failure)?;
        animator.start(&source, &self.source)
    }

    fn set_intensity(&self, intensity: f32) -> Result<(), CallbackFailure> {
        let applied = {
            let mut fields = self.lock();
            fields.intensity = intensity;
            intensity + fields.doze_amount * (0.0 - intensity)
        };
        self.applier.apply_dark_intensity(applied)
    }

    pub fn on_doze_amount_changed(&self, eased: f32) -> Result<(), CallbackFailure> {
        let intensity = {
            let mut fields = self.lock();
            fields.doze_amount = eased;
            fields.intensity
        };
        self.set_intensity(intensity)
    }

    pub fn save_intensity(&self) -> Result<f32, CallbackFailure> {
        let (animator, current, next) = {
            let fields = self.lock();
            (fields.animator.clone(), fields.intensity, fields.next_intensity)
        };
        if let Some(animator) = animator {
            if animator.is_running()? { return Ok(next); }
        }
        Ok(current)
    }

    pub fn restore_intensity(&self, intensity: f32) -> Result<(), CallbackFailure> {
        self.set_intensity(intensity)?;
        self.lock().next_intensity = intensity;
        Ok(())
    }

    fn transition_pending(&self, display: i32, forced: bool) {
        if self.display == display && (forced || !self.state.keyguard_going_away()) {
            self.lock().pending = true;
        }
    }

    fn transition_cancelled(self: &Arc<Self>, display: i32) -> Result<(), CallbackFailure> {
        if self.display != display { return Ok(()); }
        let target = {
            let mut fields = self.lock();
            if !fields.pending { return Ok(()); }
            fields.pending_intensity.take()
        };
        if let Some(target) = target {
            self.animate_tint(target, 0, self.applier.tint_animation_duration())?;
        }
        self.lock().pending = false;
        Ok(())
    }

    fn transition_starting(self: &Arc<Self>, display: i32, start: i64, duration: i64, forced: bool)
        -> Result<(), CallbackFailure> {
        if self.display != display || !forced && self.state.keyguard_going_away() { return Ok(()); }
        let target = {
            let mut fields = self.lock();
            if !fields.pending { return Ok(()); }
            fields.pending_intensity.take()
        };
        if let Some(target) = target {
            self.animate_tint(target, start.saturating_sub(uptime_millis()).max(0), duration)?;
        } else {
            let previous = {
                let mut fields = self.lock();
                fields.deferred = Some(DeferredTransition { start, duration });
                fields.reset.take()
            };
            if let Some(reset) = previous.and_then(|weak| weak.upgrade()) { reset.run()?; }
            let weak = Arc::downgrade(self);
            let callback = Runnable::new(move || {
                if let Some(same) = weak.upgrade() {
                    let mut fields = same.lock();
                    fields.deferred = None;
                    fields.reset = None;
                }
                Ok(())
            });
            let reset = self.handler.execute_delayed(callback, start.saturating_sub(uptime_millis()))?;
            self.lock().reset = Some(Arc::downgrade(&reset));
        }
        self.lock().pending = false;
        Ok(())
    }

    /// The owner ends pending work alongside unregistering the original callback.
    pub fn destroy(&self) -> Result<(), CallbackFailure> {
        if let Some(queue) = self.command_queue.upgrade() { queue.remove_callback(&self.callback); }
        let (reset, animator) = {
            let mut fields = self.lock();
            fields.pending = false;
            fields.pending_intensity = None;
            fields.deferred = None;
            (fields.reset.take(), fields.animator.take())
        };
        if let Some(reset) = reset.and_then(|weak| weak.upgrade()) { reset.run()?; }
        if let Some(animator) = animator { animator.cancel()?; }
        Ok(())
    }
}

impl CommandCallback for AppTransitionCallback {
    fn app_transition_pending(&self, display: i32, forced: bool) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() { owner.transition_pending(display, forced); }
        Ok(())
    }
    fn app_transition_cancelled(&self, display: i32) -> Result<(), CallbackFailure> {
        match self.0.upgrade() {
            Some(owner) => owner.transition_cancelled(display),
            None => Ok(()),
        }
    }
    fn app_transition_starting(&self, display: i32, start: i64, duration: i64, forced: bool)
        -> Result<(), CallbackFailure> {
        match self.0.upgrade() {
            Some(owner) => owner.transition_starting(display, start, duration, forced),
            None => Ok(()),
        }
    }
}
