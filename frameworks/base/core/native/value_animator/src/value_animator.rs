// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/animation/ValueAnimator.java
// Copyright (C) 2010 The Android Open Source Project

//! Original ValueAnimator shared forward timing, including the XML repeat consumer.
//! ViewPropertyAnimator drives this real owner; no View-local timer or duration-scale copy.
#[cfg(native_framework_libcore)]
use crate::native_trace_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_animation_handler::{AnimationFrameCallback, AnimationHandler};
use crate::native_interpolator_owner::{shared_accelerate_decelerate, shared_linear, SharedInterpolator};
use crate::native_value_animator::animator_inflater::{PropertyValue, PropertyValuesHolder};
use native_application_abi::SourceLease;
use native_handler_runtime::{CallbackFailure, Looper};
use native_interpolator_client::Interpolator;
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, Weak};

const TRACE_TAG_VIEW: u64 = 1 << 3;
static DEFAULT_INTERPOLATOR: OnceCell<SharedInterpolator> = OnceCell::new();

// ObjectAnimator's inherited constructor reads this same original process default.
fn default_interpolator() -> SharedInterpolator {
    DEFAULT_INTERPOLATOR.get_or_init(shared_accelerate_decelerate).clone()
}

/// Original AnimatorListener calls needed by this selected ViewPropertyAnimator path.
/// Implementations keep inward member edges weak; the active Frame registration roots
/// the original View/component before any listener is entered.
pub trait AnimatorListener: Send + Sync {
    /// Original start notification, before the initial zero-play-time update.
    fn on_start(&self, animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure>;
    /// Original cancellation notification, before end cleanup.
    fn on_cancel(&self, animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure>;
    /// Original end notification after running/started have been cleared.
    fn on_end(&self, animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure>;
    /// Original AnimatorListenerAdapter repeat body. Existing non-repeating listeners
    /// have no repeat producer; AnimatorSet's internal adapter also inherits this body.
    fn on_repeat(&self, _animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> { Ok(()) }
}

pub(in crate::native_value_animator) trait ValueAnimatorSubclass: Send + Sync {
    fn original_api_reference(&self)->Option<native_application_abi::Reference>{None}
    fn init_animation(&self) -> Result<(),CallbackFailure> { Ok(()) }
    fn clear_target(&self) -> Result<(),CallbackFailure> { Ok(()) }
    fn object_animator(&self) -> Option<Arc<dyn crate::native_animation_handler::ObjectAnimatorCallback>> { None }
    fn animated_value(&self) -> Option<crate::native_value_animator::animator_inflater::PropertyValue> { None }
    fn animate_value(&self, animator: &Arc<ValueAnimator>, fraction: f32) -> Result<(), CallbackFailure>;
}

/// Original ValueAnimator update-listener platform projection.
pub trait AnimatorUpdateListener: Send + Sync {
    /// Reads the same animator's already-published interpolated fraction/value.
    fn on_update(&self, animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure>;
}

#[derive(Clone)]
enum Values {
    Empty,
    FloatPair { start: f32, end: f32, animated: f32 },
    Holder(PropertyValuesHolder),
    Holders(Vec<PropertyValuesHolder>),
}

#[derive(Clone)]
struct Fields {
    duration: i64, start_delay: i64, duration_scale: f32,
    repeat_count: i32, repeat_mode: i32, self_pulse: bool,
    interpolator: SharedInterpolator,
    values: Values,
    changing_configurations: u32,
    seek_fraction: f32, overall_fraction: f32, current_fraction: f32,
    start_time: i64, last_frame_time: i64, first_frame_time: i64, pause_time: i64, resumed: bool,
    start_time_committed: bool, started: bool, paused: bool, running: bool,
    initialized: bool, end_requested: bool, start_listeners_called: bool,
    listeners: Option<Vec<Arc<dyn AnimatorListener>>>,
    update_listeners: Option<Vec<Arc<dyn AnimatorUpdateListener>>>,
    // The shared per-thread handler, erased at this owner edge so animator
    // holders' auto-trait proofs do not descend into the frame-callback state.
    animation_handler: Option<Arc<dyn std::any::Any + Send + Sync>>,
    subclass: Option<Weak<dyn ValueAnimatorSubclass>>,
}

/// The real ValueAnimator allocation. Its source is held only by resident registered/
/// active/commit roots, never a View→animator→View permanent member-reference cycle.
pub struct ValueAnimator {
    fields: Mutex<Fields>,
    same: Weak<Self>,
}

impl ValueAnimator {
    pub(in crate::native_value_animator) fn original_api_reference(&self)->Option<native_application_abi::Reference>{
        let subclass=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).subclass.clone();
        subclass.and_then(|subclass|subclass.upgrade()).and_then(|subclass|subclass.original_api_reference())
    }
    /// Original unscaled duration field, shared with the SurfaceAnimationRunner.
    pub fn duration(&self) -> i64 { self.fields.lock().unwrap().duration }

    /// Original ValueAnimator.overrideDurationScale; no validation or global write.
    pub fn override_duration_scale(&self, scale: f32) {
        self.fields.lock().unwrap().duration_scale = scale;
    }

    /// Original seek uses the unscaled duration, then the existing fraction path,
    /// including its evaluator/update callbacks and partial-state error prefix.
    pub fn set_current_play_time(self: &Arc<Self>, play_time: i64)
        -> Result<(), CallbackFailure> {
        let duration = self.duration();
        let fraction = if duration > 0 { play_time as f32 / duration as f32 } else { 1.0 };
        self.set_current_fraction(fraction)
    }

    /// Reads the same AnimationUtils TLS clock as frame dispatch. A zero scale
    /// uses the original getCurrentPlayTime-only divisor of one.
    pub fn get_current_play_time(&self) -> i64 {
        let (initialized, started, seek, duration, start) = {
            let f = self.fields.lock().unwrap();
            (f.initialized, f.started, f.seek_fraction, f.duration, f.start_time)
        };
        if !initialized || (!started && seek < 0.0) { return 0; }
        if seek >= 0.0 { return (duration as f32 * seek) as i64; }
        let mut scale = self.resolve_duration_scale();
        if scale == 0.0 { scale = 1.0; }
        (crate::native_animation_utils::current_animation_time_millis().wrapping_sub(start) as f32 / scale) as i64
    }
    pub(in crate::native_value_animator) fn start_delay(&self) -> i64 { self.fields.lock().unwrap().start_delay }
    /// Sets the delay used by the shared animator's first frame.
    pub fn set_start_delay(&self, delay: i64) {
        if delay < 0 {
            crate::native_log_output::warning(crate::native_log_output::MAIN, "ValueAnimator",
                "Start delay should always be non-negative");
        }
        self.fields.lock().unwrap().start_delay = delay.max(0);
    }
    pub(in crate::native_value_animator) fn repeat_count(&self) -> i32 { self.fields.lock().unwrap().repeat_count }
    pub(in crate::native_value_animator) fn set_repeat_count(&self, count: i32) { self.fields.lock().unwrap().repeat_count = count; }
    pub(in crate::native_value_animator) fn repeat_mode(&self) -> i32 { self.fields.lock().unwrap().repeat_mode }
    pub(in crate::native_value_animator) fn set_repeat_mode(&self, mode: i32) { self.fields.lock().unwrap().repeat_mode = mode; }
    pub(in crate::native_value_animator) fn interpolator(&self) -> SharedInterpolator { self.fields.lock().unwrap().interpolator.clone() }
    pub(in crate::native_value_animator) fn is_started(&self) -> bool { self.fields.lock().unwrap().started }
    pub(in crate::native_value_animator) fn is_initialized(&self) -> bool { self.fields.lock().unwrap().initialized }
    pub(in crate::native_value_animator) fn set_subclass(&self, subclass: Weak<dyn ValueAnimatorSubclass>) {
        self.fields.lock().unwrap().subclass = Some(subclass);
    }
    pub(in crate::native_value_animator) fn reset_initialized(&self) { self.fields.lock().unwrap().initialized = false; }
    pub(in crate::native_value_animator) fn remove_listener(&self, listener: &Arc<dyn AnimatorListener>) {
        let removed = {
            let mut fields = self.fields.lock().unwrap();
            fields.listeners.as_mut().and_then(|listeners| listeners.iter()
                .position(|item| std::ptr::eq(Arc::as_ptr(item).cast::<()>(),
                    Arc::as_ptr(listener).cast::<()>())).map(|index| listeners.remove(index)))
        };
        drop(removed);
    }
    pub(in crate::native_value_animator) fn total_duration(&self) -> i64 {
        let fields = self.fields.lock().unwrap();
        if fields.repeat_count == -1 { -1 } else {
            fields.start_delay.wrapping_add(fields.duration.wrapping_mul(
                i64::from(fields.repeat_count.wrapping_add(1))))
        }
    }
    /// Original ofFloat(1.0f)-shaped single-endpoint construction; its missing starting
    /// float keyframe is initialized to 0 by the original FloatKeyframeSet behavior.
    pub fn of_float(endpoint: f32) -> Arc<Self> {
        Self::of_float_pair(0.0, endpoint)
    }

    /// Original ofFloat(start, end) with two explicit float keyframes at fractions 0 and 1.
    /// AnimatorSet delay and InsetsResizeAnimationRunner share this same constructor,
    /// fields and process-default interpolator; no second animator/clock owner is made.
    pub fn of_float_pair(starting_value: f32, endpoint: f32) -> Arc<Self> {
        Self::with_values(Values::FloatPair { start: starting_value, end: endpoint, animated: 0.0 })
    }
    /// Original ofInt's two primitive keyframes.
    pub fn of_int_pair(start: i32, end: i32) -> Result<Arc<Self>, CallbackFailure> {
        let holder = PropertyValuesHolder::ints(None, &[start, end])?;
        Ok(Self::with_values(Values::Holder(holder)))
    }
    /// Original ValueAnimator.setIntValues(int...), preserving the other named holders.
    pub fn set_int_values(&self, values: &[i32]) -> Result<(), CallbackFailure> {
        if values.is_empty() { return Ok(()); }
        let holder = PropertyValuesHolder::ints(None, values)?;
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.initialized = false;
            match &mut fields.values {
                Values::Holder(current) => Values::Holder(current.replace_int_keyframes(holder)),
                Values::Holders(current) => Values::Holder(current[0].replace_int_keyframes(holder)),
                current => std::mem::replace(current, Values::Holder(holder)),
            }
        };
        drop(retired);
        Ok(())
    }

    pub(in crate::native_value_animator) fn new() -> Arc<Self> {
        Self::with_values(Values::Empty)
    }

    pub(in crate::native_value_animator) fn set_value_holder(&self, holder: PropertyValuesHolder) {
        self.replace_values(Values::Holder(holder));
    }

    pub(in crate::native_value_animator) fn set_value_holders(&self, mut holders: Vec<PropertyValuesHolder>) {
        let values = match holders.len() {
            0 => Values::Empty,
            1 => Values::Holder(holders.pop().expect("one value holder")),
            _ => Values::Holders(holders),
        };
        self.replace_values(values);
    }

    fn replace_values(&self, values: Values) {
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.initialized = false;
            std::mem::replace(&mut fields.values, values)
        };
        drop(retired);
    }

    pub(in crate::native_value_animator) fn changing_configurations(&self) -> u32 {
        self.fields.lock().unwrap().changing_configurations
    }

    pub(in crate::native_value_animator) fn append_configurations(&self, flags: u32) {
        self.fields.lock().unwrap().changing_configurations |= flags;
    }

    fn with_values(values: Values) -> Arc<Self> {
        let _ = crate::native_value_animator::duration_scale();
        let interpolator = default_interpolator();
        Arc::new_cyclic(|same| Self { same: same.clone(), fields: Mutex::new(Fields {
            duration: 300, start_delay: 0, duration_scale: -1.0, interpolator,
            repeat_count: 0, repeat_mode: 1, self_pulse: true,
            values, changing_configurations: 0, seek_fraction: -1.0, overall_fraction: 0.0,
            current_fraction: 0.0, start_time: -1, last_frame_time: -1, first_frame_time: -1,
            pause_time: -1, resumed: false,
            start_time_committed: false, started: false, paused: false, running: false, initialized: false,
            end_requested: false, start_listeners_called: false,
            listeners: None, update_listeners: None, animation_handler: None, subclass: None,
        }) })
    }

    pub(in crate::native_value_animator) fn clear_object_target(&self)->Result<(),CallbackFailure>{
        let subclass=self.fields.lock().unwrap().subclass.as_ref().and_then(Weak::upgrade);
        if let Some(subclass)=subclass{subclass.clear_target()?;}
        Ok(())
    }
    /// Original clone for the delay/ObjectAnimator base: ordinary listeners
    /// retain their identity, while timing/initialization state is reset.
    pub(in crate::native_value_animator) fn clone_unstarted(&self) -> Arc<Self> {
        let mut fields = self.fields.lock().unwrap_or_else(|error| error.into_inner()).clone();
        fields.seek_fraction = -1.0;
        fields.initialized = false;
        fields.started = false;
        fields.paused = false;
        fields.running = false;
        fields.start_time = -1;
        fields.start_time_committed = false;
        fields.end_requested = false;
        fields.last_frame_time = -1;
        fields.first_frame_time = -1;
        fields.pause_time = -1;
        fields.resumed = false;
        fields.overall_fraction = 0.0;
        fields.current_fraction = 0.0;
        // Animator.clone resets mStartListenersCalled before ValueAnimator's
        // own reset suffix; the new allocation never inherits active timing.
        fields.start_listeners_called = false;
        fields.self_pulse = true;
        // ObjectAnimator binds the cloned base to its new whole allocation.
        fields.subclass = None;
        Arc::new_cyclic(|same| Self { fields: Mutex::new(fields), same: same.clone() })
    }

    /// Original negative-duration check precedes the field assignment.
    pub fn set_duration(&self, duration: i64) -> Result<(), CallbackFailure> {
        if duration < 0 {
            let message = format!("Animators cannot have negative duration: {duration}");
            return Err(native_throwable_sdk::illegal_argument_message(
                Some(&message.to_utf16_vec())));
        }
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).duration = duration;
        Ok(())
    }

    /// Original setInterpolator(null) creates LinearInterpolator, not the default.
    pub fn set_interpolator(&self, interpolator: Option<Interpolator>) {
        self.set_shared_interpolator(interpolator.map(SharedInterpolator::from_api_owned));
    }

    pub(in crate::native_value_animator) fn set_shared_interpolator(&self, interpolator: Option<SharedInterpolator>) {
        let interpolator = interpolator.unwrap_or_else(shared_linear);
        let old = std::mem::replace(&mut self.fields.lock().unwrap_or_else(|e| e.into_inner())
            .interpolator, interpolator);
        drop(old);
    }

    /// Original first listener assignment changes a null list to a real list.
    pub fn add_listener(&self, listener: Arc<dyn AnimatorListener>) {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).listeners
            .get_or_insert_with(Vec::new).push(listener);
    }

