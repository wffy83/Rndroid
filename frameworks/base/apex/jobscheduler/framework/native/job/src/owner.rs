// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shared JobInfo owner. Foreign clients pass opaque references and C scalars only.
#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod fields;
mod model;
mod equals;
pub use equals::equals;
use binder::{binder_impl::BorrowedParcel, StatusCode};
pub use fields::Fields;
pub use model::Builder as JobInfoBuilder;
use model::{Builder, JobInfo as JobValue};
use native_network_request_client::NetworkRequest;
use crate::native_persistable_bundle::PersistableBundle;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, fmt, sync::Arc};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum ErrorKind { Parcel, IllegalArgument, NullPointer, MissingOwner }

pub struct Error(Failure);

enum Failure {
    Parcel(StatusCode),
    Argument(String),
    Null(String),
    Missing(String),
    Network(native_network_request_client::Error),
    Original(CallbackFailure),
}
type Result<T> = std::result::Result<T, Error>;

impl Error {
    fn argument(message: impl Into<String>) -> Self { Self(Failure::Argument(message.into())) }
    fn null(message: impl Into<String>) -> Self { Self(Failure::Null(message.into())) }
    fn missing(message: impl Into<String>) -> Self { Self(Failure::Missing(message.into())) }
    fn original(error: CallbackFailure) -> Self { Self(Failure::Original(error)) }

    pub fn original_failure(&self) -> Option<CallbackFailure> {
        match &self.0 {
            Failure::Original(error) => Some(error.clone()),
            _ => None,
        }
    }

    pub fn into_callback_failure(self) -> CallbackFailure {
        match self.0 {
            Failure::Original(error) => error,
            _ => CallbackFailure::new(self),
        }
    }

    pub fn details(&self) -> Option<(ErrorKind, i32, String)> {
        Some(match &self.0 {
            Failure::Parcel(status) => (ErrorKind::Parcel, *status as i32, format!("{status:?}")),
            Failure::Argument(text) => (ErrorKind::IllegalArgument, 0, text.clone()),
            Failure::Null(text) => (ErrorKind::NullPointer, 0, text.clone()),
            Failure::Missing(text) => (ErrorKind::MissingOwner, 0, text.clone()),
            Failure::Network(error) => {
                use native_network_request_client::ErrorKind as Network;
                let (kind, status, text) = error.details();
                let kind = match kind {
                    Network::Parcel => ErrorKind::Parcel,
                    Network::IllegalArgument => ErrorKind::IllegalArgument,
                    Network::NullPointer => ErrorKind::NullPointer,
                    Network::MissingParcelableOwner => ErrorKind::MissingOwner,
                };
                (kind, status, text)
            }
            Failure::Original(_) => return None,
        })
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Failure::Original(error) => fmt::Debug::fmt(error, output),
            _ => self.details().expect("declared JobInfo error").fmt(output),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Failure::Original(error) = &self.0 { return fmt::Display::fmt(error, output); }
        let (kind, status, text) = self.details().expect("declared JobInfo error");
        write!(output, "{kind:?}({status}): {text}")
    }
}
impl std::error::Error for Error {}

impl From<StatusCode> for Error {
    fn from(status: StatusCode) -> Self { Self(Failure::Parcel(status)) }
}
impl From<native_network_request_client::Error> for Error {
    fn from(error: native_network_request_client::Error) -> Self { Self(Failure::Network(error)) }
}

/// Shared reference to the original JobInfo. Parcel reads and Builder.build issue this
/// allocation, and SDK leases own a strong count of the same object.
#[derive(Clone)]
pub struct JobInfo(Arc<JobValue>);

impl JobInfo {
    pub fn fields(&self) -> Fields { self.0.fields }
    pub fn service(&self) -> Option<(String, String)> { self.0.service.clone() }
    pub fn extras(&self) -> PersistableBundle { self.0.extras.clone() }
    pub fn required_network(&self) -> Option<NetworkRequest> { self.0.network.clone() }

    pub fn validate(&self, disallow_prefetch_deadlines: bool, reject_negative: bool) -> Result<()> {
        self.0.validate(disallow_prefetch_deadlines, reject_negative)
    }

    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self> {
        Ok(Self(Arc::new(JobValue::read(parcel)?)))
    }

    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<()> {
        self.0.write(parcel)
    }

