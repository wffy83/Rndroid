// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BackgroundJobsController's AppStateTracker listener, on the original JobSet monitor.

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
use crate::native_job_store::{job_status::BACKGROUND_NOT_RESTRICTED,
    service::{JobSchedulerService, ServiceError}, StoredJob};
use crate::native_appstate_tracker_device_idle::{
    JobListener, NativeAppStateTrackerDeviceIdleOwner,
};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Weak};

const PROCESS_STATE_BOUND_FOREGROUND_SERVICE: i32 = 6;

struct ForceAppStandbyListener(Weak<BackgroundJobsController>);
impl ForceAppStandbyListener {
    fn update(&self, filter_uid: i32, active: Option<bool>) -> Result<(), CallbackFailure> {
        if let Some(controller) = self.0.upgrade() {
            controller.update_job_restrictions(filter_uid, active)
                .map_err(CallbackFailure::new)?;
        }
        Ok(())
    }
}
impl JobListener for ForceAppStandbyListener {
    fn update_all_jobs(&self) -> Result<(), CallbackFailure> { self.update(-1, None) }
    fn update_jobs_for_uid(&self, uid: i32, is_active: bool)
        -> Result<(), CallbackFailure> { self.update(uid, Some(is_active)) }
    fn update_jobs_for_uid_package(&self, uid: i32, _package: Option<&str>,
        is_active: bool) -> Result<(), CallbackFailure> {
        // API-34 deliberately delegates package callbacks to the same whole-UID pass.
        self.update(uid, Some(is_active))
    }
}

/// Job-owned Controller reference; AppStateTracker retains the same listener identity and
/// dispatches on its original Handler without an initial replay or Job-local state copy.
pub struct BackgroundJobsController {
    service: Weak<JobSchedulerService>,
    _activity_manager: ActivityManagerInternal,
    _app_state: Arc<NativeAppStateTrackerDeviceIdleOwner>,
    _listener: std::sync::Mutex<Option<Arc<ForceAppStandbyListener>>>,
}
impl BackgroundJobsController {
    /// Original constructor stage after StorageController and before ContentObserverController.
    /// This does not publish JobScheduler readiness or evaluate a nonempty JobStatus.
    pub fn new(service: &Arc<JobSchedulerService>) -> Result<Arc<Self>, ServiceError> {
        let activity_manager = ActivityManagerInternal::get().ok_or(
            ServiceError::Incomplete("BackgroundJobsController ActivityManagerInternal"))?;
        let app_state = NativeAppStateTrackerDeviceIdleOwner::get().ok_or(
            ServiceError::Incomplete("BackgroundJobsController AppStateTracker"))?;
        let owner = Arc::new(Self { service: Arc::downgrade(service),
            _activity_manager: activity_manager, _app_state: app_state.clone(),
            _listener: std::sync::Mutex::new(None) });
        let listener = Arc::new(ForceAppStandbyListener(Arc::downgrade(&owner)));
        app_state.add_job_listener(listener.clone());
        *owner._listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(listener);
        Ok(owner)
    }

    fn update_job_restrictions(&self, filter_uid: i32, active: Option<bool>)
        -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Order(
            "BackgroundJobsController service after listener callback"))?;
        let _lock = service.job_monitor().enter();
        // JobStore's forEachJobForSourceUid uses a strict positive-UID distinction.
        let jobs = service.background_jobs(filter_uid)?;
        let now = native_system_clock_client::elapsed_realtime();
        let mut changed: Vec<StoredJob> = Vec::new();
        for job in jobs {
            if self.update_job(&service, &job, now, active)? {
                changed.push(job);
            }
        }
        service.on_controller_jobs_changed(changed)
    }

    /// The original phase-600 call runs for every restored JobStatus, before Quota and
    /// Component tracking. AppStateTracker owns cached UID/AppOp state; no fresh AMS query or
    /// similarly named background-restriction substitute is involved.
    pub(crate) fn track_job(&self, job: &StoredJob) -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Order(
            "BackgroundJobsController service before tracking"))?;
        self.update_job(&service, job, native_system_clock_client::elapsed_realtime(), None)?;
        Ok(())
    }

    fn update_job(&self, service: &JobSchedulerService, job: &StoredJob, now: i64,
        known_active: Option<bool>) -> Result<bool, ServiceError> {
        let package = job.source_package.as_deref().ok_or(ServiceError::Order(
            "JobStatus source package before BackgroundJobsController"))?;
        let uid = job.source_uid;
        let requested_ej = job.info.fields().flags & (1 << 4) != 0;
        let (foreground_exemption, started_with_foreground_flag) = job.runtime.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or(ServiceError::Order("JobStatus runtime before BackgroundJobsController"))?
            .background_state(requested_ej);
        let user_restricted = !self._activity_manager
            .is_bg_auto_restricted_bucket_feature_flag_enabled()
            && !self._app_state.is_run_any_in_background_app_ops_allowed(uid, package);
        let stop_immediately = started_with_foreground_flag && user_restricted
            && service.uid_proc_state(uid) > PROCESS_STATE_BOUND_FOREGROUND_SERVICE;
        let can_run = !stop_immediately && !self._app_state.are_jobs_restricted(uid,
            package, foreground_exemption).map_err(ServiceError::AppState)?;
        let active = known_active.unwrap_or_else(|| self._app_state.is_uid_active(uid));
        job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or(ServiceError::Order(
                "JobStatus runtime before BackgroundJobsController"))?
            .user_bg_restricted = user_restricted;
        let changed = service.set_job_constraint(job, BACKGROUND_NOT_RESTRICTED,
            now, can_run)?;
        let active_changed = {
            let mut runtime = job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let runtime = runtime.as_mut().ok_or(ServiceError::Order(
                "JobStatus runtime after BackgroundJobsController constraint"))?;
            let changed = runtime.uid_active != active;
            runtime.uid_active = active;
            changed
        };
        Ok(changed || active_changed)
    }
}
