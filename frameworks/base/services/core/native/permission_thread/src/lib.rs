// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/PermissionThread.java
// Copyright (C) 2021 The Android Open Source Project

//! Process-shared Native form of Android 14's `com.android.server.PermissionThread`.
//!
//! The service owns exactly one `android.perm` ServiceThread in system_server. Permission and
//! AppOps consumers share its Handler/Executor without copying the thread into either owner.

#[cfg(not(native_services_image))]
extern crate self as native_permission_thread;

use native_framework::native_handler_runtime::{
    Handler, HandlerExecutor, MessageQueue, THREAD_PRIORITY_DEFAULT, TRACE_TAG_SYSTEM_SERVER,
};
use crate::native_service_thread::ServiceThread;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

/// PermissionThread slow-dispatch threshold configured by AOSP.
pub const SLOW_DISPATCH_THRESHOLD_MILLIS: u64 = 100;
/// PermissionThread slow-delivery threshold configured by AOSP.
pub const SLOW_DELIVERY_THRESHOLD_MILLIS: u64 = 200;

static PROCESS_PERMISSION_THREAD: Mutex<Option<Arc<PermissionThread>>> = Mutex::new(None);

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Owner of system_server's one `android.perm` ServiceThread.
pub struct PermissionThread {
    thread: ServiceThread,
    handler: Handler,
    executor: HandlerExecutor,
}

impl PermissionThread {
    /// Returns the lazily-created process singleton.
    pub fn process_shared() -> io::Result<Arc<Self>> {
        let mut slot = lock_unpoisoned(&PROCESS_PERMISSION_THREAD);
        if let Some(permission) = &*slot {
            return Ok(Arc::clone(permission));
        }
        let permission = Arc::new(Self::start_isolated()?);
        *slot = Some(Arc::clone(&permission));
        Ok(permission)
    }

    /// Creates an isolated topology-equivalent owner for conformance tests.
    #[doc(hidden)]
    pub fn start_isolated() -> io::Result<Self> {
        let thread = ServiceThread::start("android.perm", THREAD_PRIORITY_DEFAULT, true)?;
        let queue = thread.queue();
        queue.set_trace_tag(TRACE_TAG_SYSTEM_SERVER);
        queue.set_slow_log_thresholds(
            SLOW_DISPATCH_THRESHOLD_MILLIS,
            SLOW_DELIVERY_THRESHOLD_MILLIS,
        );
        let handler = thread.create_handler(false);
        let executor = HandlerExecutor::new(&handler);
        Ok(Self {
            thread,
            handler,
            executor,
        })
    }

    /// Returns the singleton's conventional non-shared Handler.
    pub fn handler(&self) -> Handler {
        self.handler.clone()
    }

    /// Returns the singleton's HandlerExecutor.
    pub fn executor(&self) -> HandlerExecutor {
        self.executor.clone()
    }

    /// Returns the one `android.perm` MessageQueue.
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
    use native_handler_runtime::MessageOptions;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn handler_and_executor_share_one_android_perm_service_thread() {
        let permission = PermissionThread::start_isolated().unwrap();
        assert!(permission.thread_id() > 0);
        let (sender, receiver) = mpsc::channel();
        let sender = Arc::new(Mutex::new(sender));
        let typed = permission.handler().typed(Arc::new({
            let sender = Arc::clone(&sender);
            move |value: i32| {
                lock_unpoisoned(&sender)
                    .send((value, std::thread::current().name().unwrap().to_owned()))
                    .unwrap()
            }
        }));
        typed.send(1, MessageOptions::default()).unwrap();
        let executor_sender = Arc::clone(&sender);
        permission
            .executor()
            .execute(move || {
                lock_unpoisoned(&executor_sender)
                    .send((2, std::thread::current().name().unwrap().to_owned()))
                    .unwrap()
            })
            .unwrap();
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            (1, "android.perm".to_owned())
        );
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            (2, "android.perm".to_owned())
        );
        permission.shutdown_isolated(true).unwrap();
    }
}
