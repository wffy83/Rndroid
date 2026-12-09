// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ThreadPoolExecutor.shutdownNow and drainQueue. No implicit Future.cancel.
#[cfg(native_framework_libcore)]
use crate::native_thread_pool_executor_abi;
use super::{Pool, Task, STOP, COUNT_MASK, allocation_failure};
use native_thread_pool_executor_abi::ShutdownOutcome;
use native_thread_client::{Failure, UncaughtFailure};
use super::DrainError;
use std::{ffi::c_void, sync::{Arc, atomic::Ordering}};

/// Original shutdownNow failure from the worker interruptor or the pool.
pub enum ShutdownNowError {
    /// The queue allocation or pool termination failed.
    Thrown(UncaughtFailure),
    /// A worker's registered interrupt blocker failed.
    Blocker(Failure),
}

#[cfg(native_framework_libcore)]
impl ShutdownNowError {
    /// Transfers the original pool or blocker failure into its owned representation.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        let failure = match self {
            Self::Thrown(error) => error,
            Self::Blocker(error) => native_thread_pool_executor_abi::interruption_failure(error),
        };
        unsafe { native_handler_runtime::CallbackFailure::from_uncaught(failure) }
    }
}

fn drain_error(error: DrainError) -> ShutdownNowError {
    match error {
        DrainError::Allocation(error) => ShutdownNowError::Thrown(unsafe { allocation_failure(&error) }),
        DrainError::MaximumLockCountExceeded => unreachable!("private queue holds"),
    }
}

/// # Safety
/// A live fixed-pool reference and attached current Thread. Transfers the original task list
/// on success or original interrupt/allocation error on failure. Caller releases either.
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_shutdown_now(pool: *const c_void) -> ShutdownOutcome {
    match (*pool.cast::<Pool>()).shutdown_now() {
        Ok(tasks) => ShutdownOutcome::Stopped(Box::into_raw(Box::new(tasks)).cast()),
        Err(ShutdownNowError::Thrown(error)) => ShutdownOutcome::Thrown(error),
        Err(ShutdownNowError::Blocker(error)) => ShutdownOutcome::BlockerFailure(error),
    }
}

impl Pool {
    pub(super) fn shutdown_now(&self) -> Result<Vec<Arc<Task>>, ShutdownNowError> {
        let mut tasks = Vec::new();
        let mut snapshot = Vec::new();
        // Keep task reference destruction outside mainLock, including partially drained failures.
        let failure = {
            let _main = self.main_lock.lock().expect("private pool holds");
            (|| {
                loop {
                    let c = self.ctl.load(Ordering::SeqCst);
                    if c >= STOP || self.ctl.compare_exchange(c, STOP | (c & COUNT_MASK),
                        Ordering::SeqCst, Ordering::SeqCst).is_ok() { break; }
                }
                let count = self.state.lock().unwrap().workers.len();
                for index in 0..count {
                    let worker = self.state.lock().unwrap().workers[index].clone();
                    if worker.sync.state() >= 0 {
                        let thread = worker.thread.lock().unwrap().as_ref().unwrap().clone();
                        if !thread.is_interrupted() {
                            let error = thread.interrupt();
                            // Android has no SecurityManager checkAccess. Any actual blocker
                            // failure propagates unchanged and skips drain/tryTerminate.
                            if !error.payload.is_null() { return Some(ShutdownNowError::Blocker(error)); }
                        }
                    }
                }
                if let Err(error) = self.queue.drain_to(&mut tasks) { return Some(drain_error(error)); }
                if self.queue.size() != 0 {
                    snapshot = match self.queue.to_array() {
                        Ok(values) => values, Err(error) => return Some(drain_error(error)),
                    };
                    for task in &snapshot {
                        if self.queue.remove_same_reference(task).expect("private queue holds") {
                            // Original remove precedes ArrayList.add, including add failure.
                            if let Err(error) = tasks.try_reserve(1) {
                                return Some(ShutdownNowError::Thrown(unsafe { allocation_failure(&error) }));
                            }
                            tasks.push(task.clone());
                        }
                    }
                }
                None
            })()
        };
        if let Some(failure) = failure { return Err(failure); }
        self.try_terminate().map_err(ShutdownNowError::Thrown)?;
        Ok(tasks)
    }
}

/// # Safety
/// Borrows a live returned task list.
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_stopped_tasks_len(tasks: *const c_void) -> usize {
    (*tasks.cast::<Vec<Arc<Task>>>()).len()
}
/// # Safety
/// Live task list and in-bounds index. Transfers another reference to the same original task.
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_stopped_tasks_get(tasks: *const c_void, index: usize)
    -> native_thread_pool_executor_abi::OwnedTask {
    Task::into_sdk((&*tasks.cast::<Vec<Arc<Task>>>())[index].clone())
}
/// # Safety
/// Consumes one task-list reference, with no outstanding borrowed operation.
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_stopped_tasks_release(tasks: *const c_void) {
    drop(Box::from_raw(tasks.cast_mut().cast::<Vec<Arc<Task>>>()));
}
