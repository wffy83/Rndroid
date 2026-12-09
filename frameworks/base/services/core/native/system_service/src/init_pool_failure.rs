// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! A retained lease for an executor-owned exception lacking a public retain operation.
//! The readout keeps the ORIGINAL context; this allocation is not a new Throwable/cause.
use super::SystemServerInitTaskError;
use native_future_task_abi::{Completion, Failure, UncaughtFailure};
use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
use native_throwable_text_abi::Description;
use std::{ffi::c_void, sync::Arc};
extern "C" { fn native_stack_trace_capture() -> *mut c_void; }

/// These are the class's original Preconditions.checkState/new IllegalStateException sites.
/// This creates a new leaf at the throw point, never a wrapper around a caught interruption.
pub fn illegal_state(message: &str) -> SystemServerInitTaskError { unsafe {
    let trace = native_stack_trace_capture();
    let description = Description::utf8("java.lang.IllegalStateException", Some(message));
    let describe = if description.code() == 0 { Some(leaf::native_throwable_leaf_describe_utf8
        as native_throwable_text_abi::Describe) } else { None };
    let root = leaf::native_throwable_leaf_create(description, trace);
    let failure = UncaughtFailure { error: Failure { payload: root,
        destroy: Some(leaf::native_throwable_leaf_release), describe }, thread_death: false,
        print_stack: Some(leaf::native_throwable_leaf_print),
        readout: BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
            describe, print_stack: Some(leaf::native_throwable_leaf_print),
            leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
            unknown_host: false, dead_system: false, java_error: false, thread_death: false, runtime_exception: true,
        } } };
    SystemServerInitTaskError::from_exception(message.to_owned(),
        Completion::exceptional(failure, leaf::native_throwable_leaf_retain))
} }

/// AQS currently produces direct InterruptedException and IllegalMonitorStateException leaves.
/// Inspect its original resolved class metadata, not Display text or message substrings.
/// Unknown readout is not classified as interruption and must propagate unchanged.
pub fn is_interrupted(readout: BorrowedException) -> bool { unsafe {
    readout.root().map_or(false, |view| {
        (*view.description).class_name() == Some("java.lang.InterruptedException")
    })
} }

/// Preserve an existing unported producer's Native diagnostic as an exceptional outcome.
/// No Java class, capture, RuntimeException membership or Throwable readout is invented.
/// This debt remains at the producer; it must never become a successful Future result.
pub fn completion(error: SystemServerInitTaskError) -> Completion {
    if !error.exception().is_normal() { return error.exception().clone(); }
    unsafe extern "C" fn retain_diagnostic(raw: *mut c_void) {
        Arc::increment_strong_count(raw.cast::<SystemServerInitTaskError>());
    }
    unsafe extern "C" fn release_diagnostic(raw: *mut c_void) {
        drop(Arc::from_raw(raw.cast::<SystemServerInitTaskError>()));
    }
    unsafe extern "C" fn describe_diagnostic(raw: *const c_void, context: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
        let text = (*raw.cast::<SystemServerInitTaskError>()).to_string();
        emit(context, text.as_ptr(), text.len());
    }
    let payload = Arc::into_raw(Arc::new(error)).cast_mut().cast();
    unsafe { Completion::exceptional(UncaughtFailure {
        error: Failure { payload, destroy: Some(release_diagnostic), describe: Some(describe_diagnostic) },
        thread_death: false, print_stack: None, readout: BorrowedException::UNAVAILABLE,
    }, retain_diagnostic) }
}

/// Diagnostic display uses the original shared Throwable formatter; reference and readout
/// remain unchanged even when text cannot be represented or supplied by the producer.
pub fn reported(source: UncaughtFailure) -> SystemServerInitTaskError {
    let message = unsafe { source.readout.root().and_then(|view| {
        let text = (*view.description).text();
        let message = if text.code == 0 {
            String::from_utf16(std::slice::from_raw_parts(text.units, text.length)).ok()
        } else { None };
        native_throwable_text_abi::native_throwable_text_release(text);
        message
    }) }.unwrap_or_else(|| "Original init task exception: description unavailable".to_owned());
    retained(message, source)
}
pub fn retained(message: String, source: UncaughtFailure) -> SystemServerInitTaskError {
    #[cfg(target_os = "android")]
    use native_framework::native_handler_runtime::CallbackFailure;
    #[cfg(not(target_os = "android"))]
    use native_handler_runtime::CallbackFailure;
    SystemServerInitTaskError::from_callback_failure(message,
        unsafe { CallbackFailure::from_uncaught(source) })
}
