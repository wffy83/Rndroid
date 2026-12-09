// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! CharsetEncoder's original exceptions. ICU supplies its declaration and operands;
//! shared Throwable constructors retain the actual object, capture and cause graph.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_icu_charset_encoder_abi::IcuFailure;
use native_throwable_print_abi::{caused, BorrowedException, LocalExceptionReadout};
use native_throwable_reference_sdk::{self as sdk, ConstructorResult, ThrowableReference};
use native_throwable_text_abi::{CatchMembership, Description};
use std::ffi::{c_void, CStr};

/// A thrown original Throwable, or the same constructor's failed completion.
#[derive(Debug)]
pub enum Error {
    /// Successfully constructed original exception/Error object.
    Throwable(sdk::Throwable),
    /// Construction threw; the original completion owns that failure.
    Constructor(sdk::Failure),
}
impl Error {
    pub(super) fn constructed(result: ConstructorResult) -> Self {
        match unsafe { sdk::constructor_result(result) } {
            Ok(value) => Self::Throwable(value),
            Err(error) => Self::Constructor(error),
        }
    }
    /// Same immutable producer readout; no class inferred from diagnostics.
    pub fn readout(&self) -> BorrowedException {
        match self {
            Self::Throwable(value) => value.readout(),
            Self::Constructor(error) => error.readout(),
        }
    }
    /// Transfers the existing failure carrier, preserving Throwable and constructor ownership.
    pub fn into_original(self) -> native_block_guard_abi::Failure {
        match self {
            Self::Throwable(value) => value.into_original(),
            Self::Constructor(error) => error.into_original(),
        }
    }
    pub(super) fn allocation() -> Self {
        Self::constructed(unsafe { native_out_of_memory_error_sdk_new() })
    }
    pub fn illegal_state(from: i32, to: i32) -> Self {
        const STATES: [&str; 4] = ["RESET", "CODING", "CODING_END", "FLUSHED"];
        let text: Vec<u16> = format!(
            "Current state = {}, new state = {}",
            STATES[from as usize], STATES[to as usize]
        )
        .to_utf16_vec();
        Self::constructed(unsafe {
            native_illegal_state_exception_sdk_new_message(text.as_ptr(), text.len())
        })
    }
    /// Original NativeConverter/IcuUtilities failure declaration, shared with its decoder.
    /// # Safety
    /// The same C++ producer supplies a nonzero declaration and static operation/error names.
    pub unsafe fn icu(failure: IcuFailure) -> Self {
        // C++ follows the original IcuUtilities.cpp switch. These are its static
        // operation and u_errorName strings, not a Rust interpretation of status.
        let operation = CStr::from_ptr(failure.operation).to_bytes();
        let status = CStr::from_ptr(failure.error_name).to_bytes();
        let mut text = Vec::new();
        if text
            .try_reserve_exact(operation.len() + 9 + status.len())
            .is_err()
        {
            return Self::allocation();
        }
        text.extend(operation.iter().map(|&value| u16::from(value)));
        text.extend(" failed: ".encode_utf16());
        text.extend(status.iter().map(|&value| u16::from(value)));
        let constructor: unsafe extern "C" fn(*const u16, usize) -> ConstructorResult =
            match failure.kind {
                1 => native_illegal_argument_exception_sdk_new_message,
                2 => native_array_index_out_of_bounds_exception_sdk_new_message,
                3 => native_unsupported_operation_exception_sdk_new_message,
                4 => native_arithmetic_exception_sdk_new_message,
                5 => native_runtime_exception_sdk_new_message,
                _ => unreachable!("C++ IcuUtilities exception declaration"),
            };
        Self::constructed(constructor(text.as_ptr(), text.len()))
    }
    pub fn malfunction(self) -> Self {
        // CharsetEncoder.encode catches RuntimeException from encodeLoop only.
        // Failure while constructing that exception (e.g. OOME) is not this catch.
        if !self.readout().operations.runtime_exception {
            return self;
        }
        let trace = unsafe { native_stack_trace_capture() };
        if trace.is_null() {
            return Self::allocation();
        }
        let Some(root) = (unsafe { self.readout().root() }) else {
            unsafe { native_stack_trace_release(trace); }
            return self;
        };
        // The only producers here are the built-in IcuUtilities exceptions above:
        // their actual toString is the shared default class/message formatter.
        let text = unsafe { (*root.description).text() };
        if text.code != 0 {
            unsafe {
                native_throwable_text_abi::native_throwable_text_release(text);
                native_stack_trace_release(trace);
            }
            return Self::allocation();
        }
        let message = if text.length == 0 {
            &[][..]
        } else {
            unsafe { std::slice::from_raw_parts(text.units, text.length) }
        };
        let description =
            Description::utf16("java.nio.charset.CoderMalfunctionError", Some(message))
                .with_catch_membership(CatchMembership::Other);
        unsafe {
            native_throwable_text_abi::native_throwable_text_release(text);
        }
        if description.code() != 0 {
            unsafe {
                native_stack_trace_release(trace);
            }
            return Self::allocation();
        }
        let cause = match self {
            Self::Throwable(value) => value.into_cause(),
            Self::Constructor(error) => error.into_cause(),
        };
        let data = unsafe { caused::native_throwable_caused_create(description, trace, cause) };
        let readout = BorrowedException {
            context: data,
            operations: LocalExceptionReadout { print_no_args: None,
                describe: None,
                print_stack: Some(caused::native_throwable_caused_print),
                leaf_view: None,
                root_view: Some(caused::native_throwable_caused_root_view),
                get_cause: Some(caused::native_throwable_caused_get_cause),
                unknown_host: false,
                dead_system: false,
                thread_death: false,
                runtime_exception: false,
                java_error: true,
            },
        };
        Self::Throwable(unsafe {
            sdk::Throwable::from_reference(ThrowableReference {
                data,
                retain: caused::native_throwable_caused_retain,
                release: caused::native_throwable_caused_release,
                readout,
            })
        })
    }
    /// CharsetDecoder.replaceWith's own argument validation, before its ICU callback hook.
    pub fn illegal_replacement(message: &str) -> Self {
        let text = message.to_utf16_vec();
        Self::constructed(unsafe {
            native_illegal_argument_exception_sdk_new_message(text.as_ptr(), text.len())
        })
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Throwable(value) => std::fmt::Display::fmt(value, out),
            Self::Constructor(error) => std::fmt::Display::fmt(error, out),
        }
    }
}
impl std::error::Error for Error {}
#[cfg(target_os="android")]
use crate::native_throwable_sdk_owner::{
    native_out_of_memory_error_sdk_new,
    native_illegal_state_exception_sdk_new_message,
    native_illegal_argument_exception_sdk_new_message,
    native_array_index_out_of_bounds_exception_sdk_new_message,
    native_unsupported_operation_exception_sdk_new_message,
    native_arithmetic_exception_sdk_new_message,
    native_runtime_exception_sdk_new_message,
};
extern "C" {
    fn native_stack_trace_capture() -> *mut c_void;
    fn native_stack_trace_release(trace: *mut c_void);
}

#[cfg(not(target_os="android"))]
extern "C" {
    fn native_out_of_memory_error_sdk_new() -> ConstructorResult;
    fn native_illegal_state_exception_sdk_new_message(
        message: *const u16,
        length: usize,
    ) -> ConstructorResult;
    fn native_illegal_argument_exception_sdk_new_message(
        message: *const u16,
        length: usize,
    ) -> ConstructorResult;
    fn native_array_index_out_of_bounds_exception_sdk_new_message(
        message: *const u16,
        length: usize,
    ) -> ConstructorResult;
    fn native_unsupported_operation_exception_sdk_new_message(
        message: *const u16,
        length: usize,
    ) -> ConstructorResult;
    fn native_arithmetic_exception_sdk_new_message(
        message: *const u16,
        length: usize,
    ) -> ConstructorResult;
    fn native_runtime_exception_sdk_new_message(
        message: *const u16,
        length: usize,
    ) -> ConstructorResult;
}
