// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 DeviceIdleController-owned value types.

use std::collections::BTreeSet;

/// Number of Android UIDs allocated to each user.
pub const USER_ID_RANGE: i32 = 100_000;
/// Android system-server UID.
pub const SYSTEM_UID: i32 = 1_000;
/// Primary Android system user identifier.
pub const USER_SYSTEM: i32 = 0;

/// Unspecified temporary-allowlist reason.
pub const REASON_UNKNOWN: i32 = 0;
/// Reason value indicating that a temporary exemption was denied.
pub const REASON_DENIED: i32 = -1;
/// Push-messaging exemption requested after quota exhaustion.
pub const REASON_PUSH_MESSAGING_OVER_QUOTA: i32 = 102;
/// Domain verification v1 temporary-exemption reason.
pub const REASON_DOMAIN_VERIFICATION_V1: i32 = 307;
/// Domain verification v2 temporary-exemption reason.
pub const REASON_DOMAIN_VERIFICATION_V2: i32 = 308;

/// No temporary exemption type.
pub const TEMPORARY_ALLOW_LIST_TYPE_NONE: i32 = -1;
/// Temporary exemption permits foreground-service starts.
pub const TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_ALLOWED: i32 = 0;
/// Temporary exemption does not permit foreground-service starts.
pub const TEMPORARY_ALLOW_LIST_TYPE_FOREGROUND_SERVICE_NOT_ALLOWED: i32 = 1;
/// Temporary exemption delays application freezing.
pub const TEMPORARY_ALLOW_LIST_TYPE_APP_FREEZING_DELAYED: i32 = 1 << 2;

