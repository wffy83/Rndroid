// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DeviceIdleJobsController's original LocalService array references and receiver setup.
//! The leases retain DeviceIdle's actual int[] allocation, including in-place temp rewrites.

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(target_os = "android")]
use native_framework::native_intent;

use crate::native_job_store::service::{JobSchedulerService, ServiceError};
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeApplicationContext, NativeBroadcastReceiver, NativeBroadcastReceiverObject,
    NativeContextPowerManager, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use crate::native_appscheduling_thread::AppSchedulingModuleThread;
use crate::native_device_idle::{DeviceIdleInternal, PublishedAppIdArray};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use native_intent::IntentFilter;
use std::{collections::BTreeSet, sync::{Arc, Mutex, Weak}};

const DEVICE_IDLE_MODE_CHANGED: &str = "android.os.action.DEVICE_IDLE_MODE_CHANGED";
const LIGHT_DEVICE_IDLE_MODE_CHANGED: &str = "android.os.action.LIGHT_DEVICE_IDLE_MODE_CHANGED";
const POWER_SAVE_WHITELIST_CHANGED: &str = "android.os.action.POWER_SAVE_WHITELIST_CHANGED";
const POWER_SAVE_TEMP_WHITELIST_CHANGED: &str =
    "android.os.action.POWER_SAVE_TEMP_WHITELIST_CHANGED";
const PROCESS_BACKGROUND_JOBS: i32 = 1;
const BACKGROUND_JOBS_DELAY_MS: u64 = 3_000;

struct DeviceIdleDelayDispatcher(Mutex<Weak<DeviceIdleJobsController>>);
impl TypedEventDispatcher<()> for DeviceIdleDelayDispatcher {
    fn dispatch(&self, event: ()) {
        self.try_dispatch(event).expect("DeviceIdleJobsController Handler failed");
    }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        let owner = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade();
        owner.map_or(Ok(()), |owner| owner.process_background_jobs()
            .map_err(CallbackFailure::new))
    }
}

/// The two distinct Java int[] references cached by the Job controller under mLock.
pub(crate) struct DeviceIdleLeases {
    pub(crate) user: Arc<PublishedAppIdArray>,
    pub(crate) temporary: Arc<PublishedAppIdArray>,
}

struct DeviceIdleReceiver(Weak<DeviceIdleJobsController>);
impl NativeBroadcastReceiver for DeviceIdleReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        let Some(controller) = self.0.upgrade() else { return Ok(()); };
        controller.on_broadcast(delivery.intent.action.as_deref()).map_err(|error|
            ReceiverCallbackError::Original(CallbackFailure::new(error)))
    }
}

/// Controller's exact process-lifetime receiver and DeviceIdleInternal/PowerManager handles.
/// Construct only after ContentObserverController and before QuotaController.
pub struct DeviceIdleJobsController {
    service: Weak<JobSchedulerService>,
    local: Arc<DeviceIdleInternal>,
    power: Option<NativeContextPowerManager>,
    handler: Handler,
    delay_handler: TypedHandler<()>,
    _receiver: Mutex<Option<NativeRegisteredReceiver>>,
    allow_in_idle: Mutex<std::collections::BTreeMap<usize, crate::native_job_store::StoredJob>>,
    foreground_uids: Mutex<BTreeSet<i32>>,
}

impl DeviceIdleJobsController {
    /// Reads user whitelist then temporary whitelist in that order, caches their actual array
    /// leases, and registers one main-Handler receiver for the four original actions as ALL.
    pub fn new(service: &Arc<JobSchedulerService>, context: &NativeApplicationContext,
        activity_thread: &NativeSystemActivityThread,
        app_thread: &AppSchedulingModuleThread) -> Result<Arc<Self>, ServiceError> {
        let handler = app_thread.new_handler()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?;
        let power = context.power_manager().map_err(ServiceError::DeviceIdle)?;
        let local = DeviceIdleInternal::get().ok_or(ServiceError::Incomplete(
            "DeviceIdleJobsController DeviceIdleInternal LocalService"))?;
        let user = local.get_power_save_whitelist_user_app_ids()
            .map_err(ServiceError::DeviceIdle)?;
        let temporary = local.get_power_save_temp_whitelist_app_ids()
            .map_err(ServiceError::DeviceIdle)?;
        service.install_device_idle_leases(user, temporary)?;
        let dispatcher = Arc::new(DeviceIdleDelayDispatcher(Mutex::new(Weak::new())));
        let delay_handler = handler.typed(dispatcher.clone());
        let controller = Arc::new(Self { service: Arc::downgrade(service), local, power,
            handler, delay_handler, _receiver: Mutex::new(None),
            allow_in_idle: Mutex::new(std::collections::BTreeMap::new()),
            foreground_uids: Mutex::new(BTreeSet::new()) });
        *dispatcher.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Arc::downgrade(&controller);
        let object = NativeBroadcastReceiverObject::new(Box::new(DeviceIdleReceiver(
            Arc::downgrade(&controller))));
        let receiver = activity_thread.broadcast_receiver_in_context(context, &object, None)
            .map_err(ServiceError::Receiver)?;
        let mut filter = IntentFilter::default();
        filter.add_action(DEVICE_IDLE_MODE_CHANGED);
        filter.add_action(LIGHT_DEVICE_IDLE_MODE_CHANGED);
        filter.add_action(POWER_SAVE_WHITELIST_CHANGED);
        filter.add_action(POWER_SAVE_TEMP_WHITELIST_CHANGED);
        receiver.register_filter(ReceiverRegistrationSpec {
            filter, package_name: context.package_name(), feature_id: None,
            receiver_id: None, required_permission: None, user_id: -1, flags: 0,
        }).map_err(ServiceError::Receiver)?;
        *controller._receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(receiver);
        Ok(controller)
    }

