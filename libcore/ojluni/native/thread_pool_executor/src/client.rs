// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless handles; original pool/worker/task-reference state stays in the shared TPE owner.
#![allow(missing_docs)]
#[cfg(native_framework_libcore)]
use crate::native_thread_pool_executor_abi;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
pub use abi::{FactoryOutcome, ShutdownOutcome, ThreadFactory};
pub use abi::{Run, UncaughtFailure};
#[cfg(target_os = "android")]
use abi::ThreadTarget;
use native_thread_pool_executor_abi as abi;
use std::{ffi::c_void, ptr::NonNull};
mod abstract_executor_service;
mod original_runnable;
mod single_thread_finalizer;
#[cfg(target_os = "android")]
mod thread_factory;
pub use abstract_executor_service::{invoke_runnable_body, runnable_body, thread_runnable_body};
pub use original_runnable::ThreadPoolRunnable;
#[cfg(target_os = "android")]
pub use thread_factory::{new_thread_with_setup, set_uncaught_exception_handler,
    thread_construction_failure};
pub use native_future_task_client::{Completion, FutureTask, Runnable, Value};
/// Retained original TPE; legacy name also covers its named-factory LBQ/direct constructors.
pub struct FixedThreadPool(NonNull<c_void>);
/// Executors.newSingleThreadExecutor's non-reconfigurable finalizable delegate over one
/// original ThreadPoolExecutor(1,1,0,LinkedBlockingQueue). No worker starts in `new`.
pub struct SingleThreadExecutor(FixedThreadPool);
/// Original ScheduledThreadPoolExecutor identity; never substitute a fixed pool or Handler.
pub struct ScheduledThreadPool {
    scheduled: NonNull<c_void>,
    base: NonNull<c_void>,
}
/// One-shot ScheduledFuture identity backed by the original shared FutureTask owner.
pub struct ScheduledFuture(FutureTask);
unsafe impl Send for ScheduledThreadPool {}
unsafe impl Sync for ScheduledThreadPool {}
#[derive(Clone)]
pub struct Task(abi::OwnedTask);
unsafe impl Send for FixedThreadPool {}
unsafe impl Sync for FixedThreadPool {}
#[derive(Debug)]
pub struct InvalidCoreSize(Option<native_handler_runtime::CallbackFailure>);
impl InvalidCoreSize {
    /// Transfers the original constructor Throwable, when its profile provides one.
    pub fn into_original(self) -> Option<native_handler_runtime::CallbackFailure> { self.0 }
}
unsafe fn constructor_failure(raw: *mut c_void) -> Option<native_handler_runtime::CallbackFailure> {
    (!raw.is_null()).then(||native_handler_runtime::CallbackFailure::from_owned_handle(raw))
}
#[derive(Debug)]
pub struct InvalidPoolConfiguration(Option<native_handler_runtime::CallbackFailure>);
impl InvalidPoolConfiguration {
    /// Transfers the original constructor failure when the issuing profile supplied it.
    pub fn into_original(self)->Option<native_handler_runtime::CallbackFailure>{self.0}
}
#[derive(Debug)]
pub enum CoreTimeoutError {
    InvalidKeepAlive,
    Original(ShutdownError),
}
pub struct AwaitTerminationError(Option<UncaughtFailure>);
impl AwaitTerminationError {
    pub fn into_uncaught(mut self) -> UncaughtFailure {
        self.0.take().unwrap()
    }
}
impl Drop for AwaitTerminationError {
    fn drop(&mut self) {
        if let Some(error) = self.0.take() {
            unsafe {
                error
                    .error
                    .destroy
                    .expect("original awaitTermination exception release")(
                    error.error.payload
                );
            }
        }
    }
}
pub struct StoppedTasks(NonNull<c_void>);
// Immutable original task-list references; get only retains a task, never mutates the list.
unsafe impl Send for StoppedTasks {}
unsafe impl Sync for StoppedTasks {}
pub struct ShutdownError(Option<abi::ShutdownOutcome>);
impl ShutdownError {
    /// Transfers the original failure; BlockerFailure still has the shared Thread ABI's
    /// limited readout and must not be reclassified from its message text.
    pub fn into_outcome(mut self) -> abi::ShutdownOutcome {
        self.0.take().unwrap()
    }
    /// Transfers the same original lease for a caller's catch/uncaught boundary. A blocker
    /// has only its original description/destructor; unavailable Throwable metadata remains
    /// unavailable, not a guessed Exception class or a newly captured stack.
    pub fn into_uncaught(mut self) -> UncaughtFailure {
        match self.0.take().unwrap() {
            abi::ShutdownOutcome::Thrown(error) => error,
            abi::ShutdownOutcome::BlockerFailure(error) => abi::interruption_failure(error),
            _ => unreachable!("shutdown error"),
        }
    }
}
impl std::fmt::Debug for ShutdownError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("OriginalThreadPoolFailure")
    }
}
impl Drop for ShutdownError {
    fn drop(&mut self) {
        let failure = match self.0.take() {
            Some(abi::ShutdownOutcome::BlockerFailure(error)) => Some(error),
            Some(abi::ShutdownOutcome::Thrown(error)) => Some(error.error),
            None => None,
            _ => unreachable!("shutdown error"),
        };
        if let Some(error) = failure {
            unsafe {
                error.destroy.expect("original error release")(error.payload);
            }
        }
    }
}
impl StoppedTasks {
    /// Original ArrayList representation of its actual stopped Runnable references.
    pub fn object_to_string(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        let mut text=vec![u16::from(b'[')];
        for index in 0..self.len() {
            if index!=0 {text.extend_from_slice(&[44,32]);}
            let task=self.get(index).expect("same immutable stopped-task list");
            text.extend(task.object_to_string()?.unwrap_or_else(||"null".to_utf16_vec()));
        }
        text.push(u16::from(b']')); Ok(text)
    }
    pub fn len(&self) -> usize {
        unsafe { abi::native_thread_pool_stopped_tasks_len(self.0.as_ptr()) }
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    pub fn get(&self, index: usize) -> Option<Task> {
        if index >= self.len() {
            return None;
        }
        Some(Task(unsafe { abi::native_thread_pool_stopped_tasks_get(self.0.as_ptr(), index) }))
    }
}
impl Drop for StoppedTasks {
    fn drop(&mut self) {
        unsafe {
            abi::native_thread_pool_stopped_tasks_release(self.0.as_ptr());
        }
    }
}
mod execution_error;
pub use execution_error::ExecuteError;

unsafe fn write_uncaught_description(
    error: &UncaughtFailure,
    out: &mut std::fmt::Formatter<'_>,
) -> Option<std::fmt::Result> {
    let describe = error.error.describe?;
    unsafe extern "C" fn append(context: *mut c_void, bytes: *const u8, len: usize) {
        let output = &mut *context.cast::<String>();
        output.push_str(
            std::str::from_utf8(std::slice::from_raw_parts(bytes, len))
                .expect("original failure UTF-8 description"),
        );
    }
    let mut text = String::new();
    describe(error.error.payload, (&mut text as *mut String).cast(), append);
    Some(out.write_str(&text))
}
impl FixedThreadPool {
    /// Original default-factory/unbounded-LBQ constructor. All mutable pool, queue and factory
    /// state remains in the shared Runtime; no consumer-specific queue or thread is allocated.
    /// # Safety
    /// The calling thread has its original Runtime identity and current ThreadGroup.
    pub unsafe fn lbq_with_default_factory(
        core: i32,
        maximum: i32,
        keep_alive_ns: i64,
    ) -> Result<Self, InvalidPoolConfiguration> {
        let mut failure=std::ptr::null_mut();
        NonNull::new(abi::native_thread_pool_lbq_create(core, maximum, keep_alive_ns,&mut failure).cast_mut())
            .map(Self).ok_or_else(||InvalidPoolConfiguration((!failure.is_null()).then(||
                native_handler_runtime::CallbackFailure::from_owned_handle(failure))))
    }
    /// Original nonfair SynchronousQueue TPE constructor; no worker starts here.
    /// # Safety
    /// Same factory/Thread contract as with_named_factory; Threads are ordinary, not ForkJoinWorkers.
    #[cfg(not(target_os = "android"))]
    pub unsafe fn direct_with_named_factory(
        core: i32,
        maximum: i32,
        keep_alive_ns: i64,
        factory: ThreadFactory,
    ) -> Result<Self, InvalidPoolConfiguration> {
        let mut failure=std::ptr::null_mut();
        NonNull::new(
            abi::native_thread_pool_direct_create_with_factory(
                core,
                maximum,
                keep_alive_ns,
                factory,
                &mut failure,
            )
            .cast_mut(),
        )
        .map(Self)
        .ok_or_else(||InvalidPoolConfiguration(constructor_failure(failure)))
    }
    /// Original unbounded-LBQ TPE constructor with named factory; no worker starts here.
    /// # Safety
    /// Same factory/Thread contract as with_named_factory. This is not a direct-handoff pool.
    pub unsafe fn lbq_with_named_factory(
        core: i32,
        maximum: i32,
        keep_alive_ns: i64,
        factory: ThreadFactory,
    ) -> Result<Self, InvalidPoolConfiguration> {
        let mut failure=std::ptr::null_mut();
        NonNull::new(
            abi::native_thread_pool_lbq_create_with_factory(core, maximum, keep_alive_ns, factory,std::ptr::null(),&mut failure)
                .cast_mut(),
        )
        .map(Self)
        .ok_or_else(||InvalidPoolConfiguration(constructor_failure(failure)))
    }
    /// Preserve the setter after construction/publication, including waking idle workers.
    pub fn allow_core_thread_timeout(&self, value: bool) -> Result<(), CoreTimeoutError> {
        match unsafe { abi::native_thread_pool_allow_core_timeout(self.0.as_ptr(), value) } {
            abi::CoreTimeoutOutcome::Updated => Ok(()),
            abi::CoreTimeoutOutcome::InvalidKeepAlive => Err(CoreTimeoutError::InvalidKeepAlive),
            abi::CoreTimeoutOutcome::Thrown(error) => Err(CoreTimeoutError::Original(
                ShutdownError(Some(abi::ShutdownOutcome::Thrown(error))),
            )),
        }
    }
    pub fn shutdown_now(&self) -> Result<StoppedTasks, ShutdownError> {
        match unsafe { abi::native_thread_pool_shutdown_now(self.0.as_ptr()) } {
            abi::ShutdownOutcome::Stopped(tasks) => Ok(StoppedTasks(
                NonNull::new(tasks.cast_mut()).expect("original unstarted task list"),
            )),
            error => Err(ShutdownError(Some(error))),
        }
    }
    /// Original shutdown: committed SHUTDOWN/interrupt effects remain on error; this does
    /// not wait for termination, cancel tasks, or move the failure to the calling Thread.
    pub fn shutdown(&self) -> Result<(), ShutdownError> {
        match unsafe { abi::native_thread_pool_shutdown(self.0.as_ptr()) } {
            abi::ShutdownOutcome::Completed => Ok(()),
            error => Err(ShutdownError(Some(error))),
        }
    }
    /// Original awaitTermination after the caller's TimeUnit.toNanos conversion.
    pub fn await_termination(&self, nanos: i64) -> Result<bool, AwaitTerminationError> {
        match unsafe { abi::native_thread_pool_await_termination(self.0.as_ptr(), nanos) } {
            abi::AwaitOutcome::TimedOut => Ok(false),
            abi::AwaitOutcome::Terminated => Ok(true),
            abi::AwaitOutcome::Thrown(error) => Err(AwaitTerminationError(Some(error))),
        }
    }
    /// Fixed pool with the original ConcurrentUtils-style named factory, without creating a
    /// DefaultThreadFactory (which would incorrectly reserve a default pool number).
    /// # Safety
    /// Transfers factory context even on invalid size. The factory must be thread-safe and its
    /// image remain loaded until release. Each call returns a fresh unstarted non-null original
    /// Thread or an owned original failure; it consumes the Run only on successful construction.
    /// Callbacks cannot unwind. Arbitrary nullable/already-started factories are not admitted.
    pub unsafe fn with_named_factory(
        size: i32,
        factory: ThreadFactory,
    ) -> Result<Self, InvalidCoreSize> {
        let mut failure=std::ptr::null_mut();
        NonNull::new(abi::native_thread_pool_fixed_create_with_factory(size, factory,&mut failure).cast_mut())
            .map(Self).ok_or_else(||InvalidCoreSize(constructor_failure(failure)))
    }
    /// # Safety
    /// Original current Thread/group construction and applicable RuntimeInit setup are complete.
    pub unsafe fn new(size: i32) -> Result<Self, InvalidCoreSize> {
        let mut failure=std::ptr::null_mut();
        NonNull::new(abi::native_thread_pool_fixed_create(size,&mut failure).cast_mut())
            .map(Self).ok_or_else(||InvalidCoreSize(constructor_failure(failure)))
    }
    pub fn queue_size(&self) -> i32 {
        unsafe { abi::native_thread_pool_queue_size(self.0.as_ptr()) }
    }
    /// Borrow the original task. The pool retains an independent reference when accepted;
    /// the caller retains its own task even on rejection or creation failure.
    pub fn execute(&self, task: &Task) -> Result<(), ExecuteError> {
        match unsafe { abi::native_thread_pool_execute(self.0.as_ptr(), task.0.as_ptr()) } {
            abi::Outcome::Accepted => Ok(()),
            error => Err(ExecuteError(error)),
        }
    }
}
impl SingleThreadExecutor {
    /// Original newSingleThreadExecutor(ThreadFactory) delegates to the SAME
    /// ThreadPoolExecutor(1,1,0,unbounded LBQ) and finalizable wrapper.
    /// # Safety
    /// Factory is the actual original retained producer; Thread setup/body and
    /// independent code/source contracts match lbq_with_named_factory.
    pub unsafe fn new_with_factory(factory:ThreadFactory)->Result<Self,InvalidPoolConfiguration>{
        FixedThreadPool::lbq_with_named_factory(1,1,0,factory).map(Self)
    }

