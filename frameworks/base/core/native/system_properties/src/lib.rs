// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/SystemProperties.java
// Copyright (C) 2006 The Android Open Source Project

//! android.os.SystemProperties' string/read-int/write paths, using the existing property service.
use std::ffi::CString;


/// Original preflight argument errors are distinct from property-service failures.
#[derive(Debug)]
pub enum Error {
    /// SystemProperties rejected the supplied value before contacting the service.
    InvalidArgument(String),
    /// Property access failed; libc supplies further diagnostics in logcat.
    Runtime(String),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::InvalidArgument(message) | Self::Runtime(message) => f.write_str(message) }
    }
}
impl std::error::Error for Error {}

extern "C" { fn native_system_properties_parse_int(value: *const std::os::raw::c_char, fallback: i32) -> i32; }
extern "C" { fn native_system_properties_parse_long(value: *const std::os::raw::c_char, fallback: i64) -> i64; }
extern "C" { fn native_system_properties_get_boolean(key: *const std::os::raw::c_char, fallback: bool) -> bool; }

/// Missing properties have the original empty-string default.
pub fn get(key: &str) -> Result<String, Error> {
    rustutils::system_properties::read(key).map(|value| value.unwrap_or_default())
        .map_err(|error| Error::Runtime(format!("SystemProperties.get({key}): {error}")))
}

/// Same boolean spellings as the original libbase ParseBool: lowercase only, no trimming;
/// unknown/empty/missing values return the supplied default. Reuse AOSP's property reader.
pub fn get_boolean(key: &str, fallback: bool) -> Result<bool, Error> {
    // A Java key containing NUL becomes modified UTF-8 and cannot name an Android property;
    // do not truncate it to a different, valid property or manufacture a read exception.
    let key = match CString::new(key) { Ok(key) => key, Err(_) => return Ok(fallback) };
    Ok(unsafe { native_system_properties_get_boolean(key.as_ptr(), fallback) })
}

/// Uses the same ParseInt as the mature SystemProperties JNI entry, without JNI or a VM.
pub fn get_int(key: &str, fallback: i32) -> Result<i32, Error> {
    let value = CString::new(get(key)?).map_err(|error| Error::InvalidArgument(error.to_string()))?;
    Ok(unsafe { native_system_properties_parse_int(value.as_ptr(), fallback) })
}

/// Original native long parser, distinct from Build.getLong's Java decimal-only parser.
pub fn get_long(key: &str, fallback: i64) -> Result<i64, Error> {
    let value = CString::new(get(key)?).map_err(|error| Error::InvalidArgument(error.to_string()))?;
    Ok(unsafe { native_system_properties_parse_long(value.as_ptr(), fallback) })
}

/// Same original write operation as PropertyInvalidatedCache; retains its actual exception.
#[cfg(native_framework_libcore)]
pub use crate::native_system_properties_write::{Error as WriteError, Kind as WriteErrorKind};
#[cfg(not(native_framework_libcore))]
pub use native_system_properties_write::{Error as WriteError, Kind as WriteErrorKind};

#[cfg(not(target_os="android"))]
pub use native_system_properties_write::set;
