// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/job/controllers/IdleController.java
// Copyright (C) 2014 The Android Open Source Project

//! IdleController's original car/device tracker constructors and retained registrations.
//! This slot follows ConnectivityController and TimeController; neither is bypassed here.

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(target_os = "android")]
use native_framework::native_intent;

use crate::native_job_store::service::{JobSchedulerService, ServiceError};
use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeApplicationContext, NativeBroadcastReceiver, NativeBroadcastReceiverObject,
    NativeContextAlarmManager, NativeContextPowerManager, NativeContextUiModeManager,
    NativeRegisteredReceiver, NativeSystemActivityThread, ReceiverCallbackError,
    ReceiverRegistrationSpec};
use native_framework::native_alarm_manager_client::OnAlarmListener;
use crate::native_appscheduling_thread::AppSchedulingModuleThread;
use native_handler_runtime::{CallbackFailure, Handler};
use native_intent::IntentFilter;
use native_framework::native_ui_mode_manager_interface::{ProjectionListenerObject, ProjectionStateListener};
use std::sync::{Arc, Mutex, Weak};

use crate::native_job_store::resource_ids;

const FEATURE_AUTOMOTIVE: &str = "android.hardware.type.automotive";
const SCREEN_ON: &str = "android.intent.action.SCREEN_ON";
const SCREEN_OFF: &str = "android.intent.action.SCREEN_OFF";
const DREAMING_STARTED: &str = "android.intent.action.DREAMING_STARTED";
const DREAMING_STOPPED: &str = "android.intent.action.DREAMING_STOPPED";
const DOCK_IDLE: &str = "android.intent.action.DOCK_IDLE";
const DOCK_ACTIVE: &str = "android.intent.action.DOCK_ACTIVE";
const TRIGGER_IDLE: &str = "com.android.server.ACTION_TRIGGER_IDLE";
const GARAGE_ON: &str = "com.android.server.jobscheduler.GARAGE_MODE_ON";
const GARAGE_OFF: &str = "com.android.server.jobscheduler.GARAGE_MODE_OFF";
const FORCE_IDLE: &str = "com.android.server.jobscheduler.FORCE_IDLE";
const UNFORCE_IDLE: &str = "com.android.server.jobscheduler.UNFORCE_IDLE";

fn register_receiver(context: &NativeApplicationContext,
    activity_thread: &NativeSystemActivityThread, handler: &Handler,
    receiver: Box<dyn NativeBroadcastReceiver>, filter: IntentFilter)
    -> Result<NativeRegisteredReceiver, ServiceError> {
    let object = NativeBroadcastReceiverObject::new(receiver);
    let registered = activity_thread.broadcast_receiver_in_context(context, &object,
        Some(handler)).map_err(ServiceError::Receiver)?;
    registered.register_filter(ReceiverRegistrationSpec {
        filter, package_name: context.package_name(), feature_id: None,
        receiver_id: None, required_permission: None, user_id: context.user_id() as i32,
        flags: 0,
    }).map_err(ServiceError::Receiver)?;
    Ok(registered)
}

fn report_idle(service: &Weak<JobSchedulerService>, idle: bool) -> Result<(), ServiceError> {
    service.upgrade().ok_or(ServiceError::Order(
        "IdleController callback after JobSchedulerService release"))?
        .on_idle_state_changed(idle)
}

struct CarState {
    idle: bool,
    garage_mode: bool,
    forced: bool,
    screen_on: bool,
}
struct CarTracker {
    service: Weak<JobSchedulerService>,
    state: Mutex<CarState>,
}
struct CarReceiver(Arc<CarTracker>);
impl NativeBroadcastReceiver for CarReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        self.0.on_broadcast(delivery.intent.action.as_deref()).map_err(|error|
            ReceiverCallbackError::Original(CallbackFailure::new(error)))
    }
}
impl CarTracker {
    fn start(service: &Arc<JobSchedulerService>, context: &NativeApplicationContext,
        activity_thread: &NativeSystemActivityThread)
        -> Result<(Arc<Self>, NativeRegisteredReceiver), ServiceError> {
        let tracker = Arc::new(Self { service: Arc::downgrade(service),
            state: Mutex::new(CarState { idle: false, garage_mode: false,
                forced: false, screen_on: true }) });
        let mut filter = IntentFilter::default();
        for action in [SCREEN_ON, SCREEN_OFF, GARAGE_ON, GARAGE_OFF,
            FORCE_IDLE, UNFORCE_IDLE, TRIGGER_IDLE] { filter.add_action(action); }
        let handler = AppSchedulingModuleThread::get_handler()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?
            .ok_or(ServiceError::Incomplete("AppSchedulingModuleThread shared Handler"))?;
        let receiver = register_receiver(context, activity_thread, &handler,
            Box::new(CarReceiver(tracker.clone())), filter)?;
        Ok((tracker, receiver))
    }

