// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! System's two shared output fields. Initialization remains at the original System entry.
#![allow(missing_docs)]
pub use native_print_stream_dispatch_abi::{CallResult, Format, Output, LockedBody, Formatted, FormatCode, Text, Failure};
pub use native_print_stream_dispatch_abi::WriteResult;
use std::ffi::c_void;
extern "C" {
    // Borrow the acquired receiver for an entire print operation, not a substitute monitor on
    // System's field wrapper. Null returns NullReceiver without invoking body. Body may reenter
    // the SAME concrete stream and replace System.err; its caller keeps this receiver alive.
    pub fn native_system_output_with_lock(stream: *const c_void, context: *mut c_void,
        body: LockedBody) -> CallResult;
    // Only the original startup branch with BOTH encoding properties absent; not a fallback
    // for explicit names. Main Thread must exist; properties/full-System readiness is
    // not established here. Publishes initial stdin too; completion preserves field assignments.
    pub fn native_system_streams_initialize_defaults();
    // Consumes Output's one reference and returns one System output reference.
    pub fn native_system_output_reference(output: Output) -> *const c_void;
    // Null is a valid assigned field, as in System.setOut/setErr.
    pub fn native_system_output_set(stderr: bool, stream: *const c_void);
    pub fn native_system_output_acquire(stderr: bool) -> *const c_void;
    pub fn native_system_output_release(stream: *const c_void);
    // A receiver is acquired BEFORE argument evaluation, retained through callbacks.
    pub fn native_system_output_text(
        stream: *const c_void,
        text: *const u16,
        length: usize,
        newline: bool,
    ) -> CallResult;
    pub fn native_system_output_object(
        stream: *const c_void,
        object: *const c_void,
        format: Format,
        newline: bool,
    ) -> CallResult;
}