    pub(crate) fn as_owner_reference(&self) -> *const c_void { Arc::as_ptr(&self.0).cast() }

    /// # Safety
    /// A non-null pointer must be a live SDK lease issued by this JobInfo owner.
    pub(crate) unsafe fn retain_from_borrowed(value: *const c_void) -> Option<Self> {
        if value.is_null() { return None; }
        let value = value.cast::<JobValue>();
        unsafe {
            Arc::increment_strong_count(value);
            Some(Self(Arc::from_raw(value)))
        }
    }

    fn into_sdk_handle(self) -> *const c_void { Arc::into_raw(self.0).cast() }
}

impl Builder {
    pub fn set_extras(&mut self, extras: Option<&PersistableBundle>) {
        self.default_empty_extras = false;
        self.extras = extras.cloned();
    }

    pub fn set_required_network(&mut self, network: Option<&NetworkRequest>) {
        self.network = network.cloned();
    }

    pub fn set_persisted(&mut self, persisted: bool) { self.fields.persisted = persisted; }
    pub fn set_bias(&mut self, bias: i32) { self.fields.bias = bias; }
    pub fn set_flags(&mut self, flags: i32) { self.fields.flags = flags; }

    pub fn set_minimum_latency(&mut self, latency: i64) {
        self.fields.min_latency = latency;
        self.fields.early_constraint = true;
    }

    pub fn set_override_deadline(&mut self, deadline: i64) {
        self.fields.max_delay = deadline;
        self.fields.late_constraint = true;
    }

    fn set_constraint(&mut self, mask: i32, enabled: bool) {
        self.fields.constraints = (self.fields.constraints & !mask) | if enabled { mask } else { 0 };
    }
    pub fn set_requires_charging(&mut self, enabled: bool) { self.set_constraint(1, enabled); }
    pub fn set_requires_battery_not_low(&mut self, enabled: bool) { self.set_constraint(2, enabled); }
    pub fn set_requires_device_idle(&mut self, enabled: bool) { self.set_constraint(4, enabled); }
    pub fn set_requires_storage_not_low(&mut self, enabled: bool) { self.set_constraint(8, enabled); }

    fn set_preferred_constraint(&mut self, mask: i32, enabled: bool) {
        let flags = &mut self.fields.preferred_constraints;
        *flags = (*flags & !mask) | if enabled { mask } else { 0 };
    }
    pub fn set_prefers_charging(&mut self, enabled: bool) { self.set_preferred_constraint(1, enabled); }
    pub fn set_prefers_battery_not_low(&mut self, enabled: bool) { self.set_preferred_constraint(2, enabled); }
    pub fn set_prefers_device_idle(&mut self, enabled: bool) { self.set_preferred_constraint(4, enabled); }

    pub fn set_priority(&mut self, priority: i32, reject_invalid: bool) -> Result<()> {
        if (100..=500).contains(&priority) {
            self.fields.priority = priority;
        } else if reject_invalid {
            return Err(Error::argument("Invalid priority value"));
        }
        Ok(())
    }

    pub fn set_estimated_network_bytes(&mut self, download: i64, upload: i64) {
        self.fields.download_bytes = download;
        self.fields.upload_bytes = upload;
    }

    pub fn set_minimum_network_chunk_bytes(&mut self, bytes: i64) -> Result<()> {
        if bytes != -1 && bytes <= 0 {
            return Err(Error::argument("Minimum chunk size must be positive"));
        }
        self.fields.minimum_chunk_bytes = bytes;
        Ok(())
    }

    pub fn set_periodic_one_arg(&mut self, interval: i64) -> std::result::Result<(), CallbackFailure> {
        self.set_periodic(interval, interval)
    }

    pub fn set_periodic(&mut self, mut interval: i64, mut flex: i64)
        -> std::result::Result<(), CallbackFailure> {
        if interval < 900_000 {
            warn_clamp("interval", self.fields.id, interval, 900_000)?;
            interval = 900_000;
        }
        // Original Java long overflow and integer division.
        let min_flex = std::cmp::max(interval.wrapping_mul(5) / 100, 300_000);
        if flex < min_flex {
            warn_clamp("flex", self.fields.id, flex, min_flex)?;
            flex = min_flex;
        }
        self.fields.periodic = true;
        self.fields.interval = interval;
        self.fields.flex = flex;
        self.fields.early_constraint = true;
        self.fields.late_constraint = true;
        Ok(())
    }

