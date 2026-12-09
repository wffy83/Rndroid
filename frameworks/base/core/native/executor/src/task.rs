// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/AsyncTask.java
//   Copyright (C) 2008 The Android Open Source Project

//! Original AsyncTask WorkerRunnable/finally/finish paired with the shared FutureTask.
//! done constructs the original RuntimeException and retains the original cause identity.
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::native_process_priority;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::task_abi::{Completion, Failure, Run, UncaughtFailure, Value, Work};
#[cfg(native_framework_libcore)]
use crate::native_thread_pool_executor::RunnableTask;
#[cfg(native_framework_libcore)]
use crate::native_future_task::{Callable, Done, FutureTask};
#[cfg(not(native_framework_libcore))]
use native_future_task_client::{Callable, Done, FutureTask};
use native_handler_runtime::{Handler, MessageOptions, TypedEventDispatcher};
use native_throwable_print_abi::{leaf, caused, Cause};
use native_throwable_text_abi::Description;
use std::{ffi::c_void, sync::{Arc, Weak, atomic::{AtomicBool, AtomicI32, Ordering}}};
enum Body {
    Existing(Work),
    Parameters(super::task_abi::ParameterizedWork),
}
impl Body {
    unsafe fn background(&self, _params: &Value) -> Completion { match self {
        Self::Existing(work) => (work.background)(work.context),
        Self::Parameters(work) => (work.background)(work.object.as_ptr(), _params),
    } }
    unsafe fn post(&self, value: &Value) -> UncaughtFailure { match self {
        Self::Existing(work) => (work.post)(work.context, value),
        Self::Parameters(work) => (work.post)(work.object.as_ptr(), value),
    } }
}
impl Drop for Body { fn drop(&mut self) { match self {
    Self::Existing(work) => unsafe { (work.release)(work.context); },
    Self::Parameters(_) => {}, // Its one original subclass Reference drops here.
} } }
struct Task {
    work: Body,
    handler: Handler,
    future: FutureTask,
    invoked: AtomicBool,
    cancelled: AtomicBool,
    status: AtomicI32, // PENDING=0, RUNNING=1, FINISHED=2
    // Original WorkerRunnable.mParams. Its actual Object[] reference is committed
    // at execute's original point and remains retained after the worker completes.
    params: std::sync::Mutex<Value>,
    // Last field: Work.release and FutureTask's result/exception releases must return
    // into resident Framework code before this can release the supplying APP image.
    source: Option<native_application_abi::Reference>,
}
extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
unsafe impl Send for Task {}
unsafe impl Sync for Task {}
// Discard and normal dispatch release the result's foreign callbacks before the Task root.
struct ResultMessage { result: Value, task: Arc<Task> }
struct Results;
impl TypedEventDispatcher<ResultMessage> for Results {
    fn dispatch(&self, _: ResultMessage) {
        unreachable!("AsyncTask results use the Handler's fallible dispatch")
    }
    fn try_dispatch(&self, message: ResultMessage)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        if !message.task.cancelled.load(Ordering::SeqCst) {
            let failure = unsafe { message.task.work.post(&message.result) };
            if !failure.error.payload.is_null() {
                return Err(unsafe {
                    native_handler_runtime::CallbackFailure::from_uncaught(failure)
                });
            }
        } // Both reached subclasses inherit the no-op onCancelled(Result).
        // AsyncTask.finish sets FINISHED only after onPostExecute/onCancelled returns normally.
        message.task.status.store(2, Ordering::SeqCst);
        Ok(())
    }
}
impl Task {
    fn post_result(self: &Arc<Self>, result: Value) {
        // Original Message.sendToTarget ignores Handler's false return when its queue quits.
        let _ = self.handler.typed(Arc::new(Results)).send(
            ResultMessage { task: self.clone(), result }, MessageOptions::default());
    }
}
unsafe extern "C" fn release_weak(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<Weak<Task>>()));
}
unsafe extern "C" fn worker(context: *mut c_void, _: *const c_void) -> Completion {
    let task = (*context.cast::<Weak<Task>>()).upgrade().expect("executing AsyncTask retained");
    task.invoked.store(true, Ordering::SeqCst);
    let result = match native_process_priority::set_current_thread_priority(
        native_handler_runtime::THREAD_PRIORITY_BACKGROUND) {
        Ok(()) => {
            let params = task.params.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            task.work.background(&params)
        },
        Err(error) => Completion::exceptional(error.into_uncaught(), leaf::native_throwable_leaf_retain),
    };
    if result.is_normal() { native_binder_process::flush_pending_commands(); }
    else { task.cancelled.store(true, Ordering::SeqCst); }
    // Actual WorkerRunnable finally, including a failed priority operation before background.
    task.post_result(result.value.clone());
    result
}
unsafe extern "C" fn done(context: *mut c_void, report: *const Completion) -> UncaughtFailure {
    let task = (*context.cast::<Weak<Task>>()).upgrade().expect("executing AsyncTask retained");
    let report = &*report;
    if report.is_cancelled() {
        if !task.invoked.load(Ordering::SeqCst) { task.post_result(Value::null()); }
        UncaughtFailure::success()
    } else if report.is_normal() {
        if !task.invoked.load(Ordering::SeqCst) { task.post_result(report.value.clone()); }
        UncaughtFailure::success()
    } else {
        // Capture only this NEW wrapper here; never recapture the source cause at done().
        let trace = native_stack_trace_capture();
        let description = Description::utf8("java.lang.RuntimeException",
            Some("An error occurred while executing doInBackground()"));
        let complete = description.code() == 0;
        let source = report.clone_failure();
        let root = caused::native_throwable_caused_create(description, trace, Cause {
            context: source.error.payload, release: source.error.destroy,
            describe: source.error.describe, print_stack: source.print_stack,
            readout: source.readout,
        });
        UncaughtFailure { error: Failure { payload: root,
            destroy: Some(caused::native_throwable_caused_release),
            describe: if complete { Some(caused::native_throwable_caused_describe_utf8) } else { None } },
            thread_death: false, print_stack: Some(caused::native_throwable_caused_print),
            readout: native_throwable_print_abi::BorrowedException { context: root,
                operations: native_throwable_print_abi::LocalExceptionReadout { print_no_args: None,
                    describe: if complete { Some(caused::native_throwable_caused_describe_utf8) } else { None },
                    print_stack: Some(caused::native_throwable_caused_print), leaf_view: None,
                    root_view: Some(caused::native_throwable_caused_root_view),
                    get_cause: Some(caused::native_throwable_caused_get_cause),
                    unknown_host: false, dead_system: false,
                    java_error: false, thread_death: false, runtime_exception: true } } }
    }
}
unsafe extern "C" fn run(context: *mut c_void, thread: *const c_void) -> UncaughtFailure {
    (*context.cast::<Task>()).future.run(thread)
}
unsafe extern "C" fn release(context: *mut c_void) { drop(Arc::from_raw(context.cast::<Task>())); }
unsafe extern "C" fn absent_run(_: *mut c_void, _: *const c_void) -> UncaughtFailure {
    unreachable!("absent AsyncTask is not executable")
}
unsafe extern "C" fn absent_release(_: *mut c_void) {}
/// Prepares the original AsyncTask subclass for submission to its selected executor.
///
/// # Safety
/// Work transfers its original subclass reference and non-unwinding callbacks.
/// A present source is the same component lease borrowed for construction.
/// The executor consumes the returned original task reference.
unsafe fn prepare_for_executor(work: Work) -> Option<Arc<Task>> {
    // Capture even when main Handler construction is rejected: Work.release itself can
    // otherwise release the final APP/image reference while still executing APP code.
    let source = work.source.as_ref().cloned();
    let handler = match super::main_result_handler() {
        Some(handler) => handler,
        None => {
            (work.release)(work.context);
            return None;
        }
    };
    let task = construct(Body::Existing(work), handler, source);
    // The actual consumer constructs and immediately executeOnExecutor(null): default
    // onPreExecute is empty. Submission failure leaves the task RUNNING, as in AOSP.
    task.status.store(1, Ordering::SeqCst);
    Some(task)
}

