// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/DisplayThread.java
// Copyright (C) 2013 The Android Open Source Project

//! Process-shared Native form of Android 14's `com.android.server.DisplayThread`.
//!
//! `android.display` is the single foreground, no-I/O `ServiceThread` shared by display,
//! window, input, and ActivityTaskSupervisor work. Its priority is exactly one below
//! `THREAD_PRIORITY_DISPLAY`, matching the API-34 constructor.

#[cfg(not(native_services_image))]
extern crate self as native_display_thread;
#[cfg(not(native_services_image))]
extern crate native_service_thread;

use native_framework::native_handler_runtime::{
    Handler, MessageQueue, THREAD_PRIORITY_DISPLAY, TRACE_TAG_SYSTEM_SERVER,
};
use crate::native_service_thread::ServiceThread;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

static PROCESS_DISPLAY_THREAD: Mutex<Option<Arc<DisplayThread>>> = Mutex::new(None);

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Owner of system_server's one `android.display` thread and MessageQueue.
pub struct DisplayThread {
    thread: ServiceThread,
    handler: Handler,
}

impl DisplayThread {
    /// Returns the lazily created process singleton corresponding to `DisplayThread.get()`.
    pub fn process_shared() -> io::Result<Arc<Self>> {
        let mut slot = lock_unpoisoned(&PROCESS_DISPLAY_THREAD);
        if let Some(thread) = &*slot {
            return Ok(Arc::clone(thread));
        }

        let thread = ServiceThread::start(
            "android.display",
            THREAD_PRIORITY_DISPLAY + 1,
            false,
        )?;
        let queue = thread.queue();
        queue.set_trace_tag(TRACE_TAG_SYSTEM_SERVER);
        let handler = thread.create_shared_handler();
        let display = Arc::new(Self { thread, handler });
        *slot = Some(Arc::clone(&display));
        Ok(display)
    }

    /// Returns DisplayThread's process-shared Handler identity.
    pub fn handler(&self) -> Handler {
        self.handler.clone()
    }

    /// Returns the one process-shared MessageQueue.
    pub fn queue(&self) -> MessageQueue {
        self.thread.queue()
    }

    /// Returns the live Linux TID, or -1 after the Looper exits.
    pub fn thread_id(&self) -> i32 {
        self.thread.thread_id()
    }
}
