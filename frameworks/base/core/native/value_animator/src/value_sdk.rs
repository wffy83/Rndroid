// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/animation/ValueAnimator.java
// Copyright (C) 2010 The Android Open Source Project

//! API views of the same resident ValueAnimator and actual listener allocations.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_value_animator::{AnimatorListener, AnimatorUpdateListener, ValueAnimator};
use native_application_abi::{Reference, SharedReference, SourceBinding, SourceLease};
use native_handler_runtime::{CallbackFailure, LooperError};
use crate::native_handler_runtime_owner::{LooperLocalLease, OwnerLocalValue};
use std::{ffi::c_void,rc::Rc, sync::Arc};
type Invoke = unsafe extern "C" fn(*const c_void, &Reference) -> *mut c_void;

#[repr(C)]
#[derive(Clone)]
struct ListenerInput { object: Reference, start: Invoke, cancel: Invoke, end: Invoke,
    owner_local:bool }
#[repr(C)]
#[derive(Clone)]
struct UpdateInput { object: Reference, update: Invoke, owner_local:bool }

enum Captured {
    Local(OwnerLocalValue<Reference>),
    Shared(SharedReference),
}
impl Captured {
    unsafe fn new(object: Reference, owner_local: bool) -> Result<Self, CallbackFailure> {
        if owner_local {
            OwnerLocalValue::bind(object, None).map(Self::Local)
                .map_err(|_| CallbackFailure::new(LooperError::WrongThread))
        } else {
            // The shared SDK constructor admits only Arc<T: Send + Sync>.
            Ok(Self::Shared(unsafe { SharedReference::from_owned(object) }))
        }
    }

    fn call(&self, animator: &Arc<ValueAnimator>, invoke: Invoke) -> Result<(), CallbackFailure> {
        let argument = animator_argument(animator);
        let dispatch = |object: &Reference| complete(unsafe { invoke(object.as_ptr(), &argument) });
        match self {
            Self::Local(lease) => lease.with(dispatch).map_err(CallbackFailure::new)?,
            Self::Shared(lease) => dispatch(lease.as_reference()),
        }
    }
}
struct Listener {
    object: Captured,
    start: Invoke,
    cancel: Invoke,
    end: Invoke,
}
struct UpdateListener {
    object: Captured,
    update: Invoke,
}

fn animator_argument(animator: &Arc<ValueAnimator>) -> Reference {
    animator.original_api_reference().unwrap_or_else(|| unsafe {
        Reference::from_class_parts(
            Arc::into_raw(animator.clone()).cast(), retain, release, REFERENCE_CLASS.identity(),
        )
    })
}
impl Listener {
    unsafe fn new(input: &ListenerInput) -> Result<Self, CallbackFailure> {
        Ok(Self {
            object: unsafe { Captured::new(input.object.clone(), input.owner_local)? },
            start: input.start, cancel: input.cancel, end: input.end,
        })
    }
}
impl UpdateListener {
    unsafe fn new(input: &UpdateInput) -> Result<Self, CallbackFailure> {
        Ok(Self { object: unsafe { Captured::new(input.object.clone(), input.owner_local)? }, update: input.update })
    }
}
impl AnimatorListener for Listener {
    fn on_start(&self, animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> { self.object.call(animator, self.start) }
    fn on_cancel(&self, animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> { self.object.call(animator, self.cancel) }
    fn on_end(&self, animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> { self.object.call(animator, self.end) }
}
impl AnimatorUpdateListener for UpdateListener {
    fn on_update(&self, animator: &Arc<ValueAnimator>) -> Result<(), CallbackFailure> {
        self.object.call(animator, self.update)
    }
}
fn complete(original: *mut c_void) -> Result<(), CallbackFailure> {
    if original.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
}
fn output(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: M:android.animation.ValueAnimator#ofFloat(float...)
unsafe extern "C" fn retain(value: *const c_void) { Arc::increment_strong_count(value.cast::<ValueAnimator>()); }
// API: M:android.animation.ValueAnimator#ofFloat(float...)
unsafe extern "C" fn release(value: *const c_void) { drop(Arc::from_raw(value.cast::<ValueAnimator>())); }
pub(in crate::native_value_animator) unsafe fn owner(value: *const Reference) -> Result<Arc<ValueAnimator>, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()) {
        if let Some(base)=crate::native_value_animator::object_animator::base_for_reference(value){return Ok(base);}
        if let Some(base)=crate::native_value_animator::animator_inflater::from_api_reference(value).and_then(|animator|animator.object_base()){
            return Ok(base);
        }
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "ValueAnimator reference has an unpaired allocating issuer")));
    }
    retain(value.as_ptr()); Ok(Arc::from_raw(value.as_ptr().cast()))
}

