// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AbstractExecutorService.submit(Runnable) and newTaskFor(Runnable, null).
//! SDK producer callbacks; submit composition and original state live in shared CoreOj.
use super::{ExecuteError, FixedThreadPool, FutureTask, Run, Runnable, Task, UncaughtFailure};
use std::ffi::c_void;
use super::Completion;

// Stateless SDK context belonging to the real Runnable producer. The shared
// Runtime sees only Run/Runnable's existing opaque-context, invoke and release C contract;
// it never interprets a Rust closure/vtable, Context, receiver or APP-specific instance.
enum OwnedTaskContext {
    Runnable(Box<dyn Fn(*const c_void) -> Completion + Send + Sync>),
}
unsafe extern "C" fn run(context: *mut c_void, thread: *const c_void) -> UncaughtFailure {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &*context.cast::<OwnedTaskContext>() {
        OwnedTaskContext::Runnable(body) => {
            // execute(Runnable), unlike submit, does not capture the failure in a Future.
            // Keep the original exception identity/readout; Completion releases its own lease.
            let completion = body(thread);
            completion.clone_failure()
        }
    }));
    match result {
        Ok(failure) => failure,
        Err(_) => native_handler_runtime::CallbackFailure::new(TaskPanic)
            .into_future_completion().clone_failure(),
    }
}
#[derive(Debug)]
struct TaskPanic;
impl std::fmt::Display for TaskPanic {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("NativeBoundary: owned Runnable callback panicked")
    }
}
impl std::error::Error for TaskPanic {}
unsafe extern "C" fn release(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<OwnedTaskContext>()));
}

/// Invoked by a producer's genuine Runnable.run SDK callback. No Runtime state is here.
/// # Safety
/// `context` is this producer's live reference returned by runnable_body, and remains retained
/// throughout the invocation. The callback's APP code/image remains loaded through release.
pub unsafe fn invoke_runnable_body(context: *mut c_void, thread: *const c_void) -> Completion {
    match &*context.cast::<OwnedTaskContext>() {
        OwnedTaskContext::Runnable(body) => body(thread),
    }
}

/// Original producer-owned Runnable body, with the producer's actual Runnable.run callback.
/// No callback code pointer is cast between Completion and UncaughtFailure signatures.
/// # Safety
/// `invoke` is this producer's real Runnable.run C callback and delegates to
/// invoke_runnable_body. The body/callback remain live, Send+Sync and non-unwinding until the
/// existing release operation consumes the context; it is never a foreign Rust ABI object.
pub unsafe fn runnable_body(
    body: Box<dyn Fn(*const c_void) -> Completion + Send + Sync>,
    invoke: unsafe extern "C" fn(*mut c_void, *const c_void) -> Completion,
) -> Runnable {
    Runnable { context: Box::into_raw(Box::new(OwnedTaskContext::Runnable(body))).cast(),
        invoke, release }
}

impl Task {
    /// An original APP Runnable that may run on an executor Thread. The source
    /// keeps the actual enclosing data alive through invocation and release.
    #[cfg(target_os = "android")]
    pub fn from_shared_runnable(
        source: &native_application_abi::SharedReference,
        body: impl Fn() -> Result<(), native_handler_runtime::CallbackFailure> + Send + Sync + 'static,
    ) -> Self {
        // The existing thunk contains panics. APP loader code remains mapped after
        // entry. Only the shared source and Send + Sync closure cross to the worker.
        unsafe {
            let run = thread_runnable_body(Box::new(move |_| match body() {
                Ok(()) => Completion::normal(super::Value::null()),
                Err(error) => error.into_future_completion(),
            }));
            Self::new_with_source(run, Some(source.as_reference()))
        }
    }

    /// Original platform Runnable passed to execute, without a FutureTask wrapper or new
    /// private callback. Only the already-existing SDK run/release operations cross Runtime.
    /// # Safety
    /// Same non-unwinding/current-Thread and body lifetime contract as Task::new.
    pub unsafe fn from_runnable_body(
        body: Box<dyn Fn(*const c_void) -> Completion + Send + Sync>,
    ) -> Self {
        Self::new(thread_runnable_body(body))
    }
}

/// The same original Runnable body used directly by a Thread's run target. This is not a
/// pool, submit/Future policy, or independent executor; it only pairs the existing callbacks.
/// # Safety
/// Transfers the context only on successful Thread construction. On a constructor error the
/// producer must call Run.release once; normal Thread ownership releases it after termination.
pub unsafe fn thread_runnable_body(
    body: Box<dyn Fn(*const c_void) -> Completion + Send + Sync>,
) -> Run {
    Run { context: Box::into_raw(Box::new(OwnedTaskContext::Runnable(body))).cast(), invoke: run, release }
}
impl FixedThreadPool {
    /// Original submit(Runnable): newTaskFor, execute, then return that same FutureTask.
    /// An execute failure propagates; it does not silently complete or cancel the future.
    /// # Safety
    /// Transfers the runnable reference on all paths. Original Thread setup is complete;
    /// producer/client callback images stay loaded while queued/running references exist.
    /// Invocation and release obey Runnable's non-unwinding, thread-safe ABI contract.
    pub unsafe fn submit(&self, runnable: Runnable) -> Result<FutureTask, ExecuteError> {
        match super::abi::native_abstract_executor_service_submit_runnable(self.0.as_ptr(), &runnable) {
            super::abi::SubmitOutcome::Submitted(future)=>Ok(FutureTask::from_owned(future)),
            super::abi::SubmitOutcome::Failed(error)=>Err(ExecuteError(error)),
        }
    }
}