    fn on_broadcast(&self, action: Option<&str>) -> Result<(), ServiceError> {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = state.idle;
        match action {
            Some(FORCE_IDLE) => { state.forced = true;
                state.idle = state.forced || state.garage_mode; },
            Some(UNFORCE_IDLE) => { state.forced = false;
                state.idle = state.forced || state.garage_mode; },
            Some(SCREEN_ON) => { state.screen_on = true;
                if !state.forced && !state.garage_mode { state.idle = false; } },
            Some(SCREEN_OFF) => state.screen_on = false,
            Some(GARAGE_ON) => { state.garage_mode = true;
                state.idle = state.forced || state.garage_mode; },
            Some(GARAGE_OFF) => { state.garage_mode = false;
                state.idle = state.forced || state.garage_mode; },
            Some(TRIGGER_IDLE) if !state.garage_mode && !state.screen_on => state.idle = true,
            _ => {},
        }
        let changed = before != state.idle;
        let idle = state.idle;
        drop(state);
        if changed { report_idle(&self.service, idle)?; }
        Ok(())
    }
}

struct DeviceState {
    idle: bool,
    screen_on: bool,
    dock_idle: bool,
    projection_active: bool,
    inactivity_threshold_ms: i64,
    idle_window_slop_ms: i64,
}
struct DeviceTracker {
    service: Weak<JobSchedulerService>,
    state: Mutex<DeviceState>,
    alarm: Option<NativeContextAlarmManager>,
    power: Option<NativeContextPowerManager>,
    alarm_listener: Mutex<Option<OnAlarmListener>>,
    handler: Handler,
    _ui_mode: Mutex<Option<NativeContextUiModeManager>>,
    _projection_listener: Mutex<Option<ProjectionListenerObject>>,
}
struct DeviceReceiver(Arc<DeviceTracker>);
impl NativeBroadcastReceiver for DeviceReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery,
        _pending: &mut BroadcastPendingResult) -> Result<(), ReceiverCallbackError> {
        self.0.on_broadcast(delivery.intent.action.as_deref()).map_err(|error|
            ReceiverCallbackError::Original(CallbackFailure::new(error)))
    }
}
struct ProjectionReceiver(Weak<DeviceTracker>);
impl ProjectionStateListener for ProjectionReceiver {
    fn on_projection_state_changed(&self, active_types: i32, _packages: Vec<String>)
        -> Result<(), CallbackFailure> {
        let tracker = self.0.upgrade().ok_or_else(|| CallbackFailure::new(
            ServiceError::Order("DeviceIdlenessTracker projection after release")))?;
        tracker.on_projection(active_types != 0).map_err(CallbackFailure::new)
    }
}

