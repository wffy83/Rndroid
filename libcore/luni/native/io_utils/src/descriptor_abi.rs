// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original IoUtils ownership assignment and close -> IoBridge signaling boundary.
#![allow(missing_docs)]
use std::ffi::c_void;
#[cfg(not(native_framework_libcore))]
pub use native_thread_abi::Failure;
extern "C" {
    /// Only accepts a live failed payload returned by the close-and-signal entry below.
    pub fn native_io_bridge_close_exception_readout(payload: *const c_void) -> *const c_void;
    pub fn native_io_bridge_open_description(result: *const c_void) -> native_throwable_text_abi::Description;
    pub fn native_io_bridge_open_error_text(result: *const c_void) -> native_throwable_text_abi::TextResult;
    // Success transfers one fd reference into output and returns null. Failure returns one
    // IoUtils result handle, inspected/released using its existing result ABI, with null output.
    #[cfg(not(native_framework_libcore))]
    pub fn native_io_bridge_open_readonly(path: *const u16, length: usize,
        output: *mut *const c_void) -> *mut c_void;
    #[cfg(not(native_framework_libcore))]
    pub fn native_io_bridge_open_output(path: *const u16, length: usize, append: bool,
        output: *mut *const c_void) -> *mut c_void;
    // object borrows a FileDescriptor reference; null/invalid close is a no-op. The original
    // IoBridge produces the IOException; failure transfers its owner payload, not just errno.
    #[cfg(not(native_framework_libcore))]
    pub fn native_io_bridge_close_and_signal(object: *const c_void) -> Failure;
    // identity is the stable native replacement for this FileInputStream's 32-bit identity hash.
    // 0 success, 1 original already-owned IllegalState, 2 original null-descriptor error.
    #[cfg(not(native_framework_libcore))]
    pub fn native_io_utils_set_file_input_owner(object: *const c_void, identity: u32) -> i32;
    #[cfg(not(native_framework_libcore))]
    pub fn native_io_utils_set_file_output_owner(object: *const c_void, identity: u32) -> i32;
}
