// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 IJobScheduler and JobSchedulerImpl, shared by Context and the real USS/Sync
//! consumers. The canonical Stub/Proxy class belongs to Framework; system-server only
//! implements that same interface. Neither this manager nor namespace clones own jobs.
#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_binder_death;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::binder_impl::{BorrowedParcel, Parcel};
use binder::{ExceptionCode, SpIBinder, Status, StatusCode};
use native_binder_death::proxy;
use crate::native_job_info::{self, JobInfo};
use std::fmt;
use std::sync::Arc;

const DESCRIPTOR: &str = "android.app.job.IJobScheduler";

#[derive(Debug)]
pub enum Error {
    Binder(Status),
    Parcel(StatusCode),
    JobInfo(native_job_info::Error),
    // BaseParceledListSlice wraps RemoteException during follow-up retrieval; it must
    // not be caught by JobSchedulerImpl's outer RemoteException handler as a null list.
    Retrieve {
        received: usize,
        expected: usize,
        cause: Status,
    },
}
impl fmt::Display for Error {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Binder(error) => error.fmt(output),
            Self::Parcel(error) => write!(output, "Parcel: {error:?}"),
            Self::JobInfo(error) => error.fmt(output),
            Self::Retrieve {
                received,
                expected,
                cause,
            } => write!(
                output,
                "Failure retrieving array; only received {received} of {expected}: {cause}"
            ),
        }
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Binder(error) => Some(error),
            Self::JobInfo(error) => Some(error),
            Self::Retrieve { cause, .. } => Some(cause),
            Self::Parcel(_) => None,
        }
    }
}
impl Error {
    /// Original failure at an internal consumer boundary, retaining the actual cause.
    /// A local Status carries its same producer-owned Throwable, not a wire recreation.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        use native_binder_death::failure::status_to_callback_failure;
        match self {
            Self::Binder(status) => status_to_callback_failure(status),
            Self::Parcel(status) => status_to_callback_failure(status.into()),
            Self::JobInfo(error) => job_info_failure(error),
            Self::Retrieve { received, expected, cause } => {
                // Status owns its AStatus/LocalException and is not cloneable. Transfer it
                // once to the mature failure owner, which retains that SAME original cause.
                let original = status_to_callback_failure(cause);
                let Some(retained) = native_throwable_sdk::retained_cause(&original) else {
                    // Unknown transport roots cannot be replaced with an invented class.
                    return original;
                };
                let message: Vec<u16> = format!(
                    "Failure retrieving array; only received {received} of {expected}")
                    .to_utf16_vec();
                proxy::bad_parcelable_message_cause(Some(&message), retained)
            },
        }
    }
}
impl From<Status> for Error {
    fn from(value: Status) -> Self {
        Self::Binder(value)
    }
}
impl From<StatusCode> for Error {
    // Local encode/decode failures are not RemoteException and must not trigger the
    // manager's documented remote-failure defaults.
    fn from(value: StatusCode) -> Self {
        Self::Parcel(value)
    }
}
impl From<native_job_info::Error> for Error {
    fn from(value: native_job_info::Error) -> Self {
        Self::JobInfo(value)
    }
}

fn exception(code: ExceptionCode, message: &str) -> Error {
    Error::Binder(Status::new_exception_str(code, Some(message)))
}
fn remote(error: &Error) -> bool {
    matches!(error, Error::Binder(status)
        if native_binder_death::is_remote_aidl_exception_status(status))
}