    pub fn set_backoff_criteria(&mut self, mut delay: i64, policy: i32)
        -> std::result::Result<(), CallbackFailure> {
        if delay < 10_000 {
            warn_clamp("backoff", self.fields.id, delay, 10_000)?;
            delay = 10_000;
        }
        self.backoff_set = true;
        self.fields.initial_backoff = delay;
        self.fields.backoff_policy = policy;
        Ok(())
    }

    /// Original Builder summary for JobStore's caught build failure.
    pub fn summary(&self) -> String {
        let service = self.service.as_ref().map(|(package, class)|
            crate::native_intent::ComponentName::new(package.clone(), class.clone()).flatten_to_short_string())
            .unwrap_or_else(|| "null".to_owned());
        format!("JobInfo.Builder{{job:{}/{service}}}", self.fields.id)
    }
}

fn error(result: Result<()>) -> *mut c_void {
    match result {
        Ok(()) => std::ptr::null_mut(),
        Err(value) => Box::into_raw(Box::new(value)).cast(),
    }
}
type Text = unsafe extern "C" fn(*mut c_void, *const u8, usize, bool);
// JobInfo.Builder, not JobStore or an APP caller, owns these warnings. Log.w uses one MAIN
// record and the shared TimeUtils.formatDuration at the original pre-clamp call site.
fn warn_clamp(field: &str, job_id: i32, requested: i64, clamped: i64) -> std::result::Result<(), native_handler_runtime::CallbackFailure> {
    let mut message: Vec<u16> = "Requested ".to_utf16_vec();
    message.extend(field.encode_utf16());
    message.extend(" ".encode_utf16());
    crate::native_time_utils::append_duration(requested, &mut message)?;
    message.extend(" for job ".encode_utf16());
    message.extend(job_id.to_string().encode_utf16());
    message.extend(" is too small; raising to ".encode_utf16());
    crate::native_time_utils::append_duration(clamped, &mut message)?;
    native_log_println::println_buffer(0, 5, &(*b"JobInfo").map(u16::from), &message);
    Ok(())
}