#[cfg(native_framework_libcore)]
impl native_thread_client::RustRun for Task {
    unsafe fn run(&self, thread: *const c_void) -> UncaughtFailure {
        self.future.run(thread)
    }
}

/// Prepares the original AsyncTask for a same-platform explicit executor.
/// # Safety
/// Work transfers its actual subclass reference and non-unwinding callbacks.
/// A present source remains the original component lease during construction.
#[cfg(native_framework_libcore)]
pub unsafe fn prepare_runnable(work: Work) -> Option<RunnableTask> {
    prepare_for_executor(work).map(|task| RunnableTask::new(task))
}


/// # Safety
/// Same original Work and ownership contract as the executor entry above.
#[no_mangle]
pub unsafe extern "C" fn native_async_task_for_executor(work: Work) -> Run {
    match prepare_for_executor(work) {
        Some(task) => Run { context: Arc::into_raw(task).cast_mut().cast(), invoke: run, release },
        None => Run { context: std::ptr::null_mut(), invoke: absent_run, release: absent_release },
    }
}

unsafe fn construct(work: Body, handler: Handler,
    source: Option<native_application_abi::Reference>) -> Arc<Task> {
    Arc::new_cyclic(|weak: &Weak<Task>| {
        let future = FutureTask::new(
            Callable { context: Box::into_raw(Box::new(weak.clone())).cast(), invoke: worker, release: release_weak },
            Done { context: Box::into_raw(Box::new(weak.clone())).cast(), invoke: done, release: release_weak });
        Task { work, handler, future, invoked: AtomicBool::new(false),
            cancelled: AtomicBool::new(false), status: AtomicI32::new(0),
            params: std::sync::Mutex::new(Value::null()), source }
    })
}