impl DeviceTracker {
    fn start(service: &Arc<JobSchedulerService>, context: &NativeApplicationContext,
        activity_thread: &NativeSystemActivityThread)
        -> Result<(Arc<Self>, NativeRegisteredReceiver), ServiceError> {
        // DeviceIdlenessTracker.startTracking reads the two actual overlaid Resources values
        // before obtaining either Context-cached manager or registering its receiver.
        let threshold = context.context_integer_classified(
            resource_ids::CONFIG_JOBSCHEDULERINACTIVITYIDLETHRESHOLD)
            .map_err(|error| ServiceError::Idle(CallbackFailure::new(error)))? as i64;
        let slop = context.context_integer_classified(
            resource_ids::CONFIG_JOBSCHEDULERIDLEWINDOWSLOP)
            .map_err(|error| ServiceError::Idle(CallbackFailure::new(error)))? as i64;
        let alarm = context.alarm_manager().map_err(ServiceError::IdleBinder)?;
        let power = context.power_manager().map_err(ServiceError::IdleBinder)?;
        let handler = AppSchedulingModuleThread::get_handler()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?
            .ok_or(ServiceError::Incomplete("AppSchedulingModuleThread shared Handler"))?;
        let tracker = Arc::new(Self { service: Arc::downgrade(service),
            state: Mutex::new(DeviceState { idle: false, screen_on: true,
                dock_idle: false, projection_active: false,
                inactivity_threshold_ms: threshold, idle_window_slop_ms: slop }),
            alarm, power, alarm_listener: Mutex::new(None), handler: handler.clone(),
            _ui_mode: Mutex::new(None),
            _projection_listener: Mutex::new(None) });
        let alarm_listener = OnAlarmListener::for_owner(&tracker, |owner| owner.on_alarm()
            .map_err(CallbackFailure::new));
        *tracker.alarm_listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(alarm_listener);
        let mut filter = IntentFilter::default();
        for action in [SCREEN_ON, SCREEN_OFF, DREAMING_STARTED, DREAMING_STOPPED,
            TRIGGER_IDLE, DOCK_IDLE, DOCK_ACTIVE] { filter.add_action(action); }
        let receiver = register_receiver(context, activity_thread, &handler,
            Box::new(DeviceReceiver(tracker.clone())), filter)?;
        // This lookup/registration is after AMS accepted the receiver, exactly as Java.
        let ui_mode = context.ui_mode_manager().map_err(ServiceError::Idle)?
            .ok_or(ServiceError::Incomplete("DeviceIdlenessTracker Context UiModeManager"))?;
        let executor = AppSchedulingModuleThread::get_executor()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?
            .ok_or(ServiceError::Incomplete("AppSchedulingModuleThread shared executor"))?;
        let projection = ProjectionListenerObject::new(Arc::new(ProjectionReceiver(
            Arc::downgrade(&tracker))));
        ui_mode.add_on_projection_state_changed_listener(-1,
            executor, &projection).map_err(ServiceError::UiMode)?;
        *tracker._ui_mode.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(ui_mode);
        *tracker._projection_listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(projection);
        Ok((tracker, receiver))
    }

    fn alarm_listener(&self) -> Result<OnAlarmListener, ServiceError> {
        self.alarm_listener.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or(ServiceError::Order("DeviceIdlenessTracker alarm listener"))
    }
    fn cancel_alarm(&self) -> Result<(), ServiceError> {
        let alarm = self.alarm.as_ref().ok_or(ServiceError::Incomplete(
            "DeviceIdlenessTracker Context AlarmManager"))?;
        alarm.cancel_listener(&self.alarm_listener()?).map_err(ServiceError::IdleBinder)
    }
    fn maybe_schedule_alarm(&self) -> Result<(), ServiceError> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if (state.screen_on && !state.dock_idle) || state.projection_active { return Ok(()); }
        let when = native_system_clock_client::elapsed_realtime()
            + state.inactivity_threshold_ms;
        let slop = state.idle_window_slop_ms;
        drop(state);
        let alarm = self.alarm.as_ref().ok_or(ServiceError::Incomplete(
            "DeviceIdlenessTracker Context AlarmManager"))?;
        alarm.set_listener(2, when, slop, 0, Some("JS idleness"),
            &self.alarm_listener()?, Some(&self.handler), None)
            .map_err(ServiceError::IdleBinder)
    }
    fn on_alarm(&self) -> Result<(), ServiceError> { self.handle_idle_trigger() }
    fn handle_idle_trigger(&self) -> Result<(), ServiceError> {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let notify = !state.idle && (!state.screen_on || state.dock_idle)
            && !state.projection_active;
        if notify { state.idle = true; }
        drop(state);
        if notify { report_idle(&self.service, true)?; }
        Ok(())
    }
    fn on_projection(&self, active: bool) -> Result<(), ServiceError> {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.projection_active == active { return Ok(()); }
        state.projection_active = active;
        let was_idle = state.idle;
        if active { state.idle = false; }
        drop(state);
        if active {
            self.cancel_alarm()?;
            if was_idle { report_idle(&self.service, false)?; }
        } else { self.maybe_schedule_alarm()?; }
        Ok(())
    }
    fn on_broadcast(&self, action: Option<&str>) -> Result<(), ServiceError> {
        match action {
            Some(DOCK_ACTIVE) => {
                if !self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).screen_on {
                    return Ok(());
                }
                if !self.power.as_ref().ok_or(ServiceError::Incomplete(
                    "DeviceIdlenessTracker Context PowerManager"))?
                    .is_interactive().map_err(ServiceError::IdleBinder)? { return Ok(()); }
                self.exit_idle()
            },
            Some(DREAMING_STOPPED) => {
                if !self.power.as_ref().ok_or(ServiceError::Incomplete(
                    "DeviceIdlenessTracker Context PowerManager"))?
                    .is_interactive().map_err(ServiceError::IdleBinder)? { return Ok(()); }
                self.exit_idle()
            },
            Some(SCREEN_ON) => self.exit_idle(),
            Some(DOCK_IDLE) => {
                let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                if !state.screen_on { return Ok(()); }
                state.dock_idle = true;
                drop(state);
                self.maybe_schedule_alarm()
            },
            Some(SCREEN_OFF | DREAMING_STARTED) => {
                let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.screen_on = false;
                state.dock_idle = false;
                drop(state);
                self.maybe_schedule_alarm()
            },
            Some(TRIGGER_IDLE) => self.handle_idle_trigger(),
            _ => Ok(()),
        }
    }
    fn exit_idle(&self) -> Result<(), ServiceError> {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let was_idle = state.idle;
        state.screen_on = true;
        state.dock_idle = false;
        state.idle = false;
        drop(state);
        self.cancel_alarm()?;
        if was_idle { report_idle(&self.service, false)?; }
        Ok(())
    }
}