    /// Original addUpdateListener; no synthetic listener/handler is constructed here.
    pub fn add_update_listener(&self, listener: Arc<dyn AnimatorUpdateListener>) {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).update_listeners
            .get_or_insert_with(Vec::new).push(listener);
    }

    /// Original getAnimatedFraction, not a second clock/fraction calculation.
    pub fn animated_fraction(&self) -> f32 {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).current_fraction
    }

    /// Same actual first holder's value, with null for an animator without values.
    pub(in crate::native_value_animator) fn animated_property_value(&self) -> Option<PropertyValue> {
        let (subclass, value) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            let value = match &fields.values {
                Values::Empty => None,
                Values::FloatPair { animated, .. } => Some(PropertyValue::Float(*animated)),
                Values::Holder(holder) => Some(holder.animated_value()),
                Values::Holders(holders) => holders.first().map(PropertyValuesHolder::animated_value),
            };
            (fields.subclass.as_ref().and_then(Weak::upgrade), value)
        };
        subclass.and_then(|subclass| subclass.animated_value()).or(value)
    }
    /// Existing platform float-only animation consumers. API unboxing uses the
    /// typed readout above and never treats an Integer as a Float success.
    pub fn animated_value(&self) -> f32 {
        match self.animated_property_value() {
            Some(PropertyValue::Float(value)) => value,
            Some(PropertyValue::Int(value)) => value as f32,
            Some(PropertyValue::Path(_)) | None => {
                unreachable!("float-only platform consumers use primitive value holders")
            }
        }
    }

    /// Original isRunning reads only mRunning, not started/registered/endRequested.
    pub fn is_running(&self) -> bool {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).running
    }

    /// Original hidden getAnimationHandler: an assigned original instance takes
    /// precedence; null lazily uses the same per-thread AnimationHandler.
    pub fn animation_handler(&self) -> Result<Arc<AnimationHandler>, CallbackFailure> {
        let handler = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .animation_handler.clone();
        match handler {
            Some(handler) => Ok(handler.downcast::<AnimationHandler>()
                .unwrap_or_else(|_| unreachable!("only the setter stores an AnimationHandler"))),
            None => AnimationHandler::get_instance(),
        }
    }
    /// Original hidden setter; no copy, registration, clock or Looper is created.
    pub fn set_animation_handler(&self, handler: Option<Arc<AnimationHandler>>) {
        let handler = handler.map(|handler| -> Arc<dyn std::any::Any + Send + Sync> { handler });
        let retired = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).animation_handler, handler);
        drop(retired);
    }

    /// Original forward start on the caller's existing Looper. The real same-View source
    /// is borrowed only during this call and retained by AnimationHandler before updates.
    /// Failure preserves the started/running/registration prefix, without rollback.
    pub fn start(self: &Arc<Self>, source: &SourceLease) -> Result<(), CallbackFailure> {
        self.start_internal(source, true)
    }

    pub(in crate::native_value_animator) fn start_without_pulsing(self: &Arc<Self>, source: &SourceLease)
        -> Result<(), CallbackFailure> { self.start_internal(source, false) }

    fn start_internal(self: &Arc<Self>, source: &SourceLease, self_pulse: bool)
        -> Result<(), CallbackFailure> {
        require_looper()?;
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.started = true;
            fields.paused = false;
            fields.running = false;
            fields.end_requested = false;
            fields.last_frame_time = -1;
            fields.first_frame_time = -1;
            fields.start_time = -1;
            fields.self_pulse = self_pulse;
        }
        if self_pulse {
            let callback: Arc<dyn AnimationFrameCallback> = self.clone();
            self.animation_handler()?.add_animation_frame_callback(callback, 0, Some(source))?;
        }
        let immediate = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.start_delay == 0 || fields.seek_fraction >= 0.0
        };
        if immediate {
            self.start_animation()?;
            let fraction = {
                let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                if fields.seek_fraction == -1.0 {
                    if fields.duration > 0 { 0.0 } else { 1.0 }
                } else { fields.seek_fraction }
            };
            self.set_current_fraction(fraction)?;
        }
        Ok(())
    }

    pub(in crate::native_value_animator) fn pulse_animation_frame(&self, frame_time: i64) -> Result<bool, CallbackFailure> {
        if self.fields.lock().unwrap().self_pulse { return Ok(false); }
        self.do_animation_frame(frame_time)
    }

    pub(crate) fn end(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        require_looper()?;
        if !self.is_running() {
            self.start_animation()?;
            self.fields.lock().unwrap().started = true;
        }
        self.skip_to_end_value(false)?;
        self.end_animation()
    }

    pub(in crate::native_value_animator) fn skip_to_end_value(self: &Arc<Self>, reverse: bool) -> Result<(), CallbackFailure> {
        self.init_animation()?;
        let (repeat, mode) = { let f = self.fields.lock().unwrap(); (f.repeat_count, f.repeat_mode) };
        let backward = !reverse && repeat > 0 && mode == 2 && repeat % 2 != 0;
        self.animate_value(if reverse || backward { 0.0 } else { 1.0 })
    }

    /// Original cancel notifies start (if necessary), then cancel, then end. It does
    /// not silently remove registration or call end after a listener throws.
    pub fn cancel(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        require_looper()?;
        let callback: Arc<dyn AnimationFrameCallback> = self.clone();
        let handler = self.animation_handler()?;
        let _root = handler.callback_source(&callback);
        let result = (|| {
            let (ended, notify, running) = {
                let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                (fields.end_requested,
                    (fields.started || fields.running || fields.start_listeners_called) && fields.listeners.is_some(),
                    fields.running)
            };
            if ended { return Ok(()); }
            if notify {
                if !running { self.notify_start()?; }
                let listeners = self.fields.lock().unwrap_or_else(|e| e.into_inner()).listeners.clone();
                if let Some(listeners) = listeners {
                    for listener in listeners { listener.on_cancel(self)?; }
                }
            }
            self.end_animation()
        })();
        // Keep the registration's real target data through reentrant listeners.
        result
    }

    fn resolve_duration_scale(&self) -> f32 {
        let own = self.fields.lock().unwrap_or_else(|e| e.into_inner()).duration_scale;
        if own >= 0.0 { own } else { crate::native_value_animator::duration_scale() }
    }

    fn scaled_duration(&self) -> i64 {
        (self.duration() as f32 * self.resolve_duration_scale()) as i64
    }

    fn start_animation(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if native_trace_client::is_tag_enabled(TRACE_TAG_VIEW) {
            native_trace_client::async_trace_begin(TRACE_TAG_VIEW, Some("animator"), self.cookie());
        }
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).end_requested=false;
        self.init_animation()?;
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.initialized = true;
            fields.running = true;
            fields.overall_fraction = if fields.seek_fraction >= 0.0 { fields.seek_fraction } else { 0.0 };
        }
        self.notify_start()
    }

    fn notify_start(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let listeners = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            let called = fields.start_listeners_called;
            fields.start_listeners_called = true;
            if called { None } else { fields.listeners.clone() }
        };
        if let Some(listeners) = listeners {
            for listener in listeners { listener.on_start(self)?; }
        }
        Ok(())
    }

    /// Original seek mutates timing before invoking any already-registered update listener.
    pub fn set_current_fraction(self: &Arc<Self>, fraction: f32) -> Result<(), CallbackFailure> {
        self.init_animation()?;
        let fraction = clamp_fraction(fraction, self.repeat_count());
        let scaled_duration = self.scaled_duration();
        let pulsing = self.fields.lock().unwrap_or_else(|e| e.into_inner()).last_frame_time >= 0;
        let now = if pulsing { crate::native_animation_utils::current_animation_time_millis() } else { 0 };
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.initialized = true;
            fields.start_time_committed = true;
            if pulsing { fields.start_time = now.wrapping_sub((scaled_duration as f32 * fraction) as i64); }
            else { fields.seek_fraction = fraction; }
            fields.overall_fraction = fraction;
        }
        self.animate_value(iteration_fraction(fraction, self.repeat_count(), self.repeat_mode()))
    }

    fn init_animation(&self)->Result<(),CallbackFailure>{
        let subclass={
            let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.initialized{return Ok(());}
            fields.subclass.as_ref().and_then(Weak::upgrade)
        };
        if let Some(subclass)=subclass{subclass.init_animation()?;}
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).initialized=true;
        Ok(())
    }

    fn animate_value(self: &Arc<Self>, fraction: f32) -> Result<(), CallbackFailure> {
        let (subclass, has_values) = {
            let fields = self.fields.lock().unwrap();
            (fields.subclass.as_ref().and_then(Weak::upgrade), !matches!(fields.values, Values::Empty))
        };
        if let Some(subclass) = subclass { return subclass.animate_value(self, fraction); }
        self.animate_value_base(fraction, has_values, |fraction| {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            match &mut fields.values {
                Values::Empty => (),
                Values::FloatPair { start, end, animated } => {
                    *animated = *start + fraction * (*end - *start);
                }
                Values::Holder(holder) => holder.calculate_value(fraction)?,
                Values::Holders(holders) => {
                    for holder in holders { holder.calculate_value(fraction)?; }
                }
            }
            Ok(())
        })
    }

    pub(in crate::native_value_animator) fn animate_value_base(self: &Arc<Self>, fraction: f32, has_values: bool,
        calculate: impl FnOnce(f32) -> Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
        if crate::native_value_animator::trace_fraction_enabled() {
            native_trace_client::trace_counter(TRACE_TAG_VIEW,
                Some(&format!("animator{}", self.cookie())), (fraction * 1000.0) as i32 as i64);
        }
        if !has_values { return Ok(()); }
        let interpolator = self.fields.lock().unwrap_or_else(|e| e.into_inner()).interpolator.clone();
        let fraction = interpolator.get_interpolation(fraction);
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).current_fraction = fraction;
        // Calculate the same actual PVH before obtaining the current listener
        // list. ObjectAnimator getters and setters read that PVH allocation.
        calculate(fraction)?;
        let listeners = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.seek_fraction >= 0.0 || fields.start_listeners_called {
                fields.update_listeners.clone()
            } else { None }
        };
        // Original PVH calculation precedes update listeners. ObjectAnimator
        // performs its target setters only after this super call returns.
        if let Some(listeners) = listeners {
            for listener in listeners { listener.on_update(self)?; }
        }
        Ok(())
    }

    fn end_animation(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).end_requested { return Ok(()); }
        let callback: Arc<dyn AnimationFrameCallback> = self.clone();
        let handler = self.animation_handler()?;
        let _root = handler.callback_source(&callback);
        if self.fields.lock().unwrap().self_pulse { handler.remove_callback(&callback); }
        let notify_start = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.end_requested = true;
            fields.paused = false;
            let notify = (fields.started || fields.running) && fields.listeners.is_some();
            notify && !fields.running
        };
        if notify_start { self.notify_start()?; }
        let listeners = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.last_frame_time = -1;
            fields.first_frame_time = -1;
            fields.start_time = -1;
            fields.running = false;
            fields.started = false;
            let called = fields.start_listeners_called;
            fields.start_listeners_called = false;
            if called { fields.listeners.clone() } else { None }
        };
        if let Some(listeners) = listeners {
            for listener in listeners { listener.on_end(self)?; }
        }
        if native_trace_client::is_tag_enabled(TRACE_TAG_VIEW) {
            native_trace_client::async_trace_end(TRACE_TAG_VIEW, Some("animator"), self.cookie());
        }
        Ok(())
    }

    fn cookie(&self) -> i32 { self as *const Self as usize as i32 }
}

