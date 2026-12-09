// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow PrintStream calls used through System.out/err; concrete streams own all behavior.
#![allow(missing_docs)]
pub use native_block_guard_abi::Failure;
pub use native_print_stream_abi::{PrintResult, WriteResult};
use std::ffi::c_void;

#[repr(C)]
pub struct Text {
    pub units: *const u16,
    pub length: usize,
    pub context: *mut c_void,
    // Releases immutable String storage only, not user code.
    pub release: Option<unsafe extern "C" fn(*mut c_void)>,
}
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FormatCode { Complete, Allocation, InvalidNativeText, UnsupportedReadout }
#[repr(C)]
pub struct Formatted {
    pub text: Text,
    pub failure: Failure,
    /// Non-Complete carries no Failure payload or text; no partial output may be appended.
    pub code: FormatCode,
}
pub type Format = unsafe extern "C" fn(*const c_void) -> Formatted;
/// Synchronous non-unwinding body under the concrete PrintStream's original reentrant monitor.
/// Any body result remains in its caller-owned context; this boundary does not classify errors.
pub type LockedBody = unsafe extern "C" fn(*mut c_void);

// Retain the original errors without translating them to strings or errno. No payload is
// implicitly destroyed: the caller consumes it at its original catch/termination boundary.
#[repr(C)]
pub enum CallResult {
    Complete,
    Print(PrintResult),
    Format(Failure),
    FormatCode(FormatCode),
    Bounds {
        start: usize,
        end: usize,
        length: usize,
    },
    NullReceiver,
}
impl CallResult {
    pub fn print(result: PrintResult) -> Self {
        if result.primary.kind == 0 && result.suppressed.kind == 0 {
            Self::Complete
        } else {
            Self::Print(result)
        }
    }
}

// One owned concrete stream reference. Callbacks and context remain valid until release;
// operations may reenter System or this stream and run concurrently. No Rust ABI crosses DSOs.
// This is only the selected PrintStream text/object/close boundary, not a class hierarchy.
#[repr(C)]
pub struct Output {
    pub context: *const c_void,
    pub release: unsafe extern "C" fn(*const c_void),
    pub text: unsafe extern "C" fn(*const c_void, *const u16, usize, bool) -> CallResult,
    pub object: unsafe extern "C" fn(*const c_void, *const c_void, Format, bool) -> CallResult,
    pub close: unsafe extern "C" fn(*const c_void) -> CallResult,
    pub with_lock: unsafe extern "C" fn(*const c_void, *mut c_void, LockedBody),
    // Original OutputStream byte/flush dispatch used by PrintWriter(System.out).
    // Each concrete subclass supplies its actual implementation; this is not
    // an ordinary-PrintStream cast of System.out's erased context.
    pub bytes: unsafe extern "C" fn(*const c_void, *const u8, usize, i32, i32)
        -> native_print_stream_abi::WriteResult,
    pub flush: unsafe extern "C" fn(*const c_void) -> native_print_stream_abi::WriteResult,
}
extern "C" {
    // Borrows a concrete ordinary PrintStream and returns another owned reference.
    pub fn native_print_stream_dispatch(stream: *const c_void) -> Output;
}
