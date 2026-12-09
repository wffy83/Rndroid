// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Values and the listener of the original PowerManagerInternal service.
use native_framework::native_handler_runtime::CallbackFailure;
pub use native_framework::native_power_manager_client::SleepData;

/// Immutable PowerManager.WakeData read from the original global wakefulness state.
pub struct WakeData {
    /// Uptime of the last global wakefulness transition to awake.
    pub wake_time_millis: i64,
    /// Original PowerManager.WAKE_REASON_* value.
    pub wake_reason: i32,
    /// Elapsed realtime between the last global sleep and latest wake transition.
    pub sleep_duration_realtime_millis: i64,
}

/// Immutable PowerSaveState payload across the original owner boundary.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LowPowerState {
    /// Service-specific policy flag.
    pub battery_saver_enabled: bool,
    /// Whether the effective policy advertises global battery saving.
    pub global_battery_saver_enabled: bool,
    /// Original location policy.
    pub location_mode: i32,
    /// Original sound-trigger policy.
    pub sound_trigger_mode: i32,
    /// Original brightness multiplier.
    pub brightness_factor: f32,
}

/// Original LowPowerModeListener consumer, invoked synchronously by the controller.
pub trait LowPowerModeListener: Send + Sync {
    /// Receives the policy for the registered service type.
    fn on_low_power_mode_changed(&self, state: LowPowerState) -> Result<(), CallbackFailure>;
}
