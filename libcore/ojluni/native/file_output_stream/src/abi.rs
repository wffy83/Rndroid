// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! FileOutputStream's admitted pathname and borrowed-descriptor constructors/write/close.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_unix_file_system_abi;
use std::ffi::c_void;
pub use native_io_utils_output_abi::{WriteResult, Failure};
pub use native_unix_file_system_abi::InitializationError;
#[path = "client.rs"]
mod error;
pub use error::Error;
#[repr(C)]
pub struct OpenResult {
    pub stream: *const c_void,
    // 0 success, 1 null name, 2 invalid File path, 3 allocation, 4 original IoBridge error.
    // 6 propagates a File path-resolution error; plain File construction performs no lookup.
    pub code: i32,
    pub io_error: *mut c_void,
    pub initialization: InitializationError,
    /// Same Throwable from the FOS null/invalid-path/allocation throw point.
    /// Constructor failure retains its real Error instead of the intended class.
    pub original: Failure,
}
extern "C" {
    pub fn native_file_output_stream_open_description(error: *const OpenResult) -> native_throwable_text_abi::Description;
    pub fn native_file_output_stream_write_description(error: *const WriteResult) -> native_throwable_text_abi::Description;
    // Null descriptor returns null (original constructor NPE); otherwise transfers one stream.
    pub fn native_file_output_stream_borrowed(fd: *const c_void) -> *const c_void;
    pub fn native_file_output_stream_open(path: *const u16, length: usize, append: bool) -> OpenResult;
    // Descriptor is borrowed from the retained stream, not a newly owned fd.
    pub fn native_file_output_stream_descriptor(stream: *const c_void) -> *const c_void;
    pub fn native_file_output_stream_retain(stream: *const c_void);
    pub fn native_file_output_stream_release(stream: *const c_void);
    pub fn native_file_output_stream_write(stream: *const c_void, bytes: *const u8,
        length: usize, offset: i32, count: i32) -> WriteResult;
    // Non-owning constructor never closes the caller's FileDescriptor or acquires a channel.
    // kind 7 carries the original IoBridge IOException in failure, released exactly once.
    pub fn native_file_output_stream_close(stream: *const c_void) -> WriteResult;
}