/// Original ValueAnimator.setIntValues(int...).
/// # Safety
/// The animator reference must be a live Framework SDK handle; values must be valid for length i32 elements when length > 0.
// API: M:android.animation.ValueAnimator#setIntValues(int...)
#[no_mangle]
pub unsafe extern "C" fn native_value_animator_sdk_set_int_values(value: *const Reference,
    values: *const i32, length: usize) -> *mut c_void {
    output((|| {
        let animator = owner(value)?;
        let slice = if length == 0 {
            &[]
        } else {
            if values.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
            std::slice::from_raw_parts(values, length)
        };
        animator.set_int_values(slice)
    })())
}

/// # Safety
/// The animator reference must be a live Framework SDK handle.
// API: M:android.animation.ValueAnimator#overrideDurationScale(float)
#[no_mangle]
pub unsafe extern "C" fn native_value_animator_sdk_override_duration_scale(value: *const Reference,
    scale: f32) -> *mut c_void {
    output(owner(value).map(|animator| animator.override_duration_scale(scale)))
}

/// # Safety
/// The animator reference and writable output are valid for the call.
// API: M:android.animation.ValueAnimator#getCurrentPlayTime()
#[no_mangle]
pub unsafe extern "C" fn native_value_animator_sdk_play_time(value: *const Reference,
    out: *mut i64) -> *mut c_void {
    output(owner(value).map(|animator| out.write(animator.get_current_play_time())))
}
// API: M:android.animation.ValueAnimator#ofFloat(float...)
#[no_mangle]
/// Existing shared ValueAnimator API operation.
/// # Safety
/// Supplied references and output storage are live for this call. Listener callbacks are same-version, non-unwinding and have process-resident code; their actual data remains owned through use and release.
pub unsafe extern "C" fn native_value_animator_sdk_float_pair(start: f32, end: f32, reference: *mut Reference) -> *mut c_void {
    reference.write(unsafe { Reference::from_class_parts(Arc::into_raw(ValueAnimator::of_float_pair(start, end)).cast(), retain, release, REFERENCE_CLASS.identity()) });
    std::ptr::null_mut()
}
/// Original ofInt with two actual IntKeyframes, not float endpoints/casts.
/// # Safety
/// Output is writable and only initialized after success.
// API: M:android.animation.ValueAnimator#ofInt(int...)
#[no_mangle]
pub unsafe extern "C" fn native_value_animator_sdk_int_pair(start:i32,end:i32,reference:*mut Reference)->*mut c_void{
    output(ValueAnimator::of_int_pair(start,end).map(|animator|reference.write(unsafe { Reference::from_class_parts(
        Arc::into_raw(animator).cast(),retain,release, REFERENCE_CLASS.identity()) })))
}
// API: M:android.animation.ValueAnimator#setDuration(long)
#[no_mangle]
/// Existing shared ValueAnimator API operation.
/// # Safety
/// Supplied references and output storage are live for this call. Listener callbacks are same-version, non-unwinding and have process-resident code; their actual data remains owned through use and release.
pub unsafe extern "C" fn native_value_animator_sdk_duration(value: *const Reference, duration: i64) -> *mut c_void {
    output(owner(value).and_then(|value| value.set_duration(duration)))
}
/// Original ValueAnimator start delay on the same actual animator.
/// # Safety
/// The owner-issued reference is live on its serialized Looper.
// API: M:android.animation.ValueAnimator#setStartDelay(long)
#[no_mangle]
pub unsafe extern "C" fn native_value_animator_sdk_start_delay(value: *const Reference,
    delay: i64) -> *mut c_void {
    output(owner(value).map(|value| value.set_start_delay(delay)))
}
// API: M:android.animation.ValueAnimator#setCurrentFraction(float)
#[no_mangle]
/// Existing shared ValueAnimator API operation.
/// # Safety
/// Supplied references and output storage are live for this call. Listener callbacks are same-version, non-unwinding and have process-resident code; their actual data remains owned through use and release.
pub unsafe extern "C" fn native_value_animator_sdk_fraction(value: *const Reference, fraction: f32) -> *mut c_void {
    output(owner(value).and_then(|value| value.set_current_fraction(fraction)))
}
// API: M:android.animation.ValueAnimator#setInterpolator(android.animation.TimeInterpolator)
#[no_mangle]
/// Existing shared ValueAnimator API operation.
/// # Safety
/// Supplied references and output storage are live for this call. Listener callbacks are same-version, non-unwinding and have process-resident code; their actual data remains owned through use and release.
pub unsafe extern "C" fn native_value_animator_sdk_interpolator(value: *const Reference, interpolator: *const c_void) -> *mut c_void {
    output(owner(value).map(|value| value.set_interpolator(if interpolator.is_null() { None }
        else { Some(native_interpolator_client::Interpolator::from_borrowed_handle(interpolator)) })))
}
// API: M:android.animation.Animator#addListener(android.animation.Animator.AnimatorListener)
#[no_mangle]
unsafe extern "C" fn native_value_animator_sdk_listener(value: *const Reference, listener: *const ListenerInput) -> *mut c_void {
    output((|| { let animator=owner(value)?;let listener=listener.as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        animator.add_listener(Arc::new(Listener::new(listener)?)); Ok(()) })())
}
// API: M:android.animation.ValueAnimator#addUpdateListener(android.animation.ValueAnimator.AnimatorUpdateListener)
#[no_mangle]
unsafe extern "C" fn native_value_animator_sdk_update_listener(value: *const Reference, listener: *const UpdateInput) -> *mut c_void {
    output((|| { let animator=owner(value)?;let listener=listener.as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        animator.add_update_listener(Arc::new(UpdateListener::new(listener)?)); Ok(()) })())
}
/// Original same-animator started field query, distinct from running/delay state.
/// # Safety
/// Canonical retained Animator/ValueAnimator and writable synchronous result.
// API: M:android.animation.Animator#isStarted()
#[no_mangle]
pub unsafe extern "C" fn native_value_animator_sdk_started(value:*const Reference,started:*mut bool)->*mut c_void{
    output(owner(value).map(|value|started.write(value.is_started())))
}