    pub(crate) fn track_job(&self, job: &crate::native_job_store::StoredJob) -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Incomplete(
            "DeviceIdleJobsController service lifetime"))?;
        let flags = job.info.fields().flags;
        if flags & (1 << 1) != 0 {
            self.allow_in_idle.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(Arc::as_ptr(&job.runtime) as usize, job.clone());
        }
        self.update_task_state(&service, job, native_system_clock_client::elapsed_realtime())?;
        Ok(())
    }

    pub(crate) fn stop_job(&self, job: &crate::native_job_store::StoredJob) {
        if job.info.fields().flags & (1 << 1) != 0 {
            self.allow_in_idle.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .remove(&(Arc::as_ptr(&job.runtime) as usize));
        }
    }

    fn update_task_state(&self, service: &JobSchedulerService, job: &crate::native_job_store::StoredJob,
        now: i64) -> Result<bool, ServiceError> {
        use crate::native_job_store::job_status::DEVICE_NOT_DOZING;
        let (device_idle, whitelisted, temporarily_whitelisted) =
            service.device_idle_state_for(job)?;
        let foreground = self.foreground_uids.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).contains(&job.source_uid);
        let allow_in_idle = job.info.fields().flags & (1 << 1) != 0
            && (foreground || temporarily_whitelisted);
        let enabled = !device_idle || whitelisted || allow_in_idle;
        job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or(ServiceError::Order(
                "JobStatus runtime before DeviceIdleJobsController"))?
            .app_has_doze_exemption = whitelisted;
        service.set_job_constraint(job, DEVICE_NOT_DOZING, now, enabled)
    }

    fn process_background_jobs(&self) -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Order(
            "DeviceIdleJobsController service before delayed JobSet update"))?;
        let _lock = service.job_monitor().enter();
        let now = native_system_clock_client::elapsed_realtime();
        let mut changed = Vec::new();
        for job in service.background_jobs(0)? {
            if self.update_task_state(&service, &job, now)? { changed.push(job); }
        }
        if !changed.is_empty() { service.on_controller_jobs_changed(changed)?; }
        Ok(())
    }

    fn update_idle_mode(&self, service: &Arc<JobSchedulerService>, enabled: bool)
        -> Result<(), ServiceError> {
        let changed = {
            let _lock = service.job_monitor().enter();
            let changed = service.set_device_idle_mode_state(enabled)?;
            let now = native_system_clock_client::elapsed_realtime();
            if enabled { self.handler.remove_messages(PROCESS_BACKGROUND_JOBS); }
            let foreground = self.foreground_uids.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            for job in service.background_jobs(0)? {
                if enabled || job.info.fields().flags & (1 << 4) != 0
                    || foreground.contains(&job.source_uid) {
                    self.update_task_state(service, &job, now)?;
                }
            }
            if !enabled {
                match self.delay_handler.send_delayed((), BACKGROUND_JOBS_DELAY_MS,
                    MessageOptions { what: PROCESS_BACKGROUND_JOBS, ..Default::default() }) {
                    Ok(()) | Err(HandlerError::QueueClosed) => {},
                    Err(error) => return Err(ServiceError::Dispatch(error.to_string())),
                }
            }
            changed
        };
        if changed { service.on_device_idle_state_changed(enabled)?; }
        Ok(())
    }

    fn on_broadcast(&self, action: Option<&str>) -> Result<(), ServiceError> {
        let service = self.service.upgrade().ok_or(ServiceError::Incomplete(
            "DeviceIdleJobsController service lifetime"))?;
        match action {
            Some(POWER_SAVE_WHITELIST_CHANGED) => {
                let _lock = service.job_monitor().enter();
                service.refresh_device_idle_user_lease(&self.local)
            },
            Some(POWER_SAVE_TEMP_WHITELIST_CHANGED) => {
                let _lock = service.job_monitor().enter();
                service.refresh_device_idle_temp_lease(&self.local)?;
                let now = native_system_clock_client::elapsed_realtime();
                let jobs = self.allow_in_idle.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .values().cloned().collect::<Vec<_>>();
                let mut changed = Vec::new();
                for job in jobs {
                    if self.update_task_state(&service, &job, now)? { changed.push(job); }
                }
                if !changed.is_empty() { service.on_controller_jobs_changed(changed)?; }
                Ok(())
            },
            Some(DEVICE_IDLE_MODE_CHANGED | LIGHT_DEVICE_IDLE_MODE_CHANGED) => {
                let enabled = match &self.power {
                    Some(power) => power.is_device_idle_mode()
                        .and_then(|idle| if idle { Ok(true) }
                            else { power.is_light_device_idle_mode() })
                        .map_err(ServiceError::DeviceIdle)?,
                    None => false,
                };
                self.update_idle_mode(&service, enabled)
            },
            _ => Ok(()),
        }
    }
}
