// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BufferedOutputStream over the selected pathname/borrowed FileOutputStream.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_file_output_stream_abi;
#[cfg(not(native_framework_libcore))]
use std::ffi::c_void;
pub use native_file_output_stream_abi::{Failure, WriteResult};
#[repr(C)]
pub struct CloseResult {
    pub primary: WriteResult,
    // FilterOutputStream ordinary close failure wins; prior flush failure is suppressed.
    // These selected policy/IOException producers do not produce Java ThreadDeath.
    pub suppressed: WriteResult,
}
#[cfg(not(native_framework_libcore))]
extern "C" {
    // stream is a borrowed FOS reference; size<=0 returns null (original size gate).
    // System's real constructor uses size=128. Returns one owned buffered-stream reference.
    pub fn native_buffered_output_stream_create(stream: *const c_void, size: i32) -> *const c_void;
    pub fn native_buffered_output_stream_retain(stream: *const c_void);
    pub fn native_buffered_output_stream_release(stream: *const c_void);
    pub fn native_buffered_output_stream_write(stream: *const c_void, bytes: *const u8,
        length: usize, offset: i32, count: i32) -> WriteResult;
    pub fn native_buffered_output_stream_flush(stream: *const c_void) -> WriteResult;
    pub fn native_buffered_output_stream_close(stream: *const c_void) -> CloseResult;
}
