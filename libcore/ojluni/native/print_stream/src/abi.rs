// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Selected ordinary PrintStream over System's BufferedOutputStream/FOS chain.
#![allow(missing_docs)]
pub use native_stream_encoder_abi::{CloseResult as PrintResult, StreamResult, WriteResult};
use std::ffi::{c_char, c_void};
#[repr(C)]
pub struct CheckResult {
    pub result: PrintResult,
    pub trouble: bool,
}
extern "C" {
    // output is a borrowed BufferedOutputStream. Null name selects lazy default UTF-8;
    // non-null is an already resolved ICU-canonical charset and initializes writers eagerly.
    // Public charset-name lookup/fallback remains the original System/Charset caller's job.
    pub fn native_print_stream_create(
        output: *const c_void,
        auto_flush: bool,
        name: *const c_char,
        error: *mut StreamResult,
    ) -> *const c_void;
    pub fn native_print_stream_retain(stream: *const c_void);
    pub fn native_print_stream_release(stream: *const c_void);
    // String.valueOf(Object) runs in the caller BEFORE this ordinary PrintStream monitor.
    // Null units represents the resulting null String and is printed as "null".
    pub fn native_print_stream_text(
        stream: *const c_void,
        units: *const u16,
        length: i32,
        newline: bool,
    ) -> PrintResult;
    pub fn native_print_stream_write(
        stream: *const c_void,
        bytes: *const u8,
        length: usize,
        offset: i32,
        count: i32,
    ) -> WriteResult;
    pub fn native_print_stream_flush(stream: *const c_void) -> WriteResult;
    pub fn native_print_stream_close(stream: *const c_void) -> PrintResult;
    pub fn native_print_stream_check_error(stream: *const c_void) -> CheckResult;
}
