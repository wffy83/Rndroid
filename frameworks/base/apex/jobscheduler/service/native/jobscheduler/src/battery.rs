// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! JobSchedulerService.BatteryStateTracker's registration and live state input.
//! BatteryController's later PowerTracker registration stays ordered after IdleController.

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(target_os = "android")]
use native_framework::native_intent;

use crate::native_job_store::service::{JobSchedulerService, ServiceError};
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeApplicationContext, NativeBroadcastReceiver,
    NativeBroadcastReceiverObject, NativeRegisteredReceiver, NativeSystemActivityThread,
    ReceiverCallbackError, ReceiverRegistrationSpec};
use native_framework::native_battery_broadcast_payload::BatterySequencePayload;
use crate::battery_service::BatteryManagerInternal;
use crate::native_appscheduling_thread::AppSchedulingModuleThread;
use native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions,
    TypedEventDispatcher};
use native_intent::IntentFilter;
use std::sync::{Arc, Mutex, Weak};

const ACTION_BATTERY_LOW: &str = "android.intent.action.BATTERY_LOW";
const ACTION_BATTERY_OKAY: &str = "android.intent.action.BATTERY_OKAY";
const ACTION_CHARGING: &str = "android.os.action.CHARGING";
const ACTION_DISCHARGING: &str = "android.os.action.DISCHARGING";
const ACTION_POWER_CONNECTED: &str = "android.intent.action.ACTION_POWER_CONNECTED";
const ACTION_POWER_DISCONNECTED: &str = "android.intent.action.ACTION_POWER_DISCONNECTED";
const BATTERY_PLUGGED_ANY: i32 = 15;

pub(crate) enum BatteryEvent { Low, Okay, Charging, Discharging, Other }

struct BatteryReceiver(Weak<JobSchedulerService>);
impl NativeBroadcastReceiver for BatteryReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        let Some(service) = self.0.upgrade() else { return Ok(()); };
        let sequence = BatterySequencePayload::decode_optional(&delivery.owner_payload)
            .map_err(|error| ReceiverCallbackError::Original(CallbackFailure::new(error)))?
            .map(|payload| payload.sequence);
        let event = match delivery.intent.action.as_deref() {
            Some(ACTION_BATTERY_LOW) => BatteryEvent::Low,
            Some(ACTION_BATTERY_OKAY) => BatteryEvent::Okay,
            Some(ACTION_CHARGING) => BatteryEvent::Charging,
            Some(ACTION_DISCHARGING) => BatteryEvent::Discharging,
            _ => BatteryEvent::Other,
        };
        service.on_battery_broadcast(event, sequence)
            .map_err(|error| ReceiverCallbackError::Original(CallbackFailure::new(error)))
    }
}

/// Process-lifetime receiver identity and BatteryManagerInternal initialization performed
/// immediately after JobStore.initAsync, before any StateController constructor.
pub(crate) struct BatteryStateTracker {
    _receiver: Mutex<Option<NativeRegisteredReceiver>>,
}

impl BatteryStateTracker {
    pub(crate) fn start(service: &Arc<JobSchedulerService>,
        context: &NativeApplicationContext,
        activity_thread: &NativeSystemActivityThread) -> Result<Arc<Self>, ServiceError> {
        let tracker = Arc::new(Self { _receiver: Mutex::new(None) });
        let object = NativeBroadcastReceiverObject::new(Box::new(BatteryReceiver(
            Arc::downgrade(service))));
        let receiver = activity_thread.broadcast_receiver_in_context(context, &object, None)
            .map_err(ServiceError::Receiver)?;
        let mut filter = IntentFilter::default();
        filter.add_action(ACTION_BATTERY_LOW);
        filter.add_action(ACTION_BATTERY_OKAY);
        filter.add_action(ACTION_CHARGING);
        filter.add_action(ACTION_DISCHARGING);
        receiver.register_filter(ReceiverRegistrationSpec {
            filter, package_name: context.package_name(), feature_id: None,
            receiver_id: None, required_permission: None,
            user_id: context.user_id() as i32, flags: 0,
        }).map_err(ServiceError::Receiver)?;
        *tracker._receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(receiver);

        let battery = BatteryManagerInternal::get().ok_or(ServiceError::Incomplete(
            "BatteryStateTracker BatteryManagerInternal LocalService"))?;
        service.initialize_battery_state(!battery.get_battery_level_low(),
            battery.is_powered(BATTERY_PLUGGED_ANY));
        Ok(tracker)
    }
}

