// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Unique SystemServerInitThreadPool, using the original shared executor and Thread factory.
//! Original startup tasks and their real shared FutureTask shutdown state.
#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_system_server_init_thread_pool;
#[cfg(not(native_services_image))]
extern crate native_stack_traces_dump_helper;
#[cfg(not(native_services_image))]
extern crate native_timings_trace_and_slog;
#[cfg(not(native_services_image))]
extern crate native_watchdog;

#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(target_os = "android")]
use native_framework::native_runtime_shutdown as runtime_shutdown;
#[cfg(not(target_os = "android"))]
use native_runtime_shutdown as runtime_shutdown;

use native_utf16::EncodeUtf16 as _;
#[cfg(target_os = "android")]
use native_framework::{native_handler_runtime::THREAD_PRIORITY_FOREGROUND,
    native_concurrent_utils as concurrent_utils};
#[cfg(not(target_os = "android"))]
use native_handler_runtime::THREAD_PRIORITY_FOREGROUND;
use native_monitor_client::Monitor;
use native_thread_client::UncaughtFailure;
#[cfg(target_os = "android")]
use native_framework::native_thread_pool_executor::{FutureTask, RustThreadPool, ShutdownNowError};
#[cfg(not(target_os = "android"))]
use native_thread_pool_executor_client::{FixedThreadPool, FutureTask, ShutdownOutcome};
#[cfg(not(target_os = "android"))]
use native_concurrent_utils_client as concurrent_utils;
#[path = "init_pool.rs"] mod runnable;
#[cfg(target_os = "android")]
pub use runnable::owned_user_callable;
#[cfg(not(target_os = "android"))]
use runnable::owned_user_runnable;
use native_future_task_abi::{Completion, Value};
use once_cell::sync::Lazy;
use std::sync::{Arc, Mutex, MutexGuard};
mod init_pool_failure;
mod init_pool_task_error;
#[cfg(target_os = "android")]
mod init_pool_android;
#[cfg(target_os = "android")]
use init_pool_android as android;
#[cfg(target_os = "android")]
use native_framework::native_log_output as output;
#[cfg(target_os = "android")]
use crate::native_timings_trace_and_slog::TimingsTraceAndSlog;
pub use init_pool_task_error::SystemServerInitTaskError;
pub type SystemServerInitThreadPoolError = SystemServerInitTaskError;
type InitTaskBody = Box<dyn FnOnce() -> Result<(), SystemServerInitTaskError> + Send + 'static>;
static SYSTEM_SERVER_INIT_POOL: Mutex<Option<Arc<SystemServerInitThreadPool>>> = Mutex::new(None);
static INIT_POOL_LOCK: Lazy<Monitor> = Lazy::new(Monitor::new);
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
#[derive(Default)]
struct PendingState { descriptions: Vec<String>, shut_down: bool }
struct Pending { monitor: Monitor, state: Mutex<PendingState> }
struct InitTask {
    pending: Arc<Pending>, description: String, body: Option<InitTaskBody>,
    #[cfg(target_os = "android")]
    debuggable: bool,
}
pub struct SystemServerInitFuture { future: FutureTask }
impl SystemServerInitFuture {
    /// Original get and ConcurrentUtils exception wrapping, without a private result cache.
    pub fn wait(&self, description: &str) -> Result<(), SystemServerInitThreadPoolError> {
        let description: Vec<u16> = description.to_utf16_vec();
        concurrent_utils::wait_for_future_no_interrupt(&self.future, Some(&description))
            .map(drop).map_err(|error| init_pool_failure::reported(error.into_uncaught()))
    }
}
pub struct SystemServerInitThreadPool {
    #[cfg(target_os = "android")]
    service: RustThreadPool,
    #[cfg(not(target_os = "android"))]
    service: FixedThreadPool,
    pending: Arc<Pending>,
    #[cfg(target_os = "android")]
    debuggable: bool,
}
impl SystemServerInitThreadPool {
    pub fn start() -> Result<Arc<Self>, SystemServerInitThreadPoolError> {
        #[cfg(target_os = "android")]
        let debuggable = native_framework::native_build_time::is_debuggable()
            .map_err(|error| android::original(
                native_framework::native_handler_runtime::CallbackFailure::new(error)))?;
        let _global = INIT_POOL_LOCK.enter();
        if lock(&SYSTEM_SERVER_INIT_POOL).is_some() {
            return Err(init_pool_failure::illegal_state("SystemServerInitThreadPool already started"));
        }
        // Original instance field initialization precedes the constructor body.
        let pending = Arc::new(Pending {
            monitor: Monitor::new(), state: Mutex::new(PendingState::default()),
        });
        let size = runtime_shutdown::available_processors()
            .map_err(|error| SystemServerInitThreadPoolError::from(error.to_string()))?;
        // Original signed count/log/constructor order; validation belongs to TPE.
        #[cfg(target_os = "android")]
        output::info_record(output::SYSTEM, android::TAG, &format!("Creating instance with {size} threads"));
        #[cfg(not(target_os = "android"))]
        log::info!("Creating instance with {size} threads");
        let name: Vec<u16> = "system-server-init-thread".to_utf16_vec();
        // SystemServer enters through ZygoteInit and prepares its main Thread before start.
        #[cfg(target_os = "android")]
        let service = concurrent_utils::new_fixed_thread_pool(size, &name, THREAD_PRIORITY_FOREGROUND)
            .map_err(|error| SystemServerInitTaskError::from_callback_failure(error.to_string(), error))?;
        #[cfg(not(target_os = "android"))]
        let service = unsafe { concurrent_utils::new_fixed_thread_pool(
            size, &name, THREAD_PRIORITY_FOREGROUND) }
            .map_err(|error| match error.into_original() {
                Some(original) => SystemServerInitTaskError::from_callback_failure(original.to_string(), original),
                None => SystemServerInitThreadPoolError::from(
                    "Original constructor exception unavailable in this build profile".to_owned()),
            })?;
        let pool = Arc::new(Self { service, pending,
            #[cfg(target_os = "android")] debuggable });
        *lock(&SYSTEM_SERVER_INIT_POOL) = Some(pool.clone());
        Ok(pool)
    }
    pub fn submit<F>(description: impl Into<String>, task: F)
        -> Result<SystemServerInitFuture, SystemServerInitThreadPoolError>
    where F: FnOnce() -> Result<(), SystemServerInitTaskError> + Send + 'static {
        let pool = {
            let _global = INIT_POOL_LOCK.enter();
            let instance = lock(&SYSTEM_SERVER_INIT_POOL).as_ref().cloned();
            instance.ok_or_else(|| {
                init_pool_failure::illegal_state(
                    "Cannot get SystemServerInitThreadPool - it has been shut down")
            })?
        };
        let description = description.into();
        {
            let _pending = pool.pending.monitor.enter();
            let shut_down = lock(&pool.pending.state).shut_down;
            if shut_down {
                return Err(init_pool_failure::illegal_state("SystemServerInitThreadPool already shut down"));
            }
            lock(&pool.pending.state).descriptions.push(description.clone());
        }
        // Release mPendingTasks before submission. Rejection must not remove its entry.
        let body = InitTask { pending: pool.pending.clone(), description,
            #[cfg(target_os = "android")] debuggable: pool.debuggable,
            body: Some(Box::new(task)) };
        #[cfg(target_os = "android")]
        let future = pool.service.submit_callable(owned_user_callable(Box::new(move || run_init_task(body))))
            .map_err(|error| SystemServerInitTaskError::from_callback_failure(error.to_string(), error))?;
        #[cfg(not(target_os = "android"))]
        let future = unsafe { pool.service.submit(owned_user_runnable(Box::new(move || run_init_task(body)))) }
            .map_err(|error| {
            let message = error.to_string();
            match error.into_uncaught() {
                Some(source) => init_pool_failure::retained(message, source),
                None => message.into(), // Original AbortPolicy exception/text remains TPE debt.
            }
        })?;
        Ok(SystemServerInitFuture { future })
    }
    pub fn shutdown() -> Result<(), SystemServerInitThreadPoolError> {
        #[cfg(target_os = "android")]
        output::debug_record(output::SYSTEM, android::TAG, "Shutdown requested");
        let _global = INIT_POOL_LOCK.enter();
        #[cfg(target_os = "android")]
        let trace = TimingsTraceAndSlog::new().map_err(android::original)?;
        #[cfg(target_os = "android")]
        trace.trace_begin("WaitInitThreadPoolShutdown").map_err(android::original)?;
        let pool = lock(&SYSTEM_SERVER_INIT_POOL).as_ref().cloned();
        let pool = match pool {
            Some(pool) => pool,
            None => {
                #[cfg(target_os = "android")]
                {
                    trace.trace_end().map_err(android::original)?;
                    return android::already_shutdown().map_err(android::original);
                }
                #[cfg(not(target_os = "android"))]
                return Err("Host profile lacks original repeated-shutdown Slog.wtf".to_owned().into());
            }
        };
        {
            let _pending = pool.pending.monitor.enter();
            lock(&pool.pending.state).shut_down = true;
        }
        #[cfg(target_os = "android")]
        pool.service.shutdown().map_err(|error| SystemServerInitTaskError::from_callback_failure(
            "SystemServerInitThreadPool shutdown failed".to_owned(), error))?;
        #[cfg(not(target_os = "android"))]
        pool.service.shutdown().map_err(|error| init_pool_failure::retained(
            "SystemServerInitThreadPool shutdown failed".to_owned(), error.into_uncaught()))?;
        let terminated = match pool.service.await_termination(20_000_000_000) {
            Ok(terminated) => terminated,
            Err(error) => {
                #[cfg(target_os = "android")]
                let (interrupted, caught) = (
                    native_framework::native_throwable_sdk::borrowed_readout(&error)
                        .is_some_and(init_pool_failure::is_interrupted),
                    error,
                );
                #[cfg(not(target_os = "android"))]
                let (interrupted, caught) = {
                    let source = error.into_uncaught();
                    (init_pool_failure::is_interrupted(source.readout),
                        unsafe { native_handler_runtime::CallbackFailure::from_uncaught(source) })
                };
                if !interrupted {
                    return Err(SystemServerInitTaskError::from_callback_failure(
                        "SystemServerInitThreadPool awaitTermination failed".to_owned(), caught));
                }
                // Retain the actual caught exception until all fallible diagnostics return.
                let _caught = caught;
                let reset = native_thread_client::Thread::current().interrupt();
                if !reset.payload.is_null() {
                    return Err(init_pool_failure::retained("self-interrupt failed".to_owned(), UncaughtFailure {
                        error: reset, thread_death: false, print_stack: None,
                        readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
                    }));
                }
                #[cfg(target_os = "android")]
                {
                    android::dump_stack_traces().map_err(android::original)?;
                    trace.trace_end().map_err(android::original)?;
                }
                #[cfg(not(target_os = "android"))]
                log::error!("Host profile lacks original interrupted stack dump");
                return Err(init_pool_failure::illegal_state("SystemServerInitThreadPool init interrupted"));
            }
        };
        if !terminated {
            #[cfg(target_os = "android")]
            android::dump_stack_traces().map_err(android::original)?;
            #[cfg(not(target_os = "android"))]
            log::error!("Host profile lacks original timeout stack dump");
        }
        let thrown = |source| init_pool_failure::retained(
            "SystemServerInitThreadPool shutdownNow failed".to_owned(), source);
        let blocker = |error| init_pool_failure::retained(
            "SystemServerInitThreadPool shutdownNow blocker failed".to_owned(), UncaughtFailure {
                error, thread_death: false, print_stack: None,
                readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
            });
        #[cfg(target_os = "android")]
        let unstarted = pool.service.shutdown_now().map_err(|error| match error {
            ShutdownNowError::Thrown(source) => thrown(source),
            ShutdownNowError::Blocker(error) => blocker(error),
        })?;
        #[cfg(not(target_os = "android"))]
        let unstarted = pool.service.shutdown_now().map_err(|error| match error.into_outcome() {
            ShutdownOutcome::Thrown(source) => thrown(source),
            ShutdownOutcome::BlockerFailure(error) => blocker(error),
            ShutdownOutcome::Stopped(_) | ShutdownOutcome::Completed => unreachable!("error outcome"),
        })?;
        if !terminated {
            let pending = {
                let _pending = pool.pending.monitor.enter();
                let descriptions = lock(&pool.pending.state).descriptions.clone();
                descriptions
            };
            #[cfg(target_os = "android")]
            trace.trace_end().map_err(android::original)?;
            // Android 14 FutureTask deliberately omits Callable.toString here.
            // This original private list contains the actual newTaskFor Futures;
            // shutdownNow does not run or silently cancel those unstarted tasks.
            let tasks = unstarted.object_to_string().map_err(|error|
                SystemServerInitTaskError::from_callback_failure(error.to_string(), error))?;
            return Err(init_pool_failure::illegal_state(&format!(
                "Cannot shutdown. Unstarted tasks {} Unfinished tasks [{}]",
                String::from_utf16_lossy(&tasks), pending.join(", "))));
        }
        *lock(&SYSTEM_SERVER_INIT_POOL) = None;
        #[cfg(target_os = "android")]
        {
            output::debug_record(output::SYSTEM, android::TAG, "Shutdown successful");
            trace.trace_end().map_err(android::original)?;
        }
        #[cfg(not(target_os = "android"))]
        log::debug!("Shutdown successful");
        Ok(())
    }
}
fn run_init_task(mut task: InitTask) -> Completion {
    match run_init_task_body(&mut task) {
        Ok(()) => Completion::normal(Value::null()),
        Err(error) => init_pool_failure::completion(error),
    }
}
fn run_init_task_body(task: &mut InitTask) -> Result<(), SystemServerInitTaskError> {
    #[cfg(target_os = "android")]
    let trace = TimingsTraceAndSlog::new_async().map_err(android::original)?;
    #[cfg(target_os = "android")]
    {
        trace.trace_begin(&format!("InitThreadPoolExec:{}", task.description)).map_err(android::original)?;
        if task.debuggable {
            output::debug_record(output::SYSTEM, android::TAG, &format!("Started executing {}", task.description));
        }
    }
    // Native panics are contained once by the existing Runnable ABI boundary.
    let result = task.body.take().expect("single init task")();
    if let Err(error) = result {
        #[cfg(target_os = "android")]
        if android::log_runtime_failure(&task.description, &error).map_err(android::original)? {
            trace.trace_end().map_err(android::original)?;
        }
        return Err(error);
    }
    {
        let _pending = task.pending.monitor.enter();
        let mut state = lock(&task.pending.state);
        if let Some(index) = state.descriptions.iter().position(|item| item == &task.description) {
            state.descriptions.remove(index);
        }
    }
    #[cfg(target_os = "android")]
    {
        if task.debuggable {
            output::debug_record(output::SYSTEM, android::TAG, &format!("Finished executing {}", task.description));
        }
        trace.trace_end().map_err(android::original)?;
    }
    Ok(())
}
