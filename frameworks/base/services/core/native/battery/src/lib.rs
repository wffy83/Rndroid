// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryService's Health callback and ACTION_BATTERY_CHANGED production path.

#![allow(missing_docs)]

use crate::native_activity_manager_runtime::background_start::BackgroundStartPrivileges;
use crate::native_activity_manager_runtime::broadcast::{
    BroadcastOptions, BroadcastPayload, BroadcastQueueAuthority, BroadcastRequest, BroadcastResult,
    FLAG_RECEIVER_INCLUDE_BACKGROUND, FLAG_RECEIVER_REGISTERED_ONLY,
    FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT, FLAG_RECEIVER_REPLACE_PENDING, USER_ALL,
};
use native_framework::native_battery_broadcast_payload::{
    encode_battery_level_events, BatteryChangedExtras, BatteryLevelEvent, BatterySequencePayload,
};
use crate::native_battery_stats_device_idle::{BatteryStateUpdate, NativeBatteryStatsDeviceIdleOwner};
use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentObserverRegistration, ContentObserverServiceEndpoint,
    NativeContentObserverTransport,
};
use native_framework::native_content_settings_client::NativeBatteryGlobalSettingsClient;
use native_framework::native_handler_runtime::{
    Handler, HandlerError, HandlerExecutor, HandlerThread, MessageOptions, TypedEventDispatcher,
    TypedHandler, THREAD_PRIORITY_DEFAULT,
};
use native_framework::native_intent::Intent;
use crate::native_system_service::SystemService;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

mod battery_binder;
mod properties_registrar;

mod resource_ids {
    include!(concat!(env!("OUT_DIR"), "/battery_resource_ids.rs"));
}

pub const ACTION_BATTERY_CHANGED: &str = "android.intent.action.BATTERY_CHANGED";
const ACTION_BATTERY_LEVEL_CHANGED: &str = "android.intent.action.BATTERY_LEVEL_CHANGED";
const ACTION_BATTERY_LOW: &str = "android.intent.action.BATTERY_LOW";
const ACTION_BATTERY_OKAY: &str = "android.intent.action.BATTERY_OKAY";
const ACTION_POWER_CONNECTED: &str = "android.intent.action.ACTION_POWER_CONNECTED";
const ACTION_POWER_DISCONNECTED: &str = "android.intent.action.ACTION_POWER_DISCONNECTED";
const BATTERY_STATS_PERMISSION: &str = "android.permission.BATTERY_STATS";
const BATTERY_STATUS_UNKNOWN: i32 = 1;
const BATTERY_STATUS_CHARGING: i32 = 2;
const BATTERY_STATUS_DISCHARGING: i32 = 3;
const BATTERY_STATUS_NOT_CHARGING: i32 = 4;
const BATTERY_STATUS_FULL: i32 = 5;
const BATTERY_CAPACITY_LEVEL_UNSUPPORTED: i32 = -1;
const BATTERY_CAPACITY_LEVEL_CRITICAL: i32 = 1;
const HEALTH_BACKEND_AIDL: i32 = 1;
const HEALTH_BACKEND_HIDL: i32 = 2;
const HEALTH_STATUS_OK: i32 = 0;
const HEALTH_STATUS_REMOTE_EXCEPTION: i32 = 1;
const HEALTH_STATUS_REJECTED: i32 = 2;
const BATTERY_SCALE: i32 = 100;
const MAX_BATTERY_LEVEL_EVENTS: usize = 100;
const BATTERY_LEVEL_CHANGE_THROTTLE_MILLIS: u64 = 60_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BatteryShutdownReason {
    LowBattery,
    Thermal,
}

