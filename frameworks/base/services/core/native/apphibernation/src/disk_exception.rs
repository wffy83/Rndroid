// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The uncaught Error from ProtoOutputStream allocation in the scheduled disk write.
//! Java's `catch (Exception)` does not catch OutOfMemoryError, so the FutureTask retains the
//! original exceptional completion and the DiskStore does not clear mFuture or pending states.

use native_future_task_abi::{Completion, Failure, UncaughtFailure};
use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
use native_throwable_text_abi::Description;
use std::{ffi::c_void, io, sync::Arc};

extern "C" { fn native_stack_trace_capture() -> *mut c_void; }

pub(in crate::native_app_hibernation_service) fn out_of_memory() -> Completion {
    unsafe {
        let trace = native_stack_trace_capture();
        let description = Description::utf8("java.lang.OutOfMemoryError", None);
        let has_description = description.code() == 0;
        let root = leaf::native_throwable_leaf_create(description, trace);
        let describe = if has_description {
            Some(leaf::native_throwable_leaf_describe_utf8 as native_throwable_text_abi::Describe)
        } else { None };
        let failure = UncaughtFailure {
            error: Failure { payload: root, destroy: Some(leaf::native_throwable_leaf_release),
                describe },
            thread_death: false,
            print_stack: Some(leaf::native_throwable_leaf_print),
            readout: BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
                describe, print_stack: Some(leaf::native_throwable_leaf_print),
                leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None,
                get_cause: None, unknown_host: false, dead_system: false,
                java_error: true, thread_death: false, runtime_exception: false,
            } },
        };
        Completion::exceptional(failure, leaf::native_throwable_leaf_retain)
    }
}

/// A native AtomicFile producer can report a non-IOException without exposing a translated
/// Throwable class yet. Retain that exact producer error as an exceptional FutureTask result;
/// do not silently run the Java IOException catch or invent an exception class. Publication
/// remains gated until this producer's throwable bridge is complete.
pub(in crate::native_app_hibernation_service) fn unclassified_atomic(error: io::Error) -> Completion {
    unsafe extern "C" fn retain(raw: *mut c_void) {
        Arc::increment_strong_count(raw.cast::<io::Error>());
    }
    unsafe extern "C" fn release(raw: *mut c_void) {
        drop(Arc::from_raw(raw.cast::<io::Error>()));
    }
    unsafe extern "C" fn describe(raw: *const c_void, output: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
        let message = (*raw.cast::<io::Error>()).to_string();
        emit(output, message.as_ptr(), message.len());
    }
    let payload = Arc::into_raw(Arc::new(error)).cast_mut().cast();
    unsafe { Completion::exceptional(UncaughtFailure {
        error: Failure { payload, destroy: Some(release), describe: Some(describe) },
        thread_death: false, print_stack: None, readout: BorrowedException::UNAVAILABLE,
    }, retain) }
}

/// A restore Runnable is a FutureTask on the original single-thread executor. Preserve the
/// concrete Native producer error as its exceptional completion instead of logging and
/// treating a failed disk/Package/User restore as an empty state. A Java Throwable projection
/// for every producer is still required before exceptional restore is runtime-verified.
pub(in crate::native_app_hibernation_service) fn restore(error: Box<dyn std::error::Error + Send + Sync>) -> Completion {
    unsafe extern "C" fn retain(raw: *mut c_void) {
        Arc::increment_strong_count(raw.cast::<Box<dyn std::error::Error + Send + Sync>>());
    }
    unsafe extern "C" fn release(raw: *mut c_void) {
        drop(Arc::from_raw(raw.cast::<Box<dyn std::error::Error + Send + Sync>>()));
    }
    unsafe extern "C" fn describe(raw: *const c_void, output: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
        let message = (*raw.cast::<Box<dyn std::error::Error + Send + Sync>>()).to_string();
        emit(output, message.as_ptr(), message.len());
    }
    let payload = Arc::into_raw(Arc::new(error)).cast_mut().cast();
    unsafe { Completion::exceptional(UncaughtFailure {
        error: Failure { payload, destroy: Some(release), describe: Some(describe) },
        thread_death: false, print_stack: None, readout: BorrowedException::UNAVAILABLE,
    }, retain) }
}