/// BatteryController's second receiver uses this filter and the same BatteryManagerInternal
/// source, but must only be constructed after IdleController in the original controller list.
fn power_tracker_filter() -> IntentFilter {
    let mut filter = IntentFilter::default();
    filter.add_action(ACTION_POWER_CONNECTED);
    filter.add_action(ACTION_POWER_DISCONNECTED);
    filter
}

fn initial_power_connected() -> Result<bool, ServiceError> {
    let battery = BatteryManagerInternal::get().ok_or(ServiceError::Incomplete(
        "BatteryController BatteryManagerInternal LocalService"))?;
    Ok(battery.is_powered(BATTERY_PLUGGED_ANY))
}

struct PowerReceiver(Weak<JobSchedulerService>);
impl NativeBroadcastReceiver for PowerReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        let Some(service) = self.0.upgrade() else { return Ok(()); };
        let connected = match delivery.intent.action.as_deref() {
            Some(ACTION_POWER_CONNECTED) => Some(true),
            Some(ACTION_POWER_DISCONNECTED) => Some(false),
            _ => None,
        };
        service.on_power_broadcast(connected)
            .map_err(|error| ReceiverCallbackError::Original(CallbackFailure::new(error)))
    }
}

struct BatteryReportDispatcher(Arc<JobSchedulerService>);
impl TypedEventDispatcher<()> for BatteryReportDispatcher {
    fn dispatch(&self, _: ()) {
        self.try_dispatch(()).expect("BatteryController report callback failed");
    }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        self.0.report_battery_controller_state().map_err(CallbackFailure::new)
    }
}

/// Later BatteryController PowerTracker, constructed after IdleController and before
/// StorageController. This registration does not itself claim controller execution readiness.
pub struct BatteryController {
    _receiver: NativeRegisteredReceiver,
    // Java ArraySet<JobStatus> is object-identity based. A same-key replacement may be tracked
    // while the previous running object is still finishing; stopping the old one must not drop
    // the new one's battery membership.
    tracked: Mutex<std::collections::BTreeMap<usize, crate::native_job_store::StoredJob>>,
    top_started: Mutex<std::collections::BTreeSet<usize>>,
}
impl BatteryController {
    pub(crate) fn on_battery_state_changed(&self,
        service: &Arc<JobSchedulerService>) -> Result<(), ServiceError> {
        let handler = AppSchedulingModuleThread::get_handler()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?
            .ok_or(ServiceError::Incomplete("AppSchedulingModuleThread shared Handler"))?
            .typed(Arc::new(BatteryReportDispatcher(service.clone())));
        match handler.send((), MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(ServiceError::Dispatch(error.to_string())),
        }
    }

    /// Registers the two original power actions on the same Context/main Handler, then reads
    /// BatteryManagerInternal.isPowered(BATTERY_PLUGGED_ANY) to initialize PowerTracker.
    pub fn new(service: &Arc<JobSchedulerService>, context: &NativeApplicationContext,
        activity_thread: &NativeSystemActivityThread) -> Result<Self, ServiceError> {
        let object = NativeBroadcastReceiverObject::new(Box::new(PowerReceiver(
            Arc::downgrade(service))));
        let receiver = activity_thread.broadcast_receiver_in_context(context, &object, None)
            .map_err(ServiceError::Receiver)?;
        receiver.register_filter(ReceiverRegistrationSpec {
            filter: power_tracker_filter(), package_name: context.package_name(),
            feature_id: None, receiver_id: None, required_permission: None,
            user_id: context.user_id() as i32, flags: 0,
        }).map_err(ServiceError::Receiver)?;
        service.initialize_power_connected(initial_power_connected()?);
        Ok(Self { _receiver: receiver,
            tracked: Mutex::new(std::collections::BTreeMap::new()),
            top_started: Mutex::new(std::collections::BTreeSet::new()) })
    }

