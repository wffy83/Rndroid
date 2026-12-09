// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native BatteryStatsService/Impl state reached by BatteryService and DeviceIdle.
//!
//! The service Handler, single external-stats worker, Impl lock and persistent History are one
//! owner. Construction is fail-closed until the original Context, Handler, storage and live user
//! source are supplied.

#![allow(missing_docs)]

#[cfg(native_services_image)]
use native_framework::native_core_oj::native_calendar;
use native_framework::native_system_time;
use native_framework::native_binder_calls_stats::BinderCallStat;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

#[cfg(not(native_services_image))]
extern crate self as native_battery_stats_device_idle;
#[cfg(not(native_services_image))]
extern crate native_power_manager_internal_client;
#[cfg(not(native_services_image))]
extern crate native_usb_state_payload;

mod battery_state;
mod worker_executor;
mod constants;
mod controller_activity_summary;
mod cpu_wakeup_stats;
mod power_management;
mod external_stats;
mod global_timer_summary;
mod global_tail_summary;
pub mod history_step_details;
mod kernel_stats;
mod radio_access_technology;
mod radio_wifi_summary;
mod interactive;
mod sampling_counter;
#[allow(dead_code)] // Wired only with the complete v212 Impl summary, never a partial writer.
mod summary;
mod uid_process_state;
mod uid_collections;
mod uid_cpu_summary;
mod uid_summary;
mod uid_summary_stream;
mod batch_timer;
mod daily;
mod duration_timer_summary;
mod binder_service;
mod usage_stats_store;
pub use binder_service::BatteryStatsServiceClient;

pub use battery_state::{
    BatteryStateUpdate,
    BatteryStatsDependencies,
    BatteryStatsResult,
    BatteryStatsUserInfoProvider,
};
#[cfg(not(native_services_image))]
pub use battery_state::{BinderCallAccounting, BinderCallKey, UidBinderCallAccounting};
pub use history_step_details::{
    HistoryStepDetailsCalculatorImpl, HistoryStepExternalStatsSync, HistoryStepPlatformIdleState,
    UidBatteryCpuTimes, UidHistoryStepTimes,
};
const INTERNAL_SERVICE: &str = "android.os.BatteryStatsInternal";

/// Construction transfers the same original callback failure to the SS Thread boundary.
/// Older Native-only constructor diagnostics remain Native errors, not guessed Throwables.
#[derive(Debug)]
pub struct BatteryStatsConstructionError(native_framework::native_handler_runtime::CallbackFailure);
impl BatteryStatsConstructionError {
    pub fn into_callback_failure(self) -> native_framework::native_handler_runtime::CallbackFailure { self.0 }
}
impl From<native_framework::native_handler_runtime::CallbackFailure> for BatteryStatsConstructionError {
    fn from(error: native_framework::native_handler_runtime::CallbackFailure) -> Self { Self(error) }
}
impl From<String> for BatteryStatsConstructionError {
    fn from(error: String) -> Self {
        Self(native_framework::native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, error)))
    }
}
impl From<&str> for BatteryStatsConstructionError {
    fn from(error: &str) -> Self { Self::from(error.to_owned()) }
}
impl std::fmt::Display for BatteryStatsConstructionError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { std::fmt::Display::fmt(&self.0, out) }
}
impl std::error::Error for BatteryStatsConstructionError {}

use battery_state::{
    start_service_thread, BackgroundWriteDispatcher, BackgroundWriteTask,
    BatteryStatsState, CpuSyncScheduler, ImplDispatcher, ImplEvent, ReadLockedOutcome,
    ServiceEvent,
};
use external_stats::{CpuStatsCollector, ExternalStatsWorker, PlatformIdleState};
use native_framework::native_power_profile::PowerProfileCpuProjection;
use native_framework::native_activity_thread_runtime::{
    BroadcastDelivery, BroadcastPendingResult, NativeBroadcastReceiver, NativeRegisteredReceiver,
    NativeSystemActivityThread, ReceiverRegistrationSpec,
};
use native_framework::native_alarm_manager_client::OnAlarmListener;
use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentObserverRegistration, ContentObserverServiceEndpoint,
    NativeContentObserverTransport,
};
use native_framework::native_content_settings_client::NativeBatteryStatsGlobalSettingsClient;
use native_framework::native_handler_runtime::{
    elapsed_realtime_millis, uptime_millis, CallbackFailure, CallbackToken, Handler,
    HandlerExecutor,
    HandlerThread, MessageOptions, TypedEventDispatcher, TypedHandler,
};
use native_framework::native_intent::IntentFilter;
use crate::native_usb_state_payload::UsbStateExtras;
use std::ffi::CString;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use once_cell::sync::OnceCell;

const EVENT_TEMP_WHITELIST: i32 = 0x0011;
const EVENT_FLAG_START: i32 = 0x8000;
const EVENT_FLAG_FINISH: i32 = 0x4000;
const EVENT_TEMP_WHITELIST_START: i32 = EVENT_TEMP_WHITELIST | EVENT_FLAG_START;
const EVENT_TEMP_WHITELIST_FINISH: i32 = EVENT_TEMP_WHITELIST | EVENT_FLAG_FINISH;
const DEFAULT_BATTERY_LEVEL_COLLECTION_DELAY_MILLIS: i64 = 300_000;
const DEFAULT_MAX_HISTORY_FILES: i32 = 32;
const DEFAULT_MAX_HISTORY_BUFFER_SIZE: i32 = 128 * 1024;
const DEFAULT_MAX_HISTORY_FILES_LOW_RAM: i32 = 64;
const DEFAULT_MAX_HISTORY_BUFFER_SIZE_LOW_RAM: i32 = 64 * 1024;
const TRACE_TAG_POWER: u64 = 1 << 17;
const BATTERY_CHARGING_STATE_UPDATE_DELAY_URI: &str =
    "content://settings/global/battery_charging_state_update_delay";
const HOUR_MILLIS: i64 = 3_600_000;
const DAY_MILLIS: i64 = 24 * HOUR_MILLIS;
const LONG_PLUG_ALARM_WINDOW_MILLIS: i64 = HOUR_MILLIS;
const TAG: &str = "BatteryStatsImpl";
const ACTION_USB_STATE: &str = "android.hardware.usb.action.USB_STATE";

extern "C" {
    fn atrace_get_enabled_tags() -> u64;
    fn atrace_int_body(name: *const std::os::raw::c_char, value: i32);
    fn atrace_instant_for_track_body(
        track: *const std::os::raw::c_char,
        name: *const std::os::raw::c_char,
    );
    fn getuid() -> u32;
}

struct ProductionClock;

impl native_framework::native_battery_stats_history::Clock for ProductionClock {
    fn current_time_millis(&self) -> i64 {
        native_system_time::current_time_millis()
    }

    fn elapsed_realtime_millis(&self) -> i64 {
        elapsed_realtime_millis() as i64
    }

    fn uptime_millis(&self) -> i64 {
        uptime_millis() as i64
    }
}

struct ProductionDiagnostics;

impl native_framework::native_battery_stats_history::Diagnostics for ProductionDiagnostics {
    fn warning(&self, message: &str) {
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "BatteryStatsHistory", message);
    }

    fn error(&self, message: &str) {
        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "BatteryStatsHistory", message);
    }

    fn wtf(&self, message: &str) -> native_framework::native_battery_stats_history::Result<()> {
        native_framework::native_log_wtf::wtf_stack(native_framework::native_log_wtf::SYSTEM, "BatteryStatsHistory", message);
        Ok(())
    }

    fn commit_sys_config_file(&self, name: &str, duration_millis: i64) {
        let event =
            native_framework::SystemConfigFileCommitEventLogger::new(
                name.to_owned(),
            );
        event.set_start_time((uptime_millis() as i64).wrapping_sub(duration_millis));
        event.on_finish_write();
    }
}

struct ProductionTrace {
    set_property: bool,
}

impl ProductionTrace {
    fn new() -> Self {
        let userdebug = native_framework::native_system_properties::get("ro.build.type")
            .map(|build_type| build_type == "userdebug")
            .unwrap_or(false);
        Self {
            set_property: userdebug && unsafe { getuid() } == 1_000,
        }
    }

    fn tag_enabled() -> bool {
        unsafe { atrace_get_enabled_tags() & TRACE_TAG_POWER != 0 }
    }
}

impl native_framework::native_battery_stats_history::TraceDelegate for ProductionTrace {
    fn tracing_enabled(&self) -> bool {
        Self::tag_enabled() || self.set_property
    }