/// The existing Context/AMS startActivityAsUser boundary for ShutdownActivity. Implementations
/// carry confirm=false and the exact PowerManager shutdown reason; they do not decide policy.
pub trait BatteryShutdownActivityClient: Send + Sync {
    fn request_shutdown(
        &self,
        reason: BatteryShutdownReason,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>>;
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct BatteryServiceConfig {
    pub critical_battery_level: i32,
    pub low_battery_warning_level: i32,
    pub low_battery_close_warning_bump: i32,
    pub shutdown_battery_temperature: i32,
    pub battery_icon_charging: i32,
    pub battery_icon_discharging: i32,
    pub battery_icon_unknown: i32,
}

pub struct BatteryServiceDependencies {
    pub main_handler: Handler,
    pub broadcasts: BroadcastQueueAuthority,
    pub battery_stats: Arc<NativeBatteryStatsDeviceIdleOwner>,
    pub shutdown_activity: Arc<dyn BatteryShutdownActivityClient>,
    pub config: BatteryServiceConfig,
}

/// Production inputs whose authority belongs outside BatteryService.
///
/// BatteryService itself resolves its framework resource policy and creates the original async
/// main-thread Handler. The caller only supplies the existing AMS broadcast authority, the one
/// BatteryStatsService instance, and the real ShutdownActivity client.
pub struct BatteryServiceProductionDependencies {
    pub broadcasts: BroadcastQueueAuthority,
    pub battery_stats: Arc<NativeBatteryStatsDeviceIdleOwner>,
    pub shutdown_activity: Arc<dyn BatteryShutdownActivityClient>,
}

/// Live phase-550 inputs retained by their original Settings, Content and Battery owners.
pub struct BatteryServiceActivityManagerReadyDependencies {
    pub settings: NativeBatteryGlobalSettingsClient,
    pub content_service: Arc<dyn ContentObserverServiceEndpoint>,
    pub target_sdk: i32,
    pub uncaught_failure: fn(&str) -> !,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct HealthInfo {
    charger_ac_online: bool,
    charger_usb_online: bool,
    charger_wireless_online: bool,
    charger_dock_online: bool,
    max_charging_current_microamps: i32,
    max_charging_voltage_microvolts: i32,
    battery_status: i32,
    battery_health: i32,
    battery_present: bool,
    battery_level: i32,
    battery_voltage_millivolts: i32,
    battery_temperature_tenths_celsius: i32,
    battery_current_microamps: i32,
    battery_cycle_count: i32,
    battery_full_charge_uah: i32,
    battery_charge_counter_uah: i32,
    battery_charge_time_to_full_seconds: i64,
    battery_capacity_level: i32,
    charging_state: i32,
    battery_technology: String,
}

#[repr(C)]
struct NativeHealthInfo {
    charger_ac_online: bool,
    charger_usb_online: bool,
    charger_wireless_online: bool,
    charger_dock_online: bool,
    max_charging_current_microamps: i32,
    max_charging_voltage_microvolts: i32,
    battery_status: i32,
    battery_health: i32,
    battery_present: bool,
    battery_level: i32,
    battery_voltage_millivolts: i32,
    battery_temperature_tenths_celsius: i32,
    battery_current_microamps: i32,
    battery_cycle_count: i32,
    battery_full_charge_uah: i32,
    battery_charge_counter_uah: i32,
    battery_charge_time_to_full_seconds: i64,
    battery_capacity_level: i32,
    charging_state: i32,
    battery_technology: *const u8,
    battery_technology_size: usize,
}

#[repr(C)]
struct HealthCallbacks {
    context: *mut c_void,
    health_info_changed: Option<unsafe extern "C" fn(*mut c_void, *const NativeHealthInfo)>,
    schedule_registration: Option<unsafe extern "C" fn(*mut c_void, *mut c_void)>,
    release_context: Option<unsafe extern "C" fn(*mut c_void)>,
}

extern "C" {
    fn native_battery_health_context_create(callbacks: HealthCallbacks) -> *mut c_void;
    fn native_battery_health_context_release(context: *mut c_void);
    fn native_battery_health_callback_create(context: *mut c_void) -> *mut c_void;
    fn native_battery_health_callback_release(callback: *mut c_void);
    fn native_battery_health_wait_for_service(backend: *mut i32) -> *mut c_void;
    fn native_battery_health_service_release(service: *mut c_void);
    fn native_battery_health_service_same(left: *mut c_void, right: *mut c_void) -> bool;
    fn native_battery_health_register(service: *mut c_void, callback: *mut c_void) -> i32;
    fn native_battery_health_unregister(service: *mut c_void, callback: *mut c_void) -> i32;
    fn native_battery_health_update(service: *mut c_void) -> i32;
    fn native_battery_health_notifications_register(
        context: *mut c_void,
        backend: i32,
    ) -> *mut c_void;
    fn native_battery_health_notifications_release(notification: *mut c_void);
    fn native_battery_log_level(level: i32, voltage: i32, temperature: i32);
    fn native_battery_log_status(
        status: i32,
        health: i32,
        present: bool,
        plug_type: i32,
        technology: *const u8,
        technology_size: usize,
    );
    fn native_battery_log_discharge(duration: i64, start_level: i32, end_level: i32);
    fn native_battery_log_charge_start(plug_type: i32, level: i32);
    fn native_battery_log_charge_end(
        plug_type: i32,
        duration: i64,
        start_level: i32,
        end_level: i32,
    );
}

struct HealthContext(NonNull<c_void>);
unsafe impl Send for HealthContext {}
unsafe impl Sync for HealthContext {}
impl Drop for HealthContext {
    fn drop(&mut self) {
        unsafe { native_battery_health_context_release(self.0.as_ptr()) }
    }
}

struct HealthCallbackHandle(NonNull<c_void>);
unsafe impl Send for HealthCallbackHandle {}
unsafe impl Sync for HealthCallbackHandle {}
impl Drop for HealthCallbackHandle {
    fn drop(&mut self) {
        unsafe { native_battery_health_callback_release(self.0.as_ptr()) }
    }
}

struct HealthService(NonNull<c_void>);
unsafe impl Send for HealthService {}
impl Drop for HealthService {
    fn drop(&mut self) {
        unsafe { native_battery_health_service_release(self.0.as_ptr()) }
    }
}

struct HealthNotification(NonNull<c_void>);
unsafe impl Send for HealthNotification {}
impl Drop for HealthNotification {
    fn drop(&mut self) {
        unsafe { native_battery_health_notifications_release(self.0.as_ptr()) }
    }
}

struct HealthHal {
    context: HealthContext,
    callback: HealthCallbackHandle,
    current: Option<HealthService>,
    notification: Option<HealthNotification>,
}

#[derive(Debug)]
struct HealthHalError {
    operation: &'static str,
    status: i32,
}

impl std::fmt::Display for HealthHalError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "Health HAL {} failed: exception {}",
            self.operation, self.status
        )
    }
}

impl std::error::Error for HealthHalError {}

impl HealthHal {
    fn apply_replacement(&mut self, replacement: HealthService) -> Result<(), HealthHalError> {
        if self.current.as_ref().map_or(false, |current| unsafe {
            native_battery_health_service_same(current.0.as_ptr(), replacement.0.as_ptr())
        }) {
            return Ok(());
        }
        let previous = self.current.replace(replacement);
        if let Some(previous) = previous {
            let status = unsafe {
                native_battery_health_unregister(previous.0.as_ptr(), self.callback.0.as_ptr())
            };
            // Both AIDL and HIDL deliberately ignore every unregister failure because the old
            // service commonly died before its replacement notification. The newly published
            // service must still receive callback registration and the explicit update below.
            if status != HEALTH_STATUS_OK {
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::SYSTEM,
                    "BatteryService",
                    &format!("health: cannot unregister previous callback: exception {status}"),
                );
            }
        }
        let current = self.current.as_ref().expect("Health replacement published");
        let status =
            unsafe { native_battery_health_register(current.0.as_ptr(), self.callback.0.as_ptr()) };
        match status {
            HEALTH_STATUS_OK => {}
            HEALTH_STATUS_REMOTE_EXCEPTION | HEALTH_STATUS_REJECTED => return Ok(()),
            _ => {
                return Err(HealthHalError {
                    operation: "callback registration",
                    status,
                })
            }
        }
        let status = unsafe { native_battery_health_update(current.0.as_ptr()) };
        if status != HEALTH_STATUS_OK && status != HEALTH_STATUS_REMOTE_EXCEPTION {
            return Err(HealthHalError {
                operation: "initial update",
                status,
            });
        }
        Ok(())
    }
}

impl Drop for HealthHal {
    fn drop(&mut self) {
        // Deleting the notification registration waits for in-flight callbacks. Only then may the
        // Rust callback context and current service be released.
        self.notification.take();
        if let Some(current) = self.current.take() {
            let status = unsafe {
                native_battery_health_unregister(current.0.as_ptr(), self.callback.0.as_ptr())
            };
            if status != 0 {
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::SYSTEM,
                    "BatteryService",
                    &format!("Health callback release failed: exception {status}"),
                );
            }
        }
    }
}

