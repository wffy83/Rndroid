// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Opaque references to framework-jobscheduler's one JobInfo implementation.
//! This client contains neither JobInfo validation nor a scheduling implementation.
#![allow(missing_docs)]

use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative};
use native_network_request_client::NetworkRequest;
use native_persistable_bundle_client::PersistableBundle;
use std::{ffi::c_void, fmt, ptr::NonNull};

type Text = unsafe extern "C" fn(*mut c_void, *const u8, usize, bool);
extern "C" {
    fn native_job_info_error_read(
        value: *const c_void,
        kind: *mut i32,
        status: *mut i32,
        context: *mut c_void,
        emit: Text,
    );
    fn native_job_info_error_release(value: *mut c_void);
    fn native_job_info_builder_new(
        id: i32,
        package: *const u8,
        package_len: usize,
        class: *const u8,
        class_len: usize,
    ) -> *mut c_void;
    fn native_job_info_builder_release(builder: *mut c_void);
    fn native_job_info_builder_extras(builder: *mut c_void, extras: *const c_void);
    fn native_job_info_builder_network(builder: *mut c_void, network: *const c_void);
    fn native_job_info_builder_scalar(
        builder: *mut c_void,
        operation: i32,
        value: i64,
        extra: i64,
    ) -> *mut c_void;
    fn native_job_info_builder_periodic(
        builder: *mut c_void,
        interval: i64,
        flex: i64,
    ) -> *mut c_void;
    fn native_job_info_builder_backoff(
        builder: *mut c_void,
        delay: i64,
        policy: i32,
    ) -> *mut c_void;
    fn native_job_info_builder_build(
        builder: *const c_void,
        prefetch: bool,
        negative: bool,
        output: *mut *const c_void,
        original_failure: *mut *mut c_void,
    ) -> *mut c_void;
    fn native_job_info_retain(job: *const c_void);
    fn native_job_info_release(job: *const c_void);
    fn native_job_info_service(job: *const c_void, class: bool, context: *mut c_void, emit: Text);
    fn native_job_info_extras(job: *const c_void) -> *const c_void;
    fn native_job_info_network(job: *const c_void) -> *const c_void;
    fn native_job_info_read(parcel: *mut c_void, output: *mut *const c_void) -> *mut c_void;
    fn native_job_info_write(job: *const c_void, parcel: *mut c_void) -> *mut c_void;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ErrorKind {
    Parcel,
    IllegalArgument,
    NullPointer,
    MissingOwner,
}
/// Error remains with its original JobInfo/Connectivity producer until released.
pub struct Error {
    legacy: Option<NonNull<c_void>>,
    original: Option<native_handler_runtime::CallbackFailure>,
}
unsafe impl Send for Error {}
unsafe impl Sync for Error {}
// API: M:android.app.job.JobInfo.Builder#build(), M:android.app.job.JobInfo#getService()
unsafe extern "C" fn receive_text(
    context: *mut c_void,
    bytes: *const u8,
    size: usize,
    present: bool,
) {
    *context.cast::<Option<String>>() = present
        .then(|| std::str::from_utf8_unchecked(std::slice::from_raw_parts(bytes, size)).to_owned());
}
impl Error {
    /// Original completion is not a fabricated legacy kind/status/message.
    pub fn original_failure(&self) -> Option<native_handler_runtime::CallbackFailure> {
        self.original.clone()
    }
    /// New build's original PB completion crosses unchanged. Existing opaque
    /// legacy consumers retain their prior capture behavior, not a guessed class.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        self.original_failure().unwrap_or_else(|| native_handler_runtime::CallbackFailure::new(self))
    }
    pub fn details(&self) -> Option<(ErrorKind, i32, String)> {
        let value = self.legacy?;
        let mut kind = 0;
        let mut status = 0;
        let mut text = None::<String>;
        unsafe {
            native_job_info_error_read(
                value.as_ptr(),
                &mut kind,
                &mut status,
                (&mut text as *mut Option<String>).cast(),
                receive_text,
            );
        }
        Some((
            match kind {
                0 => ErrorKind::Parcel,
                1 => ErrorKind::IllegalArgument,
                2 => ErrorKind::NullPointer,
                3 => ErrorKind::MissingOwner,
                _ => unreachable!("JobInfo error kind"),
            },
            status,
            text.unwrap_or_default(),
        ))
    }
}
impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.original { Some(error) => fmt::Debug::fmt(error, f),
            None => self.details().expect("actual legacy JobInfo error").fmt(f) }
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(error) = &self.original { return fmt::Display::fmt(error, f); }
        let (kind, status, text) = self.details().expect("actual legacy JobInfo error");
        write!(f, "{kind:?}({status}): {text}")
    }
}
impl std::error::Error for Error {}
impl Drop for Error {
    fn drop(&mut self) {
        if let Some(value) = self.legacy {
            unsafe { native_job_info_error_release(value.as_ptr()); }
        }
    }
}
fn result(value: *mut c_void) -> Result<(), Error> {
    match NonNull::new(value) {
        Some(value) => Err(Error { legacy: Some(value), original: None }),
        None => Ok(()),
    }
}