    fn counter(&self, name: &str, value: i32) -> native_framework::native_battery_stats_history::Result<()> {
        let name = CString::new(name).map_err(|error| {
            native_framework::native_battery_stats_history::Error::Format(format!(
                "battery history trace counter contains NUL: {error}"
            ))
        })?;
        if Self::tag_enabled() {
            unsafe { atrace_int_body(name.as_ptr(), value) };
        }
        if self.set_property {
            let name = format!("debug.tracing.{}", name.to_string_lossy());
            native_framework::native_system_properties_values_owner::SystemProperties::set_str(&name, &value.to_string()).map_err(|error| {
                native_framework::native_battery_stats_history::Error::Dependency(Box::new(error))
            })?;
        }
        Ok(())
    }

    fn instant_event(&self, track: &str, name: &str) -> native_framework::native_battery_stats_history::Result<()> {
        if !Self::tag_enabled() {
            return Ok(());
        }
        let track = CString::new(track).map_err(|error| {
            native_framework::native_battery_stats_history::Error::Format(format!(
                "battery history trace track contains NUL: {error}"
            ))
        })?;
        let name = CString::new(name).map_err(|error| {
            native_framework::native_battery_stats_history::Error::Format(format!(
                "battery history trace event contains NUL: {error}"
            ))
        })?;
        unsafe { atrace_instant_for_track_body(track.as_ptr(), name.as_ptr()) };
        Ok(())
    }
}

pub struct BatteryStatsProductionDependencies {
    pub application_context: native_framework::native_context_impl::NativeApplicationContext,
    pub background_handler: Handler,
    pub system_dir: PathBuf,
    pub user_info: Arc<dyn BatteryStatsUserInfoProvider>,
    pub reset_callback: Arc<dyn BatteryStatsResetCallback>,
}

/// The original BatteryStatsImpl.MyHandler MSG_REPORT_RESET_STATS callback to AMS.
/// The same AMS OomAdjProfiler instance handles both the constructor's initial power state
/// and this asynchronous reset notification; this trait does not own or copy that state.
pub trait BatteryStatsResetCallback: Send + Sync {
    fn battery_stats_reset(&self) -> Result<(), String>;
    /// Same original AMS BatteryCallback; invoked by Impl MyHandler, not the Health thread.
    fn battery_send_broadcast(&self, intent: native_framework::native_intent::Intent)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    /// Original MyHandler MSG_REPORT_CPU_UPDATE_NEEDED, using the same AMS AppProfiler.
    fn battery_needs_cpu_update(&self)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

pub struct BatteryStatsSystemServicesReadyDependencies {
    /// The original BatteryStatsService Context, shared with its worker's manager lookups.
    pub context: native_framework::native_context_impl::NativeApplicationContext,
    pub settings: NativeBatteryStatsGlobalSettingsClient,
    pub device_config: native_device_config_system_server::SystemServerDeviceConfig,
    pub content_service: Arc<dyn ContentObserverServiceEndpoint>,
    pub target_sdk: i32,
    pub uncaught_failure: fn(&str) -> !,
    pub activity_thread: Arc<NativeSystemActivityThread>,
}

#[derive(Clone)]
pub(in crate::native_battery_stats_device_idle) struct DeviceIdleEvent {
    code: i32,
    name: String,
    uid: i32,
    elapsed_realtime_millis: i64,
    uptime_millis: i64,
}

pub(in crate::native_battery_stats_device_idle) struct AlarmHistoryEvent {
    code: i32,
    name: Option<String>,
    work_source: Option<native_framework::native_power_manager_interface::WorkSource>,
    uid: i32,
    elapsed_realtime_millis: i64,
    uptime_millis: i64,
}

pub(in crate::native_battery_stats_device_idle) struct WakeupAlarmEvent {
    package: Option<String>,
    uid: i32,
    work_source: Option<native_framework::native_power_manager_interface::WorkSource>,
    tag: Option<String>,
    elapsed_ms: i64,
    uptime_ms: i64,
}

/// Alarm's AMS caller and the original service Handler use the same retained error carrier.
/// A known Binder exception or existing callback keeps its producer's readout; opaque owner
/// errors remain their original boxed cause, never a Throwable reconstructed from Display.
pub fn alarm_failure_into_callback(error: Box<dyn std::error::Error + Send + Sync>)
    -> native_framework::native_handler_runtime::CallbackFailure {
    let error = match error.downcast::<native_framework::native_handler_runtime::CallbackFailure>() {
        Ok(failure) => return *failure,
        Err(error) => error,
    };
    match error.downcast::<binder::Status>() {
        Ok(status) => native_framework::native_binder_death::failure::status_to_callback_failure(*status),
        Err(error) => native_framework::native_handler_runtime::CallbackFailure::from_boxed(error),
    }
}

/// One working ProcessCpuTracker.Stats sample handed from AppProfiler to BatteryStatsImpl.
#[derive(Clone)]
pub struct ActivityManagerCpuSample {
    pub pid: i32,
    pub uid: i32,
    pub name: String,
    pub user_ms: i32,
    pub system_ms: i32,
    pub working: bool,
}

pub(in crate::native_battery_stats_device_idle) struct Inner {
    permission_enforcer: native_framework::native_context_impl::NativeContextPermissionEnforcer,
    // BatteryStatsService.mLock: producer ordering, distinct from BatteryStatsImpl's mStats
    // monitor and the Handler publication slot. Preserve Java monitor reentrancy.
    service_lock: parking_lot::ReentrantMutex<()>,
    state: Mutex<BatteryStatsState>,
    // BatteryStatsService.mPowerProfile is the same object injected into BatteryStatsImpl.
    #[allow(dead_code)] // Retained for subsequent BatteryStatsService profile consumers.
    power_profile: Arc<PowerProfileCpuProjection>,
    cpu_wakeup_stats: OnceCell<Arc<cpu_wakeup_stats::CpuWakeupStats>>,
    usage_stats_store: OnceCell<Arc<usage_stats_store::BatteryUsageStatsStore>>,
    usage_stats_provider: OnceCell<usage_stats_store::BatteryUsageStatsProvider>,
    external_stats: ExternalStatsWorker,
    application_context: native_framework::native_context_impl::NativeApplicationContext,
    background_handler: Option<Handler>,
    background_write_events: Option<TypedHandler<BackgroundWriteTask>>,
    impl_events: Option<TypedHandler<ImplEvent>>,
    reset_callback: Option<Arc<dyn BatteryStatsResetCallback>>,
    user_info: Arc<dyn BatteryStatsUserInfoProvider>,
    cpu_stats: Mutex<CpuStatsCollector>,
    // Retain the service's constructor-issued scheduler root; Impl's HistorySync invokes
    // the same instance, whose inward reference to this service remains weak.
    #[allow(dead_code)]
    cpu_sync: Arc<CpuSyncScheduler>,
    platform_idle: Arc<PlatformIdleState>,
    service_events: Mutex<Option<TypedHandler<ServiceEvent>>>,
    threads: Mutex<Option<HandlerThread>>,
    system_services_ready: Mutex<Option<SystemServicesReadyState>>,
}

struct SystemServicesReadyState {
    _settings_observers: Vec<ContentObserverRegistration>,
    alarm_manager: Option<native_framework::native_context_impl::NativeContextAlarmManager>,
    alarm_listener: Option<OnAlarmListener>,
    uncaught_failure: fn(&str) -> !,
    usb_receiver: NativeRegisteredReceiver,
}

impl Inner {
    /// BatteryStatsService.isCharging has no permission gate and uses only the Impl monitor.
    fn is_charging(&self) -> bool { lock(&self.state).is_charging() }
}

impl Drop for SystemServicesReadyState {
    fn drop(&mut self) {
        if let (Some(manager), Some(listener)) = (&self.alarm_manager, &self.alarm_listener) {
            let _ = manager.cancel_listener(listener);
        }
        if let Err(error) = self.usb_receiver.unregister() {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM,
                TAG,
                &format!("USB state receiver release failed: {error}"),
            );
        }
        // ContentObserverRegistration and OnAlarmListener then release in field order. The
        // observer transport is detached before ContentService.unregisterContentObserver.
    }
}

struct UsbStateReceiver {
    owner: std::sync::Weak<Inner>,
}

