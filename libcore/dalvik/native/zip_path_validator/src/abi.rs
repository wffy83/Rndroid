// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! ZipPathValidator callback lifetime and original UTF-16 path boundary.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_zip_path_validator_abi;

use std::ffi::c_void;
/// Original producer owns payload and its diagnostic; validator never translates a failure.
/// The current ZipFile C consumer clears any thrown callback failure before its ZIP error.
#[repr(C)]
pub struct Failure {
    pub payload: *mut c_void,
    pub destroy: Option<unsafe extern "C" fn(*mut c_void)>,
    /// Returns full UTF-16 diagnostic size, copying at most capacity units when output non-null.
    pub message: Option<unsafe extern "C" fn(*const c_void, *mut u16, usize) -> usize>,
}
impl Failure { pub fn success() -> Self { Self { payload: std::ptr::null_mut(), destroy: None, message: None } } }
#[repr(C)]
pub struct Callback {
    /// Immutable/shared context, callable concurrently and reentrantly; no unwinding over C.
    pub context: *mut c_void,
    pub invoke: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> Failure,
    pub release: unsafe extern "C" fn(*mut c_void),
}
extern "C" {
    /// Transfers callback context on success; null rejects without changing the current state.
    pub fn native_zip_path_validator_set(callback: *const Callback) -> bool;
    pub fn native_zip_path_validator_clear();
    /// Selected callbacks use original Object identity equality with DEFAULT.
    pub fn native_zip_path_validator_is_clear() -> bool;
    /// Owned callback snapshot; null denotes original DEFAULT singleton (not missing readiness).
    pub fn native_zip_path_validator_get() -> *const c_void;
    pub fn native_zip_path_validator_release(callback: *const c_void);
    /// Snapshot is retained for the call; default callback accepts even a null path, as AOSP.
    pub fn native_zip_path_validator_invoke(callback: *const c_void,
        path: *const u16, length: usize) -> Failure;
}
