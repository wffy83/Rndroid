// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original JobSchedulerService schedule/cancel body. All JobSet/controller mutations use
//! the service's one reentrant mLock; short Rust field locks never span a callback.
#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(target_os = "android")]
use native_framework::native_activity_manager_framework_client;
#[cfg(target_os = "android")]
use native_framework::native_framework_stats_log_job_client;
#[cfg(target_os = "android")]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;

use super::{standby_bucket_for_package, JobSchedulerService, ServiceError};
use crate::native_job_store::{job_status::{BATTERY_NOT_LOW, CHARGING, CONNECTIVITY, CONTENT_TRIGGER, DEADLINE,
    IDLE, STORAGE_NOT_LOW, TIMING_DELAY}, store::FreshJob, JobKey, StoredJob};
use native_framework_stats_log_job_client::{scheduled_job_state_changed, ScheduledJobStateChanged};
use native_handler_runtime::CallbackFailure;
use native_framework::native_job_info::JobInfo;
use std::sync::Arc;
use native_expresslog_counter::histogram::{Histogram, ScaledRangeOptions};
use once_cell::sync::OnceCell;

const SCHEDULE_PERSISTED: &str = ".schedulePersisted()";
const SCHEDULE_LOGGED: &str = ".schedulePersisted out-of-quota logged";
const CANCELLED_BY_APP: (i32, i32) = (1, 0);
const PACKAGE_DISABLED: (i32, i32) = (13, 7); // STOP_REASON_USER, INTERNAL_STOP_REASON_UNINSTALL
static INITIAL_NETWORK: OnceCell<[Histogram; 3]> = OnceCell::new();
static DEBUG_HISTORY: OnceCell<bool> = OnceCell::new();

pub(super) fn debug_history_size() -> usize {
    if *DEBUG_HISTORY.get_or_init(|| native_log_output::is_loggable("JobScheduler", 3)) { 20 } else { 0 }
}

pub(super) fn initialize_histograms() {
    INITIAL_NETWORK.get_or_init(|| [
        Histogram::new("job_scheduler.value_hist_initial_job_estimated_network_download_kilobytes",
            ScaledRangeOptions::new(50, 0, 32.0, 1.31).expect("JSS download histogram constants")),
        Histogram::new("job_scheduler.value_hist_initial_job_estimated_network_upload_kilobytes",
            ScaledRangeOptions::new(50, 0, 32.0, 1.31).expect("JSS upload histogram constants")),
        Histogram::new("job_scheduler.value_hist_w_uid_job_minimum_chunk_kilobytes",
            ScaledRangeOptions::new(25, 0, 5.0, 1.76).expect("JSS chunk histogram constants")),
    ]);
}

fn scale_bytes(bytes: i64) -> f32 {
    (bytes / 1_000).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32 as f32
}

fn quota_error(error: crate::native_count_quota_tracker::QuotaError) -> ServiceError {
    ServiceError::Original(error.into_callback_failure())
}
fn native_store_error(error: crate::native_job_store::StoreError) -> ServiceError {
    match error.original_failure() {
        Some(original) => ServiceError::Original(original),
        None => ServiceError::Original(CallbackFailure::new(error)),
    }
}