// Keep the original broadcast payload by value without another fallible allocation.
#[allow(clippy::large_enum_variant)]
enum MainEvent {
    Broadcast(BatteryBroadcast),
    BatteryLevelChanged,
    Shutdown(BatteryShutdownReason),
}

struct BatteryBroadcast {
    action: &'static str,
    flags: u32,
    payload: Vec<u8>,
    options: BroadcastOptions,
    required_permissions: Vec<String>,
    sticky: bool,
}

#[derive(Default)]
struct LevelEvents {
    queue: VecDeque<BatteryLevelEvent>,
    last_sent_millis: u64,
}

struct MainDispatcher {
    broadcasts: BroadcastQueueAuthority,
    shutdown: Arc<dyn BatteryShutdownActivityClient>,
    activity_manager_ready: Arc<AtomicBool>,
    level_events: Arc<Mutex<LevelEvents>>,
}

impl TypedEventDispatcher<MainEvent> for MainDispatcher {
    fn dispatch(&self, _: MainEvent) {
        unreachable!("BatteryService uses fallible Handler dispatch")
    }

    fn try_dispatch(
        &self,
        event: MainEvent,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        match event {
            MainEvent::Shutdown(reason) => {
                if self.activity_manager_ready.load(Ordering::Acquire) {
                    self.shutdown
                        .request_shutdown(reason)
                        .map_err(native_framework::native_handler_runtime::CallbackFailure::from_boxed)?;
                }
                Ok(())
            }
            MainEvent::Broadcast(broadcast) => {
                let mut intent = Intent::with_action(broadcast.action);
                intent.flags = broadcast.flags;
                self.broadcasts
                    .send_broadcast_from_system_server(BroadcastRequest {
                        intent,
                        payload: BroadcastPayload(broadcast.payload),
                        payload_filter: None,
                        resolved_type: None,
                        required_permissions: broadcast.required_permissions,
                        excluded_permissions: Vec::new(),
                        excluded_packages: Vec::new(),
                        app_op: None,
                        options: broadcast.options,
                        result_to: None,
                        initial_result: BroadcastResult::default(),
                        ordered: false,
                        sticky: broadcast.sticky,
                        user_id: USER_ALL,
                        timeout_exempt: false,
                        share_identity: false,
                        background_start_privileges: BackgroundStartPrivileges::None,
                    })
                    .map(|_| ())
                    .map_err(native_framework::native_handler_runtime::CallbackFailure::new)
            }
            MainEvent::BatteryLevelChanged => {
                let payload = {
                    let mut state = lock(&self.level_events);
                    let events: Vec<_> = state.queue.drain(..).collect();
                    state.last_sent_millis = native_framework::native_handler_runtime::elapsed_realtime_millis();
                    encode_battery_level_events(&events)
                };
                let mut intent = Intent::with_action(ACTION_BATTERY_LEVEL_CHANGED);
                intent.flags = FLAG_RECEIVER_INCLUDE_BACKGROUND;
                self.broadcasts
                    .send_broadcast_from_system_server(BroadcastRequest {
                        intent,
                        payload: BroadcastPayload(payload),
                        payload_filter: None,
                        resolved_type: None,
                        required_permissions: vec![BATTERY_STATS_PERMISSION.to_owned()],
                        excluded_permissions: Vec::new(),
                        excluded_packages: Vec::new(),
                        app_op: None,
                        options: BroadcastOptions::default(),
                        result_to: None,
                        initial_result: BroadcastResult::default(),
                        ordered: false,
                        sticky: false,
                        user_id: USER_ALL,
                        timeout_exempt: false,
                        share_identity: false,
                        background_start_privileges: BackgroundStartPrivileges::None,
                    })
                    .map(|_| ())
                    .map_err(native_framework::native_handler_runtime::CallbackFailure::new)
            }
        }
    }
}

struct State {
    plug_type: i32,
    current: Option<HealthInfo>,
    last: Option<HealthInfo>,
    invalid_charger: i32,
    last_invalid_charger: i32,
    sequence: i32,
    battery_level_critical: bool,
    last_battery_level_critical: bool,
    battery_level_low: bool,
    sent_low_battery_broadcast: bool,
    discharge_start_time: u64,
    discharge_start_level: i32,
    charge_start_time: u64,
    charge_start_level: i32,
    last_low_battery_warning_level: i32,
}

struct Inner {
    state: Mutex<State>,
    initial: Condvar,
    main_events: TypedHandler<MainEvent>,
    registration_events: Mutex<Option<TypedHandler<HealthService>>>,
    health: Mutex<Option<HealthHal>>,
    battery_stats: Arc<NativeBatteryStatsDeviceIdleOwner>,
    shutdown_battery_temperature: i32,
    critical_battery_level: i32,
    low_battery_warning_level: Mutex<i32>,
    low_battery_close_warning_level: Mutex<i32>,
    warning_resources: WarningResourceSource,
    icons: [i32; 3],
    battery_changed_options: BroadcastOptions,
    power_options: BroadcastOptions,
    battery_options: BroadcastOptions,
    level_events: Arc<Mutex<LevelEvents>>,
}

enum WarningResourceSource {
    SharedSystem,
    Injected {
        default_warning_level: i32,
        close_warning_bump: i32,
    },
}

impl WarningResourceSource {
    fn values(&self) -> Result<(i32, i32), String> {
        match self {
            Self::SharedSystem => {
                let resources = native_framework::native_system_resources::published_assets();
                Ok((
                    resources
                        .integer(resource_ids::CONFIG_LOWBATTERYWARNINGLEVEL)
                        .map_err(|error| error.to_string())?,
                    resources
                        .integer(resource_ids::CONFIG_LOWBATTERYCLOSEWARNINGBUMP)
                        .map_err(|error| error.to_string())?,
                ))
            }
            Self::Injected {
                default_warning_level,
                close_warning_bump,
            } => Ok((*default_warning_level, *close_warning_bump)),
        }
    }
}

