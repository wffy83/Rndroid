// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original JobService superclass API projection; its lazy Engine remains Framework-owned.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_job_service_client::{JobParameters, JobServiceCallbacks, JobServiceEngine};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_handler_runtime::{CallbackFailure, Looper};
use native_job_service_sdk_abi::{JobParametersReference, JobServiceReference, JobServiceVirtualReference};
use once_cell::sync::OnceCell;
use std::{ffi::c_void, sync::Arc};

struct JobService {
    virtuals: JobServiceVirtualReference,
    source: SourceBinding,
    class_name: Vec<u16>,
    engine: OnceCell<Arc<JobServiceEngine>>,
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
impl JobServiceCallbacks for JobService {
    fn callback_target_root(&self) -> Result<Option<SharedReference>, CallbackFailure> {
        let mut target = std::mem::MaybeUninit::uninit();
        if unsafe { (self.virtuals.acquire_target)(self.virtuals.object.as_ptr(), target.as_mut_ptr()) } {
            Ok(Some(unsafe { target.assume_init() }))
        } else { Err(boundary("JobService subclass retired before callback acceptance")) }
    }
    fn on_start_job(self: Arc<Self>, params: JobParameters) -> Result<bool, CallbackFailure> {
        let view: JobParametersReference = params.sdk_reference();
        let mut ongoing = false;
        let failure = unsafe { (self.virtuals.on_start_job)(self.virtuals.object.as_ptr(),
            &view, &mut ongoing) };
        if failure.is_null() { Ok(ongoing) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    fn on_stop_job(&self, params: JobParameters) -> Result<bool, CallbackFailure> {
        let view = params.sdk_reference();
        let mut reschedule = false;
        let failure = unsafe { (self.virtuals.on_stop_job)(self.virtuals.object.as_ptr(),
            &view, &mut reschedule) };
        if failure.is_null() { Ok(reschedule) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    fn on_network_changed(&self, _params: JobParameters) -> Result<(), CallbackFailure> {
        // Original JobService default body: exact concrete class, no params getter call.
        let mut message: Vec<u16> = "onNetworkChanged() not implemented in ".to_utf16_vec();
        message.extend_from_slice(&self.class_name);
        message.extend(". Must override in a subclass.".encode_utf16());
        crate::native_log_output::warning_nullable(crate::native_log_output::MAIN,
            Some(&"JobService".to_utf16_vec()), Some(&message))?;
        Ok(())
    }
}
// API: C:android.app.job.JobService#<init>()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<JobService>());
}
// API: C:android.app.job.JobService#<init>()
unsafe extern "C" fn release(data: *const c_void) {
    Arc::decrement_strong_count(data.cast::<JobService>());
}
// API: M:android.app.job.JobService#onBind(android.content.Intent)
unsafe extern "C" fn on_bind(data: *const c_void, output: *mut *mut c_void) -> *mut c_void {
    let service = std::mem::ManuallyDrop::new(Arc::from_raw(data.cast::<JobService>()));
    let result = (|| {
        let engine = service.engine.get_or_try_init(|| {
            let main = Looper::main_handler().ok_or_else(|| boundary("JobService main Looper is absent"))?;
            let callbacks: Arc<JobService> = Arc::clone(&service);
            let callbacks: Arc<dyn JobServiceCallbacks> = callbacks;
            Ok::<_, CallbackFailure>(JobServiceEngine::new_with_source(&main,
                Arc::downgrade(&callbacks), Some(service.source.clone())))
        })?;
        use binder::unstable_api::AsNative;
        let mut endpoint = engine.binder();
        let raw = endpoint.as_native_mut();
        unsafe { AIBinder_incStrong(raw.cast()); output.write(raw.cast()); }
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
extern "C" { fn AIBinder_incStrong(binder: *mut binder::unstable_api::AIBinder); }

/// Original superclass allocation before subclass body/attach; no Engine or escaping roots yet.
/// # Safety
/// Inputs are live borrowed SDK metadata; output is writable and uninitialized.
// API: C:android.app.job.JobService#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_job_service_sdk_new(virtuals: *const JobServiceVirtualReference,
    source: *const SourceBinding, class_name: *const u16, class_name_len: usize,
    output: *mut JobServiceReference) -> *mut c_void {
    let result = (|| {
        let virtuals = virtuals.as_ref().ok_or_else(|| boundary("JobService subclass metadata is absent"))?;
        let source = source.as_ref().ok_or_else(|| boundary("JobService code-source metadata is absent"))?;
        if output.is_null() || (class_name_len != 0 && class_name.is_null()) {
            return Err(boundary("JobService SDK constructor argument is invalid"));
        }
        let name = if class_name_len == 0 { &[] } else {
            std::slice::from_raw_parts(class_name, class_name_len) };
        let service = Arc::new(JobService { virtuals: virtuals.clone(), source: source.clone(),
            class_name: name.to_vec(), engine: OnceCell::new() });
        output.write(JobServiceReference { object: unsafe { SharedReference::from_owned(
            Reference::from_raw_parts(Arc::into_raw(service).cast(), retain, release),
        ) }, on_bind });
        Ok::<(), CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
