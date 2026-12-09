// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Typed SDK calls using the original Thread and executor owners.
use super::{Completion, ExecuteError, FactoryOutcome, InvalidCoreSize, InvalidPoolConfiguration,
    Run, Runnable, ScheduledThreadPool, SingleThreadExecutor, ThreadFactory, ThreadTarget,
    UncaughtFailure, Value};
use native_application_abi::{DeclaredReferenceClass, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_thread_client::{ConstructionError, DispatchResult, Failure, Thread, UncaughtHandler};
use native_throwable_sdk::FailureThrowable;
use std::{ffi::c_void, panic::{catch_unwind, AssertUnwindSafe}};

fn callback<T>(operation: impl FnOnce() -> Result<T, CallbackFailure>) -> Result<T, CallbackFailure> {
    catch_unwind(AssertUnwindSafe(operation)).unwrap_or_else(|_| {
        Err(CallbackFailure::new(std::io::Error::other("Thread callback panicked")))
    })
}

fn original_failure(error: CallbackFailure) -> UncaughtFailure {
    error.uncaught().unwrap_or_else(|| error.into_future_completion().clone_failure())
}

/// Constructs a Thread whose factory setup runs before dispatching its same Worker.
pub fn new_thread_with_setup<F>(name: &[u16], stack_size: i64, source: &SharedReference,
    worker: ThreadTarget, before: F) -> Result<Thread, ConstructionError>
where F: Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static {
    struct Target<F> { before: F, worker: ThreadTarget }

    // API: M:java.lang.Runnable#run()
    unsafe extern "C" fn run<F>(context: *mut c_void, thread: *const c_void) -> UncaughtFailure
    where F: Fn() -> Result<(), CallbackFailure> {
        let target = unsafe { &*context.cast::<Target<F>>() };
        if let Err(error) = callback(|| (target.before)()) { return original_failure(error); }
        let worker = target.worker.as_raw();
        unsafe { (worker.invoke)(worker.context, thread) }
    }

    let target = unsafe { ThreadTarget::from_raw(Run {
        context: Box::into_raw(Box::new(Target { before, worker })).cast(),
        invoke: run::<F>, release: release_runnable::<Target<F>>,
    }) };
    Thread::with_target(name, stack_size, target, Some(source))
}

// API: M:java.lang.Runnable#run()
unsafe extern "C" fn release_runnable<T>(context: *mut c_void) {
    drop(unsafe { Box::from_raw(context.cast::<T>()) });
}

fn factory<F>(callback_body: F) -> ThreadFactory
where F: Fn(ThreadTarget) -> Result<Thread, CallbackFailure> + Send + Sync + 'static {
    // API: M:java.util.concurrent.ThreadFactory#newThread(Runnable)
    unsafe extern "C" fn new_thread<F>(context: *mut c_void, worker: ThreadTarget) -> FactoryOutcome
    where F: Fn(ThreadTarget) -> Result<Thread, CallbackFailure> {
        match callback(|| unsafe { (&*context.cast::<F>())(worker) }) {
            Ok(thread) => FactoryOutcome::Constructed(thread.into_raw()),
            Err(error) => FactoryOutcome::Thrown(original_failure(error)),
        }
    }

    // API: M:java.util.concurrent.ThreadFactory#newThread(Runnable)
    unsafe extern "C" fn release_factory<F>(context: *mut c_void) {
        drop(unsafe { Box::from_raw(context.cast::<F>()) });
    }

    ThreadFactory { context: Box::into_raw(Box::new(callback_body)).cast(),
        new_thread: new_thread::<F>, release: release_factory::<F> }
}

