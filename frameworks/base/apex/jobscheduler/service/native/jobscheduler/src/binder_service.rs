// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! JobSchedulerStub. Framework owns the one canonical Stub/Proxy and Binder class.
#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(target_os = "android")]
use native_framework::native_intent;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;

use crate::native_job_store::service::{JobSchedulerService, ServiceError};
use binder::{BinderFeatures, ExceptionCode, Interface, SpIBinder, Status};
use native_framework::native_binder_death::failure::callback_failure_to_status;
use native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_job_scheduler_client::{BnJobScheduler, IJobScheduler};
use native_framework::native_job_info::JobInfo;
use std::sync::Arc;

const BIND_JOB_SERVICE: &str = "android.permission.BIND_JOB_SERVICE";
const UPDATE_DEVICE_STATS: &str = "android.permission.UPDATE_DEVICE_STATS";
const RECEIVE_BOOT_COMPLETED: &str = "android.permission.RECEIVE_BOOT_COMPLETED";
const ACCESS_NETWORK_STATE: &str = "android.permission.ACCESS_NETWORK_STATE";
const CONNECTIVITY_INTERNAL: &str = "android.permission.CONNECTIVITY_INTERNAL";
const REQUIRE_NETWORK_PERMISSIONS_FOR_CONNECTIVITY_JOBS: i64 = 271_850_009;
const DISALLOW_DEADLINES_FOR_PREFETCH_JOBS: i64 = 194_532_703;
const REJECT_NEGATIVE_NETWORK_ESTIMATES: i64 = 253_665_015;

