// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure JobScheduler APIs on the original Context-cached Framework manager.
pub use native_application_abi::JobSchedulerReference;
use native_handler_runtime::CallbackFailure;
use native_job_info_client::JobInfo;
use std::ffi::c_void;

/// Same manager lease, with original public remote-failure defaults in its Framework owner.
pub struct JobScheduler(/// Same original issuer-owned manager capability.
    pub JobSchedulerReference);
impl JobScheduler {
    /// Looks up the original Context-cached JobScheduler.
    pub fn from_context(context: &native_context_sdk::Context) -> Result<Option<Self>, CallbackFailure> {
        extern "C" {
            fn native_context_sdk_context_job_scheduler(context: *const c_void, present: *mut bool,
                output: *mut JobSchedulerReference) -> *mut c_void;
        }
        let mut present = false;
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe {
            native_context_sdk_context_job_scheduler(context.as_abi().object.as_ptr(),
                &mut present, output.as_mut_ptr())
        };
        if !failure.is_null() {
            return Err(unsafe { CallbackFailure::from_owned_handle(failure) });
        }
        Ok(present.then(|| Self(unsafe { output.assume_init() })))
    }
    /// Original getPendingJob, retaining only the returned SAME JobInfo.
    pub fn get_pending_job(&self, id: i32) -> Result<Option<JobInfo>, CallbackFailure> {
        // API: M:android.app.job.JobScheduler#getPendingJob(int)
        unsafe extern "C" fn receive(output: *mut c_void, job: *const c_void) {
            *output.cast::<Option<JobInfo>>() = JobInfo::retain_from_borrowed(job);
        }
        let mut output = None;
        let failure = unsafe { (self.0.get_pending_job)(self.0.object.as_ptr(), id,
            (&mut output as *mut Option<JobInfo>).cast(), receive) };
        if failure.is_null() { Ok(output) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    /// Original schedule, with the actual JobInfo object and unchanged integer result.
    pub fn schedule(&self, job: &JobInfo) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        let failure = unsafe { (self.0.schedule)(self.0.object.as_ptr(),
            job.as_owner_reference(), &mut output) };
        if failure.is_null() { Ok(output) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