impl NativeBroadcastReceiver for UsbStateReceiver {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        _pending_result: &mut BroadcastPendingResult,
    ) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        if delivery.intent.action.as_deref() != Some(ACTION_USB_STATE) {
            return Ok(());
        }
        let extras = UsbStateExtras::decode(&delivery.owner_payload)?;
        let Some(owner) = self.owner.upgrade() else { return Ok(()) };
        let result = lock(&owner.state)
            .note_usb_connection_state(
                extras.connected,
                elapsed_realtime_millis() as i64,
                uptime_millis() as i64,
            )
            .map_err(|error| error.to_string());
        result.map_err(Into::into)
    }
}

fn usb_state_registration() -> ReceiverRegistrationSpec {
    let mut filter = IntentFilter::default();
    filter.add_action(ACTION_USB_STATE);
    ReceiverRegistrationSpec {
        filter,
        package_name: "android".to_owned(),
        feature_id: None,
        receiver_id: None,
        required_permission: None,
        user_id: 0,
        flags: 0,
    }
}

impl Inner {
    fn note_wakelock(self: &Arc<Self>, uid: i32, pid: i32, name: &str,
        history_name: Option<&str>, kind: i32, unimportant: Option<bool>)
        -> BatteryStatsResult<()> {
        self.permission_enforcer.enforce_permission(
            "android.permission.UPDATE_DEVICE_STATS", binder::ThreadState::get_calling_pid(),
            binder::ThreadState::get_calling_uid() as i32)?;
        let _service = self.service_lock.lock();
        let event = ServiceEvent::Wakelock { owner: Arc::clone(self), uid, pid,
            name: name.to_owned(), history_name: history_name.map(str::to_owned), kind,
            unimportant, elapsed_ms: elapsed_realtime_millis() as i64,
            uptime_ms: uptime_millis() as i64 };
        let handler = lock(&self.service_events).as_ref().cloned()
            .ok_or("BatteryStats service Handler is not published")?;
        match handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn note_wakelock_from_source(self: &Arc<Self>,
        source: Option<&native_framework::native_power_manager_interface::WorkSource>, pid: i32, name: &str,
        history_name: Option<&str>, kind: i32, unimportant: Option<bool>)
        -> BatteryStatsResult<()> {
        self.permission_enforcer.enforce_permission(
            "android.permission.UPDATE_DEVICE_STATS", binder::ThreadState::get_calling_pid(),
            binder::ThreadState::get_calling_uid() as i32)?;
        // BatteryStatsService copies the complete WorkSource before acquiring mLock. Keep
        // nullable source and every WorkChain backing-array tail for the later Impl call.
        let source = source.cloned();
        let _service = self.service_lock.lock();
        let event = ServiceEvent::WakelockFromSource { owner: Arc::clone(self), source, pid,
            name: name.to_owned(), history_name: history_name.map(str::to_owned), kind,
            unimportant, elapsed_ms: elapsed_realtime_millis() as i64,
            uptime_ms: uptime_millis() as i64 };
        let handler = lock(&self.service_events).as_ref().cloned()
            .ok_or("BatteryStats service Handler is not published")?;
        match handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn note_change_wakelock_from_source(self: &Arc<Self>,
        source: Option<&native_framework::native_power_manager_interface::WorkSource>, pid: i32, name: &str,
        history_name: Option<&str>, kind: i32,
        new_source: Option<&native_framework::native_power_manager_interface::WorkSource>, new_pid: i32,
        new_name: &str, new_history_name: Option<&str>, new_kind: i32,
        new_unimportant: bool) -> BatteryStatsResult<()> {
        self.permission_enforcer.enforce_permission(
            "android.permission.UPDATE_DEVICE_STATS", binder::ThreadState::get_calling_pid(),
            binder::ThreadState::get_calling_uid() as i32)?;
        // Java evaluates old copy then new copy, both before mLock/time sampling.
        let source = source.cloned();
        let new_source = new_source.cloned();
        let _service = self.service_lock.lock();
        let event = ServiceEvent::WakelockChangeFromSource { owner: Arc::clone(self), source,
            pid, name: name.to_owned(), history_name: history_name.map(str::to_owned), kind,
            new_source, new_pid, new_name: new_name.to_owned(),
            new_history_name: new_history_name.map(str::to_owned), new_kind,
            new_unimportant, elapsed_ms: elapsed_realtime_millis() as i64,
            uptime_ms: uptime_millis() as i64 };
        let handler = lock(&self.service_events).as_ref().cloned()
            .ok_or("BatteryStats service Handler is not published")?;
        match handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn note_sync(self: &Arc<Self>, name: &str, uid: i32, start: bool)
        -> BatteryStatsResult<()> {
        self.permission_enforcer.enforce_permission(
            "android.permission.UPDATE_DEVICE_STATS", binder::ThreadState::get_calling_pid(),
            binder::ThreadState::get_calling_uid() as i32)?;
        {
            // BatteryStatsService.mLock protects capture and the original Handler post.
            // The statslog write is outside it, even when Handler.post returns false.
            let _service = self.service_lock.lock();
            let event = ServiceEvent::Sync { owner: Arc::clone(self), name: name.to_owned(), uid,
                start, elapsed_ms: elapsed_realtime_millis() as i64,
                uptime_ms: uptime_millis() as i64 };
            let handler = lock(&self.service_events).as_ref().cloned()
                .ok_or("BatteryStats service Handler is not published")?;
            match handler.send(event, MessageOptions::default()) {
                Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => {},
                Err(error) => return Err(error.into()),
            }
        }
        // API-34 FrameworkStatsLog.write_non_chained(SYNC_STATE_CHANGED, uid, null,
        // name, ON/OFF), using the original shared StatsEvent and libstatssocket.
        native_framework::native_framework_stats_log_job_client::sync_state_changed(uid, Some(name), start);
        Ok(())
    }

    fn note_job(self: &Arc<Self>, name: &str, uid: i32, stop_reason: Option<i32>)
        -> BatteryStatsResult<()> {
        self.permission_enforcer.enforce_permission(
            "android.permission.UPDATE_DEVICE_STATS", binder::ThreadState::get_calling_pid(),
            binder::ThreadState::get_calling_uid() as i32)?;
        let _service = self.service_lock.lock();
        let event = ServiceEvent::Job { owner: self.clone(), name: name.to_owned(), uid,
            stop_reason, elapsed_ms: elapsed_realtime_millis() as i64,
            uptime_ms: uptime_millis() as i64 };
        let handler = lock(&self.service_events).as_ref().cloned()
            .ok_or("BatteryStats service Handler is not published")?;
        match handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn note_network_stats_enabled(self: &Arc<Self>) -> BatteryStatsResult<()> {
        self.permission_enforcer.enforce_permission(
            "android.permission.UPDATE_DEVICE_STATS", binder::ThreadState::get_calling_pid(),
            binder::ThreadState::get_calling_uid() as i32)?;
        let _service = self.service_lock.lock();
        let handler = lock(&self.service_events).as_ref().cloned()
            .ok_or("BatteryStats service Handler is not published")?;
        match handler.send(
            ServiceEvent::NetworkStatsEnabled { owner: Arc::clone(self) },
            MessageOptions::default(),
        ) {
            // Handler.post's boolean is intentionally ignored by the original Binder method.
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn note_alarm(self: &Arc<Self>, code: i32, name: Option<&str>,
        work_source: Option<&native_framework::native_power_manager_interface::WorkSource>, uid: i32,
        method_name: &str) -> BatteryStatsResult<()> {
        // These are BatteryStatsService's direct methods, not IBatteryStats AIDL calls or the
        // PermissionEnforcer generated wrapper used by other statistics methods.
        self.application_context.enforce_calling_or_self_permission(
            "android.permission.UPDATE_DEVICE_STATS", Some(method_name))?;
        // new WorkSource(workSource) occurs before mLock. Keep all entries, chains and backing
        // arrays, not a flattened attribution UID snapshot or a post-queue borrowed reference.
        let work_source = work_source.cloned();
        let _service = self.service_lock.lock();
        let elapsed_realtime_millis = elapsed_realtime_millis() as i64;
        let uptime_millis = uptime_millis() as i64;
        let event = ServiceEvent::Alarm {
            owner: Arc::clone(self),
            event: AlarmHistoryEvent { code, name: name.map(str::to_owned), work_source, uid,
                elapsed_realtime_millis, uptime_millis },
        };
        let handler = lock(&self.service_events).as_ref().cloned()
            .ok_or("BatteryStats service Handler is not published")?;
        match handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure)) => Err(Box::new(failure)),
            Err(error) => Err(error.into()),
        }
    }

    fn note_wakeup_alarm(self: &Arc<Self>, package: Option<&str>, uid: i32,
        work_source: Option<&native_framework::native_power_manager_interface::WorkSource>,
        tag: Option<&str>) -> BatteryStatsResult<()> {
        self.application_context.enforce_calling_or_self_permission(
            "android.permission.UPDATE_DEVICE_STATS", Some("noteWakupAlarm"))?;
        // Original new WorkSource precedes mLock and both clock samples. Its full entries,
        // names and WorkChains must survive until the original service Handler consumes it.
        let work_source = work_source.cloned();
        let _service = self.service_lock.lock();
        let elapsed_ms = elapsed_realtime_millis() as i64;
        let uptime_ms = uptime_millis() as i64;
        let event = ServiceEvent::WakeupAlarm { owner: Arc::clone(self),
            event: WakeupAlarmEvent { package: package.map(str::to_owned), uid,
                work_source, tag: tag.map(str::to_owned), elapsed_ms, uptime_ms } };
        let handler = lock(&self.service_events).as_ref().cloned()
            .ok_or("BatteryStats service Handler is not published")?;
        match handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure)) => Err(Box::new(failure)),
            Err(error) => Err(error.into()),
        }
    }

