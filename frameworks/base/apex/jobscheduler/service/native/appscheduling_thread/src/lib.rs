/*
 * Copyright (C) 2026 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

//! Process-shared Native form of Android 14's `AppSchedulingModuleThread`.
//!
//! AppStandby, AlarmManager, DeviceIdle, and JobScheduler share this one ordinary
//! default-priority HandlerThread. Consumer Handlers are distinct identities on its one Looper;
//! the cached owner Handler and HandlerExecutor retain the Java singleton's identity and ordering.

#[cfg(target_os = "android")]
use native_framework::native_handler_runtime as native_handler_runtime_platform;

#[cfg(not(native_services_image))]
extern crate self as native_appscheduling_thread;

use native_handler_runtime::{
    Handler, HandlerExecutor, LooperError, MessageQueue, THREAD_PRIORITY_DEFAULT,
    TRACE_TAG_SYSTEM_SERVER,
};
use native_handler_runtime_platform::HandlerThread;
use std::io;
use std::sync::{Arc, Mutex, OnceLock};
use native_monitor_client::Monitor;

/// Android 14's fixed thread name.
pub const THREAD_NAME: &str = "appscheduling.default";
/// Android 14's slow-dispatch threshold.
pub const SLOW_DISPATCH_THRESHOLD_MILLIS: u64 = 10_000;
/// Android 14's slow-delivery threshold.
pub const SLOW_DELIVERY_THRESHOLD_MILLIS: u64 = 30_000;

#[derive(Default)]
struct Fields {
    instance: Option<Arc<AppSchedulingModuleThread>>,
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
/// Owner of system_server's one `appscheduling.default` thread and queue.
pub struct AppSchedulingModuleThread {
    thread: HandlerThread,
}

impl AppSchedulingModuleThread {
    /// Returns the lazily-created process singleton corresponding to Java `get()`.
    ///
    /// sInstance is assigned before start, not after all initialization succeeds. A later
    /// getter returns that original instance after failed start; it neither retries nor
    /// rethrows a privately cached construction error.
    pub fn get() -> io::Result<Arc<Self>> {
        let class = class();
        let _guard = class.monitor.enter();
        Self::ensure_thread_locked(class)?;
        Ok(class.fields.lock().expect("AppScheduling fields").instance.clone()
            .expect("ensureThreadLocked assigned sInstance"))
    }

    /// Explicit process-shared spelling used by Native system_server composition.
    pub fn process_shared() -> io::Result<Arc<Self>> {
        Self::get()
    }

    /// Returns the lazily-created singleton owner Handler, matching Java `getHandler()`.
    pub fn get_handler() -> io::Result<Option<Handler>> {
        let class = class();
        let _guard = class.monitor.enter();
        Self::ensure_thread_locked(class)?;
        Ok(class.fields.lock().expect("AppScheduling fields").handler.clone())
    }

    /// Returns the lazily-created singleton HandlerExecutor, matching Java `getExecutor()`.
    pub fn get_executor() -> io::Result<Option<HandlerExecutor>> {
        let class = class();
        let _guard = class.monitor.enter();
        Self::ensure_thread_locked(class)?;
        Ok(class.fields.lock().expect("AppScheduling fields").executor.clone())
    }

    fn ensure_thread_locked(class: &Class) -> io::Result<()> {
        if class.fields.lock().expect("AppScheduling fields").instance.is_some() { return Ok(()); }
        let instance = Arc::new(Self {
            thread: HandlerThread::construct(THREAD_NAME, THREAD_PRIORITY_DEFAULT)?,
        });
        let old = class.fields.lock().expect("AppScheduling fields").instance.replace(instance.clone());
        drop(old);
        instance.thread.start_constructed()?;
        let queue = instance.queue().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
            native_throwable_sdk::null_pointer_failure()))?;
        queue.set_trace_tag(TRACE_TAG_SYSTEM_SERVER);
        queue.set_slow_log_thresholds(
            SLOW_DISPATCH_THRESHOLD_MILLIS,
            SLOW_DELIVERY_THRESHOLD_MILLIS,
        );
        let handler = instance.new_handler()?; // Original second getLooper(), not cached queue.
        let old = class.fields.lock().expect("AppScheduling fields").handler.replace(handler.clone());
        drop(old);
        let executor = HandlerExecutor::new(&handler);
        let old = class.fields.lock().expect("AppScheduling fields").executor.replace(executor);
        drop(old);
        Ok(())
    }

    /// Creates a synchronous, non-shared consumer Handler on this owner's existing Looper.
    ///
    /// This corresponds only to `new Handler(AppSchedulingModuleThread.get().getLooper())`; it
    /// never creates a queue, thread, or executor.
    pub fn new_handler(&self) -> io::Result<Handler> {
        self.queue().map(|queue| queue.create_handler(false, false))
            .ok_or_else(|| io::Error::new(io::ErrorKind::Other,
                native_throwable_sdk::null_pointer_failure()))
    }

    /// Returns a handle to the one process-shared MessageQueue.
    pub fn queue(&self) -> Option<MessageQueue> {
        self.thread.looper_queue()
    }

    /// Returns the fixed Android thread name.
    pub fn name(&self) -> &str {
        self.thread.name()
    }

    /// Returns the configured Android nice priority.
    pub fn priority(&self) -> i32 {
        self.thread.priority()
    }

    /// Returns the live Linux TID, or -1 after the Looper exits.
    pub fn thread_id(&self) -> i32 {
        self.thread.thread_id()
    }

    /// Retains inherited `HandlerThread.quit()` semantics for exceptional owner shutdown.
    pub fn quit(&self) -> Result<bool, LooperError> {
        self.thread.quit(false)
    }

    /// Retains inherited `HandlerThread.quitSafely()` semantics for exceptional owner shutdown.
    pub fn quit_safely(&self) -> Result<bool, LooperError> {
        self.thread.quit(true)
    }
}