    /// Same constructor with the caller's independent resident code/source.
    /// The shared Core Factory::Named already retains this source outside
    /// newThread errors and final APP factory release RETURN (scheduled uses
    /// the same mechanism). It is not a strong factory->Application self edge.
    /// # Safety
    /// factory and source are paired original issuer/independent code leases.
    pub unsafe fn new_with_factory_source(factory:ThreadFactory,source:&native_application_abi::Reference)
        ->Result<Self,InvalidPoolConfiguration>{
        let mut failure=std::ptr::null_mut();
        NonNull::new(abi::native_thread_pool_lbq_create_with_factory(1,1,0,factory,source,&mut failure).cast_mut())
            .map(|pool|Self(FixedThreadPool(pool))).ok_or_else(||InvalidPoolConfiguration(constructor_failure(failure)))
    }

    /// Original zero-argument Executors.newSingleThreadExecutor. The existing shared TPE owner
    /// constructs its default ThreadFactory and unbounded LBQ; no APP-local queue or worker is
    /// created. The wrapper intentionally exposes no pool-size setter.
    /// # Safety
    /// Original current Thread/group construction and applicable RuntimeInit are complete.
    pub unsafe fn new() -> Self {
        Self(FixedThreadPool::new(1).expect("one is a valid ThreadPoolExecutor core size"))
    }