struct RegistrationDispatcher(Weak<Inner>);
impl TypedEventDispatcher<HealthService> for RegistrationDispatcher {
    fn dispatch(&self, _: HealthService) {
        unreachable!("Health registration uses fallible dispatch")
    }
    fn try_dispatch(
        &self,
        event: HealthService,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let Some(inner) = self.0.upgrade() else {
            return Ok(());
        };
        let mut health = lock(&inner.health);
        let Some(health) = health.as_mut() else {
            // ServiceManager notification release can leave already queued registrations. The
            // event still owns and releases its service handle during orderly shutdown.
            return Ok(());
        };
        health
            .apply_replacement(event)
            .map_err(native_framework::native_handler_runtime::CallbackFailure::new)
    }
}

impl Inner {
    fn update(&self, info: HealthInfo) {
        let mut state = lock(&self.state);
        state.current = Some(info);
        if let Err(error) = self.process_values_locked(&mut state, false) {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "BatteryService", &error);
        }
        self.initial.notify_all();
    }

    fn process_values_locked(&self, state: &mut State, force: bool) -> Result<(), String> {
        let info = state
            .current
            .clone()
            .ok_or_else(|| "BatteryService has no HealthInfo".to_owned())?;
        let current_plug_type = plug_type(&info);
        state.battery_level_critical = info.battery_status != BATTERY_STATUS_UNKNOWN
            && info.battery_level <= self.critical_battery_level;
        state.plug_type = current_plug_type;
        self.battery_stats
            .set_battery_state(BatteryStateUpdate {
                status: info.battery_status,
                health: info.battery_health,
                plug_type: current_plug_type,
                level: info.battery_level,
                temperature_tenths_celsius: info.battery_temperature_tenths_celsius,
                voltage_millivolts: info.battery_voltage_millivolts,
                charge_uah: info.battery_charge_counter_uah,
                full_charge_uah: info.battery_full_charge_uah,
                charge_time_to_full_seconds: info.battery_charge_time_to_full_seconds,
                elapsed_realtime_millis: 0,
                uptime_millis: 0,
                current_time_millis: 0,
            })
            .map_err(|error| format!("BatteryStats setBatteryState submission failed: {error}"))?;

        if should_shutdown(&info) {
            self.post_main(MainEvent::Shutdown(BatteryShutdownReason::LowBattery))?;
        }
        if info.battery_temperature_tenths_celsius > self.shutdown_battery_temperature {
            self.post_main(MainEvent::Shutdown(BatteryShutdownReason::Thermal))?;
        }

        let changed = force
            || state.last.as_ref().map_or(true, |last| {
                info.battery_status != last.battery_status
                    || info.battery_health != last.battery_health
                    || info.battery_present != last.battery_present
                    || info.battery_level != last.battery_level
                    || current_plug_type != plug_type(last)
                    || info.battery_voltage_millivolts != last.battery_voltage_millivolts
                    || info.battery_temperature_tenths_celsius
                        != last.battery_temperature_tenths_celsius
                    || info.max_charging_current_microamps != last.max_charging_current_microamps
                    || info.max_charging_voltage_microvolts != last.max_charging_voltage_microvolts
                    || info.battery_charge_counter_uah != last.battery_charge_counter_uah
                    || state.invalid_charger != state.last_invalid_charger
                    || info.battery_cycle_count != last.battery_cycle_count
                    || info.charging_state != last.charging_state
            });
        if changed {
            let now = native_framework::native_handler_runtime::elapsed_realtime_millis();
            let last_plug_type = state.last.as_ref().map_or(-1, plug_type);
            if current_plug_type != last_plug_type {
                if last_plug_type == 0 {
                    state.charge_start_level = info.battery_level;
                    state.charge_start_time = now;
                    unsafe {
                        native_battery_log_charge_start(current_plug_type, info.battery_level)
                    };
                    if state.discharge_start_time != 0
                        && state.discharge_start_level != info.battery_level
                    {
                        let discharge_duration =
                            now.saturating_sub(state.discharge_start_time) as i64;
                        unsafe {
                            native_battery_log_discharge(
                                discharge_duration,
                                state.discharge_start_level,
                                info.battery_level,
                            )
                        };
                        state.discharge_start_time = 0;
                    }
                } else if current_plug_type == 0 {
                    state.discharge_start_time = now;
                    state.discharge_start_level = info.battery_level;
                    let charge_duration = now.saturating_sub(state.charge_start_time);
                    if state.charge_start_time != 0 && charge_duration != 0 {
                        unsafe {
                            native_battery_log_charge_end(
                                last_plug_type,
                                charge_duration as i64,
                                state.charge_start_level,
                                info.battery_level,
                            )
                        };
                    }
                    state.charge_start_time = 0;
                }
            }
            if state.last.as_ref().map_or(true, |last| {
                info.battery_status != last.battery_status
                    || info.battery_health != last.battery_health
                    || info.battery_present != last.battery_present
                    || current_plug_type != plug_type(last)
            }) {
                unsafe {
                    native_battery_log_status(
                        info.battery_status,
                        info.battery_health,
                        info.battery_present,
                        current_plug_type,
                        info.battery_technology.as_ptr(),
                        info.battery_technology.len(),
                    )
                };
            }
            if state.last.as_ref().map_or(info.battery_level != 0, |last| {
                info.battery_level != last.battery_level
            }) {
                unsafe {
                    native_battery_log_level(
                        info.battery_level,
                        info.battery_voltage_millivolts,
                        info.battery_temperature_tenths_celsius,
                    )
                };
            }
            let _critical_outlier_candidate = state.battery_level_critical
                && !state.last_battery_level_critical
                && current_plug_type == 0;

            let warning_level = *lock(&self.low_battery_warning_level);
            let close_warning_level = *lock(&self.low_battery_close_warning_level);
            if !state.battery_level_low {
                if current_plug_type == 0
                    && info.battery_status != BATTERY_STATUS_UNKNOWN
                    && info.battery_level <= warning_level
                {
                    state.battery_level_low = true;
                }
            } else if current_plug_type != 0
                || info.battery_level >= close_warning_level
                || (force && info.battery_level >= warning_level)
            {
                state.battery_level_low = false;
            }

            state.sequence = state.sequence.wrapping_add(1);
            if current_plug_type != 0 && last_plug_type == 0 {
                self.post_broadcast(
                    ACTION_POWER_CONNECTED,
                    FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT,
                    BatterySequencePayload {
                        sequence: state.sequence,
                    }
                    .encode(),
                    self.power_options.clone(),
                    Vec::new(),
                    false,
                )?;
            } else if current_plug_type == 0 && last_plug_type != 0 {
                self.post_broadcast(
                    ACTION_POWER_DISCONNECTED,
                    FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT,
                    BatterySequencePayload {
                        sequence: state.sequence,
                    }
                    .encode(),
                    self.power_options.clone(),
                    Vec::new(),
                    false,
                )?;
            }
            let old_plugged = last_plug_type != 0;
            let should_send_low = current_plug_type == 0
                && info.battery_status != BATTERY_STATUS_UNKNOWN
                && info.battery_level <= warning_level
                && (old_plugged
                    || state.last.as_ref().map_or(0, |last| last.battery_level) > warning_level
                    || info.battery_level > state.last_low_battery_warning_level);
            if should_send_low {
                state.sent_low_battery_broadcast = true;
                self.post_broadcast(
                    ACTION_BATTERY_LOW,
                    FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT,
                    BatterySequencePayload {
                        sequence: state.sequence,
                    }
                    .encode(),
                    self.battery_options.clone(),
                    Vec::new(),
                    false,
                )?;
            } else if state.sent_low_battery_broadcast && info.battery_level >= close_warning_level
            {
                state.sent_low_battery_broadcast = false;
                self.post_broadcast(
                    ACTION_BATTERY_OKAY,
                    FLAG_RECEIVER_REGISTERED_ONLY_BEFORE_BOOT,
                    BatterySequencePayload {
                        sequence: state.sequence,
                    }
                    .encode(),
                    self.battery_options.clone(),
                    Vec::new(),
                    false,
                )?;
            }

            self.post_broadcast(
                ACTION_BATTERY_CHANGED,
                FLAG_RECEIVER_REGISTERED_ONLY | FLAG_RECEIVER_REPLACE_PENDING,
                BatteryChangedExtras {
                    sequence: state.sequence,
                    status: info.battery_status,
                    health: info.battery_health,
                    present: info.battery_present,
                    level: info.battery_level,
                    battery_low: state.sent_low_battery_broadcast,
                    scale: BATTERY_SCALE,
                    icon_small: battery_icon(&info, current_plug_type, self.icons),
                    plugged: current_plug_type,
                    voltage: info.battery_voltage_millivolts,
                    temperature: info.battery_temperature_tenths_celsius,
                    technology: info.battery_technology.clone(),
                    invalid_charger: state.invalid_charger,
                    max_charging_current: info.max_charging_current_microamps,
                    max_charging_voltage: info.max_charging_voltage_microvolts,
                    charge_counter: info.battery_charge_counter_uah,
                    cycle_count: info.battery_cycle_count,
                    charging_status: info.charging_state,
                }
                .encode(),
                self.battery_changed_options.clone(),
                Vec::new(),
                true,
            )?;
            if state.last.as_ref().map_or(true, |last| {
                last.battery_level != info.battery_level || plug_type(last) != current_plug_type
            }) {
                self.queue_battery_level_event(state, &info, current_plug_type, now)?;
            }

            state.last = Some(info);
            state.last_invalid_charger = state.invalid_charger;
            state.last_battery_level_critical = state.battery_level_critical;
        }
        Ok(())
    }

    fn post_broadcast(
        &self,
        action: &'static str,
        flags: u32,
        payload: Vec<u8>,
        options: BroadcastOptions,
        required_permissions: Vec<String>,
        sticky: bool,
    ) -> Result<(), String> {
        self.post_main(MainEvent::Broadcast(BatteryBroadcast {
            action,
            flags,
            payload,
            options,
            required_permissions,
            sticky,
        }))
    }

    fn queue_battery_level_event(
        &self,
        state: &State,
        info: &HealthInfo,
        plug_type: i32,
        now: u64,
    ) -> Result<(), String> {
        let mut events = lock(&self.level_events);
        let was_empty = events.queue.is_empty();
        events.queue.push_back(BatteryLevelEvent {
            sequence: state.sequence,
            status: info.battery_status,
            health: info.battery_health,
            present: info.battery_present,
            level: info.battery_level,
            battery_low: state.sent_low_battery_broadcast,
            scale: BATTERY_SCALE,
            plugged: plug_type,
            voltage: info.battery_voltage_millivolts,
            temperature: info.battery_temperature_tenths_celsius,
            charge_counter: info.battery_charge_counter_uah,
            event_timestamp: now as i64,
            cycle_count: info.battery_cycle_count,
            charging_status: info.charging_state,
        });
        if events.queue.len() > MAX_BATTERY_LEVEL_EVENTS {
            events.queue.pop_front();
        }
        if was_empty {
            let delay = if now.saturating_sub(events.last_sent_millis)
                > BATTERY_LEVEL_CHANGE_THROTTLE_MILLIS
            {
                0
            } else {
                events
                    .last_sent_millis
                    .saturating_add(BATTERY_LEVEL_CHANGE_THROTTLE_MILLIS)
                    .saturating_sub(now)
            };
            self.main_events
                .send_delayed(
                    MainEvent::BatteryLevelChanged,
                    delay,
                    MessageOptions {
                        asynchronous: true,
                        ..MessageOptions::default()
                    },
                )
                .or_else(|error| match error {
                    HandlerError::QueueClosed => Ok(()),
                    other => Err(other),
                })
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    fn post_main(&self, event: MainEvent) -> Result<(), String> {
        self.main_events
            .send(
                event,
                MessageOptions {
                    asynchronous: true,
                    ..MessageOptions::default()
                },
            )
            .or_else(|error| match error {
                HandlerError::QueueClosed => Ok(()),
                other => Err(other),
            })
            .map_err(|error| error.to_string())
    }
}

pub struct NativeBatteryService {
    inner: Arc<Inner>,
    health_thread: Mutex<Option<HandlerThread>>,
    activity_manager_ready: Arc<AtomicBool>,
    settings_observer: Mutex<Option<ContentObserverRegistration>>,
    battery_binder: Mutex<Option<binder::SpIBinder>>,
    battery_properties_registrar:
        Mutex<Option<binder::Strong<dyn properties_registrar::IBatteryPropertiesRegistrar>>>,
}

impl NativeBatteryService {
    /// Constructs the production BatteryService at its original SystemServer main-thread site.
    pub fn start_production(
        dependencies: BatteryServiceProductionDependencies,
    ) -> Result<Self, String> {
        let resources = native_framework::native_system_resources::published_assets();
        let integer = |id| resources.integer(id).map_err(|error| error.to_string());
        let config = BatteryServiceConfig {
            critical_battery_level: integer(resource_ids::CONFIG_CRITICALBATTERYWARNINGLEVEL)?,
            low_battery_warning_level: integer(resource_ids::CONFIG_LOWBATTERYWARNINGLEVEL)?,
            low_battery_close_warning_bump: integer(
                resource_ids::CONFIG_LOWBATTERYCLOSEWARNINGBUMP,
            )?,
            shutdown_battery_temperature: integer(resource_ids::CONFIG_SHUTDOWNBATTERYTEMPERATURE)?,
            battery_icon_charging: resource_ids::STAT_SYS_BATTERY_CHARGE as i32,
            battery_icon_discharging: resource_ids::STAT_SYS_BATTERY as i32,
            battery_icon_unknown: resource_ids::STAT_SYS_BATTERY_UNKNOWN as i32,
        };
        let main_handler = native_framework::native_handler_runtime::Looper::main_handler()
            .ok_or_else(|| {
                "BatteryService requires the prepared SystemServer main Looper".to_owned()
            })?
            .create_handler(true, false);
        Self::start_internal(
            BatteryServiceDependencies {
                main_handler,
                broadcasts: dependencies.broadcasts,
                battery_stats: dependencies.battery_stats,
                shutdown_activity: dependencies.shutdown_activity,
                config,
            },
            WarningResourceSource::SharedSystem,
        )
    }

    pub fn start(dependencies: BatteryServiceDependencies) -> Result<Self, String> {
        let warning_resources = WarningResourceSource::Injected {
            default_warning_level: dependencies.config.low_battery_warning_level,
            close_warning_bump: dependencies.config.low_battery_close_warning_bump,
        };
        Self::start_internal(dependencies, warning_resources)
    }

    fn start_internal(
        dependencies: BatteryServiceDependencies,
        warning_resources: WarningResourceSource,
    ) -> Result<Self, String> {
        let battery_changed_options = deferred_most_recent(None)?;
        let power_options = deferred_most_recent(Some(ACTION_POWER_CONNECTED))?;
        let battery_options = deferred_most_recent(Some(ACTION_BATTERY_OKAY))?;
        let activity_manager_ready = Arc::new(AtomicBool::new(false));
        let level_events = Arc::new(Mutex::new(LevelEvents::default()));
        let main_events = dependencies.main_handler.typed(Arc::new(MainDispatcher {
            broadcasts: dependencies.broadcasts,
            shutdown: dependencies.shutdown_activity,
            activity_manager_ready: activity_manager_ready.clone(),
            level_events: level_events.clone(),
        }));
        let inner = Arc::new(Inner {
            state: Mutex::new(State {
                plug_type: 0,
                current: None,
                last: None,
                invalid_charger: 0,
                last_invalid_charger: 0,
                sequence: 1,
                battery_level_critical: false,
                last_battery_level_critical: false,
                battery_level_low: false,
                sent_low_battery_broadcast: false,
                discharge_start_time: 0,
                discharge_start_level: 0,
                charge_start_time: 0,
                charge_start_level: 0,
                last_low_battery_warning_level: dependencies.config.low_battery_warning_level,
            }),
            initial: Condvar::new(),
            main_events,
            registration_events: Mutex::new(None),
            health: Mutex::new(None),
            battery_stats: dependencies.battery_stats,
            shutdown_battery_temperature: dependencies.config.shutdown_battery_temperature,
            critical_battery_level: dependencies.config.critical_battery_level,
            low_battery_warning_level: Mutex::new(dependencies.config.low_battery_warning_level),
            low_battery_close_warning_level: Mutex::new(
                dependencies
                    .config
                    .low_battery_warning_level
                    .wrapping_add(dependencies.config.low_battery_close_warning_bump),
            ),
            warning_resources,
            icons: [
                dependencies.config.battery_icon_charging,
                dependencies.config.battery_icon_discharging,
                dependencies.config.battery_icon_unknown,
            ],
            battery_changed_options,
            power_options,
            battery_options,
            level_events,
        });
        Ok(Self {
            inner,
            health_thread: Mutex::new(None),
            activity_manager_ready,
            settings_observer: Mutex::new(None),
            battery_binder: Mutex::new(None),
            battery_properties_registrar: Mutex::new(None),
        })
    }

    /// BatteryService.onStart's first synchronous step. Constructor work above deliberately
    /// does not register a HAL callback, start the Health thread, or wait for HealthInfo.
    fn register_health_callback(&self) -> Result<(), String> {
        let inner = &self.inner;
        let rust_context = Box::into_raw(Box::new(Arc::downgrade(inner))).cast();
        let context = NonNull::new(unsafe {
            native_battery_health_context_create(HealthCallbacks {
                context: rust_context,
                health_info_changed: Some(health_info_changed),
                schedule_registration: Some(schedule_registration),
                release_context: Some(release_context),
            })
        })
        .map(HealthContext)
        .ok_or_else(|| "Health HAL callback context creation failed".to_owned())?;
        let callback =
            NonNull::new(unsafe { native_battery_health_callback_create(context.0.as_ptr()) })
                .map(HealthCallbackHandle)
                .ok_or_else(|| "Health HAL callback creation failed".to_owned())?;
        let mut backend = 0;
        let initial = NonNull::new(unsafe { native_battery_health_wait_for_service(&mut backend) })
            .map(HealthService)
            .ok_or_else(|| "No Health HAL service declared".to_owned())?;
        let mut health = HealthHal {
            context,
            callback,
            current: None,
            notification: None,
        };
        health
            .apply_replacement(initial)
            .map_err(|error| error.to_string())?;
        let thread_name = match backend {
            HEALTH_BACKEND_AIDL => "HealthServiceBinder",
            HEALTH_BACKEND_HIDL => "HealthServiceHwbinder",
            other => return Err(format!("Unknown Health HAL backend: {other}")),
        };
        let health_thread = HandlerThread::start(thread_name, THREAD_PRIORITY_DEFAULT)
            .map_err(|error| format!("{thread_name} start failed: {error}"))?;
        let registrations = health_thread
            .create_handler(false, false)
            .typed(Arc::new(RegistrationDispatcher(Arc::downgrade(inner))));
        *lock(&inner.registration_events) = Some(registrations);
        *lock(&inner.health) = Some(health);
        let notification = {
            let state = lock(&inner.health);
            let context = &state.as_ref().expect("Health HAL state published").context;
            NonNull::new(unsafe {
                native_battery_health_notifications_register(context.0.as_ptr(), backend)
            })
            .map(HealthNotification)
        };
        let Some(notification) = notification else {
            let health = lock(&inner.health).take();
            drop(health);
            lock(&inner.registration_events).take();
            let _ = health_thread.quit(true);
            let _ = health_thread.join();
            return Err("Health HAL service notification registration failed".to_owned());
        };
        lock(&inner.health)
            .as_mut()
            .expect("Health HAL state published")
            .notification = Some(notification);
        let before = Instant::now();
        let mut state = lock(&inner.state);
        while state.current.is_none() {
            native_framework::native_log_output::info(
                native_framework::native_log_output::SYSTEM,
                "BatteryService",
                &format!(
                    "health: Waited {}ms for callbacks. Waiting another 1000ms...",
                    before.elapsed().as_millis()
                ),
            );
            state = inner
                .initial
                .wait_timeout(state, Duration::from_millis(1000))
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
        }
        drop(state);
        *lock(&self.health_thread) = Some(health_thread);
        Ok(())
    }

    fn publish_battery_manager_internal(&self) -> Result<(), String> {
        if native_framework::native_local_services::add_typed_service(
            BATTERY_MANAGER_INTERNAL_NAME, self.inner.clone()) != 0 {
            return Err(native_framework::native_local_services::DuplicateService.to_string());
        }
        Ok(())
    }

    pub fn on_activity_manager_ready(
        &self,
        dependencies: BatteryServiceActivityManagerReadyDependencies,
    ) -> Result<(), String> {
        let mut observer_slot = lock(&self.settings_observer);
        if observer_slot.is_some() {
            return Err("BatteryService phase 550 was delivered more than once".to_owned());
        }
        let weak = Arc::downgrade(&self.inner);
        let settings = dependencies.settings.clone();
        let uncaught_failure = dependencies.uncaught_failure;
        let observer = NativeContentObserverTransport::new(
            allocate_content_observer_id(),
            Some(Arc::new(HandlerExecutor::new(
                self.inner.main_events.handler(),
            ))),
            Arc::new(move |change: native_framework::native_content_runtime::ContentObserverChange| {
                let Some(inner) = weak.upgrade() else {
                    return;
                };
                // This observer overrides only onChange(boolean); ContentObserver's richer
                // collection overload delegates once per URI, including duplicate entries.
                for _uri in &change.uris {
                    if let Err(error) = update_battery_warning_level(&inner, &settings) {
                        uncaught_failure(&error);
                    }
                }
            }),
        )
        .map_err(|error| format!("constructing Battery Settings observer: {error}"))?;
        let registration = dependencies.settings.register_observer(
            dependencies.content_service,
            observer,
            dependencies.target_sdk,
        )?;
        *observer_slot = Some(registration);
        self.activity_manager_ready.store(true, Ordering::Release);
        update_battery_warning_level(&self.inner, &dependencies.settings)
    }
}

// BatteryService is registered at the original SystemServer core-service slot. Its onStart waits
// for initial HealthInfo, then publishes both Binder identities and finally LocalService, before
// CachedDeviceState and PowerManagerService consume it. The phase-550 Settings edge is attached
// by the host when that exact ContentService/Settings owner is available.
impl SystemService for NativeBatteryService {
    fn name(&self) -> &'static str {
        "com.android.server.BatteryService"
    }

    fn on_start(&self) -> Result<(), String> {
        if lock(&self.battery_binder).is_some() {
            return Err("BatteryService onStart was delivered more than once".to_owned());
        }
        self.register_health_callback()?;

        let battery = battery_binder::new_binder();
        *lock(&self.battery_binder) = Some(battery.clone());
        native_framework::native_framework_service_manager::add_service("battery", battery)
            .map_err(|error| error.to_string())?;

        let mut registrar = lock(&self.battery_properties_registrar);
        // BatteryService.java assigns mBatteryPropertiesRegistrar before publishing it. Keep
        // exactly one local Binder identity for the lifetime of this BatteryService instance.
        let binder = properties_registrar::new_binder();
        let service = properties_registrar::as_binder(&binder);
        *registrar = Some(binder);
        drop(registrar);
        native_framework::native_framework_service_manager::add_service("batteryproperties", service)
            .map_err(|error| error.to_string())?;

        self.publish_battery_manager_internal()
    }

    fn on_boot_phase(&self, _phase: i32) -> Result<(), String> {
        Ok(())
    }
}

