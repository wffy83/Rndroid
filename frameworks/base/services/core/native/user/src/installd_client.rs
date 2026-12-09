// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production UserDataPreparer client for Android's existing installd authority.

use crate::native_user_state::{UserDataInstallerBackend, UserDataPreparerOperationError};
use std::ffi::{c_char, CStr, CString};
use std::ptr;

/// Stateless client over the process-shared C++ `IInstalld` bridge.
///
/// The bridge resolves the registered service for every synchronous transaction. A Binder death
/// is returned by that transaction and the next operation resolves the replacement service; this
/// owner retains no second connection cache, retry thread, or installd state.
#[derive(Clone, Copy, Debug, Default)]
pub struct NativeUserInstalldClient;

impl NativeUserInstalldClient {
    pub fn new() -> Self {
        Self
    }
}

impl UserDataInstallerBackend for NativeUserInstalldClient {
    fn create_user_data(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        serial_number: i32,
        storage_flags: i32,
    ) -> Result<(), UserDataPreparerOperationError> {
        let volume_uuid = optional_c_string(volume_uuid)
            .map_err(UserDataPreparerOperationError::NativeBoundary)?;
        let mut error = [0 as c_char; 512];
        let mut binder_exception = 0;
        // SAFETY: all input pointers remain live for the synchronous Binder transaction and the
        // bridge writes at most the supplied initialized error-buffer length.
        let result = unsafe {
            native_package_installd_create_user_data(
                optional_ptr(volume_uuid.as_ref()),
                user_id,
                serial_number,
                storage_flags,
                &mut binder_exception,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        bridge_result("createUserData", result, binder_exception, &error)
    }

    fn destroy_user_data(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        storage_flags: i32,
    ) -> Result<(), UserDataPreparerOperationError> {
        let volume_uuid = optional_c_string(volume_uuid)
            .map_err(UserDataPreparerOperationError::NativeBoundary)?;
        let mut error = [0 as c_char; 512];
        let mut binder_exception = 0;
        // SAFETY: all input pointers remain live for the synchronous Binder transaction and the
        // bridge writes at most the supplied initialized error-buffer length.
        let result = unsafe {
            native_package_installd_destroy_user_data(
                optional_ptr(volume_uuid.as_ref()),
                user_id,
                storage_flags,
                &mut binder_exception,
                error.as_mut_ptr(),
                error.len(),
            )
        };
        bridge_result("destroyUserData", result, binder_exception, &error)
    }
}

fn optional_c_string(value: Option<&str>) -> Result<Option<CString>, String> {
    value
        .map(|value| {
            CString::new(value)
                .map_err(|_| "installd volume UUID contains an embedded NUL".to_owned())
        })
        .transpose()
}

fn optional_ptr(value: Option<&CString>) -> *const c_char {
    value.map_or(ptr::null(), |value| value.as_ptr())
}

fn bridge_result(operation: &str, result: i32, binder_exception: i32, error: &[c_char])
    -> Result<(), UserDataPreparerOperationError> {
    if result == 0 {
        return Ok(());
    }
    // SAFETY: every bridge error writer NUL-terminates the live initialized buffer.
    let message = unsafe { CStr::from_ptr(error.as_ptr()) }.to_string_lossy();
    let error = format!("installd {operation} failed ({result}): {message}");
    Err(if binder_exception == 1 {
        UserDataPreparerOperationError::Exception(error)
    } else if binder_exception == 2 {
        UserDataPreparerOperationError::Error(error)
    } else {
        UserDataPreparerOperationError::NativeBoundary(error)
    })
}

extern "C" {
    fn native_package_installd_create_user_data(
        volume_uuid: *const c_char,
        user_id: i32,
        user_serial: i32,
        flags: i32,
        binder_exception: *mut i32,
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;

    fn native_package_installd_destroy_user_data(
        volume_uuid: *const c_char,
        user_id: i32,
        flags: i32,
        binder_exception: *mut i32,
        error_message: *mut c_char,
        error_message_size: usize,
    ) -> i32;
}
