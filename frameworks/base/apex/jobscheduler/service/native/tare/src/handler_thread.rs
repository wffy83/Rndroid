// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TareHandlerThread class. One ordinary HandlerThread, NOT ServiceThread,
//! with separate static instance/Handler/Executor fields and the original class monitor.
use native_handler_runtime::{Handler, HandlerExecutor, HandlerThread, MessageQueue,
    THREAD_PRIORITY_DEFAULT, TRACE_TAG_SYSTEM_SERVER};
use native_monitor_client::Monitor;
use std::{io, sync::{Arc, Mutex, OnceLock}};

#[derive(Default)]
struct Fields {
    instance: Option<Arc<TareHandlerThread>>,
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

/// Failure at one of the two original nullable getLooper dereferences. Kept separate
/// from Thread's retained construction/start error, not rewritten as spawn failure.
#[derive(Debug)]
pub struct NullLooper(pub &'static str);
impl std::fmt::Display for NullLooper {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "NullPointerException: {}", self.0)
    }
}
impl std::error::Error for NullLooper {}

/// Original TARE singleton; the shared Runtime owns its Thread and Looper machinery.
pub struct TareHandlerThread {
    thread: HandlerThread,
}
impl TareHandlerThread {
    // The class monitor, not this short Rust field lock, spans creation/start/getLooper.
    // Thread construction can call back into runtime/user hooks; no non-reentrant Rust
    // lock is held across it. Failed start leaves sInstance assigned, as in AOSP.
    fn ensure_thread_locked(class: &Class) -> io::Result<()> {
        if class.fields.lock().expect("TARE fields").instance.is_some() { return Ok(()); }
        let instance = Arc::new(Self {
            thread: HandlerThread::construct("tare", THREAD_PRIORITY_DEFAULT)?,
        });
        let old = class.fields.lock().expect("TARE fields").instance.replace(instance.clone());
        drop(old);
        instance.thread.start_constructed()?;
        let looper = instance.looper().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
            NullLooper("TareHandlerThread.getLooper().setTraceTag")))?;
        looper.set_trace_tag(TRACE_TAG_SYSTEM_SERVER);
        // AOSP calls getLooper again here; do not reuse a queue from a now-dead thread.
        let handler = instance.looper().ok_or_else(|| io::Error::new(io::ErrorKind::Other,
            NullLooper("new Handler(TareHandlerThread.getLooper())")))?
            .create_handler(false, false);
        let old = class.fields.lock().expect("TARE fields").handler.replace(handler.clone());
        drop(old);
        let executor = HandlerExecutor::new(&handler);
        let old = class.fields.lock().expect("TARE fields").executor.replace(executor);
        drop(old);
        Ok(())
    }

    /// Initializes under the class monitor, then returns the original static instance.
    pub fn get() -> io::Result<Arc<Self>> {
        let class = class();
        {
            let _guard = class.monitor.enter();
            Self::ensure_thread_locked(class)?;
        }
        // Original get()/getHandler() read their static field after leaving the monitor.
        Ok(class.fields.lock().expect("TARE fields").instance.clone()
            .expect("ensureThreadLocked assigned sInstance"))
    }
    /// Returns the original static Handler, including null after partial initialization.
    pub fn get_handler() -> io::Result<Option<Handler>> {
        let class = class();
        {
            let _guard = class.monitor.enter();
            Self::ensure_thread_locked(class)?;
        }
        Ok(class.fields.lock().expect("TARE fields").handler.clone())
    }
    /// Returns the original static Executor while still holding the class monitor.
    pub fn get_executor() -> io::Result<Option<HandlerExecutor>> {
        let class = class();
        let _guard = class.monitor.enter();
        Self::ensure_thread_locked(class)?;
        Ok(class.fields.lock().expect("TARE fields").executor.clone())
    }
    /// Inherited getLooper, including its alive check, interruptible wait and nullable result.
    pub fn looper(&self) -> Option<MessageQueue> { self.thread.looper_queue() }
}