    fn note_screen_state(self: &Arc<Self>, state: i32) -> BatteryStatsResult<()> {
        self.permission_enforcer.enforce_permission(
            "android.permission.UPDATE_DEVICE_STATS", binder::ThreadState::get_calling_pid(),
            binder::ThreadState::get_calling_uid() as i32)?;
        let _service = self.service_lock.lock();
        let event = ServiceEvent::ScreenState { owner: self.clone(), state,
            elapsed_ms: elapsed_realtime_millis() as i64, uptime_ms: uptime_millis() as i64,
            current_ms: native_system_time::current_time_millis() };
        let handler = lock(&self.service_events).as_ref().cloned()
            .ok_or("BatteryStats service Handler is not published")?;
        match handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
    fn note_screen_brightness(self: &Arc<Self>, brightness: i32) -> BatteryStatsResult<()> {
        self.permission_enforcer.enforce_permission(
            "android.permission.UPDATE_DEVICE_STATS", binder::ThreadState::get_calling_pid(),
            binder::ThreadState::get_calling_uid() as i32)?;
        {
            let _service = self.service_lock.lock();
            let event = ServiceEvent::ScreenBrightness { owner: self.clone(), brightness,
                elapsed_ms: elapsed_realtime_millis() as i64, uptime_ms: uptime_millis() as i64 };
            let handler = lock(&self.service_events).as_ref().cloned()
                .ok_or("BatteryStats service Handler is not published")?;
            match handler.send(event, MessageOptions::default()) {
                Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => {},
                Err(error) => return Err(error.into()),
            }
        }
        // Original atom is emitted after releasing BatteryStatsService.mLock, not in the
        // queued Impl callback; Handler.post(false) does not suppress it.
        unsafe { native_battery_stats_screen_brightness(brightness); }
        Ok(())
    }
    fn note_user_activity(self: &Arc<Self>, uid: i32, event: i32) -> BatteryStatsResult<()> {
        self.permission_enforcer.enforce_permission(
            "android.permission.UPDATE_DEVICE_STATS", binder::ThreadState::get_calling_pid(),
            binder::ThreadState::get_calling_uid() as i32)?;
        let _service = self.service_lock.lock();
        let event = ServiceEvent::UserActivity { owner: self.clone(), uid, event,
            elapsed_ms: elapsed_realtime_millis() as i64, uptime_ms: uptime_millis() as i64 };
        let handler = lock(&self.service_events).as_ref().cloned()
            .ok_or("BatteryStats service Handler is not published")?;
        match handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
    fn note_vibrator_on(self: &Arc<Self>, uid: i32, duration: i64) -> BatteryStatsResult<()> {
        self.permission_enforcer.enforce_permission(
            "android.permission.UPDATE_DEVICE_STATS", binder::ThreadState::get_calling_pid(),
            binder::ThreadState::get_calling_uid() as i32)?;
        let _service = self.service_lock.lock();
        let event = ServiceEvent::VibratorOn { owner: self.clone(), uid, duration,
            elapsed_ms: elapsed_realtime_millis() as i64, uptime_ms: uptime_millis() as i64 };
        let handler = lock(&self.service_events).as_ref().cloned()
            .ok_or("BatteryStats service Handler is not published")?;
        match handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
    fn note_vibrator_off(self: &Arc<Self>, uid: i32) -> BatteryStatsResult<()> {
        self.permission_enforcer.enforce_permission(
            "android.permission.UPDATE_DEVICE_STATS", binder::ThreadState::get_calling_pid(),
            binder::ThreadState::get_calling_uid() as i32)?;
        let _service = self.service_lock.lock();
        let event = ServiceEvent::VibratorOff { owner: self.clone(), uid,
            elapsed_ms: elapsed_realtime_millis() as i64, uptime_ms: uptime_millis() as i64 };
        let handler = lock(&self.service_events).as_ref().cloned()
            .ok_or("BatteryStats service Handler is not published")?;
        match handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
    fn note_interactive(self: &Arc<Self>, interactive: bool) -> BatteryStatsResult<()> {
        self.permission_enforcer.enforce_permission(
            "android.permission.UPDATE_DEVICE_STATS", binder::ThreadState::get_calling_pid(),
            binder::ThreadState::get_calling_uid() as i32)?;
        let _service = self.service_lock.lock();
        let event = ServiceEvent::Interactive {
            owner: self.clone(), interactive, elapsed_ms: elapsed_realtime_millis() as i64,
        };
        let handler = lock(&self.service_events).as_ref().cloned()
            .ok_or("BatteryStats service Handler is not published")?;
        match handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.into()),
        }
    }
    fn record_device_idle(&self, event: DeviceIdleEvent) -> BatteryStatsResult<()> {
        lock(&self.state).record_device_idle(event)
    }

    fn schedule_write_to_disk(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        // BatteryStatsService.scheduleWriteToDisk is called while AppProfiler still holds the
        // Impl monitor. Its separate mLock protects posting to the existing service Handler.
        let _service = self.service_lock.lock();
        let handler = lock(&self.service_events).as_ref().cloned()
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::BrokenPipe, "BatteryStats service Handler is not published")))?;
        match handler.send(
            ServiceEvent::ScheduleWrite { owner: Arc::clone(self) },
            MessageOptions::default(),
        ) {
            // Java Handler.post(false) is ignored after the Looper quits.
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn post_corrupt_reset(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        // resetAllStatsLocked first persists the empty state, then schedules external sync,
        // then posts MyHandler.MSG_REPORT_RESET_STATS on BackgroundThread. The enclosing
        // caller still holds the Impl monitor while both messages are enqueued.
        post_reset_external_stats(self)?;
        let (Some(handler), Some(callback)) = (&self.impl_events, &self.reset_callback) else {
            return Ok(());
        };
        match handler.send(ImplEvent::ReportResetStats(Arc::clone(callback)),
            MessageOptions { what: 4, ..MessageOptions::default() }) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) => Err(error),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
}

extern "C" { fn native_battery_stats_screen_brightness(brightness: i32); }

impl Drop for Inner {
    fn drop(&mut self) {
        self.cpu_wakeup_stats.take();
        self.system_services_ready
            .get_mut()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        self.service_events
            .get_mut()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        // The single ScheduledExecutor owns its existing worker and queued task references.
        // shutdownNow does not join the releasing worker or dispatch Future errors as uncaught.
        let _ = self.external_stats.shutdown();
        if let Some(service) = self
            .threads
            .get_mut()
            .unwrap_or_else(|p| p.into_inner())
            .take()
        {
            let _ = service.quit(true);
            let _ = service.join();
        }
    }
}

pub struct NativeBatteryStatsDeviceIdleOwner {
    inner: Arc<Inner>,
    binder: binder::SpIBinder,
}

impl NativeBatteryStatsDeviceIdleOwner {
    /// Looks up the original BatteryStatsInternal owner at the caller's lifecycle boundary.
    #[cfg(native_services_image)]
    pub(crate) fn local_service() -> Option<Arc<Self>> {
        native_framework::native_local_services::get_typed_service(INTERNAL_SERVICE)
            .map(|owner| owner.downcast().expect("BatteryStatsInternal registration"))
    }

