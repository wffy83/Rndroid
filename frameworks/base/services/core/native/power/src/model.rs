// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use binder::SpIBinder;

pub use super::caller::{Caller, PER_USER_RANGE, SYSTEM_UID};

pub const FIRST_APPLICATION_UID: u32 = 10_000;
pub const INVALID_DISPLAY: i32 = -1;
pub const INVALID_DISPLAY_GROUP: i32 = -1;
pub const DEFAULT_DISPLAY: i32 = 0;
pub const DEFAULT_DISPLAY_GROUP: i32 = 0;

pub const WAKE_LOCK_LEVEL_MASK: u32 = 0x0000_ffff;
pub const PARTIAL_WAKE_LOCK: u32 = 0x0000_0001;
pub const SCREEN_DIM_WAKE_LOCK: u32 = 0x0000_0006;
pub const SCREEN_BRIGHT_WAKE_LOCK: u32 = 0x0000_000a;
pub const FULL_WAKE_LOCK: u32 = 0x0000_001a;
pub const PROXIMITY_SCREEN_OFF_WAKE_LOCK: u32 = 0x0000_0020;
pub const DOZE_WAKE_LOCK: u32 = 0x0000_0040;
pub const DRAW_WAKE_LOCK: u32 = 0x0000_0080;
pub const ACQUIRE_CAUSES_WAKEUP: u32 = 0x1000_0000;
pub const ON_AFTER_RELEASE: u32 = 0x2000_0000;
pub const SYSTEM_WAKELOCK: u32 = 0x8000_0000;
pub const RELEASE_FLAG_WAIT_FOR_NO_PROXIMITY: u32 = 1;
pub const GO_TO_SLEEP_FLAG_NO_DOZE: u32 = 1;
pub const GO_TO_SLEEP_FLAG_SOFT_SLEEP: u32 = 2;
pub const USER_ACTIVITY_FLAG_NO_CHANGE_LIGHTS: u32 = 1;
pub const USER_ACTIVITY_FLAG_INDIRECT: u32 = 2;

pub const PROCESS_STATE_BOUND_TOP: i32 = 3;
pub const PROCESS_STATE_BOUND_FOREGROUND_SERVICE: i32 = 5;
pub const PROCESS_STATE_RECEIVER: i32 = 12;
pub const PROCESS_STATE_TOP_SLEEPING: i32 = 13;
pub const PROCESS_STATE_CACHED_EMPTY: i32 = 19;
pub const PROCESS_STATE_NONEXISTENT: i32 = 20;

pub const LOW_POWER_STANDBY_ALLOWED_REASON_VOICE_INTERACTION: u32 = 1;
pub const LOW_POWER_STANDBY_ALLOWED_REASON_TEMP_POWER_SAVE_ALLOWLIST: u32 = 1 << 1;
pub const LOW_POWER_STANDBY_ALLOWED_REASON_ONGOING_CALL: u32 = 1 << 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Permission {
    WakeLock,
    DevicePower,
    UpdateDeviceStats,
    UserActivity,
    TurnScreenOn,
    PowerSaver,
    BatteryPrediction,
    ManageLowPowerStandby,
    SetLowPowerStandbyPorts,
    ReadDreamState,
    ReadDreamSuppression,
    WriteDreamState,
    Reboot,
    Recovery,
}