    pub(crate) fn track_job(&self, service: &JobSchedulerService,
        job: &crate::native_job_store::StoredJob) -> Result<(), ServiceError> {
        use crate::native_job_store::job_status::{BATTERY_NOT_LOW, CHARGING};
        let tracked = {
            let runtime = job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let runtime = runtime.as_ref().ok_or(ServiceError::Order(
                "JobStatus runtime before BatteryController"))?;
            (runtime.required | runtime.dynamic) & (CHARGING | BATTERY_NOT_LOW) != 0
        };
        if !tracked {
            return Ok(());
        }
        let now = native_system_clock_client::elapsed_realtime();
        self.tracked.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(Arc::as_ptr(&job.runtime) as usize, job.clone());
        job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or(ServiceError::Order(
                "JobStatus runtime tracking BatteryController"))?
            .tracking_controllers |= 1;
        let not_low = service.is_battery_not_low();
        let top_exempt = service.uid_bias(job.source_uid) == 40
            || self.top_started.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .contains(&(Arc::as_ptr(&job.runtime) as usize));
        let charging = if top_exempt { service.is_power_connected() }
            else { service.is_battery_charging() && not_low };
        let wants_charging = {
            let runtime = job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let runtime = runtime.as_ref().ok_or(ServiceError::Order(
                "JobStatus runtime before BatteryController charging"))?;
            (runtime.required | runtime.dynamic) & CHARGING != 0
        };
        if wants_charging {
            service.set_job_constraint(job, CHARGING, now, charging)?;
        }
        service.set_job_constraint(job, BATTERY_NOT_LOW, now, not_low)?;
        Ok(())
    }

    /// PowerTracker's synchronous report runs under JobSchedulerService.mLock. The later
    /// BatteryStateTracker callback posts this same report on AppSchedulingModuleThread.
    pub(crate) fn report_new_charging_state(&self,
        service: &Arc<JobSchedulerService>) -> Result<(), ServiceError> {
        use crate::native_job_store::job_status::{BATTERY_NOT_LOW, CHARGING};
        let power_connected = service.is_power_connected();
        let battery_not_low = service.is_battery_not_low();
        let stable_power = service.is_battery_charging() && battery_not_low;
        service.log_battery_constraint_states(stable_power, battery_not_low);
        let now = native_system_clock_client::elapsed_realtime();
        service.set_flexible_battery_constraints()?;
        let tracked = self.tracked.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values().rev().cloned().collect::<Vec<_>>();
        let mut changed = Vec::new();
        for job in tracked {
            let wants = {
                let runtime = job.runtime.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let runtime = runtime.as_ref().ok_or(ServiceError::Order(
                    "JobStatus runtime before BatteryController report"))?;
                runtime.required | runtime.dynamic
            };
            let mut job_changed = false;
            if wants & CHARGING != 0 {
                let top_exempt = service.uid_bias(job.source_uid) == 40
                    || self.top_started.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .contains(&(Arc::as_ptr(&job.runtime) as usize));
                let allow_connected = top_exempt && job.effective_priority()
                    .map_err(|error| ServiceError::Store(error.to_string()))? >= 300;
                job_changed |= service.set_job_constraint(&job, CHARGING, now,
                    if allow_connected { power_connected } else { stable_power })?;
            }
            if wants & BATTERY_NOT_LOW != 0 {
                job_changed |= service.set_job_constraint(&job, BATTERY_NOT_LOW,
                    now, battery_not_low)?;
            }
            if job_changed { changed.push(job); }
        }
        if stable_power || battery_not_low { service.post_greedy_job_check() }
        else { service.on_controller_jobs_changed(changed) }
    }

    pub(crate) fn stop_job(&self, job: &crate::native_job_store::StoredJob) {
        let mut runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(runtime) = runtime.as_mut() {
            if runtime.tracking_controllers & 1 != 0 {
                runtime.tracking_controllers &= !1;
                self.tracked.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&(Arc::as_ptr(&job.runtime) as usize));
                self.unprepare_from_execution(job);
            }
        }
    }

    pub(crate) fn prepare_for_execution(&self, service: &JobSchedulerService,
        job: &crate::native_job_store::StoredJob) -> Result<(), ServiceError> {
        use crate::native_job_store::job_status::{BATTERY_NOT_LOW, CHARGING};
        let needs_battery = {
            let runtime = job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let runtime = runtime.as_ref().ok_or(ServiceError::Order(
                "JobStatus runtime before BatteryController prepare"))?;
            (runtime.required | runtime.dynamic) & (CHARGING | BATTERY_NOT_LOW) != 0
        };
        if !needs_battery {
            return Ok(());
        }
        if service.uid_bias(job.source_uid) == 40 {
            self.top_started.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(Arc::as_ptr(&job.runtime) as usize);
        }
        Ok(())
    }

    pub(crate) fn unprepare_from_execution(&self, job: &crate::native_job_store::StoredJob) {
        self.top_started.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&(Arc::as_ptr(&job.runtime) as usize));
    }
}