    /// BatteryStatsService.noteAlarmStart's local service entry, including its original Context
    /// permission check, WorkSource copy and ordered service Handler post.
    pub fn note_alarm_start(&self, name: Option<&str>,
        work_source: Option<&native_framework::native_power_manager_interface::WorkSource>, uid: i32)
        -> BatteryStatsResult<()> {
        self.inner.note_alarm(0x000d | EVENT_FLAG_START, name, work_source, uid, "noteAlarmStart")
    }

    /// Same owner and queue as start; repeated/unknown finishes are handled by Impl's tracker.
    pub fn note_alarm_finish(&self, name: Option<&str>,
        work_source: Option<&native_framework::native_power_manager_interface::WorkSource>, uid: i32)
        -> BatteryStatsResult<()> {
        self.inner.note_alarm(0x000d | EVENT_FLAG_FINISH, name, work_source, uid, "noteAlarmFinish")
    }

    /// Original BatteryStatsService.noteWakupAlarm: permission, full WorkSource copy, then
    /// the existing service Handler and the same BatteryStatsImpl/Uid.Pkg authority.
    pub fn note_wakeup_alarm(&self, package: Option<&str>, uid: i32,
        work_source: Option<&native_framework::native_power_manager_interface::WorkSource>,
        tag: Option<&str>) -> BatteryStatsResult<()> {
        self.inner.note_wakeup_alarm(package, uid, work_source, tag)
    }

    /// A history-less compatibility construction is forbidden. The final host must use the
    /// production constructor with the original owner inputs below.
    pub fn start() -> Result<Arc<Self>, BatteryStatsConstructionError> {
        Err("BatteryStats requires Context, Handler, History and live user inputs".into())
    }

    pub fn start_with_dependencies(
        dependencies: BatteryStatsDependencies,
    ) -> Result<Arc<Self>, BatteryStatsConstructionError> {
        Self::start_with_dependencies_and_handler(dependencies, None, None)
    }

    pub fn start_production(
        dependencies: BatteryStatsProductionDependencies,
    ) -> Result<Arc<Self>, BatteryStatsConstructionError> {
        let low_ram = native_framework::native_activity_manager_framework_client::is_low_ram_device_static()?;
        let (max_history_files, max_history_buffer_size) = if low_ram {
            (
                DEFAULT_MAX_HISTORY_FILES_LOW_RAM,
                DEFAULT_MAX_HISTORY_BUFFER_SIZE_LOW_RAM,
            )
        } else {
            (DEFAULT_MAX_HISTORY_FILES, DEFAULT_MAX_HISTORY_BUFFER_SIZE)
        };
        let handler = dependencies.background_handler;
        let reset_callback = dependencies.reset_callback;
        Self::start_with_dependencies_and_handler(
            BatteryStatsDependencies {
                system_dir: dependencies.system_dir,
                clock: Arc::new(ProductionClock),
                diagnostics: Arc::new(ProductionDiagnostics),
                tracer: Some(Arc::new(ProductionTrace::new())),
                application_context: dependencies.application_context,
                user_info: dependencies.user_info,
                max_history_files,
                max_history_buffer_size,
                battery_level_collection_delay_millis:
                    DEFAULT_BATTERY_LEVEL_COLLECTION_DELAY_MILLIS,
                low_ram,
            },
            Some(handler),
            Some(reset_callback),
        )
    }

    fn start_with_dependencies_and_handler(
        dependencies: BatteryStatsDependencies,
        background_handler: Option<Handler>,
        reset_callback: Option<Arc<dyn BatteryStatsResetCallback>>,
    ) -> Result<Arc<Self>, BatteryStatsConstructionError> {
        // BatteryStatsService constructs and starts its HandlerThread, then creates mHandler
        // before PowerProfile. Keep the same Handler identity for its later event dispatch.
        let (service_thread, service_handler) = start_service_thread()?;
        let power_profile = Arc::new(PowerProfileCpuProjection::read_at_constructor(
            &dependencies.application_context,
        )?);
        let cpu_sync = CpuSyncScheduler::new();
        let platform_idle = Arc::new(PlatformIdleState::new());
        let cpu_stats = CpuStatsCollector::new(Arc::clone(&dependencies.clock))?;
        let mut state =
            BatteryStatsState::new(&dependencies, cpu_sync.clone(), platform_idle.clone())?;
        // Original BatteryExternalStatsWorker constructor precedes setPowerProfileLocked;
        // both service and Impl retain the one PowerProfile instance.
        let external_stats = ExternalStatsWorker::new();
        state.set_power_profile_locked(Arc::clone(&power_profile))?;
        state.configure_daily_writer(background_handler.as_ref());
        let write_callback = CallbackToken::new();
        state.configure_async_write(background_handler.as_ref(), write_callback);
        let background_write_events = background_handler.as_ref().map(|handler| {
            let dispatcher: Arc<dyn TypedEventDispatcher<BackgroundWriteTask>> =
                Arc::new(BackgroundWriteDispatcher);
            handler.typed(dispatcher)
        });
        let impl_events = background_handler.as_ref().map(|handler| {
            // BatteryStatsImpl constructs a distinct MyHandler on the supplied AMS
            // BackgroundThread Looper, rather than posting MSG4 on its service HandlerThread.
            let dispatcher: Arc<dyn TypedEventDispatcher<ImplEvent>> = Arc::new(ImplDispatcher);
            handler.create_handler(true, false).typed(dispatcher)
        });
        let permission_enforcer = dependencies.application_context.permission_enforcer()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        let system_dir = dependencies.system_dir.clone();
        let inner = Arc::new(Inner {
            permission_enforcer,
            service_lock: parking_lot::ReentrantMutex::new(()),
            state: Mutex::new(state),
            power_profile,
            cpu_wakeup_stats: OnceCell::new(),
            usage_stats_store: OnceCell::new(),
            usage_stats_provider: OnceCell::new(),
            external_stats,
            application_context: dependencies.application_context,
            background_handler,
            background_write_events,
            impl_events,
            reset_callback,
            user_info: dependencies.user_info,
            cpu_stats: Mutex::new(cpu_stats),
            cpu_sync: cpu_sync.clone(),
            platform_idle,
            service_events: Mutex::new(None),
            threads: Mutex::new(None),
            system_services_ready: Mutex::new(None),
        });
        *lock(&inner.service_events) = Some(service_handler.typed(
            Arc::new(battery_state::ServiceDispatcher { owner: Arc::downgrade(&inner) })));
        cpu_sync.publish(Arc::downgrade(&inner));
        *lock(&inner.threads) = Some(service_thread);
        lock(&inner.cpu_stats).start_system_server_tracking()?;
        let handler = lock(&inner.service_events).as_ref()
            .expect("BatteryStats service Handler published").handler().clone();
        // BATTERY_USAGE_STORE_ENABLED is true in this tree. Store construction does not
        // open files or create calculators; it installs the original Impl reset listener
        // before constructing its provider, then the service constructs its own provider.
        let store = Arc::new(usage_stats_store::BatteryUsageStatsStore::new(
            inner.application_context.clone(), &system_dir, handler.clone())?);
        lock(&inner.state).set_battery_reset_listener(Arc::clone(&store));
        store.initialize_provider(Arc::clone(&inner.power_profile));
        assert!(inner.usage_stats_store.set(Arc::clone(&store)).is_ok());
        assert!(inner.usage_stats_provider.set(usage_stats_store::BatteryUsageStatsProvider::new(
            inner.application_context.clone(), Arc::clone(&inner.power_profile), Some(store),
        )).is_ok());
        let cpu_wakeup_stats = Arc::new(cpu_wakeup_stats::CpuWakeupStats::new(
            &inner.application_context, handler)?);
        assert!(inner.cpu_wakeup_stats.set(cpu_wakeup_stats).is_ok());
        // BatteryStatsService.create assigns its callback, restores the Impl under its
        // monitor, then queues the first full external-sync/write before returning to AMS.
        // The recovered v212 reader retains original UID/History objects and does not
        // manufacture an empty result for a corrupt Parcel or AtomicFile failure.
        {
            let mut state = lock(&inner.state);
            let mut cpu = lock(&inner.cpu_stats);
            match state.read_locked_v212(&mut cpu)? {
                ReadLockedOutcome::Restored => {}
                ReadLockedOutcome::CorruptSummary => {
                    state.reset_corrupt_file_during_create()?;
                    inner.post_corrupt_reset()?;
                    if !state.read_history_summary_v212()? {
                        state.reset_corrupt_file_during_create()?;
                        inner.post_corrupt_reset()?;
                    }
                    state.finish_read_locked_v212()?;
                }
                ReadLockedOutcome::CorruptHistory => {
                    state.reset_corrupt_file_during_create()?;
                    inner.post_corrupt_reset()?;
                    state.finish_read_locked_v212()?;
                }
            }
        }
        let binder = binder_service::new(inner.clone())?;
        let service = Arc::new(Self { inner, binder });
        service.inner.schedule_write_to_disk()?;
        Ok(service)
    }

