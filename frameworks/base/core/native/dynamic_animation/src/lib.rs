// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/dynamicanimation/animation/DynamicAnimation.java
// Copyright (C) 2022 The Android Open Source Project

//! Original DynamicAnimation/SpringAnimation path used by BackProgressAnimator.
//! Timing, TLS, callback registration and duration scale remain with their original owners.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_animation_handler::{AnimationFrameCallback, AnimationHandler};
use native_application_abi::SourceLease;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};
mod spring_force;
pub use spring_force::SpringForce;

/// Original FloatProperty identity and target, not a new animation authority.
pub trait FloatProperty: Send + Sync {
    /// A queued/active animation retains this same target and any component/image it needs.
    fn retain_target(&self) -> Result<SourceLease, CallbackFailure>;
    /// Original FloatProperty.get, on the actual animation's owner.
    /// # Safety
    /// Retain the same target/component and run on its original animation Looper.
    unsafe fn get(&self) -> Result<f32, CallbackFailure>;
    /// Original FloatProperty.setValue, before update/end listeners.
    /// # Safety
    /// Same target/component and original animation Looper as get.
    unsafe fn set(&self, value: f32) -> Result<(), CallbackFailure>;
}

/// Original DynamicAnimation.OnAnimationEndListener.
pub trait EndListener: Send + Sync {
    /// Keeps the same callback and its code/image alive until all invocation/release returns.
    fn retain_callback(&self) -> Result<SourceLease, CallbackFailure>;
    /// Original live-list listener call, outside short field guards.
    /// # Safety
    /// Run on this animation's original owner, with its same callback lease retained.
    unsafe fn on_animation_end(&self, animation: &Arc<SpringAnimation>, canceled: bool,
        value: f32, velocity: f32) -> Result<(), CallbackFailure>;
}
#[derive(Clone)]
struct ListenerEntry {
    listener: Arc<dyn EndListener>,
    // Last callback/code release must finish before this independent outer root retires.
    _source: SourceLease,
}
fn same_end_listener(left: &Arc<dyn EndListener>, right: &Arc<dyn EndListener>) -> bool {
    // Original object identity is the complete allocation, not a trait vtable address.
    std::ptr::eq(Arc::as_ptr(left).cast::<()>(), Arc::as_ptr(right).cast::<()>())
}
struct Fields {
    velocity: f32,
    value: f32,
    start_value_is_set: bool,
    running: bool,
    max_value: f32,
    min_value: f32,
    last_frame_time: i64,
    min_visible_change: f32,
    end_listeners: Vec<Option<ListenerEntry>>,
    spring: Option<Arc<Mutex<SpringForce>>>,
    pending_position: f32,
    end_requested: bool,
}

/// Same original SpringAnimation allocation and its inherited DynamicAnimation fields.
pub struct SpringAnimation {
    property: Arc<dyn FloatProperty>,
    fields: Mutex<Fields>,
    same: Weak<Self>,
    // The registration's inward edge is weak. The queued/active callback instead retains
    // the whole same Spring/target, so Spring -> registration cannot form a strong cycle.
    frame: Mutex<Weak<SpringFrame>>,
}
struct SpringFrame {
    animation: Arc<SpringAnimation>,
    _target: SourceLease,
}
impl AnimationFrameCallback for SpringFrame {
    // DynamicAnimation implements this callback, but does not extend Animator.
    fn animator(&self) -> Option<&dyn crate::native_animator::Animator> { None }
    fn do_animation_frame(&self, time: i64) -> Result<bool, CallbackFailure> {
        // Only this private adapter is published by unsafe start to the original thread's
        // AnimationHandler. It is not a safe public route to main-local target callbacks.
        unsafe { self.animation.do_animation_frame(time) }
    }
    fn commit_animation_frame(&self, time: i64) -> Result<(), CallbackFailure> {
        unsafe { self.animation.do_animation_frame(time).map(|_| ()) }
    }
}

impl SpringAnimation {
    /// Original DynamicAnimation(object, FloatProperty) followed by SpringAnimation fields.
    /// BackProgressAnimator's custom property takes the original one-pixel visible threshold.
    /// This constructor neither creates an AnimationHandler nor registers a frame callback.
    pub fn new_float_property(property: Arc<dyn FloatProperty>) -> Arc<Self> {
        Arc::new_cyclic(|same| Self { property, same: same.clone(),
            fields: Mutex::new(Fields { velocity: 0.0, value: f32::MAX,
                start_value_is_set: false, running: false, max_value: f32::MAX,
                min_value: -f32::MAX, last_frame_time: 0, min_visible_change: 1.0,
                end_listeners: Vec::new(), spring: None, pending_position: f32::MAX,
                end_requested: false }), frame: Mutex::new(Weak::new()) })
    }

