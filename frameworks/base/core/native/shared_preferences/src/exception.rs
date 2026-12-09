// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/SharedPreferences.java
// Copyright (C) 2006 The Android Open Source Project

//! Original SharedPreferences getter/load failures and their unchanged owned source leases.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
#[cfg(native_framework_libcore)]
use crate::native_block_guard::thread_operation;
#[cfg(not(native_framework_libcore))]
use native_block_guard_abi::thread_operation;
use std::ffi::c_void;

extern "C" { fn native_stack_trace_capture() -> *mut c_void; }

#[derive(Debug)]
pub(super) struct Boundary(pub(super) &'static str);
impl std::fmt::Display for Boundary {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "NativeBoundary: {}", self.0)
    }
}
impl std::error::Error for Boundary {}

pub(super) fn class_cast(source: &str, destination: &str) -> CallbackFailure {
    // Android 14 art/runtime/common_throws.cc154–159 is the observable throw-text baseline;
    // the types are the actual values produced by XmlUtils.readThisValueXml, not inferred from
    // text or a recreated Java class hierarchy. No ART/PrettyDescriptor engine is executed.
    let message = format!("{source} cannot be cast to {destination}");
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    let readout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        unknown_host: false, dead_system: false, java_error: false, thread_death: false,
        runtime_exception: true,
    };
    unsafe {
        let payload = leaf::native_throwable_leaf_create(
            native_throwable_text_abi::Description::utf8("java.lang.ClassCastException", Some(&message))
                .with_catch_membership(native_throwable_text_abi::CatchMembership::ClassCast),
            native_stack_trace_capture());
        CallbackFailure::from_uncaught(native_thread_client::UncaughtFailure {
            error: native_thread_client::Failure { payload,
                destroy: Some(leaf::native_throwable_leaf_release), describe: readout.describe },
            thread_death: false, print_stack: readout.print_stack,
            readout: BorrowedException { context: payload, operations: readout },
        })
    }
}

pub(super) fn read_from_disk() -> Result<(), CallbackFailure> {
    let failure = thread_operation(native_block_guard_abi::Operation::Read);
    match policy_failure(failure) { Some(error) => Err(error), None => Ok(()) }
}

fn policy_failure(failure: native_block_guard_abi::Failure) -> Option<CallbackFailure> {
    if failure.payload.is_null() { return None; }
    let mut original = native_thread_client::UncaughtFailure::success();
    original.error = native_thread_client::Failure { payload: failure.payload,
        destroy: failure.destroy, describe: failure.describe };
    if !failure.readout.is_null() {
        original.readout = unsafe { *failure.readout.cast::<native_throwable_print_abi::BorrowedException>() };
        original.thread_death = original.readout.operations.thread_death;
    }
    // Ownership payload and Throwable context are intentionally different. The shared Handler
    // printer must use this original readout when the ownership payload has no direct printer;
    // do not cast a leaf printer onto the unrelated PolicyFailure wrapper or make a new cause.
    Some(unsafe { CallbackFailure::from_uncaught(original) })
}

pub(super) enum StatFailure {
    Errno,
    Throwable(CallbackFailure),
}

/// Original Libcore.os.stat, including BlockGuardOs read and VM path policies.
/// Errno is the only caught category at the SharedPreferences stat call sites.
pub(super) fn stat(path: &std::path::Path)
    -> Result<native_block_guard_os_abi::Stat, StatFailure> {
    let spelling = path.to_str().ok_or_else(|| StatFailure::Throwable(
        CallbackFailure::new(Boundary("preferences pathname is not Unicode"))))?;
    let units: Vec<u16> = spelling.to_utf16_vec();
    #[cfg(native_framework_libcore)]
    let result = match crate::native_core_oj::native_core_libart::native_block_guard_os::stat_snapshot(&units) {
        Ok(snapshot) => return Ok(snapshot),
        Err(error) => error,
    };
    #[cfg(not(native_framework_libcore))]
    let result = {
        let mut snapshot = std::mem::MaybeUninit::uninit();
        let error = unsafe { native_block_guard_os_abi::native_block_guard_os_stat(
            units.as_ptr(), units.len(), snapshot.as_mut_ptr()) };
        if error.kind == 0 {
            return Ok(unsafe { snapshot.assume_init() });
        }
        error
    };
    match result.kind {
        1 => Err(StatFailure::Errno),
        3 => Err(StatFailure::Throwable(native_throwable_sdk::out_of_memory_failure())),
        4 => Err(StatFailure::Throwable(native_throwable_sdk::null_pointer_failure())),
        5 => Err(StatFailure::Throwable(policy_failure(result.policy).unwrap_or_else(||
            CallbackFailure::new(Boundary("Os policy failure lacks its original payload"))))),
        _ => Err(StatFailure::Throwable(CallbackFailure::new(
            Boundary("stat returned an unavailable original exception source")))),
    }
}

/// awaitLoadedLocked makes a new IllegalStateException with the same stored Throwable.
/// The independent cause lease survives later reload/replacement of mThrowable.
pub(super) fn illegal_state_cause(original: &CallbackFailure) -> CallbackFailure {
    match native_throwable_sdk::retained_cause(original) {
        Some(cause) => native_throwable_sdk::illegal_state_cause(cause),
        None => original.clone(), // Unknown Native producers never receive a fabricated Throwable.
    }
}
