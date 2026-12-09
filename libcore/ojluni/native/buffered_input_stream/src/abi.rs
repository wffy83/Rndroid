// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BufferedInputStream's selected unmarked FileInputStream configuration-input path.
//! The packaged-resource input is not yet connected; this is not an arbitrary input substitute.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_buffered_input_stream_abi;

#[cfg(native_framework_libcore)]
use crate::native_io_utils_input_abi;
pub use native_io_utils_input_abi::ReadResult;
pub use native_thread_abi::Failure;
use std::ffi::c_void;
#[repr(C)]
pub struct Result {
    /// 0: original FIS read/available outcome below; 1: this BIS's IOException("Stream closed");
    /// 2: BIS null array; 3: BIS argument bounds; 4: BIS array access bounds after reentry.
    /// Failure diagnostics stay at their original producer; no consumer-created replacement.
    pub code: i32,
    pub input: ReadResult,
}
impl Result {
    pub fn input(input: ReadResult) -> Self {
        Self { code: 0, input }
    }
    pub fn value(count: i32) -> Self {
        Self::input(ReadResult::value(count))
    }
    pub fn closed() -> Self {
        Self {
            code: 1,
            input: ReadResult::value(0),
        }
    }
    pub fn failure(code: i32) -> Self {
        Self {
            code,
            input: ReadResult::value(0),
        }
    }
}
extern "C" {
    /// Explicit buffer size; error=1 is original "Buffer size <= 0", error=2 allocation.
    pub fn native_buffered_input_stream_create_file_sized(
        input: *const c_void,
        size: i32,
        error: *mut i32,
    ) -> *const c_void;
    /// Retains a nullable FIS input. Default 8192-byte constructor; null return means allocation
    /// failure, not a successful empty stream. No mark/reset or generic resource input yet.
    pub fn native_buffered_input_stream_create_file(input: *const c_void) -> *const c_void;
    pub fn native_buffered_input_stream_retain(stream: *const c_void);
    pub fn native_buffered_input_stream_release(stream: *const c_void);
    /// Original synchronized read(): returns an unsigned byte or -1, without available().
    pub fn native_buffered_input_stream_read_byte(stream: *const c_void) -> Result;
    pub fn native_buffered_input_stream_read(
        stream: *const c_void,
        bytes: *mut u8,
        length: usize,
        offset: i32,
        count: i32,
    ) -> Result;
    pub fn native_buffered_input_stream_available(stream: *const c_void) -> Result;
    /// Independent of this monitor; closes the original input at most once.
    pub fn native_buffered_input_stream_close(stream: *const c_void) -> Failure;
}