impl Permission {
    pub(in crate::native_power) fn manifest_name(self) -> &'static str {
        match self {
            Self::WakeLock => "android.permission.WAKE_LOCK",
            Self::DevicePower => "android.permission.DEVICE_POWER",
            Self::UpdateDeviceStats => "android.permission.UPDATE_DEVICE_STATS",
            Self::UserActivity => "android.permission.USER_ACTIVITY",
            Self::TurnScreenOn => "android.permission.TURN_SCREEN_ON",
            Self::PowerSaver => "android.permission.POWER_SAVER",
            Self::BatteryPrediction => "android.permission.BATTERY_PREDICTION",
            Self::ManageLowPowerStandby => "android.permission.MANAGE_LOW_POWER_STANDBY",
            Self::SetLowPowerStandbyPorts => "android.permission.SET_LOW_POWER_STANDBY_PORTS",
            Self::ReadDreamState => "android.permission.READ_DREAM_STATE",
            Self::ReadDreamSuppression => "android.permission.READ_DREAM_SUPPRESSION",
            Self::WriteDreamState => "android.permission.WRITE_DREAM_STATE",
            Self::Reboot => "android.permission.REBOOT",
            Self::Recovery => "android.permission.RECOVERY",
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum PowerError {
    Security(String),
    IllegalArgument(String),
    IllegalState(String),
    NullPointer(String),
    DeathLink(native_framework::native_binder_death::DeathLinkError),
    DeathUnlink(native_framework::native_binder_death::DeathLinkError),
    NotReady(&'static str),
    Environment(String),
    /// Retains an original non-Status failure from a reached Notifier dependency.
    Notifier(native_framework::native_handler_runtime::CallbackFailure),
    /// Retains ShutdownCheckPoints/ShutdownThread's original failure at its catch boundary.
    Shutdown(native_framework::native_handler_runtime::CallbackFailure),
    LocalService(native_framework::native_handler_runtime::CallbackFailure),
    Persistence(native_framework::native_handler_runtime::CallbackFailure),
    Construction(native_framework::native_handler_runtime::CallbackFailure),
    /// Retains Context's original status/local exception; never turns it into IllegalState.
    Context(binder::Status),
    /// Retains Context.sendBroadcastAsUser's original status and transport classification.
    Broadcast(native_framework::native_activity_thread_runtime::BroadcastSendError),
    Settings(native_framework::native_content_runtime::ContentError),
}

impl fmt::Display for PowerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Security(message)
            | Self::IllegalArgument(message)
            | Self::IllegalState(message)
            | Self::NullPointer(message)
            | Self::Environment(message) => formatter.write_str(message),
            Self::NotReady(owner) => write!(formatter, "{owner} is not ready"),
            Self::LocalService(cause) | Self::Persistence(cause) | Self::Construction(cause)
            | Self::Notifier(cause) | Self::Shutdown(cause) => fmt::Display::fmt(cause, formatter),
            Self::DeathLink(cause) | Self::DeathUnlink(cause) => fmt::Display::fmt(cause, formatter),
            Self::Context(cause) => fmt::Display::fmt(cause, formatter),
            Self::Broadcast(cause) => fmt::Display::fmt(cause, formatter),
            Self::Settings(cause) => fmt::Display::fmt(cause, formatter),
        }
    }
}

impl std::error::Error for PowerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::LocalService(cause) | Self::Persistence(cause) | Self::Construction(cause)
            | Self::Notifier(cause) | Self::Shutdown(cause) => Some(cause),
            Self::DeathLink(cause) | Self::DeathUnlink(cause) => Some(cause),
            Self::Context(cause) => Some(cause),
            Self::Broadcast(cause) => Some(cause),
            Self::Settings(cause) => Some(cause),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum Wakefulness {
    Asleep = 0,
    Awake = 1,
    Dreaming = 2,
    Dozing = 3,
}

