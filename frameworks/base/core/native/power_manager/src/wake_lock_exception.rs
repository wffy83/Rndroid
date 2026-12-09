// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/PowerManager.java
// Copyright (C) 2007 The Android Open Source Project

//! Original PowerManager.WakeLock.release under-lock exception, not a Binder transport error.
use native_throwable_print_abi::{leaf, LocalExceptionReadout};
use native_throwable_text_abi::Description;
static RUNTIME: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
    describe: Some(leaf::native_throwable_leaf_describe_utf8),
    print_stack: Some(leaf::native_throwable_leaf_print),
    leaf_view: Some(leaf::native_throwable_leaf_view),
    java_error: false, thread_death: false, runtime_exception: true, root_view: None, get_cause: None,
    unknown_host: false, dead_system: false,
};
static INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout { describe: None, ..RUNTIME };
pub(super) fn under_locked(tag: &str) -> binder::Status {
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let message = format!("WakeLock under-locked {tag}");
    let trace = unsafe { native_stack_trace_capture() };
    let description = Description::utf8("java.lang.RuntimeException", Some(&message));
    let readout = if description.code() == 0 { &RUNTIME } else { &INCOMPLETE };
    let original = unsafe { binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, trace),
        (readout as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
    // RuntimeException has no Parcel exception code. Retain its actual type and capture;
    // shared Framework dispatch, not this client, handles an unencodable unchecked exception.
    binder::Status::from_raw_transaction_error(binder::StatusCode::UNKNOWN_ERROR as i32, 0)
        .with_local_exception(original)
}
