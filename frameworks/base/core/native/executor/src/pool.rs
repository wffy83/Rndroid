// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AsyncTask policy over the process-shared original libcore ThreadPoolExecutor.
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::native_thread_pool_executor_abi;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_binder_process::flush_pending_commands;
use crate::native_process_priority::set_current_thread_priority;
use native_handler_runtime::{Handler, Looper, THREAD_PRIORITY_BACKGROUND};
use native_monitor_client::Monitor;
use native_thread_client::{Thread, UncaughtFailure};
#[cfg(not(native_framework_libcore))]
use native_thread_client::Run;
#[cfg(native_framework_libcore)]
use native_thread_client::RustRun;
#[cfg(native_framework_libcore)]
use crate::native_thread_pool_executor::{RunnableTask as PoolTask, RustThreadFactory, RustThreadPool as TaskPool};
#[cfg(native_framework_libcore)]
use native_thread_pool_executor_abi::CoreTimeoutOutcome;
#[cfg(not(native_framework_libcore))]
use native_thread_pool_executor_client::{FixedThreadPool as TaskPool, ThreadFactory, FactoryOutcome, Task as PoolTask};
mod abi;
mod api;
mod exception;
mod shared_abi;
mod task;
mod task_abi;

pub use api::{AsyncTaskExecutorError, Executor, ExecutorError, ExecutorException, ExecutorTask};
#[cfg(native_framework_libcore)]
pub use task::prepare_runnable;
#[cfg(native_framework_libcore)]
pub use task_abi::{Completion as BackgroundCompletion, Failure as BackgroundFailure,
    UncaughtFailure as BackgroundException, Value as BackgroundValue, Work as BackgroundWork,
    ExceptionPrintResult, ExceptionFormatCode, ExceptionPrintTarget};
use std::{collections::VecDeque, ffi::c_void, panic::{catch_unwind, AssertUnwindSafe},
    sync::{Arc, Mutex, MutexGuard, atomic::{AtomicI32, Ordering}}};
