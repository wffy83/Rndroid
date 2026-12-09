// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/SystemProperties.java
// Copyright (C) 2006 The Android Open Source Project

//! Stateless SystemProperties API client. No callbacks, caches or property authority.

#[cfg(not(native_framework_libcore))]
extern crate self as native_system_properties_read_sdk;

use native_handler_runtime::CallbackFailure;
use std::{borrow::Cow, ffi::c_void};
extern "C" {
    fn native_system_properties_sdk_get(
        key: *const u16,
        length: usize,
        present: bool,
        output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
    ) -> *mut c_void;
    fn native_system_properties_sdk_get_boolean(
        key: *const u16,
        length: usize,
        present: bool,
        fallback: bool,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_system_properties_sdk_get_int(
        key: *const u16,
        length: usize,
        present: bool,
        fallback: i32,
        output: *mut i32,
    ) -> *mut c_void;
    fn native_system_properties_sdk_get_default(
        key: *const u16,
        length: usize,
        present: bool,
        fallback: *const u16,
        fallback_length: usize,
        fallback_present: bool,
        output: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
    ) -> *mut c_void;
    fn native_system_properties_sdk_get_long(
        key: *const u16,
        length: usize,
        present: bool,
        fallback: i64,
        output: *mut i64,
    ) -> *mut c_void;

}
// API: M:android.os.SystemProperties#get(String)
unsafe extern "C" fn receive(context: *mut c_void, input: *const u16, length: usize) -> bool {
    let out = &mut *context.cast::<Vec<u16>>();
    if out.try_reserve_exact(length).is_err() {
        return false;
    }
    if length != 0 {
        out.extend_from_slice(std::slice::from_raw_parts(input, length));
    }
    true
}

fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}
// Literal-property convenience uses a stack span; it does not allocate a UTF-16 temporary
// on ordinary flag reads. Long keys still work and are not truncated to this scratch size.
fn key_units<'a>(
    key: &str,
    scratch: &'a mut [u16; 128],
) -> Result<Cow<'a, [u16]>, CallbackFailure> {
    let mut used = 0;
    for value in key.encode_utf16() {
        if used == scratch.len() {
            let mut out = Vec::new();
            out.try_reserve_exact(key.len())
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            out.extend(key.encode_utf16());
            return Ok(Cow::Owned(out));
        }
        scratch[used] = value;
        used += 1;
    }
    Ok(Cow::Borrowed(&scratch[..used]))
}
/// Full original nullable UTF-16 get(String).
pub fn get_utf16(key: Option<&[u16]>) -> Result<Vec<u16>, CallbackFailure> {
    let mut out = Vec::new();
    complete(unsafe {
        native_system_properties_sdk_get(
            key.map_or(std::ptr::null(), |v| v.as_ptr()),
            key.map_or(0, |v| v.len()),
            key.is_some(),
            (&mut out as *mut Vec<u16>).cast(),
            receive,
        )
    })?;
    Ok(out)
}
/// UTF-8 convenience for existing literal-property consumers; exact strings use get_utf16.
pub fn get(key: &str) -> Result<String, CallbackFailure> {
    let mut scratch = [0; 128];
    let key = key_units(key, &mut scratch)?;
    String::from_utf16(&get_utf16(Some(&key))?).map_err(CallbackFailure::new)
}
/// Original getBoolean(String,boolean), including null-key exception semantics.
pub fn get_boolean_utf16(key: Option<&[u16]>, fallback: bool) -> Result<bool, CallbackFailure> {
    let mut out = std::mem::MaybeUninit::uninit();
    complete(unsafe {
        native_system_properties_sdk_get_boolean(
            key.map_or(std::ptr::null(), |v| v.as_ptr()),
            key.map_or(0, |v| v.len()),
            key.is_some(),
            fallback,
            out.as_mut_ptr(),
        )
    })?;
    Ok(unsafe { out.assume_init() })
}
/// Literal-key convenience over the same shared API.
pub fn get_boolean(key: &str, fallback: bool) -> Result<bool, CallbackFailure> {
    let mut scratch = [0; 128];
    let key = key_units(key, &mut scratch)?;
    get_boolean_utf16(Some(&key), fallback)
}
/// Original getInt(String,int), including null-key exception semantics.
pub fn get_int_utf16(key: Option<&[u16]>, fallback: i32) -> Result<i32, CallbackFailure> {
    let mut out = std::mem::MaybeUninit::uninit();
    complete(unsafe {
        native_system_properties_sdk_get_int(
            key.map_or(std::ptr::null(), |v| v.as_ptr()),
            key.map_or(0, |v| v.len()),
            key.is_some(),
            fallback,
            out.as_mut_ptr(),
        )
    })?;
    Ok(unsafe { out.assume_init() })
}
/// Literal-key convenience over the same shared API.
pub fn get_int(key: &str, fallback: i32) -> Result<i32, CallbackFailure> {
    let mut scratch = [0; 128];
    let key = key_units(key, &mut scratch)?;
    get_int_utf16(Some(&key), fallback)
}

/// Full original UTF-16 get(String,String), including nullable default values.
pub fn get_with_default_utf16(
    key: Option<&[u16]>,
    fallback: Option<&[u16]>,
) -> Result<Vec<u16>, CallbackFailure> {
    let mut out = Vec::new();
    complete(unsafe {
        native_system_properties_sdk_get_default(
            key.map_or(std::ptr::null(), |v| v.as_ptr()),
            key.map_or(0, |v| v.len()),
            key.is_some(),
            fallback.map_or(std::ptr::null(), |v| v.as_ptr()),
            fallback.map_or(0, |v| v.len()),
            fallback.is_some(),
            (&mut out as *mut Vec<u16>).cast(),
            receive,
        )
    })?;
    Ok(out)
}
/// Original full-width UTF-16 getLong.
pub fn get_long_utf16(key: Option<&[u16]>, fallback: i64) -> Result<i64, CallbackFailure> {
    let mut out = std::mem::MaybeUninit::uninit();
    complete(unsafe {
        native_system_properties_sdk_get_long(
            key.map_or(std::ptr::null(), |v| v.as_ptr()),
            key.map_or(0, |v| v.len()),
            key.is_some(),
            fallback,
            out.as_mut_ptr(),
        )
    })?;
    Ok(unsafe { out.assume_init() })
}
