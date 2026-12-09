// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure API SDK; no JobServiceEngine, Binder CLASS, Handler queue or Job state is copied here.
pub use native_job_service_sdk_abi::{JobParametersReference, JobServiceReference, JobServiceVirtualReference};
use native_application_abi::SourceBinding;
use native_handler_runtime::CallbackFailure;
use native_persistable_bundle_client::PersistableBundle;
use std::{ffi::c_void, mem::MaybeUninit};

extern "C" {
    fn native_job_service_sdk_new(virtuals: *const JobServiceVirtualReference,
        source: *const SourceBinding, class_name: *const u16, class_name_len: usize,
        output: *mut JobServiceReference) -> *mut c_void;
}
fn result(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

/// The original superclass instance in Framework, not an APP JobService implementation.
pub struct JobService(JobServiceReference);
impl JobService {
    /// Original superclass construction with only weak inward subclass/source metadata.
    pub fn new(virtuals: &JobServiceVirtualReference, source: &SourceBinding,
        class_name: &[u16]) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        result(unsafe { native_job_service_sdk_new(virtuals, source, class_name.as_ptr(),
            class_name.len(), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { output.assume_init() }))
    }
    /// Original final onBind ignores Intent and lazily creates its one same-main-Looper engine.
    pub fn on_bind(&self) -> Result<binder::SpIBinder, CallbackFailure> {
        let mut output = std::ptr::null_mut();
        result(unsafe { (self.0.on_bind)(self.0.object.as_ptr(), &mut output) })?;
        unsafe { binder::unstable_api::new_spibinder(output.cast()) }
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "JobService owner omitted its nonnull onBind Binder")))
    }
}

/// One retained API view of the exact parameter object received from the original engine.
#[derive(Clone)]
pub struct JobParameters(JobParametersReference);
impl JobParameters {
    /// Callback borrows this same resident-owner view; a clone retains the actual allocation.
    pub fn from_borrowed(reference: &JobParametersReference) -> Self { Self(reference.clone()) }
    /// Original JobParameters.getJobId.
    pub fn job_id(&self) -> i32 { unsafe { (self.0.job_id)(self.0.object.as_ptr()) } }
    /// Original getExtras, retaining the SAME shared PersistableBundle owner.
    pub fn extras(&self) -> PersistableBundle {
        let mut output = MaybeUninit::uninit();
        unsafe { (self.0.extras)(self.0.object.as_ptr(), output.as_mut_ptr()); }
        let reference = unsafe { output.assume_init() };
        unsafe { PersistableBundle::from_borrowed_reference(&reference) }
            .expect("JobParameters owner returned its original PersistableBundle")
    }
}
