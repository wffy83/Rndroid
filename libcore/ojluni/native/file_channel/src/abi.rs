// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! FileChannel's stream-parent and selected readonly operation boundary.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_file_channel_abi;

pub use native_thread_abi::Failure;
use std::ffi::c_void;
#[cfg(not(native_framework_libcore))]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Parent {
    pub object: *const c_void,
    pub retain: unsafe extern "C" fn(*const c_void),
    pub release: unsafe extern "C" fn(*const c_void),
    /// Original FileInputStream.close: success or one owned IOException failure.
    pub close: unsafe extern "C" fn(*const c_void) -> Failure,
    /// Borrows only this parent's own close-result metadata, while failure remains owned.
    pub close_readout: unsafe extern "C" fn(*const Failure) -> *const c_void,
}
#[repr(C)]
pub struct SizeResult {
    pub value: i64,
    /// 0 success; 1 IOException; 2 ClosedChannel; 3 ClosedByInterrupt;
    /// 4 AsynchronousClose; 5 allocation; 6 original policy failure.
    pub code: i32,
    pub failure: Failure,
}
#[repr(C)]
pub struct MapResult {
    /// One owned DirectByteBuffer view on success (may be null on the original closed branch).
    pub buffer: *const c_void,
    /// SizeResult codes 0..6; 7 negative position; 8 negative size; 9 overflow;
    /// 10 size exceeds Integer.MAX_VALUE; 11 readonly cannot extend (IOException with an
    /// owned failure retaining its original message, including through finally);
    /// 12 Cleaner abnormal termination: MUST route to Runtime.exit, never catch as I/O.
    pub code: i32,
    pub failure: Failure,
}
extern "C" {
    #[cfg(not(native_framework_libcore))]
    pub fn native_file_channel_error_text(
        code: i32,
        failure: *const Failure,
    ) -> native_throwable_text_abi::TextResult;
    // Creation transfers one CACHE reference without retaining the parent. The stream owns
    // this reference until its own destruction. allocation_error is zero or the native errno.
    #[cfg(not(native_framework_libcore))]
    pub fn native_file_channel_create_cache(
        fd: *const c_void,
        parent: Parent,
        allocation_error: *mut i32,
    ) -> *const c_void;
    #[cfg(not(native_framework_libcore))]
    pub fn native_file_channel_release_cache(channel: *const c_void);
    // External references retain both the same channel identity and its parent. All operations
    // require a borrowed external reference, except close from the owning stream's cache.
    #[cfg(not(native_framework_libcore))]
    pub fn native_file_channel_acquire(channel: *const c_void);
    #[cfg(not(native_framework_libcore))]
    pub fn native_file_channel_release(channel: *const c_void);
    #[cfg(not(native_framework_libcore))]
    pub fn native_file_channel_close(channel: *const c_void) -> Failure;
    #[cfg(not(native_framework_libcore))]
    pub fn native_file_channel_is_open(channel: *const c_void) -> bool;
    #[cfg(not(native_framework_libcore))]
    pub fn native_file_channel_size(channel: *const c_void) -> SizeResult;
    // Selected readonly parent: the non-null READ_ONLY mode is folded into this entry.
    #[cfg(not(native_framework_libcore))]
    pub fn native_file_channel_map_buffer_readonly(
        channel: *const c_void,
        position: i64,
        size: i64,
    ) -> MapResult;
}
