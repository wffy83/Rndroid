// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/apex/jobscheduler/service/java/com/android/server/job/JobServiceContext.java
// Copyright (C) 2014 The Android Open Source Project

//! One JobServiceContext on the shared AppScheduling looper. Its mutable execution state is
//! guarded by JobSchedulerService.mLock; Rust mutexes only protect short field borrows.

#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(target_os = "android")]
use native_framework::native_activity_manager_framework_client;
#[cfg(target_os = "android")]
use native_framework::native_framework_stats_log_job_client;
#[cfg(target_os = "android")]
use native_framework::native_intent;
#[cfg(target_os = "android")]
use native_framework::native_log_output;
#[cfg(target_os = "android")]
use native_framework::native_log_wtf;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_job_store::{concurrency_manager::JobConcurrencyManager,
    job_status::{BATTERY_NOT_LOW, CHARGING, CONNECTIVITY, CONTENT_TRIGGER, DEADLINE, IDLE,
        STORAGE_NOT_LOW, TIMING_DELAY},
    job_package_tracker::JobPackageTracker, service::{JobSchedulerService, ServiceError},
    StoredJob};
use binder::{Interface, SpIBinder};
use crate::native_battery_stats_device_idle::BatteryStatsServiceClient;
use native_framework::native_activity_thread_runtime::{BindServiceRequest, NativeApplicationContext,
    NativeContextPowerManager, NativeServiceConnection, NativeServiceConnectionCallbacks,
    NativeSystemActivityThread, ContextBindError};
use crate::native_appscheduling_thread::AppSchedulingModuleThread;
use crate::native_tare_service::EconomyManagerInternal;
use native_expresslog_counter::histogram::{Histogram, ScaledRangeOptions};
use native_framework_stats_log_job_client::{scheduled_job_state_changed,
    ScheduledJobStateChanged};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions, TypedEventDispatcher,
    TypedHandler};
use native_intent::{ComponentName, Intent};
#[cfg(target_os = "android")]
use native_framework::native_job_callback_client::{self, IJobCallback, JobCallback};
#[cfg(not(target_os = "android"))]
use native_job_callback_client::{self, IJobCallback, JobCallback};
#[cfg(target_os = "android")]
use native_framework::native_job_parameters_client::{JobParameters, JobParametersFields};
#[cfg(not(target_os = "android"))]
use native_job_parameters_client::{JobParameters, JobParametersFields};
#[cfg(target_os = "android")]
use native_framework::native_job_service_client::JobService;
#[cfg(not(target_os = "android"))]
use native_job_service_client::JobService;
use native_monitor_client::Monitor;
use native_framework::native_power_manager_client::PowerWakeLock;
use native_system_clock_client::elapsed_realtime;
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, Weak};

const VERB_BINDING: i32 = 0;
const VERB_STARTING: i32 = 1;
const VERB_EXECUTING: i32 = 2;
const VERB_STOPPING: i32 = 3;
const VERB_FINISHED: i32 = 4;
const WORK_TYPE_NONE: i32 = 0;
const BIND_AUTO_CREATE: u64 = 0x0001;
const BIND_NOT_FOREGROUND: u64 = 0x0004;
const BIND_NOT_PERCEPTIBLE: u64 = 0x0100;
const BIND_NOT_APP_COMPONENT_USAGE: u64 = 0x8000;
const BIND_ALMOST_PERCEPTIBLE: u64 = 0x1_0000;
const BIND_BYPASS_POWER_NETWORK_RESTRICTIONS: u64 = 0x2_0000;
const BIND_BYPASS_USER_NETWORK_RESTRICTIONS: u64 = 0x1_0000_0000;
const TRACE_TAG_SYSTEM_SERVER: u64 = 1 << 19;
static ENQUEUED_WORK_AT_START: OnceCell<Histogram> = OnceCell::new();

enum SlowResponseKind { Binding, Starting, Stopping, Notification }
impl SlowResponseKind {
    fn original_fields(&self) -> (bool, bool, &'static str, &'static str, &'static str) {
        match self {
            Self::Binding => (false, true,
                "job_scheduler.value_cntr_w_uid_slow_app_response_binding",
                "timed out while binding", "Timed out while trying to bind"),
            Self::Starting => (false, true,
                "job_scheduler.value_cntr_w_uid_slow_app_response_on_start_job",
                "timed out while starting", "No response to onStartJob"),
            Self::Stopping => (true, false,
                "job_scheduler.value_cntr_w_uid_slow_app_response_on_stop_job",
                "timed out while stopping", "No response to onStopJob"),
            Self::Notification => (true, true,
                "job_scheduler.value_cntr_w_uid_slow_app_response_set_notification",
                "timed out while stopping", "required notification not provided"),
        }
    }
}

struct ExecutionState {
    available: bool,
    verb: i32,
    preferred_uid: i32,
    running_job: Option<StoredJob>,
    running_work_type: i32,
    running_callback: Option<SpIBinder>,
    callback_generation: u64,
    params: Option<JobParameters>,
    bound_service: Option<JobService>,
    wake_lock: Option<Arc<PowerWakeLock>>,
    execution_start_elapsed: i64,
    last_duration_stamp_elapsed: i64,
    minimum_execution_ms: i64,
    maximum_execution_ms: i64,
    timeout_elapsed: i64,
    started_with_foreground_flag: bool,
    cancelled: bool,
    pending_stop_reason: i32,
    pending_internal_stop_reason: i32,
    pending_debug_stop_reason: Option<String>,
    death_mark_stop_reason: i32,
    death_mark_internal_stop_reason: i32,
    death_mark_debug_reason: Option<String>,
    stopped_reason: Option<String>,
    stopped_time: i64,
    awaiting_notification: bool,
}

struct JobStateAtomContext<'a> {
    battery_name: &'a str,
    state: i32,
    internal_stop_reason: i32,
    public_stop_reason: i32,
    deadline_expired: bool,
    expedited: bool,
    user_initiated: bool,
    start_elapsed: i64,
}

struct TimeoutDispatcher(Weak<JobServiceContext>);
impl TypedEventDispatcher<u64> for TimeoutDispatcher {
    fn dispatch(&self, generation: u64) {
        self.try_dispatch(generation).expect("JobServiceContext timeout callback failed");
    }
    fn try_dispatch(&self, generation: u64) -> Result<(), CallbackFailure> {
        self.0.upgrade().map_or(Ok(()), |context|
            context.on_timeout(generation).map_err(ServiceError::into_callback_failure))
    }
}