    /// The underlying AbstractExecutorService.submit constructs one shared FutureTask, then
    /// ThreadPoolExecutor.execute starts its first worker lazily. Rejections preserve the
    /// original worker/factory failure carrier.
    /// # Safety
    /// Transfers the runnable reference on every path. The producer image remains loaded
    /// through the queued/running task and its callbacks do not unwind.
    pub unsafe fn submit(&self, runnable: Runnable) -> Result<FutureTask, ExecuteError> {
        self.0.submit(runnable)
    }

    /// Executor.execute for later original direct Runnable consumers.
    pub fn execute(&self, task: &Task) -> Result<(), ExecuteError> {
        self.0.execute(task)
    }

    /// Explicit Java ExecutorService.shutdown, separate from field ownership.
    pub fn shutdown(&self) -> Result<(), ShutdownError> {
        self.0.shutdown()
    }

}
impl Drop for SingleThreadExecutor {
    fn drop(&mut self) {
        // FinalizableDelegatedExecutorService.finalize calls shutdown. Rust's final release
        // replaces GC finalization only after the Assistant field itself becomes unreachable;
        // Service.onDestroy does not call shutdown and admitted queued tasks still drain.
        if let Err(error) = self.0.shutdown() {
            let original = unsafe {
                native_handler_runtime::CallbackFailure::from_uncaught(error.into_uncaught())
            };
            single_thread_finalizer::log(original);
        }
    }
}
impl ScheduledThreadPool {
    /// Original Executors.newScheduledThreadPool(core): core may be zero, maximum is INT_MAX,
    /// keepAlive is ten milliseconds, and construction starts no worker.
    /// # Safety
    /// Original current Thread/group construction and applicable RuntimeInit setup are complete.
    pub unsafe fn new(core: i32) -> Result<Self, InvalidCoreSize> {
        Self::from_reference(abi::native_scheduled_thread_pool_create(core, std::ptr::null(),
            std::ptr::null()))
    }
    unsafe fn from_reference(reference: abi::ScheduledPoolReference) -> Result<Self, InvalidCoreSize> {
        NonNull::new(reference.scheduled.cast_mut()).map(|scheduled| Self {
            scheduled, base: NonNull::new(reference.base.cast_mut()).expect("scheduled TPE base"),
        }).ok_or(InvalidCoreSize(None))
    }
    /// Original newSingleThreadScheduledExecutor(customFactory). Construction is lazy:
    /// no worker and no DefaultThreadFactory counter is allocated on this path.
    /// # Safety
    /// Transfers the factory context; same callback/Thread construction contract as fixed pools.
    pub unsafe fn new_with_factory(core: i32, factory: ThreadFactory)
        -> Result<Self, InvalidCoreSize> {
        Self::from_reference(abi::native_scheduled_thread_pool_create(core, &factory,
            std::ptr::null()))
    }
    /// Same lazy custom-factory pool; the shared owner protects APP factory invocation and
    /// its final release with the actual Application root, not a second pool or queue.
    /// # Safety
    /// Same transfer contract as new_with_factory; source operations are resident.
    #[cfg(target_os = "android")]
    pub unsafe fn new_with_factory_source(core: i32, factory: ThreadFactory,
        source: Option<&native_application_abi::Reference>) -> Result<Self, InvalidCoreSize> {
        Self::from_reference(abi::native_scheduled_thread_pool_create(core, &factory,
            source.map_or(std::ptr::null(), |source| source)))
    }
    /// Original ScheduledExecutorService.isShutdown read used by HibernationStateDiskStore.
    pub fn is_shutdown(&self) -> bool {
        unsafe { abi::native_scheduled_thread_pool_is_shutdown(self.scheduled.as_ptr()) }
    }
    /// Original schedule(Runnable, delay, NANOSECONDS): queue before ensurePrestart. The
    /// AppHibernation consumer never calls shutdown on this executor.
    /// # Safety
    /// Transfers the runnable reference on every path. Its callbacks are thread-safe,
    /// non-unwinding and loaded until the final queued/running reference is released.
    pub unsafe fn schedule(
        &self,
        runnable: Runnable,
        delay_nanos: i64,
    ) -> Result<ScheduledFuture, ExecuteError> {
        self.schedule_from_source(runnable, delay_nanos, None)
    }
    /// Same delayedExecute/Future identity; owner-held source outlives queued, cancelled,
    /// rejected, running and exceptional Runnable releases.
    /// # Safety
    /// Same transfer contract as schedule; source is the actual resident Application root.
    #[cfg(target_os = "android")]
    pub unsafe fn schedule_with_source(&self, runnable: Runnable, delay_nanos: i64,
        source: Option<&native_application_abi::Reference>) -> Result<ScheduledFuture, ExecuteError> {
        self.schedule_from_source(runnable, delay_nanos, source)
    }
    unsafe fn schedule_from_source(&self, runnable: Runnable, delay_nanos: i64,
        source: Option<&native_application_abi::Reference>) -> Result<ScheduledFuture, ExecuteError> {
        struct Queued { future: FutureTask }
        unsafe extern "C" fn run(context: *mut c_void, thread: *const c_void) -> UncaughtFailure {
            (*context.cast::<Queued>()).future.run(thread)
        }
        unsafe extern "C" fn release(context: *mut c_void) {
            drop(Box::from_raw(context.cast::<Queued>()));
        }
        #[cfg(target_os = "android")]
        let future = FutureTask::from_runnable_with_source(runnable, Value::null(), source);
        #[cfg(not(target_os = "android"))]
        let future = {
            debug_assert!(source.is_none());
            FutureTask::from_runnable(runnable, Value::null())
        };
        let body = Run {
            context: Box::into_raw(Box::new(Queued {
                future: future.clone(),
            })).cast(),
            invoke: run,
            release,
        };
        // Queued's callbacks are compiled in the supplying client image. The resident Task
        // must protect their return even if release destroys the last Future source lease.
        let task = Task::from_source(body, source);
        match abi::native_scheduled_thread_pool_schedule(
            self.scheduled.as_ptr(),
            task.0.as_ptr(),
            delay_nanos,
        ) {
            abi::ScheduledOutcome::Accepted => Ok(ScheduledFuture(future)),
            abi::ScheduledOutcome::Rejected => Err(ExecuteError(abi::Outcome::Rejected)),
            abi::ScheduledOutcome::Thrown(error) => Err(ExecuteError(abi::Outcome::Thrown(error))),
        }
    }
    /// Original execute delegates to schedule(command, 0, NANOSECONDS) and discards its Future.
    /// # Safety
    /// Same transfer and callback contract as schedule.
    pub unsafe fn execute(&self, runnable: Runnable) -> Result<(), ExecuteError> {
        self.schedule(runnable, 0).map(|_| ())
    }
    /// Original execute -> schedule(command, zero) with the same supplying APP root.
    /// # Safety
    /// Same transfer and resident source contract as schedule_with_source.
    #[cfg(target_os = "android")]
    pub unsafe fn execute_with_source(&self, runnable: Runnable,
        source: Option<&native_application_abi::Reference>) -> Result<(), ExecuteError> {
        self.schedule_with_source(runnable, 0, source).map(|_| ())
    }
    /// Original shutdownNow on this ScheduledThreadPoolExecutor's same TPE base.
    /// Returned queued tasks are not implicitly cancelled; dropping the list releases them.
    pub fn shutdown_now(&self) -> Result<StoppedTasks, ShutdownError> {
        match unsafe { abi::native_thread_pool_shutdown_now(self.base.as_ptr()) } {
            abi::ShutdownOutcome::Stopped(tasks) =>
                Ok(StoppedTasks(NonNull::new(tasks.cast_mut()).expect("stopped task list"))),
            error => Err(ShutdownError(Some(error))),
        }
    }
}
impl ScheduledFuture {
    /// The same FutureTask remains retained by the queue until its run completes. The disk
    /// store keeps this handle solely as its outstanding-write sentinel.
    pub fn future(&self) -> &FutureTask {
        &self.0
    }
}
impl Clone for ScheduledFuture {
    fn clone(&self) -> Self { Self(self.0.clone()) }
}
impl Clone for ScheduledThreadPool {
    fn clone(&self) -> Self {
        unsafe {
            abi::native_scheduled_thread_pool_retain(self.scheduled.as_ptr());
        }
        Self { scheduled: self.scheduled, base: self.base }
    }
}
impl Drop for ScheduledThreadPool {
    fn drop(&mut self) {
        unsafe {
            abi::native_scheduled_thread_pool_release(self.scheduled.as_ptr());
        }
    }
}
impl Task {
    /// Original virtual formatter, not the pool's transport-wrapper address.
    pub fn object_to_string(&self) -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(out:*mut c_void,text:*const u16,len:usize) {
            *out.cast::<Option<Vec<u16>>>()=Some(std::slice::from_raw_parts(text,len).to_vec());
        }
        let mut text=None::<Vec<u16>>;
        let error=unsafe{abi::native_thread_pool_task_to_string(self.0.as_ptr(),
            (&mut text as *mut Option<Vec<u16>>).cast(),receive)};
        if error.is_null(){Ok(text)}else{Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(error)})}
    }
    /// # Safety
    /// Transfers one producer body reference; it must support every accepted run (including
    /// concurrent submission) and non-unwinding release. Future/AsyncTask policy is not added.
    pub unsafe fn new(body: Run) -> Self {
        Self::from_source(body, None)
    }
    /// Same shared task allocation, retaining its supplying Application outside callbacks.
    /// # Safety
    /// Same Run transfer contract as new; source is its actual resident Application reference.
    #[cfg(target_os = "android")]
    pub unsafe fn new_with_source(body: Run,
        source: Option<&native_application_abi::Reference>) -> Self {
        Self::from_source(body, source)
    }
    unsafe fn from_source(body: Run, source: Option<&native_application_abi::Reference>) -> Self {
        Self(abi::native_thread_pool_task_create(body,
            source.map_or(std::ptr::null(), |source| source), std::ptr::null()))
    }
}
impl Clone for FixedThreadPool {
    fn clone(&self) -> Self {
        unsafe {
            abi::native_thread_pool_retain(self.0.as_ptr());
        }
        Self(self.0)
    }
}
impl Drop for FixedThreadPool {
    fn drop(&mut self) {
        unsafe {
            abi::native_thread_pool_release(self.0.as_ptr());
        }
    }
}
