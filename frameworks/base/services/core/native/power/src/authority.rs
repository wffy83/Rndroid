// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use crate::native_power::battery_saver::{
    BatterySaverMachine, BatterySaverSettings, BatterySaverState, BatterySaverTransition,
};
use crate::native_power::effects::*;
use crate::native_power::low_power_standby_controller::LowPowerStandbyController;
use crate::native_power::model::*;
use crate::native_power::suspend_blocker::{SuspendBlocker, HOLDING_DISPLAY, UNKNOWN_ID};
use binder::SpIBinder;
use native_framework::native_binder_death::BinderDeathRecipient;
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::{native_latency_tracker_platform, native_trace_client};
use native_monitor_client::{Guard, Monitor};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, Weak};

#[path = "boot_completed.rs"]
mod boot_completed;
#[path = "battery_saver_notifications.rs"]
mod battery_saver_notifications;

const BOOTING_BLOCKER: &str = "PowerManagerService.Booting";
const WAKE_LOCK_BLOCKER: &str = "PowerManagerService.WakeLocks";
const DISPLAY_BLOCKER: &str = "PowerManagerService.Display";
const ACTION_TURN_ON_SCREEN: i32 = 5;
const TRACE_POWER: u64 = 1 << 17;
const TRACE_SCREEN_ON: &str = "Screen turning on";
const SCREEN_ON_LATENCY_WARNING_MS: i32 = 200;

const MODE_DOUBLE_TAP_TO_WAKE: i32 = 0;
const MODE_INTERACTIVE: i32 = 7;
const MODE_DEVICE_IDLE: i32 = 8;
const MODE_DISPLAY_INACTIVE: i32 = 9;

const SETTING_LOW_POWER_MODE: &str = "low_power";
const SETTING_LOW_POWER_MODE_STICKY: &str = "low_power_sticky";
const SETTING_LOW_POWER_TRIGGER: &str = "low_power_trigger_level";
const SETTING_AUTOMATIC_POWER_SAVE: &str = "automatic_power_save_mode";
const SETTING_DYNAMIC_ENABLED: &str = "dynamic_power_savings_enabled";
const SETTING_DYNAMIC_THRESHOLD: &str = "dynamic_power_savings_disable_threshold";
const SETTING_STICKY_AUTO_DISABLE: &str = "low_power_sticky_auto_disable_enabled";
const SETTING_STICKY_AUTO_DISABLE_LEVEL: &str = "low_power_sticky_auto_disable_level";
const SETTING_LOW_POWER_STANDBY_ENABLED: &str = "low_power_standby_enabled";
const SETTING_LOW_POWER_STANDBY_MAINTENANCE: &str = "low_power_standby_active_during_maintenance";
const LONG_WAKE_LOCK_MILLIS: i64 = 60_000;
const DIRTY_WAKE_LOCKS: u32 = 1 << 0;
const DIRTY_WAKEFULNESS: u32 = 1 << 1;
const DIRTY_USER_ACTIVITY: u32 = 1 << 2;
const DIRTY_BOOT_COMPLETED: u32 = 1 << 4;
const DIRTY_DOCK_STATE: u32 = 1 << 10;
const DIRTY_ATTENTIVE: u32 = 1 << 14;
const DIRTY_SETTINGS: u32 = 1 << 5;
const DIRTY_IS_POWERED: u32 = 1 << 6;
const DIRTY_STAY_ON: u32 = 1 << 7;
const DIRTY_BATTERY_STATE: u32 = 1 << 8;
const DIRTY_SCREEN_BRIGHTNESS_BOOST: u32 = 1 << 11;
const DIRTY_QUIESCENT: u32 = 1 << 12;
const DIRTY_ACTUAL_DISPLAY_POWER_STATE_UPDATED: u32 = 1 << 3;
const DIRTY_PROXIMITY_POSITIVE: u32 = 1 << 9;
const DIRTY_DISPLAY_GROUP_WAKEFULNESS: u32 = 1 << 16;
const WAKE_CPU: u32 = 1;
const WAKE_BRIGHT: u32 = 1 << 1;
const WAKE_DIM: u32 = 1 << 2;
const WAKE_BUTTON: u32 = 1 << 3;
const WAKE_PROXIMITY: u32 = 1 << 4;
const WAKE_STAY_AWAKE: u32 = 1 << 5;
const WAKE_DOZE: u32 = 1 << 6;
const WAKE_DRAW: u32 = 1 << 7;
const ACTIVITY_BRIGHT: u32 = 1;
const ACTIVITY_DIM: u32 = 2;
const ACTIVITY_DREAM: u32 = 4;

extern "C" {
    // Process.myUid/myPid delegate directly to these original libc/Os operations.
    fn getuid() -> u32;
    fn getpid() -> i32;
    fn native_power_wakefulness_trace_begin(wakefulness: i32);
    fn native_power_wakefulness_trace_end();
    fn native_power_sleep_requested(cleared: i32);
    fn native_power_user_activity_trace_begin();
    fn native_power_update_state_trace_begin();
    fn native_power_soft_sleep_requested(saved_time: i64);
    fn native_power_hal_trace_begin(interactive: bool, enabled: bool);
    fn native_power_event_log_user_activity_timeout_override(timeout: i64);
    fn native_power_dock_state_changed(dock_state: i32);
}

struct WakefulnessTrace;
impl Drop for WakefulnessTrace {
    fn drop(&mut self) { unsafe { native_power_wakefulness_trace_end() }; }
}

struct PowerUpdateGuard<'a>(&'a NativePowerAuthority);
impl Drop for PowerUpdateGuard<'_> {
    fn drop(&mut self) {
        // Original finally order, including an error from any external owner call.
        unsafe { native_power_wakefulness_trace_end() };
        self.0.state.lock().unwrap_or_else(|error| error.into_inner()).update_in_progress = false;
    }
}

struct WakeLockRecord {
    request: WakeLockRequest,
    owner_uid: u32,
    owner_pid: i32,
    // Original final WakeLock.mUidState: the record survives uidGone/map replacement.
    uid_state: Arc<Mutex<UidState>>,
    disabled: bool,
    acquire_time_millis: i64,
    notified_acquired: bool,
    notified_long: bool,
    // Original WakeLock object identity, independent of a reusable Binder token.
    identity: Arc<()>,
    death: Arc<BinderDeathRecipient>,
}

// Original PMS profile object shared by the observer, activity/admin updates, summaries
// and timeout selection. Actual TrustManager delivery is still unfinished.
#[allow(dead_code)]
struct ProfilePowerState {
    user_id: i32,
    screen_off_timeout_millis: i64,
    wake_lock_summary: u32,
    last_user_activity_time_millis: i64,
    locking_notified: bool,
}

fn unlink_wake_lock(death: &BinderDeathRecipient, token: &SpIBinder) {
    // BinderProxy.unlinkToDeath throws NoSuchElementException on every failed remote unlink;
    // local Binder and DEAD_OBJECT complete normally in the existing shared bridge.
    if let Err(error) = death.unlink(token) {
        let cause = format!("{error}\n{}", std::backtrace::Backtrace::force_capture());
        native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "PowerManagerService",
            "Failed to unlink Wakelock.mLock", Some(&cause));
    }
}

impl WakeLockRecord {
    fn info(&self) -> WakeLockInfo {
        WakeLockInfo {
            token: self.request.token.clone(),
            display_id: self.request.display_id,
            flags: self.request.flags,
            tag: self.request.tag.clone(),
            package_name: self.request.package_name.clone(),
            work_source: self.request.work_source.clone(),
            history_tag: self.request.history_tag.clone(),
            owner_uid: self.owner_uid,
            owner_pid: self.owner_pid,
            disabled: self.disabled,
            acquire_time_millis: self.acquire_time_millis,
            callback: self.request.callback.clone(),
        }
    }
}

fn same_wake_lock_callback(
    old: &SpIBinder,
    new: &SpIBinder,
) -> bool {
    old == new
}

// Original PMS configuration fields; consumers in the remaining power phases are pending.
#[derive(Default)]
#[allow(dead_code)]
struct PowerConfiguration {
    wake_up_when_plugged_or_unplugged: bool,
    wake_up_when_plugged_in_theater_mode: bool,
    suspend_when_screen_off_due_to_proximity: bool,
    attentive_timeout: i32,
    attentive_warning_duration: i32,
    dreams_supported: bool,
    dreams_enabled_by_default: bool,
    dreams_activated_on_sleep_by_default: bool,
    dreams_activated_on_dock_by_default: bool,
    dreams_enabled_on_battery: bool,
    dreams_battery_level_minimum_when_powered: i32,
    dreams_battery_level_minimum_when_not_powered: i32,
    dreams_battery_level_drain_cutoff: i32,
    dreams_disabled_by_ambient_mode_suppression: bool,
    minimum_screen_off_timeout: i32,
    maximum_screen_dim_duration: i32,
    maximum_screen_dim_ratio: f32,
    supports_double_tap_wake: bool,
}

// Original Settings fields, protected by the SAME PMS mLock, not another settings authority.
#[derive(Default)]
#[allow(dead_code)]
struct PowerSettings {
    dreams_enabled: bool,
    dreams_activate_on_sleep: bool,
    dreams_activate_on_dock: bool,
    screen_off_timeout: i32,
    sleep_timeout: i32,
    attentive_timeout: i32,
    theater_mode_enabled: bool,
    always_on_enabled: bool,
    double_tap_wake_enabled: bool,
}

struct PowerState {
    configuration: PowerConfiguration,
    settings: PowerSettings,
    // Original mUserId, updated by the synchronous user-switch observer.
    #[allow(dead_code)]
    user_id: i32,
    system_ready: bool,
    update_in_progress: bool,
    stay_on: bool,
    dock_state: i32,
    dreams_battery_level_drain: i32,
    keep_dreaming_when_unplugging: bool,
    disable_screen_wake_locks_while_cached: bool,
    // Original Constants constructor default. Constants.start's live Settings observation
    // remains required later in systemReady, not replaced by this initial value.
    no_cached_wake_locks: bool,
    boot_completed: bool,
    degraded: bool,
    // Original ArrayList order is observable in notifications and dumps.
    wake_locks: Vec<WakeLockRecord>,
    wake_lock_summary: u32,
    uid_states: BTreeMap<u32, Arc<Mutex<UidState>>>,
    power_groups: BTreeMap<i32, PowerGroupState>,
    wakefulness_raw: Wakefulness,
    wakefulness_changing: bool,
    doze_start_in_progress: bool,
    sandman_scheduled: bool,
    dirty: u32,
    notify_long_scheduled: i64,
    notify_long_dispatched: i64,
    notify_long_next_check: i64,
    device_idle: bool,
    light_device_idle: bool,
    device_idle_whitelist: BTreeSet<i32>,
    device_idle_temp_whitelist: BTreeSet<i32>,
    // PMS's LocalService consumer state, distinct from the Controller's decision state.
    low_power_standby_active: bool,
    low_power_standby_allowlist: Vec<u32>,
    battery_saver: BatterySaverMachine,
    battery_status: BatteryStatus,
    holding_booting_blocker: bool,
    holding_wake_lock_blocker: bool,
    holding_display_blocker: bool,
    hal_auto_suspend: bool,
    hal_interactive: bool,
    // Original Java defaults before readConfigurationLocked, which occurs AFTER DMS init.
    // Resource-backed configuration and full updateSuspendBlockerLocked remain unfinished.
    decouple_hal_auto_suspend_from_display: bool,
    decouple_hal_interactive_from_display: bool,
    force_suspend_active: bool,
    uids_changing: bool,
    uids_changed: bool,
    request_wait_for_negative_proximity: bool,
    proximity_positive: bool,
    intercepted_power_key_for_proximity: bool,
    screen_brightness_override: Option<f32>,
    user_activity_timeout_override_millis: Option<i64>,
    user_inactive_override: bool,
    is_face_down: bool,
    // Original mLastFlipTime, retained for its still-unselected dump reader.
    _last_flip_time_millis: i64,
    overridden_timeout: i64,
    last_interactive_power_hint_time: i64,
    // Original BinderService legacy-permission warning throttle, guarded by mLock.
    last_warning_about_user_activity_permission: i64,
    foreground_profile: i32,
    profile_power_state: BTreeMap<i32, ProfilePowerState>,
    maximum_screen_off_timeout_from_device_admin: i64,
    doze_screen_state: i32,
    doze_screen_brightness: i32,
    doze_screen_brightness_float: f32,
    draw_wake_lock_override: bool,
    doze_after_screen_off: bool,
    ambient_display_suppressions: BTreeSet<(u32, String)>,
    // Original observer-owned field; Settings observer/readiness consumption remains pending.
    #[allow(dead_code)]
    stay_on_while_plugged_in: i32,
    screen_brightness_boosted: bool,
    last_screen_brightness_boost_time_millis: i64,
    last_wake_time_millis: i64,
    last_wake_reason: i32,
    last_wake_time_realtime: i64,
    last_sleep_time_millis: i64,
    last_sleep_reason: i32,
    last_sleep_time_realtime: i64,
    enhanced_discharge_end_elapsed: Option<i64>,
    enhanced_discharge_updated_elapsed: i64,
    enhanced_discharge_personalized: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PowerSnapshot {
    pub system_ready: bool,
    pub boot_completed: bool,
    pub degraded: bool,
    pub wakefulness: Wakefulness,
    pub wake_locks: Vec<WakeLockInfo>,
    pub device_idle: bool,
    pub light_device_idle: bool,
    pub low_power_standby_active: bool,
    pub low_power_standby_enabled: bool,
    pub battery_saver_state: BatterySaverState,
    pub battery_saver_enabled: bool,
    pub holding_booting_blocker: bool,
    pub holding_wake_lock_blocker: bool,
    pub holding_display_blocker: bool,
    pub hal_auto_suspend: bool,
    pub hal_interactive: bool,
}

pub struct NativePowerAuthority {
    // Original constructor-only values. getBrightnessConstraint does not acquire mLock.
    brightness_constraints: [f32; 5],
    self_reference: Weak<NativePowerAuthority>,
    native: Arc<crate::native_power::native_bridge::CppPowerNativeEffects>,
    clock: Clock,
    main_lock: Arc<Monitor>,
    power_handler: crate::native_power::handler::PowerHandler,
    ambient_display_configuration: native_framework::native_ambient_display_configuration::AmbientDisplayConfiguration,
    attention_detector: Arc<crate::native_power::attention_detector::AttentionDetector>,
    face_down_detector: Arc<crate::native_power::face_down_detector::FaceDownDetector>,
    screen_undim_detector: Arc<crate::native_power::screen_undim_detector::ScreenUndimDetector>,
    inattentive_warning: Arc<crate::native_power::handler::InattentiveSleepWarningController>,
    notifier: RwLock<Option<Arc<crate::native_power::notifier::Notifier>>>,
    dream_manager: RwLock<Option<Arc<crate::native_dream_manager_service::internal::DreamManagerInternal>>>,
    wireless_charger_detector: RwLock<Option<Arc<crate::native_power::wireless_charger_detector::WirelessChargerDetector>>>,
    settings_observer: Mutex<Option<native_framework::native_content_runtime::ContentObserverRegistration>>,
    constants_observer: Mutex<Option<native_framework::native_content_runtime::ContentObserverRegistration>>,
    dock_receiver: Mutex<Option<Arc<native_framework::native_activity_thread_runtime::NativeRegisteredReceiver>>>,
    // One original BatterySaverStateMachine ContentObserver(null), independent of PMS's
    // SettingsObserver and Constants observer. Transport publication roots its actual owner.
    battery_saver_observer: once_cell::sync::OnceCell<Arc<native_framework::native_content_runtime::NativeContentObserverTransport>>,
    battery_saver_threshold_callback: native_framework::native_handler_runtime::CallbackToken,
    lights_manager: RwLock<Option<Arc<crate::lights_service::LightsService>>>,
    attention_light: RwLock<Option<Arc<crate::lights_service::LightImpl>>>,
    device_config_provider: crate::native_display_device_config_provider::DeviceConfigParameterProvider,
    battery_saver_controller: Arc<crate::native_power::battery_saver_controller::BatterySaverController>,
    low_power_standby: LowPowerStandbyController,
    booting_suspend_blocker: SuspendBlocker,
    wake_lock_suspend_blocker: SuspendBlocker,
    display_suspend_blocker: SuspendBlocker,
    construction: PowerConstructionDependencies,
    display_manager: RwLock<Option<Arc<crate::display_service::local_service::DisplayManagerInternal>>>,
    policy: RwLock<Option<Arc<crate::native_phone_window_manager::PhoneWindowManager>>>,
    battery_manager: RwLock<Option<Arc<crate::battery_service::BatteryManagerInternal>>>,
    battery_stats: RwLock<Option<Arc<crate::native_battery_stats_device_idle::BatteryStatsServiceClient>>>,
    state: Mutex<PowerState>,
}

// The data borrow must end before releasing mLock. External calls must drop this
// short guard while retaining a separate main_lock acquisition across the call.
struct PowerStateGuard<'a> {
    data: MutexGuard<'a, PowerState>,
    _monitor: Guard<'a>,
}

impl Deref for PowerStateGuard<'_> {
    type Target = PowerState;
    fn deref(&self) -> &PowerState { &self.data }
}

impl DerefMut for PowerStateGuard<'_> {
    fn deref_mut(&mut self) -> &mut PowerState { &mut self.data }
}

impl crate::native_watchdog::Monitor for NativePowerAuthority {
    fn name(&self) -> &'static str { "com.android.server.power.PowerManagerService" }

    fn monitor(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // Original PMS.monitor takes only mLock, not another lock or a readiness check.
        let _lock = self.main_lock.enter();
        Ok(())
    }
}

struct DreamManagerStateListener(Weak<NativePowerAuthority>);
struct ForegroundProfileObserver(Arc<NativePowerAuthority>);
impl native_framework::native_activity_manager_framework_client::user_switch::SynchronousUserSwitchCallbacks for ForegroundProfileObserver {
    fn on_user_switching(&self, user: i32) -> binder::Result<()> {
        self.0.state().map_err(crate::native_power::binder_service::power_status)?.user_id = user;
        Ok(())
    }
    fn on_foreground_profile_switch(&self, profile: i32) -> binder::Result<()> {
        let now = self.0.clock.uptime_millis();
        let mut state = self.0.state().map_err(crate::native_power::binder_service::power_status)?;
        state.foreground_profile = profile;
        NativePowerAuthority::maybe_update_profile_activity(&mut state, now);
        Ok(())
    }
}
impl crate::native_dream_manager_service::internal::DreamManagerStateListener for DreamManagerStateListener {
    fn on_keep_dreaming_when_unplugging_changed(&self, keep: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let power = self.0.upgrade().ok_or(PowerError::NotReady("PMS Dream listener lifetime"))
            .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?;
        let mut state = power.state().map_err(native_framework::native_handler_runtime::CallbackFailure::new)?;
        state.keep_dreaming_when_unplugging = keep;
        Ok(())
    }
}

struct DisplayGroupPowerChangeListener(Weak<NativePowerAuthority>);
struct DisplayPowerCallbackOwner(Weak<NativePowerAuthority>);
impl DisplayPowerCallbackOwner {
    fn with_power(&self, action: impl FnOnce(&NativePowerAuthority) -> Result<(), PowerError>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.0.upgrade().ok_or(PowerError::NotReady("PMS DisplayPowerCallbacks lifetime"))
            .and_then(|power| action(&power)).map_err(native_framework::native_handler_runtime::CallbackFailure::new)
    }
}
impl native_framework::native_display_manager_internal::DisplayPowerCallbacks for DisplayPowerCallbackOwner {
    fn on_state_changed(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.with_power(|power| {
            let _lock = power.main_lock.enter();
            power.state()?.dirty |= DIRTY_ACTUAL_DISPLAY_POWER_STATE_UPDATED;
            power.update_power_state()
        })
    }
    fn on_proximity_positive(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.with_power(|power| power.on_proximity_changed(true))
    }
    fn on_proximity_negative(&self) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.with_power(|power| power.on_proximity_changed(false))
    }
    fn on_display_state_change(&self, all_inactive: bool, all_off: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.with_power(|power| power.on_display_state_change(all_inactive, all_off))
    }
    fn acquire_suspend_blocker(&self, name: &str) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // Original callbacks do not acquire PMS mLock; SuspendBlocker has its OWN monitor.
        self.with_power(|power| power.display_suspend_blocker.acquire(name).map_err(PowerError::Environment))
    }
    fn release_suspend_blocker(&self, name: &str) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.with_power(|power| power.display_suspend_blocker.release(name).map_err(PowerError::Environment))
    }
}
impl native_framework::native_display_manager_internal::DisplayGroupListener for DisplayGroupPowerChangeListener {
    fn on_display_group_added(&self, id: i32) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.event(id, 0)
    }
    fn on_display_group_changed(&self, id: i32) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.event(id, 2)
    }
    fn on_display_group_removed(&self, id: i32) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.event(id, 1)
    }
}
impl DisplayGroupPowerChangeListener {
    fn event(&self, id: i32, event: i32) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.0.upgrade().ok_or(PowerError::NotReady("PMS display-group listener lifetime"))
            .and_then(|power| power.on_display_group_event(id, event))
            .map_err(native_framework::native_handler_runtime::CallbackFailure::new)
    }
}

impl NativePowerAuthority {
    pub(in crate::native_power) fn watchdog_handler(&self) -> native_framework::native_handler_runtime::Handler {
        self.power_handler.handler()
    }

