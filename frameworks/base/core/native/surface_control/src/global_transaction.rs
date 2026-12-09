// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/SurfaceControl.java
// Copyright (C) 2013 The Android Open Source Project

//! SurfaceControl.class's deprecated global Transaction and original nesting monitor.
//! Linked once into libnative_surface_control_bridge; no state lives in consumer rlibs.
use parking_lot::ReentrantMutex;
use std::{cell::RefCell, ffi::c_void};
use crate::native_surface_control_reparent_state::ReparentedSurfaces;

#[derive(Default)]
struct State {
    transaction: usize,
    nesting: i64,
    reparented: ReparentedSurfaces,
}
static GLOBAL: ReentrantMutex<RefCell<State>> = parking_lot::const_reentrant_mutex(
    RefCell::new(State { transaction: 0, nesting: 0, reparented: ReparentedSurfaces::new() }));

fn global() -> &'static ReentrantMutex<RefCell<State>> {
    &GLOBAL
}

/// Same process-resident GlobalTransaction native object. Only its pointer is
/// projected; no second wrapper, state or transaction allocation is created.
/// Mutation requires the original caller's transaction/locking contract.
pub fn native_transaction_handle() -> Option<std::ptr::NonNull<c_void>> {
    let monitor = global().lock();
    let pointer = monitor.borrow().transaction as *mut c_void;
    std::ptr::NonNull::new(pointer)
}

extern "C" {
    fn native_surface_control_transaction_create() -> *mut c_void;
    fn native_surface_control_transaction_merge(transaction: *mut c_void, other: *mut c_void);
    fn native_surface_control_transaction_apply(transaction: *mut c_void);
    fn native_surface_control_log_unmatched_close();
}

/// Original openTransaction: initialize on first use and increment under the class monitor.
pub(crate) fn native_surface_control_open_transaction() {
    let monitor = global().lock();
    let missing = monitor.borrow().transaction == 0;
    if missing {
        let transaction = unsafe { native_surface_control_transaction_create() };
        // Like the original native constructor, allocation failure is not successful creation.
        assert!(!transaction.is_null(), "SurfaceControl native transaction allocation");
        monitor.borrow_mut().transaction = transaction as usize;
    }
    let mut state = monitor.borrow_mut();
    state.nesting = state.nesting.wrapping_add(1);
}

/// Zero succeeds; one preserves dereferencing an uninitialized global Transaction.
/// # Safety
/// `other` and its reparented map are the same caller-owned Transaction. The Rust value
/// container is synchronously borrowed only by this same-version platform owner, never APP.
pub(crate) unsafe fn native_surface_control_merge_to_global_transaction(
    other: *mut c_void,
    reparented: *mut c_void,
) -> i32 {
    let monitor = global().lock();
    let transaction = monitor.borrow().transaction as *mut c_void;
    if transaction.is_null() { return 1; }
    let retired = {
        monitor.borrow_mut().reparented.merge(&mut *reparented.cast::<ReparentedSurfaces>())
    };
    // SurfaceControl final release/CloseGuard can reenter this class monitor. The putAll and
    // source.clear are already committed, but no RefCell borrow spans those original drops.
    drop(retired);
    // End the Rust field borrow before native code, but retain the original class monitor.
    native_surface_control_transaction_merge(transaction, other);
    0
}

/// Original closeTransaction. Unbalanced close logs but still applies an existing global
/// transaction; it is not an IllegalStateException or an automatic nesting-count reset.
pub(crate) fn native_surface_control_close_transaction() -> i32 {
    let monitor = global().lock();
    let (unmatched, nested, transaction) = {
        let mut state = monitor.borrow_mut();
        let unmatched = state.nesting == 0;
        if !unmatched { state.nesting = state.nesting.wrapping_sub(1); }
        (unmatched, !unmatched && state.nesting > 0, state.transaction as *mut c_void)
    };
    if unmatched { unsafe { native_surface_control_log_unmatched_close() }; }
    if nested { return 0; }
    if transaction.is_null() { return 1; }
    // Original notifyReparentedSurfaces precedes nativeApply; storage borrows are short.
    // Current Builder objects have no registered listeners. The original global Transaction
    // retains the same wrappers after putAll/other.clear, including explicitly released ones.
    loop {
        let entry = { monitor.borrow_mut().reparented.take_last() };
        let Some(entry) = entry else { break };
        let child_monitor = entry.child.reparent_monitor().enter();
        drop(entry.parent);
        drop(child_monitor);
        drop(entry.child);
    }
    // The original nativeApplyTransaction is void: do not promote libgui's status to failure.
    unsafe { native_surface_control_transaction_apply(transaction) };
    0
}