    /// Original same SpringForce assignment; no force state is copied.
    pub fn set_spring(&self, spring: Option<Arc<Mutex<SpringForce>>>) {
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).spring, spring);
        drop(previous);
    }

    /// Original DynamicAnimation.mRunning on this same allocation.
    pub fn is_running(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).running
    }

    /// Original damping-only query. A null Spring keeps the original NPE point.
    pub fn can_skip_to_end(&self) -> Result<bool, CallbackFailure> {
        let spring = self.spring()?;
        let damping = spring.lock().unwrap_or_else(std::sync::PoisonError::into_inner).damping_ratio;
        Ok(damping > 0.0)
    }

    fn spring(&self) -> Result<Arc<Mutex<SpringForce>>, CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).spring.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn frame(&self) -> Result<Arc<SpringFrame>, CallbackFailure> {
        if let Some(frame) = self.frame.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).upgrade() { return Ok(frame); }
        let target = self.property.retain_target()?;
        let frame = Arc::new(SpringFrame { animation: self.same.upgrade()
            .expect("active same SpringAnimation allocation"), _target: target });
        *self.frame.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::downgrade(&frame);
        Ok(frame)
    }

    /// # Safety
    /// Invoke on the target's actual original animation owner, retaining its whole component.
    /// Every resulting original AnimationHandler pulse must stay on this same Looper.
    pub unsafe fn animate_to_final_position(&self, position: f32) -> Result<(), CallbackFailure> {
        if self.is_running() {
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_position = position;
            return Ok(());
        }
        let spring = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.spring.get_or_insert_with(|| Arc::new(Mutex::new(
                SpringForce::with_final_position(position)))).clone()
        };
        spring.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_final_position(position);
        self.start()
    }

    /// Original sanityCheck -> threshold -> DynamicAnimation.start sequence.
    /// # Safety
    /// Same target/component and original animation Looper as animate_to_final_position.
    pub unsafe fn start(&self) -> Result<(), CallbackFailure> {
        let (spring, minimum, maximum, threshold) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.spring.clone(), fields.min_value, fields.max_value, fields.min_visible_change * 0.75)
        };
        let spring = spring.ok_or_else(|| unsupported(
            "Incomplete SpringAnimation: Either final position or a spring force needs to be set."))?;
        {
            let mut force = spring.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let final_position = f64::from(force.final_position());
            if final_position > f64::from(maximum) {
                return Err(unsupported("Final position of the spring cannot be greater than the max value."));
            } else if final_position < f64::from(minimum) {
                return Err(unsupported("Final position of the spring cannot be less than the min value."));
            }
            force.set_value_threshold(f64::from(threshold));
        }
        current_looper_thread()?;
        if self.is_running() { return Ok(()); }
        let read_start_value = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.running = true;
            !fields.start_value_is_set
        };
        if read_start_value {
            let value = self.property.get()?;
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value = value;
        }
        {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.value > fields.max_value || fields.value < fields.min_value {
                return Err(illegal_argument("Starting value need to be in between min value and max value"));
            }
        }
        let handler = AnimationHandler::get_instance()?;
        let frame = self.frame()?;
        handler.add_animation_frame_callback(frame.clone(), 0, Some(&frame._target))
    }

    /// Original skip is a request, not immediate end/listener dispatch.
    /// # Safety
    /// Same original animation owner/target lease as start.
    pub unsafe fn skip_to_end(&self) -> Result<(), CallbackFailure> {
        if !self.can_skip_to_end()? {
            return Err(unsupported("Spring animations can only come to an end when there is damping"));
        }
        current_looper_thread()?;
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.running { fields.end_requested = true; }
        Ok(())
    }

    /// Original cancel ends first, then commits/clears pending final position.
    /// # Safety
    /// Same original animation owner, with all callbacks and whole target retained.
    pub unsafe fn cancel(&self) -> Result<(), CallbackFailure> {
        current_looper_thread()?;
        if self.is_running() { self.end_animation(true)?; }
        let pending = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_position;
        if pending != f32::MAX {
            let spring = {
                let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.spring.get_or_insert_with(|| Arc::new(Mutex::new(
                    SpringForce::with_final_position(pending)))).clone()
            };
            spring.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_final_position(pending);
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).pending_position = f32::MAX;
        }
        Ok(())
    }

    /// Original listener identity and live list. This is not a snapshot callback registry.
    pub fn add_end_listener(&self, listener: Arc<dyn EndListener>) -> Result<(), CallbackFailure> {
        let present = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .end_listeners.iter().flatten().any(|entry| same_end_listener(&entry.listener, &listener));
        if present { return Ok(()); }
        let source = listener.retain_callback()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .end_listeners.push(Some(ListenerEntry { listener, _source: source }));
        Ok(())
    }

    /// Original removeEntry writes null and postpones list compaction until iteration ends.
    pub fn remove_end_listener(&self, listener: &Arc<dyn EndListener>) {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.end_listeners.iter().position(|entry| entry.as_ref()
                .map_or(false, |entry| same_end_listener(&entry.listener, listener)))
                .and_then(|index| fields.end_listeners[index].take())
        };
        drop(retired);
    }

    unsafe fn do_animation_frame(&self, time: i64) -> Result<bool, CallbackFailure> {
        let first_value = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.last_frame_time == 0 {
                fields.last_frame_time = time;
                Some(fields.value)
            } else { None }
        };
        if let Some(value) = first_value { self.property.set(value)?; return Ok(false); }
        let elapsed = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let elapsed = time.wrapping_sub(fields.last_frame_time);
            fields.last_frame_time = time;
            elapsed
        };
        let scale = crate::native_value_animator::duration_scale();
        // Java promotes long to float in deltaT / durationScale, then saturating float-to-long.
        let elapsed = if scale == 0.0 { i64::from(i32::MAX) } else { (elapsed as f32 / scale) as i64 };
        let finished = self.update_value_and_velocity(elapsed)?;
        let value = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.value = java_max(java_min(fields.value, fields.max_value), fields.min_value);
            fields.value
        };
        self.property.set(value)?;
        if finished { self.end_animation(false)?; }
        Ok(finished)
    }

    fn update_value_and_velocity(&self, elapsed: i64) -> Result<bool, CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let spring = fields.spring.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut spring = spring.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.end_requested {
            if fields.pending_position != f32::MAX {
                spring.set_final_position(fields.pending_position);
                fields.pending_position = f32::MAX;
            }
            fields.value = spring.final_position();
            fields.velocity = 0.0;
            fields.end_requested = false;
            return Ok(true);
        }
        let (value, velocity) = if fields.pending_position != f32::MAX {
            let (value, velocity) = spring.update_values(f64::from(fields.value),
                f64::from(fields.velocity), elapsed / 2)?;
            spring.set_final_position(fields.pending_position);
            fields.pending_position = f32::MAX;
            spring.update_values(f64::from(value), f64::from(velocity), elapsed / 2)?
        } else {
            spring.update_values(f64::from(fields.value), f64::from(fields.velocity), elapsed)?
        };
        fields.value = java_min(java_max(value, fields.min_value), fields.max_value);
        fields.velocity = velocity;
        if spring.is_at_equilibrium(fields.value, fields.velocity) {
            fields.value = spring.final_position();
            fields.velocity = 0.0;
            return Ok(true);
        }
        Ok(false)
    }

    unsafe fn end_animation(&self, canceled: bool) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).running = false;
        let handler = AnimationHandler::get_instance()?;
        let frame = self.frame()?;
        let callback: Arc<dyn AnimationFrameCallback> = frame;
        // Independent root survives removal through all listener calls and their releases.
        let _target = handler.callback_source(&callback);
        handler.remove_callback(&callback);
        {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.last_frame_time = 0;
            fields.start_value_is_set = false;
        }
        let animation = self.same.upgrade().expect("active same SpringAnimation receiver");
        let mut index = 0;
        loop {
            let (entry, value, velocity) = {
                let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if index >= fields.end_listeners.len() { break; }
                (fields.end_listeners[index].clone(), fields.value, fields.velocity)
            };
            if let Some(entry) = entry {
                entry.listener.on_animation_end(&animation, canceled, value, velocity)?;
            }
            index += 1;
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .end_listeners.retain(Option::is_some);
        Ok(())
    }
}

