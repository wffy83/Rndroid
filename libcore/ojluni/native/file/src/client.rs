// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless narrow-C client; cached startup directory remains in the original libcore owner.

#[cfg(not(native_framework_libcore))]
extern crate self as native_file_system_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::ffi::c_void;
extern "C" {
    fn native_file_system_absolute_path_utf16(
        path: *const u16,
        length: usize,
        callback: unsafe extern "C" fn(*mut c_void, bool, *const u16, usize),
        context: *mut c_void,
    );
}

unsafe extern "C" fn receive(
    context: *mut c_void,
    success: bool,
    units: *const u16,
    length: usize,
) {
    let value = std::slice::from_raw_parts(units, length);
    *context.cast::<Option<Result<Vec<u16>, String>>>() = Some(if success {
        Ok(value.to_vec())
    } else {
        Err(String::from_utf16_lossy(value))
    });
}

/// Original File(String).getAbsolutePath value, without stat/canonicalization/current-cwd drift.
pub fn absolute_path(path: &str) -> Result<String, String> {
    let units: Vec<u16> = path.to_utf16_vec();
    String::from_utf16(&absolute_path_utf16(&units)?).map_err(|error| error.to_string())
}

/// Original File path value, retaining all UTF-16 code units for libcore URI consumers.
pub fn absolute_path_utf16(path: &[u16]) -> Result<Vec<u16>, String> {
    let mut result: Option<Result<Vec<u16>, String>> = None;
    unsafe {
        native_file_system_absolute_path_utf16(
            path.as_ptr(),
            path.len(),
            receive,
            (&mut result as *mut Option<Result<Vec<u16>, String>>).cast(),
        )
    };
    result.unwrap_or_else(|| Err("File absolute-path callback was not delivered".to_owned()))
}
