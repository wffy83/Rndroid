// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Context.getSystemService(JobScheduler) and the SAME original JobSchedulerImpl API view.
use super::super::{NativeApplicationContext, NativeContextJobScheduler};
use native_application_abi::Reference;
use native_application_abi::JobSchedulerReference;
use crate::native_job_info::JobInfo;
use std::{ffi::c_void, sync::Arc};

// API: M:android.content.Context#getSystemService(String)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<NativeContextJobScheduler>());
}
// API: M:android.content.Context#getSystemService(String)
unsafe extern "C" fn release(data: *const c_void) {
    Arc::decrement_strong_count(data.cast::<NativeContextJobScheduler>());
}
// API: M:android.app.job.JobScheduler#getPendingJob(int)
unsafe extern "C" fn get_pending_job(data: *const c_void, id: i32, output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const c_void)) -> *mut c_void {
    match (*data.cast::<NativeContextJobScheduler>()).client().get_pending_job(id) {
        Ok(job) => {
            receive(output, job.as_ref().map_or(std::ptr::null(),
                JobInfo::as_owner_reference));
            std::ptr::null_mut()
        },
        Err(error) => error.into_callback_failure().into_owned_handle(),
    }
}
// API: M:android.app.job.JobScheduler#schedule(android.app.job.JobInfo)
unsafe extern "C" fn schedule(data: *const c_void, job: *const c_void,
    output: *mut i32) -> *mut c_void {
    let result = JobInfo::retain_from_borrowed(job)
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
        .and_then(|job| (*data.cast::<NativeContextJobScheduler>()).client()
            .schedule(&job).map_err(crate::native_job_scheduler_client::Error::into_callback_failure));
    match result {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}

/// Original Context CachedServiceFetcher; null service remains null, not a fabricated manager.
/// # Safety
/// context is a live original SDK ContextImpl, outputs are writable for this synchronous call.
// API: M:android.content.Context#getSystemService(String)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_context_job_scheduler(context: *const c_void,
    present: *mut bool, output: *mut JobSchedulerReference) -> *mut c_void {
    let result = (*context.cast::<NativeApplicationContext>()).job_scheduler();
    match result {
        Ok(Some(manager)) => {
            output.write(JobSchedulerReference { object: unsafe { Reference::from_raw_parts(
                Arc::into_raw(Arc::new(manager)).cast(), retain, release ) },
                get_pending_job, schedule });
            present.write(true); std::ptr::null_mut()
        },
        Ok(None) => { present.write(false); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