/// The canonical IJobScheduler interface, Stub and Proxy belong to framework-jobscheduler.
/// System-server implements this interface but must not compile another Binder CLASS.
pub trait IJobScheduler: binder::Interface {
    fn schedule(&self, namespace: Option<String>, job: JobInfo) -> binder::Result<i32>;
    fn schedule_as_package(&self, namespace: Option<String>, job: JobInfo,
        package: Option<String>, user: i32, tag: Option<String>) -> binder::Result<i32>;
    fn cancel(&self, namespace: Option<String>, job_id: i32) -> binder::Result<()>;
    fn all_pending_in_namespace(&self, namespace: Option<String>) -> binder::Result<Vec<JobInfo>>;
    fn pending_job(&self, namespace: Option<String>, job_id: i32) -> binder::Result<Option<JobInfo>>;
}
binder::declare_binder_interface! {
    IJobScheduler[DESCRIPTOR] {
        native: BnJobScheduler(on_transact), proxy: BpJobScheduler {},
        stability: binder::binder_impl::Stability::default(),
        framework_binder_dispatch: configure,
    }
}
impl IJobScheduler for binder::binder_impl::Binder<BnJobScheduler> {
    fn schedule(&self, namespace: Option<String>, job: JobInfo) -> binder::Result<i32> {
        self.0.schedule(namespace, job)
    }
    fn schedule_as_package(&self, namespace: Option<String>, job: JobInfo,
        package: Option<String>, user: i32, tag: Option<String>) -> binder::Result<i32> {
        self.0.schedule_as_package(namespace, job, package, user, tag)
    }
    fn cancel(&self, namespace: Option<String>, job_id: i32) -> binder::Result<()> {
        self.0.cancel(namespace, job_id)
    }
    fn all_pending_in_namespace(&self, namespace: Option<String>) -> binder::Result<Vec<JobInfo>> {
        self.0.all_pending_in_namespace(namespace)
    }
    fn pending_job(&self, namespace: Option<String>, job_id: i32) -> binder::Result<Option<JobInfo>> {
        self.0.pending_job(namespace, job_id)
    }
}

#[derive(Clone)]
pub struct JobScheduler {
    binder: SpIBinder,
    service: Arc<binder::Strong<dyn IJobScheduler>>,
    namespace: Option<String>,
}
impl JobScheduler {
    /// Original Stub.asInterface: exact local class selects the actual local object; a
    /// genuine proxy keeps the same Binder. The canonical CLASS lives only in Framework.
    pub fn from_binder(binder: SpIBinder) -> Self {
        let service = <dyn IJobScheduler as binder::FromIBinder>::try_from(binder.clone())
            .unwrap_or_else(|_| binder::Strong::new(Box::new(BpJobScheduler { binder: binder.clone() })));
        Self { binder, service: Arc::new(service), namespace: None }
    }
    pub fn for_namespace(&self, namespace: Option<&str>) -> Result<Self, Error> {
        let namespace = namespace
            .ok_or_else(|| exception(ExceptionCode::NULL_POINTER, "namespace cannot be null"))?;
        let namespace = namespace.trim_matches(|value: char| value <= '\u{20}');
        if namespace.is_empty() {
            return Err(exception(ExceptionCode::ILLEGAL_ARGUMENT, "namespace cannot be empty"));
        }
        Ok(Self { binder: self.binder.clone(), service: self.service.clone(),
            namespace: Some(namespace.to_owned()) })
    }
    pub fn namespace(&self) -> Option<&str> { self.namespace.as_deref() }
    pub fn as_binder(&self) -> &SpIBinder { &self.binder }
    pub fn schedule(&self, job: &JobInfo) -> Result<i32, Error> {
        let result = self.service.schedule(self.namespace.clone(), job.clone()).map_err(Error::from);
        match result { Err(error) if remote(&error) => Ok(0), result => result }
    }
    pub fn schedule_as_package(&self, job: &JobInfo, package: Option<&str>, user: i32,
        tag: Option<&str>) -> Result<i32, Error> {
        let result = self.service.schedule_as_package(self.namespace.clone(), job.clone(),
            package.map(str::to_owned), user, tag.map(str::to_owned)).map_err(Error::from);
        match result { Err(error) if remote(&error) => Ok(0), result => result }
    }
    pub fn cancel(&self, job_id: i32) -> Result<(), Error> {
        let result = self.service.cancel(self.namespace.clone(), job_id).map_err(Error::from);
        match result { Err(error) if remote(&error) => Ok(()), result => result }
    }
    pub fn get_all_pending_jobs(&self) -> Result<Option<Vec<JobInfo>>, Error> {
        let result = self.service.all_pending_in_namespace(self.namespace.clone())
            .map(Some).map_err(Error::from);
        match result { Err(error) if remote(&error) => Ok(None), result => result }
    }
    pub fn get_pending_job(&self, job_id: i32) -> Result<Option<JobInfo>, Error> {
        let result = self.service.pending_job(self.namespace.clone(), job_id).map_err(Error::from);
        match result { Err(error) if remote(&error) => Ok(None), result => result }
    }
}

