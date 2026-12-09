// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! APP Process SDK caller; all producer code and C++ algorithms stay in shared Framework.
use std::{ffi::c_void, ptr::NonNull};
extern "C" {
    fn native_process_set_current_thread_priority(priority: i32) -> *mut c_void;
    fn native_process_set_thread_priority(tid: i32, priority: i32) -> *mut c_void;
    fn native_process_get_thread_priority(tid: i32, output: *mut i32) -> *mut c_void;
    fn native_process_my_tid() -> i32;
    fn native_process_sdk_my_user_handle() -> i32;
}
/// Original Process.myUserHandle value, read through its original shared Process owner.
pub fn my_user_handle() -> i32 { unsafe { native_process_sdk_my_user_handle() } }
pub use native_process_priority_error::PriorityError;
/// Process.setThreadPriority(int): real current TID, original native operation and exception.
pub fn set_current_thread_priority(priority: i32) -> Result<(), PriorityError> {
    match NonNull::new(unsafe { native_process_set_current_thread_priority(priority) }) {
        None => Ok(()), Some(error) => Err(unsafe { PriorityError::from_owned_handle(error.as_ptr()) }),
    }
}

/// Sets the same Process priority from a Runnable and preserves its original exception.
#[cfg(target_os = "android")]
pub fn set_current_thread_priority_for_callback(priority: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
    set_current_thread_priority(priority).map_err(|error| unsafe {
        native_handler_runtime::CallbackFailure::from_uncaught(error.into_uncaught())
    })
}
/// Original Process.setThreadPriority(int tid, int priority).
pub fn set_thread_priority(tid: i32, priority: i32) -> Result<(), PriorityError> {
    match NonNull::new(unsafe { native_process_set_thread_priority(tid, priority) }) {
        None => Ok(()), Some(error) => Err(unsafe { PriorityError::from_owned_handle(error.as_ptr()) }),
    }
}

/// Original Process.getThreadPriority(int tid), retaining its native exception category.
pub fn get_thread_priority(tid: i32) -> Result<i32, PriorityError> {
    let mut priority = 0;
    match NonNull::new(unsafe { native_process_get_thread_priority(tid, &mut priority) }) {
        None => Ok(priority), Some(error) => Err(unsafe { PriorityError::from_owned_handle(error.as_ptr()) }),
    }
}

/// Original Process.myTid; this is not an invented Handler or worker identity.
pub fn my_tid() -> i32 { unsafe { native_process_my_tid() } }
