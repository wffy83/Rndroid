// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! FlexibilityController's synchronous constructor, before ConnectivityController.
//! JobStatus tracking, dynamic FcConfig and alarm expiry remain explicit later gates.

use crate::native_job_store::{prefetch::PrefetchController, service::ServiceError, JobKey};
use native_framework::native_activity_thread_runtime::NativeApplicationContext;
use crate::native_alarm_queue::{AlarmKey, AlarmQueue};
use crate::native_appscheduling_thread::AppSchedulingModuleThread;
use native_device_config_read::{DeviceConfigPropertiesExt, NativeDeviceConfigProperties};
use native_handler_runtime::{CallbackFailure, Handler, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use std::{collections::HashMap, fmt, sync::{Arc, Mutex, Weak}};

const FEATURE_AUTOMOTIVE: &str = "android.hardware.type.automotive";
const MIN_FLEXIBILITY_ALARM_SPACING_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MIN_FLEXIBILITY_ALARM_SPACING_MS;
const DAY_MS: i64 = 24 * HOUR_MS;

enum FlexMessage { Constants, UpdateJobs }
struct FlexDispatcher(Mutex<Weak<FlexibilityController>>);
impl TypedEventDispatcher<FlexMessage> for FlexDispatcher {
    fn dispatch(&self, event: FlexMessage) {
        self.try_dispatch(event).expect("FlexibilityController constants callback failed");
    }
    fn try_dispatch(&self, event: FlexMessage) -> Result<(), CallbackFailure> {
        let owner = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade();
        owner.map_or(Ok(()), |owner| match event {
            FlexMessage::Constants => owner.reevaluate_constants(),
            FlexMessage::UpdateJobs => owner.update_jobs(),
        })
    }
}

#[derive(Debug)]
struct TrackingIncomplete;
impl fmt::Display for TrackingIncomplete {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("FlexibilityController tracked JobStatus reevaluation is unfinished")
    }
}
impl std::error::Error for TrackingIncomplete {}

#[allow(dead_code)] // Raw values are retained for FcConfig's original diagnostic dump.
struct FlexConfig {
    enabled: bool,
    should_reevaluate: bool,
    deadline_proximity_ms: i64,
    fallback_deadline_ms: i64,
    min_alarm_spacing_ms: i64,
    rescheduled_deadline_ms: i64,
    max_rescheduled_deadline_ms: i64,
    percent_to_drop: [i32; 4],
}

/// A JobStatus alarm is keyed by the scheduling JobSet identity but matches user removals
/// against its source user, which may differ from the scheduling UID's user.
#[derive(Clone, Eq, PartialEq)]
pub(crate) struct FlexibilityAlarmKey {
    source_user: i32,
    _job: JobKey,
}
impl AlarmKey for FlexibilityAlarmKey {
    fn is_for_user(&self, user: i32) -> bool { self.source_user == user }
}

/// One original FlexibilityController, retained after PrefetchController and before the
/// ConnectivityController constructor. Its default enabled flag is false on API 34.
pub(crate) struct FlexibilityController {
    _handler: Handler,
    update_handler: TypedHandler<FlexMessage>,
    shared_handler: TypedHandler<FlexMessage>,
    _alarm: Arc<AlarmQueue<FlexibilityAlarmKey>>,
    _prefetch: Arc<PrefetchController>,
    _tracked_by_required_constraints: [Vec<JobKey>; 5],
    _prefetch_lifecycle_start: HashMap<(i32, String), i64>,
    satisfied_flexible_constraints: Mutex<i32>,
    device_supports_flex_constraints: bool,
    config: Mutex<FlexConfig>,
}

impl FlexibilityController {
    /// Builds the original Handler, Context PackageManager feature result, empty tracker
    /// defaults and exact AlarmQueue configuration. Default-disabled flexibility does not
    /// register a Prefetch changed listener during this constructor.
    pub(crate) fn new(context: NativeApplicationContext,
        app_thread: &AppSchedulingModuleThread, prefetch: Arc<PrefetchController>)
        -> Result<Arc<Self>, ServiceError> {
        let handler = app_thread.new_handler()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?;
        let dispatcher = Arc::new(FlexDispatcher(Mutex::new(Weak::new())));
        let update_handler = handler.typed(dispatcher.clone());
        let shared_handler = AppSchedulingModuleThread::get_handler()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?
            .ok_or(ServiceError::Incomplete("AppSchedulingModuleThread shared Handler"))?
            .typed(dispatcher.clone());
        let package_manager = context.package_manager().map_err(ServiceError::Package)?
            .ok_or(ServiceError::Incomplete(
                "FlexibilityController Context PackageManager"))?;
        let automotive = package_manager.has_system_feature(Some(FEATURE_AUTOMOTIVE), 0)
            .map_err(ServiceError::Package)?;
        let queue = app_thread.queue().ok_or_else(|| ServiceError::Dispatch(
            "FlexibilityController AppSchedulingModuleThread has no Looper".to_owned()))?;
        let alarm: Arc<AlarmQueue<FlexibilityAlarmKey>> = Arc::new(AlarmQueue::new(context, queue,
            "*job.flexibility_check*".to_owned(), "Flexible Constraint Check".to_owned(),
            true, MIN_FLEXIBILITY_ALARM_SPACING_MS)
            .map_err(|error| ServiceError::Flexibility(error.to_string()))?);
        let owner = Arc::new(Self {
            _handler: handler, update_handler, shared_handler, _alarm: alarm,
            _prefetch: prefetch,
            _tracked_by_required_constraints: std::array::from_fn(|_| Vec::new()),
            _prefetch_lifecycle_start: HashMap::new(),
            satisfied_flexible_constraints: Mutex::new(0),
            device_supports_flex_constraints: !automotive,
            config: Mutex::new(FlexConfig { enabled: false, should_reevaluate: false,
                deadline_proximity_ms: 15 * MIN_FLEXIBILITY_ALARM_SPACING_MS,
                fallback_deadline_ms: 72 * HOUR_MS,
                min_alarm_spacing_ms: MIN_FLEXIBILITY_ALARM_SPACING_MS,
                rescheduled_deadline_ms: HOUR_MS,
                max_rescheduled_deadline_ms: 5 * DAY_MS,
                percent_to_drop: [50, 60, 70, 80] }),
        });
        *dispatcher.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Arc::downgrade(&owner);
        Ok(owner)
    }