impl Wakefulness {
    pub fn is_interactive(self) -> bool {
        matches!(self, Self::Awake | Self::Dreaming)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum SleepReason {
    Application = 0,
    DeviceAdmin = 1,
    Timeout = 2,
    LidSwitch = 3,
    PowerButton = 4,
    Hdmi = 5,
    SleepButton = 6,
    Accessibility = 7,
    ForceSuspend = 8,
    Inattentive = 9,
    Quiescent = 10,
    DisplayGroupRemoved = 11,
    DisplayGroupsTurnedOff = 12,
    DeviceFold = 13,
    Raw(i32),
}
impl SleepReason {
    pub fn from_raw(value: i32) -> Self {
        match value {
            0 => Self::Application, 1 => Self::DeviceAdmin, 2 => Self::Timeout,
            3 => Self::LidSwitch, 4 => Self::PowerButton, 5 => Self::Hdmi,
            6 => Self::SleepButton, 7 => Self::Accessibility, 8 => Self::ForceSuspend,
            9 => Self::Inattentive, 10 => Self::Quiescent, 11 => Self::DisplayGroupRemoved,
            12 => Self::DisplayGroupsTurnedOff, 13 => Self::DeviceFold,
            other => Self::Raw(other),
        }
    }
    pub fn raw(self) -> i32 {
        match self {
            Self::Application => 0, Self::DeviceAdmin => 1, Self::Timeout => 2,
            Self::LidSwitch => 3, Self::PowerButton => 4, Self::Hdmi => 5,
            Self::SleepButton => 6, Self::Accessibility => 7, Self::ForceSuspend => 8,
            Self::Inattentive => 9, Self::Quiescent => 10, Self::DisplayGroupRemoved => 11,
            Self::DisplayGroupsTurnedOff => 12, Self::DeviceFold => 13,
            Self::Raw(value) => value,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum WakeReason {
    Unknown = 0,
    PowerButton = 1,
    Application = 2,
    PluggedIn = 3,
    Gesture = 4,
    CameraLaunch = 5,
    WakeKey = 6,
    WakeMotion = 7,
    Hdmi = 8,
    Lid = 9,
    DisplayGroupAdded = 10,
    DisplayGroupTurnedOn = 11,
    UnfoldDevice = 12,
    DreamFinished = 13,
    Tilt = 14,
    Tap = 15,
    Lift = 16,
    Biometric = 17,
    Raw(i32),
}
impl WakeReason {
    pub fn from_raw(value: i32) -> Self {
        match value {
            0 => Self::Unknown, 1 => Self::PowerButton, 2 => Self::Application,
            3 => Self::PluggedIn, 4 => Self::Gesture, 5 => Self::CameraLaunch,
            6 => Self::WakeKey, 7 => Self::WakeMotion, 8 => Self::Hdmi, 9 => Self::Lid,
            10 => Self::DisplayGroupAdded, 11 => Self::DisplayGroupTurnedOn,
            12 => Self::UnfoldDevice, 13 => Self::DreamFinished, 14 => Self::Tilt,
            15 => Self::Tap, 16 => Self::Lift, 17 => Self::Biometric,
            other => Self::Raw(other),
        }
    }
    pub fn raw(self) -> i32 {
        match self {
            Self::Unknown => 0, Self::PowerButton => 1, Self::Application => 2,
            Self::PluggedIn => 3, Self::Gesture => 4, Self::CameraLaunch => 5,
            Self::WakeKey => 6, Self::WakeMotion => 7, Self::Hdmi => 8,
            Self::Lid => 9, Self::DisplayGroupAdded => 10, Self::DisplayGroupTurnedOn => 11,
            Self::UnfoldDevice => 12, Self::DreamFinished => 13, Self::Tilt => 14,
            Self::Tap => 15, Self::Lift => 16, Self::Biometric => 17,
            Self::Raw(value) => value,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserActivityEvent {
    Other,
    Button,
    Touch,
    Accessibility,
    Attention,
    FaceDown,
    DeviceState,
    Raw(i32),
}
impl UserActivityEvent {
    pub fn from_raw(value: i32) -> Self {
        match value {
            0 => Self::Other, 1 => Self::Button, 2 => Self::Touch,
            3 => Self::Accessibility, 4 => Self::Attention, 5 => Self::FaceDown,
            6 => Self::DeviceState, other => Self::Raw(other),
        }
    }
    pub fn raw(self) -> i32 {
        match self {
            Self::Other => 0, Self::Button => 1, Self::Touch => 2,
            Self::Accessibility => 3, Self::Attention => 4, Self::FaceDown => 5,
            Self::DeviceState => 6, Self::Raw(value) => value,
        }
    }
}

pub use native_framework::native_power_manager_interface::{WorkSource, WorkSourceEntry};

#[derive(Clone)]
pub struct WakeLockRequest {
    /// The exact `IBinder` created by `PowerManager.WakeLock`.  Keeping the strong handle in the
    /// sole Power owner preserves object identity and permits the owner to link remote death.
    pub token: SpIBinder,
    pub display_id: i32,
    pub flags: u32,
    pub tag: String,
    pub package_name: String,
    pub work_source: Option<WorkSource>,
    pub history_tag: Option<String>,
    /// Original IWakeLockCallback Binder, retained unchanged through the Notifier payload.
    pub callback: Option<SpIBinder>,
}

impl fmt::Debug for WakeLockRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WakeLockRequest")
            .field("token", &self.token)
            .field("display_id", &self.display_id)
            .field("flags", &format_args!("{:#x}", self.flags))
            .field("tag", &self.tag)
            .field("package_name", &self.package_name)
            .field("work_source", &self.work_source)
            .field("history_tag", &self.history_tag)
            .field("callback", &self.callback.as_ref().map(|_| "callback"))
            .finish()
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WakeLockInfo {
    pub token: SpIBinder,
    pub display_id: i32,
    pub flags: u32,
    pub tag: String,
    pub package_name: String,
    pub work_source: Option<WorkSource>,
    pub history_tag: Option<String>,
    pub owner_uid: u32,
    pub owner_pid: i32,
    pub disabled: bool,
    pub acquire_time_millis: i64,
    pub callback: Option<SpIBinder>,
}

pub fn validate_wake_lock(flags: u32, tag: &str) -> Result<(), PowerError> {
    native_framework::native_power_manager_interface::validate_wake_lock_parameters(flags, Some(tag)).map_err(PowerError::Context)
}

pub fn is_screen_lock(flags: u32) -> bool {
    matches!(
        flags & WAKE_LOCK_LEVEL_MASK,
        SCREEN_DIM_WAKE_LOCK | SCREEN_BRIGHT_WAKE_LOCK | FULL_WAKE_LOCK
    )
}

pub use native_framework::native_display_manager_internal::DisplayPowerRequest;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum DisplayPowerPolicy {
    Off = 0,
    Doze = 1,
    Dim = 2,
    Bright = 3,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PowerGroupState {
    pub group_id: i32,
    pub wakefulness: Wakefulness,
    pub ready: bool,
    pub powering_on: bool,
    pub sandman_summoned: bool,
    pub supports_sandman: bool,
    pub wake_lock_summary: u32,
    pub user_activity_summary: u32,
    pub display_power_request: DisplayPowerRequest,
    pub last_wake_time_millis: i64,
    pub last_sleep_time_millis: i64,
    pub last_user_activity_time_millis: i64,
    pub last_user_activity_time_no_change_lights_millis: i64,
    pub last_user_activity_event: UserActivityEvent,
    pub last_sleep_reason: SleepReason,
}

impl PowerGroupState {
    pub(in crate::native_power) fn new(group_id: i32, supports_sandman: bool, event_time: i64) -> Self {
        Self { group_id, wakefulness: Wakefulness::Awake, ready: false,
            powering_on: false, sandman_summoned: false, supports_sandman,
            wake_lock_summary: 0, user_activity_summary: 0,
            display_power_request: DisplayPowerRequest::default(),
            last_wake_time_millis: event_time, last_sleep_time_millis: event_time,
            // Both PowerGroup constructors leave the user-activity fields at Java's zero.
            last_user_activity_time_millis: 0, last_user_activity_time_no_change_lights_millis: 0,
            last_user_activity_event: UserActivityEvent::Other,
            last_sleep_reason: SleepReason::Application }
    }
}

impl PowerGroupState {
    /// Original PowerGroup.getDesiredScreenPolicyLocked. Power owns this decision;
    /// Display receives the policy, not PMS's raw wakefulness/quiescent state.
    pub fn desired_screen_policy(&self, quiescent: bool, doze_after_screen_off: bool,
        boot_completed: bool, brightness_boost: bool) -> DisplayPowerPolicy {
        if self.wakefulness == Wakefulness::Asleep || quiescent { return DisplayPowerPolicy::Off; }
        if self.wakefulness == Wakefulness::Dozing {
            if self.wake_lock_summary & (1 << 6) != 0 { return DisplayPowerPolicy::Doze; }
            if doze_after_screen_off { return DisplayPowerPolicy::Off; }
        }
        if self.wake_lock_summary & (1 << 1) != 0 || !boot_completed
            || self.user_activity_summary & 1 != 0 || brightness_boost {
            DisplayPowerPolicy::Bright
        } else { DisplayPowerPolicy::Dim }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UidState {
    pub proc_state: i32,
    pub active: bool,
    pub wake_lock_count: i32,
}

impl Default for UidState {
    fn default() -> Self {
        Self {
            proc_state: PROCESS_STATE_NONEXISTENT,
            active: false,
            wake_lock_count: 0,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LowPowerStandbyPolicy {
    pub identifier: String,
    pub exempt_packages: BTreeSet<Option<String>>,
    pub allowed_reasons: u32,
    pub allowed_features: BTreeSet<Option<String>>,
}

impl Default for LowPowerStandbyPolicy {
    fn default() -> Self {
        Self {
            identifier: "DEFAULT_POLICY".into(),
            exempt_packages: BTreeSet::new(),
            allowed_reasons: LOW_POWER_STANDBY_ALLOWED_REASON_VOICE_INTERACTION,
            allowed_features: BTreeSet::new(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StandbyPortDescription {
    pub protocol: i32,
    pub port_matcher: i32,
    pub port_number: i32,
    pub local_address: Option<Vec<u8>>,
}

pub fn validate_standby_ports(ports: &[StandbyPortDescription]) -> Result<(), PowerError> {
    for port in ports {
        if !(0..=0xffff).contains(&port.port_number) {
            return Err(PowerError::IllegalArgument(format!(
                "port out of range:{}",
                port.port_number
            )));
        }
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct BatterySaverPolicy {
    pub advertise_is_enabled: bool,
    pub defer_full_backup: bool,
    pub defer_key_value_backup: bool,
    pub disable_animation: bool,
    pub disable_aod: bool,
    pub disable_launch_boost: bool,
    pub disable_optional_sensors: bool,
    pub disable_vibration: bool,
    pub enable_brightness_adjustment: bool,
    pub adjust_brightness_factor: f32,
    pub enable_data_saver: bool,
    pub enable_firewall: bool,
    pub enable_night_mode: bool,
    pub enable_quick_doze: bool,
    pub force_all_apps_standby: bool,
    pub force_background_check: bool,
    pub location_mode: i32,
    pub sound_trigger_mode: i32,
}

impl PartialEq for BatterySaverPolicy {
    fn eq(&self, other: &Self) -> bool {
        // Policy.equals uses Float.compare, not primitive float ==. Canonical NaNs compare
        // equal; signed zeros remain distinct for actual API-config policies.
        let bits = |value: f32| if value.is_nan() { 0x7fc0_0000 } else { value.to_bits() };
        bits(self.adjust_brightness_factor) == bits(other.adjust_brightness_factor)
            && self.advertise_is_enabled == other.advertise_is_enabled
            && self.defer_full_backup == other.defer_full_backup
            && self.defer_key_value_backup == other.defer_key_value_backup
            && self.disable_animation == other.disable_animation
            && self.disable_aod == other.disable_aod
            && self.disable_launch_boost == other.disable_launch_boost
            && self.disable_optional_sensors == other.disable_optional_sensors
            && self.disable_vibration == other.disable_vibration
            && self.enable_brightness_adjustment == other.enable_brightness_adjustment
            && self.enable_data_saver == other.enable_data_saver
            && self.enable_firewall == other.enable_firewall
            && self.enable_night_mode == other.enable_night_mode
            && self.enable_quick_doze == other.enable_quick_doze
            && self.force_all_apps_standby == other.force_all_apps_standby
            && self.force_background_check == other.force_background_check
            && self.location_mode == other.location_mode
            && self.sound_trigger_mode == other.sound_trigger_mode
    }
}

impl Default for BatterySaverPolicy {
    fn default() -> Self {
        Self {
            advertise_is_enabled: true,
            defer_full_backup: true,
            defer_key_value_backup: true,
            disable_animation: false,
            disable_aod: true,
            disable_launch_boost: true,
            disable_optional_sensors: true,
            disable_vibration: true,
            enable_brightness_adjustment: false,
            adjust_brightness_factor: 0.5,
            enable_data_saver: false,
            enable_firewall: true,
            enable_night_mode: true,
            enable_quick_doze: true,
            force_all_apps_standby: true,
            force_background_check: true,
            location_mode: 3,
            sound_trigger_mode: 1,
        }
    }
}

impl BatterySaverPolicy {
    /// Original OFF_POLICY, also the default adaptive policy.
    pub(in crate::native_power) fn off() -> Self {
        Self {
            advertise_is_enabled: false,
            defer_full_backup: false,
            defer_key_value_backup: false,
            disable_animation: false,
            disable_aod: false,
            disable_launch_boost: false,
            disable_optional_sensors: false,
            disable_vibration: false,
            enable_brightness_adjustment: false,
            adjust_brightness_factor: 1.0,
            enable_data_saver: false,
            enable_firewall: false,
            enable_night_mode: false,
            enable_quick_doze: false,
            force_all_apps_standby: false,
            force_background_check: false,
            location_mode: 0,
            sound_trigger_mode: 0,
        }
    }
}

// One original android.os.PowerSaveState, allocated/constructed by Framework's value owner.
pub use native_framework::native_power_manager_values::PowerSaveState;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BatteryStatus {
    pub powered: bool,
    pub plug_type: i32,
    pub level: i32,
    pub low: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum NotifierEvent {
    WakeLockAcquired(WakeLockInfo),
    WakeLockChanging {
        old: WakeLockInfo,
        new: WakeLockInfo,
    },
    WakeLockReleased(WakeLockInfo),
    LongPartialWakeLockStarted(WakeLockInfo),
    LongPartialWakeLockFinished(WakeLockInfo),
    WakefulnessStarted {
        group_id: i32,
        wakefulness: Wakefulness,
        reason: i32,
        event_time_millis: i64,
    },
    GlobalWakefulnessStarted {
        wakefulness: Wakefulness,
        reason: i32,
        event_time_millis: i64,
    },
    WakeUp {
        reason: i32,
        details: Option<String>,
        uid: u32,
        op_package_name: Option<String>,
        op_uid: u32,
    },
    WakefulnessFinished,
    GroupRemoved(i32),
    LowPowerStandbyEnabledChanged(bool),
    LowPowerStandbyPolicyChanged(LowPowerStandbyPolicy),
    LowPowerStandbyPortsChanged,
    ScreenBrightnessBoostChanged(bool),
}

pub type UidAllowedReasons = BTreeMap<u32, u32>;
