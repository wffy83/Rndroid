// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Picture.java
// Copyright (C) 2007 The Android Open Source Project

//! Original Picture SDK projection. Picture/Canvas/recording fields remain in
//! their same Frame owners; APPs receive only original Android API capabilities.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use super::Picture;
use std::{ffi::c_void, sync::Arc};

// API: C:android.graphics.Picture#<init>()
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Picture>()); }
// API: C:android.graphics.Picture#<init>()
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Picture>())); }
fn reference(picture: Arc<Picture>) -> Reference {
    unsafe { Reference::from_class_parts(Arc::into_raw(picture).cast(), retain, release, REFERENCE_CLASS.identity()) }
}
/// Same original Picture argument, checked against its actual API issuer.
/// # Safety
/// value is borrowed throughout the synchronous same-platform API invocation.
pub(crate) unsafe fn from_reference(value: &Reference) -> Result<Arc<Picture>, CallbackFailure> {
    if !value.has_class(REFERENCE_CLASS.identity()) {
        return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "Native Picture argument is not its original allocating API object")));
    }
    Arc::increment_strong_count(value.as_ptr().cast::<Picture>());
    Ok(Arc::from_raw(value.as_ptr().cast::<Picture>()))
}
/// Original empty Picture constructor.
/// # Safety
/// output is exclusive uninitialized storage for the same-version SDK result.
// API: C:android.graphics.Picture#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_picture_sdk_new(output: *mut Reference) -> *mut c_void {
    match Picture::new() {
        Ok(picture) => { output.write(reference(picture)); std::ptr::null_mut() },
        Err(failure) => failure.into_owned_handle(),
    }
}
/// Original PictureCanvas argument, including its actual outward enclosing
/// Picture root; not a borrow of an SDK temporary or new raster Canvas.
/// # Safety
/// source is live, graphics-serialized and output is exclusively writable.
// API: M:android.graphics.Picture#beginRecording(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_picture_sdk_begin_recording(source: *const Reference,
    width: i32, height: i32, output: *mut native_canvas_sdk_abi::Canvas) -> *mut c_void {
    let result = source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(|source| from_reference(source))
        .and_then(|source| source.begin_recording(width,height)?.api_view());
    match result { Ok(canvas) => { output.write(canvas); std::ptr::null_mut() },
        Err(failure) => failure.into_owned_handle() }
}
/// Original endRecording; no forced close or extra finally is inserted.
/// # Safety
/// source is retained and serialized through native recording completion.
// API: M:android.graphics.Picture#endRecording()
#[no_mangle]
pub unsafe extern "C" fn native_picture_sdk_end_recording(source: *const Reference) -> *mut c_void {
    source.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(|source| from_reference(source)).and_then(|source| source.end_recording())
        .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
