// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryExternalStatsWorker's original single ScheduledExecutor and ThreadFactory.
//! Direct Rust calls reach the same Runtime objects folded into the original CoreOj product.
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_handler_runtime::CallbackFailure;
use native_core_oj::native_thread_client::{Thread, RustRun, UncaughtFailure};
use native_core_oj::native_thread_pool_executor::{RustScheduledPool, RustThreadFactory,
    RustCallable, ScheduledOutcome, FutureTask, Completion, Value};
use std::{ffi::c_void, sync::{Arc, Weak, Mutex}};
use super::{Inner, battery_state::{WorkerEvent, WorkerDispatcher}};

#[derive(Clone)]
pub(in crate::native_battery_stats_device_idle) enum WorkerFuture {
    Scheduled(FutureTask),
    Failed(native_framework::FailedFuture),
}
impl WorkerFuture {
    pub(in crate::native_battery_stats_device_idle) fn cancel(&self) -> Result<bool, CallbackFailure> {
        match self {
            Self::Scheduled(future) => future.cancel_without_interrupt()
                .map_err(|failure| unsafe { CallbackFailure::from_uncaught(failure) }),
            Self::Failed(future) => Ok(future.cancel_without_interrupt()),
        }
    }
    pub(in crate::native_battery_stats_device_idle) fn shutdown_failure() -> Self {
        let message: Vec<_> = "worker shutdown".to_utf16_vec();
        let original = native_framework::native_throwable_sdk::illegal_state_message(Some(&message));
        Self::Failed(native_framework::failed_future(
            original.into_future_completion()))
    }
}
pub(in crate::native_battery_stats_device_idle) struct WorkerExecutor(RustScheduledPool);
impl WorkerExecutor {
    pub(in crate::native_battery_stats_device_idle) fn new() -> Self {
        Self(RustScheduledPool::new(1, Arc::new(WorkerFactory))
            .expect("original single worker core size"))
    }
    pub(in crate::native_battery_stats_device_idle) fn is_shutdown(&self) -> bool { self.0.is_shutdown() }
    pub(in crate::native_battery_stats_device_idle) fn submit(&self, owner: &Arc<Inner>, event: WorkerEvent, delay_millis: i64)
        -> Result<WorkerFuture, CallbackFailure> {
        let body = Arc::new(Body { owner: Arc::downgrade(owner), event: Mutex::new(Some(event)) });
        // Outward queue/running lease roots the same owner. Inward Future binding stays weak.
        let source: Arc<dyn std::any::Any + Send + Sync> = owner.clone();
        unsafe { self.0.schedule(body, delay_millis.saturating_mul(1_000_000), source) }
            .map(WorkerFuture::Scheduled).map_err(|error| match error {
                ScheduledOutcome::Thrown(original) => unsafe { CallbackFailure::from_uncaught(original) },
                ScheduledOutcome::Rejected => CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported,
                    "ScheduledThreadPoolExecutor AbortPolicy Throwable is not paired")),
                ScheduledOutcome::Accepted => unreachable!("accepted Future already returned"),
            })
    }
    pub(in crate::native_battery_stats_device_idle) fn shutdown_now(&self) -> Result<(), CallbackFailure> {
        self.0.shutdown_now().map_err(|error| unsafe { CallbackFailure::from_uncaught(error) })
    }
}
struct Body { owner: Weak<Inner>, event: Mutex<Option<WorkerEvent>> }
impl RustCallable for Body {
    unsafe fn call(&self, _: *const c_void) -> Completion {
        let result = self.owner.upgrade().ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::BrokenPipe, "BatteryExternalStatsWorker escaped source retired")))
            .and_then(|owner| {
                let event = self.event.lock().unwrap().take().expect("original one-shot ScheduledFuture");
                WorkerDispatcher::dispatch(&owner, event)
            });
        match result { Ok(()) => Completion::normal(Value::null()),
            Err(original) => original.into_future_completion() }
    }
}
struct WorkerRun(Arc<dyn RustRun>);
impl RustRun for WorkerRun {
    unsafe fn run(&self, thread: *const c_void) -> UncaughtFailure {
        native_framework::native_binder_process::set_thread_work_source_uid(
            native_framework::native_process_uid::my_uid());
        self.0.run(thread)
    }
}
struct WorkerFactory;
impl RustThreadFactory for WorkerFactory {
    unsafe fn new_thread(&self, body: Arc<dyn RustRun>) -> Result<Thread, UncaughtFailure> {
        let name: Vec<_> = "batterystats-worker".to_utf16_vec();
        let result = native_core_oj::native_thread::create_named_rust(&name, 0,
            Arc::new(WorkerRun(body)));
        match Thread::from_construction(result) {
            Ok(thread) => { thread.set_unstarted_priority(5); Ok(thread) }
            Err(error) => Err(error.uncaught().unwrap_or_else(|| {
                struct NativeConstruction(native_core_oj::native_thread_client::ConstructionError);
                unsafe impl Send for NativeConstruction {}
                unsafe impl Sync for NativeConstruction {}
                impl std::fmt::Debug for NativeConstruction {
                    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        out.write_str("OriginalThreadConstructionFailure")
                    }
                }
                impl std::fmt::Display for NativeConstruction {
                    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        write!(out, "Original Thread construction failure: {}", self.0.code())
                    }
                }
                impl std::error::Error for NativeConstruction {}
                CallbackFailure::new(NativeConstruction(error)).into_future_completion().clone_failure()
            })),
        }
    }
}