    pub fn new(
        construction: PowerConstructionDependencies,
    ) -> Result<Arc<Self>, PowerError> {
        let main_lock = Arc::new(Monitor::new());
        // Original NativeWrapper and Clock are created here, before the ServiceThread.
        // The wrapper calls the existing shared C++ HAL/suspend owner, not a new backend.
        let native = Arc::new(crate::native_power::native_bridge::CppPowerNativeEffects);
        let clock = Clock;
        // Original ServiceThread/Handler construction precedes the child objects and resources.
        let power_handler = crate::native_power::handler::PowerHandler::new()?;
        let ambient_display_configuration =
            native_framework::native_ambient_display_configuration::AmbientDisplayConfiguration::new(construction.context.clone())
                .map_err(|error| PowerError::Environment(error.message))?;
        let attention_detector = crate::native_power::attention_detector::AttentionDetector::new(main_lock.clone());
        let face_down_detector = crate::native_power::face_down_detector::FaceDownDetector::new()?;
        let screen_undim_detector = Arc::new(crate::native_power::screen_undim_detector::ScreenUndimDetector::new());
        let battery_saving_stats = crate::native_power::battery_saving_stats::BatterySavingStats::new(main_lock.clone());
        let battery_saver_policy = crate::native_power::battery_saver_policy::BatterySaverPolicyOwner::new(
            main_lock.clone(), construction.context.clone(), battery_saving_stats.clone())?;
        let battery_saver_controller = crate::native_power::battery_saver_controller::BatterySaverController::new(
            main_lock.clone(), construction.context.clone(), battery_saver_policy, battery_saving_stats)?;
        // The state machine's two config reads follow Policy/Controller construction
        // and precede PMS brightness reads.
        let battery_saver = BatterySaverMachine::new(main_lock.clone(),
            construction.context.clone(), battery_saver_controller.clone())?;
        let low_power_standby = LowPowerStandbyController::new(construction.context.clone())?;
        let inattentive_warning = crate::native_power::handler::InattentiveSleepWarningController::new()?;
        let device_config_provider = crate::native_display_device_config_provider::DeviceConfigParameterProvider::new(
            construction.device_config.clone());
        let brightness_constraints = crate::native_power::constructor_resources::brightness(&construction.context)?;
        let _lock = main_lock.enter();
        // Preserve all three original objects, including the initially unheld WakeLocks
        // blocker. Later users must change these same counts, not call the HAL directly.
        let booting_suspend_blocker = SuspendBlocker::new(BOOTING_BLOCKER, native.clone());
        let wake_lock_suspend_blocker = SuspendBlocker::new(WAKE_LOCK_BLOCKER, native.clone());
        let display_suspend_blocker = SuspendBlocker::new(DISPLAY_BLOCKER, native.clone());
        booting_suspend_blocker.acquire(UNKNOWN_ID).map_err(PowerError::Environment)?;
        display_suspend_blocker.acquire(HOLDING_DISPLAY).map_err(PowerError::Environment)?;
        crate::native_power::quiescent::initialize()?;
        // Original constructor acquires Booting and Display before nativeInit/HAL init.
        // Input is the sole native callback consumer and starts only after this ctor
        // returns. Bind its same PMS root below without moving any HAL/autosuspend step.
        let native_service = Arc::new(once_cell::sync::OnceCell::new());
        native
            .initialize(native_service.clone())
            .map_err(PowerError::Construction)?;
        native.set_auto_suspend(false).map_err(PowerError::Environment)?;
        native
            .set_power_mode(MODE_INTERACTIVE, true)
            .map_err(PowerError::Environment)?;
        native
            .set_power_mode(MODE_DOUBLE_TAP_TO_WAKE, false)
            .map_err(PowerError::Environment)?;
        native_framework::native_power_manager_client::invalidate_is_interactive_caches()
            .map_err(|status| PowerError::Environment(
                format!("PowerManager.invalidateIsInteractiveCaches failed: {status}")))?;

        let authority = Arc::new_cyclic(|owner| Self {
            self_reference: owner.clone(),
            native,
            clock,
            main_lock: main_lock.clone(),
            power_handler,
            ambient_display_configuration,
            attention_detector,
            face_down_detector,
            screen_undim_detector,
            inattentive_warning,
            notifier: RwLock::new(None),
            dream_manager: RwLock::new(None),
            wireless_charger_detector: RwLock::new(None),
            settings_observer: Mutex::new(None),
            constants_observer: Mutex::new(None),
            dock_receiver: Mutex::new(None),
            battery_saver_observer: once_cell::sync::OnceCell::new(),
            battery_saver_threshold_callback: native_framework::native_handler_runtime::CallbackToken::new(),
            lights_manager: RwLock::new(None),
            attention_light: RwLock::new(None),
            device_config_provider,
            battery_saver_controller,
            low_power_standby,
            booting_suspend_blocker,
            wake_lock_suspend_blocker,
            display_suspend_blocker,
            brightness_constraints,
            construction,
            display_manager: RwLock::new(None), policy: RwLock::new(None),
            battery_manager: RwLock::new(None), battery_stats: RwLock::new(None),
            state: Mutex::new(PowerState {
                configuration: PowerConfiguration::default(),
                settings: PowerSettings::default(),
                user_id: 0,
                system_ready: false,
                update_in_progress: false,
                stay_on: false,
                dreams_battery_level_drain: 0,
                dock_state: 0,
                keep_dreaming_when_unplugging: false,
                disable_screen_wake_locks_while_cached: false,
                no_cached_wake_locks: true,
                boot_completed: false,
                degraded: false,
                wake_locks: Vec::new(),
                wake_lock_summary: 0,
                uid_states: BTreeMap::new(),
                power_groups: BTreeMap::new(),
                wakefulness_raw: Wakefulness::Awake,
                device_idle: false,
                light_device_idle: false,
                device_idle_whitelist: BTreeSet::new(),
                device_idle_temp_whitelist: BTreeSet::new(),
                low_power_standby_active: false,
                low_power_standby_allowlist: Vec::new(),
                battery_saver,
                battery_status: BatteryStatus {
                    powered: false,
                    plug_type: 0,
                    level: 0,
                    low: false,
                },
                holding_booting_blocker: true,
                holding_wake_lock_blocker: false,
                holding_display_blocker: true,
                hal_auto_suspend: false,
                hal_interactive: true,
                decouple_hal_auto_suspend_from_display: false,
                decouple_hal_interactive_from_display: false,
                force_suspend_active: false,
                uids_changing: false,
                uids_changed: false,
                request_wait_for_negative_proximity: false,
                proximity_positive: false,
                intercepted_power_key_for_proximity: false,
                screen_brightness_override: None,
                user_activity_timeout_override_millis: None,
                user_inactive_override: false,
                is_face_down: false,
                _last_flip_time_millis: 0,
                overridden_timeout: -1,
                last_interactive_power_hint_time: 0,
                last_warning_about_user_activity_permission: 0,
                foreground_profile: 0,
                profile_power_state: BTreeMap::new(),
                maximum_screen_off_timeout_from_device_admin: i64::MAX,
                doze_screen_state: 0,
                doze_screen_brightness: -1,
                doze_screen_brightness_float: f32::NAN,
                draw_wake_lock_override: false,
                doze_after_screen_off: true,
                ambient_display_suppressions: BTreeSet::new(),
                stay_on_while_plugged_in: 0,
                screen_brightness_boosted: false,
                last_screen_brightness_boost_time_millis: 0,
                last_wake_time_millis: 0,
                last_wake_reason: 0,
                last_wake_time_realtime: 0,
                last_sleep_time_millis: 0,
                last_sleep_reason: 0,
                last_sleep_time_realtime: 0,
                wakefulness_changing: false,
                doze_start_in_progress: false,
                sandman_scheduled: false,
                dirty: 0,
                notify_long_scheduled: 0,
                notify_long_dispatched: 0,
                notify_long_next_check: 0,
                enhanced_discharge_end_elapsed: None,
                enhanced_discharge_updated_elapsed: 0,
                enhanced_discharge_personalized: false,
            }),
        });
        authority.face_down_detector.bind_power(&authority);
        native_service.set(authority.clone()).map_err(|_| PowerError::IllegalState(
            "PMS native-init service reference was already bound".into()))?;
        Ok(authority)
    }

