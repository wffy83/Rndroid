// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Selected Inflater operations used by original ZIP resource streams.
//! No state here: each zsRef and its monitor live in the shared owner.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_inflater_abi;
#[cfg(not(native_framework_libcore))]
extern crate native_close_guard_abi;

use std::{ffi::{c_char, c_void}, ptr};
pub use crate::native_close_guard_abi::Failure;
/// A borrowed array reference. Retention keeps this same allocation, not a snapshot.
/// Reference callbacks only manage byte-storage lifetime, never execute Android callbacks.
/// Bytes may change between operations; callers exclude conflicting access during inflate.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Input {
    pub context: *const c_void,
    pub bytes: *const u8,
    pub length: i32,
    pub retain: unsafe extern "C" fn(*const c_void),
    pub release: unsafe extern "C" fn(*const c_void),
}
/// Original outcomes, not a replacement Throwable producer:
/// 0 success; 1 null reference; 2 array bounds; 3 closed (NPE message below);
/// 4 DataFormat; 5 allocation; 6 InternalError; 7 original reporter failure.
/// message is a borrowed static native diagnostic; failure transfers its owner's payload.
#[repr(C)]
pub struct Result {
    pub code: i32,
    pub value: i64,
    pub message: *const c_char,
    pub failure: Failure,
}
impl Result {
    pub fn value(value: i64) -> Self {
        Self { code: 0, value, message: ptr::null(), failure: Failure::success() }
    }
    pub fn error(code: i32, message: *const c_char) -> Self {
        Self { code, value: 0, message, failure: Failure::success() }
    }
}
/// Each query retains the original separate zsRef acquisition, not a combined snapshot.
#[repr(C)]
pub enum Query { Remaining, NeedsInput, NeedsDictionary, Finished, BytesRead, BytesWritten, Ended }
#[repr(C)]
pub struct Created { pub owner: *mut c_void, pub result: Result }
extern "C" {
    /// Transfers a unique handle even on init/open failure for original finalization cleanup.
    pub fn native_inflater_create(nowrap: bool) -> Created;
    pub fn native_inflater_set_input(owner: *const c_void, input: *const Input,
        offset: i32, length: i32) -> Result;
    pub fn native_inflater_inflate(owner: *const c_void, bytes: *mut u8,
        capacity: i32, offset: i32, length: i32) -> Result;
    pub fn native_inflater_query(owner: *const c_void, query: Query) -> Result;
    pub fn native_inflater_owner_reset(owner: *const c_void) -> Result;
    pub fn native_inflater_owner_end(owner: *const c_void) -> Result;
    /// Called by the original resource-finalization consumer, NOT automatically on ref drop.
    /// Reporter failure skips end, exactly as original finalize; caller owns error handling.
    pub fn native_inflater_finalize(owner: *const c_void) -> Result;
    /// Unique handle only, after end/finalization (including its failure), no in-flight calls.
    /// Destroys fields only; does not invent another close/finally or finalizer thread.
    pub fn native_inflater_destroy(owner: *mut c_void);
}