/// # Safety
/// value is a live failure; output pointers are writable and emit borrows text synchronously.
// API: M:android.app.job.JobInfo.Builder#build(), F:android.app.job.JobInfo#CREATOR
#[no_mangle]
pub unsafe extern "C" fn native_job_info_error_read(
    value: *const c_void,
    kind: *mut i32,
    status: *mut i32,
    context: *mut c_void,
    emit: Text,
) {
    let (k, s, message) = (*value.cast::<Error>()).details().expect("declared JobInfo SDK failure");
    *kind = k as i32;
    *status = s;
    emit(context, message.as_ptr(), message.len(), true);
}
/// # Safety
/// value is one owned failure returned by this DSO.
// API: M:android.app.job.JobInfo.Builder#build(), F:android.app.job.JobInfo#CREATOR
#[no_mangle]
pub unsafe extern "C" fn native_job_info_error_release(value: *mut c_void) {
    drop(Box::from_raw(value.cast::<Error>()));
}
/// # Safety
/// Non-null strings are borrowed UTF-8; the two strings are either both present or both null.
// API: C:android.app.job.JobInfo.Builder#<init>(int,android.content.ComponentName)
#[no_mangle]
pub unsafe extern "C" fn native_job_info_builder_new(
    id: i32,
    package: *const u8,
    package_len: usize,
    class: *const u8,
    class_len: usize,
) -> *mut c_void {
    let service = if package.is_null() {
        None
    } else {
        Some((
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(package, package_len)),
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(class, class_len)),
        ))
    };
    Box::into_raw(Box::new(Builder::new(id, service))).cast()
}
/// # Safety
/// builder is one live uniquely owned Builder.
// API: C:android.app.job.JobInfo.Builder#<init>(int,android.content.ComponentName)
#[no_mangle]
pub unsafe extern "C" fn native_job_info_builder_release(builder: *mut c_void) {
    drop(Box::from_raw(builder.cast::<Builder>()));
}
/// # Safety
/// builder is exclusive; extras is null or a live shared PersistableBundle reference.
// API: M:android.app.job.JobInfo.Builder#setExtras(android.os.PersistableBundle)
#[no_mangle]
pub unsafe extern "C" fn native_job_info_builder_extras(
    builder: *mut c_void,
    extras: *const c_void,
) {
    let builder = &mut *builder.cast::<Builder>();
    let extras = (!extras.is_null()).then(|| PersistableBundle::from_owner_reference(extras));
    builder.set_extras(extras.as_ref());
}
/// # Safety
/// builder is exclusive; network is null or a live Connectivity owner reference.
// API: M:android.app.job.JobInfo.Builder#setRequiredNetwork(android.net.NetworkRequest)
#[no_mangle]
pub unsafe extern "C" fn native_job_info_builder_network(
    builder: *mut c_void,
    network: *const c_void,
) {
    (*builder.cast::<Builder>()).network = NetworkRequest::retain_from_borrowed(network);
}
/// # Safety
/// builder is exclusively borrowed, and the scalar operation is from this ABI's client.
// API: M:android.app.job.JobInfo.Builder#setRequiredNetworkType(int), M:android.app.job.JobInfo.Builder#setPersisted(boolean), M:android.app.job.JobInfo.Builder#setMinimumLatency(long), M:android.app.job.JobInfo.Builder#setOverrideDeadline(long), M:android.app.job.JobInfo.Builder#setExpedited(boolean), M:android.app.job.JobInfo.Builder#setRequiresCharging(boolean), M:android.app.job.JobInfo.Builder#setRequiresBatteryNotLow(boolean), M:android.app.job.JobInfo.Builder#setRequiresDeviceIdle(boolean), M:android.app.job.JobInfo.Builder#setRequiresStorageNotLow(boolean), M:android.app.job.JobInfo.Builder#setPriority(int), M:android.app.job.JobInfo.Builder#setEstimatedNetworkBytes(long,long), M:android.app.job.JobInfo.Builder#setMinimumNetworkChunkBytes(long)
#[no_mangle]
pub unsafe extern "C" fn native_job_info_builder_scalar(
    builder: *mut c_void,
    operation: i32,
    value: i64,
    extra: i64,
) -> *mut c_void {
    error((|| {
        let builder = &mut *builder.cast::<Builder>();
        match operation {
            0 => builder.set_required_network_type(value as i32)?,
            1 => builder.set_persisted(value != 0),
            4 => builder.set_minimum_latency(value),
            5 => builder.set_override_deadline(value),
            6 => builder.set_expedited(value != 0),
            7 => match extra {
                1 => builder.set_requires_charging(value != 0),
                2 => builder.set_requires_battery_not_low(value != 0),
                4 => builder.set_requires_device_idle(value != 0),
                8 => builder.set_requires_storage_not_low(value != 0),
                _ => unreachable!("JobInfo Builder SDK constraint"),
            },
            8 => builder.set_priority(value as i32, extra != 0)?,
            9 => builder.set_estimated_network_bytes(value, extra),
            10 => builder.set_minimum_network_chunk_bytes(value)?,
            _ => unreachable!("JobInfo Builder SDK scalar operation"),
        }
        Ok(())
    })())
}
/// # Safety
/// builder is exclusive. The original JobInfo owner emits warnings synchronously.
// API: M:android.app.job.JobInfo.Builder#setPeriodic(long), M:android.app.job.JobInfo.Builder#setPeriodic(long,long)
#[no_mangle]
pub unsafe extern "C" fn native_job_info_builder_periodic(
    builder: *mut c_void, interval: i64, flex: i64,
) -> *mut c_void {
    match (*builder.cast::<Builder>()).set_periodic(interval, flex) {
        Ok(()) => std::ptr::null_mut(),
        Err(failure) => failure.into_owned_handle(),
    }
}
/// # Safety
/// builder is exclusive. The original JobInfo owner emits warnings synchronously.
// API: M:android.app.job.JobInfo.Builder#setBackoffCriteria(long,int)
#[no_mangle]
pub unsafe extern "C" fn native_job_info_builder_backoff(
    builder: *mut c_void, delay: i64, policy: i32,
) -> *mut c_void {
    match (*builder.cast::<Builder>()).set_backoff_criteria(delay, policy) {
        Ok(()) => std::ptr::null_mut(),
        Err(failure) => failure.into_owned_handle(),
    }
}
/// # Safety
/// builder is live and both output slots are writable. Success transfers exactly one
/// JobInfo; a PB copy failure transfers one SAME canonical completion, not a legacy kind.
// API: M:android.app.job.JobInfo.Builder#build()
#[no_mangle]
pub unsafe extern "C" fn native_job_info_builder_build(
    builder: *const c_void,
    prefetch: bool,
    negative: bool,
    output: *mut *const c_void,
    original_failure: *mut *mut c_void,
) -> *mut c_void {
    *output = std::ptr::null();
    *original_failure = std::ptr::null_mut();
    match (*builder.cast::<Builder>()).build(prefetch, negative) {
        Ok(job) => { *output = job.into_sdk_handle(); std::ptr::null_mut() },
        Err(Error(Failure::Original(error))) => {
            *original_failure = error.into_owned_handle(); std::ptr::null_mut()
        },
        Err(error) => Box::into_raw(Box::new(error)).cast(),
    }
}
/// # Safety
/// job is a live JobInfo owner reference.
// API: M:android.app.job.JobInfo.Builder#build(), F:android.app.job.JobInfo#CREATOR, M:android.app.job.JobScheduler#getPendingJob(int)
#[no_mangle]
pub unsafe extern "C" fn native_job_info_retain(job: *const c_void) {
    Arc::increment_strong_count(job.cast::<JobValue>());
}
/// # Safety
/// job is one owned JobInfo owner reference.
// API: M:android.app.job.JobInfo.Builder#build(), F:android.app.job.JobInfo#CREATOR, M:android.app.job.JobScheduler#getPendingJob(int)
#[no_mangle]
pub unsafe extern "C" fn native_job_info_release(job: *const c_void) {
    Arc::decrement_strong_count(job.cast::<JobValue>());
}
/// # Safety
/// job is live; emit borrows the selected nullable component string synchronously.
// API: M:android.app.job.JobInfo#getService()
#[no_mangle]
pub unsafe extern "C" fn native_job_info_service(
    job: *const c_void,
    class: bool,
    context: *mut c_void,
    emit: Text,
) {
    match &(*job.cast::<JobValue>()).service {
        Some((package, name)) => {
            let text = if class { name } else { package };
            emit(context, text.as_ptr(), text.len(), true);
        }
        None => emit(context, std::ptr::null(), 0, false),
    }
}
/// # Safety
/// job is live; returned reference is borrowed until job is released (receiver must retain).
// API: M:android.app.job.JobInfo#getExtras()
#[no_mangle]
pub unsafe extern "C" fn native_job_info_extras(job: *const c_void) -> *const c_void {
    (*job.cast::<JobValue>()).extras.as_owner_reference()
}
/// # Safety
/// job is live; returned nullable reference is borrowed until job is released.
// API: M:android.app.job.JobInfo#getRequiredNetwork()
#[no_mangle]
pub unsafe extern "C" fn native_job_info_network(job: *const c_void) -> *const c_void {
    (*job.cast::<JobValue>())
        .network
        .as_ref()
        .map_or(std::ptr::null(), NetworkRequest::as_owner_reference)
}
/// # Safety
/// parcel is a live Parcel cursor and output writable. Success transfers one JobInfo reference.
// API: F:android.app.job.JobInfo#CREATOR
#[no_mangle]
pub unsafe extern "C" fn native_job_info_read(
    parcel: *mut c_void,
    output: *mut *const c_void,
) -> *mut c_void {
    *output = std::ptr::null();
    error((|| {
        let parcel = BorrowedParcel::from_raw(parcel.cast()).ok_or(StatusCode::UNEXPECTED_NULL)?;
        *output = JobInfo::read_from_parcel(&parcel)?.into_sdk_handle();
        Ok(())
    })())
}
/// # Safety
/// job is live and parcel is exclusively borrowed for writing.
// API: M:android.app.job.JobInfo#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_job_info_write(
    job: *const c_void,
    parcel: *mut c_void,
) -> *mut c_void {
    error((|| {
        let mut parcel =
            BorrowedParcel::from_raw(parcel.cast()).ok_or(StatusCode::UNEXPECTED_NULL)?;
        (*job.cast::<JobValue>()).write(&mut parcel)
    })())
}
