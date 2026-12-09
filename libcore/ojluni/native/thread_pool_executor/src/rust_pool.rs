// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TPE's direct same-platform facet for real AppSearch Runnables.
//! Same Pool/queue/worker/default factory allocation; no alternate executor.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Pool, Task, WorkQueue, Factory, DefaultThreadFactory, LinkedBlockingQueue, SynchronousQueue,
    Outcome, AwaitOutcome, TERMINATED};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, atomic::Ordering};

/// Original Runnable and virtual Object.toString supplied by its actual owner.
/// CoreOj retains that same task object, not a detached error/string DTO.
pub trait RustRunnable: Send + Sync {
    /// Runs on the original worker/Thread, delivering its same uncaught Throwable.
    fn run(&self) -> Result<(), CallbackFailure>;
    /// Original AbortPolicy evaluates this virtual method before pool.toString.
    fn object_to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure>;
}
/// Original shared ThreadPoolExecutor allocation, without an internal SDK C hop.
#[derive(Clone)]
pub struct RustThreadPool(Arc<Pool>);

/// Original Runnable task without an APP callback table. Rejected submissions
/// can offer this same task to a fallback executor.
#[cfg(native_framework_libcore)]
pub struct RunnableTask(Arc<Task>);

#[cfg(native_framework_libcore)]
impl RunnableTask {
    pub fn new(body: Arc<dyn super::native_thread_client::RustRun>) -> Self {
        Self(Arc::new(Task::ThreadRunnable(body)))
    }

    /// Queues the same FutureTask's run operation, retaining its original completion.
    pub fn from_future(future: &super::FutureTask) -> Self {
        Self(Arc::new(Task::Future(future.clone())))
    }
}

/// Original finalizable one-worker delegate returned by Executors.
#[cfg(native_framework_libcore)]
pub struct SingleThreadExecutor(RustThreadPool);

/// Creates the original unbounded one-worker executor without starting a worker.
#[cfg(native_framework_libcore)]
pub fn new_single_thread_executor() -> SingleThreadExecutor {
    SingleThreadExecutor(RustThreadPool::lbq_with_default_factory(1, 1, 0)
        .expect("valid one-worker executor configuration"))
}

#[cfg(native_framework_libcore)]
impl SingleThreadExecutor {
    /// Offers a task to the original underlying executor.
    pub(crate) fn execute_task(&self, task: &RunnableTask)
        -> Result<bool, super::UncaughtFailure> {
        self.0.execute_task(task)
    }
}

#[cfg(native_framework_libcore)]
impl Drop for SingleThreadExecutor {
    fn drop(&mut self) {
        // FinalizableDelegatedExecutorService.finalize drains accepted work through shutdown.
        if let Err(error) = self.0.shutdown() {
            super::single_thread_finalizer::log(error);
        }
    }
}

/// The same original queued tasks returned by shutdownNow.
#[cfg(native_framework_libcore)]
pub struct StoppedTasks(Vec<Arc<Task>>);

#[cfg(native_framework_libcore)]
impl StoppedTasks {
    /// Formats each task as the original ArrayList did, in queue drain order.
    pub fn object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        let mut text = vec![u16::from(b'[')];
        for (index, task) in self.0.iter().enumerate() {
            if index != 0 { text.extend_from_slice(&[44, 32]); }
            let value = unsafe { task.object_to_string()? };
            text.extend(value.unwrap_or_else(|| "null".to_utf16_vec()));
        }
        text.push(u16::from(b']'));
        Ok(text)
    }
}

impl RustThreadPool {
    /// Original unbounded fixed pool with an owner-supplied ThreadFactory.
    #[cfg(native_framework_libcore)]
    pub fn fixed_with_rust_factory(size: i32, factory: Arc<dyn super::RustThreadFactory>)
        -> Result<Self, CallbackFailure> {
        let queue = WorkQueue::Fixed(LinkedBlockingQueue::new());
        Pool::new(size, size, 0, queue, Factory::Rust(factory)).map(Self)
            .ok_or_else(|| unsafe { native_throwable_sdk::constructor_failure(
                crate::native_throwable_sdk_owner::pool_illegal_argument()) })
    }

