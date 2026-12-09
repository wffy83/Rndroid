// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/FgThread.java
// Copyright (C) 2013 The Android Open Source Project

//! Process-shared Native form of Android 14's `com.android.server.FgThread`.
//!
//! `android.fg` is the single I/O-capable, default-priority ServiceThread used for short
//! foreground system-server work. Its Handler and HandlerExecutor share one process-global
//! MessageQueue; consumers create typed events without creating replacement threads.

#[cfg(not(native_services_image))]
extern crate self as native_fg_thread;
#[cfg(not(native_services_image))]
extern crate native_service_thread;

use native_framework::native_handler_runtime::{
    Handler, HandlerExecutor, MessageQueue, THREAD_PRIORITY_DEFAULT, TRACE_TAG_SYSTEM_SERVER,
};
use crate::native_service_thread::ServiceThread;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

/// FgThread slow-dispatch threshold configured by AOSP.
pub const SLOW_DISPATCH_THRESHOLD_MILLIS: u64 = 100;
/// FgThread slow-delivery threshold configured by AOSP.
pub const SLOW_DELIVERY_THRESHOLD_MILLIS: u64 = 200;

static PROCESS_FG_THREAD: Mutex<Option<Arc<FgThread>>> = Mutex::new(None);

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Owner of system_server's one `android.fg` thread and queue.
pub struct FgThread {
    thread: ServiceThread,
    handler: Handler,
    executor: HandlerExecutor,
}

impl FgThread {
    /// Returns the lazily-created process singleton corresponding to `FgThread.get()`.
    pub fn process_shared() -> io::Result<Arc<Self>> {
        let mut slot = lock_unpoisoned(&PROCESS_FG_THREAD);
        if let Some(thread) = &*slot {
            return Ok(Arc::clone(thread));
        }

        let thread = ServiceThread::start("android.fg", THREAD_PRIORITY_DEFAULT, true)?;
        let queue = thread.queue();
        queue.set_trace_tag(TRACE_TAG_SYSTEM_SERVER);
        queue.set_slow_log_thresholds(
            SLOW_DISPATCH_THRESHOLD_MILLIS,
            SLOW_DELIVERY_THRESHOLD_MILLIS,
        );
        let handler = thread.create_shared_handler();
        let executor = HandlerExecutor::new(&handler);
        let foreground = Arc::new(Self {
            thread,
            handler,
            executor,
        });
        *slot = Some(Arc::clone(&foreground));
        Ok(foreground)
    }

    /// Returns FgThread's process-shared Handler identity.
    pub fn handler(&self) -> Handler {
        self.handler.clone()
    }

    /// Returns the HandlerExecutor attached to the same shared Handler.
    pub fn executor(&self) -> HandlerExecutor {
        self.executor.clone()
    }

    /// Returns the one process-shared MessageQueue.
    pub fn queue(&self) -> MessageQueue {
        self.thread.queue()
    }

    /// Returns the live Linux TID, or -1 after exit.
    pub fn thread_id(&self) -> i32 {
        self.thread.thread_id()
    }
}
