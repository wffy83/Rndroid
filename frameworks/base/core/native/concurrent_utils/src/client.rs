// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/ConcurrentUtils.java
//   Copyright (C) 2016 The Android Open Source Project

//! Stateless ConcurrentUtils caller; factories and executor state stay in their shared owners.

use native_thread_pool_executor_client::{FixedThreadPool, InvalidCoreSize};
use native_future_task_client::{FutureTask, UncaughtFailure, Value};
use native_thread_pool_executor_client::ThreadFactory;
use std::ffi::c_void;
extern "C" {
    fn native_concurrent_utils_wait(future: *const c_void, description: *const u16, length: usize,
        is_null: bool, value: *mut Value) -> UncaughtFailure;
    fn native_concurrent_utils_named_factory(prefix: *const u16, length: usize, priority: i32)
        -> ThreadFactory;
}
mod wait_error;
pub use wait_error::WaitError;
/// Original waitForFutureNoInterrupt; None preserves Java's nullable description concatenation.
pub fn wait_for_future_no_interrupt(future: &FutureTask, description: Option<&[u16]>)
    -> Result<Value, WaitError> {
    let text = description.unwrap_or_default();
    let mut value = Value::null();
    let error = unsafe { native_concurrent_utils_wait(future.as_ptr(), text.as_ptr(), text.len(),
        description.is_none(), &mut value) };
    if error.error.payload.is_null() { Ok(value) } else { Err(WaitError(Some(error))) }
}
/// Original newFixedThreadPool(nThreads, poolName, linuxThreadPriority).
/// # Safety
/// The current Android Thread and applicable inherited-context/RuntimeInit setup must be
/// complete. Both provider images must remain loaded through all pool handles, workers and tasks.
pub unsafe fn new_fixed_thread_pool(size: i32, name: &[u16], priority: i32)
    -> Result<FixedThreadPool, InvalidCoreSize> {
    let factory = native_concurrent_utils_named_factory(name.as_ptr(), name.len(), priority);
    FixedThreadPool::with_named_factory(size, factory)
}