const CORE_POOL_SIZE: usize = 1;
const MAXIMUM_POOL_SIZE: usize = 20;
const BACKUP_POOL_SIZE: usize = 5;
const KEEP_ALIVE_NS: i64 = 3_000_000_000;
static PROCESS_EXECUTOR: Mutex<Option<Arc<AsyncTaskExecutor>>> = Mutex::new(None);
static MAIN_RESULT_HANDLER: Mutex<Option<Handler>> = Mutex::new(None);
fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> { mutex.lock().unwrap_or_else(|p| p.into_inner()) }
fn main_result_handler() -> Option<Handler> {
    let mut handler = lock_unpoisoned(&MAIN_RESULT_HANDLER);
    if handler.is_none() { *handler = Looper::main_handler(); }
    handler.clone()
}
use exception::host_panic;
enum TaskCompletion { Completed, Thrown(UncaughtFailure) }
impl TaskCompletion {
    fn from_failure(error: UncaughtFailure) -> Self {
        if error.error.payload.is_null() { Self::Completed } else { Self::Thrown(error) }
    }
    fn into_failure(self) -> UncaughtFailure {
        match self { Self::Completed => UncaughtFailure::success(), Self::Thrown(error) => error }
    }
}
struct Task { body: Box<dyn FnOnce() -> TaskCompletion + Send> }
impl Task {
    fn raw(body: impl FnOnce() + Send + 'static) -> Self {
        Self::future_task(move || { body(); TaskCompletion::Completed })
    }
    fn future_task(body: impl FnOnce() -> TaskCompletion + Send + 'static) -> Self { Self { body: Box::new(body) } }
    fn run(self) -> TaskCompletion {
        match catch_unwind(AssertUnwindSafe(self.body)) {
            Ok(result) => result, Err(_) => TaskCompletion::Thrown(host_panic()),
        }
    }
}
#[cfg(native_framework_libcore)]
struct TaskBody(Mutex<Option<Task>>);

#[cfg(native_framework_libcore)]
impl RustRun for TaskBody {
    unsafe fn run(&self, _: *const c_void) -> UncaughtFailure {
        let task = lock_unpoisoned(&self.0).take().expect("Runnable runs once");
        task.run().into_failure()
    }
}

#[cfg(native_framework_libcore)]
fn pool_task(task: Task) -> PoolTask {
    PoolTask::new(Arc::new(TaskBody(Mutex::new(Some(task)))))
}

#[cfg(native_framework_libcore)]
struct AsyncTaskThreadFactory(Arc<AtomicI32>);

#[cfg(native_framework_libcore)]
impl RustThreadFactory for AsyncTaskThreadFactory {
    unsafe fn new_thread(&self, body: Arc<dyn RustRun>) -> Result<Thread, UncaughtFailure> {
        let number = self.0.fetch_add(1, Ordering::SeqCst);
        let name = format!("AsyncTask #{number}").to_utf16_vec();
        Thread::from_construction(crate::native_thread::create_named_rust(&name, 0, body))
            .map_err(|error| error.uncaught().expect("original Thread constructor source"))
    }
}

#[cfg(native_framework_libcore)]
fn factory(count: &Arc<AtomicI32>) -> Arc<dyn RustThreadFactory> {
    Arc::new(AsyncTaskThreadFactory(count.clone()))
}

#[cfg(native_framework_libcore)]
fn offer_task(pool: &TaskPool, task: &PoolTask) -> Result<bool, UncaughtFailure> {
    pool.execute_task(task)
}

#[cfg(not(native_framework_libcore))]
fn offer_task(pool: &TaskPool, task: &PoolTask) -> Result<bool, UncaughtFailure> {
    match pool.execute(task) {
        Ok(()) => Ok(true),
        Err(error) if error.is_rejected() => Ok(false),
        Err(error) => Err(error.into_uncaught().expect("original execute failure")),
    }
}

#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn invoke_task(context: *mut c_void, _: *const c_void) -> UncaughtFailure {
    let task = lock_unpoisoned(&*context.cast::<Mutex<Option<Task>>>()).take().expect("Runnable runs once");
    task.run().into_failure()
}
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn release_task(context: *mut c_void) { drop(Box::from_raw(context.cast::<Mutex<Option<Task>>>())); }
#[cfg(not(native_framework_libcore))]
fn pool_task(task: Task) -> PoolTask { unsafe { PoolTask::new(Run {
    context: Box::into_raw(Box::new(Mutex::new(Some(task)))).cast(), invoke: invoke_task, release: release_task,
}) } }
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn new_thread(context: *mut c_void, body: native_thread_client::ThreadTarget) -> FactoryOutcome {
    let number = (*context.cast::<AtomicI32>()).fetch_add(1, Ordering::SeqCst);
    let name: Vec<u16> = format!("AsyncTask #{number}").to_utf16_vec();
    match Thread::with_target(&name, 0, body, None) {
        Ok(thread) => FactoryOutcome::Constructed(thread.into_raw()),
        Err(error) => FactoryOutcome::Thrown(error.uncaught().expect("original Thread constructor source")),
    }
}
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn release_factory(context: *mut c_void) { drop(Arc::from_raw(context.cast::<AtomicI32>())); }
#[cfg(not(native_framework_libcore))]
fn factory(count: &Arc<AtomicI32>) -> ThreadFactory {
    ThreadFactory { context: Arc::into_raw(count.clone()).cast_mut().cast(), new_thread, release: release_factory }
}
#[derive(Default)]
struct SerialState { tasks: VecDeque<Arc<SerialRunnable>>, active: Option<Arc<SerialRunnable>> }
struct SerialRunnable { task: Mutex<Option<Task>> }
/// Original process AsyncTask policy; pool/worker authority remains in shared libcore TPE.
pub struct AsyncTaskExecutor {
    primary: TaskPool, count: Arc<AtomicI32>, rejection_monitor: Monitor,
    backup: Mutex<Option<TaskPool>>, serial_monitor: Monitor, serial: Mutex<SerialState>,
}
impl AsyncTaskExecutor {
    /// Selects the process-wide executors without starting a worker at construction.
    pub fn process_shared() -> Arc<Self> {
        lock_unpoisoned(&PROCESS_EXECUTOR).get_or_insert_with(|| Arc::new(Self::new())).clone()
    }
    fn new() -> Self {
        let count = Arc::new(AtomicI32::new(1));
        #[cfg(native_framework_libcore)]
        let primary = TaskPool::direct_with_rust_factory(
            CORE_POOL_SIZE as i32, MAXIMUM_POOL_SIZE as i32, KEEP_ALIVE_NS, factory(&count))
            .expect("constant pool configuration");
        #[cfg(not(native_framework_libcore))]
        let primary = unsafe { TaskPool::direct_with_named_factory(
            CORE_POOL_SIZE as i32, MAXIMUM_POOL_SIZE as i32, KEEP_ALIVE_NS, factory(&count)) }
            .expect("constant pool configuration");
        Self { primary, count, rejection_monitor: Monitor::new(), backup: Mutex::new(None),
            serial_monitor: Monitor::new(), serial: Mutex::new(SerialState::default()) }
    }
    /// Plain Runnable submission; priority and Binder flush are not imposed on it.
    pub fn execute<F: FnOnce() + Send + 'static>(&self, task: F) -> Result<(), AsyncTaskExecutorError> {
        self.execute_task(Task::raw(task))
    }
    /// Enqueues a Runnable whose original thrown object goes to the Thread worker.
    #[cfg(native_framework_libcore)]
    pub fn execute_fallible<F: FnOnce() -> UncaughtFailure + Send + 'static>(
        &self, task: F,
    ) -> Result<(), AsyncTaskExecutorError> {
        self.execute_task(Task::future_task(move || TaskCompletion::from_failure(task())))
    }

    /// Existing WorkerRunnable body adapter, preserving priority failure and successful flush.
    pub fn execute_async_task<F: FnOnce() + Send + 'static>(&self, task: F) -> Result<(), AsyncTaskExecutorError> {
        self.execute_task(Task::future_task(move || {
            if let Err(error) = set_current_thread_priority(THREAD_PRIORITY_BACKGROUND) {
                return TaskCompletion::Thrown(error.into_uncaught());
            }
            task(); flush_pending_commands(); TaskCompletion::Completed
        }))
    }
    /// SerialExecutor queue/active state under its original recursive monitor.
    pub fn execute_serial<F: FnOnce() + Send + 'static>(self: &Arc<Self>, task: F) -> Result<(), AsyncTaskExecutorError> {
        self.execute_serial_task(Task::raw(task))
    }
    fn execute_serial_task(self: &Arc<Self>, task: Task) -> Result<(), AsyncTaskExecutorError> {
        let _monitor = self.serial_monitor.enter();
        let start = { let mut serial = lock_unpoisoned(&self.serial);
            serial.tasks.push_back(Arc::new(SerialRunnable { task: Mutex::new(Some(task)) }));
            serial.active.is_none() };
        if start { self.schedule_next_serial_result() } else { Ok(()) }
    }
    fn schedule_next_serial_result(self: &Arc<Self>) -> Result<(), AsyncTaskExecutorError> {
        let _monitor = self.serial_monitor.enter();
        let (old, next) = { let mut serial = lock_unpoisoned(&self.serial);
            let next = serial.tasks.pop_front();
            (std::mem::replace(&mut serial.active, next.clone()), next) };
        drop(old);
        let Some(next) = next else { return Ok(()); };
        let executor = self.clone();
        self.execute_task(Task::future_task(move || {
            let task = lock_unpoisoned(&next.task).take().expect("serial Runnable runs once");
            let body = task.run();
            match executor.schedule_next_serial_result() {
                Ok(()) => body,
                Err(error) => {
                    if let TaskCompletion::Thrown(old) = body { unsafe {
                        old.error.destroy.expect("original body release")(old.error.payload);
                    } }
                    match error {
                        AsyncTaskExecutorError::Thrown(error) => TaskCompletion::Thrown(error.into_uncaught()),
                        AsyncTaskExecutorError::ShuttingDown => panic!("AsyncTask AbortPolicy rejection Throwable is not yet implemented"),
                    }
                }
            }
        }))
    }
    fn execute_task(&self, task: Task) -> Result<(), AsyncTaskExecutorError> {
        let task = pool_task(task);
        match offer_task(&self.primary, &task) {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(error) => return Err(AsyncTaskExecutorError::Thrown(unsafe {
                ExecutorException::from_owned(error)
            })),
        }
        crate::native_log_output::warning(crate::native_log_output::MAIN, "AsyncTask", "Exceeded ThreadPoolExecutor pool size");
        let backup = {
            let _monitor = self.rejection_monitor.enter();
            if lock_unpoisoned(&self.backup).is_none() {
                #[cfg(native_framework_libcore)]
                let pool = TaskPool::lbq_with_rust_factory(
                    BACKUP_POOL_SIZE as i32, BACKUP_POOL_SIZE as i32, KEEP_ALIVE_NS, factory(&self.count))
                    .expect("constant backup configuration");
                #[cfg(not(native_framework_libcore))]
                let pool = unsafe { TaskPool::lbq_with_named_factory(
                    BACKUP_POOL_SIZE as i32, BACKUP_POOL_SIZE as i32, KEEP_ALIVE_NS, factory(&self.count)) }
                    .expect("constant backup configuration");
                *lock_unpoisoned(&self.backup) = Some(pool.clone());
                #[cfg(native_framework_libcore)]
                match pool.allow_core_thread_timeout(true) {
                    CoreTimeoutOutcome::Updated => {}
                    CoreTimeoutOutcome::InvalidKeepAlive => panic!("original nonzero keepalive"),
                    CoreTimeoutOutcome::Thrown(error) => {
                        let failure = unsafe { native_handler_runtime::CallbackFailure::from_uncaught(error) };
                        panic!("original nonzero keepalive: {failure:?}");
                    }
                }
                #[cfg(not(native_framework_libcore))]
                pool.allow_core_thread_timeout(true).expect("original nonzero keepalive");
            }
            lock_unpoisoned(&self.backup).as_ref().unwrap().clone()
        };
        match offer_task(&backup, &task) {
            Ok(true) => Ok(()),
            Ok(false) => Err(AsyncTaskExecutorError::ShuttingDown),
            Err(error) => Err(AsyncTaskExecutorError::Thrown(unsafe {
                ExecutorException::from_owned(error)
            })),
        }
    }
}
impl Executor for AsyncTaskExecutor {
    fn execute(&self, task: ExecutorTask) -> Result<(), ExecutorError> {
        AsyncTaskExecutor::execute(self, task).map_err(ExecutorError::from)
    }
}