fn update_battery_warning_level(
    inner: &Arc<Inner>,
    settings: &NativeBatteryGlobalSettingsClient,
) -> Result<(), String> {
    // BatteryService.java performs both Resources and Settings reads while holding mLock.
    let mut state = lock(&inner.state);
    let (default_warning_level, close_warning_bump) = inner.warning_resources.values()?;
    let mut new_warning_level = settings.low_power_mode_trigger_level(default_warning_level)?;
    if new_warning_level == 0 {
        new_warning_level = default_warning_level;
    }
    new_warning_level = new_warning_level.max(inner.critical_battery_level);
    let mut warning_level = lock(&inner.low_battery_warning_level);
    state.last_low_battery_warning_level = *warning_level;
    *warning_level = new_warning_level;
    *lock(&inner.low_battery_close_warning_level) =
        new_warning_level.wrapping_add(close_warning_bump);
    drop(warning_level);
    inner.process_values_locked(&mut state, true)
}

const BATTERY_MANAGER_INTERNAL_NAME: &str = "android.os.BatteryManagerInternal";

/// Reads the same BatteryService state published after the initial HealthInfo.
pub(crate) struct BatteryManagerInternal(Arc<Inner>);

impl BatteryManagerInternal {
    pub(crate) fn get() -> Option<Self> {
        native_framework::native_local_services::get_typed_service(BATTERY_MANAGER_INTERNAL_NAME)
            .map(|owner| Self(owner.downcast().expect("BatteryManagerInternal provider type")))
    }

