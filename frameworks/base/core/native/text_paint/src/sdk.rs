// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/text/TextPaint.java
// Copyright (C) 2006 The Android Open Source Project

//! Canonical TextPaint API object in the original Framework owner.
//! Its inherited Paint stays at the same allocation for the whole lifetime.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_text_paint::TextPaint;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::{Arc,Mutex}};
/// Transfers the same TextPaint allocation into an owned canonical API reference.
pub fn reference(fields:Arc<Mutex<TextPaint>>)->Reference{unsafe { Reference::from_class_parts(Arc::into_raw(fields).cast(),retain,release, REFERENCE_CLASS.identity()) }}
/// # Safety
/// Original TextPaint API issuer retained on the original serialized UI owner.
pub unsafe fn acquire(reference:&Reference)->Result<Arc<Mutex<TextPaint>>,CallbackFailure>{
    if !reference.has_class(REFERENCE_CLASS.identity()){
        return Err(native_throwable_sdk::class_cast_message(Some(&"Object cannot be cast to android.text.TextPaint".to_utf16_vec())));}
    Arc::increment_strong_count(reference.as_ptr().cast::<Mutex<TextPaint>>());Ok(Arc::from_raw(reference.as_ptr().cast::<Mutex<TextPaint>>()))
}
// API: C:android.text.TextPaint#<init>(), C:android.text.TextPaint#<init>(int)
unsafe extern "C" fn retain(data:*const c_void){Arc::increment_strong_count(data.cast::<Mutex<TextPaint>>());}
// API: C:android.text.TextPaint#<init>(), C:android.text.TextPaint#<init>(int)
unsafe extern "C" fn release(data:*const c_void){drop(Arc::from_raw(data.cast::<Mutex<TextPaint>>()));}
// API: C:android.text.TextPaint#<init>(), C:android.text.TextPaint#<init>(int)
/// Constructs the original TextPaint and returns its same inherited native Paint handle.
/// # Safety
/// Both outputs must be writable; Reference storage is uninitialized and outputs
/// are read only on success. The Paint handle remains borrowed under that Reference.
#[no_mangle]
pub unsafe extern "C" fn native_text_paint_sdk_new(flags:i32,output:*mut Reference,paint:*mut *mut c_void)->*mut c_void{
    let result=(||{let mut value=TextPaint::new(flags as u32)?;let handle=value.paint.as_native_handle();
        let value=reference(Arc::new(Mutex::new(value)));output.write(value);paint.write(handle);Ok::<_,CallbackFailure>(())})();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