// API: M:android.animation.ValueAnimator#isRunning()
#[no_mangle]
/// Existing shared ValueAnimator API operation.
/// # Safety
/// Supplied references and output storage are live for this call. Listener callbacks are same-version, non-unwinding and have process-resident code; their actual data remains owned through use and release.
pub unsafe extern "C" fn native_value_animator_sdk_running(value: *const Reference, running: *mut bool) -> *mut c_void {
    output(owner(value).map(|value| running.write(value.is_running())))
}
/// Original evaluated/interpolated fraction from this same ValueAnimator.
/// # Safety
/// Canonical retained receiver and writable synchronous output.
// API: M:android.animation.ValueAnimator#getAnimatedFraction()
#[no_mangle]
pub unsafe extern "C" fn native_value_animator_sdk_animated_fraction(value:*const Reference,fraction:*mut f32)->*mut c_void{
    output(owner(value).map(|value|fraction.write(value.animated_fraction())))
}
// API: M:android.animation.ValueAnimator#getAnimatedValue()
#[no_mangle]
/// Existing shared ValueAnimator API operation.
/// # Safety
/// Supplied references and output storage are live for this call. Listener callbacks are same-version, non-unwinding and have process-resident code; their actual data remains owned through use and release.
pub unsafe extern "C" fn native_value_animator_sdk_value(value: *const Reference, animated: *mut f32) -> *mut c_void {
    output(owner(value).and_then(|value|match value.animated_property_value(){
        Some(crate::native_value_animator::animator_inflater::PropertyValue::Float(value))=>{animated.write(value);Ok(())},
        Some(crate::native_value_animator::animator_inflater::PropertyValue::Int(_))=>Err(native_throwable_sdk::class_cast_message(Some(
            &"java.lang.Integer cannot be cast to java.lang.Float".to_utf16_vec()))),
        Some(crate::native_value_animator::animator_inflater::PropertyValue::Path(_))=>Err(native_throwable_sdk::class_cast_message(Some(
            &"android.util.PathParser$PathData cannot be cast to java.lang.Float".to_utf16_vec()))),
        None => Err(native_throwable_sdk::null_pointer_failure()),
    }))
}
/// Actual Integer projection of the same getAnimatedValue result.
/// # Safety
/// Canonical retained animator and writable integer.
// API: M:android.animation.ValueAnimator#getAnimatedValue()
#[no_mangle]
pub unsafe extern "C" fn native_value_animator_sdk_int_value(value:*const Reference,animated:*mut i32)->*mut c_void{
    output(owner(value).and_then(|value|match value.animated_property_value(){
        Some(crate::native_value_animator::animator_inflater::PropertyValue::Int(value))=>{animated.write(value);Ok(())},
        Some(crate::native_value_animator::animator_inflater::PropertyValue::Float(_))=>Err(native_throwable_sdk::class_cast_message(Some(
            &"java.lang.Float cannot be cast to java.lang.Integer".to_utf16_vec()))),
        Some(crate::native_value_animator::animator_inflater::PropertyValue::Path(_))=>Err(native_throwable_sdk::class_cast_message(Some(
            &"android.util.PathParser$PathData cannot be cast to java.lang.Integer".to_utf16_vec()))),
        None => Err(native_throwable_sdk::null_pointer_failure()),
    }))
}
// The queued animation owns its actual target and enclosing Application data.
// Retire the target before its enclosing data; code residency belongs to loader.
pub(in crate::native_value_animator) unsafe fn source_for_start(root:*const Reference,source:*const SourceBinding)
    ->Result<SourceLease,CallbackFailure>{
    let source=source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted_shared()
        .ok_or_else(||CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
            "ValueAnimator original Application source was retired")))?;
    let root=root.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.clone();
    crate::native_value_animator::value_animator::require_looper()?;
    let root = LooperLocalLease::from_current_rc(Rc::new(root))
        .with_release_rust_source(Arc::new(source));
    Ok(SourceLease::Rust(Arc::new(root)))
}
// API: M:android.animation.Animator#start()
#[no_mangle]
/// Existing shared ValueAnimator API operation.
/// # Safety
/// Supplied references and output storage are live for this call. Listener callbacks are same-version, non-unwinding and have process-resident code; their actual data remains owned through use and release.
pub unsafe extern "C" fn native_value_animator_sdk_start(value: *const Reference, root: *const Reference, source: *const SourceBinding) -> *mut c_void {
    output((|| {
        let source=source_for_start(root,source)?;
        let input=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(animator)=crate::native_value_animator::animator_inflater::from_api_reference(input){
            return animator.start_rooted(&source);
        }
        if let Some(result)=crate::native_value_animator::object_animator::start_for_reference(input,source.clone()){return result;}
        let value = owner(value)?;
        value.start(&source) })())
}
// API: M:android.animation.Animator#cancel()
#[no_mangle]
/// Existing shared ValueAnimator API operation.
/// # Safety
/// Supplied references and output storage are live for this call. Listener callbacks are same-version, non-unwinding and have process-resident code; their actual data remains owned through use and release.
pub unsafe extern "C" fn native_value_animator_sdk_cancel(value: *const Reference) -> *mut c_void {
    output(owner(value).and_then(|value| value.cancel()))
}
/// Original Animator.pause on this same ValueAnimator subclass.
/// # Safety
/// Canonical retained receiver on its original Looper owner.
// API: M:android.animation.Animator#pause()
#[no_mangle]
pub unsafe extern "C" fn native_value_animator_sdk_pause(value:*const Reference)->*mut c_void{
    output(owner(value).and_then(|value|crate::native_animator::Animator::pause(value.as_ref())))
}
/// Original Animator.end, including final PVH/setters and actual listeners.
/// # Safety
/// Canonical retained receiver on its original Looper owner.
// API: M:android.animation.Animator#end()
#[no_mangle]
pub unsafe extern "C" fn native_value_animator_sdk_end(value:*const Reference)->*mut c_void{
    output(owner(value).and_then(|value|value.end()))
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
