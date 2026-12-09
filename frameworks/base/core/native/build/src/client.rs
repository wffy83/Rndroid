// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Build.java
// Copyright (C) 2007 The Android Open Source Project

//! Stateless client of Build's shared Android property snapshots.
use std::ffi::c_void;

/// Original property failure, not a malformed numeric value (which yields -1000).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Error {
    /// 1: invalid property argument; 2: property runtime failure; 3: original Error/opaque failure.
    pub code: i32,
    /// Original property diagnostic.
    pub message: String,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.message) }
}
impl std::error::Error for Error {}
extern "C" {
    fn native_build_hardware_read(context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
        error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize)) -> bool;
    fn native_build_brand_read(context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
        error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize)) -> bool;
    fn native_build_manufacturer_read(context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
        error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize)) -> bool;
    fn native_build_hw_timeout_multiplier_read(value: *mut i32, context: *mut c_void,
        error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize)) -> bool;
    fn native_build_type_read(context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
        error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize)) -> bool;
    fn native_build_is_emulator_read(value: *mut bool, context: *mut c_void,
        error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize)) -> bool;
    fn native_build_is_user_read(value: *mut bool, context: *mut c_void,
        error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize)) -> bool;
    fn native_build_is_debuggable_read(value: *mut bool, context: *mut c_void,
        error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize)) -> bool;
    fn native_build_is_consistent_read(value: *mut bool, context: *mut c_void,
        error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize)) -> bool;
    fn native_build_model_read(context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
        error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize)) -> bool;
    fn native_build_id_read(context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
        error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize)) -> bool;
    fn native_build_time_read(value: *mut i64, context: *mut c_void,
        error: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize)) -> bool;
}

/// Original signed Build.HW_TIMEOUT_MULTIPLIER, retained by the same process-shared Build owner.
pub fn hw_timeout_multiplier() -> Result<i32, Error> {
    unsafe extern "C" fn error(context: *mut c_void, code: i32, data: *const u8, len: usize) {
        *context.cast::<Option<Error>>() = Some(Error { code,
            message: std::str::from_utf8_unchecked(std::slice::from_raw_parts(data, len)).to_owned() });
    }
    let mut value = 0;
    let mut cause: Option<Error> = None;
    if unsafe { native_build_hw_timeout_multiplier_read(&mut value,
        (&mut cause as *mut Option<Error>).cast(), error) } {
        Ok(value)
    } else { Err(cause.expect("Build property failure contract")) }
}

/// Original Build.IS_EMULATOR from its process-shared Build property snapshot.
pub fn is_emulator() -> Result<bool, Error> {
    unsafe extern "C" fn error(context: *mut c_void, code: i32, data: *const u8, len: usize) {
        *context.cast::<Option<Error>>() = Some(Error { code,
            message: std::str::from_utf8_unchecked(std::slice::from_raw_parts(data, len)).to_owned() });
    }
    let mut value = false; let mut cause = None;
    if unsafe { native_build_is_emulator_read(&mut value, (&mut cause as *mut Option<Error>).cast(), error) } {
        Ok(value)
    } else { Err(cause.expect("Build property failure contract")) }
}

/// Original Build.IS_USER, derived from the shared immutable Build.TYPE.
pub fn is_user() -> Result<bool, Error> {
    unsafe extern "C" fn error(context: *mut c_void, code: i32, data: *const u8, len: usize) {
        *context.cast::<Option<Error>>() = Some(Error { code,
            message: std::str::from_utf8_unchecked(std::slice::from_raw_parts(data, len)).to_owned() });
    }
    let mut value = false;
    let mut cause: Option<Error> = None;
    if unsafe { native_build_is_user_read(&mut value, (&mut cause as *mut Option<Error>).cast(), error) } {
        Ok(value)
    } else { Err(cause.expect("Build property failure contract")) }
}