/// One original IdleController selected by the actual Context PackageManager feature result.
/// This is an independent source consumer until the preceding Connectivity ctor is closed.
pub struct IdleController {
    _car: Option<(Arc<CarTracker>, NativeRegisteredReceiver)>,
    _device: Option<(Arc<DeviceTracker>, NativeRegisteredReceiver)>,
    tracked: std::sync::Mutex<std::collections::BTreeMap<usize, crate::native_job_store::StoredJob>>,
}
impl IdleController {
    /// Runs the car or device tracker startTracking synchronously at its original ctor slot.
    /// The original shared AppScheduling Handler and executor are reused, not recreated.
    pub fn new(service: &Arc<JobSchedulerService>, context: &NativeApplicationContext,
        activity_thread: &NativeSystemActivityThread) -> Result<Self, ServiceError> {
        let package_manager = context.package_manager().map_err(ServiceError::Package)?
            .ok_or(ServiceError::Incomplete("IdleController Context PackageManager"))?;
        let automotive = package_manager.has_system_feature(Some(FEATURE_AUTOMOTIVE), 0)
            .map_err(ServiceError::Package)?;
        if automotive {
            let car = CarTracker::start(service, context, activity_thread)?;
            Ok(Self { _car: Some(car), _device: None,
                tracked: std::sync::Mutex::new(std::collections::BTreeMap::new()) })
        } else {
            let device = DeviceTracker::start(service, context, activity_thread)?;
            Ok(Self { _car: None, _device: Some(device),
                tracked: std::sync::Mutex::new(std::collections::BTreeMap::new()) })
        }
    }

    pub(crate) fn is_idle(&self) -> bool {
        if let Some((tracker, _)) = &self._car {
            tracker.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).idle
        } else {
            self._device.as_ref().map_or(false, |(tracker, _)|
                tracker.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).idle)
        }
    }

    pub(crate) fn track_job(&self, service: &JobSchedulerService,
        job: &crate::native_job_store::StoredJob) -> Result<(), ServiceError> {
        use crate::native_job_store::job_status::IDLE;
        let required = {
            let runtime = job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let runtime = runtime.as_ref().ok_or(ServiceError::Order(
                "JobStatus runtime before IdleController"))?;
            (runtime.required | runtime.dynamic) & IDLE != 0
        };
        if !required { return Ok(()); }
        let now = native_system_clock_client::elapsed_realtime();
        self.tracked.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(Arc::as_ptr(&job.runtime) as usize, job.clone());
        job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or(ServiceError::Order("JobStatus runtime tracking IdleController"))?
            .tracking_controllers |= 1 << 3;
        service.set_job_constraint(job, IDLE, now, self.is_idle())?;
        Ok(())
    }

    pub(crate) fn stop_job(&self, job: &crate::native_job_store::StoredJob) {
        let mut runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(runtime) = runtime.as_mut() {
            if runtime.tracking_controllers & (1 << 3) != 0 {
                runtime.tracking_controllers &= !(1 << 3);
                self.tracked.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove(&(Arc::as_ptr(&job.runtime) as usize));
            }
        }
    }

    /// reportNewIdleState walks tracked jobs backwards under Job mLock, then passes the
    /// complete tracked ArraySet to StateChangedListener outside that monitor.
    pub(crate) fn update_tracked_jobs(&self, service: &JobSchedulerService, idle: bool,
        now: i64) -> Result<Vec<crate::native_job_store::StoredJob>, ServiceError> {
        use crate::native_job_store::job_status::IDLE;
        let jobs = self.tracked.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .values().cloned().collect::<Vec<_>>();
        for job in jobs.iter().rev() {
            service.set_job_constraint(job, IDLE, now, idle)?;
        }
        Ok(jobs)
    }
}
