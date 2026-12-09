// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/CharSequences.java
//   Copyright (C) 2007 The Android Open Source Project

//! Original String construction projections. Default-charset byte arrays keep
//! StringFactory's UTF-8 algorithm; platform C strings use their distinct shared
//! NewStringUTF conversion. No VM/Charset objects or decoder copy is introduced.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use std::ffi::{c_void,c_char,CStr};
extern "C" {
    fn native_string_decode_utf8(bytes: *const i8, length: i32, output: *mut u16) -> i32;
    fn native_string_utf_length(input: *const c_char) -> usize;
    fn native_platform_string_decode(input: *const c_char, output: *mut u16) -> usize;
}
type TextReceiver = unsafe extern "C" fn(*mut c_void, *const u16, usize) -> *mut c_void;
/// Same original default-charset byte-array constructor for in-platform Rust
/// callers. The SDK below and these callers share the existing decoder/body;
/// this introduces no second String allocation state or charset implementation.
pub fn from_utf8_bytes(bytes:Option<&[u8]>)->Result<Vec<u16>,CallbackFailure>{
    match bytes {
        Some(bytes)=>unsafe{decode_utf8_span(bytes.as_ptr(),bytes.len(),true)},
        None=>unsafe{decode_utf8_span(std::ptr::null(),0,false)},
    }
}
// Original checked span/allocation/decoder order, including SDK null/oversize
// handling before any input dereference. No input/user/virtual callback occurs.
unsafe fn decode_utf8_span(bytes:*const u8,length:usize,present:bool)
    ->Result<Vec<u16>,CallbackFailure>{
    if !present { return Err(native_throwable_sdk::null_pointer_failure()); }
    let length = i32::try_from(length).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    let mut value = Vec::new();
    value.try_reserve_exact(length as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    value.resize(length as usize, 0);
    // Same mature decoder used by the original StringFactory fast path:
    // W3C malformed-sequence consumption, U+FFFD, embedded NUL and surrogate
    // treatment are not replaced with Rust UTF-8/ICU lookalike semantics.
    let count = native_string_decode_utf8(bytes.cast(), length, value.as_mut_ptr());
    value.truncate(count as usize);
    Ok(value)
}
/// Original default-charset byte-array constructor. Its result's UTF-16 value
/// is lent synchronously to the same Android API SDK, after actual decoding.
/// # Safety
/// Present input is a readable Java-sized array span; the output receiver and
/// its context remain live through the synchronous call. No C++ object escapes.
// API: C:java.lang.String#<init>(byte[])
#[no_mangle]
pub unsafe extern "C" fn native_string_sdk_from_bytes(bytes: *const u8, length: usize,
    present: bool, context: *mut c_void, receive: TextReceiver) -> *mut c_void {
    let result = decode_utf8_span(bytes,length,present);
    match result {
        Ok(value) => receive(context, value.as_ptr(), value.len()),
        Err(cause) => cause.into_owned_handle(),
    }
}

/// Original NewStringUTF value conversion for a platform NUL-terminated string.
/// Validation/reporting, modified UTF-8, four-byte compatibility and malformed
/// input replacement remain in the same mature shared platform-string owner.
pub fn from_platform_c_str(input:&CStr)->Result<Vec<u16>,CallbackFailure>{
    let length=unsafe{native_string_utf_length(input.as_ptr())};
    if length>i32::MAX as usize{
        return Err(native_throwable_sdk::out_of_memory_message(Some(
            &format!("NewStringUTF input has 2^31 or more characters: {length}")
                .to_utf16_vec())));
    }
    let mut value=Vec::new();
    value.try_reserve_exact(length).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    value.resize(length,0);
    // The input is immutable and output storage is stable/disjoint. No Rust
    // UTF-16 reference remains live while the original C++ decoder writes it.
    let used=unsafe{native_platform_string_decode(input.as_ptr(),value.as_mut_ptr())};
    value.truncate(used);
    Ok(value)
}
