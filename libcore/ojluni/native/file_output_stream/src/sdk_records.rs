// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Layout of the existing FileOutputStream SDK transport.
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
/// Actual FileOutputStream methods on the retained original stream.
#[repr(C)]
pub struct Operations {
    /// Original bulk write.
    pub write: unsafe extern "C" fn(*const c_void, *const u8, usize, i32) -> StreamFailureReference,
    /// Original single-byte write.
    pub write_byte: unsafe extern "C" fn(*const c_void, i32) -> StreamFailureReference,
    /// Original close.
    pub close: unsafe extern "C" fn(*const c_void) -> StreamFailureReference,
    /// Original FileOutputStream.getFD on the same descriptor object.
    pub descriptor: unsafe extern "C" fn(*const c_void) -> native_file_descriptor_sdk::Reference,
}
