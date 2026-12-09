// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsImpl v212 fixed slots after the three global controller counters.

use crate::native_battery_stats_device_idle::interactive::{OnBatteryTimeBase, StopwatchTimer};
use native_framework::native_battery_stats_history::{BatteryStatsParcel, Result};

#[derive(Default)]
#[allow(dead_code)] // Read and written by the complete v212 Impl stream only.
pub(in crate::native_battery_stats_device_idle) struct GlobalTailSummary {
    has_wifi_reporting: bool,
    has_bluetooth_reporting: bool,
    has_modem_reporting: bool,
    connectivity_changes: i32,
    flashlight_on: StopwatchTimer,
    camera_on: StopwatchTimer,
    bluetooth_scan: StopwatchTimer,
}

#[allow(dead_code)] // This pair occupies the original slot before the variable timer maps.
impl GlobalTailSummary {
    /// The three mHas*Reporting flags survive resetAllStatsLocked; only its count and
    /// three timers are reset in this v212 tail slot.
    pub(in crate::native_battery_stats_device_idle) fn reset(&mut self, elapsed_us: i64, base: &OnBatteryTimeBase) {
        self.connectivity_changes = 0;
        self.flashlight_on.reset(elapsed_us, base);
        self.camera_on.reset(elapsed_us, base);
        self.bluetooth_scan.reset(elapsed_us, base);
    }

    pub(in crate::native_battery_stats_device_idle) fn read(&mut self, input: &mut BatteryStatsParcel) {
        self.has_wifi_reporting = input.read_i32() != 0;
        self.has_bluetooth_reporting = input.read_i32() != 0;
        self.has_modem_reporting = input.read_i32() != 0;
        self.connectivity_changes = input.read_i32();
        self.flashlight_on.read_summary(input);
        self.camera_on.read_summary(input);
        self.bluetooth_scan.read_summary(input);
    }

    pub(in crate::native_battery_stats_device_idle) fn write(&self, output: &mut BatteryStatsParcel,
        now_realtime_us: i64, base: &OnBatteryTimeBase) -> Result<()> {
        output.i32(i32::from(self.has_wifi_reporting))?;
        output.i32(i32::from(self.has_bluetooth_reporting))?;
        output.i32(i32::from(self.has_modem_reporting))?;
        output.i32(self.connectivity_changes)?;
        self.flashlight_on.write_summary(output, now_realtime_us, base)?;
        self.camera_on.write_summary(output, now_realtime_us, base)?;
        self.bluetooth_scan.write_summary(output, now_realtime_us, base)
    }
}
