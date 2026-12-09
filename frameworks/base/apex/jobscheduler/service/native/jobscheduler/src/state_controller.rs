// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! JobSchedulerService.mControllers in original constructor order.
//! The list is filled only by successful controller constructors; phase 500 may not iterate a
//! shortened list or infer completion from an empty JobStore/DeviceConfig namespace.

use crate::native_job_store::{background_jobs::BackgroundJobsController, battery::BatteryController,
    connectivity_controller::ConnectivityController,
    component_controller::ComponentController, content_observer_controller::ContentObserverController,
    device_idle_jobs::DeviceIdleJobsController, flexibility::FlexibilityController,
    idle_controller::IdleController, prefetch::PrefetchController,
    quota_controller::QuotaController, service::ServiceError,
    storage_controller::StorageController, tare_controller::TareController,
    time_controller::TimeController, JobSchedulerService, StoredJob};
use native_device_config_read::NativeDeviceConfigProperties;
use std::sync::Arc;

#[derive(Clone)]
pub(crate) enum StateController {
    Prefetch(Arc<PrefetchController>),
    Flexibility(Arc<FlexibilityController>),
    Connectivity(Arc<ConnectivityController>),
    Time(Arc<TimeController>),
    Idle(Arc<IdleController>),
    Battery(Arc<BatteryController>),
    Storage(Arc<StorageController>),
    Background(Arc<BackgroundJobsController>),
    Content(Arc<ContentObserverController>),
    DeviceIdle(Arc<DeviceIdleJobsController>),
    Quota(Arc<QuotaController>),
    Component(Arc<ComponentController>),
    Tare(Arc<TareController>),
}

impl StateController {
    /// BatteryStateTracker traverses the current constructor-prefix list in reverse. Quota
    /// updates active timers synchronously, Battery posts its report, and Connectivity posts
    /// its own network reevaluation when that original constructor slot is paired.
    pub(crate) fn on_battery_state_changed(&self,
        service: &Arc<JobSchedulerService>) -> Result<(), ServiceError> {
        match self {
            Self::Quota(controller) => controller.on_battery_state_changed(service),
            Self::Battery(controller) => controller.on_battery_state_changed(service),
            Self::Connectivity(controller) => controller.on_battery_state_changed(),
            _ => Ok(()),
        }
    }

    /// Called under the one JobSchedulerService.mLock in the exact mControllers order.
    /// A conditional branch whose original consumer is not yet attached fails explicitly;
    /// absent conditions do not manufacture a satisfied constraint.
    pub(crate) fn track_job(&self, service: &JobSchedulerService, job: &StoredJob)
        -> Result<(), ServiceError> {
        match self {
            Self::Prefetch(_) if job.info.fields().flags & (1 << 2) != 0 =>
                Err(ServiceError::Incomplete("PrefetchController restored JobStatus tracking")),
            Self::Prefetch(_) => Ok(()),
            Self::Flexibility(_) if job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .ok_or(ServiceError::Order("JobStatus runtime before FlexibilityController"))?
                .required & crate::native_job_store::job_status::FLEXIBLE != 0 =>
                    Err(ServiceError::Incomplete(
                        "FlexibilityController restored JobStatus constraint and alarm")),
            Self::Flexibility(_) => Ok(()),
            Self::Connectivity(controller) => controller.track_job(service, job),
            Self::Time(controller) => controller.track_job(service, job),
            Self::Idle(controller) => controller.track_job(service, job),
            Self::Battery(controller) => controller.track_job(service, job),
            Self::Storage(controller) => controller.track_job(service, job),
            Self::Background(controller) => controller.track_job(job),
            Self::Content(controller) => controller.track_job(job),
            Self::DeviceIdle(controller) => controller.track_job(job),
            Self::Quota(controller) => controller.track_job(job),
            Self::Component(controller) => controller.track_job(job).map(|_| ()),
            Self::Tare(controller) => controller.track_job(job),
        }
    }

    /// Original replacement/cancellation pass is in the same controller order as tracking.
    pub(crate) fn stop_job(&self, job: &StoredJob) -> Result<(), ServiceError> {
        match self {
            Self::Prefetch(_) if job.info.fields().flags & (1 << 2) != 0 =>
                Err(ServiceError::Incomplete("PrefetchController tracked-job alarm removal")),
            Self::Flexibility(_) if job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .ok_or(ServiceError::Order("JobStatus runtime before Flexibility stop"))?
                .tracking_controllers & (1 << 7) != 0 => Err(ServiceError::Incomplete(
                    "FlexibilityController tracked-job removal")),
            Self::Content(_) if job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .ok_or(ServiceError::Order("JobStatus runtime before Content stop"))?
                .required & crate::native_job_store::job_status::CONTENT_TRIGGER != 0 => Err(
                    ServiceError::Incomplete("ContentObserverController URI observer removal")),
            Self::Connectivity(controller) => controller.stop_job(job),
            Self::Time(controller) => controller.stop_job(job),
            Self::Idle(controller) => { controller.stop_job(job); Ok(()) },
            Self::Battery(controller) => { controller.stop_job(job); Ok(()) },
            Self::Storage(controller) => { controller.stop_job(job); Ok(()) },
            Self::DeviceIdle(controller) => { controller.stop_job(job); Ok(()) },
            Self::Quota(controller) => controller.stop_job(job),
            Self::Tare(controller) => controller.stop_job(job),
            _ => Ok(()),
        }
    }