impl JobSchedulerService {
    pub(crate) fn schedule_job(&self, info: JobInfo, uid: i32, package: Option<String>,
        user: i32, namespace: Option<String>, tag: Option<String>) -> Result<i32, ServiceError> {
        let fields = info.fields();
        let (service_package, _) = info.service()
            .ok_or(ServiceError::Incomplete("JobStatus service component"))?;
        if fields.persisted && package.as_deref().map_or(true, |value| value == service_package) {
            let pkg = package.as_deref().unwrap_or(&service_package);
            if !self._quota_tracker.is_within_quota(user, pkg, Some(SCHEDULE_PERSISTED))
                .map_err(quota_error)? {
                if self._quota_tracker.is_within_quota(user, pkg, Some(SCHEDULE_LOGGED))
                    .map_err(quota_error)? {
                    native_log_wtf::wtf_message(native_log_wtf::SYSTEM, "JobScheduler",
                        &format!("{user}-{pkg} has called schedule() too many times"))
                        .map_err(|error| ServiceError::Original(error.into_callback_failure()))?;
                    self._quota_tracker.note_event(user, pkg, Some(SCHEDULE_LOGGED))
                        .map_err(quota_error)?;
                }
                // No local substitute for AppStandbyInternal.restrictApp or its policy.
                return Err(ServiceError::Incomplete(
                    "AppStandbyInternal.restrictApp after persisted schedule quota"));
            }
            self._quota_tracker.note_event(user, pkg, Some(SCHEDULE_PERSISTED))
                .map_err(quota_error)?;
        }
        if self._activity_manager.is_app_start_mode_disabled(uid, &service_package)
            .map_err(ServiceError::ConcurrencyBinder)? {
            native_log_output::warning_record(native_log_output::SYSTEM, "JobScheduler",
                &format!("Not scheduling job {uid}:{} -- package not allowed to start", fields.id));
            native_expresslog_counter::log_increment_with_uid(
                "job_scheduler.value_cntr_w_uid_schedule_failure_app_start_mode_disabled", uid);
            return Ok(0);
        }
        if info.required_network().is_some() {
            let histograms = INITIAL_NETWORK.get().expect("JSS class initialization histograms");
            histograms[0].log_sample(scale_bytes(fields.download_bytes));
            histograms[1].log_sample(scale_bytes(fields.upload_bytes));
            histograms[2].log_sample_with_uid(uid, scale_bytes(fields.minimum_chunk_bytes));
        }

        let _monitor = self.m_lock.enter();
        let key = JobKey { calling_uid: uid, namespace: namespace.clone(), job_id: fields.id };
        let previous = self.with_loaded(|store| store.job(&key).cloned())?;
        let now = native_system_clock_client::elapsed_realtime();
        let (earliest, latest) = if fields.periodic {
            let period = fields.interval.clamp(900_000, 365 * 24 * 60 * 60 * 1_000);
            let latest = now.wrapping_add(period);
            (latest.wrapping_sub(fields.flex.clamp(300_000, period)), latest)
        } else {
            (if fields.early_constraint { now.wrapping_add(fields.min_latency) } else { 0 },
             if fields.late_constraint { now.wrapping_add(fields.max_delay) } else { i64::MAX })
        };
        let job_package = package.as_deref().unwrap_or(&service_package);
        let bucket = standby_bucket_for_package(self.usage_stats.as_ref(), job_package, user, now)
            .map_err(native_store_error)?;
        let source_uid = match package.as_deref() {
            Some(package) if user >= 0 => self.source_packages.package_uid(package, user)
                .map_err(native_store_error)?,
            _ => -1,
        };
        let mut job = StoredJob::fresh(FreshJob { info, calling_uid: uid, namespace,
            source_package: package.clone(), source_user: user, source_tag: tag,
            resolved_source_uid: source_uid, bucket, earliest, latest })
            .map_err(native_store_error)?;
        if fields.flags & (1 << 4) != 0 {
            return Err(ServiceError::Incomplete("fresh JobStatus expedited quota admission"));
        }
        // maybeAddForegroundExemption returns before its live UID query for timed jobs.
        if !fields.early_constraint && !fields.late_constraint {
            let app_state = self._app_state_tracker.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone()
                .ok_or(ServiceError::Incomplete("JobScheduler AppStateTrackerImpl"))?;
            if app_state.is_uid_active_synced(job.source_uid).map_err(ServiceError::Original)? {
                job.internal_flags |= 1;
                job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_mut().ok_or(ServiceError::Order("fresh JobStatus runtime"))?
                    .internal_flags |= 1;
            }
        }
        if package.is_none() && self.with_loaded(|store| store.count_jobs_for_uid(uid))? > 150 {
            native_log_output::warning_record(native_log_output::SYSTEM, "JobScheduler",
                &format!("Too many jobs for uid {uid}"));
            native_expresslog_counter::log_increment_with_uid(
                "job_scheduler.value_cntr_w_uid_max_scheduling_limit_hit", uid);
            return Err(ServiceError::Original(native_framework::native_binder_death::failure::status_to_callback_failure(
                binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                    Some("Apps may not schedule more than 150 distinct jobs")))));
        }
        job.prepare();
        if let Some(previous) = previous {
            self.cancel_job_impl(&previous, Some(job.clone()), CANCELLED_BY_APP,
                "job rescheduled by app")?;
        } else {
            self.start_tracking_job(job.clone(), None)?;
        }
        self.write_admission_atom(&job, None)?;
        if self.is_ready_to_be_executed(&job, true)? {
            self.job_package_tracker.note_pending(&job);
            self.pending_queue.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .add(job);
            self.maybe_run_pending_jobs()?;
        }
        Ok(1)
    }

    pub(crate) fn cancel_job(&self, uid: i32, namespace: Option<&str>, id: i32)
        -> Result<(), ServiceError> {
        let _monitor = self.m_lock.enter();
        let key = JobKey { calling_uid: uid, namespace: namespace.map(str::to_owned), job_id: id };
        if let Some(job) = self.with_loaded(|store| store.job(&key).cloned())? {
            self.cancel_job_impl(&job, None, CANCELLED_BY_APP, &format!(
                "cancel() called by app, callingUid={uid} uid={uid} jobId={id}"))?;
        }
        Ok(())
    }

    pub(super) fn cancel_jobs_for_disabled_package_locked(&self, package: &str, uid: i32)
        -> Result<(), ServiceError> {
        if package == "android" {
            native_log_wtf::wtf_stack(native_log_wtf::SYSTEM, "JobScheduler",
                "Can't cancel all jobs for system package");
            return Ok(());
        }
        let jobs = self.with_loaded(|store| store.jobs_for_calling_or_source_uid(uid))?;
        for job in jobs.iter().rev() {
            if job.source_package.as_deref() == Some(package)
                || job.info.service().is_some_and(|(name, _)| name == package) {
                self.cancel_job_impl(job, None, PACKAGE_DISABLED, "app disabled")?;
            }
        }
        Ok(())
    }

    fn cancel_job_impl(&self, cancelled: &StoredJob, incoming: Option<StoredJob>,
        reason: (i32, i32), debug_reason: &str) -> Result<(), ServiceError> {
        cancelled.unprepare();
        self.stop_tracking_completed(cancelled, incoming.as_ref(), true)?;
        self.remove_pending_after_start(cancelled);
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .media_changed_jobs.remove(&(Arc::as_ptr(&cancelled.runtime) as usize));
        if !self._concurrency_manager.stop_job_on_service_context(cancelled, reason.0, reason.1, debug_reason)? {
            self.write_admission_atom(cancelled, Some(reason))?;
        }
        if let Some(incoming) = incoming {
            self.start_tracking_job(incoming, Some(cancelled))?;
        }
        self.report_active()?;
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.last_cancelled_jobs.is_empty() {
            let index = state.last_cancelled_index;
            state.last_cancelled_jobs[index] = Some(cancelled.clone());
            state.last_cancelled_time[index] = native_system_clock_client::elapsed_realtime();
            state.last_cancelled_index = (index + 1) % state.last_cancelled_jobs.len();
        }
        Ok(())
    }

    fn write_admission_atom(&self, job: &StoredJob, reason: Option<(i32, i32)>) -> Result<(), ServiceError> {
        let cancelled = reason.is_some();
        let fields = job.info.fields();
        let runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order("JobStatus runtime before schedule/cancel atom"))?
            .clone();
        let required = runtime.required;
        let satisfied = if cancelled { runtime.satisfied } else { 0 };
        let battery_name = job.battery_name()
            .ok_or(ServiceError::Incomplete("JobStatus battery name"))?;
        scheduled_job_state_changed(&ScheduledJobStateChanged {
            uid: if cancelled { job.source_uid } else { job.key.calling_uid },
            job_name: &battery_name, state: if cancelled { 3 } else { 2 },
            internal_stop_reason: reason.map_or(-1, |(_, internal)| internal),
            standby_bucket: job.standby_bucket(), job_id: job.logging_id,
            has_charging_constraint: required & CHARGING != 0,
            has_battery_not_low_constraint: required & BATTERY_NOT_LOW != 0,
            has_storage_not_low_constraint: required & STORAGE_NOT_LOW != 0,
            has_timing_delay_constraint: required & TIMING_DELAY != 0,
            has_deadline_constraint: required & DEADLINE != 0,
            has_idle_constraint: required & IDLE != 0,
            has_connectivity_constraint: required & CONNECTIVITY != 0,
            has_content_trigger_constraint: required & CONTENT_TRIGGER != 0,
            is_requested_expedited_job: fields.flags & (1 << 4) != 0,
            is_running_as_expedited_job: false,
            public_stop_reason: reason.map_or(0, |(public, _)| public),
            is_prefetch: fields.flags & (1 << 2) != 0,
            requested_priority: fields.priority,
            effective_priority: job.effective_priority().map_err(native_store_error)?,
            num_previous_attempts: runtime.num_failures.wrapping_add(runtime.num_system_stops),
            deadline_ms: fields.max_delay,
            is_deadline_constraint_satisfied: satisfied & DEADLINE != 0,
            is_charging_constraint_satisfied: satisfied & CHARGING != 0,
            is_battery_not_low_constraint_satisfied: satisfied & BATTERY_NOT_LOW != 0,
            is_storage_not_low_constraint_satisfied: satisfied & STORAGE_NOT_LOW != 0,
            is_timing_delay_constraint_satisfied: satisfied & TIMING_DELAY != 0,
            is_idle_constraint_satisfied: satisfied & IDLE != 0,
            is_connectivity_constraint_satisfied: satisfied & CONNECTIVITY != 0,
            is_content_trigger_constraint_satisfied: satisfied & CONTENT_TRIGGER != 0,
            job_start_latency_ms: 0, is_requested_as_user_initiated_job: fields.flags & (1 << 5) != 0,
            is_running_as_user_initiated_job: false, is_periodic: fields.periodic,
            delay_ms: fields.min_latency, estimated_download_bytes: fields.download_bytes.max(-1),
            estimated_upload_bytes: fields.upload_bytes.max(-1), num_uncompleted_work_items: 0,
            proc_state: native_activity_manager_framework_client::process_state_am_to_proto(
                self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .uid_proc_states.get(&job.key.calling_uid).copied().unwrap_or(0)),
            namespace_hash: job.namespace_hash.as_deref(),
        });
        Ok(())
    }
}
