// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/animation/ValueAnimator.java
// Copyright (C) 2010 The Android Open Source Project

//! Stateless actual ValueAnimator API client; no APP animation clock or scale state.
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::CallbackFailure;
use native_interpolator_client::Interpolator;
use std::{ffi::c_void, panic::{catch_unwind, AssertUnwindSafe}, rc::Rc, sync::Arc};

/// Lifecycle callbacks with the original animator on its dispatch thread.
pub trait AnimationListener<A>: 'static {
    fn start(&self, _animator: &A) -> Result<(), CallbackFailure> { Ok(()) }
    fn cancel(&self, _animator: &A) -> Result<(), CallbackFailure> { Ok(()) }
    fn end(&self, _animator: &A) -> Result<(), CallbackFailure> { Ok(()) }
}

/// Receives each original ValueAnimator update with that same animator.
pub trait ValueUpdateAction: 'static {
    fn update(&self, animator: &ValueAnimator) -> Result<(), CallbackFailure>;
}

impl<F> ValueUpdateAction for F
where
    F: Fn(&ValueAnimator) -> Result<(), CallbackFailure> + 'static,
{
    fn update(&self, animator: &ValueAnimator) -> Result<(), CallbackFailure> { self(animator) }
}

type Invoke = unsafe extern "C" fn(*const c_void, &Reference) -> *mut c_void;

/// Same original AnimatorListener allocation; cancel/end share its mCancelled field.
#[repr(C)]
#[derive(Clone)]
pub struct ValueListener {
    /// Original APP callback allocation with inward enclosing references.
    object: Reference,
    /// Original onAnimationStart on the existing animator caller thread.
    start: Invoke,
    /// Original onAnimationCancel before onAnimationEnd.
    cancel: Invoke,
    /// Original onAnimationEnd, not a synthetic cancellation cleanup.
    end: Invoke,
    /// True only for an actual non-Send callback on its constructing Looper.
    /// False retains the original shared/Send callback without a MAIN hop.
    owner_local: bool,
}
impl ValueListener {
    /// Retains a callback on its current prepared Looper.
    pub fn local<T: AnimationListener<ValueAnimator>>(listener: Rc<T>) -> Self {
        Self::new::<T>(local_reference(listener), true)
    }

    /// Retains a callback whose original owner permits shared lifetime operations.
    pub fn shared<T: AnimationListener<ValueAnimator> + Send + Sync>(listener: Arc<T>) -> Self {
        Self::new::<T>(arc_reference(listener), false)
    }

    fn new<T: AnimationListener<ValueAnimator>>(object: Reference, owner_local: bool) -> Self {
        Self { object, start: on_start::<T>, cancel: on_cancel::<T>, end: on_end::<T>, owner_local }
    }
}

/// Same original update-listener closure; its argument retains the actual animator.
#[repr(C)]
#[derive(Clone)]
pub struct ValueUpdateListener {
    /// Original APP update-listener allocation with inward enclosing references.
    object: Reference,
    /// The consumer reads getAnimatedValue at its original point in this callback.
    update: Invoke,
    /// Same original constructing Looper; not necessarily the APP MAIN Looper.
    owner_local: bool,
}
impl ValueUpdateListener {
    /// Retains a callback on its current prepared Looper.
    pub fn local<T: ValueUpdateAction>(listener: Rc<T>) -> Self {
        Self { object: local_reference(listener), update: on_update::<T>, owner_local: true }
    }

    /// Retains a callback whose original owner permits shared lifetime operations.
    pub fn shared<T: ValueUpdateAction + Send + Sync>(listener: Arc<T>) -> Self {
        Self { object: arc_reference(listener), update: on_update::<T>, owner_local: false }
    }
}

pub(super) fn local_reference<T: 'static>(value: Rc<T>) -> Reference {
    unsafe { Reference::from_raw_parts(Rc::into_raw(value).cast(), retain_local::<T>, release_local::<T>) }
}