pub struct JobInfo(NonNull<c_void>);
unsafe impl Send for JobInfo {}
unsafe impl Sync for JobInfo {}
impl Clone for JobInfo {
    fn clone(&self) -> Self {
        unsafe {
            native_job_info_retain(self.0.as_ptr());
        }
        Self(self.0)
    }
}
impl Drop for JobInfo {
    fn drop(&mut self) {
        unsafe {
            native_job_info_release(self.0.as_ptr());
        }
    }
}
impl JobInfo {
    pub fn as_owner_reference(&self) -> *const c_void {
        self.0.as_ptr()
    }
    /// # Safety
    /// reference must be a live JobInfo owner object, not a Rust client wrapper.
    pub unsafe fn retain_from_borrowed(reference: *const c_void) -> Option<Self> {
        let reference = NonNull::new(reference.cast_mut())?;
        native_job_info_retain(reference.as_ptr());
        Some(Self(reference))
    }
    pub fn service(&self) -> Option<(String, String)> {
        let mut package = None::<String>;
        let mut class = None::<String>;
        unsafe {
            native_job_info_service(
                self.0.as_ptr(),
                false,
                (&mut package as *mut Option<String>).cast(),
                receive_text,
            );
            native_job_info_service(
                self.0.as_ptr(),
                true,
                (&mut class as *mut Option<String>).cast(),
                receive_text,
            );
        }
        package.map(|package| (package, class.expect("nonnull ComponentName class")))
    }
    pub fn extras(&self) -> PersistableBundle {
        unsafe { PersistableBundle::from_borrowed(native_job_info_extras(self.0.as_ptr())) }
    }
    pub fn required_network(&self) -> Option<NetworkRequest> {
        unsafe { NetworkRequest::retain_from_borrowed(native_job_info_network(self.0.as_ptr())) }
    }
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, Error> {
        let mut value = std::ptr::null();
        result(unsafe { native_job_info_read(parcel.as_native().cast_mut().cast(), &mut value) })?;
        Ok(Self(
            NonNull::new(value.cast_mut()).expect("successful JobInfo read"),
        ))
    }
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), Error> {
        result(unsafe { native_job_info_write(self.0.as_ptr(), parcel.as_native_mut().cast()) })
    }
}

