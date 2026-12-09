// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! frameworks/base/core/java/android/util/CharsetUtils.java, all declared methods.
//! The original JNI owner retains its bounds/NUL control flow; the one existing
//! ART platform-string library retains its actual codec and validation state.
//! No reference fields or cross-call holds: String/address/context loans end on return.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_android_util_charset_utils;

#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_core_oj::native_java_lang_string::value::SharedUtf16;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::{c_char, c_void, CStr},
    sync::Arc,
};

extern "C" {
    fn native_android_util_charset_to_modified_utf8(
        source: *const u16,
        length: i32,
        destination: i64,
        offset: i32,
        capacity: i32,
    ) -> i32;
    fn native_android_util_charset_from_modified_utf8(
        source: i64,
        offset: i32,
        length: i32,
        context: *mut c_void,
        create: unsafe extern "C" fn(*mut c_void, *const c_char) -> bool,
    );
}

/// Same original encoding operation with Native buffer borrowing instead of a
/// VMRuntime.addressOf integer. Bounds and the spare NUL are checked by the
/// original C++ operation before it writes; no copy of the codec is introduced.
pub fn to_modified_utf8_buffer(
    source: &[u16], destination: &mut [u8], offset: usize,
) -> Result<i32, CallbackFailure> {
    let length = i32::try_from(source.len())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    let capacity = i32::try_from(destination.len())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    // A nonrepresentable offset cannot satisfy the original positive-capacity
    // check. -1 keeps that original failure path without narrowing/wrapping it.
    let offset = i32::try_from(offset).unwrap_or(-1);
    Ok(unsafe { to_modified_utf8_region(source.as_ptr(), length,
        destination.as_mut_ptr() as usize as i64, offset, capacity) })
}

/// Native loan form of fromModifiedUtf8Bytes. The same C++ operation temporarily
/// replaces and restores the spare byte; no buffer alias crosses this loan.
/// ArtFastDataInput may consume exactly the remaining buffer bytes. Its Java
/// raw address has no allocation bound, whereas this loan must provide real
/// storage for that temporary NUL. Only that boundary needs a terminated copy.
pub fn from_modified_utf8_buffer(source: &mut [u8], length: usize)
    -> Result<SharedUtf16, CallbackFailure> {
    if length > source.len() || length > i32::MAX as usize {
        return Err(native_throwable_sdk::array_index_out_of_bounds_message(None));
    }
    if length == source.len() {
        let mut terminated = Vec::new();
        terminated.try_reserve_exact(length + 1)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        terminated.extend_from_slice(source);
        terminated.push(0);
        return unsafe { from_modified_utf8_bytes(
            terminated.as_mut_ptr() as usize as i64, 0, length as i32) };
    }
    unsafe { from_modified_utf8_bytes(source.as_mut_ptr() as usize as i64, 0, length as i32) }
}

/// Original public wrapper first dereferences src.length(), then calls the original
/// private native overload with that exact length. No early destination checks are added.
/// # Safety
/// The address follows the original API's live, writable, nonmoving-buffer contract.
/// Whenever the original capacity test permits writing, the actual allocation covers
/// the encoded bytes plus terminator at offset. No alias may invalidate this storage.
pub unsafe fn to_modified_utf8_bytes(
    source: Option<&SharedUtf16>,
    destination: i64,
    offset: i32,
    capacity: i32,
) -> Result<i32, CallbackFailure> {
    let source=source.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
        &"Attempt to invoke virtual method 'int java.lang.String.length()' on a null object reference"
            .encode_utf16().collect::<Vec<_>>())))?;
    let length = i32::try_from(source.as_slice().len())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    Ok(to_modified_utf8_region(
        source.as_slice().as_ptr(),
        length,
        destination,
        offset,
        capacity,
    ))
}
// Original private native overload; callers supply exactly src.length units.
unsafe fn to_modified_utf8_region(
    source: *const u16,
    length: i32,
    destination: i64,
    offset: i32,
    capacity: i32,
) -> i32 {
    native_android_util_charset_to_modified_utf8(source, length, destination, offset, capacity)
}

/// Original native String result, including the temporary terminating NUL and
/// its restoration after successful or failed canonical String construction.
/// # Safety
/// The actual allocation is live/writable at source[offset+length] and readable
/// through the first NUL after offset (including the temporary terminator).
/// Other users cannot invalidate or mutate the bytes during this synchronous call.
pub unsafe fn from_modified_utf8_bytes(
    source: i64,
    offset: i32,
    length: i32,
) -> Result<SharedUtf16, CallbackFailure> {
    let mut result: Option<Result<SharedUtf16, CallbackFailure>> = None;
    native_android_util_charset_from_modified_utf8(
        source,
        offset,
        length,
        (&mut result as *mut Option<Result<SharedUtf16, CallbackFailure>>).cast(),
        create_string,
    );
    result.expect("original C++ String creation callback is synchronous and called once")
}
// Original env->NewStringUTF operation: the same Core StringFactory and shared
// ART algorithm own malformed reporting, 4-byte compatibility and original OOME.
// ABI-INTEROP: android_util_CharsetUtils_fromModifiedUtf8Bytes
unsafe extern "C" fn create_string(context: *mut c_void, source: *const c_char) -> bool {
    let result = native_core_libart::native_string_factory_owner::from_platform_c_str(
        CStr::from_ptr(source),
    )
    .map(|units| Arc::new(units));
    let success = result.is_ok();
    *context.cast::<Option<Result<SharedUtf16, CallbackFailure>>>() = Some(result);
    success
}
