// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless client of Android's AsyncTask owner inside the shared Framework.
//! No pool, serial queue, thread counter or process singleton is linked into consumers.
mod abi;
mod api;
mod exception;
mod task_abi;
mod sdk_client;
pub use sdk_client::{AsyncTask, AsyncTaskSubclass};
pub use task_abi::{Completion as BackgroundCompletion, Failure as BackgroundFailure,
    UncaughtFailure as BackgroundException, Value as BackgroundValue, Work as BackgroundWork,
    Run as BackgroundRun, ExceptionPrintResult, ExceptionFormatCode, ExceptionPrintTarget};
use abi::ForeignTask;
pub use api::*;
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

/// Construct the actual private AsyncTask subclass and executeOnExecutor prelude. No worker
/// is created here; the caller transfers the returned body to its original explicit executor.
/// # Safety
/// Consumes Work on every outcome. Callbacks obey Work's ownership/non-unwind contract.
/// Work.source is null or borrows the original component/image Reference through this
/// synchronous construction call. The resident owner retains it before any callback.
pub unsafe fn task_for_executor(work: BackgroundWork) -> Option<BackgroundRun> {
    let run = task_abi::native_async_task_for_executor(work);
    if run.context.is_null() { None } else { Some(run) }
}

extern "C" {
    fn native_async_task_main_result_handler() -> *const c_void;
    fn native_async_task_acquire() -> *const c_void;
    fn native_async_task_release(owner: *const c_void);
    fn native_async_task_submit(
        owner: *const c_void,
        task: ForeignTask,
        mode: i32,
        failure: *mut BackgroundException,
    ) -> i32;
}

/// AsyncTask's one process-main InternalHandler, not the caller's Handler identity.
/// No executor or worker is created. None means prepareMainLooper has not completed; callers
/// must propagate the missing construction prerequisite, never substitute a local Looper.
pub fn main_result_handler() -> Option<native_handler_runtime::Handler> {
    let pointer = unsafe { native_async_task_main_result_handler() };
    if pointer.is_null() { None } else {
        Some(unsafe { native_handler_runtime::Handler::from_owned_native_handle(pointer) })
    }
}

type FallibleTask = Box<dyn FnOnce() -> BackgroundException + Send>;
struct TaskContext(Option<FallibleTask>);

unsafe extern "C" fn run_task(context: *mut c_void) -> BackgroundException {
    let task = (*context.cast::<TaskContext>())
        .0
        .take()
        .expect("task run once");
    // Production panic=abort remains unchanged. Host unwinds become abrupt worker outcomes.
    match catch_unwind(AssertUnwindSafe(task)) { Ok(result) => result, Err(_) => exception::host_panic() }
}

unsafe extern "C" fn release_task(context: *mut c_void) {
    // Like other internal callback ABIs, captured values must not unwind from Drop.
    drop(Box::from_raw(context.cast::<TaskContext>()));
}

/// An owned reference to the original AsyncTask pool and serial executor, never a local replica.
pub struct AsyncTaskExecutor {
    owner: *const c_void,
}

// The shared owner synchronizes all operations, and this reference retains its lifetime.
unsafe impl Send for AsyncTaskExecutor {}
unsafe impl Sync for AsyncTaskExecutor {}

impl AsyncTaskExecutor {
    /// Acquires the process-wide owner without creating a worker.
    pub fn process_shared() -> Arc<Self> {
        Arc::new(Self {
            owner: unsafe { native_async_task_acquire() },
        })
    }

    fn submit(&self, task: FallibleTask, mode: i32) -> Result<(), AsyncTaskExecutorError> {
        let context = Box::into_raw(Box::new(TaskContext(Some(task)))).cast();
        let task = ForeignTask {
            context,
            run: run_task,
            release: release_task,
        };
        let mut failure = BackgroundException::success();
        // Ownership transfers on every outcome, including rejection.
        let result = unsafe {
            native_async_task_submit(
                self.owner,
                task,
                mode,
                &mut failure,
            )
        };
        match result {
            0 => Ok(()),
            1 => Err(AsyncTaskExecutorError::ShuttingDown),
            2 => Err(AsyncTaskExecutorError::Thrown(unsafe { ExecutorException::from_owned(failure) })),
            _ => unreachable!("paired owner rejection"),
        }
    }

    /// Submits a plain Runnable without changing priority or flushing Binder.
    pub fn execute<F: FnOnce() + Send + 'static>(
        &self,
        task: F,
    ) -> Result<(), AsyncTaskExecutorError> {
        self.submit(Box::new(move || { task(); BackgroundException::success() }), 0)
    }

    /// Submits WorkerRunnable with background priority and successful-body Binder flush.
    pub fn execute_async_task<F: FnOnce() + Send + 'static>(
        &self,
        task: F,
    ) -> Result<(), AsyncTaskExecutorError> {
        self.submit(Box::new(move || { task(); BackgroundException::success() }), 1)
    }

    /// Submits to the same process-wide SerialExecutor used by every loaded consumer.
    pub fn execute_serial<F: FnOnce() + Send + 'static>(
        self: &Arc<Self>,
        task: F,
    ) -> Result<(), AsyncTaskExecutorError> {
        self.submit(Box::new(move || { task(); BackgroundException::success() }), 2)
    }

    /// Submits a Runnable retaining its original thrown object for the Thread worker.
    pub fn execute_fallible<F: FnOnce() -> BackgroundException + Send + 'static>(
        &self, task: F) -> Result<(), AsyncTaskExecutorError> {
        self.submit(Box::new(task), 0)
    }

}

impl Drop for AsyncTaskExecutor {
    fn drop(&mut self) {
        unsafe { native_async_task_release(self.owner) }
    }
}

impl Executor for AsyncTaskExecutor {
    fn execute(&self, task: ExecutorTask) -> Result<(), ExecutorError> {
        AsyncTaskExecutor::execute(self, task)
            .map_err(ExecutorError::from)
    }
}
