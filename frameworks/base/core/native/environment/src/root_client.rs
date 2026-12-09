// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Environment.java
// Copyright (C) 2007 The Android Open Source Project

//! Stateless client of Environment's process-shared root File; no new environment/cache authority.
use std::{ffi::c_void, ptr::NonNull};
#[cfg(target_os = "android")]
use native_file_path_client::FilePath;

#[cfg(target_os = "android")]
extern "C" {
    fn native_environment_external_storage_directory(context: *mut c_void,
        callback: unsafe extern "C" fn(*mut c_void, *const native_file_path_client::FileReference,
            *mut c_void));
}
/// Original Environment.getExternalStorageDirectory. It returns the allocating StorageVolume's
/// same mPath File, regardless of mounted state, and preserves its original query/array failures.
#[cfg(target_os = "android")]
pub fn external_storage_directory() -> Result<FilePath, native_handler_runtime::CallbackFailure> {
    // API: M:android.os.Environment#getExternalStorageDirectory()
    unsafe extern "C" fn receive(context: *mut c_void,
        file: *const native_file_path_client::FileReference, original: *mut c_void) {
        let value = if !original.is_null() {
            Err(native_handler_runtime::CallbackFailure::from_owned_handle(original))
        } else {
            Ok(FilePath::from_borrowed_reference(file.as_ref()
                .expect("Environment returned its original non-null File")))
        };
        *context.cast::<Option<Result<FilePath, native_handler_runtime::CallbackFailure>>>() = Some(value);
    }
    let mut output = None;
    unsafe { native_environment_external_storage_directory(
        (&mut output as *mut Option<Result<FilePath, native_handler_runtime::CallbackFailure>>).cast(),
        receive); }
    output.expect("synchronous Environment File result")
}

extern "C" {
    fn native_environment_data_path(path: *mut *const u16, length: *mut usize) -> *const c_void;
    fn native_environment_root_failure_release(cause: *mut c_void);
    fn native_environment_root_failure_describe(cause: *const c_void, context: *mut c_void,
        value: unsafe extern "C" fn(*mut c_void, *const u8, usize));
}

/// Retains the original Environment failure at the SDK boundary.
pub struct Failure(NonNull<c_void>);
unsafe impl Send for Failure {}
unsafe impl Sync for Failure {}

impl Drop for Failure {
    fn drop(&mut self) { unsafe { native_environment_root_failure_release(self.0.as_ptr()); } }
}
impl std::fmt::Display for Failure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        unsafe extern "C" fn copy(context: *mut c_void, text: *const u8, len: usize) {
            *context.cast::<String>() = std::str::from_utf8_unchecked(std::slice::from_raw_parts(text, len)).to_owned();
        }
        let mut text = String::new();
        unsafe { native_environment_root_failure_describe(self.0.as_ptr(), (&mut text as *mut String).cast(), copy); }
        formatter.write_str(&text)
    }
}
impl std::fmt::Debug for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Display::fmt(self, f) }
}
impl std::error::Error for Failure {}

/// The original Environment.getDataDirectory path in its retained process File.
pub fn data_path() -> Result<&'static [u16], Failure> {
    let (mut units, mut length) = (std::ptr::null(), 0);
    unsafe {
        let failure = native_environment_data_path(&mut units, &mut length);
        if let Some(failure) = NonNull::new(failure.cast_mut()) {
            return Err(Failure(failure));
        }
        Ok(std::slice::from_raw_parts(units, length))
    }
}
