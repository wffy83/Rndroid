// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/ThreadLocalWorkSource.java
//   Copyright (C) 2018 The Android Open Source Project

//! Process-shared Binder transaction/work-source state. No Binder pool or driver is created here.
//! Framework owns the TLS and propagation switch. Separate images carry the existing scope token.

pub mod thread_local_work_source;
use thread_local_work_source::ThreadLocalWorkSource;
mod work_source_abi;
use work_source_abi::WorkSourceScope;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, Ordering};

thread_local! {
    static TRANSACTION_ENTRY_STACK: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}
static WORK_SOURCE_PROPAGATION_ENABLED: AtomicBool = AtomicBool::new(false);

#[cfg(native_framework_libcore)]
extern "C" {
    fn native_binder_process_ensure_started() -> i32;
}

/// # Safety
/// `scope` points to writable, properly aligned storage owned by the caller for this scope.
#[no_mangle]
pub unsafe extern "C" fn native_binder_work_source_enter(uid: i32, scope: *mut WorkSourceScope) {
    let previous_thread_uid = ThreadLocalWorkSource::set_uid(uid) as i32;
    // ThreadLocalWorkSource is independent of IPCThreadState. The Framework proxy listener
    // samples this TLS only at transact, after the request's interface header was written.
    // Keep the existing token layout for paired clients; its Binder fields are now unused.
    scope.write(WorkSourceScope { binder_token: 0, previous_thread_uid, propagated: 0 });
}

/// # Safety
/// `scope` is a live token from enter, restored exactly once on the same thread in scope order.
#[no_mangle]
pub unsafe extern "C" fn native_binder_work_source_leave(scope: *const WorkSourceScope) {
    let scope = &*scope;
    ThreadLocalWorkSource::restore(i64::from(scope.previous_thread_uid));
}

/// Enters a real nested serving-stack frame; local-interface reentry does not push a frame.
pub(crate) fn transaction_enter(serving_stack_pointer: usize) -> bool {
    TRANSACTION_ENTRY_STACK.with(|stack| {
        let mut stack = stack.borrow_mut();
        if serving_stack_pointer == 0 || stack.last().copied() == Some(serving_stack_pointer) {
            false
        } else {
            stack.push(serving_stack_pointer);
            true
        }
    })
}

#[no_mangle]
pub extern "C" fn native_binder_transaction_enter(serving_stack_pointer: usize) -> bool {
    transaction_enter(serving_stack_pointer)
}

/// Pops the frame after work-source restoration.
pub(crate) fn transaction_leave(serving_stack_pointer: usize) -> bool {
    TRANSACTION_ENTRY_STACK.with(|stack| stack.borrow_mut().pop() == Some(serving_stack_pointer))
}

#[no_mangle]
pub extern "C" fn native_binder_transaction_leave(serving_stack_pointer: usize) -> bool {
    transaction_leave(serving_stack_pointer)
}

/// Returns the original ThreadLocalWorkSource, not IPCThreadState's independently cleared UID.
#[no_mangle]
pub extern "C" fn native_binder_thread_work_source_uid() -> i32 {
    ThreadLocalWorkSource::get_uid()
}

/// Preserves the original pool-ready check before changing the process-global listener switch.
#[cfg(native_framework_libcore)]
pub(crate) fn set_propagation(enabled: bool) -> i32 {
    let status = unsafe { native_binder_process_ensure_started() };
    if status == 0 { WORK_SOURCE_PROPAGATION_ENABLED.store(enabled, Ordering::Release); }
    status
}

pub(crate) fn propagation_enabled() -> bool {
    WORK_SOURCE_PROPAGATION_ENABLED.load(Ordering::Acquire)
}

/// Returns whether outgoing Binder work-source propagation is enabled in this process.
#[no_mangle]
pub extern "C" fn native_binder_work_source_propagation_enabled() -> bool {
    propagation_enabled()
}