/// The original generated Proxy body only; direct local calls never enter this wire path.
fn transact(target: &SpIBinder, code: u32,
    write: impl FnOnce(&mut BorrowedParcel<'_>) -> Result<(), Error>) -> Result<Parcel, Error> {
    let mut producer_error = None;
    let descriptor: Vec<u16> = DESCRIPTOR.to_utf16_vec();
    let result = proxy::transact_with_descriptor(target, &descriptor, code, 0, true, |mut parcel| {
        if let Err(error) = write(&mut parcel) {
            producer_error = Some(error);
            return Err(StatusCode::BAD_VALUE);
        }
        Ok(())
    });
    if let Some(error) = producer_error { return Err(error); }
    let reply = result?.parcel.expect("synchronous IJobScheduler reply");
    proxy::read_exception(reply.borrowed_ref())?;
    Ok(reply)
}
fn schedule_proxy(target: &SpIBinder, code: u32, namespace: Option<String>, job: JobInfo,
    attribution: Option<(Option<String>, i32, Option<String>)>) -> binder::Result<i32> {
    transact(target, code, |parcel| {
        parcel.write(&namespace)?;
        parcel.write(&1i32)?;
        job.write_to_parcel(parcel)?;
        if let Some((package, user, tag)) = &attribution {
            parcel.write(package)?;
            parcel.write(user)?;
            parcel.write(tag)?;
        }
        Ok(())
    }).map(|reply| proxy::read_int(reply.borrowed_ref())).map_err(proxy_error)
}
impl IJobScheduler for BpJobScheduler {
    fn schedule(&self, namespace: Option<String>, job: JobInfo) -> binder::Result<i32> {
        schedule_proxy(&self.binder, 1, namespace, job, None)
    }
    fn schedule_as_package(&self, namespace: Option<String>, job: JobInfo,
        package: Option<String>, user: i32, tag: Option<String>) -> binder::Result<i32> {
        schedule_proxy(&self.binder, 3, namespace, job, Some((package, user, tag)))
    }
    fn cancel(&self, namespace: Option<String>, job_id: i32) -> binder::Result<()> {
        transact(&self.binder, 4, |parcel| {
            parcel.write(&namespace)?; parcel.write(&job_id)?; Ok(())
        }).map(|_| ()).map_err(proxy_error)
    }
    fn all_pending_in_namespace(&self, namespace: Option<String>) -> binder::Result<Vec<JobInfo>> {
        transact(&self.binder, 8, |parcel| { parcel.write(&namespace)?; Ok(()) })
            .and_then(|reply| {
                let parcel = reply.borrowed_ref();
                if proxy::read_int(parcel) == 0 {
                    return Err(exception(ExceptionCode::NULL_POINTER,
                        "IJobScheduler.getAllPendingJobsInNamespace returned null"));
                }
                read_job_list(parcel)
            }).map_err(proxy_error)
    }
    fn pending_job(&self, namespace: Option<String>, job_id: i32) -> binder::Result<Option<JobInfo>> {
        transact(&self.binder, 9, |parcel| {
            parcel.write(&namespace)?; parcel.write(&job_id)?; Ok(())
        }).and_then(|reply| {
            let parcel = reply.borrowed_ref();
            if proxy::read_int(parcel) == 0 { Ok(None) }
            else { JobInfo::read_from_parcel(parcel).map(Some).map_err(Error::from) }
        }).map_err(proxy_error)
    }
}
fn proxy_error(error: Error) -> Status {
    match error {
        Error::Binder(status) => status,
        Error::Parcel(status) => status.into(),
        error => native_binder_death::failure::callback_failure_to_status(
            error.into_callback_failure()),
    }
}
fn incomplete(message: &str) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message))
}
/// Preserve an actual JobInfo SDK completion. Missing Native owners are not Java Exceptions.
/// The real declared argument/Parcel kinds retain their allocating producer until final drop.
pub fn job_info_failure(error: native_job_info::Error)
    -> native_handler_runtime::CallbackFailure {
    if let Some(original) = error.original_failure() { return original; }
    let (kind, status, text) = error.details().expect("actual legacy JobInfo error");
    let status = match kind {
        native_job_info::ErrorKind::Parcel => Status::from(status),
        native_job_info::ErrorKind::IllegalArgument =>
            Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(&text)),
        native_job_info::ErrorKind::NullPointer =>
            Status::new_exception_str(ExceptionCode::NULL_POINTER, Some(&text)),
        native_job_info::ErrorKind::MissingOwner =>
            return native_handler_runtime::CallbackFailure::new(error),
    };
    native_binder_death::failure::status_to_callback_failure(status)
}
use binder::binder_impl::{TransactionCode, FIRST_CALL_TRANSACTION};
#[cfg(native_framework_libcore)]
use crate::native_framework_binder_dispatch_client;
use native_framework_binder_dispatch_client::{Endpoint, Transaction};
const SCHEDULE: u32 = FIRST_CALL_TRANSACTION;
const SCHEDULE_AS_PACKAGE: u32 = FIRST_CALL_TRANSACTION + 2;
const CANCEL: u32 = FIRST_CALL_TRANSACTION + 3;
const ALL_IN_NAMESPACE: u32 = FIRST_CALL_TRANSACTION + 7;
const PENDING_JOB: u32 = FIRST_CALL_TRANSACTION + 8;

