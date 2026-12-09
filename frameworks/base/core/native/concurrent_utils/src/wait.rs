// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/util/ConcurrentUtils.java
// Copyright (C) 2016 The Android Open Source Project

//! ConcurrentUtils.waitForFutureNoInterrupt; no private completion channel or recaptured cause.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_future_task_abi::{GetOutcome, UncaughtFailure, Failure, Value};
use native_throwable_print_abi::{leaf, caused, Cause, BorrowedException, LocalExceptionReadout};
use native_throwable_text_abi::Description;
use std::ffi::c_void;
extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
unsafe fn exception(message: &[u16], source: Option<UncaughtFailure>) -> UncaughtFailure {
    let trace = native_stack_trace_capture();
    let class = if source.is_some() { "java.lang.RuntimeException" } else { "java.lang.IllegalStateException" };
    let description = Description::utf16(class, Some(message));
    let (root, destroy, print_stack, leaf_view, root_view, get_cause) = if let Some(source) = source {
        (caused::native_throwable_caused_create(description, trace, Cause {
            context: source.error.payload, release: source.error.destroy,
            describe: source.error.describe, print_stack: source.print_stack, readout: source.readout }),
            caused::native_throwable_caused_release as unsafe extern "C" fn(*mut c_void),
            caused::native_throwable_caused_print as native_throwable_print_abi::PrintStack,
            None, Some(caused::native_throwable_caused_root_view as native_throwable_print_abi::LeafView),
            Some(caused::native_throwable_caused_get_cause as native_throwable_print_abi::GetCause))
    } else {
        (leaf::native_throwable_leaf_create(description, trace), leaf::native_throwable_leaf_release
            as unsafe extern "C" fn(*mut c_void), leaf::native_throwable_leaf_print
            as native_throwable_print_abi::PrintStack,
            Some(leaf::native_throwable_leaf_view as native_throwable_print_abi::LeafView), None, None)
    };
    UncaughtFailure { error: Failure { payload: root, destroy: Some(destroy), describe: None },
        thread_death: false, print_stack: Some(print_stack),
        readout: BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
            describe: None, print_stack: Some(print_stack), leaf_view, root_view, get_cause,
            unknown_host: false, dead_system: false, java_error: false, thread_death: false, runtime_exception: true } } }
}
#[cfg(native_framework_libcore)]
use crate::native_future_task::FutureTask;
#[path = "wait_error.rs"]
mod wait_error;
pub use wait_error::WaitError;

/// Original waitForFutureNoInterrupt, preserving the FutureTask failure and nullable description.
#[cfg(native_framework_libcore)]
pub fn wait_for_future_no_interrupt(future: &FutureTask, description: Option<&[u16]>)
    -> Result<Value, WaitError> {
    wait_for_result(future.get_outcome(), description)
}

/// # Safety
/// Future is a retained shared FutureTask; description borrows UTF16 (nullable as in Java).
/// value is writable and receives a result only on success. Returned failure transfers ownership.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub unsafe extern "C" fn native_concurrent_utils_wait(future: *const c_void,
    description: *const u16, length: usize, is_null: bool, value: *mut Value) -> UncaughtFailure {
    let description = (!is_null).then(|| std::slice::from_raw_parts(description, length));
    match wait_for_result(native_future_task_abi::native_future_task_get(future), description) {
        Ok(result) => { *value = result; UncaughtFailure::success() }
        Err(error) => error.into_uncaught(),
    }
}

fn wait_for_result(result: GetOutcome, description: Option<&[u16]>) -> Result<Value, WaitError> {
    // Delay concatenation until after self-interrupt in the InterruptedException branch.
    let message = |suffix: &str| {
        let mut message = description.map_or_else(|| "null".to_utf16_vec(), <[u16]>::to_vec);
        message.extend(suffix.encode_utf16());
        message
    };
    let failure = match result {
        GetOutcome::Completed(result) => return Ok(result),
        GetOutcome::Interrupted(source) => {
            let reset = native_thread_client::Thread::current().interrupt();
            assert!(reset.payload.is_null(), "original self-interrupt has no blocker callback");
            let result = unsafe { exception(&message(" interrupted"), None) };
            unsafe { source.error.destroy.expect("original InterruptedException release")(source.error.payload); }
            result
        }
        GetOutcome::Execution(source) => unsafe { exception(&message(" failed"), Some(source)) },
        // CancellationException and constructor failures escape unchanged.
        GetOutcome::Cancelled(source) | GetOutcome::ConstructionFailure(source) => source,
    };
    Err(WaitError(Some(failure)))
}