fn current_looper_thread() -> Result<(), CallbackFailure> {
    // DynamicAnimation's actual isCurrentThread is Thread.currentThread()==
    // Looper.myLooper().getThread(), NOT a main-thread check or handler-owner policy.
    // The shared owner only publishes the current thread's own Looper in its TLS.
    native_handler_runtime::Looper::current_queue()
        .ok_or_else(native_throwable_sdk::null_pointer_failure).map(|_| ())
}
fn java_min(left: f32, right: f32) -> f32 {
    if left.is_nan() { left } else if right.is_nan() { right }
    else if left == 0.0 && right == 0.0 {
        if left.is_sign_negative() || right.is_sign_negative() { -0.0 } else { 0.0 }
    } else if left <= right { left } else { right }
}
fn java_max(left: f32, right: f32) -> f32 {
    if left.is_nan() { left } else if right.is_nan() { right }
    else if left == 0.0 && right == 0.0 {
        if !left.is_sign_negative() || !right.is_sign_negative() { 0.0 } else { -0.0 }
    } else if left >= right { left } else { right }
}
pub(in crate::native_dynamic_animation) fn illegal_argument(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.to_utf16_vec()))
}
fn unsupported(message: &str) -> CallbackFailure {
    native_throwable_sdk::unsupported_operation_message(Some(&message.to_utf16_vec()))
}