impl AnimationFrameCallback for ValueAnimator {
    fn object_animator(&self)->Option<Arc<dyn crate::native_animation_handler::ObjectAnimatorCallback>>{
        let subclass=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .subclass.as_ref().and_then(Weak::upgrade);
        subclass.and_then(|subclass|subclass.object_animator())
    }
    fn animator(&self) -> Option<&dyn crate::native_animator::Animator> { Some(self) }
    fn do_animation_frame(&self, frame_time: i64) -> Result<bool, CallbackFailure> {
        let same = self.same.upgrade().expect("registered ValueAnimator is actively rooted");
        let (delay, scale) = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            (fields.start_delay, fields.duration_scale)
        };
        let scale = if scale >= 0.0 { scale } else { crate::native_value_animator::duration_scale() };
        let (paused, self_pulse) = {
            let mut fields = self.fields.lock().unwrap();
            if fields.start_time < 0 { fields.start_time = frame_time.wrapping_add((delay as f32 * scale) as i64); }
            if fields.paused { fields.pause_time = frame_time; }
            else if fields.resumed {
                fields.resumed = false;
                if fields.pause_time > 0 {
                    fields.start_time = fields.start_time.wrapping_add(frame_time.wrapping_sub(fields.pause_time));
                }
            }
            (fields.paused, fields.self_pulse)
        };
        if paused {
            if self_pulse {
                let callback: Arc<dyn AnimationFrameCallback> = same;
                self.animation_handler()?.remove_callback(&callback);
            }
            return Ok(false);
        }
        let start = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if !fields.running && fields.start_time > frame_time && fields.seek_fraction == -1.0 {
                return Ok(false);
            }
            !fields.running
        };
        if start { same.start_animation()?; }
        let duration = self.scaled_duration();
        let current_time = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.last_frame_time < 0 {
                if fields.seek_fraction >= 0.0 {
                    fields.start_time = frame_time.wrapping_sub((duration as f32 * fields.seek_fraction) as i64);
                    fields.seek_fraction = -1.0;
                }
                fields.start_time_committed = false;
            }
            fields.last_frame_time = frame_time;
            frame_time.max(fields.start_time)
        };
        let fraction = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            // A delayed start listener may synchronously cancel/end this same animator.
            // Original animateBasedOnTime then performs no update when mRunning is false.
            if !fields.running { return Ok(false); }
            if duration > 0 { current_time.wrapping_sub(fields.start_time) as f32 / duration as f32 }
            else { 1.0 }
        };
        let repeat = self.repeat_count();
        let last = self.fields.lock().unwrap().overall_fraction;
        let last_iteration = repeat != -1 && fraction >= repeat.wrapping_add(1) as f32;
        let done = duration == 0 || last_iteration;
        if duration != 0 && fraction as i32 > last as i32 && !last_iteration {
            let listeners = self.fields.lock().unwrap().listeners.clone();
            if let Some(listeners) = listeners {
                for listener in listeners { listener.on_repeat(&same)?; }
            }
        }
        let fraction = clamp_fraction(fraction, repeat);
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).overall_fraction = fraction;
        same.animate_value(iteration_fraction(fraction, repeat, self.repeat_mode()))?;
        if done { same.end_animation()?; }
        Ok(done)
    }

    fn commit_animation_frame(&self, frame_time: i64) -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
        if !fields.start_time_committed {
            fields.start_time_committed = true;
            let adjustment = frame_time.wrapping_sub(fields.last_frame_time);
            if adjustment > 0 { fields.start_time = fields.start_time.wrapping_add(adjustment); }
        }
        Ok(())
    }
}

