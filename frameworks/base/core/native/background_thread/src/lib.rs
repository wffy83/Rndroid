// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/BackgroundThread.java
//   Copyright (C) 2013 The Android Open Source Project

//! Process-shared Native form of Android 14's `com.android.internal.os.BackgroundThread`.
//!
//! Exactly one `android.bg` HandlerThread, shared Handler, and HandlerExecutor are created in a
//! process. Consumers receive distinct typed views of that Handler, so their events retain one
//! global MessageQueue ordering without sharing business payloads.

use native_handler_runtime::{Handler, HandlerExecutor, MessageQueue};
#[cfg(native_background_thread_owner)]
use native_handler_runtime::{THREAD_PRIORITY_BACKGROUND, TRACE_TAG_SYSTEM_SERVER};
#[cfg(native_background_thread_owner)]
use crate::native_handler_runtime::HandlerThread;
#[cfg(not(native_background_thread_owner))]
use native_handler_runtime::HandlerThread;
use std::io;
use std::sync::Arc;
#[cfg(native_background_thread_owner)]
use std::sync::{Mutex, MutexGuard};

/// BackgroundThread slow-dispatch threshold configured by AOSP.
pub const SLOW_DISPATCH_THRESHOLD_MILLIS: u64 = 10_000;
/// BackgroundThread slow-delivery threshold configured by AOSP.
pub const SLOW_DELIVERY_THRESHOLD_MILLIS: u64 = 30_000;

#[cfg(native_background_thread_owner)]
static PROCESS_BACKGROUND_THREAD: Mutex<Option<Arc<BackgroundThread>>> = Mutex::new(None);

#[cfg(native_background_thread_owner)]
fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Owner of the process's one `android.bg` thread and queue.
pub struct BackgroundThread {
    _thread: Option<HandlerThread>,
    queue: MessageQueue,
    tid: i32,
    handler: Handler,
    executor: HandlerExecutor,
}

impl BackgroundThread {
    /// Returns the lazily-created process singleton.
    #[cfg(native_background_thread_owner)]
    pub fn process_shared() -> io::Result<Arc<Self>> {
        let mut slot = lock_unpoisoned(&PROCESS_BACKGROUND_THREAD);
        if let Some(background) = &*slot {
            return Ok(Arc::clone(background));
        }
        let background = Arc::new(Self::start().map_err(|error|
            io::Error::from_raw_os_error(error.raw_os_error().unwrap_or(5)))?);
        *slot = Some(Arc::clone(&background));
        Ok(background)
    }

    /// Stateless view of the singleton in the BackgroundThread DSO. No client-local singleton.
    #[cfg(not(native_background_thread_owner))]
    pub fn process_shared() -> io::Result<Arc<Self>> {
        use std::ffi::c_void;
        extern "C" {
            fn native_background_thread_get(handler: *mut *const c_void,
                queue: *mut *const c_void, tid: *mut i32) -> i32;
        }
        let (mut handler, mut queue, mut tid) = (std::ptr::null(), std::ptr::null(), -1);
        let status = unsafe { native_background_thread_get(&mut handler, &mut queue, &mut tid) };
        if status != 0 { return Err(io::Error::from_raw_os_error(status)); }
        let handler = unsafe { Handler::from_owned_native_handle(handler) };
        let queue = unsafe { MessageQueue::from_owned_native_handle(queue) };
        Ok(Arc::new(Self { executor: HandlerExecutor::with_original_class_name(&handler, "android.os.Handler"), handler, queue, tid, _thread: None }))
    }

    #[cfg(native_background_thread_owner)]
    fn start() -> io::Result<Self> {
        let thread = HandlerThread::start("android.bg", THREAD_PRIORITY_BACKGROUND)?;
        let queue = thread.queue();
        queue.set_trace_tag(TRACE_TAG_SYSTEM_SERVER);
        queue.set_slow_log_thresholds(
            SLOW_DISPATCH_THRESHOLD_MILLIS,
            SLOW_DELIVERY_THRESHOLD_MILLIS,
        );
        let handler = thread.create_handler(false, true);
        let executor = HandlerExecutor::with_original_class_name(&handler, "android.os.Handler");
        Ok(Self {
            tid: thread.thread_id(),
            _thread: Some(thread),
            queue,
            handler,
            executor,
        })
    }

    /// Returns the one shared Handler identity used by BackgroundThread consumers.
    pub fn handler(&self) -> Handler {
        self.handler.clone()
    }

    /// Returns the one HandlerExecutor attached to the shared Handler.
    pub fn executor(&self) -> HandlerExecutor {
        self.executor.clone()
    }

    /// Returns the one process-shared MessageQueue.
    pub fn queue(&self) -> MessageQueue {
        self.queue.clone()
    }

    /// Returns the `android.bg` Linux TID used by AMS cpuset placement.
    pub fn thread_id(&self) -> i32 {
        self.tid
    }
}

#[cfg(all(native_background_thread_owner, not(target_os = "android")))]
/// Borrows the original singleton and transfers one Handler and Queue reference to its caller.
///
/// # Safety
/// Outputs must point to writable pointer/TID storage. Only written on success.
#[no_mangle]
pub unsafe extern "C" fn native_background_thread_get(handler: *mut *const std::ffi::c_void,
    queue: *mut *const std::ffi::c_void, tid: *mut i32) -> i32 {
    match BackgroundThread::process_shared() {
        Ok(owner) => {
            handler.write(owner.handler().into_owned_native_handle());
            queue.write(owner.queue().into_owned_native_handle());
            tid.write(owner.thread_id());
            0
        }
        Err(error) => error.raw_os_error().unwrap_or(5),
    }
}