    /// Original newTaskFor and execute, retaining the same FutureTask in the queue.
    #[cfg(native_framework_libcore)]
    pub fn submit_callable(&self, callable: Arc<dyn super::RustCallable>)
        -> Result<super::FutureTask, CallbackFailure> {
        let future = super::FutureTask::from_callable(callable);
        let task = Arc::new(Task::Future(future.clone()));
        match unsafe { self.0.execute_runnable(&task) } {
            Outcome::Accepted => Ok(future),
            Outcome::Thrown(error) => Err(unsafe { CallbackFailure::from_uncaught(error) }),
            Outcome::Rejected => unreachable!("original FutureTask AbortPolicy throws"),
        }
    }

    /// Drains the original queue after interrupting workers. Tasks are left unstarted.
    #[cfg(native_framework_libcore)]
    pub fn shutdown_now(&self) -> Result<StoppedTasks, super::ShutdownNowError> {
        self.0.shutdown_now().map(StoppedTasks)
    }

    /// Original nonfair SynchronousQueue/custom ThreadFactory constructor. The
    /// UNIXProcess cached executor uses this SAME pool/worker/rejection engine;
    /// this facet changes neither queue state nor the selected Thread owner.
    pub fn direct_with_rust_factory(core:i32,maximum:i32,keep_alive_ns:i64,
        factory:Arc<dyn super::RustThreadFactory>)->Result<Self,CallbackFailure>{
        let queue=WorkQueue::Direct(SynchronousQueue::new());
        Pool::new(core,maximum,keep_alive_ns,queue,Factory::Rust(factory)).map(Self)
            .ok_or_else(||unsafe{native_throwable_sdk::constructor_failure(
                crate::native_throwable_sdk_owner::pool_illegal_argument())})
    }
    /// Original unbounded LBQ with the caller's Rust ThreadFactory.
    #[cfg(native_framework_libcore)]
    pub fn lbq_with_rust_factory(core: i32, maximum: i32, keep_alive_ns: i64,
        factory: Arc<dyn super::RustThreadFactory>) -> Result<Self, CallbackFailure> {
        let queue = WorkQueue::Fixed(LinkedBlockingQueue::new());
        Pool::new(core, maximum, keep_alive_ns, queue, Factory::Rust(factory)).map(Self)
            .ok_or_else(|| unsafe { native_throwable_sdk::constructor_failure(
                crate::native_throwable_sdk_owner::pool_illegal_argument()) })
    }

    /// Offers the original task once. The submitting owner handles rejection
    /// from its own policy. Thread/worker failure transfers the original Throwable.
    #[cfg(native_framework_libcore)]
    pub fn execute_task(&self, task: &RunnableTask)
        -> Result<bool, super::UncaughtFailure> {
        match unsafe { self.0.execute(&task.0) } {
            Outcome::Accepted => Ok(true),
            Outcome::Rejected => Ok(false),
            Outcome::Thrown(failure) => Err(failure),
        }
    }

    /// Original queue size. The running worker's firstTask is not in the queue.
    #[cfg(native_framework_libcore)]
    pub fn queue_size(&self) -> i32 {
        self.0.queue.size()
    }

    /// Original explicit executor admission for a retained Runnable. Keep its
    /// original rejection or worker failure, including any existing Throwable.
    #[cfg(native_framework_libcore)]
    pub fn execute_runnable(&self, task: &RunnableTask) -> Result<(), super::ExecuteError> {
        match unsafe { self.0.execute_runnable(&task.0) } {
            Outcome::Accepted => Ok(()),
            error => Err(super::ExecuteError(error)),
        }
    }

    /// Original setter, including observable interruption failure and ordering.
    #[cfg(native_framework_libcore)]
    pub fn allow_core_thread_timeout(&self, value: bool) -> super::CoreTimeoutOutcome {
        self.0.allow_core_thread_timeout(value)
    }

