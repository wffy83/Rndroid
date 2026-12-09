// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/Surface.java
// Copyright (C) 2007 The Android Open Source Project

//! Original Surface.OutOfResourcesException leaf, shared by Surface and its
//! SurfaceTexture constructor without a cycle between their native peers.
use native_handler_runtime::CallbackFailure;
/// Creates the original RuntimeException at its actual failing allocation call.
pub fn out_of_resources(message: Option<&[u16]>) -> CallbackFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    let description = native_throwable_text_abi::Description::utf16(
        "android.view.Surface$OutOfResourcesException", message)
        .with_catch_membership(native_throwable_text_abi::CatchMembership::SurfaceOutOfResources);
    let trace = unsafe { native_stack_trace_capture() };
    let root = unsafe { leaf::native_throwable_leaf_create(description, trace) };
    unsafe { CallbackFailure::from_uncaught(native_thread_client::UncaughtFailure {
        error: native_thread_client::Failure { payload: root, destroy: Some(leaf::native_throwable_leaf_release), describe: None },
        thread_death: false, print_stack: Some(leaf::native_throwable_leaf_print),
        readout: BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
            describe: None, print_stack: Some(leaf::native_throwable_leaf_print),
            leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
            unknown_host: false, dead_system: false, thread_death: false, runtime_exception: true, java_error: false,
        }},
    }) }
}
extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