    /// Original BatteryStatsService.publish LocalServices publication. The AMS composition owner
    /// calls this at the original post-construction publication point.
    pub fn publish(self: &Arc<Self>) -> Result<(), String> {
        if native_framework::native_local_services::add_typed_service(INTERNAL_SERVICE, self.clone()) != 0 {
            return Err(native_framework::native_local_services::DuplicateService.to_string());
        }
        native_framework::native_framework_service_manager::add_service("batterystats", self.binder.clone())
            .map_err(|error| error.to_string())
    }

    /// Original BatteryStatsService.systemServicesReady Settings, USB receiver, long-plug alarm
    /// and PowerStatsInternal initialization. Controller managers not used by this entry remain
    /// explicit integration boundaries.
    pub fn system_services_ready(
        &self,
        dependencies: BatteryStatsSystemServicesReadyDependencies,
    ) -> Result<(), String> {
        let mut ready = lock(&self.inner.system_services_ready);
        if ready.is_some() {
            return Err("BatteryStats systemServicesReady delivered more than once".to_owned());
        }
        let handler =
            self.inner.background_handler.as_ref().ok_or_else(|| {
                "BatteryStatsImpl requires the ActivityManager Handler".to_owned()
            })?;
        let settings = dependencies.settings.clone();
        let weak = Arc::downgrade(&self.inner);
        let uncaught_failure = dependencies.uncaught_failure;
        let observer = NativeContentObserverTransport::new(
            allocate_content_observer_id(),
            Some(Arc::new(HandlerExecutor::new(handler))),
            Arc::new(move |change: native_framework::native_content_runtime::ContentObserverChange| {
                let Some(owner) = weak.upgrade() else { return };
                for uri in &change.uris {
                    let result = if uri.encoded() == BATTERY_CHARGING_STATE_UPDATE_DELAY_URI {
                        update_battery_charging_state_delay(&owner, &settings)
                    } else {
                        update_battery_stats_constants(&owner, &settings)
                    };
                    if let Err(error) = result {
                        uncaught_failure(&error);
                    }
                }
            }),
        )
        .map_err(|error| format!("constructing BatteryStats Settings observer: {error}"))?;
        let constants_registration = dependencies.settings.register_constants_observer(
            dependencies.content_service.clone(),
            observer.clone(),
            dependencies.target_sdk,
        )?;
        let delay_registration = dependencies.settings.register_charging_delay_observer(
            dependencies.content_service,
            observer,
            dependencies.target_sdk,
        )?;
        // Constants.startObserving performs its initial read before USB/alarm setup returns.
        update_battery_stats_constants(&self.inner, &dependencies.settings)?;
        let registration = usb_state_registration();
        let (usb_receiver, _ignored_registration_sticky) =
            dependencies.activity_thread.register_receiver(
                Some(Box::new(UsbStateReceiver {
                    owner: Arc::downgrade(&self.inner),
                })),
                registration.clone(),
            ).map_err(|error| error.to_string())?;
        let usb_receiver = usb_receiver.ok_or_else(|| {
            "BatteryStats USB registration returned no receiver handle".to_owned()
        })?;
        // BatteryStatsImpl.registerUsbStateReceiver/systemServicesReady has no unregister
        // catch: a later sticky query or AlarmManager failure leaves the dispatcher retained.
        // registerUsbStateReceiver intentionally performs a second null-receiver sticky query
        // while holding BatteryStatsImpl when USB_DATA_UNKNOWN. A callback that won the race first
        // suppresses this initialization, exactly like the original synchronized block.
        {
            let mut state = lock(&self.inner.state);
            if state.usb_connection_state_unknown() {
                let (_none, sticky) = dependencies
                    .activity_thread
                    .register_receiver(None, registration).map_err(|error| error.to_string())?;
                let connected = sticky
                    .as_ref()
                    .map(|sticky| UsbStateExtras::decode(&sticky.owner_payload))
                    .transpose()?
                    .map(|extras| extras.connected)
                    .unwrap_or(false);
                state
                    .note_usb_connection_state(
                        connected,
                        elapsed_realtime_millis() as i64,
                        uptime_millis() as i64,
                    )
                    .map_err(|error| error.to_string())?;
            }
        }
        let alarm_manager = self
            .inner
            .application_context
            .alarm_manager()
            .map_err(|error| error.to_string())?;
        let alarm_listener = alarm_manager.as_ref().map(|_| OnAlarmListener::for_owner(
            &self.inner, long_plug_alarm_fired));
        *ready = Some(SystemServicesReadyState {
            _settings_observers: vec![constants_registration, delay_registration],
            alarm_manager,
            alarm_listener,
            uncaught_failure,
            usb_receiver,
        });
        drop(ready);
        if lock(&self.inner.state).battery_plugged_in() {
            // scheduleNextResetWhilePluggedInCheck posts to the existing AMS Handler before the
            // enclosing BatteryStatsService advances its external worker initialization.
            post_long_plug_alarm_action(&self.inner, true);
        }
        // BatteryStatsService order: Impl.systemServicesReady, CpuWakeupStats, then mWorker.
        self.inner.cpu_wakeup_stats.get().expect("CpuWakeupStats constructed")
            .system_services_ready(&dependencies.device_config)?;
        // Worker obtains the two nullable Context managers and PowerStats LocalService before
        // entering the Impl lock for voltage, then publishes all three under mWorkerLock.
        let worker_services = self.inner.external_stats.discover_system_services(&dependencies.context)
            .map_err(|error| error.to_string())?;
        let voltage_mv = lock(&self.inner.state).battery_voltage_mv();
        let config = self
            .inner
            .external_stats
            .system_services_ready(voltage_mv, worker_services)
            .map_err(|error| error.to_string())?;
        lock(&self.inner.state).init_energy_consumer_stats(config)?;
        self.inner
            .platform_idle
            .system_services_ready()
            .map_err(|error| error.to_string())?;
        Ok(())
    }

