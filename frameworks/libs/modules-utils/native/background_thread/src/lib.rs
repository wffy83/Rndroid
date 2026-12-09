// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original modules-utils BackgroundThread, resident once in framework-connectivity.
//! Its jarjar class name, three static fields and partial initialization are not android.bg.

use native_handler_runtime::{callback_failure_from_io, CallbackFailure, Handler,
    HandlerExecutor, HandlerThread, THREAD_PRIORITY_BACKGROUND};
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex, MutexGuard};

const THREAD_NAME: &str = "android.net.connectivity.com.android.modules.utils.BackgroundThread";

struct Fields {
    instance: Option<Arc<HandlerThread>>,
    handler: Option<Handler>,
    executor: Option<HandlerExecutor>,
}

struct Shared {
    lock: Monitor,
    fields: Mutex<Fields>,
}

static SHARED: Lazy<Shared> = Lazy::new(|| Shared {
    lock: Monitor::new(),
    fields: Mutex::new(Fields { instance: None, handler: None, executor: None }),
});

fn fields() -> MutexGuard<'static, Fields> {
    SHARED.fields.lock().unwrap_or_else(|error| error.into_inner())
}

// The caller holds the original sLock throughout. The Rust field guard never spans a Framework
// API call: it only supplies safe storage, not another lock in the original owner call graph.
fn ensure_thread_locked() -> Result<(), CallbackFailure> {
    if fields().instance.is_some() { return Ok(()); }
    let thread = Arc::new(HandlerThread::construct(THREAD_NAME, THREAD_PRIORITY_BACKGROUND)
        .map_err(callback_failure_from_io)?);
    fields().instance = Some(thread.clone());
    // Assignment precedes start. A start/getLooper/Handler failure deliberately leaves sInstance
    // assigned, so a later getter does not silently restart or repair the original partial state.
    thread.start_constructed().map_err(callback_failure_from_io)?;
    let queue = thread.looper_queue();
    let handler = Handler::new_on_queue(queue.as_ref())?;
    fields().handler = Some(handler.clone());
    fields().executor = Some(HandlerExecutor::new(&handler));
    Ok(())
}

/// Original modules-utils static getters on the one process-lifetime singleton.
pub struct BackgroundThread;

impl BackgroundThread {
    /// Original getHandler, including null after an earlier partially failed initialization.
    pub fn handler() -> Result<Option<Handler>, CallbackFailure> {
        let _guard = SHARED.lock.enter();
        ensure_thread_locked()?;
        Ok(fields().handler.clone())
    }

    /// Original getExecutor, retaining the same Handler identity and nullable partial state.
    pub fn executor() -> Result<Option<HandlerExecutor>, CallbackFailure> {
        let _guard = SHARED.lock.enter();
        ensure_thread_locked()?;
        Ok(fields().executor.clone())
    }
}
