// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/ServiceThread.java
// Copyright (C) 2008 The Android Open Source Project

//! Native form of Android 14's `com.android.server.ServiceThread`.
//!
//! The type retains HandlerThread ownership and construction order. It does not add another
//! queue or worker: every Handler created here targets the HandlerThread's one libutils Looper.

#[cfg(not(native_services_image))]
extern crate self as native_service_thread;

use native_framework::native_process_priority::set_can_self_background;
use native_framework::native_handler_runtime::{
    Handler, HandlerThread, LooperError, MessageQueue,
};
use std::io;
use std::thread;

/// System-service HandlerThread with AOSP's per-thread I/O policy choice.
pub struct ServiceThread {
    thread: HandlerThread,
    allow_io: bool,
}

impl ServiceThread {
    /// Starts `ServiceThread.run`: disallow self-backgrounding, initialize the selected
    /// StrictMode boundary, then enter the ordinary HandlerThread lifecycle.
    pub fn start(name: impl Into<String>, priority: i32, allow_io: bool) -> io::Result<Self> {
        Self::start_with_hook(name, priority, allow_io, || {})
    }

    /// Starts a ServiceThread subclass whose overridden `run` performs one owner action before
    /// entering `ServiceThread.run`, as `UiThread` does for its scheduling group.
    #[doc(hidden)]
    pub fn start_with_hook<B>(
        name: impl Into<String>,
        priority: i32,
        allow_io: bool,
        before_service_run: B,
    ) -> io::Result<Self>
    where
        B: FnOnce() + Send + 'static,
    {
        Self::start_with_fallible_hook(name, priority, allow_io, move || {
            before_service_run();
            Ok(())
        })
    }

    /// Starts a ServiceThread subclass whose action before `ServiceThread.run` can fail.
    #[doc(hidden)]
    pub fn start_with_fallible_hook<B>(
        name: impl Into<String>,
        priority: i32,
        allow_io: bool,
        before_service_run: B,
    ) -> io::Result<Self>
    where
        B: FnOnce() -> io::Result<()> + Send + 'static,
    {
        let thread = HandlerThread::start_with_fallible_hooks(
            name,
            priority,
            move || {
                before_service_run()?;
                set_can_self_background(false);
                if !allow_io {
                    #[cfg(target_os = "android")]
                    native_framework::native_strictmode_runtime::NativeStrictMode::init_service_thread_defaults()
                        .map_err(|error| io::Error::new(io::ErrorKind::Other, error))?;
                    #[cfg(not(target_os = "android"))]
                    return Err(io::Error::new(io::ErrorKind::Unsupported,
                        "Android ServiceThread policy requires the device StrictMode owner"));
                }
                Ok(())
            },
            || {},
        )?;
        Ok(Self { thread, allow_io })
    }

    /// Returns the configured Android thread name.
    pub fn name(&self) -> &str {
        self.thread.name()
    }

    /// Returns the configured Android nice priority.
    pub fn priority(&self) -> i32 {
        self.thread.priority()
    }

    /// Returns whether this service thread permits owner I/O.
    pub fn allows_io(&self) -> bool {
        self.allow_io
    }

    /// Returns the Linux TID, or -1 before run or after a normal Looper exit.
    pub fn thread_id(&self) -> i32 {
        self.thread.thread_id()
    }

    /// Creates a conventional non-shared Handler on this thread.
    pub fn create_handler(&self, asynchronous: bool) -> Handler {
        self.thread.create_handler(asynchronous, false)
    }

    /// Implements `ServiceThread.makeSharedHandler` on this thread's existing Looper.
    pub fn create_shared_handler(&self) -> Handler {
        self.thread.create_handler(false, true)
    }

    /// Returns the thread's one MessageQueue.
    pub fn queue(&self) -> MessageQueue {
        self.thread.queue()
    }

    /// Requests immediate or safe shutdown.
    pub fn quit(&self, safely: bool) -> Result<bool, LooperError> {
        self.thread.quit(safely)
    }

    /// Joins the underlying HandlerThread.
    pub fn join(self) -> thread::Result<Result<(), LooperError>> {
        self.thread.join()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_handler_runtime::{HandlerError, HandlerExecutor, THREAD_PRIORITY_FOREGROUND};
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn service_thread_owns_one_looper_and_preserves_shared_handler_rules() {
        // Host topology tests do not load the Android Framework StrictMode owner. The device
        // version exercises false and verifies the policy in the same owner used by Binder.
        let allow_io = !cfg!(target_os = "android");
        let service =
            ServiceThread::start("ServiceThreadTest", THREAD_PRIORITY_FOREGROUND, allow_io).unwrap();
        assert_eq!(service.name(), "ServiceThreadTest");
        assert_eq!(service.priority(), THREAD_PRIORITY_FOREGROUND);
        assert_eq!(service.allows_io(), allow_io);
        let shared = service.create_shared_handler();
        assert!(service.thread_id() > 0);
        assert_eq!(
            shared.remove_callbacks_and_messages(None),
            Err(HandlerError::NullTokenOnSharedHandler)
        );
        let executor = HandlerExecutor::new(&shared);
        let (sender, receiver) = mpsc::channel();
        executor
            .execute(move || {
                #[cfg(target_os = "android")]
                assert!(native_strictmode_runtime::NativeStrictMode::current_thread_policy()
                    .expect("ServiceThread installed defaults").mask()
                    & native_strictmode_runtime::DETECT_THREAD_NETWORK != 0);
                sender
                    .send(thread::current().name().unwrap().to_owned())
                    .unwrap()
            })
            .unwrap();
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            "ServiceThreadTest"
        );

        service.quit(true).unwrap();
        assert_eq!(service.join().unwrap(), Ok(()));
    }
}
