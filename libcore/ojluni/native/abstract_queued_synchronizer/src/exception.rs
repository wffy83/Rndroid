// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Exceptions are created at AQS's original throw points, not reconstructed by its consumers.
use native_thread_client::{Failure, UncaughtFailure};
use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
use native_throwable_text_abi::{CatchMembership, Description};
use std::ffi::c_void;
extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
fn create(class: &'static str, runtime_exception: bool) -> UncaughtFailure { unsafe {
    let trace = native_stack_trace_capture();
    let description = Description::utf8(class, None).with_catch_membership(
        if runtime_exception { CatchMembership::Other } else { CatchMembership::Exception });
    let describe = if description.code() == 0 { Some(leaf::native_throwable_leaf_describe_utf8
        as native_throwable_text_abi::Describe) } else { None };
    let root = leaf::native_throwable_leaf_create(description, trace);
    UncaughtFailure { error: Failure { payload: root,
        destroy: Some(leaf::native_throwable_leaf_release), describe }, thread_death: false,
        print_stack: Some(leaf::native_throwable_leaf_print),
        readout: BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
            describe, print_stack: Some(leaf::native_throwable_leaf_print),
            leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
            unknown_host: false, dead_system: false, java_error: false, thread_death: false, runtime_exception } } }
} }
pub fn interrupted() -> UncaughtFailure { create("java.lang.InterruptedException", false) }
pub fn illegal_monitor() -> UncaughtFailure { create("java.lang.IllegalMonitorStateException", true) }