struct ServiceConnection(Weak<JobServiceContext>);
impl NativeServiceConnectionCallbacks for ServiceConnection {
    fn on_service_connected(&self, component: &ComponentName, endpoint: &SpIBinder)
        -> Result<(), String> {
        self.0.upgrade().map_or(Ok(()), |context|
            context.on_service_connected(component, endpoint).map_err(|error| error.to_string()))
    }
    fn on_service_disconnected(&self, component: &ComponentName) -> Result<(), String> {
        self.0.upgrade().map_or(Ok(()), |context|
            context.on_service_disconnected(component).map_err(|error| error.to_string()))
    }
    fn on_binding_died(&self, component: &ComponentName) -> Result<(), String> {
        self.0.upgrade().map_or(Ok(()), |context|
            context.on_binding_died(component).map_err(|error| error.to_string()))
    }
    fn on_null_binding(&self, component: &ComponentName) -> Result<(), String> {
        self.0.upgrade().map_or(Ok(()), |context|
            context.on_null_binding(component).map_err(|error| error.to_string()))
    }
    fn on_service_connected_typed(&self, component: &ComponentName, endpoint: &SpIBinder)
        -> Result<(), CallbackFailure> {
        self.0.upgrade().map_or(Ok(()), |context|
            context.on_service_connected(component, endpoint).map_err(ServiceError::into_callback_failure))
    }
    fn on_service_disconnected_typed(&self, component: &ComponentName)
        -> Result<(), CallbackFailure> {
        self.0.upgrade().map_or(Ok(()), |context|
            context.on_service_disconnected(component).map_err(ServiceError::into_callback_failure))
    }
    fn on_binding_died_typed(&self, component: &ComponentName)
        -> Result<(), CallbackFailure> {
        self.0.upgrade().map_or(Ok(()), |context|
            context.on_binding_died(component).map_err(ServiceError::into_callback_failure))
    }
    fn on_null_binding_typed(&self, component: &ComponentName)
        -> Result<(), CallbackFailure> {
        self.0.upgrade().map_or(Ok(()), |context|
            context.on_null_binding(component).map_err(ServiceError::into_callback_failure))
    }
}

struct RunningCallback(Arc<JobServiceContext>, u64);
impl Interface for RunningCallback {}
impl IJobCallback for RunningCallback {
    fn acknowledge_start_message(&self, id: i32, ongoing: bool) -> binder::Result<()> {
        self.0.acknowledge_start(self.1, id, ongoing)
    }
    fn acknowledge_stop_message(&self, id: i32, reschedule: bool) -> binder::Result<()> {
        self.0.acknowledge_stop(self.1, id, reschedule)
    }
    fn job_finished(&self, id: i32, reschedule: bool) -> binder::Result<()> {
        self.0.job_finished(self.1, id, reschedule)
    }
    fn set_notification(&self, id: i32, notification_id: i32,
        notification: Option<&native_framework::native_notification::NotificationLease>, end_policy: i32)
        -> binder::Result<()> {
        self.0.set_notification(self.1, id, notification_id, notification, end_policy)
    }
}

/// One idle context has distinct JobServiceHandler identity on the shared AppScheduling looper.
pub(crate) struct JobServiceContext {
    context: NativeApplicationContext,
    lock: Arc<Monitor>,
    service: Weak<JobSchedulerService>,
    concurrency: Weak<JobConcurrencyManager>,
    activity_manager: Option<ActivityManagerInternal>,
    battery_stats: Option<Arc<BatteryStatsServiceClient>>,
    economy: Option<EconomyManagerInternal>,
    tracker: Arc<JobPackageTracker>,
    callback_handler: Handler,
    timeout_handler: TypedHandler<u64>,
    bind_timeout_ms: i64,
    op_timeout_ms: i64,
    notification_timeout_ms: i64,
    activity_thread: Arc<NativeSystemActivityThread>,
    connection: NativeServiceConnection,
    power: Option<NativeContextPowerManager>,
    execution: Mutex<ExecutionState>,
}

impl JobServiceContext {
    pub(crate) fn running_job(&self) -> Option<StoredJob> {
        self.execution.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .running_job.clone()
    }

    pub(crate) fn running_work_type(&self) -> i32 {
        self.execution.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .running_work_type
    }

    pub(crate) fn preferred_uid(&self) -> i32 {
        self.execution.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .preferred_uid
    }

    pub(crate) fn clear_preferred_uid(&self) {
        self.execution.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .preferred_uid = -1;
    }