    /// Original five-argument LBQ/default-factory constructor, no eager worker.
    pub fn lbq_with_default_factory(core: i32, maximum: i32, keep_alive_ns: i64)
        -> Result<Self, CallbackFailure> {
        let queue = WorkQueue::Fixed(LinkedBlockingQueue::new());
        let factory = DefaultThreadFactory::new();
        Pool::new(core, maximum, keep_alive_ns, queue, Factory::Default(factory)).map(Self)
            .ok_or_else(|| unsafe { native_throwable_sdk::constructor_failure(
                crate::native_throwable_sdk_owner::pool_illegal_argument()) })
    }
    /// Original execute, including real AbortPolicy and caller-owned task release.
    pub fn execute(&self, runnable: Arc<dyn RustRunnable>) -> Result<(), CallbackFailure> {
        let task = Arc::new(Task::Rust(runnable.clone()));
        match unsafe { self.0.execute(&task) } {
            Outcome::Accepted => Ok(()),
            Outcome::Thrown(error) => Err(unsafe { CallbackFailure::from_uncaught(error) }),
            Outcome::Rejected => {
                // Exact original evaluation order. A task formatter failure
                // escapes without evaluating pool text or constructing rejection.
                let runnable_text = runnable.object_to_string_utf16()?;
                let pool_text = self.object_to_string_utf16();
                let mut message = "Task ".to_utf16_vec();
                message.extend_from_slice(&runnable_text);
                message.extend(" rejected from ".encode_utf16());
                message.extend_from_slice(&pool_text);
                // Concrete original throw producer; not class-name inspection
                // of a native enum/error. Its parent fact is RuntimeException.
                Err(unsafe { native_throwable_sdk::constructor_failure(
                    crate::native_throwable_sdk_owner::rejected_execution_exception(&message)) })
            },
        }
    }
    /// Original TPE.toString mainLock snapshot, then ctl/queue observations.
    pub fn object_to_string_utf16(&self) -> Vec<u16> { self.0.object_to_string_utf16() }
    /// Explicit original shutdown; Drop never shuts down or cancels tasks.
    pub fn shutdown(&self) -> Result<(), CallbackFailure> {
        self.0.shutdown().map_err(|error| unsafe { CallbackFailure::from_uncaught(error) })
    }
    /// Original awaitTermination boolean/InterruptedException and lock release.
    pub fn await_termination(&self, nanos: i64) -> Result<bool, CallbackFailure> {
        match self.0.await_termination(nanos) {
            AwaitOutcome::TimedOut => Ok(false), AwaitOutcome::Terminated => Ok(true),
            AwaitOutcome::Thrown(error) => Err(unsafe { CallbackFailure::from_uncaught(error) }),
        }
    }
    /// Original isShutdown's run-state comparison, not worker/queue emptiness.
    pub fn is_shutdown(&self) -> bool { self.0.ctl.load(Ordering::SeqCst) >= super::SHUTDOWN }
}

impl Pool {
    pub(super) fn object_to_string_utf16(&self) -> Vec<u16> {
        let (completed, workers, active) = {
            let _main = self.main_lock.lock().expect("original private pool lock");
            let state = self.state.lock().unwrap();
            let mut completed = state.completed_tasks; let mut active = 0i32;
            for worker in &state.workers {
                completed = completed.wrapping_add(worker.completed.load(Ordering::SeqCst));
                if worker.sync.state() != 0 { active = active.wrapping_add(1); }
            }
            (completed, state.workers.len(), active)
        };
        let control = self.ctl.load(Ordering::SeqCst);
        let state = if control < 0 { "Running" } else if control >= TERMINATED { "Terminated" }
            else { "Shutting down" };
        let identity = crate::native_java_lang_object::identity_hash_code(&self.identity_hash) as u32;
        let object = format!("java.util.concurrent.ThreadPoolExecutor@{identity:x}");
        let queued = self.queue.size();
        format!("{object}[{state}, pool size = {workers}, active threads = {active}, queued tasks = {queued}, completed tasks = {completed}]")
            .to_utf16_vec()
    }
}
