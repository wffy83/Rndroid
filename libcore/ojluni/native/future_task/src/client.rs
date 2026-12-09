// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless handle to the original shared FutureTask instance.
#![allow(missing_docs)]
pub use native_future_task_abi::{Callable, Completion, Done, GetOutcome, Runnable, TimeUnit,
    UncaughtFailure, Value};
use native_future_task_abi as abi;
use std::ffi::c_void;

mod get_error;
pub use get_error::GetError;

/// The original shared FutureTask, retained through its provider's owning reference.
#[derive(Clone)]
pub struct FutureTask(abi::OwnedFuture);
impl FutureTask {
    /// Adopts the reference already issued by the actual FutureTask provider.
    pub fn from_owned(task: abi::OwnedFuture) -> Self { Self(task) }

    /// Borrows the shared FutureTask identity while this retained handle remains live.
    pub fn as_ptr(&self) -> *const c_void { self.0.as_ptr() }

    /// Produces the same shared FutureTask reference for an SDK Runnable.
    #[cfg(target_os = "android")]
    pub fn reference(&self) -> native_application_abi::Reference { self.0.reference().clone() }

    /// Transfers the same owned allocation reference, without changing its identity.
    pub fn into_owned(self) -> abi::OwnedFuture { self.0 }

    /// Original FutureTask/Object string, read by its owner rather than inferred
    /// from get() or a cached client-side state.
    pub fn object_to_string(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(out:*mut c_void,text:*const u16,len:usize) {
            *out.cast::<Vec<u16>>() = std::slice::from_raw_parts(text,len).to_vec();
        }
        let mut text=Vec::<u16>::new();
        let error=unsafe{abi::native_future_task_to_string(self.as_ptr(),
            (&mut text as *mut Vec<u16>).cast(),receive)};
        if error.is_null(){Ok(text)}else{Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(error)})}
    }
    /// Original FutureTask(Runnable, result), with the base class's empty done hook.
    /// # Safety
    /// Transfers runnable/result references. Runnable callbacks obey the original ABI's
    /// thread-safe/non-unwinding lifetime contract and their code stays loaded until release.
    pub unsafe fn from_runnable(runnable: Runnable, result: Value) -> Self {
        Self(abi::native_future_task_create_runnable(runnable, result, std::ptr::null()))
    }
    /// Same RunnableAdapter/terminal Future, with the supplying APP resident source.
    /// # Safety
    /// Same ownership contract as from_runnable. The result Value retains its independent
    /// lifetime-only operations under Value's contract; this source protects the Runnable
    /// and its thrown outcome. Scheduled Runnable consumers use the original null result.
    #[cfg(target_os = "android")]
    pub unsafe fn from_runnable_with_source(runnable: Runnable, result: Value,
        source: Option<&native_application_abi::Reference>) -> Self {
        Self(abi::native_future_task_create_runnable(runnable, result,
            source.map_or(std::ptr::null(), |source| source)))
    }

    /// Creates the original FutureTask(Runnable, null) with its callback source.
    #[cfg(target_os = "android")]
    pub fn from_action<F>(action: F, source: &native_application_abi::SharedReference) -> Self
    where F: Fn() -> Result<(), native_handler_runtime::CallbackFailure> + Send + Sync + 'static {
        // API: C:java.util.concurrent.FutureTask#<init>(Runnable,V)
        unsafe extern "C" fn invoke<F>(data: *mut c_void, _: *const c_void) -> Completion
        where F: Fn() -> Result<(), native_handler_runtime::CallbackFailure> {
            let action = unsafe { &*data.cast::<F>() };
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(action))
                .unwrap_or_else(|_| Err(native_handler_runtime::CallbackFailure::new(
                    std::io::Error::other("FutureTask Runnable panicked"))));
            match result {
                Ok(()) => Completion::normal(Value::null()),
                Err(error) => error.into_future_completion(),
            }
        }
        // API: C:java.util.concurrent.FutureTask#<init>(Runnable,V)
        unsafe extern "C" fn release<F>(data: *mut c_void) { drop(unsafe { Box::from_raw(data.cast::<F>()) }); }
        let runnable = Runnable { context: Box::into_raw(Box::new(action)).cast(), invoke: invoke::<F>, release: release::<F> };
        unsafe { Self::from_runnable_with_source(runnable, Value::null(), Some(source.as_reference())) }
    }

    /// The same FutureTask as a shared Runnable on the caller's original Executor.
    #[cfg(target_os = "android")]
    pub fn runnable<'name>(&self, token: native_handler_runtime::CallbackToken, name: &'name [u16])
        -> native_handler_runtime::runnable_abi::SharedRunnable<'name> {
        // API: M:java.util.concurrent.FutureTask#run()
        unsafe extern "C" fn run(data: *const c_void) -> *mut c_void {
            let thread = native_thread_client::Thread::current();
            let outcome = unsafe { abi::native_future_task_run(data, thread.as_ptr()) };
            if outcome.error.payload.is_null() { std::ptr::null_mut() }
            else { unsafe { native_handler_runtime::CallbackFailure::from_uncaught(outcome) }.into_owned_handle() }
        }
        let task = unsafe { native_application_abi::SharedReference::from_owned(self.reference()) };
        unsafe { native_handler_runtime::runnable_abi::SharedRunnable::from_owned(task, token, run, name) }
    }
    /// Original untimed get. Failure retains the original exception and its cause; dropping
    /// the client error releases it in its allocating owner.
    pub fn get(&self) -> Result<Value, GetError> {
        get_error::get_result(unsafe { abi::native_future_task_get(self.0.as_ptr()) })
    }
    /// Original timed get, retaining this same shared Task until return. None is
    /// the original null TimeUnit and fails even if the task has already completed.
    pub fn get_timeout(&self, timeout: i64, unit: Option<TimeUnit>) -> Result<Value, GetError> {
        get_error::timed_result(unsafe {
            abi::native_future_task_get_timed(self.0.as_ptr(), timeout,
                unit.as_ref().map_or(std::ptr::null(), |unit| unit))
        })
    }
    /// The same timed get with TimeUnit.MILLISECONDS and its signed saturating conversion.
    /// Timeout, execution failure, cancellation and interruption retain distinct categories.
    pub fn get_timeout_millis(&self, timeout_ms: i64) -> Result<Value, GetError> {
        self.get_timeout(timeout_ms, Some(TimeUnit::Milliseconds))
    }
    /// # Safety
    /// Both callbacks own their context and obey the paired ABI's lifetime/non-unwind contract.
    pub unsafe fn new(callable: Callable, done: Done) -> Self {
        Self(abi::native_future_task_create(callable, done))
    }
    /// # Safety
    /// Thread is the actual current Thread identity and stays retained through return.
    pub unsafe fn run(&self, thread: *const c_void) -> UncaughtFailure {
        abi::native_future_task_run(self.0.as_ptr(), thread)
    }
    /// Original cancel(false), used by BatteryExternalStatsWorker's delayed sync fields.
    /// Does not interrupt an already-running Callable; cancellation wins the terminal CAS.
    pub fn cancel_without_interrupt(&self) -> Result<bool, UncaughtFailure> {
        match unsafe { abi::native_future_task_cancel_without_interrupt(self.0.as_ptr()) } {
            abi::CancelOutcome::NotCancelled => Ok(false),
            abi::CancelOutcome::Cancelled => Ok(true),
            abi::CancelOutcome::Thrown(failure) => Err(failure),
        }
    }
}