    pub(crate) fn prepare_for_updated_constants(&self) {
        self.config.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .should_reevaluate = false;
    }

    pub(crate) fn process_constant(&self, properties: &NativeDeviceConfigProperties,
        key: &str) -> Result<(), ServiceError> {
        let (value, default) = match key {
            "fc_rescheduled_job_deadline_ms" => (0, HOUR_MS),
            "fc_max_rescheduled_deadline_ms" => (1, 5 * DAY_MS),
            "fc_flexibility_deadline_proximity_limit_ms" =>
                (2, 15 * MIN_FLEXIBILITY_ALARM_SPACING_MS),
            "fc_fallback_flexibility_deadline_ms" => (3, 72 * HOUR_MS),
            "fc_min_time_between_flexibility_alarms_ms" =>
                (4, MIN_FLEXIBILITY_ALARM_SPACING_MS),
            "fc_enable_flexibility" => {
                let enabled = properties.get_boolean(key, false)
                    && self.device_supports_flex_constraints;
                let mut config = self.config.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if config.enabled != enabled {
                    config.enabled = enabled;
                    config.should_reevaluate = true;
                    return Err(ServiceError::Incomplete(
                        "FlexibilityController Prefetch changed-listener transition"));
                }
                return Ok(());
            },
            "fc_percents_to_drop_num_flexible_constraints" => return Err(
                ServiceError::Incomplete("FlexibilityController percent-string parser and tracker")),
            _ => return Ok(()),
        };
        let parsed = properties.get_long(key, default);
        let mut config = self.config.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let slot = match value {
            0 => &mut config.rescheduled_deadline_ms,
            1 => &mut config.max_rescheduled_deadline_ms,
            2 => &mut config.deadline_proximity_ms,
            3 => &mut config.fallback_deadline_ms,
            _ => &mut config.min_alarm_spacing_ms,
        };
        let changed = *slot != parsed;
        *slot = parsed;
        if changed { config.should_reevaluate = true; }
        drop(config);
        if changed && value == 4 {
            self._alarm.set_min_time_between_alarms_ms(parsed)
                .map_err(|error| ServiceError::Flexibility(error.to_string()))?;
        }
        Ok(())
    }

    pub(crate) fn on_constants_updated(&self) -> Result<(), ServiceError> {
        if !self.config.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .should_reevaluate { return Ok(()); }
        match self.shared_handler.send(FlexMessage::Constants, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(ServiceError::Dispatch(error.to_string())),
        }
    }

    fn reevaluate_constants(&self) -> Result<(), CallbackFailure> {
        if self._tracked_by_required_constraints.iter().all(Vec::is_empty) { Ok(()) }
        else { Err(CallbackFailure::new(TrackingIncomplete)) }
    }

    /// Battery/Idle controllers call this under Job mLock. The original posts MSG_UPDATE_JOBS
    /// even with flexibility disabled; only an unchanged bit avoids the message.
    pub(crate) fn set_constraint_satisfied(&self, bit: u32, value: bool)
        -> Result<(), ServiceError> {
        let mut satisfied = self.satisfied_flexible_constraints.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let old = *satisfied & bit as i32 != 0;
        if old == value { return Ok(()); }
        *satisfied = (*satisfied & !(bit as i32)) | if value { bit as i32 } else { 0 };
        drop(satisfied);
        match self.update_handler.send(FlexMessage::UpdateJobs,
            MessageOptions { what: 0, ..Default::default() }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(ServiceError::Dispatch(error.to_string())),
        }
    }

    fn update_jobs(&self) -> Result<(), CallbackFailure> {
        self._handler.remove_messages(0);
        if self._tracked_by_required_constraints.iter().all(Vec::is_empty) { Ok(()) }
        else { Err(CallbackFailure::new(TrackingIncomplete)) }
    }
}