impl crate::native_animator::Animator for ValueAnimator {
    fn cancel(&self) -> Result<(), CallbackFailure> {
        let same=self.same.upgrade().expect("borrowed original Animator callback is resident");
        ValueAnimator::cancel(&same)
    }
    fn total_duration(&self) -> Result<i64, CallbackFailure> { Ok(ValueAnimator::total_duration(self)) }
    fn is_paused(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).paused
    }
    fn pause(&self) -> Result<(), CallbackFailure> {
        let mut fields = self.fields.lock().unwrap();
        if (fields.started || fields.running) && !fields.paused {
            fields.paused = true;
            fields.pause_time = -1;
            fields.resumed = false;
        }
        Ok(())
    }
    fn resume(&self, source: Option<&SourceLease>) -> Result<(), CallbackFailure> {
        require_looper()?;
        let add = {
            let mut fields = self.fields.lock().unwrap();
            if !fields.paused { return Ok(()); }
            fields.resumed = true;
            fields.paused = false;
            fields.pause_time > 0 && fields.self_pulse
        };
        if add {
            let callback: Arc<dyn AnimationFrameCallback> = self.same.upgrade().unwrap();
            self.animation_handler()?.add_animation_frame_callback(callback, 0, source)?;
        }
        Ok(())
    }
}

