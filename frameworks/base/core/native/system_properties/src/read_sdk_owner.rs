// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/SystemProperties.java
//   Copyright (C) 2006 The Android Open Source Project

//! Public API reads dispatch to the same complete Framework SystemProperties owner.
use crate::native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
unsafe fn key<'a>(input: *const u16, length: usize, present: bool) -> Option<&'a [u16]> {
    if !present {
        None
    } else if length == 0 {
        Some(&[])
    } else {
        Some(std::slice::from_raw_parts(input, length))
    }
}
fn finish(result: Result<(), CallbackFailure>) -> *mut c_void {
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original nullable get(String), returning exact UTF-16 or its original Throwable.
/// # Safety
/// Present input and writable output context/receiver stay live synchronously.
// API: M:android.os.SystemProperties#get(String)
#[no_mangle]
pub unsafe extern "C" fn native_system_properties_sdk_get(
    input: *const u16,
    length: usize,
    present: bool,
    output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
) -> *mut c_void {
    finish((|| {
        let value = super::SystemProperties::get(key(input, length, present))?;
        if !receive(output, value.as_ptr(), value.len()) {
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        Ok(())
    })())
}
/// Original boolean read, with the same Bionic handle and libbase parser as the Java unit.
/// # Safety
/// Present key units and success-only output slot are live synchronous loans.
// API: M:android.os.SystemProperties#getBoolean(String,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_system_properties_sdk_get_boolean(
    input: *const u16,
    length: usize,
    present: bool,
    fallback: bool,
    output: *mut bool,
) -> *mut c_void {
    finish((|| {
        output.write(super::SystemProperties::get_boolean(
            key(input, length, present),
            fallback,
        )?);
        Ok(())
    })())
}
/// Original integral read and default.
/// # Safety
/// Present key units and success-only output slot are live synchronous loans.
// API: M:android.os.SystemProperties#getInt(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_system_properties_sdk_get_int(
    input: *const u16,
    length: usize,
    present: bool,
    fallback: i32,
    output: *mut i32,
) -> *mut c_void {
    finish((|| {
        output.write(super::SystemProperties::get_int(
            key(input, length, present),
            fallback,
        )?);
        Ok(())
    })())
}
/// Original hidden platform API used by reference Settings, dispatched by its APP SDK only.
/// # Safety
/// Present UTF-16 input spans are borrowed synchronously. Nonnull failure transfers one handle.
// API: M:android.os.SystemProperties#set(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_system_properties_sdk_set(
    key_input: *const u16,
    key_length: usize,
    key_present: bool,
    value_input: *const u16,
    value_length: usize,
    value_present: bool,
) -> *mut c_void {
    finish(super::SystemProperties::set(
        key(key_input, key_length, key_present),
        key(value_input, value_length, value_present),
    ))
}
/// Original get(String,String), retaining null-key and nullable-default semantics.
/// # Safety
/// Present input/default spans and the synchronous output receiver are valid through return.
// API: M:android.os.SystemProperties#get(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_system_properties_sdk_get_default(
    input: *const u16,
    length: usize,
    present: bool,
    fallback: *const u16,
    fallback_length: usize,
    fallback_present: bool,
    output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
) -> *mut c_void {
    finish((|| {
        let value = super::SystemProperties::get_with_default(
            key(input, length, present),
            key(fallback, fallback_length, fallback_present),
        )?;
        if !receive(output, value.as_ptr(), value.len()) {
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        Ok(())
    })())
}
/// Original getLong(String,long), with a full-width signed fallback and result.
/// # Safety
/// Present key and success-only output slot are live synchronous loans.
// API: M:android.os.SystemProperties#getLong(String,long)
#[no_mangle]
pub unsafe extern "C" fn native_system_properties_sdk_get_long(
    input: *const u16,
    length: usize,
    present: bool,
    fallback: i64,
    output: *mut i64,
) -> *mut c_void {
    finish((|| {
        output.write(super::SystemProperties::get_long(
            key(input, length, present),
            fallback,
        )?);
        Ok(())
    })())
}