    pub(crate) fn get_plug_type(&self) -> i32 {
        lock(&self.0.state).plug_type
    }

    pub(crate) fn is_powered(&self, mask: i32) -> bool {
        let state = lock(&self.0.state);
        let info = state.current.as_ref().expect("BatteryManagerInternal published after initial HealthInfo");
        info.battery_status == BATTERY_STATUS_UNKNOWN
            || (mask & 1 != 0 && info.charger_ac_online)
            || (mask & 2 != 0 && info.charger_usb_online)
            || (mask & 4 != 0 && info.charger_wireless_online)
            || (mask & 8 != 0 && info.charger_dock_online)
    }

    pub(crate) fn get_battery_level(&self) -> i32 {
        lock(&self.0.state).current.as_ref().expect("BatteryManagerInternal published after initial HealthInfo").battery_level
    }

    pub(crate) fn get_battery_level_low(&self) -> bool {
        lock(&self.0.state).battery_level_low
    }

    pub(crate) fn get_battery_health(&self) -> i32 {
        lock(&self.0.state).current.as_ref().expect("BatteryManagerInternal published after initial HealthInfo").battery_health
    }

    pub(crate) fn get_battery_charge_counter(&self) -> i32 {
        lock(&self.0.state).current.as_ref().expect("BatteryManagerInternal published after initial HealthInfo").battery_charge_counter_uah
    }
}

