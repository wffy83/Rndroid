// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InsetsSourceControl.java
// Copyright (C) 2018 The Android Open Source Project

//! Same issuing InsetsSourceControl, nullable leash and mutable Point field operations.
use super::*;
use native_application_abi::Reference;
use std::ffi::c_void;
impl InsetsSourceControl {
    /// Retain this same constructor-issued control for an actual API argument/result.
    pub fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain, release, REFERENCE_CLASS.identity()) }
    }
    /// Same allocating reference is validated before any opaque owner field access.
    /// # Safety
    /// The reference is live throughout the synchronous retain.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        if !value.has_class(REFERENCE_CLASS.identity()) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "InsetsSourceControl SDK reference has an unpaired allocating issuer")));
        }
        retain(value.as_ptr()); Ok(Arc::from_raw(value.as_ptr().cast()))
    }
}
// API: M:android.view.InsetsSourceControl#getType()
unsafe extern "C" fn retain(value: *const c_void) { Arc::increment_strong_count(value.cast::<InsetsSourceControl>()); }
// API: M:android.view.InsetsSourceControl#getType()
unsafe extern "C" fn release(value: *const c_void) { drop(Arc::from_raw(value.cast::<InsetsSourceControl>())); }
unsafe fn owner(value: *const Reference) -> Result<Arc<InsetsSourceControl>, CallbackFailure> {
    InsetsSourceControl::from_borrowed_reference(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
}
fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: M:android.view.InsetsSourceControl#getType()
#[no_mangle]
/// Same issuing InsetsSourceControl/Point API operation.
/// # Safety
/// Input references are live and issuing-owner compatible; present output slots are nonnull, aligned and writable for the indicated reference or scalar.
pub unsafe extern "C" fn native_insets_source_control_sdk_type(value: *const Reference, output: *mut i32) -> *mut c_void {
    complete(owner(value).map(|value| output.write(value.source_type())))
}
// API: M:android.view.InsetsSourceControl#getLeash()
#[no_mangle]
/// Same issuing InsetsSourceControl/Point API operation.
/// # Safety
/// Input references are live and issuing-owner compatible; present output slots are nonnull, aligned and writable for the indicated reference or scalar.
pub unsafe extern "C" fn native_insets_source_control_sdk_leash(value: *const Reference, output: *mut Reference, present: *mut bool) -> *mut c_void {
    present.write(false);
    complete((|| { if let Some(leash) = owner(value)?.leash() { output.write(leash.as_reference()); present.write(true); } Ok(()) })())
}
const _: native_surface_control_sdk::NullableSurfaceControlGetter = native_insets_source_control_sdk_leash;
// API: M:android.view.InsetsSourceControl#getSurfacePosition()
unsafe extern "C" fn retain_position(value: *const c_void) { Arc::increment_strong_count(value.cast::<Mutex<Point>>()); }
// API: M:android.view.InsetsSourceControl#getSurfacePosition()
unsafe extern "C" fn release_position(value: *const c_void) { drop(Arc::from_raw(value.cast::<Mutex<Point>>())); }
unsafe fn position(value: *const Reference) -> Result<Arc<Mutex<Point>>, CallbackFailure> {
    let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(POSITION_REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "Point SDK reference has an unpaired allocating issuer")));
    }
    retain_position(value.as_ptr()); Ok(Arc::from_raw(value.as_ptr().cast()))
}
// API: M:android.view.InsetsSourceControl#getSurfacePosition()
#[no_mangle]
/// Same issuing InsetsSourceControl/Point API operation.
/// # Safety
/// Input references are live and issuing-owner compatible; present output slots are nonnull, aligned and writable for the indicated reference or scalar.
pub unsafe extern "C" fn native_insets_source_control_sdk_position(value: *const Reference, output: *mut Reference, present: *mut bool) -> *mut c_void {
    present.write(false);
    complete((|| { let point = owner(value)?.surface_position(); let Some(point) = point else { return Ok(()); };
        output.write(unsafe { Reference::from_class_parts(Arc::into_raw(point).cast(), retain_position, release_position, POSITION_REFERENCE_CLASS.identity()) });
        present.write(true); Ok(()) })())
}
// API: F:android.graphics.Point#x, F:android.graphics.Point#y
#[no_mangle]
/// Same issuing InsetsSourceControl/Point API operation.
/// # Safety
/// Input references are live and issuing-owner compatible; present output slots are nonnull, aligned and writable for the indicated reference or scalar.
pub unsafe extern "C" fn native_insets_source_control_sdk_position_field(value: *const Reference, x: bool, output: *mut i32) -> *mut c_void {
    complete((|| { let point = position(value)?;
        let point = point.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        output.write(if x { point.x } else { point.y }); Ok(()) })())
}
// API: M:java.lang.Object#equals(Object)
#[no_mangle]
/// Same issuing InsetsSourceControl/Point API operation.
/// # Safety
/// Input references are live and issuing-owner compatible; present output slots are nonnull, aligned and writable for the indicated reference or scalar.
pub unsafe extern "C" fn native_insets_source_control_sdk_position_equals(value: *const Reference, old: *const Reference, output: *mut bool) -> *mut c_void {
    complete((|| { let point = position(value)?;
        let Some(old) = old.as_ref() else { output.write(false); return Ok(()); };
        let old = position(old)?;
        if Arc::ptr_eq(&point, &old) { output.write(true); return Ok(()); }
        let x = point.lock().unwrap_or_else(std::sync::PoisonError::into_inner).x;
        let old_x = old.lock().unwrap_or_else(std::sync::PoisonError::into_inner).x;
        if x != old_x { output.write(false); return Ok(()); }
        let y = point.lock().unwrap_or_else(std::sync::PoisonError::into_inner).y;
        let old_y = old.lock().unwrap_or_else(std::sync::PoisonError::into_inner).y;
        output.write(y == old_y); Ok(()) })())
}
// API: M:android.view.InsetsSourceControl#release(java.util.function.Consumer), M:android.view.SurfaceControl#release()
#[no_mangle]
/// Same issuing InsetsSourceControl/Point API operation.
/// # Safety
/// Input references are live and issuing-owner compatible; present output slots are nonnull, aligned and writable for the indicated reference or scalar.
pub unsafe extern "C" fn native_insets_source_control_sdk_release_leash(value: *const Reference) -> *mut c_void {
    complete(owner(value).and_then(|value| value.release(SurfaceControl::release)))
}
// API: M:android.view.InsetsSourceControl#getInsetsHint()
#[no_mangle]
/// Same issuing InsetsSourceControl/Point API operation.
/// # Safety
/// Input references are live and issuing-owner compatible; present output slots are nonnull, aligned and writable for the indicated reference or scalar.
pub unsafe extern "C" fn native_insets_source_control_sdk_hint(value: *const Reference, output: *mut i32, present: *mut bool) -> *mut c_void {
    present.write(false);
    complete((|| { if let Some(hint) = owner(value)?.insets_hint() { std::ptr::copy_nonoverlapping(hint.as_ptr(), output, 4); present.write(true); } Ok(()) })())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static POSITION_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
