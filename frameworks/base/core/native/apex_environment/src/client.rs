// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/ApexEnvironment.java
// Copyright (C) 2020 The Android Open Source Project

//! Opaque ApexEnvironment API; module and Environment root state remain in their original owners.
use native_application_abi::Reference;
use native_file_path_client::{FilePath, PathError};
use std::{ffi::c_void, fmt};

/// Borrowed actual Root DirectoryError, protected by its original retained object.
#[repr(C)]
#[derive(Clone)]
pub struct ErrorView {
    /// Original error source lease, not a Rust enum representation.
    pub reference: native_application_abi::SharedReference,
    /// Actual producer description, with no exception-class guessing.
    pub describe: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const u8, usize)),
}
/// Completes once, borrowing normalized original UTF-16 path or the original failure.
pub type DirectoryResult = unsafe extern "C" fn(*mut c_void, *const u16, usize, *const ErrorView);
extern "C" {
    fn native_apex_environment_sdk_new(module: *const u16, length: usize) -> Reference;
    fn native_apex_environment_sdk_device_protected_data_dir(owner: *const c_void,
        result: DirectoryResult, out: *mut c_void);
}
/// Original directory failure or actual allocation failure of its immutable SDK value projection.
pub enum Error {
    /// Actual original DirectoryError source, with its producer lease.
    Original(ErrorView),
    /// SDK pathname value allocation, never fabricated as a missing directory.
    Projection(PathError),
}
impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Projection(error) => error.fmt(out),
            Self::Original(error) => {
                // API: M:android.content.ApexEnvironment#getDeviceProtectedDataDir()
                unsafe extern "C" fn receive(out: *mut c_void, text: *const u8, count: usize) {
                    *out.cast::<String>() = std::str::from_utf8_unchecked(std::slice::from_raw_parts(text, count)).to_owned();
                }
                let mut text = String::new();
                unsafe { (error.describe)(error.reference.as_ptr(), (&mut text as *mut String).cast(), receive); }
                out.write_str(&text)
            },
        }
    }
}
impl fmt::Debug for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { fmt::Display::fmt(self, out) }
}
impl std::error::Error for Error {}
/// Original fresh per-call ApexEnvironment object; no SDK module-name authority or cache.
pub struct ApexEnvironment(Reference);
impl ApexEnvironment {
    /// Original getApexEnvironment accepts arbitrary non-null UTF-16 module names.
    pub fn new(module: &[u16]) -> Self {
        Self(unsafe { native_apex_environment_sdk_new(module.as_ptr(), module.len()) })
    }
    /// Queries the same original Environment root and returns only the immutable File path value.
    pub fn device_protected_data_dir(&self) -> Result<FilePath, Error> {
        // API: M:android.content.ApexEnvironment#getDeviceProtectedDataDir()
        unsafe extern "C" fn receive(out: *mut c_void, path: *const u16, length: usize,
            error: *const ErrorView) {
            *out.cast::<Option<Result<FilePath, Error>>>() = Some(if let Some(error) = error.as_ref() {
                Err(Error::Original(error.clone()))
            } else { FilePath::new(Some(std::slice::from_raw_parts(path, length))).map_err(Error::Projection) });
        }
        let mut result: Option<Result<FilePath, Error>> = None;
        unsafe { native_apex_environment_sdk_device_protected_data_dir(self.0.as_ptr(), receive,
            (&mut result as *mut Option<Result<FilePath, Error>>).cast()); }
        result.expect("ApexEnvironment synchronous directory result")
    }
}