pub struct JobInfoBuilder(NonNull<c_void>);
unsafe impl Send for JobInfoBuilder {}
impl Drop for JobInfoBuilder {
    fn drop(&mut self) {
        unsafe {
            native_job_info_builder_release(self.0.as_ptr());
        }
    }
}
impl JobInfoBuilder {
    pub fn new(id: i32, service: Option<(&str, &str)>) -> Self {
        let (package, package_len, class, class_len) = service.map_or(
            (std::ptr::null(), 0, std::ptr::null(), 0),
            |(package, class)| (package.as_ptr(), package.len(), class.as_ptr(), class.len()),
        );
        Self(
            NonNull::new(unsafe {
                native_job_info_builder_new(id, package, package_len, class, class_len)
            })
            .expect("JobInfo Builder allocation"),
        )
    }
    pub fn set_extras(&mut self, extras: Option<&PersistableBundle>) -> &mut Self {
        unsafe {
            native_job_info_builder_extras(
                self.0.as_ptr(),
                extras.map_or(std::ptr::null(), PersistableBundle::as_owner_reference),
            );
        }
        self
    }
    pub fn set_required_network(&mut self, network: Option<&NetworkRequest>) -> &mut Self {
        unsafe {
            native_job_info_builder_network(
                self.0.as_ptr(),
                network.map_or(std::ptr::null(), NetworkRequest::as_owner_reference),
            );
        }
        self
    }
    fn scalar(&mut self, operation: i32, value: i64, extra: i64) -> Result<&mut Self, Error> {
        result(unsafe {
            native_job_info_builder_scalar(self.0.as_ptr(), operation, value, extra)
        })?;
        Ok(self)
    }
    pub fn set_required_network_type(&mut self, value: i32) -> Result<&mut Self, Error> {
        self.scalar(0, i64::from(value), 0)
    }
    pub fn set_persisted(&mut self, value: bool) -> Result<&mut Self, Error> {
        self.scalar(1, i64::from(value), 0)
    }
    pub fn set_minimum_latency(&mut self, value: i64) -> Result<&mut Self, Error> {
        self.scalar(4, value, 0)
    }
    pub fn set_override_deadline(&mut self, value: i64) -> Result<&mut Self, Error> {
        self.scalar(5, value, 0)
    }
    pub fn set_expedited(&mut self, value: bool) -> Result<&mut Self, Error> {
        self.scalar(6, i64::from(value), 0)
    }
    pub fn set_requires_charging(&mut self, value: bool) -> Result<&mut Self, Error> {
        self.scalar(7, i64::from(value), 1)
    }
    pub fn set_requires_battery_not_low(&mut self, value: bool) -> Result<&mut Self, Error> {
        self.scalar(7, i64::from(value), 2)
    }
    pub fn set_requires_device_idle(&mut self, value: bool) -> Result<&mut Self, Error> {
        self.scalar(7, i64::from(value), 4)
    }
    pub fn set_requires_storage_not_low(&mut self, value: bool) -> Result<&mut Self, Error> {
        self.scalar(7, i64::from(value), 8)
    }
    pub fn set_priority(&mut self, value: i32, reject_invalid: bool) -> Result<&mut Self, Error> {
        self.scalar(8, i64::from(value), i64::from(reject_invalid))
    }
    pub fn set_estimated_network_bytes(
        &mut self,
        download: i64,
        upload: i64,
    ) -> Result<&mut Self, Error> {
        self.scalar(9, download, upload)
    }
    pub fn set_minimum_network_chunk_bytes(&mut self, value: i64) -> Result<&mut Self, Error> {
        self.scalar(10, value, 0)
    }
    /// Original single-argument setPeriodic delegates to the two-argument form, preserving
    /// the supplied interval as both the requested period and requested flex.
    pub fn set_periodic_one_arg(&mut self, interval: i64) -> Result<&mut Self, native_handler_runtime::CallbackFailure> {
        self.set_periodic(interval, interval)
    }
    /// JobInfo's shared owner performs both original clamps and Log.w calls before mutation.
    pub fn set_periodic(
        &mut self,
        interval: i64,
        flex: i64,
    ) -> Result<&mut Self, native_handler_runtime::CallbackFailure> {
        let failure = unsafe { native_job_info_builder_periodic(self.0.as_ptr(), interval, flex) };
        if failure.is_null() { Ok(self) } else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    /// JobInfo's shared owner performs the original clamp and Log.w before mutation.
    pub fn set_backoff_criteria(
        &mut self,
        delay: i64,
        policy: i32,
    ) -> Result<&mut Self, native_handler_runtime::CallbackFailure> {
        let failure = unsafe { native_job_info_builder_backoff(self.0.as_ptr(), delay, policy) };
        if failure.is_null() { Ok(self) } else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
    /// The consumer supplies the two original Compatibility decisions. JobStore passes false
    /// for both; live Sync construction uses its process Compatibility owner.
    pub fn build(
        &self,
        disallow_prefetch_deadlines: bool,
        reject_negative_network_estimates: bool,
    ) -> Result<JobInfo, Error> {
        let mut value = std::ptr::null();
        let mut original = std::ptr::null_mut();
        let legacy = unsafe {
            native_job_info_builder_build(
                self.0.as_ptr(),
                disallow_prefetch_deadlines,
                reject_negative_network_estimates,
                &mut value,
                &mut original,
            )
        };
        if !original.is_null() {
            return Err(Error { legacy: NonNull::new(legacy),
                original: Some(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(original) }) });
        }
        result(legacy)?;
        Ok(JobInfo(
            NonNull::new(value.cast_mut()).expect("successful JobInfo build"),
        ))
    }
}
