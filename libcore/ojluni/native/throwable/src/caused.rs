// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Throwable(message,cause)'s admitted immutable constructor path. Original field ownership,
//! getCause identity and whole-print monitor; suppression stays in the same shared root.
#![allow(missing_docs)]
use native_throwable_print_abi::{leaf::View, BorrowedException, LocalExceptionReadout,
    Cause, CallResult, PrintStreamOrWriter};
use native_throwable_text_abi::{Description, Text};
use std::{ffi::c_void, sync::Arc};
struct Caused { root: *mut c_void, cause: Cause }
unsafe impl Send for Caused {}
unsafe impl Sync for Caused {}
impl Drop for Caused {
    fn drop(&mut self) { unsafe {
        super::leaf::native_throwable_leaf_release(self.root);
        if !self.cause.context.is_null() {
            self.cause.release.expect("original cause reference")(self.cause.context);
        }
    } }
}
/// # Safety
/// Transfers description, nullable owned capture and one nullable cause reference. The original
/// producer captures before description allocation. All cause operations are immutable Send+Sync,
/// non-unwinding and remain resident until release. No arbitrary initCause path is admitted.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_caused_create(description: Description, trace: *mut c_void,
    cause: Cause) -> *mut c_void {
    let root = super::leaf::native_throwable_leaf_create(description, trace);
    append_owned_leaf_cause(root, cause)
}
/// Parcel appends a newly constructed remote stack cause to its fresh ordinary exception.
/// This keeps that exception's existing description, capture and shared fields allocation.
/// # Safety
/// `root` transfers one fresh shared Leaf reference with no cause and no escaped aliases;
/// `cause` transfers one owned original cause, following the existing immutable contract.
/// This is not the arbitrary public initCause graph or Parcelable-exception path.
pub unsafe fn append_owned_leaf_cause(root: *mut c_void, cause: Cause) -> *mut c_void {
    Arc::into_raw(Arc::new(Caused { root, cause })).cast_mut().cast()
}
/// # Safety
/// Acquires an independent reference to a live original caused Throwable.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_caused_retain(root: *mut c_void) {
    Arc::increment_strong_count(root.cast::<Caused>());
}
/// # Safety
/// Consumes one original caused Throwable reference.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_caused_release(root: *mut c_void) {
    drop(Arc::from_raw(root.cast::<Caused>()));
}
/// # Safety
/// Read-only root fields borrowed for the lifetime of the retained caused Throwable.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_caused_root_view(root: *const c_void) -> View {
    super::leaf::native_throwable_leaf_view((*root.cast::<Caused>()).root)
}
/// # Safety
/// Borrow only: the returned cause is not another owned reference. Keep root retained.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_caused_get_cause(root: *const c_void) -> Cause {
    (*root.cast::<Caused>()).cause
}
/// # Safety
/// Original complete UTF-8 class/message; synchronous non-unwinding borrowed sink.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_caused_describe_utf8(root: *const c_void,
    context: *mut c_void, emit: Text) {
    super::leaf::native_throwable_leaf_describe_utf8((*root.cast::<Caused>()).root, context, emit);
}
/// # Safety
/// Borrowed live immutable constructor-only chain and synchronous target. Each enclosing
/// stack is the immediately preceding Throwable's, all under the original whole-print lock.
#[no_mangle]
pub unsafe extern "C" fn native_throwable_caused_print(root: *const c_void,
    target: *const PrintStreamOrWriter) -> CallResult {
    super::print::graph(BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
        describe: None, print_stack: Some(native_throwable_caused_print), leaf_view: None,
        root_view: Some(native_throwable_caused_root_view),
        get_cause: Some(native_throwable_caused_get_cause), unknown_host: false,
        dead_system: false, thread_death: false, runtime_exception: false, java_error: false,
    } }, target)
}
