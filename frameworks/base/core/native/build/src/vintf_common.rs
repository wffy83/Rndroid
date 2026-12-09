// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/VintfObject.java
//   Copyright (C) 2017 The Android Open Source Project
// frameworks/base/core/java/android/os/VintfRuntimeInfo.java
//   Copyright (C) 2017 The Android Open Source Project

//! Synchronous language loans for the two original libvintf Java facades.
//! Native libvintf owns all manifests, matrices, RuntimeInfo caches and locks.
//! These collectors own only this call's returned String/array values. They
//! release partial results on CF, after the original C++ borrower has returned.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_core_oj::native_java_lang_string::value::SharedUtf16;
use native_handler_runtime::CallbackFailure;
use std::ffi::{c_char, c_void, CStr};
use std::sync::Arc;

pub(in crate::native_build_time_owner) type Receive = unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;
pub(in crate::native_build_time_owner) type Begin = unsafe extern "C" fn(*mut c_void, usize) -> *mut c_void;
pub(in crate::native_build_time_owner) type TextCall = unsafe extern "C" fn(*mut c_void, Receive) -> *mut c_void;
pub(in crate::native_build_time_owner) type ArrayCall = unsafe extern "C" fn(*mut c_void, Begin, Receive) -> *mut c_void;
pub(in crate::native_build_time_owner) unsafe fn string(
    input: *const c_char,
) -> Result<Option<SharedUtf16>, CallbackFailure> {
    if input.is_null() {
        return Ok(None);
    }
    // Exactly NewStringUTF, including modified UTF-8/four-byte compatibility,
    // embedded C terminator and malformed-input behavior, in shared CoreLibart.
    let units = native_core_libart::native_string_factory_owner::from_platform_c_str(
        CStr::from_ptr(input),
    )?;
    // Existing canonical Core String; Arc metadata retains its standard Rust
    // allocation contract. No injected C++/Arc allocation failure is claimed.
    Ok(Some(Arc::new(units)))
}
pub(in crate::native_build_time_owner) fn finish(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}
// ABI-INTEROP: toJavaStringArray, MAP_STRING_METHOD
pub(in crate::native_build_time_owner) unsafe extern "C" fn receive_text(
    context: *mut c_void,
    input: *const c_char,
) -> *mut c_void {
    match string(input) {
        Ok(value) => {
            *context.cast::<Option<SharedUtf16>>() = value;
            std::ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}
pub(in crate::native_build_time_owner) fn text(call: TextCall) -> Result<Option<SharedUtf16>, CallbackFailure> {
    let mut result = None;
    finish(unsafe {
        call(
            (&mut result as *mut Option<SharedUtf16>).cast(),
            receive_text,
        )
    })?;
    Ok(result)
}
pub(in crate::native_build_time_owner) unsafe fn reserve(values: &mut Vec<SharedUtf16>, size: usize) -> *mut c_void {
    match values.try_reserve_exact(size) {
        Ok(()) => std::ptr::null_mut(),
        Err(_) => native_throwable_sdk::out_of_memory_failure().into_owned_handle(),
    }
}
// ABI-INTEROP: toJavaStringArray
unsafe extern "C" fn begin_array(context: *mut c_void, size: usize) -> *mut c_void {
    reserve(&mut *context.cast::<Vec<SharedUtf16>>(), size)
}
// ABI-INTEROP: toJavaStringArray
unsafe extern "C" fn array_string(context: *mut c_void, input: *const c_char) -> *mut c_void {
    match string(input) {
        Ok(Some(value)) => {
            (*context.cast::<Vec<SharedUtf16>>()).push(value);
            std::ptr::null_mut()
        }
        Ok(None) => unreachable!("original libvintf std::string loan is nonnull"),
        Err(original) => original.into_owned_handle(),
    }
}
pub(in crate::native_build_time_owner) fn array(call: ArrayCall) -> Result<Vec<SharedUtf16>, CallbackFailure> {
    let mut result = Vec::new();
    finish(unsafe {
        call(
            (&mut result as *mut Vec<SharedUtf16>).cast(),
            begin_array,
            array_string,
        )
    })?;
    Ok(result)
}
// ABI-INTEROP: android_os_VintfObject_getPlatformSepolicyVersion
pub(in crate::native_build_time_owner) unsafe extern "C" fn runtime_error(
    _context: *mut c_void,
    message: *const c_char,
) -> *mut c_void {
    let result = native_core_libart::native_string_factory_owner::from_platform_c_str(
        CStr::from_ptr(message),
    );
    match result {
        Ok(message) => {
            native_throwable_sdk::runtime_exception_message(Some(&message)).into_owned_handle()
        }
        Err(original) => original.into_owned_handle(),
    }
}
