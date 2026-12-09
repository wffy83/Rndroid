// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PrefetchController's constructor and UsageStats launch-time callback boundary.
//! JobStatus tracking and its MSG0/threshold execution remain an explicit phase-600 gate.

use crate::native_job_store::service::ServiceError;
use binder::ExceptionCode;
use native_framework::native_activity_thread_runtime::{NativeApplicationContext, NativeContextAppWidgetManager};
use crate::native_alarm_queue::AlarmQueue;
use crate::native_appscheduling_thread::AppSchedulingModuleThread;
use native_framework::native_context_abi::StatusRef;
use native_device_config_read::{DeviceConfigPropertiesExt, NativeDeviceConfigProperties};
use native_handler_runtime::{CallbackFailure, HandlerError, MessageOptions,
    TypedEventDispatcher, TypedHandler};
use crate::native_usage_stats_internal_client::{EstimatedLaunchTimeChangedListener, LaunchTimeReply,
    UsageStatsInternal};
use std::{collections::HashMap, ffi::c_void, fmt, sync::{Arc, Mutex, Weak}};

const MSG_PROCESS_UPDATED_ESTIMATED_LAUNCH_TIME: i32 = 1;
const DEFAULT_LAUNCH_TIME_THRESHOLD_MS: i64 = 7 * 60 * 60 * 1_000;
const DEFAULT_LAUNCH_TIME_ALLOWANCE_MS: i64 = 20 * 60 * 1_000;
const HOUR_MS: i64 = 60 * 60 * 1_000;

enum PrefetchEvent {
    LaunchTimeChanged { user: i32, package: String, wall_time: i64 },
    ReevaluateConstants,
}

struct PrefetchDispatcher(Mutex<Weak<PrefetchController>>);
impl TypedEventDispatcher<PrefetchEvent> for PrefetchDispatcher {
    fn dispatch(&self, event: PrefetchEvent) {
        self.try_dispatch(event).expect("PrefetchController Handler callback failed");
    }

    fn try_dispatch(&self, event: PrefetchEvent) -> Result<(), CallbackFailure> {
        let owner = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).upgrade();
        if let Some(owner) = owner {
            match event {
                PrefetchEvent::LaunchTimeChanged { user, package, wall_time } =>
                    owner.process_updated_estimated_launch_time(user, &package, wall_time),
                PrefetchEvent::ReevaluateConstants => owner.reevaluate_constants(),
            }
        } else {
            Ok(())
        }
    }
}

#[derive(Debug)]
struct TrackingIncomplete;
impl fmt::Display for TrackingIncomplete {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("PrefetchController nonempty JobStatus tracking is not implemented")
    }
}
impl std::error::Error for TrackingIncomplete {}

/// The original PrefetchController instance allocated after JobStore.initAsync. Its UsageStats
/// listener retains this same object; the service retains it for its full process lifetime.
pub(crate) struct PrefetchController {
    context: NativeApplicationContext,
    app_widget_manager: Mutex<Option<NativeContextAppWidgetManager>>,
    handler: TypedHandler<PrefetchEvent>,
    shared_handler: TypedHandler<PrefetchEvent>,
    _threshold_alarm: Arc<AlarmQueue<(i32, String)>>,
    _usage: UsageStatsInternal,
    // Before phase 600 there are no tracked JobStatus objects, even when the disk JobSet is
    // nonempty. The phase-600 path is blocked until it can populate and evaluate this set.
    tracked: Mutex<HashMap<(i32, String), usize>>,
    constants: Mutex<PrefetchConstants>,
}

#[allow(dead_code)] // Raw DeviceConfig values are retained for the original controller dump.
struct PrefetchConstants {
    raw_launch_time_threshold_ms: i64,
    raw_launch_time_allowance_ms: i64,
    launch_time_threshold_ms: i64,
    launch_time_allowance_ms: i64,
    should_reevaluate: bool,
}

impl PrefetchController {
    pub(crate) fn new(context: NativeApplicationContext,
        app_thread: &AppSchedulingModuleThread) -> Result<Arc<Self>, ServiceError> {
        let queue = app_thread.queue().ok_or_else(|| ServiceError::Dispatch(
            "PrefetchController AppSchedulingModuleThread has no Looper".to_owned()))?;
        let dispatcher = Arc::new(PrefetchDispatcher(Mutex::new(Weak::new())));
        let handler = queue.create_handler(false, false).typed(dispatcher.clone());
        let shared_handler = AppSchedulingModuleThread::get_handler()
            .map_err(|error| ServiceError::Dispatch(error.to_string()))?
            .ok_or(ServiceError::Incomplete("AppSchedulingModuleThread shared Handler"))?
            .typed(dispatcher.clone());
        let threshold_alarm = Arc::new(AlarmQueue::new(context.clone(), queue,
            "*job.prefetch*".to_owned(), "Prefetch threshold".to_owned(), false,
            DEFAULT_LAUNCH_TIME_THRESHOLD_MS / 10)
            .map_err(|error| ServiceError::Prefetch(error.to_string()))?);
        let usage = UsageStatsInternal::get().ok_or(ServiceError::Incomplete(
            "PrefetchController UsageStatsManagerInternal LocalService"))?;
        let owner = Arc::new(Self { context, app_widget_manager: Mutex::new(None),
            handler, shared_handler, _threshold_alarm: threshold_alarm, _usage: usage,
            tracked: Mutex::new(HashMap::new()),
            constants: Mutex::new(PrefetchConstants {
                raw_launch_time_threshold_ms: DEFAULT_LAUNCH_TIME_THRESHOLD_MS,
                raw_launch_time_allowance_ms: DEFAULT_LAUNCH_TIME_ALLOWANCE_MS,
                launch_time_threshold_ms: DEFAULT_LAUNCH_TIME_THRESHOLD_MS,
                launch_time_allowance_ms: DEFAULT_LAUNCH_TIME_ALLOWANCE_MS,
                should_reevaluate: false,
            }) });
        *dispatcher.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Arc::downgrade(&owner);
        // UsageStats CopyOnWriteArraySet retains the original listener object. Registration
        // never queries estimated time or invokes this callback during construction.
        owner._usage.register_launch_time_changed_listener(&EstimatedLaunchTimeChangedListener {
            identity: Arc::as_ptr(&owner) as usize,
            context: Arc::as_ptr(&owner).cast_mut().cast(),
            invoke: launch_time_changed, retain: retain_listener, release: release_listener,
        });
        Ok(owner)
    }