    /// BatteryStatsImpl.getIsOnBattery reads mOnBattery after create/readLocked returns. The
    /// AMS constructor applies its own DEBUG_POWER override before notifying OomAdjProfiler.
    pub fn is_on_battery(&self) -> bool {
        lock(&self.inner.state).is_on_battery()
    }
    /// Original foreground-time producer: mLock orders two clock samples and the one
    /// service-Handler post. The Runnable, not the posting thread, tests on-battery state.
    pub fn update_foreground_time_if_on_battery(&self, package: &str, uid: i32,
        cpu_time_diff: i64) -> Result<(), CallbackFailure> {
        let _service = self.inner.service_lock.lock();
        let elapsed_ms = elapsed_realtime_millis() as i64;
        let uptime_ms = uptime_millis() as i64;
        let event = ServiceEvent::ForegroundTime { owner: Arc::clone(&self.inner),
            package: package.to_owned(), uid, cpu_time_diff, elapsed_ms, uptime_ms };
        let handler = lock(&self.inner.service_events).as_ref().cloned()
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "BatteryStats service Handler is not published")))?;
        match handler.send(event, MessageOptions::default()) {
            // Original Handler.post(false) is ignored, unlike Executor.execute rejection.
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// Original activity usage timer producer, followed by the original void atom42
    /// write outside mLock. Neither an on-battery check nor a UID/package cache is added.
    pub fn update_battery_stats_on_activity_usage(&self, package: &str, class_name: &str,
        uid: i32, _user_id: i32, resumed: bool) -> Result<(), CallbackFailure> {
        {
            let _service = self.inner.service_lock.lock();
            let event = ServiceEvent::ActivityUsage { owner: Arc::clone(&self.inner),
                uid, resumed, elapsed_ms: elapsed_realtime_millis() as i64,
                uptime_ms: uptime_millis() as i64 };
            let handler = lock(&self.inner.service_events).as_ref().cloned()
                .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Unsupported, "BatteryStats service Handler is not published")))?;
            match handler.send(event, MessageOptions::default()) {
                Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => {}
                Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure)) => return Err(failure),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        native_framework::native_framework_stats_log_activity::activity_foreground_state_changed(
            uid, package, class_name, i32::from(resumed));
        Ok(())
    }



    /// AppProfiler calls this on every ProcessCpuTracker wake, including when its last sample
    /// was not good. Its write-time closure runs after optional CPU accounting while the one
    /// BatteryStatsImpl monitor remains held; it owns and updates AppProfiler.mLastWriteTime.
    /// The process resolver enters AMS.mPidsSelfLocked only for a valid on-battery CPU sample.
    pub fn record_cpu_stats_and_maybe_schedule_write_for_activity_manager(
        &self,
        snapshot: Option<(&[ActivityManagerCpuSample], [i32; 6])>,
        process_record: &dyn Fn(i32, i32, i32) -> Option<(u32, String)>,
        should_schedule_write: &mut dyn FnMut() -> bool,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let mut stats = lock(&self.inner.state);
        if let Some((samples, system_times)) = snapshot {
            stats.record_activity_manager_cpu_stats(samples, system_times, process_record)?;
        }
        if should_schedule_write() {
            self.inner.schedule_write_to_disk()?;
        }
        Ok(())
    }

    pub fn on_system_ready(&self) {
        lock(&self.inner.state).set_system_ready();
        self.inner.usage_stats_store.get().expect("BatteryUsageStatsStore constructed")
            .on_system_ready();
    }

    /// IBatteryStats.noteInteractive: enforce before mLock, capture time before posting;
    /// Impl mutation uses the existing BatteryStats Handler and stats lock.
    pub fn note_interactive(&self, interactive: bool) -> BatteryStatsResult<()> {
        self.inner.note_interactive(interactive)
    }

    /// BatteryService's asynchronous `IBatteryStats.setBatteryState` submission. Timestamp
    /// capture precedes service-Handler enqueue; the state transition occurs on the worker.
    pub fn set_battery_state(&self, mut update: BatteryStateUpdate) -> Result<(), String> {
        let _service = self.inner.service_lock.lock();
        update.elapsed_realtime_millis = elapsed_realtime_millis() as i64;
        update.uptime_millis = uptime_millis() as i64;
        update.current_time_millis = native_system_time::current_time_millis();
        lock(&self.inner.service_events)
            .as_ref()
            .ok_or_else(|| "BatteryStats service Handler is not published".to_owned())?
            .send(
                ServiceEvent::SetBatteryState(update),
                MessageOptions::default(),
            )
            .map_err(|error| error.to_string())
    }

    pub fn note_binder_call_stats(
        &self,
        work_source_uid: i32,
        incremental_call_count: i64,
        call_stats: Vec<BinderCallStat>,
    ) -> Result<(), String> {
        let _service = self.inner.service_lock.lock();
        let elapsed_realtime_millis = elapsed_realtime_millis() as i64;
        let uptime_millis = uptime_millis() as i64;
        lock(&self.inner.service_events)
            .as_ref()
            .ok_or_else(|| "BatteryStats service Handler is not published".to_owned())?
            .send(
                ServiceEvent::BinderCallStats {
                    work_source_uid,
                    incremental_call_count,
                    call_stats,
                    elapsed_realtime_millis,
                    uptime_millis,
                },
                MessageOptions::default(),
            )
            .map_err(|error| error.to_string())
    }

    /// BatteryStatsService.noteProcessAnr: sample both clocks under mLock, then post
    /// the original callback to this service's Handler. A rejected post is ignored by Java.
    pub fn note_process_anr(&self, name: &str, uid: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::HandlerError;
        let _service = self.inner.service_lock.lock();
        let event = ServiceEvent::ProcessAnr { owner: self.inner.clone(), name: name.to_owned(), uid,
            elapsed_ms: elapsed_realtime_millis() as i64, uptime_ms: uptime_millis() as i64 };
        let handler = lock(&self.inner.service_events).clone().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, "BatteryStats service Handler is not published")))?;
        match handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// BatteryStatsService.noteProcessCrash: the same clocks/post shape as noteProcessAnr.
    pub fn note_process_crash(&self, name: &str, uid: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::HandlerError;
        let _service = self.inner.service_lock.lock();
        let event = ServiceEvent::ProcessCrash { owner: self.inner.clone(), name: name.to_owned(), uid,
            elapsed_ms: elapsed_realtime_millis() as i64, uptime_ms: uptime_millis() as i64 };
        let handler = lock(&self.inner.service_events).clone().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, "BatteryStats service Handler is not published")))?;
        match handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// AMS ProcessList's direct BatteryStatsService call: mLock snapshots both clocks, then
    /// posts one strong-captured service callback. Handler.post(false) is ignored in Java.
    pub fn note_uid_process_state(&self, uid: i32, process_state: i32) -> Result<(), String> {
        let _service = self.inner.service_lock.lock();
        let event = ServiceEvent::UidProcessState {
            owner: Arc::clone(&self.inner),
            uid,
            process_state,
            elapsed_ms: elapsed_realtime_millis() as i64,
            uptime_ms: uptime_millis() as i64,
        };
        let handler = lock(&self.inner.service_events)
            .as_ref()
            .cloned()
            .ok_or_else(|| "BatteryStats service Handler is not published".to_owned())?;
        match handler.send(event, MessageOptions::default()) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Original Service launch statistic, posted to this BatteryStatsService's own Handler.
    pub fn note_service_start_launch(&self, uid: i32, package: &str, service: &str)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.note_service_activity(uid, package, service,
            crate::native_battery_stats_device_idle::uid_collections::ServiceActivity::Launched(true))
    }

    /// Original Service launch stop statistic; STOP still creates an absent Serv row.
    pub fn note_service_stop_launch(&self, uid: i32, package: &str, service: &str)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.note_service_activity(uid, package, service,
            crate::native_battery_stats_device_idle::uid_collections::ServiceActivity::Launched(false))
    }

    /// Original started-Service running statistic on the same Uid.Pkg.Serv.
    pub fn note_service_start_running(&self, uid: i32, package: &str, service: &str)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.note_service_activity(uid, package, service,
            crate::native_battery_stats_device_idle::uid_collections::ServiceActivity::Running(true))
    }

    /// Original started-Service running stop statistic.
    pub fn note_service_stop_running(&self, uid: i32, package: &str, service: &str)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.note_service_activity(uid, package, service,
            crate::native_battery_stats_device_idle::uid_collections::ServiceActivity::Running(false))
    }

    fn note_service_activity(&self, uid: i32, package: &str, service: &str,
        activity: crate::native_battery_stats_device_idle::uid_collections::ServiceActivity)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::HandlerError;
        let _service = self.inner.service_lock.lock();
        let elapsed_ms = elapsed_realtime_millis() as i64;
        let uptime_ms = uptime_millis() as i64;
        let event = ServiceEvent::ServiceActivity {
            owner: Arc::clone(&self.inner), uid, package: package.to_owned(),
            service: service.to_owned(), activity, elapsed_ms, uptime_ms,
        };
        let handler = lock(&self.inner.service_events).as_ref().cloned()
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, "BatteryStats service Handler is not published")))?;
        match handler.send(event, MessageOptions::default()) {
            // Java ignores Handler.post(false), releasing its strong captures normally.
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub fn note_binder_thread_native_ids(&self, native_tids: &[i32]) -> Result<(), CallbackFailure> {
        let _service = self.inner.service_lock.lock();
        lock(&self.inner.cpu_stats).set_binder_thread_native_ids(native_tids)
    }

    /// BatteryStatsInternal.noteWakingAlarmBatch: copy the caller's array before posting.
    /// The original Handler.post(false) result is ignored when its Looper has quit.
    pub fn note_waking_alarm_batch(&self, elapsed_millis: i64, uids: &[i32]) -> Result<(), String> {
        let handler = lock(&self.inner.service_events).as_ref().cloned()
            .ok_or_else(|| "BatteryStats service Handler is not published".to_owned())?;
        match handler.send(ServiceEvent::WakingAlarmBatch {
            elapsed_millis, uids: uids.to_vec(),
        }, MessageOptions::default()) {
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }

    pub fn add_isolated_uid(&self, isolated_uid: i32, app_uid: i32) -> Result<(), String> {
        let _service = self.inner.service_lock.lock();
        // BatteryStatsService samples both clocks under mLock before posting to mHandler.
        let elapsed_ms = elapsed_realtime_millis() as i64;
        let uptime_ms = uptime_millis() as i64;
        self.send_service_event(ServiceEvent::AddIsolatedUid {
            isolated_uid,
            app_uid,
            elapsed_ms,
            uptime_ms,
        })
    }

    pub fn remove_isolated_uid(&self, isolated_uid: i32, app_uid: i32) -> Result<(), String> {
        let _service = self.inner.service_lock.lock();
        self.send_service_event(ServiceEvent::RemoveIsolatedUid {
            isolated_uid,
            app_uid,
        })
    }

    pub fn increment_isolated_uid_ref_count(&self, isolated_uid: i32) -> Result<(), String> {
        self.send_service_event(ServiceEvent::IncrementIsolatedUidRefCount(isolated_uid))
    }

    fn send_service_event(&self, event: ServiceEvent) -> Result<(), String> {
        lock(&self.inner.service_events)
            .as_ref()
            .ok_or_else(|| "BatteryStats service Handler is not published".to_owned())?
            .send(event, MessageOptions::default())
            .map_err(|error| error.to_string())
    }

    pub fn note_temp_allowlist_start(
        &self,
        reason: Option<&str>,
        uid: i32,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.note(EVENT_TEMP_WHITELIST_START, reason, uid)
    }

    pub fn note_temp_allowlist_finish(
        &self,
        reason: Option<&str>,
        uid: i32,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.note(EVENT_TEMP_WHITELIST_FINISH, reason, uid)
    }

    /// BatteryStatsService.noteEvent, including its permission, null-name, mLock and Handler
    /// ordering. AMS calls this same owner for user-start history events during systemReady.
    pub fn note_event(
        &self,
        code: i32,
        name: Option<&str>,
        uid: i32,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.note(code, name, uid)
    }

    fn note(
        &self,
        code: i32,
        reason: Option<&str>,
        uid: i32,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        self.inner.note_event(code, reason, uid)
    }
}

impl Inner {
    fn note_event(self: &Arc<Self>, code: i32, reason: Option<&str>, uid: i32)
        -> BatteryStatsResult<()> {
        let pid = binder::ThreadState::get_calling_pid();
        let caller_uid = binder::ThreadState::get_calling_uid() as i32;
        self.permission_enforcer.enforce_permission(
            "android.permission.UPDATE_DEVICE_STATS", pid, caller_uid)?;
        let Some(name) = reason else {
            native_framework::native_log_wtf::wtf_stack(
                native_framework::native_log_wtf::SYSTEM,
                "BatteryStatsService",
                &format!("noteEvent called with null name. code = {code}"),
            );
            return Ok(());
        };
        // Permission enforcement and the null-name WTF precede mLock in noteEvent.
        let _service = self.service_lock.lock();
        let elapsed_realtime_millis = elapsed_realtime_millis() as i64;
        let uptime_millis = uptime_millis() as i64;
        let handler = lock(&self.service_events)
            .as_ref()
            .cloned()
            .ok_or_else(|| "BatteryStats service Handler is not published".to_owned())?;
        match handler.send(
            ServiceEvent::DeviceIdle {
                owner: Arc::clone(self),
                event: DeviceIdleEvent {
                    code,
                    name: name.to_owned(),
                    uid,
                    elapsed_realtime_millis,
                    uptime_millis,
                },
            },
            MessageOptions::default(),
        ) {
            // BatteryStatsService ignores Handler.post's false return after queue shutdown.
            Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure)) => Err(Box::new(failure)),
            Err(error) => Err(error.into()),
        }
    }
}

