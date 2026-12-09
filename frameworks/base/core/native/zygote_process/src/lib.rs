// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/ZygoteProcess.java
//   Copyright (C) 2016 The Android Open Source Project

//! ZygoteProcess.start's original checked failure and RuntimeException wrapping.
//! Socket/fork producers select these branches; Native artifact/invariant failures do not.

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_errno_exception_message;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use native_throwable_print_abi::{caused, leaf, BorrowedException, Cause, LocalExceptionReadout};
use native_throwable_text_abi::Description;
use std::ffi::c_void;

extern "C" { fn native_stack_trace_capture() -> *mut c_void; }

// Throwable(Throwable) captures before its virtual cause.toString. A constructor
// failure releases that exact capture; normal construction transfers it once.
struct CapturedTrace(*mut c_void);
impl CapturedTrace {
    fn capture() -> Self { Self(unsafe { native_stack_trace_capture() }) }
    fn into_owned(self) -> *mut c_void {
        let trace = self.0;
        std::mem::forget(self);
        trace
    }
}
impl Drop for CapturedTrace {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { native_thread_abi::native_stack_trace_release(self.0); }
        }
    }
}

// ZygoteStartFailedEx adds no fields to Exception. The original Throwable allocation,
// cause and capture remain in CoreOj, and all its operations are the resident shared ones.
fn checked_failure(message: &[u16], cause: Option<Cause>) -> CallbackFailure {
    checked_failure_with_capture(message, cause, CapturedTrace::capture())
}

fn checked_failure_with_capture(message: &[u16], cause: Option<Cause>,
    trace: CapturedTrace) -> CallbackFailure {
    unsafe {
        let trace = trace.into_owned();
        let description = Description::utf16("android.os.ZygoteStartFailedEx", Some(message));
        let (root, destroy, print, leaf_view, root_view, get_cause) = match cause {
            Some(cause) => (
                caused::native_throwable_caused_create(description, trace, cause),
                caused::native_throwable_caused_release as unsafe extern "C" fn(*mut c_void),
                caused::native_throwable_caused_print as native_throwable_print_abi::PrintStack,
                None,
                Some(caused::native_throwable_caused_root_view as native_throwable_print_abi::LeafView),
                Some(caused::native_throwable_caused_get_cause as native_throwable_print_abi::GetCause)),
            None => (
                leaf::native_throwable_leaf_create(description, trace),
                leaf::native_throwable_leaf_release as unsafe extern "C" fn(*mut c_void),
                leaf::native_throwable_leaf_print as native_throwable_print_abi::PrintStack,
                Some(leaf::native_throwable_leaf_view as native_throwable_print_abi::LeafView),
                None, None),
        };
        CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure { payload: root, destroy: Some(destroy), describe: None },
            thread_death: false, print_stack: Some(print),
            readout: BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
                describe: None, print_stack: Some(print), leaf_view, root_view, get_cause,
                unknown_host: false, dead_system: false, thread_death: false,
                runtime_exception: false, java_error: false,
            } },
        })
    }
}

fn wrap_start_failure(checked: CallbackFailure) -> CallbackFailure {
    let message: Vec<u16> = "Starting VM process through Zygote failed".to_utf16_vec();
    native_log_println::println_buffer(0, 6,
        &"ZygoteProcess".to_utf16_vec(), &message);
    let Some(cause) = native_throwable_sdk::retained_cause(&checked) else { return checked; };
    native_throwable_sdk::runtime_exception_message_cause(Some(&message), cause)
}

/// Original openZygoteSocketIfNeeded catch(IOException), then start's checked catch.
/// `io` is the actual failed socket producer's owned IOException, not an erased Native error.
pub fn start_failed_connect(io: CallbackFailure) -> CallbackFailure {
    let Some(cause) = native_throwable_sdk::retained_cause(&io) else { return io; };
    wrap_start_failure(checked_failure(
        &"Error connecting to zygote".to_utf16_vec(), Some(cause)))
}

/// Original attemptZygoteSendArgsAndGetResult's ZygoteStartFailedEx(IOException).
/// Exception(Throwable) evaluates that same cause's toString before the outer wrapping.
pub fn start_failed_io(io: CallbackFailure) -> CallbackFailure {
    let logged = match native_throwable_sdk::callback_failure_to_string(&io) {
        Ok(message) => message,
        Err(error) => return error,
    };
    let mut text: Vec<u16> = "IO Exception while communicating with Zygote - "
        .to_utf16_vec();
    text.extend(logged);
    native_log_println::println_buffer(0, 6,
        &"ZygoteProcess".to_utf16_vec(), &text);
    // Exception(Throwable) captures first, then independently evaluates the same
    // IOException.toString; a failure in that evaluation drops the constructor trace.
    let trace = CapturedTrace::capture();
    let message = match native_throwable_sdk::callback_failure_to_string(&io) {
        Ok(message) => message,
        Err(error) => return error,
    };
    let Some(cause) = native_throwable_sdk::retained_cause(&io) else { return io; };
    wrap_start_failure(checked_failure_with_capture(&message, Some(cause), trace))
}

/// Original LocalSocket.create's Os.socket ErrnoException, rethrown as
/// IOException with that same errno cause before openZygoteSocketIfNeeded.
pub fn start_failed_socket_create(errno: i32) -> CallbackFailure {
    let error = native_errno_exception_message::ErrnoException::new("socket", errno);
    let message: Vec<u16> = error.message().to_utf16_vec();
    start_failed_connect(native_throwable_sdk::io_message_cause(
        Some(&message), error.retained_cause()))
}

/// Original negative child-PID reply; no IOException or Native diagnostic replaces its cause.
pub fn start_failed_fork() -> CallbackFailure {
    wrap_start_failure(checked_failure(&"fork() failed".to_utf16_vec(), None))
}