fn read_job_list(parcel: &BorrowedParcel<'_>) -> Result<Vec<JobInfo>, Error> {
    let count = proxy::read_int(parcel);
    if count < 0 {
        return Err(exception(
            ExceptionCode::ILLEGAL_ARGUMENT,
            &format!("Illegal Capacity: {count}"),
        ));
    }
    let count = count as usize;
    let mut jobs = Vec::new();
    if count == 0 {
        return Ok(jobs);
    }
    let creator: Option<String> = parcel.read()?;
    if creator.as_deref() != Some("android.app.job.JobInfo") {
        return Err(exception(
            ExceptionCode::BAD_PARCELABLE,
            "ParceledListSlice expected android.app.job.JobInfo creator",
        ));
    }
    while jobs.len() < count && proxy::read_int(parcel) != 0 {
        jobs.push(JobInfo::read_from_parcel(parcel)?);
    }
    if jobs.len() == count {
        return Ok(jobs);
    }
    let retriever: Option<SpIBinder> = parcel.read()?;
    let retriever = retriever
        .ok_or_else(|| exception(ExceptionCode::NULL_POINTER, "ParceledListSlice retriever"))?;
    while jobs.len() < count {
        let reply = retrieve(&retriever, jobs.len() as i32).map_err(|cause| {
            if native_binder_death::is_remote_aidl_exception_status(&cause) {
                Error::Retrieve {
                    received: jobs.len(),
                    expected: count,
                    cause,
                }
            } else {
                Error::Binder(cause)
            }
        })?;
        let parcel = reply.borrowed_ref();
        while jobs.len() < count && proxy::read_int(parcel) != 0 {
            jobs.push(JobInfo::read_from_parcel(parcel)?);
        }
    }
    Ok(jobs)
}

fn retrieve(target: &SpIBinder, offset: i32) -> binder::Result<Parcel> {
    // BaseParceledListSlice uses a plain Binder and Parcel.obtain(): no AIDL token.
    let reply = proxy::transact_plain(target, 1, 0, true, |mut request| request.write(&offset))?
        .parcel
        .expect("synchronous list retriever reply");
    proxy::read_exception(reply.borrowed_ref())?;
    Ok(reply)
}

