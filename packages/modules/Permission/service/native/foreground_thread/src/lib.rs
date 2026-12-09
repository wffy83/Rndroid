// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-shared Native form of `com.android.permission.util.ForegroundThread`.
//!
//! Role and SafetyCenter share exactly one lazily-created HandlerThread, Handler, and
//! HandlerExecutor in the Permission service process.

#[cfg(not(native_services_image))]
extern crate self as native_permission_foreground_thread;

#[cfg(target_os = "android")]
use native_framework::native_handler_runtime as native_handler_runtime_platform;

use native_handler_runtime::{Handler, HandlerExecutor, MessageQueue, THREAD_PRIORITY_DEFAULT};
use native_handler_runtime_platform::HandlerThread;
use native_monitor_client::Monitor;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

/// Exact Java `HandlerThread` name used by the Permission module.
pub const THREAD_NAME: &str = "com.android.permission.util.ForegroundThread";

#[derive(Default)]
struct Fields {
    instance: Option<Arc<PermissionForegroundThread>>,
    handler: Option<Handler>,
    executor: Option<HandlerExecutor>,
}

struct Class {
    monitor: Monitor,
    fields: Mutex<Fields>,
}

fn class() -> &'static Class {
    static CLASS: OnceLock<Class> = OnceLock::new();
    CLASS.get_or_init(|| Class { monitor: Monitor::new(), fields: Mutex::new(Fields::default()) })
}

/// Owner of the Permission module's one foreground HandlerThread.
pub struct PermissionForegroundThread {
    thread: HandlerThread,
    isolated_handlers: Option<(Handler, HandlerExecutor)>,
}

impl PermissionForegroundThread {
    /// Returns the lazily-created process singleton used by all Permission module services.
    pub fn process_shared() -> io::Result<Arc<Self>> {
        let class = class();
        let _guard = class.monitor.enter();
        Self::ensure_instance_locked(class)?;
        Ok(lock_unpoisoned(&class.fields).instance.clone()
            .expect("ensureInstanceLocked assigned sInstance"))
    }

    fn ensure_instance_locked(class: &Class) -> io::Result<()> {
        if lock_unpoisoned(&class.fields).instance.is_some() { return Ok(()); }
        let instance = Arc::new(Self {
            thread: HandlerThread::construct(THREAD_NAME, THREAD_PRIORITY_DEFAULT)?,
            isolated_handlers: None,
        });
        // sInstance is published BEFORE start. A failure retains this exact object and
        // whichever class fields have already been assigned; later getters do not retry.
        let old = lock_unpoisoned(&class.fields).instance.replace(instance.clone());
        drop(old);
        instance.thread.start_constructed()?;
        let queue = instance.thread.looper_queue().ok_or_else(|| io::Error::new(
            io::ErrorKind::Other, native_throwable_sdk::null_pointer_failure()))?;
        let handler = queue.create_handler(false, false);
        let old = lock_unpoisoned(&class.fields).handler.replace(handler.clone());
        drop(old);
        let executor = HandlerExecutor::new(&handler);
        let old = lock_unpoisoned(&class.fields).executor.replace(executor);
        drop(old);
        Ok(())
    }

    /// Original getHandler; failed initialization can leave the class field null.
    pub fn get_handler() -> io::Result<Option<Handler>> {
        let class = class();
        let _guard = class.monitor.enter();
        Self::ensure_instance_locked(class)?;
        Ok(lock_unpoisoned(&class.fields).handler.clone())
    }

    /// Original getExecutor, queried at the caller's actual argument-evaluation point.
    pub fn get_executor() -> io::Result<Option<HandlerExecutor>> {
        let class = class();
        let _guard = class.monitor.enter();
        Self::ensure_instance_locked(class)?;
        Ok(lock_unpoisoned(&class.fields).executor.clone())
    }

    /// Creates an isolated equivalent for owner conformance tests.
    #[doc(hidden)]
    pub fn start_isolated() -> io::Result<Self> {
        let thread = HandlerThread::start(THREAD_NAME, THREAD_PRIORITY_DEFAULT)?;
        let queue = thread.looper_queue().ok_or_else(|| io::Error::new(
            io::ErrorKind::Other, native_throwable_sdk::null_pointer_failure()))?;
        let handler = queue.create_handler(false, false);
        let executor = HandlerExecutor::new(&handler);
        Ok(Self {
            thread,
            isolated_handlers: Some((handler, executor)),
        })
    }

    /// Returns the already-created isolated conformance instance's Handler.
    #[doc(hidden)]
    pub fn isolated_handler(&self) -> Handler {
        self.isolated_handlers.as_ref().expect("isolated conformance instance").0.clone()
    }

    /// Returns the already-created isolated conformance instance's executor.
    #[doc(hidden)]
    pub fn isolated_executor(&self) -> HandlerExecutor {
        self.isolated_handlers.as_ref().expect("isolated conformance instance").1.clone()
    }

    /// Returns the one MessageQueue owned by this HandlerThread.
    pub fn queue(&self) -> Option<MessageQueue> {
        self.thread.looper_queue()
    }

    /// Returns the worker Linux TID, or `-1` after it exits.
    pub fn thread_id(&self) -> i32 {
        self.thread.thread_id()
    }

    /// Test/process teardown; product ownership lasts for the process lifetime.
    #[doc(hidden)]
    pub fn shutdown_isolated(self, safely: bool) -> std::thread::Result<()> {
        let _ = self.thread.quit(safely);
        let _ = self.thread.join()?;
        Ok(())
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use native_handler_runtime::{MessageOptions, TypedEventDispatcher};
    use std::sync::mpsc;
    use std::time::Duration;

    struct Sender(Mutex<mpsc::Sender<(u32, String)>>);

    impl TypedEventDispatcher<u32> for Sender {
        fn dispatch(&self, value: u32) {
            lock_unpoisoned(&self.0)
                .send((value, std::thread::current().name().unwrap().to_owned()))
                .unwrap();
        }
    }

    #[test]
    fn handler_and_executor_share_one_exactly_named_default_priority_thread() {
        let foreground = PermissionForegroundThread::start_isolated().unwrap();
        assert!(foreground.thread_id() > 0);
        let (sender, receiver) = mpsc::channel();
        let typed = foreground
            .isolated_handler()
            .typed(Arc::new(Sender(Mutex::new(sender.clone()))));
        typed.send(1, MessageOptions::default()).unwrap();
        foreground
            .isolated_executor()
            .execute(move || {
                sender
                    .send((2, std::thread::current().name().unwrap().to_owned()))
                    .unwrap()
            })
            .unwrap();
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            (1, THREAD_NAME.to_owned())
        );
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(1)).unwrap(),
            (2, THREAD_NAME.to_owned())
        );
        foreground.shutdown_isolated(true).unwrap();
    }
}
