// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Framework SDK leases of the original Animation and Transformation.
use crate::native_view_animation::{Animation, Transformation};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

// API: M:com.android.internal.policy.TransitionAnimation#loadDefaultAnimationAttr(int,boolean)
unsafe extern "C" fn retain_loaded_animation(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Animation>());
}
// API: M:com.android.internal.policy.TransitionAnimation#loadDefaultAnimationAttr(int,boolean)
unsafe extern "C" fn release_loaded_animation(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Animation>()));
}
/// Returns an outward lease of the same Animation loaded by TransitionAnimation.
pub fn loaded_reference(animation: Arc<Animation>) -> Reference {
    unsafe { Reference::from_class_parts( Arc::into_raw(animation).cast(),
        retain_loaded_animation, release_loaded_animation, native_application_abi::ReferenceClass::LOADED_ANIMATION) }
}

// API: C:android.view.animation.Transformation#<init>()
unsafe extern "C" fn retain_transformation(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Transformation>());
}
// API: C:android.view.animation.Transformation#<init>()
unsafe extern "C" fn release_transformation(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Transformation>()));
}

fn animation_output(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

unsafe fn animation_from_sdk<'a>(value: *const Reference) -> Result<&'a Animation, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(native_application_abi::ReferenceClass::LOADED_ANIMATION) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    value.as_ptr().cast::<Animation>().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
}

/// # Safety
/// The output receives one owned Framework Animation reference.
// API: C:android.view.animation.AlphaAnimation#<init>(float,float)
#[no_mangle]
pub unsafe extern "C" fn native_view_animation_sdk_new_alpha(from: f32, to: f32, out: *mut Reference) {
    out.write(loaded_reference(Arc::new(crate::native_view_animation::AlphaAnimation::new(from, to).into_animation())));
}

/// # Safety
/// The animation is a live lease from this SDK owner.
// API: M:android.view.animation.Animation#setDuration(long)
#[no_mangle]
pub unsafe extern "C" fn native_view_animation_sdk_set_duration(value: *const Reference, duration: i64)
    -> *mut c_void {
    animation_output(animation_from_sdk(value).and_then(|animation| animation.set_duration(duration)))
}

/// # Safety
/// The animation is a live lease from this SDK owner. The output is writable.
// API: M:android.view.animation.Animation#initialize(int,int,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_view_animation_sdk_initialize(value: *const Reference,
    width: i32, height: i32, parent_width: i32, parent_height: i32) -> *mut c_void {
    animation_output(animation_from_sdk(value).and_then(|animation|
        animation.initialize(width, height, parent_width, parent_height)))
}

/// # Safety
/// The animation is a live lease from this SDK owner.
// API: M:android.view.animation.Animation#restrictDuration(long)
#[no_mangle]
pub unsafe extern "C" fn native_view_animation_sdk_restrict(value: *const Reference, limit: i64) -> *mut c_void {
    animation_output(animation_from_sdk(value).and_then(|animation| animation.restrict_duration(limit)))
}

/// # Safety
/// The animation is a live lease from this SDK owner.
// API: M:android.view.animation.Animation#scaleCurrentDuration(float)
#[no_mangle]
pub unsafe extern "C" fn native_view_animation_sdk_scale(value: *const Reference, scale: f32) -> *mut c_void {
    animation_output(animation_from_sdk(value).map(|animation| animation.scale_current_duration(scale)))
}

/// # Safety
/// The animation is a live lease from this SDK owner and the output is writable.
// API: M:android.view.animation.Animation#computeDurationHint()
#[no_mangle]
pub unsafe extern "C" fn native_view_animation_sdk_duration_hint(value: *const Reference,
    out: *mut i64) -> *mut c_void {
    animation_output(animation_from_sdk(value).map(|animation| out.write(animation.compute_duration_hint())))
}

/// # Safety
/// The output receives one owned Framework Transformation reference.
// API: C:android.view.animation.Transformation#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_view_animation_sdk_new_transformation(out: *mut Reference) {
    out.write(unsafe { Reference::from_class_parts( Arc::into_raw(Arc::new(Transformation::new())).cast(),
        retain_transformation, release_transformation, native_application_abi::ReferenceClass::ANIMATION_TRANSFORMATION) });
}

/// # Safety
/// Both references are live SDK leases and the frame outputs are writable arrays of nine
/// matrix entries and four inset entries, respectively.
// API: M:android.view.animation.Animation#getTransformation(long,android.view.animation.Transformation)
#[no_mangle]
pub unsafe extern "C" fn native_view_animation_sdk_sample(value: *const Reference,
    transform: *const Reference, millis: i64, x: f32, y: f32, matrix: *mut [f32; 9],
    alpha: *mut f32, insets: *mut [i32; 4]) -> *mut c_void {
    animation_output((|| {
        let animation = animation_from_sdk(value)?;
        let transform = transform.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !transform.has_class(native_application_abi::ReferenceClass::ANIMATION_TRANSFORMATION) {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        let transform = transform.as_ptr().cast::<Transformation>()
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        transform.clear();
        animation.get_transformation(millis, transform)?;
        transform.post_translate(x, y);
        matrix.write(transform.matrix_values());
        alpha.write(transform.alpha());
        insets.write(transform.insets());
        Ok(())
    })())
}
