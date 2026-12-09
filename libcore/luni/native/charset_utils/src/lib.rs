// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! `CharsetUtils.toUtf8Bytes`, the original `String.getBytes(UTF_8)` fast path.
//! The ART UTF-16 codec remains in the shared platform-string DSO; this client owns only
//! the byte-array allocation and its original Throwable on failure.

#[cfg(native_framework_libcore)]
use crate::native_throwable_text::leaf;
#[cfg(not(native_framework_libcore))]
use native_throwable_print_abi::leaf;
use native_throwable_print_abi::{BorrowedException, LocalExceptionReadout};
use native_throwable_text_abi::{CatchMembership, Description};
use std::collections::TryReserveError;
use std::ffi::c_void;
use std::fmt;
use std::ptr::NonNull;

extern "C" {
    fn native_charset_utils_utf8_length(input: *const u16, length: usize) -> usize;
    fn native_charset_utils_utf8_encode(
        input: *const u16, length: usize, output: *mut u8, capacity: usize,
    ) -> usize;
    fn native_stack_trace_capture() -> *mut c_void;
}

enum FailureKind {
    Allocation(TryReserveError),
    LengthOverflow,
}

/// Original `OutOfMemoryError` from creating the UTF-8 byte array. Its shared Throwable leaf
/// captures the failure site, and remains owned until this error is released.
/// - root / owned shared Throwable leaf / original OOME and stack / wrapper Drop;
///   a transferred cause retains its own same-leaf alias until that cause is dropped.
pub struct Utf8EncodeError {
    kind: FailureKind,
    root: NonNull<c_void>,
    description_complete: bool,
}

// The shared Throwable leaf is immutable and reference-counted; NativeTrace serializes its
// lazy formatter. This error exclusively owns one leaf reference.
unsafe impl Send for Utf8EncodeError {}
unsafe impl Sync for Utf8EncodeError {}

impl Utf8EncodeError {
    fn new(kind: FailureKind) -> Self {
        let description = Description::utf8("java.lang.OutOfMemoryError", None)
            .with_catch_membership(CatchMembership::OutOfMemory);
        let description_complete = description.code() == 0;
        let root = unsafe { leaf::native_throwable_leaf_create(
            description, native_stack_trace_capture(),
        ) };
        Self { kind, root: NonNull::new(root).expect("OutOfMemoryError leaf creation"),
            description_complete }
    }

    /// Lends the original shared Throwable and stack to an immediate consumer. The view cannot
    /// outlive this error; Java `Error` membership is retained for uncaught dispatch.
    pub fn exception_readout(&self) -> BorrowedException {
        BorrowedException { context: self.root.as_ptr(), operations: LocalExceptionReadout { print_no_args: None,
            describe: if self.description_complete {
                Some(leaf::native_throwable_leaf_describe_utf8)
            } else { None },
            print_stack: Some(leaf::native_throwable_leaf_print),
            leaf_view: Some(leaf::native_throwable_leaf_view),
            root_view: None, get_cause: None, unknown_host: false, dead_system: false,
            thread_death: false, runtime_exception: false, java_error: true,
        } }
    }

    /// Transfers the original Throwable to an owned cause without recapturing its stack.
    pub fn into_cause(self) -> native_throwable_print_abi::Cause {
        let readout = self.exception_readout();
        // Give the cause its own reference before normal Drop releases this wrapper's
        // reference and allocation failure payload. Both views retain the same leaf.
        unsafe { leaf::native_throwable_leaf_retain(self.root.as_ptr()); }
        native_throwable_print_abi::Cause {
            context: self.root.as_ptr(),
            release: Some(leaf::native_throwable_leaf_release),
            describe: readout.operations.describe,
            print_stack: readout.operations.print_stack,
            readout,
        }
    }
}

impl Drop for Utf8EncodeError {
    fn drop(&mut self) {
        unsafe { leaf::native_throwable_leaf_release(self.root.as_ptr()); }
    }
}

impl fmt::Debug for Utf8EncodeError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Utf8EncodeError")
            .field("cause", &match &self.kind {
                FailureKind::Allocation(_) => "byte-array allocation",
                FailureKind::LengthOverflow => "byte-array length overflow",
            })
            .finish_non_exhaustive()
    }
}
impl fmt::Display for Utf8EncodeError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("java.lang.OutOfMemoryError")
    }
}
impl std::error::Error for Utf8EncodeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.kind {
            FailureKind::Allocation(error) => Some(error),
            FailureKind::LengthOverflow => None,
        }
    }
}

/// Encodes UTF-16 as `String.getBytes(StandardCharsets.UTF_8)`: U+0000 uses one zero byte,
/// supplementary pairs use four bytes, and each isolated surrogate becomes ASCII `?`.
/// Allocation/array-length failure creates the original uncaught `OutOfMemoryError` leaf here.
pub fn to_utf8_bytes(input: &[u16]) -> Result<Vec<u8>, Utf8EncodeError> {
    if input.len() > i32::MAX as usize {
        return Err(Utf8EncodeError::new(FailureKind::LengthOverflow));
    }
    let length = unsafe { native_charset_utils_utf8_length(input.as_ptr(), input.len()) };
    if length > i32::MAX as usize {
        return Err(Utf8EncodeError::new(FailureKind::LengthOverflow));
    }
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(length).map_err(|error| {
        Utf8EncodeError::new(FailureKind::Allocation(error))
    })?;
    bytes.resize(length, 0);
    let written = unsafe { native_charset_utils_utf8_encode(
        input.as_ptr(), input.len(), bytes.as_mut_ptr(), bytes.len(),
    ) };
    assert_eq!(written, length, "CharsetUtils shared codec length changed during encode");
    Ok(bytes)
}
