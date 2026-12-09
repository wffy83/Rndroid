// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected FileInputStream pathname constructor, unique channel and close ownership ABI.
#![allow(missing_docs)]
pub use native_io_utils_input_abi::ReadResult;
pub use native_thread_abi::Failure;
mod results;
pub use results::{OpenResult, SkipResult};
use std::ffi::c_void;
extern "C" {
    pub fn native_file_input_stream_close_exception_readout(error: *const Failure) -> *const c_void;
    pub fn native_file_input_stream_open_description(error: *const OpenResult) -> native_throwable_text_abi::Description;
    pub fn native_file_input_stream_read_description(error: *const ReadResult) -> native_throwable_text_abi::Description;
    pub fn native_file_input_stream_skip_description(error: *const SkipResult) -> native_throwable_text_abi::Description;
    /// Original non-owning FileDescriptor constructor, no open or fd-ownership reassignment.
    pub fn native_file_input_stream_borrowed(descriptor: *const c_void) -> OpenResult;
    /// Original three-argument bulk read: closed-positive-count gate precedes tracker and bounds.
    /// bytes is null or writable for length; returned kind=3 transfers the original policy error.
    pub fn native_file_input_stream_read(
        stream: *const c_void,
        bytes: *mut u8,
        length: usize,
        offset: i32,
        count: i32,
    ) -> ReadResult;
    /// FIS's original native available0. No IoTracker/disk policy; kind=7 is its native
    /// IOException(errno), distinct from IoBridge.read's wrapped ErrnoException.
    pub fn native_file_input_stream_available(stream: *const c_void) -> ReadResult;
    /// Original skip() closed/policy gates and skip0's two SEEK_CUR calls. Kind=1 asks the
    /// client to run InputStream.skip using this same stream's ordinary bulk read path.
    pub fn native_file_input_stream_skip(stream: *const c_void, count: i64) -> SkipResult;
    pub fn native_file_input_stream_open_error_text(
        error: *const OpenResult,
    ) -> native_throwable_text_abi::TextResult;
    pub fn native_file_input_stream_close_error_text(
        failure: *const Failure,
    ) -> native_throwable_text_abi::TextResult;
    pub fn native_file_input_stream_open(path: *const u16, length: usize) -> OpenResult;
    pub fn native_file_input_stream_retain(stream: *const c_void);
    pub fn native_file_input_stream_release(stream: *const c_void);
    pub fn native_file_input_stream_close(stream: *const c_void) -> Failure;
    /// Returns one owned EXTERNAL reference to the unique channel; zero error on success.
    #[cfg(not(native_framework_libcore))]
    pub fn native_file_input_stream_channel(
        stream: *const c_void,
        allocation_error: *mut i32,
    ) -> *const c_void;
    /// Borrow the shared FileDescriptor identity for the lifetime of the borrowed stream.
    pub fn native_file_input_stream_descriptor(stream: *const c_void) -> *const c_void;
}
