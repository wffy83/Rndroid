// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SettingsLib ThreadUtils' original lazily initialized background executor reference.
//!
//! Queue, workers, task execution and FutureTask completion remain in their existing shared
//! Runtime owners. This class never shuts down its executor or waits for an ignored Future.

use native_runtime_shutdown_client::ProcessorQueryError;
use native_monitor_client::Monitor;
use native_thread_pool_executor_client::{
    ExecuteError, FixedThreadPool, FutureTask, InvalidCoreSize, Runnable,
};
use std::sync::Mutex;
use once_cell::sync::Lazy;

// Original ThreadUtils.sThreadExecutor, guarded by getThreadExecutor's class monitor. Pool
// construction does not start a worker; submission occurs only after this guard is released.
struct ExecutorReference {
    monitor: Monitor,
    executor: Mutex<Option<FixedThreadPool>>,
}
static THREAD_EXECUTOR: Lazy<ExecutorReference> = Lazy::new(|| ExecutorReference {
    monitor: Monitor::new(),
    executor: Mutex::new(None),
});

/// Failure before postOnBackgroundThread returns its Future. Task-body failures instead belong
/// to the shared FutureTask and must not be propagated through this synchronous return value.
#[derive(Debug)]
pub enum SubmitError {
    /// The original Runtime processor-count producer failed; no CPU count is invented.
    ProcessorCount(ProcessorQueryError),
    /// Executors rejected the actual count before sThreadExecutor was assigned.
    PoolConstruction(InvalidCoreSize),
    /// AbstractExecutorService.execute failed after constructing the original FutureTask.
    Execute(ExecuteError),
}

impl std::fmt::Display for SubmitError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ProcessorCount(error) => std::fmt::Display::fmt(error, formatter),
            Self::PoolConstruction(_) => {
                formatter.write_str("Executors.newFixedThreadPool rejected the processor count")
            }
            Self::Execute(error) => std::fmt::Display::fmt(error, formatter),
        }
    }
}

impl std::error::Error for SubmitError {}

impl SubmitError {
    /// The execute boundary may own a real Thread/TPE exception; do not rebox or stringify it.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::Execute(error) => match error.into_uncaught() {
                Some(original) => unsafe {
                    native_handler_runtime::CallbackFailure::from_uncaught(original)
                },
                None => native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "NativeBoundary: original executor rejection Throwable producer unavailable")),
            },
            Self::ProcessorCount(error) => native_handler_runtime::CallbackFailure::new(
                ConstructionBoundary::ProcessorCount(error)),
            Self::PoolConstruction(error) => native_handler_runtime::CallbackFailure::new(
                ConstructionBoundary::PoolConstruction(error)),
        }
    }
}

#[derive(Debug)]
enum ConstructionBoundary {
    ProcessorCount(ProcessorQueryError),
    PoolConstruction(InvalidCoreSize),
}
impl std::fmt::Display for ConstructionBoundary {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ProcessorCount(error) => write!(out, "NativeBoundary: {error}"),
            Self::PoolConstruction(_) => out.write_str(
                "NativeBoundary: Executors pool-construction Throwable producer unavailable"),
        }
    }
}
impl std::error::Error for ConstructionBoundary {}

/// Returns the same original executor on subsequent calls. A failed construction leaves the
/// class field null, so a subsequent call retries rather than caching the failure.
///
/// # Safety
/// Current Android Thread/group construction and applicable RuntimeInit setup are complete.
unsafe fn get_thread_executor() -> Result<FixedThreadPool, SubmitError> {
    let _monitor = THREAD_EXECUTOR.monitor.enter();
    let existing = THREAD_EXECUTOR.executor.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    if let Some(existing) = existing {
        return Ok(existing);
    }
    let processors = native_runtime_shutdown_client::available_processors()
        .map_err(SubmitError::ProcessorCount)?;
    let created = FixedThreadPool::new(processors).map_err(SubmitError::PoolConstruction)?;
    let previous = THREAD_EXECUTOR.executor.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner).replace(created.clone());
    // Preserve class-monitor reentry but never release an owner reference under a Rust guard.
    drop(previous);
    Ok(created)
}

/// Original postOnBackgroundThread(Runnable): evaluate getThreadExecutor, then submit and
/// return that same Future. Dropping the returned reference does not cancel the accepted task.
///
/// # Safety
/// Transfers the runnable reference on every path. Its callbacks obey the shared Runtime's
/// thread-safe, non-unwinding contract and remain loaded while any retained task exists.
/// Current Android Thread/group construction and applicable RuntimeInit setup are complete.
pub unsafe fn post_on_background_thread(runnable: Runnable) -> Result<FutureTask, SubmitError> {
    let executor = match get_thread_executor() {
        Ok(executor) => executor,
        Err(error) => {
            // The lambda was evaluated before the static method call. Construction failure
            // never submitted it; release its captured Context without holding the class lock.
            (runnable.release)(runnable.context);
            return Err(error);
        }
    };
    executor.submit(runnable).map_err(SubmitError::Execute)
}