fn update_battery_stats_constants(
    owner: &Arc<Inner>,
    settings: &NativeBatteryStatsGlobalSettingsClient,
) -> Result<(), String> {
    let raw = settings.constants()?;
    let charging_delay = settings.charging_state_update_delay()?;
    let (malformed, unexpected_modem_model, track_active_cluster, throttle_millis) =
        lock(&owner.state).update_constants(raw.as_deref(), charging_delay);
    if malformed {
        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG, "Bad batterystats settings");
    }
    if let Some(model) = unexpected_modem_model {
        native_framework::native_log_output::warning(
            native_framework::native_log_output::SYSTEM,
            TAG,
            &format!("Unexpected per uid modem model name ({model})"),
        );
    }
    lock(&owner.cpu_stats).set_constants(track_active_cluster, throttle_millis);
    Ok(())
}

fn update_battery_charging_state_delay(
    owner: &Arc<Inner>,
    settings: &NativeBatteryStatsGlobalSettingsClient,
) -> Result<(), String> {
    let charging_delay = settings.charging_state_update_delay()?;
    lock(&owner.state).update_charging_state_delay(charging_delay);
    Ok(())
}

fn long_plug_alarm_fired(owner: Arc<Inner>) -> Result<(), CallbackFailure> {
    // AlarmManager already invokes this listener on the supplied AMS Handler. The original
    // listener itself posts a second Runnable to that same Handler and returns before reset.
    let handler = owner.background_handler.as_ref().ok_or_else(|| CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Other,
            "BatteryStats long-plug Handler released before alarm")))?;
    match HandlerExecutor::new(handler).execute_fallible(move || {
        let reset = lock(&owner.state).maybe_reset_while_plugged_in()
            .map_err(CallbackFailure::from_boxed)?;
        if reset { post_reset_external_stats(&owner)?; }
        post_long_plug_alarm_action(&owner, true);
        Ok(())
    }) {
        Ok(()) | Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => (),
        Err(native_framework::native_handler_runtime::HandlerError::CallbackFailed(error)) => return Err(error),
        Err(error) => return Err(CallbackFailure::new(error)),
    }
    Ok(())
}

fn post_reset_external_stats(owner: &Arc<Inner>) -> Result<(), CallbackFailure> {
    // Original reset schedules the SAME merged mSyncTask with the RESET bit.
    // The ignored Future still records Error/Exception completion in its Runtime owner.
    owner.external_stats.schedule_sync(owner, "reset", 0x7f | 0x80, None).map(|_| ())
}

pub(in crate::native_battery_stats_device_idle) fn post_long_plug_alarm_action(owner: &Arc<Inner>, plugged_in: bool) {
    let Some(handler) = owner.background_handler.as_ref() else { return };
    let owner = Arc::clone(owner);
    if let Err(error) = HandlerExecutor::new(handler).execute(move || {
        if let Err(error) = apply_long_plug_alarm_action(&owner, plugged_in) {
            let failure = lock(&owner.system_services_ready)
                .as_ref()
                .map(|ready| ready.uncaught_failure);
            if let Some(failure) = failure {
                failure(&error);
            }
        }
    }) {
        native_framework::native_log_output::warning(
            native_framework::native_log_output::SYSTEM,
            TAG,
            &format!("BatteryStats Handler rejected long-plug alarm action: {error}"),
        );
    }
}

fn apply_long_plug_alarm_action(owner: &Arc<Inner>, plugged_in: bool) -> Result<(), String> {
    let (manager, listener) = {
        let ready = lock(&owner.system_services_ready);
        let Some(ready) = ready.as_ref() else { return Ok(()) };
        let (Some(manager), Some(listener)) =
            (ready.alarm_manager.clone(), ready.alarm_listener.clone())
        else {
            return Ok(());
        };
        (manager, listener)
    };
    if !plugged_in {
        return manager.cancel_listener(&listener).map_err(|error| error.to_string());
    }
    let hours = lock(&owner.state).reset_while_plugged_in_hours();
    let timeout = native_system_time::current_time_millis()
        .wrapping_add(i64::from(hours).wrapping_mul(HOUR_MILLIS));
    let mut calendar = native_calendar::get_instance_owned()
        .map_err(|error| format!("BatteryStats Calendar.getInstance failed: {error}"))?;
    calendar.set_time_in_millis(timeout);
    calendar.set_clock_fields([2, 0, 0, 0]);
    let mut next = calendar.time_in_millis();
    if next < timeout {
        next = next.wrapping_add(DAY_MILLIS);
    }
    let handler = owner.background_handler.as_ref().ok_or_else(||
        "BatteryStats long-plug Handler released before setWindow".to_owned())?;
    manager
        .set_listener(1, next, LONG_PLUG_ALARM_WINDOW_MILLIS, 0,
            Some(TAG), &listener, Some(handler), None)
        .map_err(|error| error.to_string())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