pub(super) fn arc_reference<T: 'static>(value: Arc<T>) -> Reference {
    unsafe { Reference::from_raw_parts(Arc::into_raw(value).cast(), retain_arc::<T>, release_arc::<T>) }
}

// API: M:android.animation.Animator#addListener(android.animation.Animator.AnimatorListener), M:android.animation.ValueAnimator#addUpdateListener(android.animation.ValueAnimator.AnimatorUpdateListener)
unsafe extern "C" fn retain_local<T>(data: *const c_void) {
    unsafe { Rc::increment_strong_count(data.cast::<T>()) };
}

// API: M:android.animation.Animator#addListener(android.animation.Animator.AnimatorListener), M:android.animation.ValueAnimator#addUpdateListener(android.animation.ValueAnimator.AnimatorUpdateListener)
unsafe extern "C" fn release_local<T>(data: *const c_void) {
    drop(unsafe { Rc::from_raw(data.cast::<T>()) });
}

// API: M:android.animation.Animator#addListener(android.animation.Animator.AnimatorListener), M:android.animation.ValueAnimator#addUpdateListener(android.animation.ValueAnimator.AnimatorUpdateListener)
unsafe extern "C" fn retain_arc<T>(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<T>()) };
}

// API: M:android.animation.Animator#addListener(android.animation.Animator.AnimatorListener), M:android.animation.ValueAnimator#addUpdateListener(android.animation.ValueAnimator.AnimatorUpdateListener)
unsafe extern "C" fn release_arc<T>(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<T>()) });
}

fn dispatch(
    animator: &Reference,
    callback: impl FnOnce(&ValueAnimator) -> Result<(), CallbackFailure>,
) -> *mut c_void {
    let animator = unsafe { ValueAnimator::from_reference(animator) };
    callback_result(|| callback(&animator))
}

pub(super) fn callback_result(callback: impl FnOnce() -> Result<(), CallbackFailure>) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(callback))
        .unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("Animation listener panicked"))))
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.animation.Animator.AnimatorListener#onAnimationStart(android.animation.Animator)
unsafe extern "C" fn on_start<T: AnimationListener<ValueAnimator>>(data: *const c_void, animator: &Reference) -> *mut c_void {
    let listener = unsafe { &*data.cast::<T>() };
    dispatch(animator, |animator| listener.start(animator))
}

// API: M:android.animation.Animator.AnimatorListener#onAnimationCancel(android.animation.Animator)
unsafe extern "C" fn on_cancel<T: AnimationListener<ValueAnimator>>(data: *const c_void, animator: &Reference) -> *mut c_void {
    let listener = unsafe { &*data.cast::<T>() };
    dispatch(animator, |animator| listener.cancel(animator))
}

// API: M:android.animation.Animator.AnimatorListener#onAnimationEnd(android.animation.Animator)
unsafe extern "C" fn on_end<T: AnimationListener<ValueAnimator>>(data: *const c_void, animator: &Reference) -> *mut c_void {
    let listener = unsafe { &*data.cast::<T>() };
    dispatch(animator, |animator| listener.end(animator))
}

// API: M:android.animation.ValueAnimator.AnimatorUpdateListener#onAnimationUpdate(android.animation.ValueAnimator)
unsafe extern "C" fn on_update<T: ValueUpdateAction>(data: *const c_void, animator: &Reference) -> *mut c_void {
    let listener = unsafe { &*data.cast::<T>() };
    dispatch(animator, |animator| listener.update(animator))
}