struct SchedulerBinder(Arc<JobSchedulerService>);
impl Interface for SchedulerBinder {}
impl SchedulerBinder {
    fn enforce_valid_job(&self, job: &JobInfo, uid: u32, pid: i32) -> binder::Result<()> {
        let source = self.0.caller_source();
        let (package, class) = job.service()
            .ok_or_else(|| illegal_argument("JobInfo has no service component"))?;
        let component = native_intent::ComponentName::new(package.clone(), class.clone());
        let service = source.job_service_info_for_caller(&package, &class, uid)
            .map_err(callback_failure_to_status)?
            .ok_or_else(|| illegal_argument(&format!(
                "Tried to schedule job for non-existent component: {component}")))?;
        if service.uid != uid as i32 {
            return Err(illegal_argument(&format!("uid {uid} cannot schedule job in {package}")));
        }
        if service.permission.as_deref() != Some(BIND_JOB_SERVICE) {
            return Err(illegal_argument(&format!("Scheduled service {component} does not require android.permission.BIND_JOB_SERVICE permission")));
        }
        if job.fields().persisted && !self.0.has_permission(RECEIVE_BOOT_COMPLETED, uid, pid)
            .map_err(callback_failure_to_status)? {
            return Err(illegal_argument("Requested job cannot be persisted without holding android.permission.RECEIVE_BOOT_COMPLETED permission"));
        }
        if job.required_network().is_some() && source.compat_change_enabled(
            REQUIRE_NETWORK_PERMISSIONS_FOR_CONNECTIVITY_JOBS, uid)
            .map_err(callback_failure_to_status)?
            && !self.0.has_permission(ACCESS_NETWORK_STATE, uid, pid)
                .map_err(callback_failure_to_status)? {
            return Err(security("android.permission.ACCESS_NETWORK_STATE required for jobs with a connectivity constraint"));
        }
        Ok(())
    }
    fn validate_job(&self, job: &JobInfo, uid: u32, pid: i32) -> binder::Result<()> {
        let source = self.0.caller_source();
        let reject_negative = source.compat_change_enabled(
            REJECT_NEGATIVE_NETWORK_ESTIMATES, uid).map_err(callback_failure_to_status)?;
        let disallow_prefetch = source.compat_change_enabled(
            DISALLOW_DEADLINES_FOR_PREFETCH_JOBS, uid).map_err(callback_failure_to_status)?;
        job.validate(disallow_prefetch, reject_negative).map_err(job_info_error)?;
        let fields = job.fields();
        if fields.flags & 1 != 0 && !source.check_calling_or_self_permission(
            CONNECTIVITY_INTERNAL, uid, pid).map_err(callback_failure_to_status)? {
            return Err(security("android.permission.CONNECTIVITY_INTERNAL required"));
        }
        if fields.flags & 8 != 0 {
            if uid != 1000 { return Err(security("Job has invalid flags")); }
            if fields.periodic {
                native_log_wtf::wtf_message(native_log_wtf::SYSTEM, "JobScheduler",
                    "Periodic jobs mustn't have FLAG_EXEMPT_FROM_APP_STANDBY")
                    .map_err(|error| callback_failure_to_status(error.into_callback_failure()))?;
            }
        }
        if fields.flags & 32 != 0 {
            return Err(service_error(ServiceError::Incomplete(
                "validateJob user-initiated scheduling permission/state")));
        }
        Ok(())
    }
}
impl IJobScheduler for SchedulerBinder {
    fn schedule(&self, namespace: Option<String>, job: JobInfo) -> binder::Result<i32> {
        let caller = BinderTransactionContext::capture();
        let uid = caller.calling_uid();
        let pid = caller.calling_pid();
        self.enforce_valid_job(&job, uid, pid)?;
        self.validate_job(&job, uid, pid)?;
        let namespace = validate_namespace(namespace)?;
        let _identity = BinderCallingIdentity::clear();
        self.0.schedule_job(job, uid as i32, None, uid as i32 / 100_000,
            namespace, None).map_err(service_error)
    }
    fn schedule_as_package(&self, namespace: Option<String>, job: JobInfo,
        package: Option<String>, user: i32, tag: Option<String>) -> binder::Result<i32> {
        let package = package.ok_or_else(|| Status::new_exception_str(
            ExceptionCode::NULL_POINTER, Some("Must specify a package for scheduleAsPackage()")))?;
        let caller = BinderTransactionContext::capture();
        let uid = caller.calling_uid();
        let pid = caller.calling_pid();
        let source = self.0.caller_source();
        if !source.check_calling_or_self_permission(UPDATE_DEVICE_STATS, uid, pid)
            .map_err(callback_failure_to_status)? {
            return Err(security(&format!("Caller uid {uid} not permitted to schedule jobs for other apps")));
        }
        self.enforce_valid_job(&job, uid, pid)?;
        self.validate_job(&job, uid, pid)?;
        let namespace = validate_namespace(namespace)?;
        let _identity = BinderCallingIdentity::clear();
        self.0.schedule_job(job, uid as i32, Some(package), user, namespace, tag)
            .map_err(service_error)
    }
    fn cancel(&self, namespace: Option<String>, job_id: i32) -> binder::Result<()> {
        let caller = BinderTransactionContext::capture();
        let uid = caller.calling_uid() as i32;
        let _identity = BinderCallingIdentity::clear();
        let namespace = validate_namespace(namespace)?;
        self.0.cancel_job(uid, namespace.as_deref(), job_id).map_err(service_error)
    }
    fn all_pending_in_namespace(&self, namespace: Option<String>) -> binder::Result<Vec<JobInfo>> {
        let caller = BinderTransactionContext::capture();
        let uid = caller.calling_uid() as i32;
        let _identity = BinderCallingIdentity::clear();
        let namespace = validate_namespace(namespace)?;
        self.0.pending_jobs(uid, namespace.as_deref()).map_err(service_error)
    }
    fn pending_job(&self, namespace: Option<String>, job_id: i32) -> binder::Result<Option<JobInfo>> {
        let caller = BinderTransactionContext::capture();
        let uid = caller.calling_uid() as i32;
        let _identity = BinderCallingIdentity::clear();
        let namespace = validate_namespace(namespace)?;
        self.0.pending_job(uid, namespace.as_deref(), job_id).map_err(service_error)
    }
}
fn illegal_argument(message: &str) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message))
}
fn security(message: &str) -> Status {
    Status::new_exception_str(ExceptionCode::SECURITY, Some(message))
}
fn job_info_error(error: native_framework::native_job_info::Error) -> Status {
    callback_failure_to_status(
        native_framework::native_job_scheduler_client::job_info_failure(error))
}
fn validate_namespace(namespace: Option<String>) -> binder::Result<Option<String>> {
    let Some(namespace) = namespace else { return Ok(None); };
    let namespace = namespace.trim_matches(|value: char| value <= '\u{20}');
    if namespace.is_empty() { return Err(illegal_argument("namespace cannot be empty")); }
    if namespace.encode_utf16().count() > 1_000 {
        return Err(illegal_argument("namespace cannot be more than 1000 characters"));
    }
    Ok(Some(namespace.to_owned()))
}
fn service_error(error: ServiceError) -> Status {
    callback_failure_to_status(error.into_callback_failure())
}
/// Uses the canonical Framework class so local calls retain the same JobInfo allocation.
pub fn new_binder(service: Arc<JobSchedulerService>) -> SpIBinder {
    BnJobScheduler::new_binder(SchedulerBinder(service), BinderFeatures::default()).as_binder()
}