impl SingleThreadExecutor {
    /// The original lazy executor with its declared ThreadFactory and supplying source.
    pub fn with_thread_factory<F>(source: &SharedReference, callback: F) -> Result<Self, InvalidPoolConfiguration>
    where F: Fn(ThreadTarget) -> Result<Thread, CallbackFailure> + Send + Sync + 'static {
        unsafe { Self::new_with_factory_source(factory(callback), source.as_reference()) }
    }
}
impl ScheduledThreadPool {
    /// The original lazy scheduled pool with its declared ThreadFactory.
    pub fn with_thread_factory<F>(core: i32, source: &SharedReference, callback: F) -> Result<Self, InvalidCoreSize>
    where F: Fn(ThreadTarget) -> Result<Thread, CallbackFailure> + Send + Sync + 'static {
        unsafe { Self::new_with_factory_source(core, factory(callback), Some(source.as_reference())) }
    }

    /// Executes the original Runnable through its scheduled FutureTask.
    pub fn execute_runnable<F>(&self, source: &SharedReference, body: F) -> Result<(), ExecuteError>
    where F: Fn() -> Result<(), CallbackFailure> + Send + Sync + 'static {
        // API: M:java.lang.Runnable#run()
        unsafe extern "C" fn run<F>(context: *mut c_void, _: *const c_void) -> Completion
        where F: Fn() -> Result<(), CallbackFailure> {
            match callback(|| unsafe { (&*context.cast::<F>())() }) {
                Ok(()) => Completion::normal(Value::null()),
                Err(error) => error.into_future_completion(),
            }
        }

        let runnable = Runnable { context: Box::into_raw(Box::new(body)).cast(),
            invoke: run::<F>, release: release_runnable::<F> };
        unsafe { self.execute_with_source(runnable, Some(source.as_reference())) }
    }
}

/// Installs the original Thread's handler, with the same borrowed failing Thread and Throwable.
pub fn set_uncaught_exception_handler<F>(thread: &Thread, source: &SharedReference,
    class: &'static DeclaredReferenceClass, class_name: Vec<u16>, handler: F)
where F: Fn(Option<&Thread>, &FailureThrowable<'_>) -> Result<(), CallbackFailure> + Send + Sync + 'static {
    struct Handler<F> { class_name: Vec<u16>, body: F }

    // API: M:java.lang.Thread.UncaughtExceptionHandler#uncaughtException(Thread,Throwable)
    unsafe extern "C" fn invoke<F>(context: *mut c_void, thread: *const c_void,
        error: *const UncaughtFailure) -> DispatchResult
    where F: Fn(Option<&Thread>, &FailureThrowable<'_>) -> Result<(), CallbackFailure> {
        let handler = unsafe { &*context.cast::<Handler<F>>() };
        let throwable = unsafe { FailureThrowable::from_uncaught(&*error) };
        let thread = (!thread.is_null()).then(|| unsafe { Thread::acquire(thread) });
        DispatchResult::Handler(match callback(|| (handler.body)(thread.as_ref(), &throwable)) {
            Ok(()) => Failure::success(),
            Err(error) => error.into_future_completion().clone_failure().error,
        })
    }

    // API: M:java.lang.Thread.UncaughtExceptionHandler#uncaughtException(Thread,Throwable)
    unsafe extern "C" fn release_handler<F>(context: *mut c_void) {
        drop(unsafe { Box::from_raw(context.cast::<Handler<F>>()) });
    }

    let state = Box::new(Handler { class_name, body: handler });
    let descriptor = UncaughtHandler { class: class.identity(),
        class_name: state.class_name.as_ptr(), class_name_length: state.class_name.len(),
        context: Box::into_raw(state).cast(), invoke: invoke::<F>, release: release_handler::<F> };
    unsafe { thread.set_uncaught_handler_with_source(Some(descriptor), Some(source.as_reference())) };
}

/// Transfers the original thrown constructor exception when its producer supplies one.
pub fn thread_construction_failure(error: ConstructionError,
    unavailable: impl FnOnce(ConstructionError) -> CallbackFailure) -> CallbackFailure {
    match error.uncaught() {
        Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
        None => unavailable(error),
    }
}
