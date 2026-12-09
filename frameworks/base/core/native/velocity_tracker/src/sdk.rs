// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/VelocityTracker.java
// Copyright (C) 2006 The Android Open Source Project

//! Android VelocityTracker API over the same shared Framework owner.
use crate::native_velocity_tracker::{MotionEvent, VelocityTracker, CallbackFailure};
use native_application_abi::{DeclaredReferenceClass, Reference};
use std::{ffi::c_void, sync::Arc};
fn finish(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe fn receiver<'a>(value: *const Reference) -> Result<&'a VelocityTracker, CallbackFailure> {
    let value = value.as_ref().filter(|value| !value.as_ptr().is_null())
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Ok(&*value.as_ptr().cast::<VelocityTracker>())
}
static REFERENCE_CLASS: DeclaredReferenceClass = DeclaredReferenceClass::new();
// API: M:android.view.VelocityTracker#obtain()
unsafe extern "C" fn retain(value: *const c_void) { Arc::increment_strong_count(value.cast::<VelocityTracker>()); }
// API: M:android.view.VelocityTracker#obtain()
unsafe extern "C" fn release(value: *const c_void) { drop(Arc::from_raw(value.cast::<VelocityTracker>())); }
/// # Safety
/// Output adopts one actual Frame VelocityTracker reference.
// API: M:android.view.VelocityTracker#obtain()
#[no_mangle]
pub unsafe extern "C" fn native_velocity_tracker_sdk_obtain(output: *mut Reference) -> *mut c_void {
    finish(VelocityTracker::obtain().map(|value| output.write(unsafe { Reference::from_class_parts(
        Arc::into_raw(value).cast(), retain, release, REFERENCE_CLASS.identity(),
    ) })))
}
/// # Safety
/// The receiver is a live reference issued by obtain; it remains borrowed through RETURN.
// API: M:android.view.VelocityTracker#recycle()
#[no_mangle]
pub unsafe extern "C" fn native_velocity_tracker_sdk_recycle(value: *const Reference) -> *mut c_void {
    finish((|| {
        let receiver = receiver(value)? as *const VelocityTracker;
        Arc::increment_strong_count(receiver);
        let retained = Arc::from_raw(receiver);
        retained.recycle()
    })())
}
/// # Safety
/// Same live Frame receiver through RETURN.
// API: M:android.view.VelocityTracker#clear()
#[no_mangle]
pub unsafe extern "C" fn native_velocity_tracker_sdk_clear(value: *const Reference) -> *mut c_void {
    finish(receiver(value).map(VelocityTracker::clear))
}
/// # Safety
/// Event is null or the actual Frame MotionEvent, borrowed through the native read.
// API: M:android.view.VelocityTracker#addMovement(android.view.MotionEvent)
#[no_mangle]
pub unsafe extern "C" fn native_velocity_tracker_sdk_add(value: *const Reference, event: *const c_void) -> *mut c_void {
    finish(receiver(value).and_then(|value| value.add_movement(event.cast::<MotionEvent>().as_ref())))
}
/// # Safety
/// Same live Frame receiver through RETURN.
// API: M:android.view.VelocityTracker#computeCurrentVelocity(int,float)
#[no_mangle]
pub unsafe extern "C" fn native_velocity_tracker_sdk_compute(value: *const Reference, units: i32, maximum: f32) -> *mut c_void {
    finish(receiver(value).map(|value| value.compute_current_velocity(units, maximum)))
}
/// # Safety
/// Same live receiver and writable output; axis/pointer keep original integer values.
// API: M:android.view.VelocityTracker#getAxisVelocity(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_velocity_tracker_sdk_velocity(value: *const Reference, axis: i32, pointer: i32,
    output: *mut f32) -> *mut c_void {
    finish(receiver(value).map(|value| output.write(value.axis_velocity(axis, pointer))))
}
/// # Safety
/// Same live receiver and writable output.
// API: M:android.view.VelocityTracker#isAxisSupported(int)
#[no_mangle]
pub unsafe extern "C" fn native_velocity_tracker_sdk_axis_supported(value: *const Reference, axis: i32,
    output: *mut bool) -> *mut c_void {
    finish(receiver(value).map(|value| output.write(value.is_axis_supported(axis))))
}
