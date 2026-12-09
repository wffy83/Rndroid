// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The concrete android.database throw sites; Throwable fields stay in core-oj.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_database_cursor::contract::CursorFailure;
use native_handler_runtime::CallbackFailure;
use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
use native_throwable_text_abi::{CatchMembership, Description};

pub(in crate::native_database_cursor) fn runtime(class: &'static str, message: Option<&[u16]>) -> CursorFailure {
    runtime_with_membership(class, message, CatchMembership::Other)
}
fn runtime_with_membership(class: &'static str, message: Option<&[u16]>, membership: CatchMembership) -> CursorFailure {
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let description = Description::utf16(class, message)
        .with_catch_membership(membership).with_parcel_exception_code(0);
    let complete = description.code() == 0;
    let root = unsafe { leaf::native_throwable_leaf_create(description, native_stack_trace_capture()) };
    let readout = BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
        describe: complete.then_some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
        unknown_host: false, dead_system: false, thread_death: false,
        runtime_exception: true, java_error: false,
    } };
    let original = unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload: root,
            destroy: Some(leaf::native_throwable_leaf_release), describe: readout.operations.describe },
        thread_death: false, print_stack: None, readout,
    }) };
    CursorFailure::original(original)
}

pub(in crate::native_database_cursor) fn stale() -> CursorFailure {
    runtime("android.database.StaleDataException",
        Some(&"Attempted to access a cursor after it has been closed.".to_utf16_vec()))
}

/// Original AbstractCursor.checkPosition's concrete index constructor.
pub(in crate::native_database_cursor) fn cursor_index_message(message: &[u16]) -> CursorFailure {
    runtime_with_membership("android.database.CursorIndexOutOfBoundsException", Some(message),
        CatchMembership::IndexOutOfBounds)
}
/// Original AbstractCursor.checkPosition's concrete index constructor.
pub fn index(position: i32, count: i32) -> CursorFailure {
    runtime_with_membership("android.database.CursorIndexOutOfBoundsException",
        Some(&format!("Index {position} requested, with a size of {count}").to_utf16_vec()),
        CatchMembership::IndexOutOfBounds)
}
/// Original AbstractWindowedCursor.checkPosition's closed-window exception.
pub fn closed_window() -> CursorFailure {
    runtime("android.database.StaleDataException",
        Some(&"Attempting to access a closed CursorWindow.Most probable cause: cursor is deactivated prior to calling this method."
            .to_utf16_vec()))
}
/// Original CursorWindow nativeCreate/nativeCreateFromParcel constructor failure.
pub fn window_allocation(message: &[u16]) -> CursorFailure {
    runtime("android.database.CursorWindowAllocationException", Some(message))
}