    fn state(&self) -> Result<PowerStateGuard<'_>, PowerError> {
        let monitor = self.main_lock.enter();
        let data = self.state
            .lock()
            .map_err(|_| PowerError::IllegalState("PowerManager storage lock poisoned".into()))?;
        Ok(PowerStateGuard { data, _monitor: monitor })
    }

    /// Original getLastGoToSleepInternal: both values from the same global mLock snapshot.
    pub(in crate::native_power) fn last_go_to_sleep(&self) -> Result<native_framework::native_power_manager_client::SleepData, PowerError> {
        let state = self.state()?;
        Ok(native_framework::native_power_manager_client::SleepData {
            go_to_sleep_uptime_millis: state.last_sleep_time_millis,
            go_to_sleep_reason: state.last_sleep_reason,
        })
    }

    pub(in crate::native_power) fn last_wakeup(&self) -> Result<crate::native_power::WakeData, PowerError> {
        let state = self.state()?;
        Ok(crate::native_power::WakeData {
            wake_time_millis: state.last_wake_time_millis,
            wake_reason: state.last_wake_reason,
            sleep_duration_realtime_millis: state.last_wake_time_realtime
                .wrapping_sub(state.last_sleep_time_realtime),
        })
    }

    fn display_manager(&self) -> Result<Arc<crate::display_service::local_service::DisplayManagerInternal>, PowerError> {
        self.display_manager.read().unwrap_or_else(|error| error.into_inner()).clone()
            .ok_or_else(|| PowerError::NullPointer("DisplayManagerInternal is null".into()))
    }

    fn notifier(&self) -> Result<Arc<crate::native_power::notifier::Notifier>, PowerError> {
        self.notifier.read().unwrap_or_else(|error| error.into_inner()).clone()
            .ok_or(PowerError::NotReady("Power Notifier"))
    }

    fn dream_manager(&self) -> Result<Arc<crate::native_dream_manager_service::internal::DreamManagerInternal>, PowerError> {
        self.dream_manager.read().unwrap_or_else(|error| error.into_inner()).clone()
            .ok_or(PowerError::NullPointer("DreamManagerInternal is null".into()))
    }

    fn require_permission(
        &self,
        _caller: &Caller,
        permission: Permission,
    ) -> Result<(), PowerError> {
        // Original ContextImpl reads the active Binder caller and performs its shared
        // PermissionManager check, including same-process calls and the original denial text.
        self.construction.context.enforce_calling_or_self_permission(permission.manifest_name(), None)
            .map_err(PowerError::Context)
    }

    fn has_permission(&self, _caller: &Caller, permission: Permission) -> Result<bool, PowerError> {
        self.construction.context.check_calling_or_self_permission(permission.manifest_name())
            .map(|result| result == 0).map_err(PowerError::Context)
    }

    pub fn system_ready(self: &Arc<Self>) -> Result<(), PowerError> {
        // mLock spans the original synchronized prefix and its external calls. Short Rust data
        // guards below must not span those calls. Missing later operations remain explicit;
        // reaching a nullable lookup is not an instruction to implement all APIs of that owner.
        let _lock = self.main_lock.enter();
        {
            let mut state = self.state()?;
            state.system_ready = true;
        }
        *self.dream_manager.write().unwrap_or_else(|error| error.into_inner()) =
            crate::native_dream_manager_service::internal::DreamManagerInternal::get().map(Arc::new);
        *self.display_manager.write().unwrap_or_else(|error| error.into_inner()) =
            crate::display_service::local_service::DisplayManagerInternal::get().map(Arc::new);
        let policy = crate::native_phone_window_manager::PhoneWindowManager::get_local_service();
        *self.policy.write().unwrap_or_else(|error| error.into_inner()) = policy.clone();
        *self.battery_manager.write().unwrap_or_else(|error| error.into_inner()) =
            crate::battery_service::BatteryManagerInternal::get().map(Arc::new);
        self.attention_detector.system_ready(self.construction.context.clone(),
            self.construction.settings.clone(), self.construction.device_config.clone(),
            &self.construction.main_handler)?;
        // Original local instance, immediately after Attention and on Power's Looper (not H).
        let sensor_manager = native_framework::native_system_sensor_manager::SystemSensorManager::new(
            self.construction.context.clone(), self.power_handler.handler().queue())
            .map_err(PowerError::Context)?;
        let battery_stats = crate::native_battery_stats_device_idle::BatteryStatsServiceClient::get_service()
            .map_err(crate::native_power::notifier::construction_error)?;
        *self.battery_stats.write().unwrap_or_else(|error| error.into_inner()) = battery_stats.clone();
        let broadcasts = SuspendBlocker::new("PowerManagerService.Broadcasts", self.native.clone());
        let background = native_framework::native_background_thread::BackgroundThread::process_shared()
            .map_err(|error| PowerError::Construction(native_framework::native_handler_runtime::CallbackFailure::new(error)))?;
        let notifier = crate::native_power::notifier::Notifier::new(&self.construction.main_handler,
            self.construction.context.clone(), battery_stats, broadcasts, policy,
            self.face_down_detector.clone(), self.screen_undim_detector.clone(), background.executor(),
            self.construction.core_diagnostic)?;
        *self.notifier.write().unwrap_or_else(|error| error.into_inner()) = Some(notifier);
        self.state()?.power_groups.insert(DEFAULT_DISPLAY_GROUP,
            PowerGroupState::new(DEFAULT_DISPLAY_GROUP, true, self.clock.uptime_millis()));
        let listener = native_framework::native_display_manager_internal::DisplayGroupListenerHandle::new(
            Arc::new(DisplayGroupPowerChangeListener(Arc::downgrade(self))));
        self.display_manager()?.register_display_group_listener(&listener);
        // Dream registration synchronously initializes PMS while mLock is held; the original
        // listener reenters the same Monitor, not a second authority or an async substitute.
        let dream_listener = crate::native_dream_manager_service::internal::DreamListener::new(
            Arc::new(DreamManagerStateListener(Arc::downgrade(self))));
        self.dream_manager()?.register(&dream_listener).map_err(PowerError::LocalService)?;
        let wireless = crate::native_power::wireless_charger_detector::WirelessChargerDetector::new(
            sensor_manager.clone(), &self.power_handler.handler(), self.native.clone());
        *self.wireless_charger_detector.write().unwrap_or_else(|error| error.into_inner()) = Some(wireless);
        let lights = crate::lights_service::LightsService::get_local_service();
        *self.lights_manager.write().unwrap_or_else(|error| error.into_inner()) = lights.clone();
        let attention = lights.ok_or_else(|| PowerError::NullPointer("LightsManager is null".into()))?
            .get_light(5); // LIGHT_ID_ATTENTION; an absent individual light is valid.
        *self.attention_light.write().unwrap_or_else(|error| error.into_inner()) = attention;
        self.update_device_config_locked()?;
        let owner = self.clone();
        self.device_config_provider.add_on_properties_changed_listener(background.executor(),
            Arc::new(move |_properties| {
                let _lock = owner.main_lock.enter();
                // Original callback rereads the feature for EVERY namespace notification.
                owner.update_device_config_locked().map_err(native_framework::native_handler_runtime::CallbackFailure::new)?;
                owner.update_wake_lock_disabled_states().map_err(native_framework::native_handler_runtime::CallbackFailure::new)
            })).map_err(PowerError::Context)?;
        let callbacks = native_framework::native_display_manager_internal::DisplayPowerCallbacksHandle::new(
            Arc::new(DisplayPowerCallbackOwner(Arc::downgrade(self))));
        self.display_manager()?.init_power_management(&callbacks, &self.power_handler.handler(),
            &sensor_manager.reference()).map_err(PowerError::LocalService)?;
        // DMS now constructs controllers without pretending a display request is ready.
        // The following systemReady body and original PMS/DPC update sequences remain unfinished.
        // Non-default groups are populated only after that initialization, not with the default.
        self.add_non_default_power_groups()?;
        let observer = native_framework::native_activity_manager_framework_client::user_switch::synchronous_observer(
            Arc::new(ForegroundProfileObserver(self.clone())));
        match native_framework::native_activity_manager_framework_client::register_user_switch_observer(
            Some(&observer.as_binder()), Some("PowerManagerService")) {
            Ok(()) => {}, Err(error) if error.is_remote_transport_failure() => {},
            Err(error) => return Err(PowerError::Context(error)),
        }
        self.low_power_standby.system_ready()?;
        self.read_configuration_locked()?;
        self.update_settings_locked()?;
        self.state()?.dirty |= DIRTY_BATTERY_STATE;
        self.update_power_state()?;
        drop(_lock); // AOSP releases mLock before Constants.start and all remaining registrations.
        self.start_constants()?;
        self.battery_saver_controller.system_ready(&self.construction.activity_thread)?;
        self.battery_saver_controller.initialize_policy(self.construction.settings.clone(),
            self.construction.device_config.clone())?;
        self.face_down_detector.system_ready(self.construction.context.clone(),
            self.construction.device_config.clone(), &self.construction.main_handler)?;
        self.screen_undim_detector.system_ready(self.construction.context.clone(),
            self.construction.device_config.clone(), &self.construction.main_handler)?;
        self.register_settings_observer()?;
        self.register_dock_receiver()
    }

    fn register_settings_observer(self: &Arc<Self>) -> Result<(), PowerError> {
        use native_framework::native_content_runtime::{allocate_content_observer_id,
            ContentObserverRegistration, ContentUri, NativeContentObserverTransport};
        use native_framework::native_handler_runtime::HandlerExecutor;

        const USER_ALL: i32 = -1;
        const USER_SYSTEM: i32 = 0;
        let owner = Arc::downgrade(self);
        let observer = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(), HandlerExecutor::new(&self.power_handler.handler()),
            Arc::new(move |change| {
                if let Some(owner) = owner.upgrade() {
                    for _ in change.uris {
                        let _lock = owner.main_lock.enter();
                        owner.update_settings_locked().map_err(PowerError::into_callback_failure)?;
                        owner.update_power_state().map_err(PowerError::into_callback_failure)?;
                    }
                }
                Ok(())
            })).map_err(PowerError::Settings)?;
        let context = &self.construction.context;
        let resolver = context.content_resolver().map_err(PowerError::Environment)?;
        let service = native_framework::native_content_adapter::framework_content_service()
            .map_err(PowerError::Context)?;
        let target_sdk = context.application_target_sdk().map_err(PowerError::Environment)?;
        for (setting, user) in [
            ("secure/screensaver_enabled", USER_ALL),
            ("secure/screensaver_activate_on_sleep", USER_ALL),
            ("secure/screensaver_activate_on_dock", USER_ALL),
            ("system/screen_off_timeout", USER_ALL),
            ("secure/sleep_timeout", USER_ALL),
            ("secure/attentive_timeout", USER_ALL),
            ("global/stay_on_while_plugged_in", USER_ALL),
            ("system/screen_brightness_mode", USER_ALL),
            ("system/screen_auto_brightness_adj", USER_ALL),
            ("global/theater_mode_on", USER_ALL),
            ("secure/doze_always_on", USER_ALL),
            ("secure/double_tap_to_wake", USER_ALL),
            ("global/device_demo_mode", USER_SYSTEM),
        ] {
            let uri = ContentUri::parse(format!("content://settings/{setting}"))
                .map_err(PowerError::Settings)?;
            if let Some(registration) = resolver.register_content_observer(
                service.clone(), &uri, false, observer.clone(), user, target_sdk,
            ).map_err(PowerError::Settings)? {
                let mut retained = self.settings_observer.lock().unwrap_or_else(|error| error.into_inner());
                *retained = Some(match retained.take() {
                    Some(previous) => ContentObserverRegistration::merge(previous, registration),
                    None => registration,
                });
            }
        }
        Ok(())
    }

    fn register_dock_receiver(self: &Arc<Self>) -> Result<(), PowerError> {
        use native_framework::native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
            ContextReceiverError, NativeBroadcastReceiver, NativeBroadcastReceiverObject, ReceiverCallbackError,
            ReceiverRegistrationSpec};
        use native_framework::native_appops_framework_client::receiver_id_for_object;
        use native_framework::native_handler_runtime::CallbackFailure;
        struct DockReceiver(Weak<NativePowerAuthority>);
        impl NativeBroadcastReceiver for DockReceiver {
            fn on_receive(&mut self, delivery: &BroadcastDelivery, _: &mut BroadcastPendingResult)
                -> Result<(), ReceiverCallbackError> {
                if let Some(owner) = self.0.upgrade() {
                    owner.on_dock_state_changed(delivery.intent.extra_dock_state.unwrap_or(0))
                        .map_err(PowerError::into_callback_failure)?;
                }
                Ok(())
            }
        }
        let failure = |error| match error {
            ContextReceiverError::Original(error) => PowerError::LocalService(error),
            ContextReceiverError::Framework(status) => PowerError::Context(status),
            other => PowerError::Construction(CallbackFailure::new(other)),
        };
        let object = NativeBroadcastReceiverObject::new(Box::new(DockReceiver(Arc::downgrade(self))));
        let context = &self.construction.context;
        let receiver = Arc::new(self.construction.activity_thread.broadcast_receiver_in_context(
            context, &object, Some(&self.power_handler.handler()))
            .map_err(failure)?);
        *self.dock_receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(receiver.clone());
        let mut filter = native_framework::native_intent::IntentFilter::default();
        filter.add_action("android.intent.action.DOCK_EVENT");
        let receiver_id = receiver_id_for_object("com.android.server.power.PowerManagerService$DockReceiver",
            object.identity_hash_code());
        receiver.register_filter(ReceiverRegistrationSpec { filter, package_name: context.package_name(),
            feature_id: None, receiver_id: Some(receiver_id), required_permission: None,
            user_id: context.registration_user_id(), flags: 0 })
            .map_err(failure)?;
        Ok(())
    }

    fn on_dock_state_changed(&self, dock_state: i32) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        {
            let mut state = self.state()?;
            if state.dock_state == dock_state { return Ok(()); }
            unsafe { native_power_dock_state_changed(dock_state); }
            state.dock_state = dock_state;
            state.dirty |= DIRTY_DOCK_STATE;
        }
        self.update_power_state()
    }

    fn start_constants(self: &Arc<Self>) -> Result<(), PowerError> {
        use native_framework::native_content_runtime::{allocate_content_observer_id, ContentObserverChange,
            NativeContentObserverTransport};
        use native_framework::native_handler_runtime::{CallbackFailure, HandlerExecutor};
        let executor = HandlerExecutor::new(&self.power_handler.handler());
        let owner = Arc::downgrade(self);
        let observer = NativeContentObserverTransport::new(allocate_content_observer_id(), None,
            Arc::new(move |change: ContentObserverChange| {
                let owner = owner.clone();
                // ContentObserver posts on PMS.H and ignores rejection after Looper quit.
                let _ = executor.execute_fallible(move || {
                    if let Some(owner) = owner.upgrade() {
                        for _uri in change.uris {
                            owner.update_constants().map_err(CallbackFailure::new)?;
                        }
                    }
                    Ok(())
                });
            })).map_err(PowerError::Settings)?;
        let service = native_framework::native_content_adapter::framework_content_service().map_err(PowerError::Context)?;
        let registration = self.construction.settings.register_power_manager_constants_observer(
            service, observer, self.construction.context.application_target_sdk()
                .map_err(PowerError::Environment)?).map_err(PowerError::Settings)?;
        *self.constants_observer.lock().unwrap_or_else(|error| error.into_inner()) = registration;
        self.update_constants()
    }

    fn update_constants(&self) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let raw = self.construction.settings.power_manager_constants().map_err(PowerError::Settings)?;
        // KeyValueListParser: last duplicate wins, String.trim removes only <= U+0020,
        // any malformed pair clears ALL values, and SimpleStringSplitter ignores a final comma.
        // The parser has no externally shared state; only this Constants field survives the read.
        let mut no_cached = true;
        for pair in raw.as_deref().unwrap_or("").split_terminator(',') {
            let (key, value) = match pair.split_once('=') {
                Some(pair) => pair,
                None => {
                    native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "PowerManagerService",
                        "Bad alarm manager settings: invalid key-value pair");
                    no_cached = true;
                    break;
                }
            };
            if key.trim_matches(|c| c <= '\u{20}') == "no_cached_wake_locks" {
                no_cached = value.trim_matches(|c| c <= '\u{20}').eq_ignore_ascii_case("true");
            }
        }
        self.state()?.no_cached_wake_locks = no_cached;
        // AOSP does not immediately recompute wake locks here; their existing consumer reads
        // this value at the original updateWakeLockDisabledStates boundary.
        Ok(())
    }

    fn read_configuration_locked(&self) -> Result<(), PowerError> {
        use crate::native_power::constructor_resources::r::*;
        use native_framework::native_handler_runtime::CallbackFailure;
        let context = &self.construction.context;
        let boolean = |id| context.context_boolean_classified(id)
            .map_err(|error| PowerError::Construction(CallbackFailure::new(error)));
        let integer = |id| context.context_integer_classified(id)
            .map_err(|error| PowerError::Construction(CallbackFailure::new(error)));
        // Commit after EACH original resource read. No data mutex spans a Resource call;
        // systemReady retains mLock, including partial state when a later read throws.
        let value = boolean(CONFIG_POWERDECOUPLEAUTOSUSPENDMODEFROMDISPLAY)?;
        self.state()?.decouple_hal_auto_suspend_from_display = value;
        let value = boolean(CONFIG_POWERDECOUPLEINTERACTIVEMODEFROMDISPLAY)?;
        self.state()?.decouple_hal_interactive_from_display = value;
        let value = boolean(CONFIG_UNPLUGTURNSONSCREEN)?;
        self.state()?.configuration.wake_up_when_plugged_or_unplugged = value;
        let value = boolean(CONFIG_ALLOWTHEATERMODEWAKEFROMUNPLUG)?;
        self.state()?.configuration.wake_up_when_plugged_in_theater_mode = value;
        let value = boolean(CONFIG_SUSPENDWHENSCREENOFFDUETOPROXIMITY)?;
        self.state()?.configuration.suspend_when_screen_off_due_to_proximity = value;
        let value = integer(CONFIG_ATTENTIVETIMEOUT)?;
        self.state()?.configuration.attentive_timeout = value;
        let value = integer(CONFIG_ATTENTIVEWARNINGDURATION)?;
        self.state()?.configuration.attentive_warning_duration = value;
        let value = boolean(CONFIG_DREAMSSUPPORTED)?;
        self.state()?.configuration.dreams_supported = value;
        let value = boolean(CONFIG_DREAMSENABLEDBYDEFAULT)?;
        self.state()?.configuration.dreams_enabled_by_default = value;
        let value = boolean(CONFIG_DREAMSACTIVATEDONSLEEPBYDEFAULT)?;
        self.state()?.configuration.dreams_activated_on_sleep_by_default = value;
        let value = boolean(CONFIG_DREAMSACTIVATEDONDOCKBYDEFAULT)?;
        self.state()?.configuration.dreams_activated_on_dock_by_default = value;
        let value = boolean(CONFIG_DREAMSENABLEDONBATTERY)?;
        self.state()?.configuration.dreams_enabled_on_battery = value;
        let value = integer(CONFIG_DREAMSBATTERYLEVELMINIMUMWHENPOWERED)?;
        self.state()?.configuration.dreams_battery_level_minimum_when_powered = value;
        let value = integer(CONFIG_DREAMSBATTERYLEVELMINIMUMWHENNOTPOWERED)?;
        self.state()?.configuration.dreams_battery_level_minimum_when_not_powered = value;
        let value = integer(CONFIG_DREAMSBATTERYLEVELDRAINCUTOFF)?;
        self.state()?.configuration.dreams_battery_level_drain_cutoff = value;
        let value = boolean(CONFIG_DREAMSDISABLEDBYAMBIENTMODESUPPRESSIONCONFIG)?;
        self.state()?.configuration.dreams_disabled_by_ambient_mode_suppression = value;
        let value = boolean(CONFIG_DOZEAFTERSCREENOFFBYDEFAULT)?;
        self.state()?.doze_after_screen_off = value;
        let value = integer(CONFIG_MINIMUMSCREENOFFTIMEOUT)?;
        self.state()?.configuration.minimum_screen_off_timeout = value;
        let value = integer(CONFIG_MAXIMUMSCREENDIMDURATION)?;
        self.state()?.configuration.maximum_screen_dim_duration = value;
        let value = context.context_fraction_classified(CONFIG_MAXIMUMSCREENDIMRATIO, 1, 1)
            .map_err(|error| PowerError::Construction(CallbackFailure::new(error)))?;
        self.state()?.configuration.maximum_screen_dim_ratio = value;
        let value = boolean(CONFIG_SUPPORTDOUBLETAPWAKE)?;
        self.state()?.configuration.supports_double_tap_wake = value;
        Ok(())
    }

    fn update_settings_locked(&self) -> Result<(), PowerError> {
        let settings = self.construction.settings.integers();
        let secure = |name, fallback| settings.secure_for_user(name, fallback, -2)
            .map_err(PowerError::LocalService);
        let global = |name, fallback| settings.global(name, fallback).map_err(PowerError::LocalService);
        let default = self.state()?.configuration.dreams_enabled_by_default;
        let value = secure("screensaver_enabled", i32::from(default))? != 0;
        self.state()?.settings.dreams_enabled = value;
        let default = self.state()?.configuration.dreams_activated_on_sleep_by_default;
        let value = secure("screensaver_activate_on_sleep", i32::from(default))? != 0;
        self.state()?.settings.dreams_activate_on_sleep = value;
        let default = self.state()?.configuration.dreams_activated_on_dock_by_default;
        let value = secure("screensaver_activate_on_dock", i32::from(default))? != 0;
        self.state()?.settings.dreams_activate_on_dock = value;
        let value = settings.system_for_user("screen_off_timeout", 15_000, -2).map_err(PowerError::LocalService)?;
        self.state()?.settings.screen_off_timeout = value;
        let value = secure("sleep_timeout", -1)?;
        self.state()?.settings.sleep_timeout = value;
        let default = self.state()?.configuration.attentive_timeout;
        let value = secure("attentive_timeout", default)?;
        self.state()?.settings.attentive_timeout = value;
        let value = global("stay_on_while_plugged_in", 1)?;
        self.state()?.stay_on_while_plugged_in = value;
        let value = global("theater_mode_on", 0)? == 1;
        self.state()?.settings.theater_mode_enabled = value;
        let value = self.ambient_display_configuration.always_on_enabled(-2, &settings)
            .map_err(PowerError::LocalService)?;
        self.state()?.settings.always_on_enabled = value;
        if self.state()?.configuration.supports_double_tap_wake {
            let enabled = secure("double_tap_to_wake", 0)? != 0;
            if enabled != self.state()?.settings.double_tap_wake_enabled {
                self.state()?.settings.double_tap_wake_enabled = enabled;
                self.native.set_power_mode(MODE_DOUBLE_TAP_TO_WAKE, enabled).map_err(PowerError::Environment)?;
            }
        }
        let retail = if native_framework::native_user_manager::is_device_in_demo_mode(&settings)
            .map_err(PowerError::LocalService)? { "1" } else { "0" };
        let previous = native_framework::native_system_properties::get("sys.retaildemo.enabled")
            .map_err(|error| PowerError::Construction(native_framework::native_handler_runtime::CallbackFailure::new(error)))?;
        // Missing/empty and Java null defaults are both unequal to these nonempty values.
        if previous != retail {
            native_framework::native_system_properties_values_owner::SystemProperties::set_str("sys.retaildemo.enabled", retail)
                .map_err(|error| PowerError::Construction(native_framework::native_handler_runtime::CallbackFailure::new(error)))?;
        }
        self.state()?.dirty |= DIRTY_SETTINGS;
        Ok(())
    }

    fn add_non_default_power_groups(&self) -> Result<(), PowerError> {
        let groups = self.display_manager()?.display_group_ids().map_err(PowerError::LocalService)?;
        for id in groups {
            if id == DEFAULT_DISPLAY_GROUP { continue; }
            if self.state()?.power_groups.contains_key(&id) {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "PowerManagerService",
                    &format!("Tried to add already existing group:{id}"));
                continue;
            }
            self.state()?.power_groups.insert(id, PowerGroupState::new(id, false, self.clock.uptime_millis()));
        }
        self.state()?.dirty |= DIRTY_DISPLAY_GROUP_WAKEFULNESS;
        Ok(())
    }

    fn update_device_config_locked(&self) -> Result<(), PowerError> {
        let value = self.device_config_provider.disable_screen_wake_locks_while_cached()
            .map_err(PowerError::Context)?;
        self.state()?.disable_screen_wake_locks_while_cached = value;
        Ok(())
    }

    fn on_display_group_event(&self, id: i32, event: i32) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        if event == 1 && id == DEFAULT_DISPLAY_GROUP {
            native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "PowerManagerService",
                &format!("Tried to remove default display group: {id}"), None);
            return Ok(());
        }
        let exists = self.state()?.power_groups.contains_key(&id);
        if (event == 0 && exists) || (event != 0 && !exists) {
            let message = match event {
                0 => "Tried to add already existing group:",
                1 => "Tried to remove non-existent group:",
                _ => "Tried to change non-existent group:",
            };
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "PowerManagerService", &format!("{message}{id}"));
            return Ok(());
        }
        if event == 0 {
            self.state()?.power_groups.insert(id,
                PowerGroupState::new(id, id == DEFAULT_DISPLAY_GROUP, self.clock.uptime_millis()));
        }
        let (old, new) = {
            let mut state = self.state()?;
            state.wakefulness_changing = true;
            state.dirty |= 1 << 1;
            if event == 1 { state.power_groups.remove(&id); }
            (state.wakefulness_raw, Self::recalculate_wakefulness(&state))
        };
        if event == 0 && new == Wakefulness::Awake {
            self.user_activity_no_update(id, self.clock.uptime_millis(), UserActivityEvent::Other, 0, SYSTEM_UID)?;
            let wakefulness = self.state()?.power_groups[&id].wakefulness;
            self.notifier()?.notify(NotifierEvent::WakefulnessStarted { group_id: id, wakefulness,
                reason: 10, event_time_millis: self.clock.uptime_millis() })?;
        } else if event == 1 {
            self.notifier()?.notify(NotifierEvent::GroupRemoved(id))?;
        }
        if old != new {
            let reason = match new {
                Wakefulness::Awake => if event == 0 { 10 } else { 11 },
                Wakefulness::Dozing => if event == 1 { 11 } else { 12 },
                _ => 0,
            };
            let package = self.construction.context.op_package_name().map_err(PowerError::Context)?;
            self.update_global_wakefulness(self.clock.uptime_millis(), reason, SYSTEM_UID,
                SYSTEM_UID, Some(&package), Some(&format!("groupId: {id}")))?;
        }
        self.state()?.dirty |= DIRTY_DISPLAY_GROUP_WAKEFULNESS;
        self.update_power_state()
    }

    fn recalculate_wakefulness(state: &PowerState) -> Wakefulness {
        let mut new = Wakefulness::Asleep;
        for group in state.power_groups.values() {
            match group.wakefulness {
                Wakefulness::Awake => return Wakefulness::Awake,
                Wakefulness::Dreaming => new = Wakefulness::Dreaming,
                Wakefulness::Dozing if new == Wakefulness::Asleep => new = Wakefulness::Dozing,
                _ => {}
            }
        }
        new
    }

    /// Original phase-600 incrementBootCount, under the same PMS mLock. Missing or malformed
    /// integers take the caught SettingNotFoundException value zero; provider failures escape.
    /// Settings.Global.putInt's false return is deliberately ignored by the original caller.
    pub fn third_party_apps_can_start(&self) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let count = self.construction.settings.integers().global("boot_count", 0)
            .map_err(PowerError::LocalService)?;
        let _ = self.construction.settings.put_global_i32("boot_count", count.wrapping_add(1))
            .map_err(PowerError::Settings)?;
        Ok(())
    }

    pub fn refresh_settings(&self) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        self.battery_saver_refresh_settings_locked()?;
        self.refresh_low_power_standby_settings()
    }

    fn read_battery_saver_settings(&self) -> Result<BatterySaverSettings, PowerError> {
        let dynamic_default = self.state()?.battery_saver.dynamic_default_disable_threshold;
        // BatterySaverStateMachine.refreshSettingsLocked has its own read order.
        // In particular DYNAMIC_ENABLED precedes the percentage threshold, not vice versa.
        let enabled = self.global_bool(SETTING_LOW_POWER_MODE, false)?;
        let sticky_enabled = self.global_bool(SETTING_LOW_POWER_MODE_STICKY, false)?;
        let dynamic_enabled = self.global_bool(SETTING_DYNAMIC_ENABLED, false)?;
        let trigger_level = self.global_i32(SETTING_LOW_POWER_TRIGGER, 0)?;
        let automatic_mode = self.global_i32(SETTING_AUTOMATIC_POWER_SAVE, 0)?;
        let dynamic_disable_threshold = self.global_i32(SETTING_DYNAMIC_THRESHOLD, dynamic_default)?;
        let sticky_auto_disable_enabled = self.global_bool(SETTING_STICKY_AUTO_DISABLE, true)?;
        let sticky_auto_disable_level = self.global_i32(SETTING_STICKY_AUTO_DISABLE_LEVEL, 90)?;
        Ok(BatterySaverSettings {
            enabled, sticky_enabled, trigger_level, sticky_auto_disable_enabled,
            sticky_auto_disable_level, automatic_mode, dynamic_enabled, dynamic_disable_threshold,
        })
    }

    fn refresh_low_power_standby_settings(&self) -> Result<(), PowerError> {
        if !self.low_power_standby.supported() { return Ok(()); }
        let lps_enabled = self.global_bool(
            SETTING_LOW_POWER_STANDBY_ENABLED,
            self.low_power_standby.enabled_by_default(),
        )?;
        let lps_maintenance = self.global_bool(SETTING_LOW_POWER_STANDBY_MAINTENANCE, false)?;
        let now = self.clock.elapsed_realtime_millis();
        let active_change = self.low_power_standby.update_settings(lps_enabled, lps_maintenance, now);
        if let Some(active) = active_change {
            self.apply_low_power_standby_active(active)?;
        }
        Ok(())
    }

    fn global_i32(&self, key: &str, default_value: i32) -> Result<i32, PowerError> {
        self.construction.settings.integers().global(key, default_value)
            .map_err(PowerError::LocalService)
    }

    fn global_bool(&self, key: &str, default_value: bool) -> Result<bool, PowerError> {
        Ok(self.global_i32(key, i32::from(default_value))? != 0)
    }

    fn apply_battery_saver_transition(
        &self, transition: Option<BatterySaverTransition>,
    ) -> Result<(), PowerError> {
        let Some(transition) = transition else { return Ok(()); };
        match transition {
            BatterySaverTransition::StateOnly(next) => {
                self.state()?.battery_saver.state = next;
            }
            BatterySaverTransition::StickyDisabled => {
                // PENDING_STICKY_ON commits OFF before the fallible sticky setting write.
                self.state()?.battery_saver.state = BatterySaverState::Off;
                self.battery_saver_set_sticky(false)?;
                self.battery_saver_show_notification(true)?;
            }
            BatterySaverTransition::Enable { enabled, reason, manual, next,
                hide_sticky, choose_sticky_after } => {
                let controller = self.state()?.battery_saver.controller();
                // Original enableBatterySaverLocked guards; the enclosing updateState still
                // performs its post-enable state assignment if this helper returns normally.
                let same = controller.is_full_enabled() == enabled;
                let blocked_by_power = if !same && enabled {
                    self.state()?.battery_saver.powered
                } else { false };
                if !same && !blocked_by_power {
                    self.state()?.battery_saver.settings.enabled = enabled;
                    self.construction.settings.put_global_i32(SETTING_LOW_POWER_MODE, i32::from(enabled))
                        .map_err(PowerError::Settings)?;
                    if manual {
                        let sticky = !self.state()?.battery_saver.sticky_behaviour_disabled && enabled;
                        self.battery_saver_set_sticky(sticky)?;
                    }
                    controller.enable_full(enabled, reason)?;
                    if reason == crate::native_power::battery_saver::REASON_DYNAMIC_POWER_SAVINGS_AUTOMATIC_ON
                        || reason == crate::native_power::battery_saver::REASON_PERCENTAGE_AUTOMATIC_ON {
                        self.battery_saver_show_notification(false)?;
                    } else if !enabled {
                        self.battery_saver_hide_notification(1992)?;
                    }
                }
                if hide_sticky { self.battery_saver_hide_notification(1993)?; }
                if choose_sticky_after {
                    let mut state = self.state()?;
                    let saver = &mut state.battery_saver;
                    saver.state = if saver.settings.sticky_enabled && !saver.sticky_behaviour_disabled {
                        BatterySaverState::PendingStickyOn
                    } else { BatterySaverState::Off };
                } else if let Some(next) = next {
                    self.state()?.battery_saver.state = next;
                }
            }
        }
        Ok(())
    }

    fn battery_saver_set_sticky(&self, sticky: bool) -> Result<(), PowerError> {
        self.state()?.battery_saver.settings.sticky_enabled = sticky;
        let _ = self.construction.settings.put_global_i32(SETTING_LOW_POWER_MODE_STICKY, i32::from(sticky))
            .map_err(PowerError::Settings)?;
        Ok(())
    }

    pub fn acquire_wake_lock(
        self: &Arc<Self>,
        caller: Caller,
        mut request: WakeLockRequest,
    ) -> Result<(), PowerError> {
        validate_wake_lock(request.flags, &request.tag)?;
        self.require_permission(&caller, Permission::WakeLock)?;
        if request.flags & DOZE_WAKE_LOCK != 0 {
            self.require_permission(&caller, Permission::DevicePower)?;
        }
        request.work_source = request.work_source.and_then(WorkSource::normalize);
        if request.work_source.is_some() {
            self.require_permission(&caller, Permission::UpdateDeviceStats)?;
        }
        let owner_uid = if request.flags & SYSTEM_WAKELOCK != 0 {
            self.require_permission(&caller, Permission::DevicePower)?;
            request
                .work_source
                .get_or_insert_with(WorkSource::default)
                .entries
                .insert(
                    0,
                    WorkSourceEntry {
                        uid: caller.uid,
                        package_name: Some(request.package_name.clone()),
                    },
                );
            unsafe { getuid() }
        } else {
            caller.uid
        };
        let owner_pid = if request.flags & SYSTEM_WAKELOCK != 0 {
            unsafe { getpid() }
        } else {
            caller.pid
        };

        // Original Binder boundary: validate/enforce/prepare attribution before identity clear.
        // This guard also restores identity for display/locking/Notifier failures below.
        let _identity = BinderCallingIdentity::clear();
        let _lock = self.main_lock.enter();
        if request.display_id != INVALID_DISPLAY {
            let info = if self.state()?.system_ready {
                self.display_manager()?.display_info(request.display_id)
                    .map_err(PowerError::LocalService)?
            } else { None };
            let Some(info) = info else {
                native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "PowerManagerService",
                    &format!("Tried to acquire wake lock for invalid display: {}", request.display_id), None);
                return Ok(());
            };
            if !info.has_access(owner_uid as i32).map_err(|error|
                PowerError::LocalService(native_framework::native_handler_runtime::CallbackFailure::new(error)))? {
                return Err(PowerError::Security("Caller does not have access to display".into()));
            }
        }
        let mut token = request.token.clone();
        let now = self.clock.uptime_millis();
        let (event, long_finished, is_new) = {
            let mut state = self.state()?;
            let ready = state.system_ready;
            if let Some(existing) = state.wake_locks.iter_mut().find(|lock| lock.request.token == token) {
                if existing.request.package_name != request.package_name
                    || existing.owner_uid != owner_uid
                    || existing.owner_pid != owner_pid
                {
                    return Err(PowerError::IllegalState(
                        "existing wake-lock owner or package changed".into(),
                    ));
                }
                let callback_same = match (
                    existing.request.callback.as_ref(),
                    request.callback.as_ref(),
                ) {
                    (None, None) => true,
                    (Some(old), Some(new)) => same_wake_lock_callback(old, new),
                    _ => false,
                };
                let same = existing.request.flags == request.flags
                    && existing.request.tag == request.tag
                    && WorkSource::optional_android_equals(existing.request.work_source.as_ref(), request.work_source.as_ref())
                    && callback_same;
                if same {
                    (None, None, false)
                } else {
                    let old = existing.info();
                    let notify = ready && existing.notified_acquired;
                    let long_finished = (notify && existing.notified_long)
                        .then(|| NotifierEvent::LongPartialWakeLockFinished(old.clone()));
                    existing.request = request;
                    existing.acquire_time_millis = now;
                    existing.notified_long = false;
                    let new = existing.info();
                    (
                        notify.then_some(NotifierEvent::WakeLockChanging { old, new }),
                        long_finished,
                        false,
                    )
                }
            } else {
                // AOSP increments the UidState before constructing/linking the WakeLock;
                // a failed constructor does not roll that mutation back.
                let uid_state = state.uid_states.entry(owner_uid)
                    .or_insert_with(|| Arc::new(Mutex::new(UidState::default()))).clone();
                {
                    let mut fields = uid_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.wake_lock_count = fields.wake_lock_count.wrapping_add(1);
                }
                drop(state);
                let identity = Arc::new(());
                let callback_identity = identity.clone();
                let weak = Arc::downgrade(self);
                let dead_token = token.downgrade();
                let death = Arc::new_cyclic(|recipient: &Weak<BinderDeathRecipient>| {
                    let recipient = recipient.clone();
                    BinderDeathRecipient::new(move |_| {
                        let Some(token) = dead_token.promote() else { return Ok(()); };
                        // Original binderDied unlinks before taking the PMS monitor. No
                        // callback captures a strong Binder/recipient/PMS back edge.
                        if let Some(recipient) = recipient.upgrade() {
                            unlink_wake_lock(&recipient, &token);
                        }
                        if let Some(authority) = weak.upgrade() {
                            authority.wake_lock_binder_died(&token, &callback_identity)
                                .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)?;
                        }
                        Ok(())
                    })
                });
                if let Err(error) = death.link(&token) {
                    if error.is_remote_failure() {
                        return Err(PowerError::IllegalArgument("Wakelock.mLock is already dead.".into()));
                    }
                    return Err(PowerError::DeathLink(error));
                }
                let mut state = self.state()?;
                let disabled = Self::wake_lock_disabled_update(&state, owner_uid,
                    &uid_state, request.flags).unwrap_or(false);
                let notify = state.system_ready && !disabled;
                let record = WakeLockRecord {
                    request,
                    owner_uid,
                    owner_pid,
                    uid_state,
                    disabled,
                    acquire_time_millis: now,
                    notified_acquired: notify,
                    notified_long: false,
                    identity,
                    death,
                };
                let info = record.info();
                state.wake_locks.push(record);
                let event = notify.then_some(NotifierEvent::WakeLockAcquired(info));
                (event, None, true)
            }
        };
        let notified_change = event.is_some();
        if !is_new {
            if let Some(event) = event.clone() {
                self.notifier()?
                    .notify(event)?;
            }
            if let Some(event) = long_finished {
                self.notifier()?
                    .notify(event)?;
            }
        }
        self.apply_acquire_causes_wakeup(&token)?;
        self.state()?.dirty |= DIRTY_WAKE_LOCKS;
        self.update_power_state()?;
        if is_new {
            if let Some(event) = event {
                match event {
                    NotifierEvent::WakeLockAcquired(info) =>
                        self.notifier()?.on_wake_lock_acquired(&info)?,
                    event => self.notifier()?.notify(event)?,
                }
            }
        }
        if notified_change {
            let now = self.clock.uptime_millis();
            let mut state = self.state()?;
            let partial = if let Some(record) = state.wake_locks.iter_mut().find(|lock| lock.request.token == token) {
                if record.notified_acquired && !record.disabled {
                    record.acquire_time_millis = now;
                    (record.request.flags & WAKE_LOCK_LEVEL_MASK == PARTIAL_WAKE_LOCK)
                        .then_some(record.acquire_time_millis)
                } else { None }
            } else { None };
            if let Some(acquire_time) = partial {
                if state.notify_long_scheduled == 0 {
                    drop(state);
                    self.enqueue_long_check(acquire_time.wrapping_add(LONG_WAKE_LOCK_MILLIS))?;
                }
            }
        }
        Ok(())
    }

    fn apply_acquire_causes_wakeup(
        &self,
        token: &SpIBinder,
    ) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let (display_id, tag, op_uid, op_pid, package) = {
            let state = self.state()?;
            let Some(record) = state.wake_locks.iter().find(|lock| lock.request.token == *token) else {
                return Ok(());
            };
            if record.request.flags & ACQUIRE_CAUSES_WAKEUP == 0
                || !is_screen_lock(record.request.flags)
            {
                return Ok(());
            }
            // PMS attributes the permission check AND the wake to the initiating work source,
            // not the lock owner or the last node executing the chain. A null chain tag stays
            // null; isAcquireCausesWakeupFlagAllowed rejects it after resolving the display.
            let (uid, pid, package) = match record.request.work_source.as_ref().filter(|s| !s.is_empty()) {
                Some(source) => {
                    if let Some(node) = source.chains.iter().find_map(|chain| chain.first()) {
                        (node.uid, -1, node.tag)
                    } else {
                        // Empty-chain-only screen-wakeup attribution is still an unfinished
                        // consumer edge, never a grant using the lock owner. Alarm's partial
                        // wakelock does not enter ACQUIRE_CAUSES_WAKEUP.
                        let entry = source.entries.first().ok_or(PowerError::NotReady(
                            "WorkSource empty-chain backing-array semantics"))?;
                        (entry.uid, -1, Some(entry.package_name.as_ref()
                            .unwrap_or(&record.request.package_name).clone()))
                    }
                }
                None => (record.owner_uid, record.owner_pid, Some(record.request.package_name.clone())),
            };
            (record.request.display_id, record.request.tag.clone(), uid, pid, package)
        };
        let group_id = if !self.state()?.system_ready || display_id == INVALID_DISPLAY {
            INVALID_DISPLAY_GROUP
        } else {
            let Some(info) = self.display_manager()?.display_info(display_id)
                .map_err(PowerError::LocalService)? else { return Ok(()); };
            info.display_group_id
        };
        let Some(package) = package else { return Ok(()); };
        let allowed = self.is_acquire_causes_wakeup_allowed(op_uid, op_pid, &package)?;
        if allowed {
            self.wake_groups(
                group_id,
                self.clock.uptime_millis(),
                WakeReason::Application,
                Some(&tag),
                op_uid,
                Some(&package),
            )?;
        }
        Ok(())
    }

    // Original PermissionCheckerWrapper, CompatChanges and PowerProperties order. No grant
    // is supplied by the host; Context retains its original shared checker/attribution state.
    fn is_acquire_causes_wakeup_allowed(&self, uid: u32, pid: i32, package: &str)
        -> Result<bool, PowerError> {
        const TAG: &str = "PowerManagerService";
        if self.construction.context.check_permission_for_data_delivery(
            "android.permission.TURN_SCREEN_ON", pid, uid as i32, Some(package),
            Some(&format!("ACQUIRE_CAUSES_WAKEUP for {package}"))).map_err(PowerError::Context)? == 0 {
            native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, TAG,
                &format!("Allowing device wake-up from app {package}"));
            return Ok(true);
        }
        fn property(name: &str) -> Result<bool, PowerError> {
            let value = native_framework::native_system_properties::get(name)
                .map_err(|error| PowerError::Environment(error.to_string()))?;
            // Generated sysprop Boolean accepts only 1/0/true/false, default false.
            Ok(value == "1" || value.eq_ignore_ascii_case("true"))
        }
        if !native_framework::native_compat_changes_client::is_change_enabled_by_uid(216_114_297, uid as i32)
            .map_err(PowerError::Context)?
            && !property("ro.power.waive_target_sdk_check_for_turn_screen_on")? {
            native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM, TAG,
                &format!("Allowing device wake-up without android.permission.TURN_SCREEN_ON for {package}"));
            return Ok(true);
        }
        if property("debug.power.permissionless_turn_screen_on")? {
            native_framework::native_log_output::debug_record(native_framework::native_log_output::SYSTEM, TAG,
                "Device wake-up allowed by debug.power.permissionless_turn_screen_on");
            return Ok(true);
        }
        native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, TAG,
            &format!("Not allowing device wake-up for {package}"));
        Ok(false)
    }

    pub fn release_wake_lock(
        &self,
        caller: &Caller,
        token: &SpIBinder,
        flags: u32,
    ) -> Result<(), PowerError> {
        self.require_permission(caller, Permission::WakeLock)?;
        let _identity = BinderCallingIdentity::clear();
        self.remove_wake_lock(token, flags, None)
    }

    fn wake_lock_binder_died(&self, token: &SpIBinder, identity: &Arc<()>) -> Result<(), PowerError> {
        self.remove_wake_lock(token, 0, Some(identity))
    }

    fn remove_wake_lock(
        &self,
        token: &SpIBinder,
        flags: u32,
        dead_identity: Option<&Arc<()>>,
    ) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let identity = {
            let mut state = self.state()?;
            let Some(record) = state.wake_locks.iter().find(|lock| match dead_identity {
                Some(identity) => Arc::ptr_eq(&lock.identity, identity),
                None => lock.request.token == *token,
            }) else { return Ok(()); };
            let identity = record.identity.clone();
            let death = record.death.clone();
            if dead_identity.is_none() {
                if flags & RELEASE_FLAG_WAIT_FOR_NO_PROXIMITY != 0 {
                    state.request_wait_for_negative_proximity = true;
                }
                // No Rust storage borrow crosses unlink/WTF; original mLock remains held.
                drop(state);
                unlink_wake_lock(&death, token);
            }
            identity
        };
        let (events, on_after_release, owner_uid, _record) = {
            let mut state = self.state()?;
            let Some(index) = state.wake_locks.iter().position(|lock| Arc::ptr_eq(&lock.identity, &identity)) else {
                return Ok(());
            };
            let mut record = state.wake_locks.remove(index);
            if dead_identity.is_none() { record.disabled = true; }
            let remove_uid = {
                let mut uid = record.uid_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                uid.wake_lock_count = uid.wake_lock_count.wrapping_sub(1);
                uid.wake_lock_count <= 0 && uid.proc_state == PROCESS_STATE_NONEXISTENT
            };
            if remove_uid {
                // Original SparseArray.remove uses mUid, even if a later record replaced it.
                state.uid_states.remove(&record.owner_uid);
            }
            let mut events = Vec::new();
            if record.notified_acquired {
                events.push(NotifierEvent::WakeLockReleased(record.info()));
            }
            if record.notified_long {
                events.push(NotifierEvent::LongPartialWakeLockFinished(record.info()));
            }
            (
                events,
                record.request.flags & ON_AFTER_RELEASE != 0
                    && is_screen_lock(record.request.flags),
                record.owner_uid,
                record,
            )
        };
        for event in events {
            match event {
                NotifierEvent::WakeLockReleased(info) =>
                    self.notifier()?.on_wake_lock_released(&info)?,
                event => self.notifier()?.notify(event)?,
            }
        }
        self.state()?.dirty |= DIRTY_WAKE_LOCKS;
        self.update_power_state()?;
        if on_after_release {
            self.user_activity_internal(
                INVALID_DISPLAY,
                self.clock.uptime_millis(),
                UserActivityEvent::Other,
                USER_ACTIVITY_FLAG_NO_CHANGE_LIGHTS,
                owner_uid,
            )?;
        }
        Ok(())
    }

    pub fn update_wake_lock_work_source(
        &self,
        caller: &Caller,
        token: &SpIBinder,
        work_source: Option<WorkSource>,
        history_tag: Option<String>,
    ) -> Result<(), PowerError> {
        self.require_permission(caller, Permission::WakeLock)?;
        let work_source = work_source.and_then(WorkSource::normalize);
        if work_source.is_some() {
            self.require_permission(caller, Permission::UpdateDeviceStats)?;
        }
        let _identity = BinderCallingIdentity::clear();
        let _lock = self.main_lock.enter();
        let (event, identity) = {
            let state = self.state()?;
            let ready = state.system_ready;
            let record = state.wake_locks.iter().find(|lock| lock.request.token == *token).ok_or_else(|| {
                PowerError::IllegalArgument(format!(
                    "wake lock not active for uid {}",
                    caller.uid
                ))
            })?;
            if WorkSource::optional_android_equals(record.request.work_source.as_ref(), work_source.as_ref()) {
                return Ok(());
            }
            let old = record.info();
            // updateWakeLockWorkSourceInternal passes a null NEW callback to Notifier,
            // without replacing the callback retained by the WakeLock itself.
            let mut new = old.clone();
            new.work_source = work_source.clone();
            new.history_tag = history_tag.clone();
            new.callback = None;
            ((ready && record.notified_acquired).then_some(
                NotifierEvent::WakeLockChanging { old, new }), Arc::clone(&record.identity))
        };
        if let Some(NotifierEvent::WakeLockChanging { old, new }) = event {
            // PMS calls Notifier before mutating its WakeLock. On a non-RemoteException
            // failure, the old attribution remains installed even if BSS saw a prefix.
            self.notifier()?.on_wake_lock_changing(&old, &new)?;
        }
        let mut state = self.state()?;
        if let Some(record) = state.wake_locks.iter_mut()
            .find(|lock| Arc::ptr_eq(&lock.identity, &identity)) {
            record.request.work_source = work_source;
            record.request.history_tag = history_tag;
        }
        Ok(())
    }

    pub fn update_wake_lock_callback(
        &self,
        caller: &Caller,
        token: &SpIBinder,
        callback: Option<SpIBinder>,
    ) -> Result<(), PowerError> {
        self.require_permission(caller, Permission::WakeLock)?;
        let _lock = self.main_lock.enter();
        let event = {
            let mut state = self.state()?;
            let ready = state.system_ready;
            let record = state.wake_locks.iter_mut().find(|lock| lock.request.token == *token).ok_or_else(|| {
                PowerError::IllegalArgument(format!(
                    "wake lock not active for uid {}",
                    caller.uid
                ))
            })?;
            let same = match (record.request.callback.as_ref(), callback.as_ref()) {
                (None, None) => true,
                (Some(old), Some(new)) => same_wake_lock_callback(old, new),
                _ => false,
            };
            if same {
                return Ok(());
            }
            let old = record.info();
            record.request.callback = callback;
            (ready && record.notified_acquired).then(|| NotifierEvent::WakeLockChanging {
                old, new: record.info(),
            })
        };
        if let Some(event) = event {
            self.notifier()?.notify(event)?;
        }
        Ok(())
    }

    pub fn is_wake_lock_level_supported(&self, level: u32) -> Result<bool, PowerError> {
        Ok(match level {
            PARTIAL_WAKE_LOCK
            | SCREEN_DIM_WAKE_LOCK
            | SCREEN_BRIGHT_WAKE_LOCK
            | FULL_WAKE_LOCK
            | DOZE_WAKE_LOCK
            | DRAW_WAKE_LOCK => true,
            PROXIMITY_SCREEN_OFF_WAKE_LOCK => self
                .display_manager()?
                .proximity_sensor_available()
                .map_err(PowerError::LocalService)?,
            _ => false,
        })
    }

    fn wake_lock_disabled_update(state: &PowerState, uid: u32,
        uid_state: &Arc<Mutex<UidState>>, flags: u32) -> Option<bool> {
        let app_id = uid % PER_USER_RANGE;
        let uid_state = *uid_state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let level = flags & WAKE_LOCK_LEVEL_MASK;
        if level == PARTIAL_WAKE_LOCK {
            if app_id < FIRST_APPLICATION_UID { return Some(false); }
            if state.no_cached_wake_locks && (state.force_suspend_active || (!uid_state.active
                && uid_state.proc_state != PROCESS_STATE_NONEXISTENT
                && uid_state.proc_state > PROCESS_STATE_RECEIVER)) {
                return Some(true);
            }
            if state.device_idle
                && !state.device_idle_whitelist.contains(&(app_id as i32))
                && !state.device_idle_temp_whitelist.contains(&(app_id as i32))
                && uid_state.proc_state != PROCESS_STATE_NONEXISTENT
                && uid_state.proc_state > PROCESS_STATE_BOUND_FOREGROUND_SERVICE
            {
                return Some(true);
            }
            if state.low_power_standby_active
                && state.low_power_standby_allowlist.binary_search(&uid).is_err()
                && uid_state.proc_state != PROCESS_STATE_NONEXISTENT
                && uid_state.proc_state > PROCESS_STATE_BOUND_TOP
            {
                return Some(true);
            }
            return Some(false);
        }
        if state.disable_screen_wake_locks_while_cached
            && matches!(level, SCREEN_DIM_WAKE_LOCK | SCREEN_BRIGHT_WAKE_LOCK | FULL_WAKE_LOCK) {
            return Some(state.no_cached_wake_locks && app_id >= FIRST_APPLICATION_UID
                && !uid_state.active && uid_state.proc_state != PROCESS_STATE_NONEXISTENT
                && uid_state.proc_state >= PROCESS_STATE_TOP_SLEEPING);
        }
        // Original false return means 'unchanged', NOT 'set disabled=false'. In particular,
        // switching the feature off does not itself reenable an already-disabled screen lock.
        None
    }

    fn update_wake_lock_disabled_states(&self) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let mut changed = false;
        let count = self.state()?.wake_locks.len();
        for index in 0..count {
            let notification = {
                let mut state = self.state()?;
                let (owner_uid, uid_state, flags, old_disabled) = {
                    let record = state.wake_locks.get(index).ok_or_else(||
                        PowerError::Environment("Power wake-lock list index changed during notification".into()))?;
                    (record.owner_uid, record.uid_state.clone(), record.request.flags, record.disabled)
                };
                let Some(disabled) = Self::wake_lock_disabled_update(&state, owner_uid,
                    &uid_state, flags) else { continue; };
                if disabled == old_disabled { continue; }
                changed = true;
                let ready = state.system_ready;
                let record = &mut state.wake_locks[index];
                record.disabled = disabled;
                if !ready { None }
                else if disabled && record.notified_acquired {
                    record.notified_acquired = false;
                    record.acquire_time_millis = 0;
                    Some((record.identity.clone(), disabled, NotifierEvent::WakeLockReleased(record.info())))
                } else if !disabled {
                    record.notified_acquired = true;
                    Some((record.identity.clone(), disabled, NotifierEvent::WakeLockAcquired(record.info())))
                } else { None }
            };
            let Some((identity, disabled, event)) = notification else { continue; };
            // Original notifies EACH record before inspecting the next one. A failure stops
            // immediately, before long-finished/timer state or any later record is changed.
            self.notifier()?.notify(event)?;
            let mut state = self.state()?;
            let record = state.wake_locks.iter_mut().find(|record| Arc::ptr_eq(&record.identity, &identity))
                .ok_or(PowerError::NotReady("WakeLock retained-object lifetime after reentrant removal"))?;
            if disabled {
                let long_finished = if record.notified_long {
                    record.notified_long = false;
                    Some(NotifierEvent::LongPartialWakeLockFinished(record.info()))
                } else { None };
                drop(state);
                if let Some(event) = long_finished {
                    self.notifier()?.notify(event)?;
                }
            } else {
                let now = self.clock.uptime_millis();
                record.acquire_time_millis = now;
                let partial = record.request.flags & WAKE_LOCK_LEVEL_MASK == PARTIAL_WAKE_LOCK;
                let schedule = partial && state.notify_long_scheduled == 0;
                drop(state);
                if schedule {
                    self.enqueue_long_check(now.wrapping_add(LONG_WAKE_LOCK_MILLIS))?;
                }
            }
        }
        if changed {
            // No changed wake lock means no Notifier lookup, dirty bit or power update.
            // In particular, early LocalService callbacks with an empty list need no
            // systemReady dependencies. AOSP does not reject those callbacks as NotReady.
            self.state()?.dirty |= DIRTY_WAKE_LOCKS;
            self.update_power_state()?;
        }
        Ok(())
    }

    fn enqueue_long_check(
        &self,
        uptime_millis: i64,
    ) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        self.state()?.notify_long_scheduled = uptime_millis;
        self.power_handler.enqueue_long_check(self.self_reference.upgrade()
            .ok_or(PowerError::NotReady("PMS Handler owner lifetime"))?, uptime_millis)
    }

    pub fn check_long_wake_locks(self: &Arc<Self>) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let now = self.clock.uptime_millis();
        let count = {
            let mut state = self.state()?;
            state.notify_long_dispatched = now;
            state.wake_locks.len()
        };
        let when = now.wrapping_sub(LONG_WAKE_LOCK_MILLIS);
        let mut next = i64::MAX;
        // AOSP captures the length, not a snapshot of the records. A synchronous
        // notifier may reenter mLock; the next iteration reads the current list.
        for index in 0..count {
            let event = {
                let mut state = self.state()?;
                let ready = state.system_ready;
                let record = state.wake_locks.get_mut(index).ok_or_else(|| {
                    PowerError::Environment(format!(
                        "PowerManagerService.checkForLongWakeLocks: index {index} out of bounds"))
                })?;
                if !record.notified_acquired
                    || record.request.flags & WAKE_LOCK_LEVEL_MASK != PARTIAL_WAKE_LOCK
                    || record.notified_long
                {
                    continue;
                }
                if record.acquire_time_millis < when {
                    if ready && !record.disabled {
                        record.notified_long = true;
                        Some(NotifierEvent::LongPartialWakeLockStarted(record.info()))
                    } else {
                        None
                    }
                } else {
                    next = next.min(record.acquire_time_millis.wrapping_add(LONG_WAKE_LOCK_MILLIS));
                    None
                }
            };
            if let Some(event) = event {
                // Keep the original mLock, but no Rust data borrow, across Notifier.
                self.notifier()?.notify(event)?;
            }
        }
        self.state()?.notify_long_scheduled = 0;
        self.power_handler.remove_long_checks();
        if next != i64::MAX {
            self.state()?.notify_long_next_check = next;
            self.enqueue_long_check(next)?;
        } else {
            self.state()?.notify_long_next_check = 0;
        }
        Ok(())
    }

    fn update_power_state(&self) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        {
            let state = self.state()?;
            if !state.system_ready || state.dirty == 0 || state.update_in_progress { return Ok(()); }
        }
        unsafe { native_power_update_state_trace_begin() };
        self.state()?.update_in_progress = true;
        let _finally = PowerUpdateGuard(self);
        // mDirty is reread before each original phase-0 call; earlier calls can add bits.
        self.update_is_powered_locked()?;
        self.update_stay_on_locked()?;
        self.update_screen_brightness_boost_locked()?;
        let now = self.clock.uptime_millis();
        let mut dirty_phase2 = 0;
        loop {
            let dirty = { let mut state = self.state()?; let dirty = state.dirty; state.dirty = 0; dirty };
            dirty_phase2 |= dirty;
            self.update_wake_lock_summary_locked(dirty)?;
            self.update_user_activity_summary_locked(now, dirty)?;
            self.update_attentive_state_locked(now, dirty)?;
            if !self.update_wakefulness_locked(dirty)? { break; }
        }
        self.update_profiles_locked(now)?;
        let became_ready = self.update_power_groups_locked(dirty_phase2)?;
        self.update_dream_locked(dirty_phase2, became_ready)?;
        self.finish_wakefulness_change_locked()?;
        self.update_suspend_blockers_locked()
    }

    fn all_power_groups_ready(state: &PowerState) -> bool {
        state.power_groups.values().all(|group| group.ready)
    }

    fn update_power_groups_locked(&self, dirty: u32) -> Result<bool, PowerError> {
        let old_ready = Self::all_power_groups_ready(&*self.state()?);
        if dirty & (DIRTY_WAKE_LOCKS | DIRTY_USER_ACTIVITY | DIRTY_WAKEFULNESS
            | DIRTY_ACTUAL_DISPLAY_POWER_STATE_UPDATED | DIRTY_BOOT_COMPLETED | DIRTY_SETTINGS
            | DIRTY_SCREEN_BRIGHTNESS_BOOST | DIRTY_QUIESCENT | DIRTY_DISPLAY_GROUP_WAKEFULNESS) != 0 {
            if dirty & DIRTY_QUIESCENT != 0 {
                if Self::all_power_groups_ready(&*self.state()?) { crate::native_power::quiescent::clear(); }
                else { self.state()?.dirty |= DIRTY_QUIESCENT; }
            }
            let groups = self.state()?.power_groups.keys().copied().collect::<Vec<_>>();
            for id in groups {
                let (brightness, proximity, boost, doze_state, doze_brightness, draw_override) = {
                    let state = self.state()?;
                    let brightness = if !state.boot_completed { self.brightness_constraints[2] }
                        else { state.screen_brightness_override.filter(|b| (0.0..=1.0).contains(b)).unwrap_or(f32::NAN) };
                    (brightness, state.power_groups[&DEFAULT_DISPLAY_GROUP].wake_lock_summary & WAKE_PROXIMITY != 0,
                        state.screen_brightness_boosted, state.doze_screen_state, state.doze_screen_brightness_float,
                        state.draw_wake_lock_override)
                };
                let saver = self.battery_saver_controller.policy().power_save_state(7);
                let (request, wait) = {
                    let mut state = self.state()?;
                    let (doze_after, boot, boost_in_progress, wait) = (state.doze_after_screen_off,
                        state.boot_completed, state.screen_brightness_boosted, state.request_wait_for_negative_proximity);
                    let group = state.power_groups.get_mut(&id).unwrap();
                    let policy = group.desired_screen_policy(crate::native_power::quiescent::get(), doze_after, boot, boost_in_progress);
                    let request = &mut group.display_power_request;
                    request.policy = policy as i32;
                    request.screen_brightness_override = brightness;
                    request.use_proximity_sensor = proximity;
                    request.boost_screen_brightness = boost;
                    if policy == DisplayPowerPolicy::Doze {
                        request.doze_screen_state = doze_state;
                        if group.wake_lock_summary & WAKE_DRAW != 0 && !draw_override {
                            if request.doze_screen_state == 4 { request.doze_screen_state = 3; }
                            if request.doze_screen_state == 6 { request.doze_screen_state = 2; }
                        }
                        request.doze_screen_brightness = doze_brightness;
                    } else { request.doze_screen_state = 0; request.doze_screen_brightness = f32::NAN; }
                    request.low_power_mode = saver.battery_saver_enabled();
                    request.screen_low_power_brightness_factor = saver.brightness_factor();
                    (*request, wait)
                };
                // Group request commits before DMS; notify policy before committing ready.
                let ready = self.display_manager()?.request_power_state(id, &request, wait).map_err(PowerError::LocalService)?;
                self.notifier()?.on_screen_policy_update(id, request.policy)?;
                let power_on_time = {
                    let mut state = self.state()?;
                    let group = state.power_groups.get_mut(&id).unwrap();
                    let finished = ready && !group.ready && group.powering_on
                        && group.wakefulness == Wakefulness::Awake;
                    group.ready = ready;
                    if finished {
                        group.powering_on = false;
                        Some(group.last_wake_time_millis)
                    } else {
                        None
                    }
                };
                if let Some(started) = power_on_time {
                    native_latency_tracker_platform::get_instance()
                        .and_then(|tracker| tracker.on_action_end(ACTION_TURN_ON_SCREEN))
                        .map_err(PowerError::LocalService)?;
                    native_trace_client::async_trace_end(TRACE_POWER, Some(TRACE_SCREEN_ON), id);
                    let latency = self.clock.uptime_millis().wrapping_sub(started) as i32;
                    if latency >= SCREEN_ON_LATENCY_WARNING_MS {
                        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                            "PowerManagerService", &format!("Screen on took {latency} ms"));
                    }
                }
            }
            self.state()?.request_wait_for_negative_proximity = false;
        }
        Ok(Self::all_power_groups_ready(&*self.state()?) && !old_ready)
    }

    fn update_dream_locked(&self, dirty: u32, became_ready: bool) -> Result<(), PowerError> {
        if dirty & (DIRTY_WAKEFULNESS | DIRTY_USER_ACTIVITY | DIRTY_ACTUAL_DISPLAY_POWER_STATE_UPDATED
            | DIRTY_ATTENTIVE | DIRTY_WAKE_LOCKS | DIRTY_BOOT_COMPLETED | DIRTY_SETTINGS | DIRTY_IS_POWERED
            | DIRTY_STAY_ON | DIRTY_PROXIMITY_POSITIVE | DIRTY_BATTERY_STATE) == 0 && !became_ready { return Ok(()); }
        let groups = {
            let mut state = self.state()?;
            if !Self::all_power_groups_ready(&state) || state.sandman_scheduled { return Ok(()); }
            state.sandman_scheduled = true;
            state.power_groups.values().filter(|group| group.supports_sandman).map(|group| group.group_id).collect::<Vec<_>>()
        };
        for group in groups {
            self.power_handler.enqueue_sandman(self.self_reference.upgrade()
                .ok_or(PowerError::NotReady("PMS lifetime"))?, group, self.clock.uptime_millis())?;
        }
        Ok(())
    }

    pub(in crate::native_power) fn handle_sandman(&self, id: i32) -> Result<(), PowerError> {
        let (wakefulness, start_dreaming) = {
            let _lock = self.main_lock.enter();
            let mut state = self.state()?;
            state.sandman_scheduled = false;
            let Some(group) = state.power_groups.get(&id) else { return Ok(()); };
            let wakefulness = group.wakefulness;
            let start_dreaming = if group.sandman_summoned && group.ready {
                let start = Self::can_dream(&state, group)
                    || (group.supports_sandman && wakefulness == Wakefulness::Dozing);
                state.power_groups.get_mut(&id).expect("retained PowerGroup").sandman_summoned = false;
                start
            } else { false };
            (wakefulness, start_dreaming)
        };
        // Original DreamManager calls outside mLock, on the Power Handler only.
        let dream = self.dream_manager.read().unwrap_or_else(|error| error.into_inner()).clone();
        if let Some(manager) = dream.as_ref().filter(|_| start_dreaming) {
            manager.stop_dream(false, "power manager request before starting dream")
                .map_err(PowerError::LocalService)?;
            manager.start_dream(wakefulness == Wakefulness::Dozing, "power manager request")
                .map_err(PowerError::LocalService)?;
        }
        let is_dreaming = dream.as_ref().map_or(false, |manager| manager.is_dreaming());
        // Storage synchronization only; no Android mLock added around this original write.
        self.state.lock().unwrap_or_else(|error| error.into_inner()).doze_start_in_progress = false;
        {
            let _lock = self.main_lock.enter();
            let mut state = self.state()?;
            let Some(group) = state.power_groups.get(&id) else { return Ok(()); };
            if group.sandman_summoned || group.wakefulness != wakefulness { return Ok(()); }
            let now = self.clock.uptime_millis();
            if wakefulness == Wakefulness::Dreaming {
                let kept_awake = Self::being_kept_awake(&state, group);
                let bed_time = Self::is_bed_time(&state, group, now);
                let attentive = Self::attentive_expired(&state, group, now);
                let can_continue = is_dreaming && Self::can_dream(&state, group);
                let cutoff = state.configuration.dreams_battery_level_drain_cutoff;
                if start_dreaming && is_dreaming {
                    state.dreams_battery_level_drain = 0;
                    native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
                        "PowerManagerService", "Dreaming...");
                }
                if can_continue && (cutoff < 0 || state.dreams_battery_level_drain <= cutoff || kept_awake) {
                    return Ok(());
                }
                drop(state);
                if bed_time {
                    if attentive { self.sleep_power_group(id, now, SleepReason::Timeout, SYSTEM_UID)?; }
                    else { self.doze_power_group(id, now, SleepReason::Timeout, SYSTEM_UID)?; }
                } else {
                    let package = self.construction.context.package_name();
                    self.wake_groups(id, now, WakeReason::DreamFinished, Some("android.server.power:DREAM_FINISHED"),
                        SYSTEM_UID, Some(&package))?;
                }
            } else if wakefulness == Wakefulness::Dozing {
                if is_dreaming {
                    if start_dreaming {
                        state.dreams_battery_level_drain = 0;
                        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
                            "PowerManagerService", "Dozing...");
                    }
                    return Ok(());
                }
                drop(state);
                self.sleep_power_group(id, now, SleepReason::Timeout, SYSTEM_UID)?;
            }
        }
        if is_dreaming { dream.unwrap().stop_dream(false, "power manager request").map_err(PowerError::LocalService)?; }
        Ok(())
    }

    fn can_dream(state: &PowerState, group: &PowerGroupState) -> bool {
        let configuration = &state.configuration;
        let suppressed = configuration.dreams_disabled_by_ambient_mode_suppression
            && !state.ambient_display_suppressions.is_empty();
        if !state.boot_completed || suppressed || state.wakefulness_raw != Wakefulness::Dreaming
            || !configuration.dreams_supported || !state.settings.dreams_enabled
            || !matches!(group.display_power_request.policy, 2 | 3)
            || group.user_activity_summary & (ACTIVITY_BRIGHT | ACTIVITY_DIM | ACTIVITY_DREAM) == 0 {
            return false;
        }
        if Self::being_kept_awake(state, group) { return true; }
        let battery = &state.battery_status;
        if !battery.powered && !configuration.dreams_enabled_on_battery { return false; }
        let minimum = if battery.powered { configuration.dreams_battery_level_minimum_when_powered }
            else { configuration.dreams_battery_level_minimum_when_not_powered };
        minimum < 0 || battery.level >= minimum
    }

    fn finish_wakefulness_change_locked(&self) -> Result<(), PowerError> {
        {
            let mut state = self.state()?;
            if !state.wakefulness_changing || !Self::all_power_groups_ready(&state) { return Ok(()); }
            if state.wakefulness_raw == Wakefulness::Dozing && state.wake_lock_summary & WAKE_DOZE == 0 { return Ok(()); }
            state.doze_start_in_progress = false;
            if matches!(state.wakefulness_raw, Wakefulness::Dozing | Wakefulness::Asleep) {
                let saved = state.overridden_timeout.wrapping_sub(self.clock.uptime_millis());
                if saved >= 0 { unsafe { native_power_soft_sleep_requested(saved) }; state.overridden_timeout = -1; }
            }
            state.wakefulness_changing = false;
        }
        self.notifier()?.notify(NotifierEvent::WakefulnessFinished)
    }

    fn update_suspend_blockers_locked(&self) -> Result<(), PowerError> {
        let (need_wake, need_display, interactive) = {
            let state = self.state()?;
            let need_display = !Self::all_power_groups_ready(&state) || state.screen_brightness_boosted
                || (state.wakefulness_raw == Wakefulness::Dozing && state.doze_start_in_progress)
                || state.power_groups.values().any(|group| {
                    let request = &group.display_power_request;
                    (request.is_bright_or_dim() && (!request.use_proximity_sensor || !state.proximity_positive
                        || !state.configuration.suspend_when_screen_off_due_to_proximity))
                        || (request.policy == DisplayPowerPolicy::Doze as i32 && request.doze_screen_state == 2)
                });
            (state.wake_lock_summary & WAKE_CPU != 0, need_display,
                state.power_groups.values().any(|group| group.display_power_request.is_bright_or_dim()))
        };
        if need_display && self.state()?.decouple_hal_auto_suspend_from_display { self.set_hal_auto_suspend(false)?; }
        let booting = { let state = self.state()?; !state.boot_completed && !state.holding_booting_blocker };
        if booting { self.booting_suspend_blocker.acquire(UNKNOWN_ID).map_err(PowerError::Environment)?; self.state()?.holding_booting_blocker = true; }
        if need_wake && !self.state()?.holding_wake_lock_blocker {
            self.wake_lock_suspend_blocker.acquire(UNKNOWN_ID).map_err(PowerError::Environment)?;
            self.state()?.holding_wake_lock_blocker = true;
        }
        if need_display && !self.state()?.holding_display_blocker {
            self.display_suspend_blocker.acquire(HOLDING_DISPLAY).map_err(PowerError::Environment)?;
            self.state()?.holding_display_blocker = true;
        }
        let update_interactive = {
            let state = self.state()?;
            state.decouple_hal_interactive_from_display && (interactive || Self::all_power_groups_ready(&state))
        };
        if update_interactive { self.set_hal_interactive(interactive)?; }
        let booted = { let state = self.state()?; state.boot_completed && state.holding_booting_blocker };
        if booted { self.booting_suspend_blocker.release(UNKNOWN_ID).map_err(PowerError::Environment)?; self.state()?.holding_booting_blocker = false; }
        if !need_wake && self.state()?.holding_wake_lock_blocker {
            self.wake_lock_suspend_blocker.release(UNKNOWN_ID).map_err(PowerError::Environment)?;
            self.state()?.holding_wake_lock_blocker = false;
        }
        if !need_display && self.state()?.holding_display_blocker {
            self.display_suspend_blocker.release(HOLDING_DISPLAY).map_err(PowerError::Environment)?;
            self.state()?.holding_display_blocker = false;
        }
        if !need_display && self.state()?.decouple_hal_auto_suspend_from_display { self.set_hal_auto_suspend(true)?; }
        Ok(())
    }

    fn update_wake_lock_summary_locked(&self, dirty: u32) -> Result<(), PowerError> {
        if dirty & (DIRTY_WAKE_LOCKS | DIRTY_WAKEFULNESS | DIRTY_DISPLAY_GROUP_WAKEFULNESS) == 0 { return Ok(()); }
        let count = {
            let mut state = self.state()?;
            state.wake_lock_summary = 0;
            for profile in state.profile_power_state.values_mut() { profile.wake_lock_summary = 0; }
            for group in state.power_groups.values_mut() { group.wake_lock_summary = 0; }
            state.wake_locks.len()
        };
        let mut invalid_group_summary = 0;
        for index in 0..count {
            let (ready, display_id) = {
                let state = self.state()?;
                (state.system_ready, state.wake_locks[index].request.display_id)
            };
            // Same mLock throughout, but never retain the storage Mutex across the DMS call.
            let group_id = if !ready || display_id == INVALID_DISPLAY { INVALID_DISPLAY_GROUP }
                else if let Some(info) = self.display_manager()?.display_info(display_id).map_err(PowerError::LocalService)? {
                    info.display_group_id
                } else { continue; };
            let mut state = self.state()?;
            if group_id != INVALID_DISPLAY_GROUP && !state.power_groups.contains_key(&group_id) { continue; }
            let record = &state.wake_locks[index];
            let flags = if record.disabled { 0 } else { match record.request.flags & WAKE_LOCK_LEVEL_MASK {
                PARTIAL_WAKE_LOCK => WAKE_CPU, FULL_WAKE_LOCK => WAKE_BRIGHT | WAKE_BUTTON,
                SCREEN_BRIGHT_WAKE_LOCK => WAKE_BRIGHT, SCREEN_DIM_WAKE_LOCK => WAKE_DIM,
                PROXIMITY_SCREEN_OFF_WAKE_LOCK => WAKE_PROXIMITY, DOZE_WAKE_LOCK => WAKE_DOZE,
                DRAW_WAKE_LOCK => WAKE_DRAW, _ => 0,
            }};
            let affected = state.profile_power_state.keys().copied().filter(|user| {
                // UserHandle.getUserId uses signed Java division, including empty WorkChain=-1.
                let matches = |uid: i32| uid / PER_USER_RANGE as i32 == *user;
                record.request.work_source.as_ref().map_or(false, |source|
                    source.entries.iter().any(|entry| matches(entry.uid as i32))
                    || source.chains.iter().any(|chain| matches(chain.first().map_or(-1, |node| node.uid as i32))))
                    || matches(record.owner_uid as i32)
            }).collect::<Vec<_>>();
            state.wake_lock_summary |= flags;
            if group_id == INVALID_DISPLAY_GROUP { invalid_group_summary |= flags; }
            else { state.power_groups.get_mut(&group_id).unwrap().wake_lock_summary |= flags; }
            for user in affected { state.profile_power_state.get_mut(&user).unwrap().wake_lock_summary |= flags; }
        }
        let mut state = self.state()?;
        for group in state.power_groups.values_mut() {
            group.wake_lock_summary = Self::adjust_wake_lock_summary(group.wakefulness,
                group.wake_lock_summary | invalid_group_summary);
        }
        let wakefulness = state.wakefulness_raw;
        state.wake_lock_summary = Self::adjust_wake_lock_summary(wakefulness, state.wake_lock_summary);
        for profile in state.profile_power_state.values_mut() {
            profile.wake_lock_summary = Self::adjust_wake_lock_summary(wakefulness, profile.wake_lock_summary);
        }
        Ok(())
    }

    fn adjust_wake_lock_summary(wakefulness: Wakefulness, mut summary: u32) -> u32 {
        if wakefulness != Wakefulness::Dozing { summary &= !(WAKE_DOZE | WAKE_DRAW); }
        if wakefulness == Wakefulness::Asleep || summary & WAKE_DOZE != 0 {
            summary &= !(WAKE_BRIGHT | WAKE_DIM | WAKE_BUTTON);
            if wakefulness == Wakefulness::Asleep { summary &= !WAKE_PROXIMITY; }
        }
        if summary & (WAKE_BRIGHT | WAKE_DIM) != 0 {
            if wakefulness == Wakefulness::Awake { summary |= WAKE_CPU | WAKE_STAY_AWAKE; }
            else if wakefulness == Wakefulness::Dreaming { summary |= WAKE_CPU; }
        }
        if summary & WAKE_DRAW != 0 { summary |= WAKE_CPU; }
        summary
    }

    /// Original FaceDownDetector's constructor-bound onFlip consumer. Its
    /// actual boot-completed guard precedes all logging/state/user-activity work.
    pub(in crate::native_power) fn on_flip(&self, face_down: bool) -> Result<(), PowerError> {
        let mut saved = 0;
        {
            let _lock = self.main_lock.enter();
            if !self.state()?.boot_completed { return Ok(()); }
            native_framework::native_log_output::info_record(native_framework::native_log_output::SYSTEM,
                "PowerManagerService", if face_down { "onFlip(): Face down." } else { "onFlip(): Face up." });
            self.state()?.is_face_down = face_down;
            if face_down {
                let now = self.clock.uptime_millis();
                self.state()?._last_flip_time_millis = now;
                saved = {
                    let state = self.state()?;
                    let sleep = Self::sleep_timeout(&state, -1);
                    let screen = Self::screen_off_timeout(&state, sleep, -1);
                    let group = state.power_groups.get(&DEFAULT_DISPLAY_GROUP)
                        .ok_or_else(|| PowerError::NullPointer("default PowerGroup is null".into()))?;
                    group.last_user_activity_time_millis.wrapping_add(screen).wrapping_sub(now)
                };
                self.user_activity_internal(DEFAULT_DISPLAY, now, UserActivityEvent::FaceDown,
                    USER_ACTIVITY_FLAG_NO_CHANGE_LIGHTS, SYSTEM_UID)?;
            }
        }
        if face_down { self.face_down_detector.set_millis_saved(saved); }
        Ok(())
    }

    fn attentive_timeout(state: &PowerState) -> i64 {
        if state.settings.attentive_timeout <= 0 { -1 }
        else { i64::from(state.settings.attentive_timeout.max(state.configuration.minimum_screen_off_timeout)) }
    }

    fn sleep_timeout(state: &PowerState, attentive: i64) -> i64 {
        let minimum = i64::from(state.configuration.minimum_screen_off_timeout);
        let mut timeout = i64::from(state.settings.sleep_timeout);
        if timeout <= 0 { -1 } else {
            if attentive >= 0 { timeout = timeout.min(attentive); }
            timeout.max(minimum)
        }
    }

    fn screen_off_timeout(state: &PowerState, sleep: i64, attentive: i64) -> i64 {
        let mut timeout = i64::from(state.settings.screen_off_timeout);
        if (0..i64::MAX).contains(&state.maximum_screen_off_timeout_from_device_admin) {
            timeout = timeout.min(state.maximum_screen_off_timeout_from_device_admin);
        }
        if let Some(overridden) = state.user_activity_timeout_override_millis.filter(|value| *value >= 0) {
            timeout = timeout.min(overridden);
        }
        if sleep >= 0 { timeout = timeout.min(sleep); }
        if attentive >= 0 { timeout = timeout.min(attentive); }
        timeout.max(i64::from(state.configuration.minimum_screen_off_timeout))
    }

    fn attentive_expired(state: &PowerState, group: &PowerGroupState, now: i64) -> bool {
        let timeout = Self::attentive_timeout(state);
        group.group_id == DEFAULT_DISPLAY_GROUP && timeout >= 0
            && now >= group.last_user_activity_time_millis.wrapping_add(timeout)
    }

    fn kept_from_inattentive_sleep(state: &PowerState) -> bool {
        state.stay_on || state.screen_brightness_boosted || state.proximity_positive || !state.boot_completed
    }

    fn update_user_activity_summary_locked(&self, now: i64, dirty: u32) -> Result<(), PowerError> {
        if dirty & (DIRTY_DISPLAY_GROUP_WAKEFULNESS | DIRTY_WAKE_LOCKS | DIRTY_USER_ACTIVITY
            | DIRTY_WAKEFULNESS | DIRTY_SETTINGS | DIRTY_ATTENTIVE) == 0 { return Ok(()); }
        self.power_handler.remove_activity_timeout(false);
        let (sleep_timeout, screen_off, dim, user_inactive, groups) = {
            let state = self.state()?;
            let attentive = Self::attentive_timeout(&state);
            let sleep = Self::sleep_timeout(&state, attentive);
            let mut screen = Self::screen_off_timeout(&state, sleep, attentive);
            // Java promotes long to float before multiplying, then casts float to long.
            let dim = i64::from(state.configuration.maximum_screen_dim_duration)
                .min((screen as f32 * state.configuration.maximum_screen_dim_ratio) as i64);
            if state.is_face_down { screen = screen.min(dim); }
            (sleep, screen, dim, state.user_inactive_override, state.power_groups.keys().copied().collect::<Vec<_>>())
        };
        let mut next_timeout = -1;
        let mut has_summary = false;
        for id in groups {
            let group = self.state()?.power_groups[&id].clone();
            let mut summary = 0;
            let mut next = 0;
            if group.wakefulness != Wakefulness::Asleep {
                let last = group.last_user_activity_time_millis;
                let no_change = group.last_user_activity_time_no_change_lights_millis;
                if last >= group.last_wake_time_millis {
                    next = last.wrapping_add(screen_off).wrapping_sub(dim);
                    if now < next { summary = ACTIVITY_BRIGHT; } else {
                        next = last.wrapping_add(screen_off);
                        if now < next { summary = ACTIVITY_DIM; }
                    }
                }
                if summary == 0 && no_change >= group.last_wake_time_millis {
                    next = no_change.wrapping_add(screen_off);
                    if now < next {
                        if group.display_power_request.policy == DisplayPowerPolicy::Bright as i32 { summary = ACTIVITY_BRIGHT; }
                        else if group.display_power_request.policy == DisplayPowerPolicy::Dim as i32 { summary = ACTIVITY_DIM; }
                    }
                }
                if summary == 0 {
                    if sleep_timeout >= 0 {
                        let any = last.max(no_change);
                        if any >= group.last_wake_time_millis {
                            next = any.wrapping_add(sleep_timeout);
                            if now < next { summary = ACTIVITY_DREAM; }
                        }
                    } else { summary = ACTIVITY_DREAM; next = -1; }
                }
                if summary != ACTIVITY_DREAM && user_inactive {
                    let mut state = self.state()?;
                    if summary & (ACTIVITY_BRIGHT | ACTIVITY_DIM) != 0 && state.overridden_timeout == -1 {
                        state.overridden_timeout = next;
                    }
                    summary = ACTIVITY_DREAM;
                    next = -1;
                }
                if summary & ACTIVITY_BRIGHT != 0 && group.wake_lock_summary & WAKE_STAY_AWAKE == 0 {
                    next = self.attention_detector.update_user_activity(next, dim)?;
                }
                if Self::attentive_expired(&*self.state()?, &group, now) { summary = 0; next = -1; }
                has_summary |= summary != 0;
                if next_timeout == -1 { next_timeout = next; }
                else if next != -1 { next_timeout = next_timeout.min(next); }
            }
            self.state()?.power_groups.get_mut(&id).unwrap().user_activity_summary = summary;
        }
        let mut profile_timeout = -1;
        for profile in self.state()?.profile_power_state.values() {
            let timeout = profile.last_user_activity_time_millis.wrapping_add(profile.screen_off_timeout_millis);
            if timeout > now && (profile_timeout == -1 || timeout < profile_timeout) { profile_timeout = timeout; }
        }
        // Preserve AOSP's Math.min even when next_timeout is -1.
        if profile_timeout > 0 { next_timeout = next_timeout.min(profile_timeout); }
        if has_summary && next_timeout >= 0 {
            self.power_handler.enqueue_activity_timeout(self.self_reference.upgrade().ok_or(
                PowerError::NotReady("PMS lifetime"))?, next_timeout, false)?;
        }
        Ok(())
    }

    fn update_attentive_state_locked(&self, now: i64, dirty: u32) -> Result<(), PowerError> {
        let (timeout, sleep_time, warning_time) = {
            let state = self.state()?;
            let timeout = Self::attentive_timeout(&state);
            let sleep = state.power_groups[&DEFAULT_DISPLAY_GROUP].last_user_activity_time_millis.wrapping_add(timeout);
            (timeout, sleep, sleep.wrapping_sub(i64::from(state.configuration.attentive_warning_duration)))
        };
        let mut dismissed = false;
        if self.inattentive_warning.is_shown() {
            let state = self.state()?;
            let animated = if state.wakefulness_raw == Wakefulness::Asleep { Some(false) }
                else if timeout < 0 || Self::kept_from_inattentive_sleep(&state) || now < warning_time { Some(true) }
                else { None };
            drop(state);
            if let Some(animated) = animated { self.inattentive_warning.dismiss(animated)?; dismissed = true; }
        }
        if timeout >= 0 && (dismissed || dirty & (DIRTY_ATTENTIVE | DIRTY_STAY_ON
            | DIRTY_SCREEN_BRIGHTNESS_BOOST | DIRTY_PROXIMITY_POSITIVE | DIRTY_WAKEFULNESS
            | DIRTY_BOOT_COMPLETED | DIRTY_SETTINGS) != 0) {
            self.power_handler.remove_activity_timeout(true);
            {
                let state = self.state()?;
                if state.wakefulness_raw == Wakefulness::Asleep || Self::kept_from_inattentive_sleep(&state) { return Ok(()); }
            }
            let next = if now < warning_time { warning_time }
                else if now < sleep_time { self.inattentive_warning.show()?; sleep_time }
                else { -1 };
            if next >= 0 { self.power_handler.enqueue_activity_timeout(self.self_reference.upgrade()
                .ok_or(PowerError::NotReady("PMS lifetime"))?, next, true)?; }
        }
        Ok(())
    }

    fn update_wakefulness_locked(&self, dirty: u32) -> Result<bool, PowerError> {
        if dirty & (DIRTY_WAKE_LOCKS | DIRTY_USER_ACTIVITY | DIRTY_BOOT_COMPLETED | DIRTY_WAKEFULNESS
            | DIRTY_STAY_ON | DIRTY_PROXIMITY_POSITIVE | DIRTY_DOCK_STATE | DIRTY_ATTENTIVE
            | DIRTY_SETTINGS | DIRTY_SCREEN_BRIGHTNESS_BOOST) == 0 { return Ok(false); }
        let time = self.clock.uptime_millis();
        let groups = self.state()?.power_groups.keys().copied().collect::<Vec<_>>();
        let mut changed = false;
        for id in groups {
            let (attentive, nap) = {
                let state = self.state()?;
                let group = &state.power_groups[&id];
                if group.wakefulness != Wakefulness::Awake
                    || !Self::is_bed_time(&state, group, self.clock.uptime_millis()) { continue; }
                (Self::attentive_expired(&state, group, time), state.settings.dreams_activate_on_sleep
                    || (state.settings.dreams_activate_on_dock && state.dock_state != 0))
            };
            if attentive {
                self.sleep_power_group(id, time, SleepReason::Inattentive, SYSTEM_UID)?;
            } else if nap {
                self.dream_power_group(id, time, SYSTEM_UID, false)?;
            } else {
                self.doze_power_group(id, time, SleepReason::Timeout, SYSTEM_UID)?;
            }
            changed = self.state()?.power_groups[&id].wakefulness != Wakefulness::Awake;
        }
        Ok(changed)
    }

    fn is_bed_time(state: &PowerState, group: &PowerGroupState, now: i64) -> bool {
        if !state.boot_completed { return false; }
        if Self::attentive_expired(state, group, now) { !Self::kept_from_inattentive_sleep(state) }
        else { !Self::being_kept_awake(state, group) }
    }

    fn being_kept_awake(state: &PowerState, group: &PowerGroupState) -> bool {
        state.stay_on || state.proximity_positive || group.wake_lock_summary & WAKE_STAY_AWAKE != 0
            || group.user_activity_summary & (ACTIVITY_BRIGHT | ACTIVITY_DIM) != 0
            || state.screen_brightness_boosted
    }

    fn update_profiles_locked(&self, now: i64) -> Result<(), PowerError> {
        let users = self.state()?.profile_power_state.keys().copied().collect::<Vec<_>>();
        for user in users {
            let notify = {
                let mut state = self.state()?;
                let proximity = state.proximity_positive;
                let profile = state.profile_power_state.get_mut(&user).unwrap();
                if profile.last_user_activity_time_millis.wrapping_add(profile.screen_off_timeout_millis) > now
                    || profile.wake_lock_summary & WAKE_STAY_AWAKE != 0
                    || (proximity && profile.wake_lock_summary & WAKE_PROXIMITY != 0) {
                    profile.locking_notified = false;
                    false
                } else if !profile.locking_notified { profile.locking_notified = true; true }
                else { false }
            };
            if notify { self.notifier()?.on_profile_timeout(user)?; }
        }
        Ok(())
    }

    pub(in crate::native_power) fn handle_activity_timeout(&self, attentive: bool) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        self.state()?.dirty |= if attentive { DIRTY_ATTENTIVE } else { DIRTY_USER_ACTIVITY };
        self.update_power_state()
    }

    fn battery_manager(&self) -> Result<Arc<crate::battery_service::BatteryManagerInternal>, PowerError> {
        self.battery_manager.read().unwrap_or_else(|error| error.into_inner()).clone()
            .ok_or_else(|| PowerError::NullPointer("BatteryManagerInternal is null".into()))
    }

    fn update_is_powered_locked(&self) -> Result<(), PowerError> {
        if self.state()?.dirty & DIRTY_BATTERY_STATE == 0 { return Ok(()); }
        let (was_powered, old_plug) = {
            let state = self.state()?;
            (state.battery_status.powered, state.battery_status.plug_type)
        };
        let battery = self.battery_manager()?;
        let powered = battery.is_powered(1 | 2 | 4 | 8);
        self.state()?.battery_status.powered = powered;
        let plug = battery.get_plug_type();
        self.state()?.battery_status.plug_type = plug;
        let old_level = self.state()?.battery_status.level;
        let level = battery.get_battery_level();
        self.state()?.battery_status.level = level;
        let low = battery.get_battery_level_low();
        self.state()?.battery_status.low = low;
        let overheat = battery.get_battery_health() == 3;
        {
            let mut state = self.state()?;
            if !overheat && old_level > 0 && state.wakefulness_raw == Wakefulness::Dreaming {
                state.dreams_battery_level_drain = state.dreams_battery_level_drain
                    .wrapping_add(old_level.wrapping_sub(level));
            }
        }
        if was_powered != powered || old_plug != plug {
            self.state()?.dirty |= DIRTY_IS_POWERED;
            let wireless = self.wireless_charger_detector.read().unwrap_or_else(|error| error.into_inner()).clone()
                .ok_or_else(|| PowerError::NullPointer("WirelessChargerDetector is null".into()))?;
            let docked = wireless.update(powered, plug).map_err(crate::native_power::notifier::construction_error)?;
            let now = self.clock.uptime_millis();
            if self.should_wake_when_plugged_locked(was_powered, old_plug, docked)? {
                let package = self.construction.context.op_package_name().map_err(PowerError::Context)?;
                let details = format!("android.server.power:PLUGGED:{powered}");
                self.wake_power_group_locked(DEFAULT_DISPLAY_GROUP, now, WakeReason::PluggedIn,
                    Some(&details), SYSTEM_UID, Some(&package))?;
            }
            self.user_activity_no_update(DEFAULT_DISPLAY_GROUP, now, UserActivityEvent::Other, 0, SYSTEM_UID)?;
            if self.state()?.boot_completed {
                if powered && !matches!(old_plug, 1 | 2) && matches!(plug, 1 | 2) {
                    return Err(PowerError::NotReady("Notifier.onWiredChargingStarted"));
                } else if docked {
                    return Err(PowerError::NotReady("Notifier.onWirelessChargingStarted"));
                }
            }
        }
        let changed = self.state()?.battery_saver.set_battery_status(powered, level, low);
        if changed { self.battery_saver_auto_locked()?; }
        Ok(())
    }

    fn should_wake_when_plugged_locked(&self, was_powered: bool, old_plug: i32, docked: bool)
        -> Result<bool, PowerError> {
        let state = self.state()?;
        let powered = state.battery_status.powered;
        let dreaming = state.wakefulness_raw == Wakefulness::Dreaming;
        if !state.configuration.wake_up_when_plugged_or_unplugged { return Ok(false); }
        if state.keep_dreaming_when_unplugging && dreaming && was_powered && !powered { return Ok(false); }
        if was_powered && !powered && old_plug == 4 { return Ok(false); }
        if !was_powered && powered && state.battery_status.plug_type == 4 && !docked { return Ok(false); }
        if powered && dreaming { return Ok(false); }
        if state.settings.theater_mode_enabled && !state.configuration.wake_up_when_plugged_in_theater_mode { return Ok(false); }
        if state.settings.always_on_enabled && state.wakefulness_raw == Wakefulness::Dozing { return Ok(false); }
        Ok(true)
    }

    fn update_stay_on_locked(&self) -> Result<(), PowerError> {
        let (previous, plugged_mask, admin) = {
            let state = self.state()?;
            if state.dirty & (DIRTY_BATTERY_STATE | DIRTY_SETTINGS) == 0 { return Ok(()); }
            (state.stay_on, state.stay_on_while_plugged_in, state.maximum_screen_off_timeout_from_device_admin)
        };
        let stay_on = plugged_mask != 0 && !(0..i64::MAX).contains(&admin)
            && self.battery_manager()?.is_powered(plugged_mask);
        let mut state = self.state()?;
        state.stay_on = stay_on;
        if previous != stay_on { state.dirty |= DIRTY_STAY_ON; }
        Ok(())
    }

    fn update_screen_brightness_boost_locked(&self) -> Result<(), PowerError> {
        let (last_boost, last_sleep) = {
            let state = self.state()?;
            if state.dirty & DIRTY_SCREEN_BRIGHTNESS_BOOST == 0 || !state.screen_brightness_boosted { return Ok(()); }
            (state.last_screen_brightness_boost_time_millis, state.last_sleep_time_millis)
        };
        let now = self.clock.uptime_millis();
        self.power_handler.remove_brightness_boost_timeout();
        if last_boost > last_sleep {
            let timeout = last_boost.wrapping_add(5_000);
            if timeout > now {
                let owner = self.self_reference.upgrade().ok_or(PowerError::NotReady("PMS Handler owner lifetime"))?;
                self.power_handler.enqueue_brightness_boost_timeout(owner, timeout)?;
                return Ok(());
            }
        }
        self.state()?.screen_brightness_boosted = false;
        let groups = self.state()?.power_groups.keys().copied().collect::<Vec<_>>();
        for id in groups { self.user_activity_no_update(id, now, UserActivityEvent::Other, 0, SYSTEM_UID)?; }
        Ok(())
    }

    pub(in crate::native_power) fn handle_brightness_boost_timeout(&self) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        self.state()?.dirty |= DIRTY_SCREEN_BRIGHTNESS_BOOST;
        self.update_power_state()
    }

    fn maybe_update_profile_activity(state: &mut PowerState, time: i64) {
        let profile = state.foreground_profile;
        if let Some(profile) = state.profile_power_state.get_mut(&profile) {
            if time > profile.last_user_activity_time_millis { profile.last_user_activity_time_millis = time; }
        }
    }
    pub fn user_activity(
        &self,
        caller: &Caller,
        display_id: i32,
        event_time_millis: i64,
        event: UserActivityEvent,
        flags: u32,
    ) -> Result<(), PowerError> {
        let now = self.clock.uptime_millis();
        if !self.has_permission(caller, Permission::DevicePower)?
            && !self.has_permission(caller, Permission::UserActivity)?
        {
            // The legacy Binder entry logs at most once per five minutes under mLock.
            let _lock = self.main_lock.enter();
            let mut state = self.state()?;
            if now >= state.last_warning_about_user_activity_permission.saturating_add(5 * 60 * 1000) {
                state.last_warning_about_user_activity_permission = now;
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PowerManagerService",
                    &format!("Ignoring call to PowerManager.userActivity() because the caller does not have DEVICE_POWER or USER_ACTIVITY permission.  Please fix your app!  pid={} uid={}",
                        caller.pid, caller.uid));
            }
            return Ok(());
        }
        if event_time_millis > now {
            let event_name = match event {
                UserActivityEvent::Other => "other".to_string(),
                UserActivityEvent::Button => "button".to_string(),
                UserActivityEvent::Touch => "touch".to_string(),
                UserActivityEvent::Accessibility => "accessibility".to_string(),
                UserActivityEvent::Attention => "attention".to_string(),
                UserActivityEvent::FaceDown => "faceDown".to_string(),
                UserActivityEvent::DeviceState => "deviceState".to_string(),
                UserActivityEvent::Raw(raw) => raw.to_string(),
            };
            native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "PowerManagerService",
                &format!("Event cannot be newer than the current time (now={now}, eventTime={event_time_millis}, displayId={display_id}, event={event_name}, flags={})", flags as i32), None);
            return Ok(());
        }
        let _identity = BinderCallingIdentity::clear();
        self.user_activity_internal(display_id, event_time_millis, event, flags, caller.uid)
    }

    // Original userActivityFromNative calls the internal method with SYSTEM_UID;
    // Binder permission checks, identity clearing and Binder time validation do not apply.
    pub(in crate::native_power) fn user_activity_from_native(&self, time: i64, event: i32,
        display: i32, flags: i32) -> Result<(), PowerError> {
        self.user_activity_internal(display, time, UserActivityEvent::from_raw(event),
            flags as u32, SYSTEM_UID)
    }

    fn user_activity_internal(
        &self, display_id: i32, event_time_millis: i64,
        event: UserActivityEvent, flags: u32, uid: u32,
    ) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let groups = if display_id == INVALID_DISPLAY {
            self.state()?.power_groups.keys().copied().collect::<Vec<_>>()
        } else {
            let info = self.display_manager()?.display_info(display_id)
                .map_err(PowerError::LocalService)?;
            let Some(info) = info else { return Ok(()); };
            if info.display_group_id == INVALID_DISPLAY_GROUP { return Ok(()); }
            vec![info.display_group_id]
        };
        let mut changed = false;
        for id in groups {
            changed |= self.user_activity_no_update(id, event_time_millis, event, flags, uid)?;
        }
        if changed { self.update_power_state()?; }
        Ok(())
    }

    // Caller holds original PMS mLock. Notifications happen before timestamp filtering and
    // before any power-state update; callbacks never run with a live Rust storage borrow.
    fn user_activity_no_update(&self, id: i32, time: i64, event: UserActivityEvent,
        flags: u32, uid: u32) -> Result<bool, PowerError> {
        {
            let state = self.state()?;
            let group = state.power_groups.get(&id)
                .ok_or_else(|| PowerError::NullPointer("PowerGroup is null".into()))?;
            if time < group.last_sleep_time_millis || time < group.last_wake_time_millis
                || !state.system_ready { return Ok(false); }
        }
        unsafe { native_power_user_activity_trace_begin() };
        let _trace = WakefulnessTrace; // same original Trace.TRACE_TAG_POWER finally/end.
        if time > self.state()?.last_interactive_power_hint_time {
            self.native.set_power_boost(0, 0).map_err(PowerError::Environment)?; // Boost.INTERACTION
            self.state()?.last_interactive_power_hint_time = time;
        }
        self.notifier()?.on_user_activity(id, event, uid)?;
        self.attention_detector.on_user_activity(time, event)?;
        let mut state = self.state()?;
        if state.user_inactive_override {
            state.user_inactive_override = false;
            state.overridden_timeout = -1;
        }
        let wakefulness = state.power_groups.get(&id)
            .ok_or_else(|| PowerError::NullPointer("PowerGroup is null".into()))?.wakefulness;
        if matches!(wakefulness, Wakefulness::Asleep | Wakefulness::Dozing)
            || flags & USER_ACTIVITY_FLAG_INDIRECT != 0 { return Ok(false); }
        Self::maybe_update_profile_activity(&mut state, time);
        let group = state.power_groups.get_mut(&id).expect("same locked PowerGroup");
        let changed = if flags & USER_ACTIVITY_FLAG_NO_CHANGE_LIGHTS != 0 {
            if time > group.last_user_activity_time_no_change_lights_millis
                && time > group.last_user_activity_time_millis {
                group.last_user_activity_time_no_change_lights_millis = time;
                true
            } else { false }
        } else if time > group.last_user_activity_time_millis {
            group.last_user_activity_time_millis = time;
            true
        } else { false };
        if changed {
            group.last_user_activity_event = event;
            state.dirty |= 1 << 2; // DIRTY_USER_ACTIVITY
            if event == UserActivityEvent::Button { state.dirty |= 1 << 12; }
        }
        Ok(changed)
    }

    fn update_global_wakefulness(
        &self, event_time_millis: i64, reason: i32, uid: u32,
        op_uid: u32, op_package: Option<&str>, details: Option<&str>,
    ) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let (old, new) = {
            let state = self.state()?;
            (state.wakefulness_raw, Self::recalculate_wakefulness(&state))
        };
        if old == new { return Ok(()); }
        let realtime = if matches!(new, Wakefulness::Awake | Wakefulness::Dozing) {
            self.clock.elapsed_realtime_millis()
        } else { 0 };
        {
            let mut state = self.state()?;
            match new {
                Wakefulness::Awake => {
                    state.last_wake_time_millis = event_time_millis;
                    state.last_wake_reason = reason;
                    state.last_wake_time_realtime = realtime;
                }
                Wakefulness::Dozing => {
                    state.last_sleep_time_millis = event_time_millis;
                    state.last_sleep_reason = reason;
                    state.last_sleep_time_realtime = realtime;
                    state.doze_start_in_progress = true;
                }
                Wakefulness::Asleep if old != Wakefulness::Dozing => {
                    state.last_sleep_time_millis = event_time_millis;
                    state.last_sleep_reason = reason;
                }
                _ => {}
            }
        }
        unsafe { native_power_wakefulness_trace_begin(new as i32) };
        let _trace = WakefulnessTrace;
        // Same mLock across invalidation and commit, without a live storage borrow.
        native_framework::native_power_manager_client::invalidate_is_interactive_caches()
            .map_err(|status| PowerError::Environment(
                format!("PowerManager.invalidateIsInteractiveCaches failed: {status}")))?;
        {
            let mut state = self.state()?;
            state.wakefulness_raw = new;
            state.wakefulness_changing = true;
            state.dirty |= 1 << 1; // DIRTY_WAKEFULNESS
            state.doze_start_in_progress &= new == Wakefulness::Dozing;
        }
        let notifier = self.notifier.read().unwrap_or_else(|error| error.into_inner()).clone();
        if let Some(notifier) = &notifier {
            notifier.notify(NotifierEvent::GlobalWakefulnessStarted {
                wakefulness: new, reason, event_time_millis,
            })?;
        }
        self.attention_detector.on_wakefulness_change_started(new)?;
        if new == Wakefulness::Awake {
            notifier.ok_or(PowerError::NotReady("Power Notifier"))?
                .notify(NotifierEvent::WakeUp { reason, details: details.map(str::to_owned),
                    uid, op_package_name: op_package.map(str::to_owned), op_uid })?;
            if crate::native_power::quiescent::get() { self.state()?.dirty |= 1 << 12; }
        } else if matches!(new, Wakefulness::Asleep | Wakefulness::Dozing) && old.is_interactive() {
            let count = self.state()?.wake_locks.iter()
                .filter(|lock| is_screen_lock(lock.request.flags)).count() as i32;
            unsafe { native_power_sleep_requested(count) };
        }
        Ok(())
    }

    // Preserve PowerGroupListener's original event and attribution arguments.
    #[allow(clippy::too_many_arguments)]
    fn group_wakefulness_changed(
        &self, group_id: i32, wakefulness: Wakefulness, event_time_millis: i64,
        reason: i32, uid: u32, op_uid: u32, op_package: Option<&str>, details: Option<&str>,
    ) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        {
            let mut state = self.state()?;
            state.wakefulness_changing = true;
            state.dirty |= DIRTY_WAKEFULNESS;
        }
        if wakefulness == Wakefulness::Awake {
            // Restart the inactivity timeout as the display wakes. A finished dream
            // preserves the original bright/dim policy.
            let flags = if reason == WakeReason::DreamFinished.raw() {
                USER_ACTIVITY_FLAG_NO_CHANGE_LIGHTS
            } else {
                0
            };
            self.user_activity_no_update(group_id, event_time_millis, UserActivityEvent::Other,
                flags, uid)?;
        }
        self.state()?.dirty |= DIRTY_DISPLAY_GROUP_WAKEFULNESS;
        self.notifier()?.notify(NotifierEvent::WakefulnessStarted {
            group_id, wakefulness, reason, event_time_millis,
        })?;
        self.update_global_wakefulness(event_time_millis, reason, uid, op_uid, op_package, details)?;
        self.update_power_state()
    }

    pub fn wake_up(
        &self,
        caller: &Caller,
        event_time_millis: i64,
        reason: WakeReason,
        details: Option<&str>,
        op_package_name: Option<&str>,
    ) -> Result<(), PowerError> {
        let now = self.clock.uptime_millis();
        if event_time_millis > now {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "PowerManagerService",
                &format!("Event time {event_time_millis} cannot be newer than {now}"));
            return Err(PowerError::IllegalArgument(
                "event time must not be in the future".into(),
            ));
        }
        self.require_permission(caller, Permission::DevicePower)?;
        let _identity = BinderCallingIdentity::clear();
        let _lock = self.main_lock.enter();
        if !self.state()?.boot_completed && crate::native_power::quiescent::get() {
            self.state()?.dirty |= DIRTY_QUIESCENT;
            self.update_power_state()?;
            return Ok(());
        }
        if !self.state()?.power_groups.contains_key(&DEFAULT_DISPLAY_GROUP) {
            return Err(PowerError::NullPointer("PowerGroup is null".into()));
        }
        self.wake_groups(
            DEFAULT_DISPLAY_GROUP,
            event_time_millis,
            reason,
            details,
            caller.uid,
            op_package_name,
        )
    }

    fn wake_groups(
        &self,
        target_group: i32,
        event_time_millis: i64,
        reason: WakeReason,
        details: Option<&str>,
        uid: u32,
        package: Option<&str>,
    ) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let groups: Vec<i32> = self.state()?.power_groups.keys().copied().collect();
        for group_id in groups {
            if target_group != INVALID_DISPLAY_GROUP && group_id != target_group { continue; }
            self.wake_power_group_locked(group_id, event_time_millis, reason, details, uid, package)?;
        }
        Ok(())
    }

    // Both callers hold PMS mLock. Shared LatencyTracker initialization precedes
    // PowerGroup's early return, including the already-awake group at first boot.
    fn wake_power_group_locked(&self, group_id: i32, event_time_millis: i64, reason: WakeReason,
        details: Option<&str>, uid: u32, package: Option<&str>) -> Result<(), PowerError> {
        {
            let state = self.state()?;
            if state.force_suspend_active || !state.system_ready { return Ok(()); }
        }
        let tracker = native_latency_tracker_platform::get_instance().map_err(PowerError::LocalService)?;
        let wakefulness = {
            let state = self.state()?;
            let Some(group) = state.power_groups.get(&group_id) else { return Ok(()); };
            if event_time_millis < group.last_sleep_time_millis
                || group.wakefulness == Wakefulness::Awake { return Ok(()); }
            group.wakefulness
        };
        if native_trace_client::is_tag_enabled(TRACE_POWER) {
            native_trace_client::trace_begin(TRACE_POWER, Some(&format!("wakePowerGroup{group_id}")));
        }
        let _trace = WakefulnessTrace;
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
            "PowerGroup", &format!("Waking up power group from {wakefulness:?} (groupId={group_id}, uid={uid}, reason={}, details={})...",
                reason.raw(), details.unwrap_or("null")));
        native_trace_client::async_trace_begin(TRACE_POWER, Some(TRACE_SCREEN_ON), group_id);
        let tag: Vec<u16> = group_id.to_string().encode_utf16().collect();
        tracker.on_action_start(ACTION_TURN_ON_SCREEN, Some(&tag)).map_err(PowerError::LocalService)?;
        {
            let mut state = self.state()?;
            let group = state.power_groups.get_mut(&group_id).expect("same locked PowerGroup");
            group.wakefulness = Wakefulness::Awake;
            group.last_wake_time_millis = event_time_millis;
            group.powering_on = true;
        }
        self.group_wakefulness_changed(group_id, Wakefulness::Awake, event_time_millis,
            reason.raw(), uid, uid, package, details)
    }

    fn sleep_power_group(&self, group_id: i32, event_time_millis: i64,
        reason: SleepReason, uid: u32) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        {
            let mut state = self.state()?;
            if !state.system_ready || !state.boot_completed { return Ok(()); }
            let group = state.power_groups.get_mut(&group_id).ok_or_else(|| {
                PowerError::IllegalArgument(format!("power group({group_id}) doesn't exist"))
            })?;
            if event_time_millis < group.last_wake_time_millis
                || group.wakefulness == Wakefulness::Asleep { return Ok(()); }
            if group.wakefulness.is_interactive() { group.last_sleep_time_millis = event_time_millis; }
            group.sandman_summoned = true;
            group.wakefulness = Wakefulness::Asleep;
            group.last_sleep_reason = reason;
        }
        self.group_wakefulness_changed(group_id, Wakefulness::Asleep, event_time_millis,
            reason.raw(), uid, 0, None, None)
    }

    fn doze_power_group(&self, group_id: i32, time: i64, reason: SleepReason, uid: u32)
        -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let reason = SleepReason::from_raw(reason.raw().clamp(0, 13));
        {
            let mut state = self.state()?;
            if !state.system_ready || !state.boot_completed { return Ok(()); }
            let group = state.power_groups.get_mut(&group_id).ok_or_else(||
                PowerError::IllegalArgument(format!("power group({group_id}) doesn't exist")))?;
            if time < group.last_wake_time_millis || !group.wakefulness.is_interactive() { return Ok(()); }
            group.last_sleep_time_millis = time;
            group.sandman_summoned = true;
            group.wakefulness = Wakefulness::Dozing;
            group.last_sleep_reason = reason;
        }
        self.group_wakefulness_changed(group_id, Wakefulness::Dozing, time, reason.raw(), uid, 0, None, None)
    }

    fn dream_power_group(&self, group_id: i32, time: i64, uid: u32, allow_wake: bool)
        -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        {
            let mut state = self.state()?;
            if !state.system_ready || !state.boot_completed { return Ok(()); }
            let group = state.power_groups.get_mut(&group_id).ok_or_else(||
                PowerError::IllegalArgument(format!("power group({group_id}) doesn't exist")))?;
            if time < group.last_wake_time_millis || (!allow_wake && group.wakefulness != Wakefulness::Awake) {
                return Ok(());
            }
            group.sandman_summoned = true;
            if group.wakefulness == Wakefulness::Dreaming { return Ok(()); }
            group.wakefulness = Wakefulness::Dreaming;
        }
        self.group_wakefulness_changed(group_id, Wakefulness::Dreaming, time, 0, uid, 0, None, None)
    }

    pub fn go_to_sleep(
        &self,
        caller: &Caller,
        display_id: i32,
        event_time_millis: i64,
        reason: SleepReason,
        flags: u32,
    ) -> Result<(), PowerError> {
        let display_manager = self.display_manager()?;
        let groups = if display_id == INVALID_DISPLAY {
            display_manager
                .display_group_ids()
                .map_err(PowerError::LocalService)?
        } else {
            let info = display_manager.display_info(display_id)
                .map_err(PowerError::LocalService)?
                .ok_or_else(|| PowerError::IllegalArgument(format!("display ID({display_id}) doesn't exist")))?;
            if info.display_group_id == INVALID_DISPLAY_GROUP {
                return Err(PowerError::IllegalArgument("invalid display group ID".into()));
            }
            vec![info.display_group_id]
        };
        // Original display-id entry resolves displays before goToSleepInternal validates time,
        // enforces permission and clears identity. LocalService uses Process.myUid throughout.
        self.go_to_sleep_groups(caller, groups, event_time_millis, reason, flags)
    }

    /// BinderService.goToSleep uses the static default-group ID array, without a DMS lookup.
    pub fn go_to_sleep_default(&self, caller: &Caller, event_time_millis: i64,
        reason: SleepReason, flags: u32) -> Result<(), PowerError> {
        self.go_to_sleep_groups(caller, vec![DEFAULT_DISPLAY_GROUP], event_time_millis,
            reason, flags)
    }

    fn go_to_sleep_groups(&self, caller: &Caller, groups: Vec<i32>, event_time_millis: i64,
        reason: SleepReason, flags: u32) -> Result<(), PowerError> {
        let now = self.clock.uptime_millis();
        if event_time_millis > now {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "PowerManagerService",
                &format!("Event time {event_time_millis} cannot be newer than {now}"));
            return Err(PowerError::IllegalArgument("event time must not be in the future".into()));
        }
        self.require_permission(caller, Permission::DevicePower)?;
        let _identity = BinderCallingIdentity::clear();
        let _lock = self.main_lock.enter();
        for group_id in groups {
            let summary = self.state()?.power_groups.get(&group_id)
                .ok_or_else(|| PowerError::IllegalArgument(format!("power group({group_id}) doesn't exist")))?
                .wake_lock_summary;
            if flags & GO_TO_SLEEP_FLAG_SOFT_SLEEP != 0 {
                // Original PowerGroup.hasWakeLockKeepingScreenOnLocked consumes its summary,
                // not a second scan with DMS calls and different UID/access/error side effects.
                if summary & ((1 << 1) | (1 << 2) | (1 << 5)) != 0 { continue; }
            }
            if flags & GO_TO_SLEEP_FLAG_NO_DOZE != 0 {
                self.sleep_power_group(group_id, event_time_millis, reason, caller.uid)?;
            } else {
                self.doze_power_group(group_id, event_time_millis, reason, caller.uid)?;
            }
        }
        Ok(())
    }

    pub fn nap(&self, caller: &Caller, event_time_millis: i64) -> Result<(), PowerError> {
        self.require_permission(caller, Permission::DevicePower)?;
        if event_time_millis > self.clock.uptime_millis() {
            return Err(PowerError::IllegalArgument(
                "event time must not be in the future".into(),
            ));
        }
        self.dream_power_group(DEFAULT_DISPLAY_GROUP, event_time_millis, caller.uid, false)
    }

    pub fn set_device_idle_mode(&self, enabled: bool) -> Result<bool, PowerError> {
        // LowPowerStandby observes the later ACTION_DEVICE_IDLE_MODE_CHANGED broadcast.
        // It is not called inline by this LocalService operation (nor by wake/sleep).
        // AOSP retains PMS.mLock across state, wake-lock reevaluation and the HAL call.
        let _lock = self.main_lock.enter();
        let changed = {
            let mut state = self.state()?;
            if state.device_idle == enabled {
                false
            } else {
                state.device_idle = enabled;
                true
            }
        };
        if changed {
            self.update_wake_lock_disabled_states()?;
            let light = self.state()?.light_device_idle;
            self.native
                .set_power_mode(MODE_DEVICE_IDLE, enabled || light)
                .map_err(PowerError::Environment)?;
        }
        Ok(changed)
    }

    pub fn set_light_device_idle_mode(&self, enabled: bool) -> Result<bool, PowerError> {
        // AOSP's light-idle LocalService mutation and HAL call share PMS.mLock.
        let _lock = self.main_lock.enter();
        let device_idle = {
            let mut state = self.state()?;
            if state.light_device_idle == enabled {
                return Ok(false);
            }
            state.light_device_idle = enabled;
            state.device_idle
        };
        self.native
            .set_power_mode(MODE_DEVICE_IDLE, enabled || device_idle)
            .map_err(PowerError::Environment)?;
        Ok(true)
    }

    /// PowerManagerInternal.setDeviceIdleWhitelist. The permanent list is replaced independently
    /// of the temporary list; only deep idle triggers immediate wake-lock reevaluation.
    pub fn set_device_idle_whitelist(&self, permanent: &[i32]) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let active = {
            let mut state = self.state()?;
            state.device_idle_whitelist = permanent.iter().copied().collect();
            state.device_idle
        };
        if active { self.update_wake_lock_disabled_states()?; }
        Ok(())
    }

    /// PowerManagerInternal.setDeviceIdleTempWhitelist, preserving the second distinct call and
    /// intermediate Power state visible between DeviceIdle's permanent and temporary publishes.
    pub fn set_device_idle_temp_whitelist(&self, temporary: &[i32]) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let active = {
            let mut state = self.state()?;
            state.device_idle_temp_whitelist = temporary.iter().copied().collect();
            state.device_idle
        };
        if active { self.update_wake_lock_disabled_states()?; }
        Ok(())
    }

    pub fn start_uid_changes(&self) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        self.state()?.uids_changing = true;
        Ok(())
    }

    pub fn finish_uid_changes(&self) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let changed = {
            let mut state = self.state()?;
            state.uids_changing = false;
            state.uids_changed
        };
        if changed {
            self.update_wake_lock_disabled_states()?;
            // Not a finally: an update/Notifier failure keeps this dirty bit set.
            self.state()?.uids_changed = false;
        }
        Ok(())
    }

    fn handle_uid_state_change(&self) -> Result<(), PowerError> {
        let batch = {
            let mut state = self.state()?;
            if state.uids_changing {
                state.uids_changed = true;
                true
            } else { false }
        };
        if !batch { self.update_wake_lock_disabled_states()?; }
        Ok(())
    }

    pub fn update_uid_proc_state(&self, uid: u32, proc_state: i32) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let should_update = {
            let mut state = self.state()?;
            let device_idle = state.device_idle;
            let standby_active = state.low_power_standby_active;
            let relevant = {
                let reference = state.uid_states.entry(uid)
                    .or_insert_with(|| Arc::new(Mutex::new(UidState::default()))).clone();
                let mut uid_state = reference.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let old = uid_state.proc_state;
                uid_state.proc_state = proc_state;
                uid_state.wake_lock_count > 0
                    && (device_idle
                        || standby_active
                        || (!uid_state.active
                            && (old <= PROCESS_STATE_RECEIVER)
                                != (proc_state <= PROCESS_STATE_RECEIVER)))
            };
            relevant
        };
        if should_update {
            self.handle_uid_state_change()?;
        }
        Ok(())
    }

    pub fn uid_active(&self, uid: u32) -> Result<(), PowerError> {
        self.set_uid_active(uid, true)
    }

    pub fn uid_idle(&self, uid: u32) -> Result<(), PowerError> {
        self.set_uid_active(uid, false)
    }

    fn set_uid_active(&self, uid: u32, active: bool) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let relevant = {
            let mut state = self.state()?;
            let reference = if active {
                state.uid_states.entry(uid).or_insert_with(|| Arc::new(Mutex::new(UidState {
                    proc_state: PROCESS_STATE_CACHED_EMPTY, ..UidState::default()
                }))).clone()
            } else {
                let Some(reference) = state.uid_states.get(&uid) else { return Ok(()); };
                reference.clone()
            };
            let mut uid_state = reference.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            uid_state.active = active;
            uid_state.wake_lock_count > 0
        };
        if relevant {
            self.handle_uid_state_change()?;
        }
        Ok(())
    }

    pub fn uid_gone(&self, uid: u32) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let relevant = {
            let mut state = self.state()?;
            let Some(reference) = state.uid_states.get(&uid).cloned() else { return Ok(()); };
            let count = {
                let mut fields = reference.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.proc_state = PROCESS_STATE_NONEXISTENT;
                fields.active = false;
                fields.wake_lock_count
            };
            state.uid_states.remove(&uid);
            (state.device_idle || state.low_power_standby_active) && count > 0
        };
        if relevant {
            self.handle_uid_state_change()?;
        }
        Ok(())
    }

    pub fn handle_battery_state_changed(&self) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        self.state()?.dirty |= DIRTY_BATTERY_STATE;
        self.update_power_state()
    }

    pub fn set_power_save_mode_enabled(
        &self,
        caller: &Caller,
        enabled: bool,
    ) -> Result<bool, PowerError> {
        if !self.has_permission(caller, Permission::PowerSaver)? {
            self.require_permission(caller, Permission::DevicePower)?;
        }
        // BinderService.setPowerSaveModeEnabled clears identity around setLowPowerModeInternal.
        let _identity = BinderCallingIdentity::clear();
        let _lock = self.main_lock.enter();
        let transition = self.state()?.battery_saver.set_manual(enabled);
        let changed = transition.is_some();
        self.apply_battery_saver_transition(transition)?;
        Ok(changed)
    }

    pub fn is_power_save_mode(&self) -> Result<bool, PowerError> {
        Ok(self.battery_saver_controller.is_enabled())
    }

    pub fn power_save_state(&self, service_type: i32) -> Result<PowerSaveState, PowerError> {
        Ok(self.battery_saver_controller.policy().power_save_state(service_type))
    }

    pub(in crate::native_power) fn register_low_power_mode_observer(
        &self, service_type: i32, listener: Arc<dyn crate::native_power::LowPowerModeListener>,
    ) {
        self.battery_saver_controller.add_listener(service_type, listener);
    }

    pub fn brightness_constraint(&self, constraint_type: i32) -> f32 {
        self.brightness_constraints
            .get(constraint_type as usize)
            .copied()
            .unwrap_or(f32::NAN)
    }

    pub fn are_auto_power_save_modes_enabled(&self) -> Result<bool, PowerError> {
        // AOSP reads live Context Resources here, outside mLock; this is not constructor data.
        self.construction.context.context_boolean_classified(
            crate::native_power::constructor_resources::r::CONFIG_ENABLEAUTOPOWERMODES)
            .map_err(|error| PowerError::Environment(error.message))
    }

    pub fn power_save_mode_trigger(&self) -> Result<i32, PowerError> {
        self.global_i32(SETTING_AUTOMATIC_POWER_SAVE, 0)
    }

    pub fn set_dynamic_power_save_hint(
        &self,
        caller: &Caller,
        enabled: bool,
        disable_threshold: i32,
    ) -> Result<bool, PowerError> {
        self.require_permission(caller, Permission::PowerSaver)?;
        self.construction
            .settings
            .put_global_i32(SETTING_DYNAMIC_THRESHOLD, disable_threshold)
            .map_err(PowerError::Settings)?;
        self.construction
            .settings
            .put_global_i32(SETTING_DYNAMIC_ENABLED, i32::from(enabled))
            .map_err(PowerError::Settings)?;
        self.refresh_settings()?;
        Ok(true)
    }

    pub fn low_power_standby_timeout_expired(&self) -> Result<(), PowerError> {
        let active = self.low_power_standby.timeout_expired(self.clock.elapsed_realtime_millis());
        if let Some(active) = active {
            self.apply_low_power_standby_active(active)?;
        }
        Ok(())
    }

    fn apply_low_power_standby_active(&self, _active: bool) -> Result<(), PowerError> {
        // Original LPS posts its own Handler notification, then looks up PMI/NetworkPolicy there.
        // It does not require either protocol to be supplied to PMS.systemReady.
        Err(PowerError::NotReady("LowPowerStandby Handler notifyActiveChanged/NetworkPolicy consumer"))
    }

    /// PowerManagerInternal.setLowPowerStandbyActive; consumes a Controller notification.
    /// This is PMS's own mLowPowerStandbyActive, not the Controller's mIsActive.
    pub fn set_low_power_standby_active(&self, active: bool) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        {
            let mut state = self.state()?;
            if state.low_power_standby_active == active { return Ok(()); }
            state.low_power_standby_active = active;
        }
        self.update_wake_lock_disabled_states()
    }

    /// PowerManagerInternal.setLowPowerStandbyAllowlist. Retain the supplied ordered
    /// UID array; the original consumer binary-searches it, without sorting/deduplicating.
    pub fn set_low_power_standby_allowlist(&self, uids: Vec<u32>) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let active = {
            let mut state = self.state()?;
            state.low_power_standby_allowlist = uids;
            state.low_power_standby_active
        };
        if active { self.update_wake_lock_disabled_states()?; }
        Ok(())
    }

    pub fn set_low_power_standby_enabled(
        &self,
        caller: &Caller,
        enabled: bool,
    ) -> Result<(), PowerError> {
        self.require_manage_low_power_standby(caller)?;
        if !self.low_power_standby.supported() {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "LowPowerStandbyController",
                "Low Power Standby cannot be enabled because it is not supported on this device");
            return Ok(());
        }
        self.construction
            .settings
            .put_global_i32(SETTING_LOW_POWER_STANDBY_ENABLED, i32::from(enabled))
            .map_err(PowerError::Settings)?;
        self.refresh_settings()?;
        self.notifier()?
            .notify(NotifierEvent::LowPowerStandbyEnabledChanged(enabled))
    }

    pub fn set_low_power_standby_active_during_maintenance(
        &self,
        caller: &Caller,
        active: bool,
    ) -> Result<(), PowerError> {
        self.require_manage_low_power_standby(caller)?;
        if !self.low_power_standby.supported() {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "LowPowerStandbyController",
                "Low Power Standby settings cannot be changed because it is not supported on this device");
            return Ok(());
        }
        self.construction
            .settings
            .put_global_i32(SETTING_LOW_POWER_STANDBY_MAINTENANCE, i32::from(active))
            .map_err(PowerError::Settings)?;
        self.refresh_settings()
    }

    pub fn force_low_power_standby_active(
        &self,
        caller: &Caller,
        active: bool,
    ) -> Result<(), PowerError> {
        self.require_manage_low_power_standby(caller)?;
        let change = self.low_power_standby.force_active(active, self.clock.elapsed_realtime_millis());
        if let Some(active) = change {
            self.apply_low_power_standby_active(active)?;
        }
        Ok(())
    }

    fn require_manage_low_power_standby(&self, caller: &Caller) -> Result<(), PowerError> {
        if self.has_permission(caller, Permission::DevicePower)? {
            Ok(())
        } else {
            self.require_permission(caller, Permission::ManageLowPowerStandby)
        }
    }

    pub fn set_low_power_standby_policy(
        self: &Arc<Self>,
        caller: &Caller,
        policy: Option<LowPowerStandbyPolicy>,
        scheduler: &dyn PowerScheduler,
    ) -> Result<(), PowerError> {
        self.require_manage_low_power_standby(caller)?;
        if !self.low_power_standby.replace_policy(policy)? { return Ok(()); }
        let effective = self.low_power_standby.policy().unwrap_or_default();
        let weak = Arc::downgrade(self);
        scheduler.post_main(Box::new(move || {
                let Some(authority) = weak.upgrade() else {
                    return;
                };
                let _ = authority.update_low_power_standby_allowlist();
                if let Ok(notifier) = authority.notifier() {
                    let _ = notifier
                        .notify(NotifierEvent::LowPowerStandbyPolicyChanged(effective));
                }
            }))
            .map_err(PowerError::Environment)
    }

    fn exempt_app_ids(&self) -> Result<BTreeSet<u32>, PowerError> {
        self.low_power_standby.exempt_app_ids()
    }

    pub fn update_low_power_standby_allowlist(&self) -> Result<(), PowerError> {
        self.low_power_standby.enqueue_allowlist_changed()
    }

    pub fn low_power_standby_allowed_reason_changed(
        &self,
        uid: u32,
        reason: u32,
        added: bool,
    ) -> Result<(), PowerError> {
        let changed = self.low_power_standby.allowed_reason_changed(uid, reason, added);
        if changed {
            self.update_low_power_standby_allowlist()?;
        }
        Ok(())
    }

    pub fn acquire_low_power_standby_ports(
        self: &Arc<Self>,
        caller: &Caller,
        mut token: SpIBinder,
        ports: Vec<StandbyPortDescription>,
    ) -> Result<(), PowerError> {
        self.require_permission(caller, Permission::SetLowPowerStandbyPorts)?;
        let _identity = BinderCallingIdentity::clear();
        let weak = Arc::downgrade(self);
        let dead_token = token.downgrade();
        let changed = self.low_power_standby.acquire_ports(token, caller.uid, ports, move || {
            let authority = weak.upgrade().ok_or_else(|| Box::new(PowerError::NullPointer(
                "LowPowerStandby owner released during death notification".into()))
                as Box<dyn std::error::Error + Send + Sync>)?;
            // A live record retains the Binder strongly. Failure to promote means an already
            // removed record; this avoids a Binder-list -> callback -> Binder reference cycle.
            if let Some(token) = dead_token.promote() {
                authority.release_low_power_standby_ports_internal(&token)
                    .map_err(|error| Box::new(error) as Box<dyn std::error::Error + Send + Sync>)?;
            }
            Ok(()) // Callback errors otherwise reach shared BinderProxy.sendDeathNotice handling.
        })?;
        if changed { self.notify_low_power_standby_ports_changed(caller.uid)?; }
        Ok(())
    }

    pub fn release_low_power_standby_ports(
        &self,
        caller: &Caller,
        token: &SpIBinder,
    ) -> Result<(), PowerError> {
        self.require_permission(caller, Permission::SetLowPowerStandbyPorts)?;
        let _identity = BinderCallingIdentity::clear();
        self.release_low_power_standby_ports_internal(token)
    }

    fn release_low_power_standby_ports_internal(&self, token: &SpIBinder) -> Result<(), PowerError> {
        if let Some(uid) = self.low_power_standby.release_ports(token)? {
            self.notify_low_power_standby_ports_changed(uid)?;
        }
        Ok(())
    }

    fn notify_low_power_standby_ports_changed(&self, uid: u32) -> Result<(), PowerError> {
        // Original short-circuit order: no Package/runtime lookup when ports are disabled.
        // Enabled-branch main-Handler/Context broadcast routing remains to be migrated.
        if self.low_power_standby.ports_enabled()
            && self.exempt_app_ids()?.contains(&(uid % PER_USER_RANGE)) {
            self.notifier()?.notify(NotifierEvent::LowPowerStandbyPortsChanged)?;
        }
        Ok(())
    }

    pub fn get_active_low_power_standby_ports(
        &self,
        caller: &Caller,
    ) -> Result<Vec<StandbyPortDescription>, PowerError> {
        self.require_manage_low_power_standby(caller)?;
        let _identity = BinderCallingIdentity::clear();
        if !self.low_power_standby.ports_enabled() { return Ok(Vec::new()); }
        let app_ids = self.exempt_app_ids()?;
        Ok(self.low_power_standby.active_ports(&app_ids))
    }

    pub fn force_suspend(&self, caller: &Caller) -> Result<bool, PowerError> {
        self.require_permission(caller, Permission::DevicePower)?;
        let _lock = self.main_lock.enter();
        self.state()?.force_suspend_active = true;
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let groups: Vec<i32> = self.state()?.power_groups.keys().copied().collect();
            for group_id in groups {
                let now = self.clock.uptime_millis();
                self.sleep_power_group(group_id, now, SleepReason::ForceSuspend, caller.uid)?;
            }
            self.update_wake_lock_disabled_states()?;
            self.native.force_suspend().map_err(PowerError::Environment)
        }));
        // Original finally applies even when a group callback or native suspend fails.
        self.state()?.force_suspend_active = false;
        self.update_wake_lock_disabled_states()?;
        match result {
            Ok(result) => result,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }

    pub fn set_power_boost(
        &self,
        caller: &Caller,
        boost: i32,
        duration_millis: i32,
    ) -> Result<(), PowerError> {
        self.require_permission(caller, Permission::DevicePower)?;
        if !self.state()?.system_ready {
            return Ok(());
        }
        self.native
            .set_power_boost(boost, duration_millis)
            .map_err(PowerError::Environment)
    }

    /// LocalService.setPowerBoost calls the original internal native-wrapper path directly.
    /// Unlike the Binder entry, this has no DEVICE_POWER check or mSystemReady early return.
    pub fn set_power_boost_internal(&self, boost: i32, duration_millis: i32)
        -> Result<(), PowerError> {
        self.native.set_power_boost(boost, duration_millis)
            .map_err(PowerError::Environment)
    }

    pub fn set_power_mode(
        &self,
        caller: &Caller,
        mode: i32,
        enabled: bool,
    ) -> Result<bool, PowerError> {
        self.require_permission(caller, Permission::DevicePower)?;
        let state = self.state()?;
        if !state.system_ready {
            return Ok(false);
        }
        if mode == 5 && enabled && self.battery_saver_controller.policy().full().disable_launch_boost {
            return Ok(false);
        }
        drop(state);
        self.native
            .set_power_mode(mode, enabled)
            .map_err(PowerError::Environment)
    }

    /// LocalService.setPowerMode calls the original internal native wrapper without the
    /// Binder permission or systemReady gate. The LAUNCH suppression stays in this owner.
    pub fn set_power_mode_internal(&self, mode: i32, enabled: bool) -> Result<(), PowerError> {
        if mode == 5 && enabled && self.battery_saver_controller.policy().full().disable_launch_boost {
            return Ok(());
        }
        self.native.set_power_mode(mode, enabled)
            .map(|_| ()).map_err(PowerError::Environment)
    }

    pub fn set_battery_discharge_prediction(
        &self,
        caller: &Caller,
        remaining_millis: i64,
        personalized: bool,
    ) -> Result<(), PowerError> {
        if !self.has_permission(caller, Permission::BatteryPrediction)? {
            self.require_permission(caller, Permission::DevicePower)?;
        }
        if remaining_millis <= 0 {
            return Err(PowerError::IllegalArgument(
                "time remaining must be positive".into(),
            ));
        }
        let now = self.clock.elapsed_realtime_millis();
        let mut state = self.state()?;
        if state.battery_status.powered {
            return Err(PowerError::IllegalState(
                "discharge prediction cannot be set while charging".into(),
            ));
        }
        if state.enhanced_discharge_updated_elapsed <= now {
            state.enhanced_discharge_end_elapsed = Some(now + remaining_millis);
            state.enhanced_discharge_updated_elapsed = now;
            state.enhanced_discharge_personalized = personalized;
        }
        Ok(())
    }

    pub fn battery_discharge_prediction(&self) -> Result<Option<i64>, PowerError> {
        let now = self.clock.elapsed_realtime_millis();
        {
            let state = self.state()?;
            if state.battery_status.powered {
                return Ok(None);
            }
            if let Some(end) = state.enhanced_discharge_end_elapsed {
                if end > now && now - state.enhanced_discharge_updated_elapsed < 30 * 60 * 1000 {
                    return Ok(Some(end - now));
                }
            }
        }
        let _stats = self.battery_stats.read().unwrap_or_else(|error| error.into_inner()).clone()
            .ok_or_else(|| PowerError::NullPointer("BatteryStats is null".into()))?;
        Err(PowerError::NotReady("BatteryStats.computeBatteryTimeRemaining query; not a PMS startup dependency"))
    }

    pub fn is_battery_discharge_prediction_personalized(&self) -> Result<bool, PowerError> {
        let now = self.clock.elapsed_realtime_millis();
        let state = self.state()?;
        Ok(state
            .enhanced_discharge_end_elapsed
            .map(|end| {
                end > now
                    && now - state.enhanced_discharge_updated_elapsed < 30 * 60 * 1000
                    && state.enhanced_discharge_personalized
            })
            .unwrap_or(false))
    }

    pub fn is_device_idle_mode(&self) -> Result<bool, PowerError> {
        Ok(self.state()?.device_idle)
    }

    pub fn is_light_device_idle_mode(&self) -> Result<bool, PowerError> {
        Ok(self.state()?.light_device_idle)
    }

    pub fn is_low_power_standby_supported(&self, caller: &Caller) -> Result<bool, PowerError> {
        self.require_manage_low_power_standby(caller)?;
        Ok(self.low_power_standby.supported())
    }

    pub fn is_low_power_standby_enabled(&self) -> Result<bool, PowerError> {
        Ok(self.low_power_standby.enabled())
    }

    pub fn low_power_standby_policy(
        &self,
        caller: &Caller,
    ) -> Result<Option<LowPowerStandbyPolicy>, PowerError> {
        self.require_manage_low_power_standby(caller)?;
        Ok(self.low_power_standby.policy())
    }

    pub fn is_exempt_from_low_power_standby(&self, uid: u32) -> Result<bool, PowerError> {
        if !self.is_low_power_standby_enabled()? {
            return Ok(true);
        }
        Ok(self.exempt_app_ids()?.contains(&(uid % PER_USER_RANGE)))
    }

    pub fn is_reason_allowed_in_low_power_standby(&self, reason: u32) -> Result<bool, PowerError> {
        Ok(self.low_power_standby.reason_allowed(reason))
    }

    pub fn is_feature_allowed_in_low_power_standby(
        &self,
        feature: &str,
    ) -> Result<bool, PowerError> {
        Ok(self.low_power_standby.feature_allowed(feature))
    }

    pub fn set_full_power_save_policy(
        &self,
        caller: &Caller,
        policy: BatterySaverPolicy,
    ) -> Result<bool, PowerError> {
        if !self.has_permission(caller, Permission::PowerSaver)? {
            self.require_permission(caller, Permission::DevicePower)?;
        }
        self.battery_saver_controller.set_full_policy(policy, 13)
    }

    pub fn full_power_save_policy(&self) -> Result<BatterySaverPolicy, PowerError> {
        Ok(self.battery_saver_controller.policy().full())
    }

    pub fn set_adaptive_power_save_policy(
        &self,
        caller: &Caller,
        policy: BatterySaverPolicy,
    ) -> Result<bool, PowerError> {
        if !self.has_permission(caller, Permission::PowerSaver)? {
            self.require_permission(caller, Permission::DevicePower)?;
        }
        let _lock = self.main_lock.enter();
        let mut state = self.state()?;
        state.battery_saver.last_adaptive_change_elapsed =
            self.clock.elapsed_realtime_millis();
        drop(state);
        self.battery_saver_controller.set_adaptive_policy(policy, 11)
    }

    pub fn set_adaptive_power_save_enabled(
        &self,
        caller: &Caller,
        enabled: bool,
    ) -> Result<bool, PowerError> {
        if !self.has_permission(caller, Permission::PowerSaver)? {
            self.require_permission(caller, Permission::DevicePower)?;
        }
        let _lock = self.main_lock.enter();
        {
            let mut state = self.state()?;
            state.battery_saver.last_adaptive_change_elapsed =
                self.clock.elapsed_realtime_millis();
        }
        self.battery_saver_controller.enable_adaptive(enabled, 11)
    }

    pub fn set_screen_brightness_override(&self, brightness: f32) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let brightness = (0.0..=1.0).contains(&brightness).then_some(brightness);
        {
            let mut state = self.state()?;
            if native_framework::native_brightness_conversion_client::float_equals(
                state.screen_brightness_override.unwrap_or(f32::NAN),
                brightness.unwrap_or(f32::NAN)) { return Ok(()); }
            state.screen_brightness_override = brightness;
            state.dirty |= DIRTY_SETTINGS;
        }
        self.update_power_state()
    }

    pub fn set_user_activity_timeout_override(
        &self,
        timeout_millis: i64,
    ) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        let timeout = (timeout_millis >= 0).then_some(timeout_millis);
        {
            let mut state = self.state()?;
            if state.user_activity_timeout_override_millis == timeout { return Ok(()); }
            state.user_activity_timeout_override_millis = timeout;
            unsafe { native_power_event_log_user_activity_timeout_override(timeout_millis) };
            state.dirty |= DIRTY_SETTINGS;
        }
        self.update_power_state()
    }

    pub fn set_user_inactive_override(&self) -> Result<(), PowerError> {
        self.state()?.user_inactive_override = true;
        self.update_power_state()
    }

    pub fn set_maximum_screen_off_timeout(
        &self,
        user_id: i32,
        timeout_millis: i64,
    ) -> Result<(), PowerError> {
        if user_id < 0 {
            native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "PowerManagerService",
                &format!("Attempt to set screen off timeout for invalid user: {user_id}"), None);
            return Ok(());
        }
        let _lock = self.main_lock.enter();
        let mut state = self.state()?;
        if user_id == 0 {
            state.maximum_screen_off_timeout_from_device_admin = timeout_millis;
        } else if timeout_millis == i64::MAX || timeout_millis == 0 {
            state.profile_power_state.remove(&user_id);
        } else if let Some(profile) = state.profile_power_state.get_mut(&user_id) {
            profile.screen_off_timeout_millis = timeout_millis;
        } else {
            state.profile_power_state.insert(user_id, ProfilePowerState { user_id,
                screen_off_timeout_millis: timeout_millis, wake_lock_summary: 0,
                last_user_activity_time_millis: self.clock.uptime_millis(), locking_notified: false });
            state.dirty |= DIRTY_WAKE_LOCKS;
        }
        state.dirty |= 1 << 5; // DIRTY_SETTINGS
        drop(state);
        self.update_power_state()
    }

    pub fn set_doze_override(
        &self,
        screen_state: i32,
        screen_brightness: i32,
    ) -> Result<(), PowerError> {
        let screen_state = if matches!(screen_state, 0 | 1 | 2 | 3 | 4 | 6) {
            screen_state
        } else {
            0
        };
        let screen_brightness = if (-1..=255).contains(&screen_brightness) {
            screen_brightness
        } else {
            -1
        };
        let _lock = self.main_lock.enter();
        let mut state = self.state()?;
        if state.doze_screen_state == screen_state && state.doze_screen_brightness == screen_brightness { return Ok(()); }
        state.doze_screen_state = screen_state;
        state.doze_screen_brightness = screen_brightness;
        state.doze_screen_brightness_float = native_framework::native_brightness_conversion_client::int_to_float(screen_brightness);
        state.dirty |= DIRTY_SETTINGS;
        drop(state);
        self.update_power_state()
    }

    pub fn set_draw_wake_lock_override(&self, keep_state: bool) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        {
            let mut state = self.state()?;
            if state.draw_wake_lock_override == keep_state { return Ok(()); }
            state.draw_wake_lock_override = keep_state;
            state.dirty |= DIRTY_SETTINGS;
        }
        self.update_power_state()
    }

    /// This Binder transaction is not published yet. Its actual Settings permission operation
    /// is required at the call boundary, not as a constructor dependency before PMS exists.
    pub fn set_stay_on_setting(&self, caller: &Caller, value: i32,
        check_and_note_write_settings: impl FnOnce(&Caller) -> Result<bool, PowerError>) -> Result<(), PowerError> {
        if caller.uid != 0
            && !check_and_note_write_settings(caller)?
        {
            return Ok(());
        }
        let _identity = BinderCallingIdentity::clear();
        self.construction
            .settings
            .put_global_i32("stay_on_while_plugged_in", value)
            .map_err(PowerError::Settings)?;
        Ok(())
    }

    pub fn boost_screen_brightness(
        &self,
        caller: &Caller,
        event_time_millis: i64,
    ) -> Result<(), PowerError> {
        self.require_permission(caller, Permission::DevicePower)?;
        let should_notify = {
            let mut state = self.state()?;
            let asleep = state
                .power_groups
                .get(&DEFAULT_DISPLAY_GROUP)
                .map(|group| group.wakefulness == Wakefulness::Asleep)
                .unwrap_or(true);
            if !state.system_ready
                || asleep
                || event_time_millis < state.last_screen_brightness_boost_time_millis
            {
                false
            } else {
                state.last_screen_brightness_boost_time_millis = event_time_millis;
                state.screen_brightness_boosted = true;
                true
            }
        };
        if should_notify {
            self.user_activity_internal(
                DEFAULT_DISPLAY,
                event_time_millis,
                UserActivityEvent::Other,
                0,
                caller.uid,
            )?;
            self.notifier()?
                .notify(NotifierEvent::ScreenBrightnessBoostChanged(true))?;
        }
        Ok(())
    }

    pub fn is_screen_brightness_boosted(&self) -> Result<bool, PowerError> {
        Ok(self.state()?.screen_brightness_boosted)
    }

    pub fn set_attention_light(
        &self,
        caller: &Caller,
        on: bool,
        color: i32,
    ) -> Result<(), PowerError> {
        self.require_permission(caller, Permission::DevicePower)?;
        let _identity = BinderCallingIdentity::clear();
        let light = {
            let _lock = self.main_lock.enter();
            if !self.state()?.system_ready { return Ok(()); }
            self.attention_light.read().unwrap_or_else(|error| error.into_inner()).clone()
        };
        // Original LightImpl call is OUTSIDE PMS mLock, but takes that light's own Monitor.
        if let Some(light) = light {
            light.set_flashing(color, 2, if on { 3 } else { 0 }, 0)
                .map_err(|error| PowerError::LocalService(native_framework::native_handler_runtime::CallbackFailure::new(error)))?;
        }
        Ok(())
    }

    pub fn set_doze_after_screen_off(
        &self,
        caller: &Caller,
        enabled: bool,
    ) -> Result<(), PowerError> {
        self.require_permission(caller, Permission::DevicePower)?;
        self.state()?.doze_after_screen_off = enabled;
        Ok(())
    }

    pub fn is_ambient_display_available(&self, caller: &Caller) -> Result<bool, PowerError> {
        self.require_permission(caller, Permission::ReadDreamState)?;
        let _identity = BinderCallingIdentity::clear();
        self.ambient_display_configuration.ambient_display_available()
            .map_err(|error| PowerError::Environment(error.message))
    }

    pub fn suppress_ambient_display(
        &self,
        caller: &Caller,
        token: String,
        suppress: bool,
    ) -> Result<(), PowerError> {
        self.require_permission(caller, Permission::WriteDreamState)?;
        if token.is_empty() {
            return Err(PowerError::IllegalArgument(
                "token must not be empty".into(),
            ));
        }
        let became_suppressed = {
            let mut state = self.state()?;
            let was_suppressed = !state.ambient_display_suppressions.is_empty();
            if suppress {
                state
                    .ambient_display_suppressions
                    .insert((caller.uid, token));
            } else {
                state
                    .ambient_display_suppressions
                    .remove(&(caller.uid, token));
            }
            !was_suppressed && !state.ambient_display_suppressions.is_empty()
        };
        if became_suppressed {
            self.dream_manager()?
                .stop_dream(false, "ambient display suppressed")
                .map_err(PowerError::LocalService)?;
        }
        Ok(())
    }

    pub fn is_ambient_display_suppressed_for_token(
        &self,
        caller: &Caller,
        token: &str,
    ) -> Result<bool, PowerError> {
        self.require_permission(caller, Permission::ReadDreamState)?;
        Ok(self
            .state()?
            .ambient_display_suppressions
            .contains(&(caller.uid, token.to_owned())))
    }

    pub fn is_ambient_display_suppressed_for_token_by_app(
        &self,
        caller: &Caller,
        token: &str,
        app_uid: u32,
    ) -> Result<bool, PowerError> {
        self.require_permission(caller, Permission::ReadDreamState)?;
        self.require_permission(caller, Permission::ReadDreamSuppression)?;
        let _identity = BinderCallingIdentity::clear();
        // AOSP calls the availability Binder method again after clearing identity;
        // its nested permission check observes the real current process identity.
        let transaction = BinderTransactionContext::capture();
        let self_caller = Caller { uid: transaction.calling_uid(), pid: transaction.calling_pid(),
            package_name: None };
        if !self.is_ambient_display_available(&self_caller)? { return Ok(false); }
        Ok(self
            .state()?
            .ambient_display_suppressions
            .contains(&(app_uid, token.to_owned())))
    }

    pub fn is_ambient_display_suppressed(&self) -> Result<bool, PowerError> {
        Ok(!self.state()?.ambient_display_suppressions.is_empty())
    }

    // The same process-owned ShutdownThread/checkpoint edge must be supplied by composition
    // at the operation boundary. Power still owns permission, caller capture and identity clear;
    // no unavailable-owner fallback or second shutdown authority is created here.
    pub fn reboot(
        &self,
        caller: &Caller,
        shutdown: Option<&dyn ShutdownEffects>,
        confirm: bool,
        reason: Option<&str>,
        wait: bool,
    ) -> Result<(), PowerError> {
        self.require_permission(caller, Permission::Reboot)?;
        if matches!(reason, Some("recovery" | "recovery-update")) {
            self.require_permission(caller, Permission::Recovery)?;
        }
        let shutdown = shutdown.ok_or(PowerError::NotReady("Power ShutdownThread"))?;
        shutdown.record_checkpoint(caller.pid, reason)?;
        let _identity = crate::native_power::native_bridge::PowerCallingIdentity::clear();
        // PMS mHandler is established by its constructor. The original gate reads only
        // mSystemReady here, after checkpoint recording and identity clear.
        let system_ready = self.state()?.system_ready;
        shutdown.reboot(confirm, reason, wait, system_ready)
    }

    pub fn reboot_safe_mode(
        &self,
        caller: &Caller,
        shutdown: Option<&dyn ShutdownEffects>,
        confirm: bool,
        wait: bool,
    ) -> Result<(), PowerError> {
        self.require_permission(caller, Permission::Reboot)?;
        let shutdown = shutdown.ok_or(PowerError::NotReady("Power ShutdownThread"))?;
        shutdown.record_checkpoint(caller.pid, Some("safemode"))?;
        let _identity = crate::native_power::native_bridge::PowerCallingIdentity::clear();
        let system_ready = self.state()?.system_ready;
        shutdown.reboot_safe_mode(confirm, wait, system_ready)
    }

    pub fn shutdown(
        &self,
        caller: &Caller,
        shutdown: Option<&dyn ShutdownEffects>,
        confirm: bool,
        reason: Option<&str>,
        wait: bool,
    ) -> Result<(), PowerError> {
        self.require_permission(caller, Permission::Reboot)?;
        let shutdown = shutdown.ok_or(PowerError::NotReady("Power ShutdownThread"))?;
        shutdown.record_checkpoint(caller.pid, reason)?;
        let _identity = crate::native_power::native_bridge::PowerCallingIdentity::clear();
        let system_ready = self.state()?.system_ready;
        shutdown.shutdown(confirm, reason, wait, system_ready)
    }

    pub fn crash(&self, caller: &Caller, shutdown: &dyn ShutdownEffects, message: &str) -> Result<(), PowerError> {
        self.require_permission(caller, Permission::Reboot)?;
        let _identity = crate::native_power::native_bridge::PowerCallingIdentity::clear();
        shutdown.crash_system_server(message)
    }

    pub fn last_shutdown_reason(&self, caller: &Caller, shutdown: &dyn ShutdownEffects) -> Result<i32, PowerError> {
        self.require_permission(caller, Permission::DevicePower)?;
        let _identity = crate::native_power::native_bridge::PowerCallingIdentity::clear();
        shutdown.last_shutdown_reason()
    }

    pub fn last_sleep_reason(&self, caller: &Caller) -> Result<i32, PowerError> {
        self.require_permission(caller, Permission::DevicePower)?;
        Ok(self.state()?.last_sleep_reason)
    }

    pub fn is_display_interactive(
        &self,
        display_id: i32,
        caller_uid: u32,
    ) -> Result<bool, PowerError> {
        let _lock = self.main_lock.enter();
        let info = self
            .display_manager()?
            .display_info(display_id)
            .map_err(PowerError::LocalService)?;
        let Some(info) = info else {
            native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "PowerManagerService",
                &format!("Did not find DisplayInfo for displayId {display_id}"));
            return Ok(false);
        };
        let uid = caller_uid as i32;
        if !info.has_access(uid).map_err(|error|
            PowerError::LocalService(native_framework::native_handler_runtime::CallbackFailure::new(error)))? {
            return Err(PowerError::Security(format!("uid {uid} does not have access to display {display_id}")));
        }
        let interactive = self.state()?.power_groups.get(&info.display_group_id)
            .map(|group| group.wakefulness.is_interactive());
        match interactive {
            Some(value) => Ok(value),
            None => {
                native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, "PowerManagerService",
                    &format!("Did not find PowerGroup for displayId {display_id}"));
                Ok(false)
            }
        }
    }

    pub fn was_device_idle_for(&self, duration_millis: i64) -> Result<bool, PowerError> {
        let now = self.clock.uptime_millis();
        Ok(self
            .state()?
            .power_groups
            .get(&DEFAULT_DISPLAY_GROUP)
            .map(|group| group.last_user_activity_time_millis + duration_millis < now)
            .unwrap_or(false))
    }

    fn on_proximity_changed(&self, positive: bool) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        {
            let mut state = self.state()?;
            state.proximity_positive = positive;
            if !positive { state.intercepted_power_key_for_proximity = false; }
            state.dirty |= DIRTY_PROXIMITY_POSITIVE;
        }
        if !positive {
            self.user_activity_no_update(DEFAULT_DISPLAY_GROUP, self.clock.uptime_millis(),
                UserActivityEvent::Other, 0, SYSTEM_UID)?;
        }
        self.update_power_state()
    }

    fn on_display_state_change(&self, all_inactive: bool, all_off: bool) -> Result<(), PowerError> {
        let _lock = self.main_lock.enter();
        // setPowerModeInternal does NOT have the Binder method's systemReady/permission gate.
        self.native.set_power_mode(MODE_DISPLAY_INACTIVE, all_inactive).map_err(PowerError::Environment)?;
        if all_off {
            if !self.state()?.decouple_hal_interactive_from_display { self.set_hal_interactive(false)?; }
            if !self.state()?.decouple_hal_auto_suspend_from_display { self.set_hal_auto_suspend(true)?; }
        } else {
            if !self.state()?.decouple_hal_auto_suspend_from_display { self.set_hal_auto_suspend(false)?; }
            if !self.state()?.decouple_hal_interactive_from_display { self.set_hal_interactive(true)?; }
        }
        Ok(())
    }

    fn set_hal_interactive(&self, enabled: bool) -> Result<(), PowerError> {
        {
            let mut state = self.state()?;
            if state.hal_interactive == enabled { return Ok(()); }
            state.hal_interactive = enabled; // Original state commits BEFORE Trace/native call.
        }
        unsafe { native_power_hal_trace_begin(true, enabled) };
        let _trace = WakefulnessTrace;
        self.native.set_power_mode(MODE_INTERACTIVE, enabled).map(|_| ()).map_err(PowerError::Environment)
    }

    fn set_hal_auto_suspend(&self, enabled: bool) -> Result<(), PowerError> {
        {
            let mut state = self.state()?;
            if state.hal_auto_suspend == enabled { return Ok(()); }
            state.hal_auto_suspend = enabled;
        }
        unsafe { native_power_hal_trace_begin(false, enabled) };
        let _trace = WakefulnessTrace;
        self.native.set_auto_suspend(enabled).map_err(PowerError::Environment)
    }

    pub fn intercept_power_key_down(&self) -> Result<bool, PowerError> {
        let _monitor = self.main_lock.enter();
        let intercept = {
            let state = self.state()?;
            state.proximity_positive && !state.intercepted_power_key_for_proximity
        };
        if intercept {
            self.display_manager()?
                .ignore_proximity_sensor_until_changed()
                .map_err(PowerError::LocalService)?;
            self.state()?.intercepted_power_key_for_proximity = true;
        }
        Ok(intercept)
    }

    pub fn is_interactive(&self) -> Result<bool, PowerError> {
        Ok(self.state()?.wakefulness_raw.is_interactive())
    }

    pub fn snapshot(&self) -> Result<PowerSnapshot, PowerError> {
        let state = self.state()?;
        Ok(PowerSnapshot {
            system_ready: state.system_ready,
            boot_completed: state.boot_completed,
            degraded: state.degraded,
            wakefulness: state.wakefulness_raw,
            wake_locks: state
                .wake_locks
                .iter()
                .map(WakeLockRecord::info)
                .collect(),
            device_idle: state.device_idle,
            light_device_idle: state.light_device_idle,
            low_power_standby_active: state.low_power_standby_active,
            low_power_standby_enabled: self.low_power_standby.enabled(),
            battery_saver_state: state.battery_saver.state,
            battery_saver_enabled: self.battery_saver_controller.is_full_enabled(),
            holding_booting_blocker: state.holding_booting_blocker,
            holding_wake_lock_blocker: state.holding_wake_lock_blocker,
            holding_display_blocker: state.holding_display_blocker,
            hal_auto_suspend: state.hal_auto_suspend,
            hal_interactive: state.hal_interactive,
        })
    }
}