    /// Only ContentObserverController overrides the base failure-transfer hook in API 34.
    /// JobInfo validity forbids trigger-content URIs on persisted jobs. The conditional copy
    /// still matters for later, nonpersisted jobs and cannot silently lose their URI changes.
    pub(crate) fn reschedule_for_failure(&self, job: &StoredJob)
        -> Result<(), ServiceError> {
        if matches!(self, Self::Content(_)) && job.runtime.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or(ServiceError::Order("JobStatus runtime before content failure transfer"))?
            .required & crate::native_job_store::job_status::CONTENT_TRIGGER != 0 {
            return Err(ServiceError::Incomplete(
                "ContentObserverController changedAuthorities/changedUris failure transfer"));
        }
        Ok(())
    }

    /// ConcurrencyManager.startJobLocked traverses the complete constructor-order table while
    /// its temporary partial WakeLock covers Quota's first accounting timestamp through bind.
    pub(crate) fn prepare_for_execution(&self, service: &JobSchedulerService,
        job: &StoredJob) -> Result<(), ServiceError> {
        match self {
            Self::Connectivity(controller) => controller.prepare_for_execution(job),
            Self::Battery(controller) => controller.prepare_for_execution(service, job),
            Self::Content(_) if job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .ok_or(ServiceError::Order("JobStatus runtime before Content prepare"))?
                .required & crate::native_job_store::job_status::CONTENT_TRIGGER != 0 => Err(
                    ServiceError::Incomplete("ContentObserverController prepare URI changes")),
            Self::Quota(controller) => controller.prepare_for_execution(job),
            Self::Tare(controller) => controller.prepare_for_execution(job),
            _ => Ok(()),
        }
    }

    /// A failed bind and normal JSC completion both run this in original controller order.
    pub(crate) fn unprepare_from_execution(&self, job: &StoredJob)
        -> Result<(), ServiceError> {
        match self {
            Self::Connectivity(controller) => controller.unprepare_from_execution(job),
            Self::Battery(controller) => { controller.unprepare_from_execution(job); Ok(()) },
            Self::Content(_) if job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
                .ok_or(ServiceError::Order("JobStatus runtime before Content unprepare"))?
                .required & crate::native_job_store::job_status::CONTENT_TRIGGER != 0 => Err(
                    ServiceError::Incomplete("ContentObserverController unprepare URI changes")),
            Self::Quota(controller) => controller.unprepare_from_execution(job),
            Self::Tare(controller) => controller.unprepare_from_execution(job),
            _ => Ok(()),
        }
    }

    /// JobSchedulerService.evaluateControllerStatesLocked visits this table in reverse only
    /// after JobStatus.isReady returned false. Time and Connectivity are the two API-34
    /// controllers that override evaluateStateLocked; the other slots inherit the no-op.
    pub(crate) fn evaluate_state(&self, job: &StoredJob) -> Result<(), ServiceError> {
        match self {
            Self::Time(controller) => controller.evaluate_state(job),
            Self::Connectivity(controller) => controller.evaluate_state(job),
            _ => Ok(()),
        }
    }

    /// Only Time and Connectivity override StateController.reevaluateStateLocked.
    pub(crate) fn reevaluate_uid(&self, uid: i32) -> Result<(), ServiceError> {
        match self {
            Self::Time(controller) => controller.reevaluate_state(),
            Self::Connectivity(controller) => controller.reevaluate_uid(uid),
            _ => Ok(()),
        }
    }

    pub(crate) fn on_system_services_ready(&self) -> Result<(), ServiceError> {
        match self {
            Self::Prefetch(controller) => controller.on_system_services_ready(),
            Self::Quota(controller) => controller.on_system_services_ready(),
            _ => Ok(()),
        }
    }

    pub(crate) fn prepare_for_updated_constants(&self) -> Result<(), ServiceError> {
        match self {
            Self::Prefetch(controller) => { controller.prepare_for_updated_constants(); Ok(()) },
            Self::Flexibility(controller) => {
                controller.prepare_for_updated_constants(); Ok(())
            },
            _ => Ok(()),
        }
    }

    pub(crate) fn process_constant(&self, properties: &NativeDeviceConfigProperties,
        key: &str) -> Result<(), ServiceError> {
        match self {
            Self::Prefetch(controller) => controller.process_constant(properties, key),
            Self::Flexibility(controller) => controller.process_constant(properties, key),
            Self::Quota(controller) => controller.process_constant(properties, key),
            _ => Ok(()),
        }
    }

    pub(crate) fn on_constants_updated(&self, use_tare_policy: bool)
        -> Result<(), ServiceError> {
        match self {
            Self::Prefetch(controller) => controller.on_constants_updated(),
            Self::Flexibility(controller) => controller.on_constants_updated(),
            Self::Quota(controller) => controller.on_constants_updated(use_tare_policy),
            Self::Tare(controller) => controller.on_constants_updated(use_tare_policy),
            _ => Ok(()),
        }
    }
}