const METHODS: [&str; 17] = [
    "schedule", "enqueue", "scheduleAsPackage", "cancel", "cancelAll",
    "cancelAllInNamespace", "getAllPendingJobs", "getAllPendingJobsInNamespace",
    "getPendingJob", "getPendingJobReason", "canRunUserInitiatedJobs",
    "hasRunUserInitiatedJobsPermission", "getStartedJobs", "getAllJobSnapshots",
    "registerUserVisibleJobObserver", "unregisterUserVisibleJobObserver",
    "notePendingUserRequestedAppStop",
];
fn endpoint(code: u32) -> Option<Endpoint> {
    let method_name = *METHODS.get(code.checked_sub(FIRST_CALL_TRANSACTION)? as usize)?;
    Some(Endpoint { binder_class: "com.android.server.job.JobSchedulerService$JobSchedulerStub",
        method_name, transaction_code: code as i32, trace_name: None })
}
// Registered on the canonical NDK class and invoked by the original C++ transaction
// entry's pre-header hook; Parcel pointers remain opaque, not a Rust-owner C protocol.
// ABI-INTEROP: AIBinder_Class_define, ABBinder::onTransact
extern "C" fn before_header(code: u32, _input: *const std::ffi::c_void,
    _output: *mut std::ffi::c_void, flags: u32, _context: *mut std::ffi::c_void)
    -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
        native_framework_binder_dispatch_client::preopen(endpoint, flags))
}
fn configure(class: binder::binder_impl::InterfaceClass) {
    native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
}
enum Request {
    Schedule(Option<String>, JobInfo),
    ScheduleAsPackage(Option<String>, JobInfo, Option<String>, i32, Option<String>),
    Cancel(Option<String>, i32),
    All(Option<String>),
    Pending(Option<String>, i32),
}
fn decode(code: TransactionCode, data: &BorrowedParcel<'_>) -> Result<Request, StatusCode> {
    let request = match code {
        SCHEDULE => {
            let namespace = data.read()?;
            if data.read::<i32>()? == 0 { return Err(StatusCode::BAD_VALUE); }
            let job = JobInfo::read_from_parcel(data).map_err(|_| StatusCode::BAD_VALUE)?;
            Request::Schedule(namespace, job)
        },
        SCHEDULE_AS_PACKAGE => {
            let namespace: Option<String> = data.read()?;
            if data.read::<i32>()? == 0 { return Err(StatusCode::BAD_VALUE); }
            let job = JobInfo::read_from_parcel(data).map_err(|_| StatusCode::BAD_VALUE)?;
            Request::ScheduleAsPackage(namespace, job, data.read()?, data.read()?, data.read()?)
        },
        CANCEL => Request::Cancel(data.read()?, data.read()?),
        ALL_IN_NAMESPACE => Request::All(data.read()?),
        PENDING_JOB => Request::Pending(data.read()?, data.read()?),
        _ => unreachable!(),
    };
    if data.get_data_position() != data.get_data_size() {
        return Err(StatusCode::BAD_VALUE);
    }
    Ok(request)
}
fn on_transact(service: &dyn IJobScheduler, code: TransactionCode,
    data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
    let Some(endpoint) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
    let mut transaction = Transaction::enter(endpoint)?;
    let result = (|| {
        if !matches!(code, SCHEDULE | SCHEDULE_AS_PACKAGE | CANCEL | ALL_IN_NAMESPACE | PENDING_JOB) {
            return transaction.recover_service_failure(&incomplete(&format!(
                "IJobScheduler {} has no admitted Native consumer", endpoint.method_name)), reply);
        }
        let request = match decode(code, data) {
            Ok(request) => request,
            Err(error) => return transaction.recover_parcel_decode_failure(error, reply),
        };
        let outcome = match request {
            Request::Schedule(namespace, job) => service.schedule(namespace, job)
                .and_then(|value| { reply.write(&Status::ok())?; reply.write(&value)?; Ok(()) }),
            Request::ScheduleAsPackage(namespace, job, package, user, tag) => {
                service.schedule_as_package(namespace, job, package, user, tag)
                    .and_then(|value| { reply.write(&Status::ok())?; reply.write(&value)?; Ok(()) })
            },
            Request::Cancel(namespace, job_id) => {
                service.cancel(namespace, job_id)
                    .and_then(|()| reply.write(&Status::ok()).map_err(Status::from))
            },
            Request::All(namespace) => {
                service.all_pending_in_namespace(namespace).and_then(|jobs| {
                    if jobs.len() > 256 {
                        return Err(incomplete("ParceledListSlice retriever for large JobInfo list"));
                    }
                    reply.write(&Status::ok())?;
                    reply.write(&1i32)?; // Non-null ParceledListSlice typed-object marker.
                    reply.write(&(jobs.len() as i32))?;
                    if !jobs.is_empty() {
                        reply.write(&Some("android.app.job.JobInfo".to_owned()))?;
                        for job in &jobs {
                            reply.write(&1i32)?;
                            job.write_to_parcel(reply)
                                .map_err(|error| proxy_error(Error::JobInfo(error)))?;
                        }
                    }
                    Ok(())
                })
            },
            Request::Pending(namespace, job_id) => {
                service.pending_job(namespace, job_id).and_then(|job| {
                    reply.write(&Status::ok())?;
                    match job {
                        None => reply.write(&0i32).map_err(Status::from),
                        Some(job) => {
                            reply.write(&1i32)?;
                            job.write_to_parcel(reply)
                                .map_err(|error| proxy_error(Error::JobInfo(error)))
                        },
                    }
                })
            },
        };
        match outcome {
            Ok(()) => Ok(()),
            Err(error) => transaction.recover_service_failure(&error, reply),
        }
    })();
    transaction.finish(data, reply);
    result
}
