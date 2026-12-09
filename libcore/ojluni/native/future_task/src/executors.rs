// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Executors.RunnableAdapter used by FutureTask(Runnable, result). No executor/queue state.
use native_future_task_abi::{Callable, Completion, Done, OwnedFuture, Runnable, UncaughtFailure, Value};
use std::ffi::c_void;
struct RunnableAdapter {
    task: Runnable,
    result: Value,
    // Field release follows the foreign Runnable release and the independently owned result.
    source: Option<native_application_abi::Reference>,
}
impl Drop for RunnableAdapter {
    fn drop(&mut self) {
        debug_assert!(cfg!(native_core_shared_owners) || self.source.is_none());
        unsafe { (self.task.release)(self.task.context); }
    }
}
unsafe extern "C" fn call(context: *mut c_void, thread: *const c_void) -> Completion {
    let adapter = &*context.cast::<RunnableAdapter>();
    let outcome = (adapter.task.invoke)(adapter.task.context, thread);
    if outcome.is_normal() { return Completion::normal(adapter.result.clone()); }
    outcome
}
unsafe extern "C" fn release(context: *mut c_void) {
    drop(Box::from_raw(context.cast::<RunnableAdapter>()));
}
unsafe extern "C" fn done(_: *mut c_void, _: *const Completion) -> UncaughtFailure {
    UncaughtFailure::success()
}
unsafe extern "C" fn release_done(_: *mut c_void) {}
impl super::FutureTask {
    /// # Safety
    /// The Runnable and value are transferred, and the callbacks obey their lifetime contract.
    pub(crate) unsafe fn from_runnable(task: Runnable, result: Value,
        source: Option<native_application_abi::Reference>) -> Self {
        let context = Box::into_raw(Box::new(RunnableAdapter { task, result, source })).cast();
        Self::new(Callable { context, invoke: call, release },
            Done { context: std::ptr::null_mut(), invoke: done, release: release_done })
    }
}

/// # Safety
/// Transfers both references; callbacks are thread-safe, non-unwinding and remain loaded.
/// Runnable is structurally non-null on this typed constructor boundary.
// API: C:java.util.concurrent.FutureTask#<init>(Runnable,V)
#[no_mangle]
pub unsafe extern "C" fn native_future_task_create_runnable(task: Runnable, result: Value,
    source: *const native_application_abi::Reference) -> OwnedFuture {
    super::FutureTask::from_runnable(task, result, source.as_ref().cloned()).into_owned()
}