impl Drop for NativeBatteryService {
    fn drop(&mut self) {
        lock(&self.settings_observer).take();
        let health = lock(&self.inner.health).take();
        drop(health);
        lock(&self.inner.registration_events).take();
        if let Some(thread) = lock(&self.health_thread).take() {
            let _ = thread.quit(true);
            let _ = thread.join();
        }
    }
}

unsafe extern "C" fn health_info_changed(context: *mut c_void, info: *const NativeHealthInfo) {
    if context.is_null() || info.is_null() {
        return;
    }
    let info = &*info;
    if info.battery_technology.is_null() && info.battery_technology_size != 0 {
        native_framework::native_log_output::error(
            native_framework::native_log_output::SYSTEM,
            "BatteryService",
            "Health HAL supplied a null batteryTechnology buffer",
        );
        return;
    }
    let technology_bytes = if info.battery_technology_size == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(info.battery_technology, info.battery_technology_size)
    };
    let Ok(battery_technology) = std::str::from_utf8(technology_bytes) else {
        native_framework::native_log_output::error(
            native_framework::native_log_output::SYSTEM,
            "BatteryService",
            "Health HAL supplied invalid UTF-8 batteryTechnology",
        );
        return;
    };
    if let Some(inner) = (*context.cast::<Weak<Inner>>()).upgrade() {
        inner.update(HealthInfo {
            charger_ac_online: info.charger_ac_online,
            charger_usb_online: info.charger_usb_online,
            charger_wireless_online: info.charger_wireless_online,
            charger_dock_online: info.charger_dock_online,
            max_charging_current_microamps: info.max_charging_current_microamps,
            max_charging_voltage_microvolts: info.max_charging_voltage_microvolts,
            battery_status: info.battery_status,
            battery_health: info.battery_health,
            battery_present: info.battery_present,
            battery_level: info.battery_level,
            battery_voltage_millivolts: info.battery_voltage_millivolts,
            battery_temperature_tenths_celsius: info.battery_temperature_tenths_celsius,
            battery_current_microamps: info.battery_current_microamps,
            battery_cycle_count: info.battery_cycle_count,
            battery_full_charge_uah: info.battery_full_charge_uah,
            battery_charge_counter_uah: info.battery_charge_counter_uah,
            battery_charge_time_to_full_seconds: info.battery_charge_time_to_full_seconds,
            battery_capacity_level: info.battery_capacity_level,
            charging_state: info.charging_state,
            battery_technology: battery_technology.to_owned(),
        });
    }
}