pub(in crate::native_device_idle) fn app_id_from_uid(uid: i32) -> Result<i32, String> {
    if uid < 0 {
        return Err(format!("invalid uid {uid}"));
    }
    Ok(uid % USER_ID_RANGE)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
/// API-34 deep device-idle state.
pub enum DeepState {
    /// Device is active.
    Active = 0,
    /// Device has become inactive and is awaiting the idle delay.
    Inactive = 1,
    /// Device is waiting before motion sensing.
    IdlePending = 2,
    /// Motion sensing is in progress.
    Sensing = 3,
    /// Location acquisition is in progress.
    Locating = 4,
    /// Deep idle restrictions are active.
    Idle = 5,
    /// Deep-idle maintenance is active.
    IdleMaintenance = 6,
    /// Quick-doze entry delay is active.
    QuickDozeDelay = 7,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
/// API-34 light device-idle state.
pub enum LightState {
    /// Device is active.
    Active = 0,
    /// Device has become inactive and is awaiting light idle.
    Inactive = 1,
    /// Light idle restrictions are active.
    Idle = 4,
    /// Maintenance is waiting for network connectivity.
    WaitingForNetwork = 5,
    /// Light-idle maintenance is active.
    IdleMaintenance = 6,
    /// Deep idle currently overrides light idle.
    Override = 7,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Result delivered by the existing AnyMotion detector.
pub enum AnyMotionResult {
    /// Detector could not classify motion.
    Unknown,
    /// Motion was detected.
    Moved,
    /// Device was classified stationary.
    Stationary,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
/// Alarm identities owned by DeviceIdleController.
pub enum AlarmKind {
    /// Deep-idle state-machine alarm.
    Deep,
    /// Light-idle state-machine alarm.
    Light,
    /// Deferred motion-registration alarm.
    MotionRegistration,
    /// Motion inactivity timeout alarm.
    MotionTimeout,
    /// AnyMotion sensing timeout alarm.
    SensingTimeout,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// AlarmManager delivery policy for a DeviceIdle alarm.
pub enum AlarmDelivery {
    /// Ordinary elapsed-realtime delivery.
    Normal,
    /// Windowed delivery with the supplied flex.
    Window {
        /// Width of the delivery window.
        flex_millis: i64,
    },
    /// Exact elapsed-realtime delivery.
    Exact,
    /// Idle-until delivery used as the deep-idle authority alarm.
    IdleUntil,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Alarm scheduling request sent to the existing AlarmManager owner.
pub struct AlarmRequest {
    /// Stable DeviceIdle alarm identity.
    pub kind: AlarmKind,
    /// Absolute elapsed-realtime trigger.
    pub trigger_elapsed_millis: i64,
    /// Whether the alarm wakes the device.
    pub wakeup: bool,
    /// AlarmManager delivery policy.
    pub delivery: AlarmDelivery,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Externally observable device-idle mode.
pub enum IdleMode {
    /// No device-idle restrictions are active.
    Off,
    /// Light device-idle restrictions are active.
    Light,
    /// Deep device-idle restrictions are active.
    Deep,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Wake locks held through existing PowerManager integration.
pub enum WakeLockKind {
    /// Protects an active idle maintenance operation.
    ActiveIdle,
    /// Protects transition into idle while effects are published.
    GoingIdle,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Earliest deep-idle state at which a registered constraint is monitored.
pub enum ConstraintMinimumState {
    /// Monitor from the active state onward.
    Active,
    /// Monitor only when sensing or deeper.
    SensingOrAbove,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Work posted to DeviceIdleController's existing system-server Handler.
pub enum HandlerEvent {
    /// Persist the current user allowlist generation.
    WriteConfig,
    /// Check expiry for a temporarily exempt UID.
    TempAllowlistTimeout {
        /// Full UID whose app-id entry must be checked.
        uid: i32,
    },
    /// Notify registered local listeners about a temporary exemption change.
    ReportTempAllowlistChanged {
        /// Full UID that changed.
        uid: i32,
        /// Whether the UID was added.
        added: bool,
    },
    /// Publish an asynchronous add to NetworkPolicy.
    ReportNetworkPolicyTempAdded {
        /// Application identifier shared across users.
        app_id: i32,
        /// PowerExemptionManager reason code.
        reason_code: i32,
        /// Caller-supplied reason tag.
        reason: Option<String>,
    },
    /// Publish an asynchronous removal to NetworkPolicy.
    ReportNetworkPolicyTempRemoved {
        /// Application identifier shared across users.
        app_id: i32,
    },
    /// Publish entry into an idle mode.
    ReportIdleOn {
        /// Idle mode being entered.
        mode: IdleMode,
    },
    /// Publish exit from all idle modes.
    ReportIdleOff,
    /// Publish the reason DeviceIdle became active.
    ReportActive {
        /// UID responsible for the transition.
        uid: i32,
        /// Human-readable transition reason.
        reason: String,
    },
    /// Release one completed active-idle operation.
    FinishIdleOperation,
    /// Start or stop a registered constraint monitor.
    SetConstraintMonitoring {
        /// Integration-assigned constraint identifier.
        id: u64,
        /// Whether monitoring is enabled.
        monitoring: bool,
    },
    /// Report stationary state to one listener or all listeners.
    ReportStationary {
        /// Listener to notify, or all listeners when absent.
        listener_id: Option<u64>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Coalescing key for removable Handler work.
pub enum HandlerEventKind {
    /// Pending config persistence work.
    WriteConfig,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Package-based temporary allowlist request.
pub struct TemporaryAllowlistRequest {
    /// UID on whose behalf the request is made.
    pub calling_uid: i32,
    /// Package to resolve in `user_id`.
    pub package_name: String,
    /// Requested exemption duration.
    pub duration_millis: i64,
    /// PowerExemptionManager temporary-allowlist type.
    pub temp_allowlist_type: i32,
    /// Android user in which to resolve the package.
    pub user_id: i32,
    /// Whether NetworkPolicy publication completes before return.
    pub sync: bool,
    /// PowerExemptionManager reason code.
    pub reason_code: i32,
    /// Caller-supplied attribution tag.
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// UID-based temporary allowlist request for trusted local callers.
pub struct DirectTemporaryAllowlistRequest {
    /// UID on whose behalf the request is made.
    pub calling_uid: i32,
    /// Full UID to exempt.
    pub uid: i32,
    /// Requested exemption duration.
    pub duration_millis: i64,
    /// PowerExemptionManager temporary-allowlist type.
    pub temp_allowlist_type: i32,
    /// Whether NetworkPolicy publication completes before return.
    pub sync: bool,
    /// PowerExemptionManager reason code.
    pub reason_code: i32,
    /// Caller-supplied attribution tag.
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Effective result of adding or extending a temporary exemption.
pub struct TemporaryAllowlistOutcome {
    /// Full UID resolved or supplied by the caller.
    pub uid: i32,
    /// Application identifier stored by DeviceIdleController.
    pub app_id: i32,
    /// Duration after applying the configured maximum.
    pub effective_duration_millis: i64,
    /// Effective absolute expiry in elapsed-realtime milliseconds.
    pub end_elapsed_millis: i64,
    /// Whether this request inserted a new app-id entry.
    pub newly_added: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
/// Current app-id arrays published to DeviceIdle consumers.
pub struct AllowlistSnapshot {
    /// Permanent full-idle exemptions.
    pub all_app_ids: Vec<i32>,
    /// Permanent except-idle exemptions.
    pub except_idle_app_ids: Vec<i32>,
    /// User-configured permanent exemptions.
    pub user_app_ids: Vec<i32>,
    /// Active temporary exemptions.
    pub temporary_app_ids: Vec<i32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
/// Read-only snapshot of the deep and light idle state machines.
pub struct IdleSnapshot {
    /// Current deep-idle state.
    pub deep_state: DeepState,
    /// Current light-idle state.
    pub light_state: LightState,
    /// Scheduled deep-idle alarm, if any.
    pub next_deep_alarm_elapsed_millis: Option<i64>,
    /// Scheduled light-idle alarm, if any.
    pub next_light_alarm_elapsed_millis: Option<i64>,
    /// Last known network connectivity state.
    pub network_connected: bool,
    /// Last known interactive state.
    pub screen_on: bool,
    /// Last known keyguard state.
    pub screen_locked: bool,
    /// Last known charging state.
    pub charging: bool,
    /// Whether quick doze is enabled.
    pub quick_doze: bool,
    /// Whether shell-forced idle bypasses ordinary constraints.
    pub force_idle: bool,
    /// Whether jobs are active during maintenance.
    pub jobs_active: bool,
    /// Whether alarms are active during maintenance.
    pub alarms_active: bool,
}

#[derive(Clone, Debug)]
/// API-34 DeviceIdleController timing and policy constants.
pub struct DeviceIdleConstants {
    /// Short flex used by windowed alarms.
    pub flex_time_short_millis: i64,
    /// Delay from inactivity to initial light idle.
    pub light_idle_after_inactive_timeout_millis: i64,
    /// Initial light-idle interval.
    pub light_idle_timeout_millis: i64,
    /// Initial flex for light-idle alarms.
    pub light_idle_timeout_initial_flex_millis: i64,
    /// Maximum flex for light-idle alarms.
    pub light_idle_timeout_max_flex_millis: i64,
    /// Backoff factor for successive light-idle intervals.
    pub light_idle_factor: f64,
    /// Maximum light-idle interval.
    pub light_max_idle_timeout_millis: i64,
    /// Minimum light maintenance budget.
    pub light_idle_maintenance_min_budget_millis: i64,
    /// Maximum light maintenance budget.
    pub light_idle_maintenance_max_budget_millis: i64,
    /// Minimum duration of a light maintenance window.
    pub min_light_maintenance_time_millis: i64,
    /// Minimum duration of a deep maintenance window.
    pub min_deep_maintenance_time_millis: i64,
    /// Ordinary screen-off inactivity timeout.
    pub inactive_timeout_millis: i64,
    /// Maximum AnyMotion sensing duration.
    pub sensing_timeout_millis: i64,
    /// Maximum location acquisition duration.
    pub locating_timeout_millis: i64,
    /// Accuracy required to accept a location fix.
    pub location_accuracy_meters: f32,
    /// Delay after motion before motion monitoring resumes.
    pub motion_inactive_timeout_millis: i64,
    /// Flex for the motion-inactivity alarm.
    pub motion_inactive_timeout_flex_millis: i64,
    /// Delay from inactivity to deep idle pending.
    pub idle_after_inactive_timeout_millis: i64,
    /// Initial deep-idle pending duration.
    pub idle_pending_timeout_millis: i64,
    /// Maximum deep-idle pending duration.
    pub max_idle_pending_timeout_millis: i64,
    /// Backoff factor for deep-idle pending durations.
    pub idle_pending_factor: f64,
    /// Delay before quick-doze entry.
    pub quick_doze_delay_timeout_millis: i64,
    /// Initial deep-idle interval.
    pub idle_timeout_millis: i64,
    /// Maximum deep-idle interval.
    pub max_idle_timeout_millis: i64,
    /// Backoff factor for successive deep-idle intervals.
    pub idle_factor: f64,
    /// Minimum gap to the next wake-from-idle alarm.
    pub min_time_to_alarm_millis: i64,
    /// Maximum duration accepted for a temporary exemption.
    pub max_temp_app_allowlist_duration_millis: i64,
    /// Default MMS temporary-exemption duration.
    pub mms_temp_app_allowlist_duration_millis: i64,
    /// Default SMS temporary-exemption duration.
    pub sms_temp_app_allowlist_duration_millis: i64,
    /// Default notification temporary-exemption duration.
    pub notification_allowlist_duration_millis: i64,
    /// Whether inactivity waits for keyguard after the display turns off.
    pub wait_for_unlock: bool,
    /// Whether idle alarms use AlarmManager windows where AOSP permits them.
    pub use_window_alarms: bool,
}

impl Default for DeviceIdleConstants {
    fn default() -> Self {
        Self {
            flex_time_short_millis: 60_000,
            light_idle_after_inactive_timeout_millis: 4 * 60_000,
            light_idle_timeout_millis: 5 * 60_000,
            light_idle_timeout_initial_flex_millis: 60_000,
            light_idle_timeout_max_flex_millis: 15 * 60_000,
            light_idle_factor: 2.0,
            light_max_idle_timeout_millis: 15 * 60_000,
            light_idle_maintenance_min_budget_millis: 60_000,
            light_idle_maintenance_max_budget_millis: 5 * 60_000,
            min_light_maintenance_time_millis: 5_000,
            min_deep_maintenance_time_millis: 30_000,
            inactive_timeout_millis: 30 * 60_000,
            sensing_timeout_millis: 4 * 60_000,
            locating_timeout_millis: 30_000,
            location_accuracy_meters: 20.0,
            motion_inactive_timeout_millis: 10 * 60_000,
            motion_inactive_timeout_flex_millis: 60_000,
            idle_after_inactive_timeout_millis: 30 * 60_000,
            idle_pending_timeout_millis: 5 * 60_000,
            max_idle_pending_timeout_millis: 10 * 60_000,
            idle_pending_factor: 2.0,
            quick_doze_delay_timeout_millis: 60_000,
            idle_timeout_millis: 60 * 60_000,
            max_idle_timeout_millis: 6 * 60 * 60_000,
            idle_factor: 2.0,
            min_time_to_alarm_millis: 30 * 60_000,
            max_temp_app_allowlist_duration_millis: 5 * 60_000,
            mms_temp_app_allowlist_duration_millis: 60_000,
            sms_temp_app_allowlist_duration_millis: 20_000,
            notification_allowlist_duration_millis: 30_000,
            wait_for_unlock: true,
            use_window_alarms: true,
        }
    }
}

pub(in crate::native_device_idle) fn sorted_ids(values: impl Iterator<Item = i32>) -> Vec<i32> {
    values.collect::<BTreeSet<_>>().into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_id_is_shared_across_users() {
        assert_eq!(app_id_from_uid(10_123).unwrap(), 10_123);
        assert_eq!(app_id_from_uid(110_123).unwrap(), 10_123);
        assert!(app_id_from_uid(-1).is_err());
    }
}
