// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Paired C boundary into the single process AsyncTask owner.
use super::abi::ForeignTask;
use super::*;
use std::{ffi::c_void, mem::ManuallyDrop};
#[no_mangle]
pub(super) extern "C" fn native_async_task_main_result_handler() -> *const c_void {
    main_result_handler().map(Handler::into_owned_native_handle).unwrap_or(std::ptr::null())
}
struct OwnedTask(ForeignTask);
impl OwnedTask {
    fn run(self) -> TaskCompletion { TaskCompletion::from_failure(unsafe { (self.0.run)(self.0.context) }) }
}
impl Drop for OwnedTask { fn drop(&mut self) { unsafe { (self.0.release)(self.0.context); } } }
#[no_mangle]
extern "C" fn native_async_task_acquire() -> *const c_void { Arc::into_raw(AsyncTaskExecutor::process_shared()).cast() }
#[no_mangle]
unsafe extern "C" fn native_async_task_release(owner: *const c_void) { drop(Arc::from_raw(owner.cast::<AsyncTaskExecutor>())); }

#[no_mangle]
unsafe extern "C" fn native_async_task_submit(owner: *const c_void, task: ForeignTask,
    mode: i32, failure: *mut UncaughtFailure) -> i32 {
    let owner = ManuallyDrop::new(Arc::from_raw(owner.cast::<AsyncTaskExecutor>()));
    let task = OwnedTask(task);
    let result = if mode == 2 { owner.execute_serial_task(Task::future_task(move || task.run())) }
    else { owner.execute_task(Task::future_task(move || {
        if mode == 1 {
            if let Err(error) = set_current_thread_priority(THREAD_PRIORITY_BACKGROUND) {
                return TaskCompletion::Thrown(error.into_uncaught());
            }
        }
        let completion = task.run();
        if mode == 1 && matches!(completion, TaskCompletion::Completed) { flush_pending_commands(); }
        completion
    })) };
    match result {
        Ok(()) => 0,
        Err(AsyncTaskExecutorError::ShuttingDown) => 1,
        Err(AsyncTaskExecutorError::Thrown(error)) => { *failure = error.into_uncaught(); 2 }
    }
}