    /// The only non-default StateController.onSystemServicesReady before QuotaController.
    /// Context's nullable cached fetcher remains authoritative: a null appwidget service
    /// assigns null, while a non-null manager constructor failure propagates at this slot.
    pub(crate) fn on_system_services_ready(&self) -> Result<(), ServiceError> {
        let manager = self.context.app_widget_manager().map_err(ServiceError::AppWidget)?;
        let old = {
            let mut slot = self.app_widget_manager.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::replace(&mut *slot, manager)
        };
        drop(old);
        Ok(())
    }

    pub(crate) fn prepare_for_updated_constants(&self) {
        self.constants.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .should_reevaluate = false;
    }

    pub(crate) fn process_constant(&self, properties: &NativeDeviceConfigProperties,
        key: &str) -> Result<(), ServiceError> {
        match key {
            "pc_launch_time_allowance_ms" => {
                let raw = properties.get_long(key, DEFAULT_LAUNCH_TIME_ALLOWANCE_MS);
                let value = raw.clamp(0, 2 * HOUR_MS);
                let mut constants = self.constants.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                constants.raw_launch_time_allowance_ms = raw;
                if constants.launch_time_allowance_ms != value {
                    constants.launch_time_allowance_ms = value;
                    constants.should_reevaluate = true;
                }
            },
            "pc_launch_time_threshold_ms" => {
                let raw = properties.get_long(key, DEFAULT_LAUNCH_TIME_THRESHOLD_MS);
                let value = raw.clamp(HOUR_MS, 24 * HOUR_MS);
                let changed = {
                    let mut constants = self.constants.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    constants.raw_launch_time_threshold_ms = raw;
                    if constants.launch_time_threshold_ms == value { false }
                    else {
                        constants.launch_time_threshold_ms = value;
                        constants.should_reevaluate = true;
                        true
                    }
                };
                if changed {
                    self._threshold_alarm.set_min_time_between_alarms_ms(value / 10)
                        .map_err(|error| ServiceError::Prefetch(error.to_string()))?;
                }
            },
            _ => {},
        }
        Ok(())
    }

    pub(crate) fn on_constants_updated(&self) -> Result<(), ServiceError> {
        if !self.constants.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .should_reevaluate { return Ok(()); }
        match self.shared_handler.send(PrefetchEvent::ReevaluateConstants,
            MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(ServiceError::Dispatch(error.to_string())),
        }
    }

    fn reevaluate_constants(&self) -> Result<(), CallbackFailure> {
        if self.tracked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_empty() {
            Ok(())
        } else {
            Err(CallbackFailure::new(TrackingIncomplete))
        }
    }

    fn process_updated_estimated_launch_time(&self, user: i32, package: &str,
        _wall_time: i64) -> Result<(), CallbackFailure> {
        // Java MSG1 does not cache launch time when no prefetch job has ever been seen for this
        // package. Any future nonempty tracked set requires the full cache/alarm/constraint path.
        let tracked = self.tracked.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if tracked.contains_key(&(user, package.to_owned())) {
            Err(CallbackFailure::new(TrackingIncomplete))
        } else {
            Ok(())
        }
    }
}

unsafe extern "C" fn retain_listener(context: *mut c_void) {
    Arc::increment_strong_count(context.cast::<PrefetchController>());
}
unsafe extern "C" fn release_listener(context: *mut c_void) {
    drop(Arc::from_raw(context.cast::<PrefetchController>()));
}
unsafe extern "C" fn launch_time_changed(context: *mut c_void, user: i32,
    package: *const u8, length: usize, wall_time: i64, reply: LaunchTimeReply,
    output: *mut c_void) {
    if context.is_null() || (length != 0 && package.is_null()) {
        let error = binder::Status::new_exception_str(ExceptionCode::NULL_POINTER,
            Some("PrefetchController launch-time listener received null input"));
        reply(output, StatusRef::borrow(&error));
        return;
    }
    let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(package, length) };
    let package = match std::str::from_utf8(bytes) {
        Ok(package) => package.to_owned(),
        Err(_) => {
            let error = binder::Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT,
                Some("PrefetchController launch-time package is not UTF-8"));
            reply(output, StatusRef::borrow(&error));
            return;
        },
    };
    let owner = &*context.cast::<PrefetchController>();
    let result = owner.handler.send(PrefetchEvent::LaunchTimeChanged {
        user, package, wall_time,
    }, MessageOptions { what: MSG_PROCESS_UPDATED_ESTIMATED_LAUNCH_TIME,
        ..MessageOptions::default() });
    match result {
        Ok(()) | Err(HandlerError::QueueClosed) => reply(output, StatusRef::OK),
        Err(error) => {
            let status = binder::Status::new_exception_str(ExceptionCode::ILLEGAL_STATE,
                Some(&error.to_string()));
            reply(output, StatusRef::borrow(&status));
        },
    }
}
