// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/UiThread.java
// Copyright (C) 2013 The Android Open Source Project

//! Process-shared Native form of Android 14's `com.android.server.UiThread`.
//!
//! `android.ui` is a foreground, no-I/O `ServiceThread` placed in the top-app scheduling group
//! before `ServiceThread.run`. Its shared Handler is process-global; owners such as
//! ActivityManager create their own Handler identities on the same Looper.

#[cfg(not(native_services_image))]
extern crate self as native_ui_thread;
#[cfg(not(native_services_image))]
extern crate native_service_thread;

use native_framework::native_handler_runtime::{
    current_thread_tid, move_thread_to_top_app_sched_group, Handler, MessageQueue,
    THREAD_PRIORITY_FOREGROUND, TRACE_TAG_SYSTEM_SERVER,
};
use crate::native_service_thread::ServiceThread;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

/// UiThread slow-dispatch threshold configured by AOSP.
pub const SLOW_DISPATCH_THRESHOLD_MILLIS: u64 = 100;
/// UiThread slow-delivery threshold configured by AOSP.
pub const SLOW_DELIVERY_THRESHOLD_MILLIS: u64 = 200;

static PROCESS_UI_THREAD: Mutex<Option<Arc<UiThread>>> = Mutex::new(None);

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Owner of system_server's one `android.ui` thread and queue.
pub struct UiThread {
    thread: ServiceThread,
    handler: Handler,
}

impl UiThread {
    /// Returns the lazily-created process singleton.
    pub fn process_shared() -> io::Result<Arc<Self>> {
        let mut slot = lock_unpoisoned(&PROCESS_UI_THREAD);
        if let Some(ui) = &*slot {
            return Ok(Arc::clone(ui));
        }
        let ui = Arc::new(Self::start_isolated()?);
        *slot = Some(Arc::clone(&ui));
        Ok(ui)
    }

    /// Creates an isolated topology-equivalent owner for construction tests.
    #[doc(hidden)]
    pub fn start_isolated() -> io::Result<Self> {
        let thread = ServiceThread::start_with_fallible_hook(
            "android.ui",
            THREAD_PRIORITY_FOREGROUND,
            false,
            || {
                // UiThread.run performs this before ServiceThread.run. The production profile is
                // mandatory: AOSP terminates this thread if Process.setThreadGroup fails.
                move_thread_to_top_app_sched_group(current_thread_tid())
            },
        )?;
        let queue = thread.queue();
        queue.set_trace_tag(TRACE_TAG_SYSTEM_SERVER);
        queue.set_slow_log_thresholds(
            SLOW_DISPATCH_THRESHOLD_MILLIS,
            SLOW_DELIVERY_THRESHOLD_MILLIS,
        );
        let handler = thread.create_shared_handler();
        Ok(Self { thread, handler })
    }

    /// Returns the process-shared Handler created by `UiThread.ensureThreadLocked`.
    pub fn handler(&self) -> Handler {
        self.handler.clone()
    }

    /// Creates an owner-specific Handler on the existing `android.ui` Looper.
    pub fn create_handler(&self, asynchronous: bool, shared: bool) -> Handler {
        self.thread.queue().create_handler(asynchronous, shared)
    }

    /// Returns the process-shared MessageQueue.
    pub fn queue(&self) -> MessageQueue {
        self.thread.queue()
    }

    /// Returns the live Linux TID, or -1 after exit.
    pub fn thread_id(&self) -> i32 {
        self.thread.thread_id()
    }

    /// Test/process teardown. Production keeps the singleton for system_server's lifetime.
    #[doc(hidden)]
    pub fn shutdown_isolated(self, safely: bool) -> std::thread::Result<()> {
        let _ = self.thread.quit(safely);
        let _ = self.thread.join()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_handler_runtime::{HandlerError, MessageOptions};
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn shared_ui_handler_and_owner_async_handler_use_one_android_ui_queue() {
        let ui = UiThread::start_isolated().unwrap();
        assert!(ui.thread_id() > 0);
        assert_eq!(
            ui.handler().remove_callbacks_and_messages(None),
            Err(HandlerError::NullTokenOnSharedHandler)
        );

        let barrier = ui.queue().post_sync_barrier().unwrap();
        let (sender, receiver) = mpsc::channel();
        let sender = Arc::new(Mutex::new(sender));
        let synchronous = ui.handler().typed(Arc::new({
            let sender = Arc::clone(&sender);
            move |(): ()| {
                lock_unpoisoned(&sender).send("shared").unwrap();
            }
        }));
        let async_sender = Arc::clone(&sender);
        let asynchronous = ui
            .create_handler(true, false)
            .typed(Arc::new(move |(): ()| {
                lock_unpoisoned(&async_sender).send("owner-async").unwrap();
            }));
        synchronous.send((), MessageOptions::default()).unwrap();
        asynchronous.send((), MessageOptions::default()).unwrap();

        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            "owner-async"
        );
        assert!(receiver.recv_timeout(Duration::from_millis(20)).is_err());
        ui.queue().remove_sync_barrier(barrier).unwrap();
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            "shared"
        );
        ui.shutdown_isolated(true).unwrap();
    }
}