/// Original shared Frame ValueAnimator allocation; cloning only retains this object.
#[derive(Clone)]
pub struct ValueAnimator(SharedReference);
impl ValueAnimator {
    pub(super) fn reference(&self) -> &Reference {
        self.0.as_reference()
    }
    /// Original same animator's current interpolated fraction.
    pub fn animated_fraction(&self)->Result<f32,CallbackFailure>{
        extern "C"{fn native_value_animator_sdk_animated_fraction(value:*const Reference,output:*mut f32)->*mut c_void;}
        let mut value=0.0;complete(unsafe{native_value_animator_sdk_animated_fraction(self.0.as_reference(),&mut value)})?;Ok(value)
    }
    /// Original started state of this SAME animator, including start delay.
    pub fn is_started(&self)->Result<bool,CallbackFailure>{
        extern "C"{fn native_value_animator_sdk_started(value:*const Reference,output:*mut bool)->*mut c_void;}
        let mut output=false;complete(unsafe{native_value_animator_sdk_started(self.0.as_reference(),&mut output)})?;Ok(output)
    }
    /// Retain the same producer-issued animator from an onAnimationUpdate argument.
    /// Field access remains in that Framework owner and validates the issuing reference.
    ///
    /// # Safety
    /// The borrowed reference was issued by the allocating Animator owner.
    pub(super) unsafe fn from_reference(value: &Reference) -> Self {
        Self(unsafe { SharedReference::from_owned(value.clone()) })
    }
    /// Original explicit two-float keyframe constructor.
    pub fn of_float_pair(start: f32, end: f32) -> Result<Self, CallbackFailure> {
        let mut output = std::mem::MaybeUninit::uninit();
        complete(unsafe { native_value_animator_sdk_float_pair(start, end, output.as_mut_ptr()) })?;
        Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }
    /// Original ofInt pair on the same shared ValueAnimator/PVH owner.
    pub fn of_int_pair(start:i32,end:i32)->Result<Self,CallbackFailure>{
        let mut output=std::mem::MaybeUninit::uninit();
        complete(unsafe{native_value_animator_sdk_int_pair(start,end,output.as_mut_ptr())})?;
        Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }
    /// Original setIntValues(int...) on this same ValueAnimator.
    pub fn set_int_values(&self, values: &[i32]) -> Result<(), CallbackFailure> {
        complete(unsafe { native_value_animator_sdk_set_int_values(self.0.as_reference(), values.as_ptr(), values.len()) })
    }
    /// Original setDuration validation/field assignment.
    pub fn set_duration(&self, duration: i64) -> Result<(), CallbackFailure> {
        complete(unsafe { native_value_animator_sdk_duration(self.0.as_reference(), duration) })
    }
    /// Applies the original per-animator scale used for already-scaled transition resources.
    pub fn override_duration_scale(&self, scale: f32) -> Result<(), CallbackFailure> {
        complete(unsafe { native_value_animator_sdk_override_duration_scale(self.0.as_reference(), scale) })
    }
    /// Current play time reported by the shared AnimationHandler clock.
    pub fn current_play_time(&self) -> Result<i64, CallbackFailure> {
        let mut output = 0;
        complete(unsafe { native_value_animator_sdk_play_time(self.0.as_reference(), &mut output) })?;
        Ok(output)
    }
    /// Sets the original delay before the first animation frame.
    pub fn set_start_delay(&self, delay: i64) -> Result<(), CallbackFailure> {
        complete(unsafe { native_value_animator_sdk_start_delay(self.0.as_reference(), delay) })
    }
    /// Original setCurrentFraction runs existing update callbacks, if any.
    pub fn set_current_fraction(&self, fraction: f32) -> Result<(), CallbackFailure> {
        complete(unsafe { native_value_animator_sdk_fraction(self.0.as_reference(), fraction) })
    }
    /// Original same-Interpolator retention, with null selecting LinearInterpolator.
    pub fn set_interpolator(&self, interpolator: Option<&Interpolator>) -> Result<(), CallbackFailure> {
        complete(unsafe { native_value_animator_sdk_interpolator(self.0.as_reference(),
            interpolator.map_or(std::ptr::null(), Interpolator::as_native_handle)) })
    }
    /// Add this actual listener without constructing an executor or Handler.
    pub fn add_listener(&self, listener: ValueListener) -> Result<(), CallbackFailure> {
        complete(unsafe { native_value_animator_sdk_listener(self.0.as_reference(), &listener) })
    }
    /// Add the real update closure; the Frame animator owns the list.
    pub fn add_update_listener(&self, listener: ValueUpdateListener) -> Result<(), CallbackFailure> {
        complete(unsafe { native_value_animator_sdk_update_listener(self.0.as_reference(), &listener) })
    }
    /// Existing mRunning getter; it is not inferred from a queue or duration.
    pub fn is_running(&self) -> Result<bool, CallbackFailure> {
        let mut output = false;
        complete(unsafe { native_value_animator_sdk_running(self.0.as_reference(), &mut output) })?; Ok(output)
    }
    /// Existing evaluated float value, not another interpolation calculation.
    pub fn animated_value(&self) -> Result<f32, CallbackFailure> {
        let mut output = 0.0;
        complete(unsafe { native_value_animator_sdk_value(self.0.as_reference(), &mut output) })?; Ok(output)
    }
    /// Original Integer unboxing of the same already-calculated PVH value.
    pub fn animated_int_value(&self)->Result<i32,CallbackFailure>{let mut output=0;
        complete(unsafe{native_value_animator_sdk_int_value(self.0.as_reference(),&mut output)})?;Ok(output)}
    /// Start on the current original Looper. The supplied SAME component/App/code
    /// root is retained by the real AnimationHandler before its first callback.
    pub fn start(&self, root: &Reference, source: &SourceBinding) -> Result<(), CallbackFailure> {
        complete(unsafe { native_value_animator_sdk_start(self.0.as_reference(), root, source) })
    }
    /// Original cancel requires the current Looper and preserves listener failures.
    pub fn cancel(&self) -> Result<(), CallbackFailure> {
        complete(unsafe { native_value_animator_sdk_cancel(self.0.as_reference()) })
    }
    /// Original inherited Animator.pause, not an APP running-state flag.
    pub fn pause(&self)->Result<(),CallbackFailure>{complete(unsafe{native_value_animator_sdk_pause(self.0.as_reference())})}
    /// Original inherited Animator.end calculates and sends the actual final value.
    pub fn end(&self)->Result<(),CallbackFailure>{complete(unsafe{native_value_animator_sdk_end(self.0.as_reference())})}
}
fn complete(original: *mut c_void) -> Result<(), CallbackFailure> {
    if original.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
}
extern "C" {
    fn native_value_animator_sdk_float_pair(start: f32, end: f32, output: *mut Reference) -> *mut c_void;
    fn native_value_animator_sdk_int_pair(start:i32,end:i32,output:*mut Reference)->*mut c_void;
    fn native_value_animator_sdk_set_int_values(value: *const Reference, values: *const i32, length: usize) -> *mut c_void;
    fn native_value_animator_sdk_int_value(value:*const Reference,output:*mut i32)->*mut c_void;
    fn native_value_animator_sdk_duration(value: *const Reference, duration: i64) -> *mut c_void;
    fn native_value_animator_sdk_override_duration_scale(value: *const Reference, scale: f32) -> *mut c_void;
    fn native_value_animator_sdk_play_time(value: *const Reference, output: *mut i64) -> *mut c_void;
    fn native_value_animator_sdk_start_delay(value: *const Reference, delay: i64) -> *mut c_void;
    fn native_value_animator_sdk_fraction(value: *const Reference, fraction: f32) -> *mut c_void;
    fn native_value_animator_sdk_interpolator(value: *const Reference, interpolator: *const c_void) -> *mut c_void;
    fn native_value_animator_sdk_listener(value: *const Reference, listener: *const ValueListener) -> *mut c_void;
    fn native_value_animator_sdk_update_listener(value: *const Reference, listener: *const ValueUpdateListener) -> *mut c_void;
    fn native_value_animator_sdk_running(value: *const Reference, output: *mut bool) -> *mut c_void;
    fn native_value_animator_sdk_value(value: *const Reference, output: *mut f32) -> *mut c_void;
    fn native_value_animator_sdk_start(value: *const Reference, root: *const Reference, source: *const SourceBinding) -> *mut c_void;
    fn native_value_animator_sdk_cancel(value: *const Reference) -> *mut c_void;
    fn native_value_animator_sdk_pause(value:*const Reference)->*mut c_void;
    fn native_value_animator_sdk_end(value:*const Reference)->*mut c_void;
}
