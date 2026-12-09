// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original fixed-core ThreadPoolExecutor boundaries; task code stays with its producer.
#![allow(missing_docs)]
use std::ffi::c_void;
pub use native_thread_client::{Run, ThreadTarget, UncaughtFailure};
/// Same canonical original Object descriptor used by the producer's Runnable.
pub use native_handler_runtime::runnable_abi::Object;
#[repr(C)]
pub enum Outcome { Accepted, Thrown(UncaughtFailure), Rejected }
#[repr(C)]
pub enum SubmitOutcome { Submitted(native_future_task_abi::OwnedFuture), Failed(Outcome) }
#[repr(C)]
pub enum ScheduledOutcome { Accepted, Thrown(UncaughtFailure), Rejected }
#[repr(C)]
pub enum AwaitOutcome { TimedOut, Terminated, Thrown(UncaughtFailure) }
#[repr(C)]
pub enum CoreTimeoutOutcome { Updated, InvalidKeepAlive, Thrown(UncaughtFailure) }
#[repr(C)]
pub enum ShutdownOutcome {
    Stopped(*const c_void),
    BlockerFailure(native_thread_client::Failure),
    Thrown(UncaughtFailure),
    Completed,
}
/// Move the interruptor's original lease into the existing error carrier. Thread's limited
/// Failure has no structured Throwable/printer metadata; absence remains explicit rather
/// than capturing a stack, guessing a class, or substituting another exception.
pub fn interruption_failure(error: native_thread_client::Failure) -> UncaughtFailure {
    let mut failure = UncaughtFailure::success();
    failure.error = error;
    failure
}
/// Result of the admitted default/named ThreadFactory constructors.
#[repr(C)]
pub enum FactoryOutcome { Constructed(*const c_void), Thrown(UncaughtFailure) }
/// Provider-owned named ThreadFactory. No Rust layout crosses the shared pool boundary.
#[repr(C)]
pub struct ThreadFactory {
    pub context: *mut c_void,
    /// Consumes the original Worker target on every outcome.
    pub new_thread: unsafe extern "C" fn(*mut c_void, ThreadTarget) -> FactoryOutcome,
    pub release: unsafe extern "C" fn(*mut c_void),
}
/// The subclass and its original TPE base are the same allocation graph. The base pointer
/// is borrowed for existing shutdown APIs while the scheduled reference remains retained.
#[repr(C)]
pub struct ScheduledPoolReference {
    pub scheduled: *const c_void,
    pub base: *const c_void,
}
/// An owning reference to the original Runnable accepted by the executor.
#[repr(transparent)]
#[derive(Clone)]
pub struct OwnedTask(native_application_abi::SharedReference);
impl OwnedTask {
    /// # Safety
    /// The reference names the same executor task and its lifetime operations.
    pub unsafe fn from_owner(reference: native_application_abi::SharedReference) -> Self {
        Self(reference)
    }
    pub fn as_ptr(&self) -> *const c_void { self.0.as_ptr() }
}
extern "C" {
    pub fn native_thread_pool_shutdown_now(pool: *const c_void) -> ShutdownOutcome;
    pub fn native_thread_pool_stopped_tasks_len(tasks: *const c_void) -> usize;
    pub fn native_thread_pool_stopped_tasks_get(tasks: *const c_void, index: usize) -> OwnedTask;
    pub fn native_thread_pool_stopped_tasks_release(tasks: *const c_void);
    pub fn native_thread_pool_shutdown(pool: *const c_void) -> ShutdownOutcome;
    pub fn native_thread_pool_await_termination(pool: *const c_void, nanos: i64) -> AwaitOutcome;
    // Selected newFixedThreadPool/DPMS constructor: core=max, default factory, unbounded LBQ.
    pub fn native_thread_pool_fixed_create(size: i32, failure: *mut *mut c_void) -> *const c_void;
    pub fn native_thread_pool_lbq_create(core: i32, maximum: i32, keep_alive_ns: i64,
        failure:*mut *mut c_void)
        -> *const c_void;
    pub fn native_thread_pool_fixed_create_with_factory(size: i32, factory: ThreadFactory, failure: *mut *mut c_void)
        -> *const c_void;
    pub fn native_thread_pool_lbq_create_with_factory(core: i32, maximum: i32, keep_alive_ns: i64,
        factory: ThreadFactory, source:*const native_application_abi::Reference, failure: *mut *mut c_void) -> *const c_void;
    pub fn native_thread_pool_allow_core_timeout(pool: *const c_void, value: bool) -> CoreTimeoutOutcome;
    #[cfg(not(target_os = "android"))]
    pub fn native_thread_pool_direct_create_with_factory(core: i32, maximum: i32, keep_alive_ns: i64,
        factory: ThreadFactory, failure: *mut *mut c_void) -> *const c_void;
    pub fn native_abstract_executor_service_submit_runnable(pool: *const c_void,
        runnable: *const native_future_task_abi::Runnable) -> SubmitOutcome;
    pub fn native_thread_pool_task_to_string(task: *const c_void, out: *mut c_void,
        emit: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void;
    pub fn native_scheduled_thread_pool_create(core: i32, factory: *const ThreadFactory,
        source: *const native_application_abi::Reference)
        -> ScheduledPoolReference;
    pub fn native_scheduled_thread_pool_retain(pool: *const c_void);
    pub fn native_scheduled_thread_pool_release(pool: *const c_void);
    pub fn native_scheduled_thread_pool_is_shutdown(pool: *const c_void) -> bool;
    pub fn native_scheduled_thread_pool_schedule(pool: *const c_void, task: *const c_void,
        delay_nanos: i64) -> ScheduledOutcome;
    pub fn native_thread_pool_retain(pool: *const c_void);
    pub fn native_thread_pool_release(pool: *const c_void);
    pub fn native_thread_pool_task_create(body: Run,
        source: *const native_application_abi::Reference, original: *const Object) -> OwnedTask;
    pub fn native_thread_pool_execute(pool: *const c_void, task: *const c_void) -> Outcome;
    pub fn native_thread_pool_queue_size(pool: *const c_void) -> i32;
}
