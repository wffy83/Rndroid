// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/job/controllers/ComponentController.java
// Copyright (C) 2020 The Android Open Source Project

//! ComponentController's one broadcast identity and JobStatus service-process cache.
//! Both filters use the same ALL-user Context receiver. A matched broadcast evaluates the
//! actual JobSet under JobSchedulerService.mLock, including jobs restored before phase 600.

#[cfg(target_os = "android")]
use native_framework::native_intent;

use crate::native_job_store::{service::{JobSchedulerService, ServiceError}, StoredJob};
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeApplicationContext, NativeBroadcastReceiver, NativeBroadcastReceiverObject,
    NativeRegisteredReceiver, NativeSystemActivityThread, ReceiverCallbackError,
    ReceiverRegistrationSpec};
use native_intent::{ComponentName, IntentFilter};
use std::{collections::BTreeMap, sync::{Arc, Mutex, Weak}};

const PACKAGE_ADDED: &str = "android.intent.action.PACKAGE_ADDED";
const PACKAGE_CHANGED: &str = "android.intent.action.PACKAGE_CHANGED";
const USER_UNLOCKED: &str = "android.intent.action.USER_UNLOCKED";
const USER_STOPPED: &str = "android.intent.action.USER_STOPPED";
const MATCH_DIRECT_BOOT_AUTO: i64 = 0x1000_0000;

struct ComponentReceiver(Arc<ComponentController>);
impl NativeBroadcastReceiver for ComponentReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        self.0.on_receive(delivery).map_err(|error|
            ReceiverCallbackError::Original(error.into_callback_failure()))
    }
}

/// One ComponentController with its original ALL-user receiver and nullable process cache.
pub struct ComponentController {
    service: Weak<JobSchedulerService>,
    context: NativeApplicationContext,
    // SparseArrayMap<ComponentName,String>: presence and nullable processName are distinct.
    process_cache: Mutex<BTreeMap<(i32, ComponentName), Option<String>>>,
    receiver: Mutex<Option<NativeRegisteredReceiver>>,
}

impl ComponentController {
    /// Creates the original same-receiver package and user filters in registration order.
    pub fn new(service: &Arc<JobSchedulerService>, context: NativeApplicationContext,
        activity_thread: &NativeSystemActivityThread) -> Result<Arc<Self>, ServiceError> {
        let owner = Arc::new(Self { service: Arc::downgrade(service), context: context.clone(),
            process_cache: Mutex::new(BTreeMap::new()), receiver: Mutex::new(None) });
        // LoadedApk retains this one receiver object after the first successful registration,
        // including when the second registration throws. The strong callback matches the
        // process-lifetime Java registered receiver rather than silently dropping broadcasts.
        let object = NativeBroadcastReceiverObject::new(Box::new(ComponentReceiver(owner.clone())));
        let receiver = activity_thread.broadcast_receiver_in_context(&context, &object, None)
            .map_err(ServiceError::Receiver)?;
        let mut package_filter = IntentFilter::default();
        package_filter.add_action(PACKAGE_ADDED);
        package_filter.add_action(PACKAGE_CHANGED);
        package_filter.add_data_scheme("package");
        receiver.register_filter(ReceiverRegistrationSpec {
            filter: package_filter, package_name: context.package_name(), feature_id: None,
            receiver_id: None, required_permission: None, user_id: -1, flags: 0,
        }).map_err(ServiceError::Receiver)?;
        let mut user_filter = IntentFilter::default();
        user_filter.add_action(USER_UNLOCKED);
        user_filter.add_action(USER_STOPPED);
        receiver.register_filter(ReceiverRegistrationSpec {
                filter: user_filter, package_name: context.package_name(), feature_id: None,
                receiver_id: None, required_permission: None, user_id: -1, flags: 0,
            }).map_err(ServiceError::Receiver)?;
        *owner.receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(receiver);
        Ok(owner)
    }


    fn on_receive(&self, delivery: &BroadcastDelivery) -> Result<(), ServiceError> {
        let intent = &delivery.intent;
        match intent.action.as_deref() {
            Some(PACKAGE_ADDED) if intent.extra_replacing.unwrap_or(false) => {
                if let Some(package) = intent.data.scheme_specific_part.as_deref() {
                    self.update_for_package(intent.extra_uid.unwrap_or(-1) / 100_000, package)?;
                }
            },
            Some(PACKAGE_CHANGED) => {
                let changed = intent.extra_changed_component_name_list.as_ref()
                    .and_then(Option::as_ref).map_or(false, |items| !items.is_empty());
                if changed {
                    if let Some(package) = intent.data.scheme_specific_part.as_deref() {
                        self.update_for_package(intent.extra_uid.unwrap_or(-1) / 100_000, package)?;
                    }
                }
            },
            Some(USER_UNLOCKED | USER_STOPPED) =>
                self.update_for_user(intent.extra_user_handle.unwrap_or(0))?,
            _ => {},
        }
        Ok(())
    }

    fn update_for_package(&self, user: i32, package: &str) -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Incomplete(
            "ComponentController JobSchedulerService lifetime"))?;
        let _monitor = service.job_monitor().enter();
        self.process_cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|(cached_user, component), _| *cached_user != user
                || component.package_name() != package);
        let jobs = service.component_jobs(user, Some(package))?;
        self.update_jobs(&service, jobs)
    }

    fn update_for_user(&self, user: i32) -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Incomplete(
            "ComponentController JobSchedulerService lifetime"))?;
        let _monitor = service.job_monitor().enter();
        self.process_cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .retain(|(cached_user, _), _| *cached_user != user);
        let jobs = service.component_jobs(user, None)?;
        self.update_jobs(&service, jobs)
    }

    fn update_jobs(&self, service: &Arc<JobSchedulerService>, jobs: Vec<StoredJob>)
        -> Result<(), ServiceError> {
        let mut changed: Vec<StoredJob> = Vec::new();
        for job in jobs {
            if self.track_job(&job)? {
                changed.push(job);
            }
        }
        service.on_controller_jobs_changed(changed)
    }

    /// `maybeStartTrackingJobLocked` at phase 600 uses the same cache and mutable field but
    /// does not emit a controller-change callback for the initial JobStatus attachment.
    pub(crate) fn track_job(&self, job: &StoredJob) -> Result<bool, ServiceError> {
        let Some((package, class)) = job.info.service() else {
            return Err(ServiceError::Incomplete("restored JobStatus missing service component"));
        };
        let component = ComponentName::new(package, class);
        let user = job.key.calling_uid / 100_000;
        let process = self.process_name(user, &component)?;
        let mut field = job.service_process_name.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let changed = *field != process;
        *field = process;
        Ok(changed)
    }

    fn process_name(&self, user: i32, component: &ComponentName)
        -> Result<Option<String>, ServiceError> {
        let key = (user, component.clone());
        if let Some(process) = self.process_cache.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).get(&key).cloned() {
            return Ok(process);
        }
        let user_id = u32::try_from(user).map_err(|_| ServiceError::Dependency(
            format!("ComponentController invalid service user {user}")))?;
        let context = self.context.create_system_context_as_user(user_id);
        let manager = context.package_manager().map_err(ServiceError::Package)?
            .ok_or(ServiceError::Incomplete("ComponentController Context PackageManager"))?;
        let process = manager.service_info(component, MATCH_DIRECT_BOOT_AUTO)
            .map_err(ServiceError::Package)?.map(|info| info.processName);
        self.process_cache.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key, process.clone());
        Ok(process)
    }
}
