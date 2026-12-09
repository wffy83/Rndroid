// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/job/controllers/StorageController.java
// Copyright (C) 2017 The Android Open Source Project

//! StorageController.StorageTracker's sticky receiver and state transition consumer.
//! DeviceStorageMonitorService owns the original `seq` extra producer and its wire codec.

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(target_os = "android")]
use native_framework::native_intent;

use crate::native_job_store::service::{JobSchedulerService, ServiceError};
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeApplicationContext, NativeBroadcastReceiver, NativeBroadcastReceiverObject,
    NativeRegisteredReceiver, NativeSystemActivityThread, ReceiverCallbackError,
    ReceiverRegistrationSpec};
use native_handler_runtime::CallbackFailure;
use native_intent::IntentFilter;
use std::sync::{Arc, Mutex, Weak};

const DEVICE_STORAGE_LOW: &str = "android.intent.action.DEVICE_STORAGE_LOW";
const DEVICE_STORAGE_OK: &str = "android.intent.action.DEVICE_STORAGE_OK";

struct StorageState {
    low: bool,
    last_sequence: i32,
}
struct StorageTracker {
    service: Weak<JobSchedulerService>,
    state: Mutex<StorageState>,
}
struct StorageReceiver(Arc<StorageTracker>);
impl NativeBroadcastReceiver for StorageReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        self.0.on_broadcast(delivery).map_err(|error|
            ReceiverCallbackError::Original(CallbackFailure::new(error)))
    }
}
impl StorageTracker {
    fn on_broadcast(&self, delivery: &BroadcastDelivery) -> Result<(), ServiceError> {
        // Android's getIntExtra("seq", mLastStorageSeq) keeps the previous sequence when no
        // extra exists. The native StorageMonitor producer/codec has not yet been paired; a
        // nonempty opaque payload cannot be interpreted as either valid or absent `seq`.
        if !delivery.owner_payload.is_empty() {
            return Err(ServiceError::Incomplete(
                "DeviceStorageMonitorService seq owner payload decoder"));
        }
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match delivery.intent.action.as_deref() {
            Some(DEVICE_STORAGE_LOW) => state.low = true,
            Some(DEVICE_STORAGE_OK) => state.low = false,
            _ => return Ok(()),
        }
        let _sequence = state.last_sequence;
        let not_low = !state.low;
        drop(state);
        if let Some(service) = self.service.upgrade() {
            service.on_storage_broadcast(not_low)?;
        }
        Ok(())
    }
}

/// Controller slot after BatteryController; its receiver is process-lifetime as in AOSP.
pub struct StorageController {
    _tracker: Arc<StorageTracker>,
    _receiver: NativeRegisteredReceiver,
    tracked: Mutex<std::collections::BTreeMap<usize, crate::native_job_store::StoredJob>>,
}
impl StorageController {
    /// Registers LOW/OK in one filter with the same Context main-thread Handler. An existing
    /// sticky LOW broadcast is delivered by AMS, not inferred from local disk space.
    pub fn new(service: &Arc<JobSchedulerService>, context: &NativeApplicationContext,
        activity_thread: &NativeSystemActivityThread) -> Result<Self, ServiceError> {
        let tracker = Arc::new(StorageTracker { service: Arc::downgrade(service),
            state: Mutex::new(StorageState { low: false, last_sequence: -1 }) });
        let mut filter = IntentFilter::default();
        filter.add_action(DEVICE_STORAGE_LOW);
        filter.add_action(DEVICE_STORAGE_OK);
        let object = NativeBroadcastReceiverObject::new(Box::new(StorageReceiver(tracker.clone())));
        let receiver = activity_thread.broadcast_receiver_in_context(context, &object, None)
            .map_err(ServiceError::Receiver)?;
        receiver.register_filter(ReceiverRegistrationSpec {
            filter, package_name: context.package_name(), feature_id: None,
            receiver_id: None, required_permission: None,
            user_id: context.user_id() as i32, flags: 0,
        }).map_err(ServiceError::Receiver)?;
        Ok(Self { _tracker: tracker, _receiver: receiver,
            tracked: Mutex::new(std::collections::BTreeMap::new()) })
    }

    pub(crate) fn track_job(&self, service: &JobSchedulerService,
        job: &crate::native_job_store::StoredJob) -> Result<(), ServiceError> {
        use crate::native_job_store::job_status::STORAGE_NOT_LOW;
        let required = {
            let runtime = job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let runtime = runtime.as_ref().ok_or(ServiceError::Order(
                "JobStatus runtime before StorageController"))?;
            (runtime.required | runtime.dynamic) & STORAGE_NOT_LOW != 0
        };
        if !required { return Ok(()); }
        let now = native_system_clock_client::elapsed_realtime();
        self.tracked.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(Arc::as_ptr(&job.runtime) as usize, job.clone());
        job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or(ServiceError::Order(
                "JobStatus runtime tracking StorageController"))?
            .tracking_controllers |= 1 << 4;
        let not_low = !self._tracker.state.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).low;
        service.set_job_constraint(job, STORAGE_NOT_LOW, now, not_low)?;
        Ok(())
    }

    pub(crate) fn stop_job(&self, job: &crate::native_job_store::StoredJob) {
        let mut runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(runtime) = runtime.as_mut() {
            if runtime.tracking_controllers & (1 << 4) != 0 {
                runtime.tracking_controllers &= !(1 << 4);
                self.tracked.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&(Arc::as_ptr(&job.runtime) as usize));
            }
        }
    }

    /// StorageTracker has already updated its sticky-broadcast state. The caller holds the
    /// service mLock while the original controller walks its tracked JobStatus objects in
    /// reverse, but no Rust collection mutex is retained across JobStatus callbacks.
    pub(crate) fn update_tracked_jobs(&self, service: &JobSchedulerService,
        not_low: bool, now: i64) -> Result<Option<Vec<crate::native_job_store::StoredJob>>, ServiceError> {
        use crate::native_job_store::job_status::STORAGE_NOT_LOW;
        let jobs = self.tracked.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .values().cloned().collect::<Vec<_>>();
        let mut report_change = false;
        for job in jobs.iter().rev() {
            report_change |= service.set_job_constraint(job, STORAGE_NOT_LOW, now, not_low)?;
        }
        // StorageController passes its entire tracked ArraySet, not only changed members,
        // when any LOW transition changed a constraint.
        Ok(report_change.then_some(jobs))
    }
}