fn clamp_fraction(fraction: f32, repeat: i32) -> f32 {
    if fraction < 0.0 { 0.0 } else if repeat != -1 && fraction > repeat.wrapping_add(1) as f32 { repeat.wrapping_add(1) as f32 }
    else { fraction }
}

fn iteration_fraction(fraction: f32, repeat: i32, mode: i32) -> f32 {
    let fraction = clamp_fraction(fraction, repeat);
    let mut iteration = fraction.floor() as i32;
    if fraction > 0.0 && fraction == iteration as f32 { iteration = iteration.wrapping_sub(1); }
    let current = fraction - iteration as f32;
    if iteration > 0 && mode == 2 && (repeat == -1 || iteration < repeat.wrapping_add(1))
        && iteration % 2 != 0 { 1.0 - current } else { current }
}

pub(in crate::native_value_animator) fn require_looper() -> Result<(), CallbackFailure> {
    if Looper::current_queue().is_some() { return Ok(()); }
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    use native_throwable_sdk::{ConstructorResult, ThrowableReference};
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    unsafe {
        let data = leaf::native_throwable_leaf_create(
            native_throwable_text_abi::Description::utf8("android.util.AndroidRuntimeException",
                Some("Animators may only be run on Looper threads"))
                .with_parcel_exception_code(0), native_stack_trace_capture());
        Err(native_throwable_sdk::constructor_failure(ConstructorResult {
            reference: ThrowableReference { data, retain: leaf::native_throwable_leaf_retain,
                release: leaf::native_throwable_leaf_release,
                readout: BorrowedException { context: data, operations: LocalExceptionReadout { print_no_args: None,
                    describe: Some(leaf::native_throwable_leaf_describe_utf8), print_stack: Some(leaf::native_throwable_leaf_print),
                    leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
                    runtime_exception: true, java_error: false, thread_death: false, unknown_host: false, dead_system: false,
                } } }, failure: std::ptr::null_mut(),
        }))
    }
}
