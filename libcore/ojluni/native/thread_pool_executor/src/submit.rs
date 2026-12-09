// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AbstractExecutorService.submit and the actual queued Runnable's
//! Object projection. Pool/Future state remains in its existing shared owner.
#[cfg(native_framework_libcore)]
use crate::native_thread_pool_executor_abi;
use super::*;
use native_handler_runtime::CallbackFailure;
use native_thread_pool_executor_abi::SubmitOutcome;

impl Task {
    pub(super) unsafe fn object_to_string(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        match self {
            Self::Future(future) => {
                #[cfg(all(native_core_shared_owners, not(native_framework_libcore)))]
                { crate::native_future_task::object_to_string(future.as_ptr()).map(Some) }
                #[cfg(any(native_framework_libcore, not(native_core_shared_owners)))]
                { future.object_to_string().map(Some) }
            },
            Self::Sdk { original: Some(original), .. } => {
                // API: M:java.lang.Object#toString()
                unsafe extern "C" fn receive(out:*mut c_void,text:*const u16,len:usize) {
                    *out.cast::<Option<Vec<u16>>>()=Some(std::slice::from_raw_parts(text,len).to_vec());
                }
                let mut text=None::<Vec<u16>>;
                let error=(original.to_string)(original.instance.as_ptr(),
                    (&mut text as *mut Option<Vec<u16>>).cast(),receive);
                if error.is_null(){return Ok(text);}
                let error=CallbackFailure::from_owned_handle(error);
                Err(error)
            },
            #[cfg(native_core_shared_owners)]
            Self::Rust(body) => body.object_to_string_utf16().map(Some),
            _ => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Original Runnable object formatter is not provided"))),
        }
    }
}

/// Original Object.toString on the same Runnable returned by shutdownNow.
/// # Safety
/// Task is retained, and emit borrows its returned String only through this call.
// API: M:java.lang.Object#toString()
#[no_mangle]
pub unsafe extern "C" fn native_thread_pool_task_to_string(task:*const c_void,out:*mut c_void,
    emit:unsafe extern "C" fn(*mut c_void,*const u16,usize))->*mut c_void {
    match (*task.cast::<Task>()).object_to_string() {
        Ok(Some(text))=>{emit(out,text.as_ptr(),text.len());std::ptr::null_mut()},
        Ok(None)=>std::ptr::null_mut(),Err(error)=>error.into_owned_handle(),
    }
}

/// Same original newTaskFor -> execute -> Future return, in shared CoreOj.
/// # Safety
/// Pool is retained. A nonnull Runnable transfers its one producer reference;
/// callbacks and their owning code satisfy the existing Runnable contract.
// API: M:java.util.concurrent.AbstractExecutorService#submit(Runnable)
#[no_mangle]
pub unsafe extern "C" fn native_abstract_executor_service_submit_runnable(pool:*const c_void,
    runnable:*const native_future_task_abi::Runnable)->SubmitOutcome {
    if runnable.is_null() {
        let error=native_throwable_sdk::null_pointer_failure();
        return SubmitOutcome::Failed(Outcome::Thrown(error.into_future_completion().clone_failure()));
    }
    let runnable = std::ptr::read(runnable);
    #[cfg(native_framework_libcore)]
    let future = FutureTask::from_runnable(runnable, Value::null(), None);
    #[cfg(not(native_framework_libcore))]
    let future = FutureTask::from_runnable(runnable, native_future_task_abi::Value::null());
    let task=Arc::new(Task::Future(future.clone()));
    let pool = ManuallyDrop::new(Arc::from_raw(pool.cast::<Pool>()));
    match pool.execute_runnable(&task) {
        Outcome::Accepted=>SubmitOutcome::Submitted(future.into_owned()),
        other=>SubmitOutcome::Failed(other),
    }
}