    pub(crate) fn cancel_executing_job(self: &Arc<Self>, stop_reason: i32,
        internal_reason: i32, debug_reason: Option<&str>) -> Result<(), ServiceError> {
        let _lock = self.lock.enter();
        let (verb, job, start, minimum) = {
            let execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (execution.verb, execution.running_job.clone(),
                execution.execution_start_elapsed, execution.minimum_execution_ms)
        };
        if verb == VERB_FINISHED || verb == VERB_STOPPING { return Ok(()); }
        let Some(job) = job else { return Ok(()); };
        let started_ej = job.runtime.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).as_ref()
            .ok_or(ServiceError::Order("JobStatus runtime before cancel"))?
            .started_as_expedited_job;
        if started_ej && stop_reason == 10
            && elapsed_realtime() < start.wrapping_add(minimum) {
            let mut execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            execution.pending_stop_reason = stop_reason;
            execution.pending_internal_stop_reason = internal_reason;
            execution.pending_debug_stop_reason = debug_reason.map(str::to_owned);
            return Ok(());
        }
        self.set_stop_reason(stop_reason, internal_reason, debug_reason);
        if stop_reason == 2 {
            self.execution.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .preferred_uid = job.key.calling_uid;
        }
        if verb == VERB_EXECUTING { self.send_stop_message(debug_reason) }
        else {
            let mut execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            execution.cancelled = true;
            if let Some(reason) = debug_reason {
                if execution.stopped_reason.is_none() {
                    execution.stopped_reason = Some(reason.to_owned());
                    execution.stopped_time = elapsed_realtime();
                }
            }
            Ok(())
        }
    }

    pub(crate) fn remaining_guaranteed_time_ms(&self, now_elapsed: i64) -> i64 {
        let execution = self.execution.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        execution.execution_start_elapsed.wrapping_add(execution.minimum_execution_ms)
            .wrapping_sub(now_elapsed).max(0)
    }

    fn abort_unbound_start(&self) -> Result<(), ServiceError> {
        let wake = {
            let mut execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            execution.running_job = None;
            execution.running_work_type = WORK_TYPE_NONE;
            execution.running_callback = None;
            execution.params = None;
            execution.execution_start_elapsed = 0;
            execution.wake_lock.clone()
        };
        wake.ok_or_else(original_null_failure)?.release().map_err(ServiceError::JobBinder)?;
        self.execution.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .verb = VERB_FINISHED;
        self.callback_handler.remove_messages(0);
        Ok(())
    }

    fn write_state_atom(&self, service: &JobSchedulerService, job: &StoredJob,
        context: JobStateAtomContext<'_>) -> Result<(), ServiceError> {
        let fields = job.info.fields();
        let runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order("JobStatus runtime before start atom"))?
            .clone();
        let effective_priority = job.effective_priority()
            .map_err(|error| ServiceError::Store(error.to_string()))?;
        let required = runtime.required;
        let satisfied = runtime.satisfied;
        scheduled_job_state_changed(&ScheduledJobStateChanged {
            uid: job.source_uid, job_name: context.battery_name, state: context.state,
            internal_stop_reason: context.internal_stop_reason,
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
            is_running_as_expedited_job: context.expedited,
            public_stop_reason: context.public_stop_reason,
            is_prefetch: fields.flags & (1 << 2) != 0,
            requested_priority: fields.priority, effective_priority,
            num_previous_attempts: runtime.num_failures.wrapping_add(runtime.num_system_stops),
            deadline_ms: fields.max_delay,
            is_deadline_constraint_satisfied: context.deadline_expired,
            is_charging_constraint_satisfied: satisfied & CHARGING != 0,
            is_battery_not_low_constraint_satisfied: satisfied & BATTERY_NOT_LOW != 0,
            is_storage_not_low_constraint_satisfied: satisfied & STORAGE_NOT_LOW != 0,
            is_timing_delay_constraint_satisfied: satisfied & TIMING_DELAY != 0,
            is_idle_constraint_satisfied: satisfied & IDLE != 0,
            is_connectivity_constraint_satisfied: satisfied & CONNECTIVITY != 0,
            is_content_trigger_constraint_satisfied: satisfied & CONTENT_TRIGGER != 0,
            job_start_latency_ms: context.start_elapsed.wrapping_sub(runtime.enqueue_time),
            is_requested_as_user_initiated_job: fields.flags & (1 << 5) != 0,
            is_running_as_user_initiated_job: context.user_initiated,
            is_periodic: fields.periodic, delay_ms: fields.min_latency,
            estimated_download_bytes: fields.download_bytes,
            estimated_upload_bytes: fields.upload_bytes,
            // A persisted JobWorkItem is rejected by JobStore before publication.
            num_uncompleted_work_items: 0,
            proc_state: native_activity_manager_framework_client::process_state_am_to_proto(
                service.uid_proc_state(job.key.calling_uid)),
            namespace_hash: job.namespace_hash.as_deref(),
        });
        Ok(())
    }

    /// Constructs one initially available context on AppSchedulingModuleThread's looper.
    pub(crate) fn new(service: &Arc<JobSchedulerService>,
        concurrency: &Arc<JobConcurrencyManager>, tracker: &Arc<JobPackageTracker>,
        battery_stats: Option<Arc<BatteryStatsServiceClient>>) -> Result<Arc<Self>, ServiceError> {
        ENQUEUED_WORK_AT_START.get_or_init(|| Histogram::new(
            "job_scheduler.value_hist_w_uid_enqueued_work_items_at_job_start",
            ScaledRangeOptions::new(20, 1, 3.0, 1.4)
                .expect("JobServiceContext fixed Histogram bin options")));
        let context = service.context_for_job_context();
        let lock = service.job_monitor_arc();
        let activity_manager = ActivityManagerInternal::get();
        let economy = EconomyManagerInternal::get();
        let callback_handler = AppSchedulingModuleThread::get()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?
            .new_handler().map_err(|error| ServiceError::Dispatch(error.to_string()))?;
        let multiplier = native_framework::native_build_time::hw_timeout_multiplier()
            .map_err(|error| ServiceError::Dependency(error.to_string()))? as i64;
        let bind_timeout_ms = 18_000_i64.wrapping_mul(multiplier);
        let op_timeout_ms = 8_000_i64.wrapping_mul(multiplier);
        let notification_timeout_ms = 10_000_i64.wrapping_mul(multiplier);
        let power = context.power_manager().map_err(ServiceError::ConcurrencyBinder)?;
        let activity_thread = service.activity_thread_for_job_context();
        Ok(Arc::new_cyclic(|weak| Self { context, lock, service: Arc::downgrade(service),
            concurrency: Arc::downgrade(concurrency), activity_manager, battery_stats,
            economy, tracker: tracker.clone(),
            timeout_handler: callback_handler.typed(Arc::new(TimeoutDispatcher(weak.clone()))),
            callback_handler, bind_timeout_ms, op_timeout_ms,
            notification_timeout_ms, activity_thread, power,
            connection: NativeServiceConnection::new(Arc::new(ServiceConnection(weak.clone()))),
            execution: Mutex::new(ExecutionState { available: true,
                verb: VERB_FINISHED,
                preferred_uid: -1, running_job: None, running_work_type: WORK_TYPE_NONE,
                running_callback: None, callback_generation: 0,
                params: None, bound_service: None,
                wake_lock: None, execution_start_elapsed: 0,
                last_duration_stamp_elapsed: 0, minimum_execution_ms: 0,
                maximum_execution_ms: 0, timeout_elapsed: 0,
                started_with_foreground_flag: false, cancelled: false,
                pending_stop_reason: 0, pending_internal_stop_reason: 0,
                pending_debug_stop_reason: None,
                death_mark_stop_reason: 0, death_mark_internal_stop_reason: 0,
                death_mark_debug_reason: None,
                stopped_reason: None, stopped_time: 0,
                awaiting_notification: false }) }))
    }

    fn service(&self) -> Result<Arc<JobSchedulerService>, ServiceError> {
        self.service.upgrade().ok_or(ServiceError::Order(
            "JobServiceContext owner after service release"))
    }

    fn schedule_timeout(&self, generation: u64, delay_ms: i64)
        -> Result<(), ServiceError> {
        self.callback_handler.remove_messages(0);
        match self.timeout_handler.send_delayed(generation, delay_ms.max(0) as u64,
            MessageOptions { what: 0, ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => {},
            Err(HandlerError::CallbackFailed(error)) => return Err(ServiceError::JobBinder(
                native_framework::native_binder_death::failure::callback_failure_to_status(error))),
            Err(error) => return Err(ServiceError::JobBinder(
                native_framework::native_binder_death::failure::callback_failure_to_status(CallbackFailure::new(error)))),
        }
        self.execution.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .timeout_elapsed = elapsed_realtime().wrapping_add(delay_ms);
        Ok(())
    }

    fn schedule_op_timeout(&self) -> Result<(), ServiceError> {
        let (generation, verb, start, minimum, maximum, awaiting) = {
            let execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (execution.callback_generation, execution.verb,
                execution.execution_start_elapsed, execution.minimum_execution_ms,
                execution.maximum_execution_ms, execution.awaiting_notification)
        };
        let timeout = if verb == VERB_EXECUTING {
            let now = elapsed_realtime();
            let mut delay = if now < start.wrapping_add(minimum) {
                start.wrapping_add(minimum).wrapping_sub(now)
            } else { start.wrapping_add(maximum).wrapping_sub(now) };
            if awaiting { delay = delay.min(self.notification_timeout_ms); }
            delay.min(300_000)
        } else if verb == VERB_BINDING { self.bind_timeout_ms }
        else { self.op_timeout_ms };
        self.schedule_timeout(generation, timeout)
    }

    /// Starts the original bind attempt under JobSchedulerService.mLock. A false bind performs
    /// its local cleanup before returning so ConcurrencyManager can unprepare the controllers.
    pub(crate) fn execute_runnable_job(self: &Arc<Self>, job: &StoredJob, work_type: i32)
        -> Result<bool, ServiceError> {
        self.execute_runnable_job_inner(job, work_type)
    }

    fn execute_runnable_job_inner(self: &Arc<Self>, job: &StoredJob, work_type: i32)
        -> Result<bool, ServiceError> {
        let _lock = self.lock.enter();
        let service = self.service()?;
        let generation = {
            let mut execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !execution.available { return Ok(false); }
            execution.preferred_uid = -1;
            execution.running_job = Some(job.clone());
            execution.running_work_type = work_type;
            execution.callback_generation = execution.callback_generation.wrapping_add(1);
            execution.callback_generation
        };
        let binder = native_job_callback_client::new_binder(RunningCallback(
            self.clone(), generation));
        let fields = job.info.fields();
        let battery_name = job.battery_name().ok_or(ServiceError::Order(
            "JobStatus battery name before JobService bind"))?;
        let deadline_expired = job.latest_elapsed != i64::MAX
            && job.latest_elapsed < elapsed_realtime();
        let runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order("JobStatus runtime before JSC parameters"))?
            .clone();
        let expedited = fields.flags & (1 << 4) != 0
            && runtime.expedited_quota_approved && runtime.expedited_tare_approved;
        let user_initiated = fields.flags & (1 << 5) != 0
            && job.internal_flags & ((1 << 1) | (1 << 2)) == 0;
        let params = JobParameters::new(JobParametersFields { job_id: job.key.job_id,
            namespace: job.key.namespace.clone(), extras: job.info.extras(),
            transient_extras: None, callback: Some(JobCallback::new(binder.clone())),
            override_deadline_expired: deadline_expired, is_expedited: expedited,
            is_user_initiated: user_initiated, triggered_content_uris_empty: None,
            triggered_content_authorities: None }, None);
        let now = elapsed_realtime();
        let (minimum, maximum) = service.execution_time_limits(job)?;
        {
            let mut execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            execution.running_callback = Some(binder);
            execution.params = Some(params);
            execution.execution_start_elapsed = now;
            execution.last_duration_stamp_elapsed = now;
            execution.minimum_execution_ms = minimum;
            execution.maximum_execution_ms = maximum.max(minimum);
            execution.awaiting_notification = user_initiated;
        }
        let deferred = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or(ServiceError::Order(
                "JobStatus runtime before standby deferral EventLog"))?
            .when_standby_deferred;
        if deferred > 0 {
            return Err(ServiceError::Incomplete(
                "EventLog JOB_DEFERRED_EXECUTION long before JobService bind"));
        }
        job.clear_persisted_utc_times();
        let tag = job.wake_lock_tag().ok_or(ServiceError::Order(
            "JobStatus service before JSC WakeLock"))?;
        let power = self.power.as_ref().ok_or(ServiceError::Incomplete(
            "JobServiceContext Context PowerManager"))?;
        let wake = Arc::new(power.new_wake_lock(1, &tag).map_err(ServiceError::JobBinder)?);
        self.execution.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .wake_lock = Some(wake.clone());
        let source = service.derive_work_source(job.source_uid, job.source_package.as_deref())?;
        wake.set_work_source(Some(&source)).map_err(ServiceError::JobBinder)?;
        wake.set_reference_counted(false);
        wake.acquire().map_err(ServiceError::JobBinder)?;
        let attempt = (|| -> Result<(bool, bool), ServiceError> {
            let package = job.source_package.as_deref().ok_or(ServiceError::Order(
                "JobStatus source package before JSC TARE event"))?;
            let start_action = match job.effective_priority()
                .map_err(|error| ServiceError::Store(error.to_string()))? {
                500 => 0x6000_0000, 400 => 0x6000_0002, 200 => 0x6000_0006,
                100 => 0x6000_0008, _ => 0x6000_0004,
            };
            self.economy.as_ref().ok_or(ServiceError::Incomplete(
                "JobServiceContext EconomyManagerInternal"))?
                .note_instantaneous_event(job.source_user_id, package, start_action,
                    Some(&job.key.job_id.to_string())).map_err(ServiceError::Tare)?;
            self.execution.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .verb = VERB_BINDING;
            self.schedule_op_timeout()?;
            let (service_package, service_class) = job.info.service().ok_or(ServiceError::Order(
                "JobStatus service before Context.bindServiceAsUser"))?;
            let intent = Intent {
                component: Some(ComponentName::new(service_package.clone(), service_class.clone())),
                flags: 4, // Intent.FLAG_FROM_BACKGROUND
                ..Intent::default()
            };
            let (flags, foreground) = if user_initiated && !runtime.user_bg_restricted {
                (BIND_AUTO_CREATE | BIND_ALMOST_PERCEPTIBLE
                    | BIND_BYPASS_POWER_NETWORK_RESTRICTIONS
                    | BIND_BYPASS_USER_NETWORK_RESTRICTIONS | BIND_NOT_APP_COMPONENT_USAGE, true)
            } else if expedited || user_initiated {
                (BIND_AUTO_CREATE | BIND_NOT_FOREGROUND | BIND_ALMOST_PERCEPTIBLE
                    | BIND_BYPASS_POWER_NETWORK_RESTRICTIONS | BIND_NOT_APP_COMPONENT_USAGE, false)
            } else {
                (BIND_AUTO_CREATE | BIND_NOT_FOREGROUND | BIND_NOT_PERCEPTIBLE
                    | BIND_NOT_APP_COMPONENT_USAGE, false)
            };
            let request = BindServiceRequest { intent, user_id: job.key.calling_uid / 100_000,
                flags, instance_name: None };
            let binding = match self.activity_thread.bind_service_from_context(
                &self.context, &self.connection, request) {
                Ok(binding) => binding,
                Err(ContextBindError::Binder(status)) if
                    native_binder_failure_sdk::parcel_catch_membership(&status)
                        == Some(native_binder_failure_sdk::CatchMembership::Security) => {
                    // Only the original producer's type fact (or a genuine received
                    // Parcel category without a local object) enters this catch.
                    let status = native_framework::native_binder_death::proxy::project_native_aidl_status(status);
                    let original = native_framework::native_binder_death::failure::status_to_callback_failure(status);
                    let readout = native_throwable_sdk::borrowed_readout(&original)
                        .ok_or(ServiceError::Incomplete("bind SecurityException original message readout"))?;
                    let root = unsafe { readout.root() }.ok_or(ServiceError::Incomplete(
                        "bind SecurityException original root"))?;
                    let description = unsafe { root.description.as_ref() }.ok_or(
                        ServiceError::Incomplete("bind SecurityException original description"))?;
                    if description.code() != 0 {
                        return Err(ServiceError::JobBinder(
                            native_framework::native_binder_death::failure::callback_failure_to_status(original)));
                    }
                    let short = service_class.strip_prefix(service_package.as_str())
                        .filter(|class| class.starts_with('.')).unwrap_or(&service_class);
                    let mut message: Vec<u16> = format!("Job service {short} cannot be executed: ")
                        .to_utf16_vec();
                    message.extend_from_slice(description.message().unwrap_or(&[110, 117, 108, 108]));
                    native_framework::native_log_println::println_buffer(native_log_output::SYSTEM, 5,
                        &"JobServiceContext".to_utf16_vec(), &message);
                    false
                },
                Err(error) => return Err(ServiceError::JobBind(error)),
            };
            Ok((binding, foreground))
        })();
        let (binding, foreground) = attempt?;
        if !binding {
            self.abort_unbound_start()?;
            return Ok(false);
        }
        self.tracker.note_active(job, battery_name.clone());
        let tail = (|| {
            let package = job.source_package.as_deref().ok_or(ServiceError::Order(
                "JobStatus source package before JobServiceContext start tail"))?;
            self.write_state_atom(&service, job, JobStateAtomContext {
                battery_name: &battery_name, state: 1,
                internal_stop_reason: -1, public_stop_reason: 0,
                deadline_expired, expedited, user_initiated, start_elapsed: now,
            })?;
            ENQUEUED_WORK_AT_START.get().expect("initialized in constructor")
                .log_sample_with_uid(job.key.calling_uid, 0.0);
            if native_framework::native_trace_client::is_tag_enabled(TRACE_TAG_SYSTEM_SERVER) {
                let (component_package, component_class) = job.info.service().ok_or(
                    ServiceError::Order("JobStatus service before JobServiceContext trace"))?;
                let short_class = component_class.strip_prefix(component_package.as_str())
                    .filter(|class| class.starts_with('.')).unwrap_or(&component_class);
                let mut trace_name = format!("*job*<{}>{}", job.source_uid, package);
                if package != component_package {
                    trace_name.push(':');
                    trace_name.push_str(&component_package);
                }
                trace_name.push('/');
                trace_name.push_str(short_class);
                let process = job.service_process_name.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if process.as_deref() != Some(component_package.as_str()) {
                    trace_name.push('$');
                    if let Some(process) = process.as_deref() { trace_name.push_str(process); }
                    else { trace_name.push_str("null"); }
                }
                drop(process);
                if let Some(namespace) = &job.key.namespace {
                    trace_name.push('@');
                    trace_name.push_str(namespace);
                }
                trace_name.push('#');
                trace_name.push_str(&job.key.job_id.to_string());
                let context_id = ((Arc::as_ptr(self) as usize >> 3) & 0x7fff_ffff) as i32;
                native_framework::native_trace_client::async_trace_for_track_begin(TRACE_TAG_SYSTEM_SERVER,
                    Some("JobScheduler"), Some(&trace_name), context_id);
            }
            if let Some(battery) = &self.battery_stats {
                if let Err(error) = battery.note_job_start(&battery_name, job.source_uid) {
                    ignore_battery_remote(error)?;
                }
            } else { return Err(original_null_failure()); }
            service.set_last_job_run_time(package, job.source_user_id, now)
        })();
        tail?;
        {
            let mut execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            execution.available = false;
            execution.started_with_foreground_flag = foreground;
        }
        {
            let mut runtime = job.runtime.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let runtime = runtime.as_mut().ok_or(ServiceError::Order(
                "JobStatus runtime after successful bind"))?;
            runtime.started_as_expedited_job = expedited;
            runtime.started_as_user_initiated_job = user_initiated;
            runtime.started_with_foreground_flag = foreground;
        }
        Ok(true)
    }

    fn on_timeout(self: &Arc<Self>, generation: u64) -> Result<(), ServiceError> {
        self.on_timeout_inner(generation)
    }

    fn on_timeout_inner(self: &Arc<Self>, generation: u64) -> Result<(), ServiceError> {
        let _lock = self.lock.enter();
        let (current, verb, running) = {
            let execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (execution.callback_generation == generation, execution.verb,
                execution.running_job.clone())
        };
        if !current { return Ok(()); }
        let Some(job) = running else { return Ok(()); };
        match verb {
            VERB_BINDING | VERB_STARTING | VERB_STOPPING => {
                let kind = match verb {
                    VERB_BINDING => SlowResponseKind::Binding,
                    VERB_STARTING => SlowResponseKind::Starting,
                    _ => SlowResponseKind::Stopping,
                };
                let compat = native_framework::native_compat_changes_client::is_change_enabled_by_uid(
                    258_236_856, job.key.calling_uid).map_err(ServiceError::JobBinder)?;
                self.slow_app_response(&job, kind, compat)
            },
            VERB_EXECUTING => {
                let (pending_stop, pending_internal, pending_debug, start, minimum,
                    maximum, awaiting, last_stamp) = {
                    let execution = self.execution.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    (execution.pending_stop_reason, execution.pending_internal_stop_reason,
                        execution.pending_debug_stop_reason.clone(),
                        execution.execution_start_elapsed, execution.minimum_execution_ms,
                        execution.maximum_execution_ms, execution.awaiting_notification,
                        execution.last_duration_stamp_elapsed)
                };
                let service = self.service()?;
                if pending_stop != 0 {
                    if service.ready_to_execute_running(&job)? {
                        let mut execution = self.execution.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        execution.pending_stop_reason = 0;
                        execution.pending_internal_stop_reason = 0;
                        execution.pending_debug_stop_reason = None;
                    } else {
                        self.set_stop_reason(pending_stop, pending_internal,
                            pending_debug.as_deref());
                        return self.send_stop_message(pending_debug.as_deref());
                    }
                }
                let now = elapsed_realtime();
                if now >= start.wrapping_add(maximum) {
                    self.set_stop_reason(3, 3, Some("client timed out"));
                    self.send_stop_message(Some("timeout while executing"))
                } else if now >= start.wrapping_add(minimum) {
                    let concurrency = self.concurrency.upgrade().ok_or(ServiceError::Order(
                        "JobConcurrencyManager after JSC start"))?;
                    if let Some(reason) = concurrency.should_stop_running_job(&service, self)? {
                        self.set_stop_reason(4, 3, Some(reason));
                        self.send_stop_message(Some(reason))
                    } else { self.schedule_op_timeout() }
                } else if awaiting {
                    self.slow_app_response(&job, SlowResponseKind::Notification, true)
                } else {
                    {
                        let mut cumulative = job.cumulative_execution_time.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        *cumulative = cumulative.wrapping_add(now.wrapping_sub(last_stamp));
                    }
                    service.touch_job(&job)?;
                    self.execution.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .last_duration_stamp_elapsed = now;
                    self.schedule_op_timeout()
                }
            },
            _ => self.close_and_cleanup(false, Some("invalid timeout")),
        }
    }

    fn set_stop_reason(&self, reason: i32, internal: i32, debug: Option<&str>) {
        if let Some(params) = self.execution.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).params.as_mut() {
            params.set_stop_reason(reason, internal, debug.map(str::to_owned));
        }
    }

    fn send_stop_message(self: &Arc<Self>, reason: Option<&str>)
        -> Result<(), ServiceError> {
        self.callback_handler.remove_messages(0);
        let (verb, service, params) = {
            let execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (execution.verb, execution.bound_service.clone(), execution.params.clone())
        };
        if verb != VERB_EXECUTING {
            return self.close_and_cleanup(false, reason);
        }
        {
            let mut execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(reason) = reason {
                if execution.stopped_reason.is_none() {
                    execution.stopped_reason = Some(reason.to_owned());
                    execution.stopped_time = elapsed_realtime();
                }
            }
            execution.verb = VERB_STOPPING;
        }
        self.schedule_op_timeout()?;
        match (service, params) {
            (Some(service), Some(params)) => {
                if let Err(error) = service.stop_job(&params) {
                    if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) {
                        let original = native_framework::native_binder_death::failure::status_to_callback_failure(error);
                        log_original_exception("Error sending onStopJob to client.", &original)?;
                        self.close_and_cleanup(true, Some("host crashed when trying to stop"))
                    } else {
                        Err(ServiceError::JobBinder(error))
                    }
                } else { Ok(()) }
            },
            _ => Err(original_null_failure()),
        }
    }

    fn slow_app_response(self: &Arc<Self>, job: &StoredJob,
        kind: SlowResponseKind, trigger_anr: bool) -> Result<(), ServiceError> {
        let (reschedule, update_reasons, metric, debug, message) = kind.original_fields();
        native_log_output::warning_nullable(native_log_output::SYSTEM,
            Some(&"JobServiceContext".to_utf16_vec()),
            Some(&format!("{message} for {}", job.to_short_string()).to_utf16_vec()))
            .map_err(|failure| ServiceError::JobBinder(
                native_framework::native_binder_death::failure::callback_failure_to_status(failure)))?;
        native_expresslog_counter::log_increment_with_uid(metric, job.key.calling_uid);
        if update_reasons { self.set_stop_reason(0, 12, Some(debug)); }
        if trigger_anr {
            let process_name = job.service_process_name.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            let uid = job.key.calling_uid;
            let timeout = native_framework::native_timeout_record::TimeoutRecord::for_job_service(
                message.to_owned());
            self.activity_manager.as_ref().ok_or_else(original_null_failure)?
                .app_not_responding(process_name.as_deref(), uid, timeout)
                .map_err(|failure| ServiceError::JobBinder(
                    native_framework::native_binder_death::failure::callback_failure_to_status(failure)))?;
        }
        self.close_and_cleanup(reschedule, Some(debug))
    }

    fn on_service_connected(self: &Arc<Self>, component: &ComponentName, endpoint: &SpIBinder)
        -> Result<(), ServiceError> {
        let _lock = self.lock.enter();
        let running = self.running_job();
        let matches = running.as_ref().and_then(|job| job.info.service())
            .map_or(false, |(package, class)| component.package_name() == package
                && component.class_name() == class);
        if !matches {
            return self.close_and_cleanup(true, Some("connected for different component"));
        }
        self.execution.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .bound_service = Some(JobService::from_binder(endpoint.clone()));
        self.callback_handler.remove_messages(0);
        let (verb, cancelled, params, bound_service) = {
            let execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (execution.verb, execution.cancelled,
                execution.params.clone(), execution.bound_service.clone())
        };
        if verb != VERB_BINDING {
            return self.close_and_cleanup(false, Some("started job not pending"));
        }
        if cancelled {
            return self.close_and_cleanup(true, Some("cancelled while waiting for bind"));
        }
        let result = (|| {
            self.execution.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .verb = VERB_STARTING;
            self.schedule_op_timeout()?;
            match (bound_service, params) {
                (Some(service), Some(params)) => service.start_job(&params)
                    .map_err(ServiceError::JobBinder),
                _ => Err(original_null_failure()),
            }
        })();
        if let Err(error) = result {
            let original = error.into_callback_failure();
            if !is_declared_exception(&original) {
                return Err(ServiceError::JobBinder(
                    native_framework::native_binder_death::failure::callback_failure_to_status(original)));
            }
            let short = component.class_name().strip_prefix(component.package_name())
                .filter(|class| class.starts_with('.')).unwrap_or(component.class_name());
            // Logging failure escapes at this point; STARTING and its timeout remain.
            log_original_exception(&format!("Error sending onStart message to '{short}' "),
                &original)?;
        }
        Ok(())
    }

    fn on_service_disconnected(self: &Arc<Self>, _component: &ComponentName)
        -> Result<(), ServiceError> {
        let _lock = self.lock.enter();
        if let Some(job) = self.running_job() {
            let mut execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if execution.death_mark_stop_reason != 0 {
                let (stop, internal, debug) = (execution.death_mark_stop_reason,
                    execution.death_mark_internal_stop_reason,
                    execution.death_mark_debug_reason.clone());
                if let Some(params) = execution.params.as_mut() {
                    params.set_stop_reason(stop, internal, debug);
                }
            } else {
                drop(execution);
            native_expresslog_counter::log_increment_with_uid(
                "job_scheduler.value_cntr_w_uid_unexpected_service_disconnects",
                job.key.calling_uid);
            }
        }
        self.close_and_cleanup(true, Some("unexpectedly disconnected"))
    }

    fn on_binding_died(self: &Arc<Self>, component: &ComponentName) -> Result<(), ServiceError> {
        let _lock = self.lock.enter();
        let message = match self.running_job() {
            None => format!("Binding died for {} but no running job on this context", component.package_name()),
            Some(job) if job.info.service().map_or(false, |(package, class)|
                component.package_name() == package && component.class_name() == class) =>
                format!("Binding died for {}:{}", job.source_user_id, component.package_name()),
            Some(_) => format!("Binding died for {} but context is running a different job", component.package_name()),
        };
        native_log_output::error_nullable(native_log_output::SYSTEM,
            Some(&"JobServiceContext".to_utf16_vec()), Some(&message.to_utf16_vec()))
            .map_err(|failure| ServiceError::JobBinder(
                native_framework::native_binder_death::failure::callback_failure_to_status(failure)))?;
        self.close_and_cleanup(true, Some("binding died"))
    }

    fn on_null_binding(self: &Arc<Self>, component: &ComponentName) -> Result<(), ServiceError> {
        let _lock = self.lock.enter();
        let message = match self.running_job() {
            None => format!("Got null binding for {} but no running job on this context", component.package_name()),
            Some(job) if job.info.service().map_or(false, |(package, class)|
                component.package_name() == package && component.class_name() == class) =>
                format!("Got null binding for {}:{}", job.source_user_id, component.package_name()),
            Some(_) => format!("Got null binding for {} but context is running a different job", component.package_name()),
        };
        native_log_wtf::wtf_message(native_log_wtf::SYSTEM, "JobServiceContext", &message)
            .map_err(|failure| ServiceError::JobBinder(
                native_framework::native_binder_death::failure::callback_failure_to_status(failure.into_callback_failure())))?;
        self.close_and_cleanup(false, Some("null binding"))
    }

    fn acknowledge_start(self: &Arc<Self>, generation: u64, _id: i32, ongoing: bool)
        -> binder::Result<()> {
        self.do_callback(generation, ongoing, Some("finished start"))
    }

    fn acknowledge_stop(self: &Arc<Self>, generation: u64, _id: i32, reschedule: bool)
        -> binder::Result<()> {
        self.do_callback(generation, reschedule, None)
    }

    fn job_finished(self: &Arc<Self>, generation: u64, _id: i32, reschedule: bool)
        -> binder::Result<()> {
        let _identity = native_binder_process::BinderCallingIdentity::clear();
        let _lock = self.lock.enter();
        let mut execution = self.execution.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if execution.callback_generation != generation || execution.running_job.is_none() {
            return Ok(());
        }
        if let Some(params) = execution.params.as_mut() {
            params.set_stop_reason(0, 10, Some("app called jobFinished".to_owned()));
        }
        drop(execution);
        self.do_callback_locked(reschedule, Some("app called jobFinished"))
            .map_err(callback_status)
    }

    // Paired with the original IJobCallback.setNotification producer in this batch. Caller
    // identity is sampled before clearing it; a stale callback does not inspect notification.
    fn set_notification(self: &Arc<Self>, generation: u64, _job_id: i32, id: i32,
        notification: Option<&native_framework::native_notification::NotificationLease>, end_policy: i32)
        -> binder::Result<()> {
        let pid = binder::ThreadState::get_calling_pid();
        let uid = binder::ThreadState::get_calling_uid() as i32;
        let _identity = native_binder_process::BinderCallingIdentity::clear();
        let _lock = self.lock.enter();
        let job = {
            let execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if execution.callback_generation != generation { return Ok(()); }
            execution.running_job.clone().ok_or_else(||
                binder::Status::from(binder::StatusCode::INVALID_OPERATION))?
        };
        if uid != job.key.calling_uid {
            native_log_wtf::wtf_stack(native_log_wtf::SYSTEM, "JobServiceContext",
                "Calling UID isn't the same as running job's UID...");
            return Err(native_framework::native_binder_death::proxy::project_native_aidl_status(
                binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                    Some("Can't post notification on behalf of another app"))));
        }
        let (package, _) = job.info.service().ok_or_else(||
            binder::Status::from(binder::StatusCode::INVALID_OPERATION))?;
        let concurrency = self.concurrency.upgrade().ok_or_else(||
            binder::Status::from(binder::StatusCode::INVALID_OPERATION))?;
        concurrency.notification_coordinator.enqueue(self, &package, pid, uid, id,
            notification, end_policy)?;
        let reschedule_timeout = {
            let mut execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if execution.awaiting_notification {
                execution.awaiting_notification = false;
                execution.verb == VERB_EXECUTING
            } else { false }
        };
        if reschedule_timeout { self.schedule_op_timeout().map_err(callback_status)?; }
        Ok(())
    }

    fn do_callback(self: &Arc<Self>, generation: u64, reschedule: bool,
        reason: Option<&str>) -> binder::Result<()> {
        let _identity = native_binder_process::BinderCallingIdentity::clear();
        let _lock = self.lock.enter();
        let execution = self.execution.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if execution.callback_generation != generation || execution.running_job.is_none() {
            return Ok(());
        }
        drop(execution);
        self.do_callback_locked(reschedule, reason).map_err(callback_status)
    }

    fn do_callback_locked(self: &Arc<Self>, reschedule: bool,
        reason: Option<&str>) -> Result<(), ServiceError> {
        self.callback_handler.remove_messages(0);
        let (verb, cancelled) = {
            let execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (execution.verb, execution.cancelled)
        };
        match verb {
            VERB_STARTING => {
                self.execution.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .verb = VERB_EXECUTING;
                if !reschedule {
                    return self.close_and_cleanup(false, Some("onStartJob returned false"));
                }
                if cancelled {
                    return self.cancel_after_start();
                }
                self.schedule_op_timeout()?;
                let visible = self.execution.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).awaiting_notification;
                if visible {
                    return Err(ServiceError::Incomplete(
                        "JobServiceContext user-visible observer and notification"));
                }
                Ok(())
            },
            VERB_EXECUTING | VERB_STOPPING => self.close_and_cleanup(reschedule, reason),
            _ => Ok(()),
        }
    }

    fn cancel_after_start(self: &Arc<Self>) -> Result<(), ServiceError> {
        self.send_stop_message(None)
    }

    /// Original closeAndCleanupJobLocked ordering. Each uncaught failure cuts off the
    /// remaining callbacks, preserving all effects already made at its original point.
    fn close_and_cleanup(self: &Arc<Self>, reschedule: bool,
        reason: Option<&str>) -> Result<(), ServiceError> {
        let now = elapsed_realtime();
        let (job, work_type, params, start, last_stamp, wake,
            reschedule_stop, reschedule_internal) = {
            let mut execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if execution.verb == VERB_FINISHED { return Ok(()); }
            if let Some(reason) = reason {
                if execution.stopped_reason.is_none() {
                    execution.stopped_reason = Some(reason.to_owned());
                    execution.stopped_time = now;
                }
            }
            let job = execution.running_job.clone().ok_or(ServiceError::Order(
                "JobServiceContext running job before close"))?;
            let params = execution.params.clone().ok_or(ServiceError::Order(
                "JobServiceContext parameters before close"))?;
            let reschedule_stop = if execution.death_mark_stop_reason != 0 {
                execution.death_mark_stop_reason
            } else { params.stop_reason() };
            let reschedule_internal = if execution.death_mark_stop_reason != 0 {
                execution.death_mark_internal_stop_reason
            } else { params.internal_stop_reason() };
            (job, execution.running_work_type, params,
                execution.execution_start_elapsed,
                execution.last_duration_stamp_elapsed, execution.wake_lock.clone(),
                reschedule_stop, reschedule_internal)
        };
        let logging_stop = params.stop_reason();
        let logging_internal = params.internal_stop_reason();
        {
            let mut cumulative = job.cumulative_execution_time.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *cumulative = cumulative.wrapping_add(now.wrapping_sub(last_stamp));
        }
        let battery_name = job.battery_name().ok_or(ServiceError::Order(
            "JobStatus battery name before completion"))?;
        self.tracker.note_inactive(&job, logging_internal,
            battery_name.clone(), reason.map(str::to_owned));
        let service = self.service()?;
        let runtime = job.runtime.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().cloned();
        let runtime = runtime.ok_or(ServiceError::Order("JobStatus runtime before finish atom"))?;
        let user_visible = (job.info.fields().flags & (1 << 5) != 0
            && job.internal_flags & ((1 << 1) | (1 << 2)) == 0)
            || runtime.started_as_user_initiated_job;
        self.write_state_atom(&service, &job, JobStateAtomContext {
                    battery_name: &battery_name, state: 0,
                    internal_stop_reason: logging_internal,
                    public_stop_reason: logging_stop,
                    deadline_expired: params.override_deadline_expired,
                    expedited: runtime.started_as_expedited_job,
                    user_initiated: runtime.started_as_user_initiated_job,
                    start_elapsed: start,
                })?;
        if native_framework::native_trace_client::is_tag_enabled(TRACE_TAG_SYSTEM_SERVER) {
            let context_id = ((Arc::as_ptr(self) as usize >> 3) & 0x7fff_ffff) as i32;
            native_framework::native_trace_client::async_trace_for_track_end(TRACE_TAG_SYSTEM_SERVER,
                Some("JobScheduler"), context_id);
        }
        if let Some(battery) = &self.battery_stats {
            if let Err(error) = battery.note_job_finish(&battery_name, job.source_uid,
                logging_internal) {
                ignore_battery_remote(error)?;
            }
        } else {
            return Err(original_null_failure());
        }
        if logging_stop == 3 {
            match (job.source_package.as_deref(), self.economy.as_ref()) {
                (Some(package), Some(economy)) => {
                    economy.note_instantaneous_event(job.source_user_id,
                        package, 0x6000_000a, Some(&job.key.job_id.to_string()))
                        .map_err(ServiceError::Tare)?;
                },
                _ => return Err(ServiceError::Incomplete(
                    "JobServiceContext timeout TARE source and owner")),
            }
        }
        let concurrency = self.concurrency.upgrade().ok_or(ServiceError::Order(
            "JobConcurrencyManager before notification cleanup"))?;
        concurrency.remove_notification_association(self, reschedule_stop, &job)?;
        if let Some(wake) = wake {
            wake.release().map_err(ServiceError::JobBinder)?;
        }
        self.activity_thread.unbind_service_from_context(&self.context, &self.connection)
            .map_err(ServiceError::JobUnbind)?;
        {
            let mut execution = self.execution.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            execution.callback_generation = execution.callback_generation.wrapping_add(1);
            execution.wake_lock = None;
            execution.running_job = None;
            execution.running_work_type = WORK_TYPE_NONE;
            execution.running_callback = None;
            execution.params = None;
            execution.verb = VERB_FINISHED;
            execution.cancelled = false;
            execution.bound_service = None;
            execution.available = true;
            execution.death_mark_stop_reason = 0;
            execution.death_mark_internal_stop_reason = 0;
            execution.death_mark_debug_reason = None;
            execution.last_duration_stamp_elapsed = 0;
            execution.pending_stop_reason = 0;
            execution.pending_internal_stop_reason = 0;
            execution.pending_debug_stop_reason = None;
        }
        self.callback_handler.remove_messages(0);
        if user_visible {
            return Err(ServiceError::Incomplete(
                "JobServiceContext original user-visible observer before completed listener"));
        }
        service.on_job_completed(&job, reschedule_stop, reschedule_internal, reschedule)?;
        concurrency.on_job_completed(&service, self, &job, work_type)
    }
}