// API: C:android.os.AsyncTask#<init>()
unsafe extern "C" fn retain_sdk_task(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Task>());
}
// API: C:android.os.AsyncTask#<init>()
unsafe extern "C" fn release_sdk_task(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Task>()));
}

/// Original AsyncTask() constructor, retaining this subclass and its resident image root.
/// # Safety
/// Work transfers one actual immutable/thread-safe subclass reference; its callbacks
/// cannot unwind. source is null or a live whole component reference through construction.
/// output is writable; success transfers one original Task reference.
// API: C:android.os.AsyncTask#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_async_task_sdk_new(work: super::task_abi::ParameterizedWork,
    output: *mut native_application_abi::Reference) -> *mut c_void {
    let source = work.source.as_ref().cloned();
    let work = Body::Parameters(work);
    // Original class initialization creates its executors without starting a worker.
    let _executor = super::AsyncTaskExecutor::process_shared();
    let Some(handler) = super::main_result_handler() else {
        drop(work); // The resident source still protects subclass release's return.
        return native_throwable_sdk::null_pointer_failure().into_owned_handle();
    };
    let task = construct(work, handler, source);
    output.write(unsafe { native_application_abi::Reference::from_raw_parts( Arc::into_raw(task).cast(),
        retain_sdk_task, release_sdk_task ) });
    std::ptr::null_mut()
}

/// Original execute(params): RUNNING, inherited empty onPreExecute, parameter commit,
/// then same process SerialExecutor submission. A failed submit does not roll back fields.
/// # Safety
/// task is the retained original constructor-issued object. params is null or borrows
/// the actual immutable Object[] reference, including its resident lifetime operations.
// API: M:android.os.AsyncTask#execute(Params...)
#[no_mangle]
pub unsafe extern "C" fn native_async_task_sdk_execute(task: *const c_void, params: *const Value)
    -> *mut c_void {
    let executor = super::AsyncTaskExecutor::process_shared(); // Original volatile default executor read.
    let task = std::mem::ManuallyDrop::new(Arc::from_raw(task.cast::<Task>()));
    let status = task.status.load(Ordering::SeqCst);
    if status != 0 {
        let text = if status == 1 { "Cannot execute task: the task is already running." }
            else { "Cannot execute task: the task has already been executed (a task can be executed only once)" };
        return native_throwable_sdk::illegal_state_message(
            Some(&text.to_utf16_vec())).into_owned_handle();
    }
    task.status.store(1, Ordering::SeqCst);
    // TargetPackageInfoGetterTask inherits the original empty onPreExecute.
    let old = std::mem::replace(&mut *task.params.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner),
        params.as_ref().map_or_else(Value::null, Clone::clone));
    drop(old);
    let submitted = Arc::clone(&task);
    match executor.execute_serial_task(super::Task::future_task(move || {
        let thread = native_thread_client::Thread::current();
        super::TaskCompletion::from_failure(submitted.future.run(thread.as_ptr()))
    })) {
        Ok(()) => std::ptr::null_mut(),
        Err(super::AsyncTaskExecutorError::Thrown(error)) => {
            native_handler_runtime::CallbackFailure::from_uncaught(error.into_uncaught()).into_owned_handle()
        },
        Err(super::AsyncTaskExecutorError::ShuttingDown) => native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "Native AsyncTask explicit test shutdown rejection is not paired"))
            .into_owned_handle(),
    }
}
