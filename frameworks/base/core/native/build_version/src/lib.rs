// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Build.VERSION snapshot client. Immutable owner state is never cached per consumer image.
#[cfg(not(target_os = "android"))]
mod value;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
#[cfg(not(target_os = "android"))]
use std::ffi::{c_char, CStr};
#[cfg(not(target_os = "android"))]
pub use value::Version;

extern "C" {
    fn native_build_version_sdk_int_read(value: *mut i32,
        failure:*mut *mut c_void) -> bool;
    fn native_build_version_codename_read(context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize),
        failure:*mut *mut c_void) -> bool;
    #[cfg(not(target_os = "android"))]
    fn native_build_version_device_initial_sdk_read(
        value: *mut i32, error: *mut c_char, capacity: usize,
    ) -> bool;
    #[cfg(not(target_os = "android"))]
    fn native_build_version_read(
        callback: unsafe extern "C" fn(*mut c_void, i32, *const *const c_char, usize) -> bool,
        context: *mut c_void,
        error: *mut c_char,
        capacity: usize,
    ) -> bool;
    #[cfg(not(target_os = "android"))]
    fn native_build_version_usage_fingerprint_read(
        callback: unsafe extern "C" fn(*mut c_void, *const u8, usize),
        context: *mut c_void,
        error: *mut c_char,
        capacity: usize,
    ) -> bool;
}

/// Original SDK_INT from the unique Framework VERSION snapshot.
pub fn sdk_int() -> Result<i32, CallbackFailure> {
    let mut value = 0;
    let mut failure=std::ptr::null_mut();
    if unsafe { native_build_version_sdk_int_read(&mut value, &mut failure) } {
        Ok(value)
    } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
/// Original CODENAME, retaining all code units and reading the same snapshot.
pub fn codename() -> Result<Vec<u16>, CallbackFailure> {
    // API: F:android.os.Build.VERSION#CODENAME
    unsafe extern "C" fn receive(output: *mut c_void, data: *const u16, count: usize) {
        *output.cast::<Option<Vec<u16>>>() = Some(if count == 0 { Vec::new() }
            else { std::slice::from_raw_parts(data, count).to_vec() });
    }
    let mut value: Option<Vec<u16>> = None;
    let mut failure=std::ptr::null_mut();
    if unsafe { native_build_version_codename_read((&mut value as *mut Option<Vec<u16>>).cast(),
        receive, &mut failure) } {
        Ok(value.expect("same snapshot synchronous codename read"))
    } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

/// Hardware's initially shipped API level, using the original zero fallback.
/// The value is retained by the shared Build.VERSION owner, not cached per client.
#[cfg(not(target_os = "android"))]
pub fn device_initial_sdk_int() -> Result<i32, String> {
    let mut value = 0;
    let mut error = [0 as c_char; 512];
    // SAFETY: Both output buffers are writable and live throughout the call.
    if unsafe { native_build_version_device_initial_sdk_read(
        &mut value, error.as_mut_ptr(), error.len()) } {
        Ok(value)
    } else {
        // SAFETY: The buffer is zero-initialized and the owner NUL-terminates errors.
        let detail = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
        Err(if detail.is_empty() { "Build.VERSION snapshot failed".to_owned() }
            else { detail.into_owned() })
    }
}

/// Reads the shared original Build.VERSION values through its narrow C boundary.
#[cfg(not(target_os = "android"))]
pub fn version() -> Result<Version, String> {
    unsafe extern "C" fn collect(
        context: *mut c_void,
        sdk: i32,
        codenames: *const *const c_char,
        count: usize,
    ) -> bool {
        let output = &mut *context.cast::<Version>();
        output.sdk_int = sdk;
        for index in 0..count {
            let Ok(name) = CStr::from_ptr(*codenames.add(index)).to_str() else { return false };
            output.active_codenames.push(name.to_owned());
        }
        true
    }
    let mut result = Version {
        sdk_int: 0,
        active_codenames: Vec::new(),
    };
    let mut error = [0 as c_char; 512];
    // SAFETY: Output and error storage live for the synchronous callback.
    if unsafe {
        native_build_version_read(
            collect,
            (&mut result as *mut Version).cast(),
            error.as_mut_ptr(),
            error.len(),
        )
    } {
        Ok(result)
    } else {
        // SAFETY: Error storage is zero-initialized and always NUL-terminated.
        let detail = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
        Err(if detail.is_empty() {
            "Build.VERSION snapshot failed".to_owned()
        } else {
            detail.into_owned()
        })
    }
}

/// API-34 UsageStatsDatabase build string from the one shared Build.VERSION snapshot.
#[cfg(not(target_os = "android"))]
pub fn usage_stats_build_fingerprint() -> Result<String, String> {
    unsafe extern "C" fn collect(context: *mut c_void, data: *const u8, length: usize) {
        *context.cast::<Option<String>>() = Some(String::from_utf8_lossy(
            std::slice::from_raw_parts(data, length)).into_owned());
    }
    let mut result = None;
    let mut error = [0 as c_char; 512];
    if unsafe { native_build_version_usage_fingerprint_read(collect,
        (&mut result as *mut Option<String>).cast(), error.as_mut_ptr(), error.len()) } {
        Ok(result.expect("Build.VERSION fingerprint callback"))
    } else {
        let detail = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
        Err(if detail.is_empty() { "Build.VERSION snapshot failed".to_owned() }
            else { detail.into_owned() })
    }
}