unsafe extern "C" fn schedule_registration(context: *mut c_void, registration: *mut c_void) {
    let Some(service) = NonNull::new(registration).map(HealthService) else {
        return;
    };
    if context.is_null() {
        drop(service);
        return;
    }
    let Some(inner) = (*context.cast::<Weak<Inner>>()).upgrade() else {
        drop(service);
        return;
    };
    let result = lock(&inner.registration_events)
        .as_ref()
        .map_or(Err(HandlerError::QueueClosed), |handler| {
            handler.send(service, MessageOptions::default())
        });
    if let Err(error) = result {
        native_framework::native_log_output::error(
            native_framework::native_log_output::SYSTEM,
            "BatteryService",
            &format!("Health HAL replacement enqueue failed: {error}"),
        );
    }
}

unsafe extern "C" fn release_context(context: *mut c_void) {
    if !context.is_null() {
        drop(Box::from_raw(context.cast::<Weak<Inner>>()));
    }
}

fn plug_type(info: &HealthInfo) -> i32 {
    if info.charger_ac_online {
        1
    } else if info.charger_usb_online {
        2
    } else if info.charger_wireless_online {
        4
    } else if info.charger_dock_online {
        8
    } else {
        0
    }
}

fn should_shutdown(info: &HealthInfo) -> bool {
    if info.battery_capacity_level != BATTERY_CAPACITY_LEVEL_UNSUPPORTED {
        return info.battery_capacity_level == BATTERY_CAPACITY_LEVEL_CRITICAL;
    }
    info.battery_level <= 0
        && info.battery_present
        && info.battery_status != BATTERY_STATUS_CHARGING
}

fn deferred_most_recent(matching_key: Option<&str>) -> Result<BroadcastOptions, String> {
    let mut options = native_framework::native_broadcast_options::BroadcastOptions::make_basic();
    options
        .set_delivery_group_policy(
            native_framework::native_broadcast_options::DELIVERY_GROUP_POLICY_MOST_RECENT,
        )
        .set_deferral_policy(native_framework::native_broadcast_options::DEFERRAL_POLICY_UNTIL_ACTIVE);
    if let Some(key) = matching_key {
        options.set_delivery_group_matching_key("android", key);
    }
    options
        .snapshot()
        .map(Into::into)
        .map_err(|error| error.to_string())
}

fn battery_icon(info: &HealthInfo, plug_type: i32, icons: [i32; 3]) -> i32 {
    match info.battery_status {
        BATTERY_STATUS_CHARGING => icons[0],
        BATTERY_STATUS_DISCHARGING => icons[1],
        BATTERY_STATUS_NOT_CHARGING | BATTERY_STATUS_FULL => {
            if plug_type != 0 && info.battery_level >= 100 {
                icons[0]
            } else {
                icons[1]
            }
        }
        _ => icons[2],
    }
}
