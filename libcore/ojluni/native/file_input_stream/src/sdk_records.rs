// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Layout of the existing public SDK transport.
use native_file_path_client::{FailureReference, StreamFailureReference};
use std::ffi::c_void;

/// Producer-owned original stream reference and its API methods.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Reference {
    /// Opaque original stream, never a Rust client object.
    pub data: *const c_void,
    /// Retains the same stream.
    pub retain: unsafe extern "C" fn(*const c_void),
    /// Releases one reference; original finalization stays producer-owned.
    pub release: unsafe extern "C" fn(*const c_void),
    /// Original stream API table.
    pub operations: *const Operations,
}
/// Original stream constructor result.
#[repr(C)]
pub struct ConstructorResult {
    /// Owned reference on success only.
    pub stream: Reference,
    /// Complete original failure or zero status on success.
    pub error: FailureReference,
}
/// Original read/available count or complete producer failure.
#[repr(C)]
pub struct ReadResult {
    /// Original byte count, unsigned byte or -1 EOF according to the called API.
    pub count: i32,
    /// Original failure, never serialized Rust error state.
    pub error: StreamFailureReference,
}
/// Actual FileInputStream methods, each dispatched at the original producer.
#[repr(C)]
pub struct Operations {
    /// Original bulk read.
    pub read: unsafe extern "C" fn(*const c_void, *mut u8, usize, i32) -> ReadResult,
    /// Original available.
    pub available: unsafe extern "C" fn(*const c_void) -> ReadResult,
    /// Original close, including cached-channel/descriptor outcomes.
    pub close: unsafe extern "C" fn(*const c_void) -> StreamFailureReference,
    /// Borrows the original descriptor while the stream remains retained.
    pub descriptor: unsafe extern "C" fn(*const c_void) -> *const c_void,
}
