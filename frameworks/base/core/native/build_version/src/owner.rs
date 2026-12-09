// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Build.java
//   Copyright (C) 2007 The Android Open Source Project

//! Build.VERSION reads from the original Build owner's process snapshot.
use crate::native_build_time_owner::version::fields;
pub use crate::native_build_time_owner::version::{codename, resources_sdk_int, sdk_int};
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

mod value;
pub use value::Version;

/// Same public SDK_INT field, with the existing snapshot's Native failure contract.
/// # Safety
/// `value` and `failure` are writable. On failure, failure receives one owned
/// CallbackFailure. On success,
/// value is initialized and failure is untouched. The caller initializes failure to null.
// API: F:android.os.Build.VERSION#SDK_INT
#[no_mangle]
pub unsafe extern "C" fn native_build_version_sdk_int_read(
    value: *mut i32,
    failure: *mut *mut c_void,
) -> bool {
    match sdk_int() {
        Ok(sdk) => {
            value.write(sdk);
            true
        }
        Err(cause) => {
            failure.write(cause.clone().into_owned_handle());
            false
        }
    }
}
/// Same public CODENAME field; no consumer-time property query or APP snapshot.
/// # Safety
/// The receiver/context are valid for this synchronous borrow.
/// `failure` is writable and receives one owned
/// CallbackFailure only on failure. The caller initializes failure to null.
// API: F:android.os.Build.VERSION#CODENAME
#[no_mangle]
pub unsafe extern "C" fn native_build_version_codename_read(
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize),
    failure: *mut *mut c_void,
) -> bool {
    match codename() {
        Ok(value) => {
            let value: Vec<u16> = value.to_vec();
            receive(context, value.as_ptr(), value.len());
            true
        }
        Err(cause) => {
            failure.write(cause.clone().into_owned_handle());
            false
        }
    }
}
/// Original MIN_SUPPORTED_TARGET_SDK_INT from this same nested Build.VERSION initialization.
pub fn min_supported_target_sdk_int() -> Result<i32, CallbackFailure> {
    Ok(fields()?.min_supported_target_sdk_int)
}

/// Firmware's original initially shipped API level.
pub fn device_initial_sdk_int() -> Result<i32, String> {
    fields().map(|version| version.device_initial_sdk_int).map_err(version_error)
}

/// The original release and active preview names used in package/resource parsing.
pub fn version() -> Result<Version, String> {
    let snapshot = fields().map_err(version_error)?;
    let names = snapshot.active_codenames.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut active_codenames = Vec::with_capacity(names.len());
    for name in names.iter() {
        if name.contains(&0) {
            return Err("Build.VERSION snapshot failed".to_owned());
        }
        active_codenames.push(String::from_utf16_lossy(name));
    }
    Ok(Version { sdk_int: snapshot.sdk_int, active_codenames })
}

/// Original UsageStatsDatabase.getBuildFingerprint field order.
pub fn usage_stats_build_fingerprint() -> Result<String, String> {
    let version = fields().map_err(version_error)?;
    Ok(format!("{};{};{}",
        String::from_utf16_lossy(&version.release),
        String::from_utf16_lossy(&version.codename),
        String::from_utf16_lossy(&version.incremental)))
}

fn version_error(error: CallbackFailure) -> String {
    let message = error.to_string();
    // Keep the previous callers' error text contract for original snapshot failures.
    let bytes = &message.as_bytes()[..message.len().min(511)];
    let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
    if end == 0 {
        "Build.VERSION snapshot failed".to_owned()
    } else {
        String::from_utf8_lossy(&bytes[..end]).into_owned()
    }
}