/// Original Build.isDebuggable, using the shared ro.debuggable snapshot, not Build.TYPE.
pub fn is_debuggable() -> Result<bool, Error> {
    unsafe extern "C" fn error(context: *mut c_void, code: i32, data: *const u8, len: usize) {
        *context.cast::<Option<Error>>() = Some(Error { code,
            message: std::str::from_utf8_unchecked(std::slice::from_raw_parts(data, len)).to_owned() });
    }
    let mut value = false;
    let mut cause: Option<Error> = None;
    if unsafe { native_build_is_debuggable_read(&mut value, (&mut cause as *mut Option<Error>).cast(), error) } {
        Ok(value)
    } else { Err(cause.expect("Build property failure contract")) }
}

/// Original Build.isBuildConsistent; Treble VINTF is checked afresh on each non-eng call.
pub fn is_build_consistent() -> Result<bool, Error> {
    unsafe extern "C" fn error(context: *mut c_void, code: i32, data: *const u8, len: usize) {
        *context.cast::<Option<Error>>() = Some(Error { code,
            message: std::str::from_utf8_unchecked(std::slice::from_raw_parts(data, len)).to_owned() });
    }
    let mut value = false;
    let mut cause: Option<Error> = None;
    if unsafe { native_build_is_consistent_read(&mut value,
        (&mut cause as *mut Option<Error>).cast(), error) } {
        Ok(value)
    } else { Err(cause.expect("Build consistency property failure contract")) }
}

/// Build.MODEL preserves the original UNKNOWN fallback for an empty property.
pub fn model() -> Result<String, Error> {
    read_string(native_build_model_read)
}

/// Build.HARDWARE from the shared Framework snapshot.
pub fn hardware() -> Result<String, Error> { read_string(native_build_hardware_read) }
/// Build.BRAND from the same original Build owner.
pub fn brand() -> Result<String, Error> { read_string(native_build_brand_read) }
/// Build.MANUFACTURER, including Build.getString's UNKNOWN fallback.
pub fn manufacturer() -> Result<String, Error> { read_string(native_build_manufacturer_read) }

/// Original Build.ID, including the UNKNOWN fallback, from the process-shared Build owner.
pub fn id() -> Result<String, Error> {
    read_string(native_build_id_read)
}

/// Original immutable Build.TYPE, shared with Build.IS_USER and every other consumer.
pub fn build_type() -> Result<String, Error> {
    read_string(native_build_type_read)
}

type StringRead = unsafe extern "C" fn(*mut c_void,
    unsafe extern "C" fn(*mut c_void, *const u8, usize),
    unsafe extern "C" fn(*mut c_void, i32, *const u8, usize)) -> bool;

fn read_string(read: StringRead) -> Result<String, Error> {
    struct Reply { value: Option<String>, cause: Option<Error> }
    unsafe extern "C" fn receive(context: *mut c_void, data: *const u8, len: usize) {
        (*context.cast::<Reply>()).value = Some(
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(data, len)).to_owned());
    }
    unsafe extern "C" fn error(context: *mut c_void, code: i32, data: *const u8, len: usize) {
        (*context.cast::<Reply>()).cause = Some(Error { code,
            message: std::str::from_utf8_unchecked(std::slice::from_raw_parts(data, len)).to_owned() });
    }
    let mut reply = Reply { value: None, cause: None };
    if unsafe { read((&mut reply as *mut Reply).cast(), receive, error) } {
        Ok(reply.value.expect("Build string callback contract"))
    } else { Err(reply.cause.expect("Build property failure contract")) }
}

/// Original Build.TIME, retaining its once-per-process snapshot and decimal parser.
pub fn time() -> Result<i64, Error> {
    unsafe extern "C" fn error(context: *mut c_void, code: i32, data: *const u8, len: usize) {
        *context.cast::<Option<Error>>() = Some(Error { code,
            message: std::str::from_utf8_unchecked(std::slice::from_raw_parts(data, len)).to_owned() });
    }
    let mut value = 0;
    let mut cause: Option<Error> = None;
    if unsafe { native_build_time_read(&mut value, (&mut cause as *mut Option<Error>).cast(), error) } {
        Ok(value)
    } else { Err(cause.expect("Build property failure contract")) }
}
