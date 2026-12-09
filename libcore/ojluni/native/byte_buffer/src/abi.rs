// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original readonly mapped DirectByteBuffer/MemoryRef lifetime and view operations.
#![allow(missing_docs)]
use std::ffi::c_void;
/// Original HeapByteBuffer allocation capability. The wrap SDK additionally
/// retains the bounded borrow of its SAME backing byte array until last clone.
/// This is not the mapped DirectByteBuffer handle or an exported Rust layout.
#[repr(C)]
pub struct HeapReference {
    /// Static identity of the issuing object layout.
    pub issuer: *const c_void,
    pub data: *const c_void,
    pub retain: unsafe extern "C" fn(*const c_void),
    pub release: unsafe extern "C" fn(*const c_void),
}
extern "C" {
    pub fn native_byte_buffer_sdk_wrap(data: *const u8, capacity: i32,
        present: bool, offset: i32, length: i32, output: *mut HeapReference,
        failure: *mut native_throwable_reference_sdk::ConstructorResult) -> bool;
    pub fn native_byte_buffer_sdk_remaining(buffer: *const HeapReference) -> i32;
    pub fn native_byte_buffer_sdk_position(buffer: *const HeapReference) -> i32;
    pub fn native_byte_buffer_sdk_set_position(buffer: *const HeapReference,
        position: i32, failure: *mut native_throwable_reference_sdk::ConstructorResult) -> bool;
}
pub use native_thread_abi::{Failure, UncaughtFailure};
#[repr(C)]
pub struct Cleanup {
    pub context: *mut c_void,
    /// Consumes the original Unmapper. Non-null failure belongs to Cleaner's fatal
    /// Runtime.exit boundary, NOT an IOException the resource consumer may ignore.
    pub run: unsafe extern "C" fn(*mut c_void) -> Failure,
}
#[repr(C)]
pub struct State { pub position: i32, pub limit: i32, pub capacity: i32, pub big_endian: bool }
extern "C" {
    // Transfers cleanup, if present, to the MemoryRef shared by every duplicate/slice.
    pub fn native_direct_buffer_mapped(address: i64, capacity: i32, cleanup: *const Cleanup) -> *const c_void;
    pub fn native_direct_buffer_retain(buffer: *const c_void);
    // Last MemoryRef release runs its original cleanup exactly once. A non-null failure
    // MUST reach the original Cleaner fatal boundary; never silently discard it.
    pub fn native_direct_buffer_release(buffer: *const c_void) -> Failure;
    pub fn native_direct_buffer_state(buffer: *const c_void, state: *mut State);
    // 0 success; 1 inaccessible/freed; 2 bounds; 3 bad position; 4 bad limit.
    pub fn native_direct_buffer_position(buffer: *const c_void, position: i32) -> i32;
    pub fn native_direct_buffer_limit(buffer: *const c_void, limit: i32) -> i32;
    pub fn native_direct_buffer_order(buffer: *const c_void, big_endian: bool);
    pub fn native_direct_buffer_duplicate(buffer: *const c_void, error: *mut i32) -> *const c_void;
    pub fn native_direct_buffer_slice(buffer: *const c_void, error: *mut i32) -> *const c_void;
    // Absolute byte accesses, no position mutation. Never exports an immutable &[u8]
    // over externally mutable mapped storage. output is caller-owned writable storage.
    pub fn native_direct_buffer_read(buffer: *const c_void, index: i32, output: *mut u8, length: i32) -> i32;
}
