// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/InsetsSource.java
// Copyright (C) 2018 The Android Open Source Project

//! Same InsetsSource and its final mFrame Rect projection, issued by this allocator.
use super::*;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
/// Same original source identity retained by an original peekSource result.
/// # Safety
/// source is a live original Source from this allocator during retain.
pub unsafe fn source_reference(source: *const c_void) -> Reference {
    native_insets_source_retain(source);
    unsafe { Reference::from_class_parts(source, native_insets_source_retain, native_insets_source_release, native_application_abi::ReferenceClass::INSETS_SOURCE) }
}
/// Same issuing owner check before opaque source field access.
/// # Safety
/// value is live throughout validation; returned handle remains borrowed from it.
pub unsafe fn source_from_borrowed_reference(value: &Reference) -> Result<*const c_void, CallbackFailure> {
    if !value.has_class(native_application_abi::ReferenceClass::INSETS_SOURCE) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "InsetsSource SDK reference has an unpaired allocating issuer")));
    }
    Ok(value.as_ptr())
}
fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: M:android.view.InsetsSource#getFrame()
unsafe extern "C" fn retain_frame(value: *const c_void) { native_insets_source_retain(value); }
// API: M:android.view.InsetsSource#getFrame()
unsafe extern "C" fn release_frame(value: *const c_void) { native_insets_source_release(value); }
// API: M:android.view.InsetsSource#isVisible()
#[no_mangle]
/// Original InsetsSource API operation without copying its mutable field objects.
/// # Safety
/// References remain live and output slots are aligned and writable for the returned scalar/reference or four-int frame.
pub unsafe extern "C" fn native_insets_source_sdk_visible(value: *const Reference, output: *mut bool) -> *mut c_void {
    complete((|| { let value = source_from_borrowed_reference(value.as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        output.write(source_is_visible(value)); Ok(()) })())
}
// API: M:android.view.InsetsSource#getFrame()
#[no_mangle]
/// Original InsetsSource API operation without copying its mutable field objects.
/// # Safety
/// References remain live and output slots are aligned and writable for the returned scalar/reference or four-int frame.
pub unsafe extern "C" fn native_insets_source_sdk_frame(value: *const Reference, output: *mut Reference) -> *mut c_void {
    complete((|| { let value = source_from_borrowed_reference(value.as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        retain_frame(value); output.write(unsafe { Reference::from_class_parts(value, retain_frame, release_frame, FRAME_REFERENCE_CLASS.identity()) }); Ok(()) })())
}
// API: F:android.graphics.Rect#left, F:android.graphics.Rect#top, F:android.graphics.Rect#right, F:android.graphics.Rect#bottom
#[no_mangle]
/// Original InsetsSource API operation without copying its mutable field objects.
/// # Safety
/// References remain live and output slots are aligned and writable for the returned scalar/reference or four-int frame.
pub unsafe extern "C" fn native_insets_source_sdk_frame_values(value: *const Reference, output: *mut i32) -> *mut c_void {
    complete((|| { let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !value.has_class(FRAME_REFERENCE_CLASS.identity()) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "InsetsSource Rect field reference has an unpaired issuer")));
        }
        let frame = source_frame(value.as_ptr()); std::ptr::copy_nonoverlapping(frame.as_ptr(), output, 4); Ok(()) })())
}

static FRAME_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
