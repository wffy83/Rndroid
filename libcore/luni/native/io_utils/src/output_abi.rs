// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IoBridge's required complete-write result, preserving the original shared policy payload.
#![allow(missing_docs)]
use std::ffi::c_void;
pub use native_block_guard_abi::Failure;
#[repr(C)]
pub struct WriteResult {
    /// 0 success; 1 IOException(errno); 2 InterruptedIOException; 3 original policy failure;
    /// 4 null bytes; 5 array bounds. FileOutputStream adds 6 Stream Closed and
    /// 7 owned close IOException (original cause/description in failure, not a policy error).
    pub kind: i32,
    pub errno: i32,
    /// Kinds1/2/3/7 may own payloads: original I/O failures or the original policy exception.
    pub failure: Failure,
}
impl WriteResult {
    pub fn plain(kind: i32, errno: i32) -> Self { Self { kind, errno, failure: Failure::success() } }
}
extern "C" {
    pub fn native_io_bridge_write_description(result: *const WriteResult) -> native_throwable_text_abi::Description;
    pub fn native_io_bridge_write(fd: *const c_void, bytes: *const u8, length: usize,
        offset: i32, count: i32) -> WriteResult;
}