fn callback_status(error: ServiceError) -> binder::Status {
    native_framework::native_binder_death::failure::callback_failure_to_status(error.into_callback_failure())
}

fn original_null_failure() -> ServiceError {
    ServiceError::JobBinder(native_framework::native_binder_death::failure::callback_failure_to_status(
        native_throwable_sdk::null_pointer_message(None)))
}

fn is_declared_exception(error: &CallbackFailure) -> bool {
    native_throwable_sdk::borrowed_readout(error).map_or(false, |readout| {
        !readout.context.is_null() && !readout.operations.java_error
            && (readout.operations.runtime_exception
                || native_throwable_sdk::catch_membership(error).is_some())
    })
}

fn log_original_exception(message: &str, error: &CallbackFailure) -> Result<(), ServiceError> {
    let readout = native_throwable_sdk::borrowed_readout(error).ok_or(
        ServiceError::Incomplete("JobServiceContext original Throwable logging readout"))?;
    unsafe { native_log_output::write_exception_utf16(native_log_output::SYSTEM, 6,
        &"JobServiceContext".to_utf16_vec(),
        &message.to_utf16_vec(), readout) }
        .map(|_| ()).map_err(|result| ServiceError::JobBinder(
            native_framework::native_binder_death::failure::callback_failure_to_status(
                native_log_output::LogPrintFailure::into_callback_failure(result))))
}

fn ignore_battery_remote(error: Box<dyn std::error::Error + Send + Sync>)
    -> Result<(), ServiceError> {
    let error = match error.downcast::<binder::Status>() {
        Ok(status) => return if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) {
            Ok(())
        } else { Err(ServiceError::JobBinder(*status)) },
        Err(error) => error,
    };
    let failure = match error.downcast::<CallbackFailure>() {
        Ok(failure) => *failure,
        Err(error) => CallbackFailure::from_boxed(error),
    };
    let status = native_framework::native_binder_death::failure::callback_failure_to_status(failure);
    if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) { Ok(()) }
    else { Err(ServiceError::JobBinder(status)) }
}
