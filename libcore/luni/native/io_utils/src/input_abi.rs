// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IoBridge's byte-read outcome. The shared Os layer keeps syscall/policy authority.
#![allow(missing_docs)]
use std::ffi::c_void;
pub use native_block_guard_abi::Failure;
#[repr(C)]
pub struct ReadResult {
    /// 0 success; 1 IOException(read errno); 2 original InterruptedIOException;
    /// 3 original policy failure; 4 null bytes; 5 bounds. FIS adds 6 Stream Closed
    /// and 7 available0's native IOException (not an IoBridge.read errno wrapper).
    pub kind: i32,
    /// Meaningful on kind=0: -1 EOF, 0 zero-count/EAGAIN, otherwise actual bytes read.
    pub count: i32,
    pub errno: i32,
    /// Kinds1/2 own the original IOException/InterruptedIOException; kind3 owns the policy
    /// error. All payloads retain producer readout and must be released by their destroy op.
    pub failure: Failure,
}
impl ReadResult {
    pub fn plain(kind: i32, errno: i32) -> Self {
        Self { kind, count: 0, errno, failure: Failure::success() }
    }
    pub fn value(count: i32) -> Self { Self { count, ..Self::plain(0, 0) } }
}
extern "C" {
    pub fn native_io_bridge_read_description(result: *const ReadResult) -> native_throwable_text_abi::Description;
    pub fn native_io_bridge_read(fd: *const c_void, bytes: *mut u8, length: usize,
        offset: i32, count: i32) -> ReadResult;
}
