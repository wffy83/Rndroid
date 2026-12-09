// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The reached BatteryStatsImpl.BatchTimer operations, under the existing Impl lock.
//! Owned by the original Uid and driven by mOnBatteryTimeBase, never a timer task.
use crate::native_battery_stats_device_idle::interactive::OnBatteryTimeBase;
use native_framework::native_battery_stats_history::{BatteryStatsParcel, Result};

pub(in crate::native_battery_stats_device_idle) struct BatchTimer {
    last_added_time_us: i64,
    last_added_duration_us: i64,
    in_discharge: bool,
    total_time_us: i64,
    time_before_mark_us: i64,
    count: i32,
}

impl BatchTimer {
    pub(in crate::native_battery_stats_device_idle) fn new(base: &OnBatteryTimeBase) -> Self {
        Self { last_added_time_us: 0, last_added_duration_us: 0,
            in_discharge: base.is_running(), total_time_us: 0,
            time_before_mark_us: 0, count: 0 }
    }
    fn overage(&self, elapsed_us: i64) -> i64 {
        // Preserve this tree's API-34 computeOverage exactly: it subtracts elapsed time
        // from duration, NOT from (last_added_time + duration).
        if self.last_added_time_us > 0 {
            self.last_added_duration_us.wrapping_sub(elapsed_us)
        } else { 0 }
    }
    fn recompute(&mut self, elapsed_us: i64, abort: bool) {
        let overage = self.overage(elapsed_us);
        if overage > 0 {
            if self.in_discharge { self.total_time_us = self.total_time_us.wrapping_sub(overage); }
            if abort { self.last_added_time_us = 0; }
            else {
                self.last_added_time_us = elapsed_us;
                self.last_added_duration_us = self.last_added_duration_us.wrapping_sub(overage);
            }
        }
    }
    pub(in crate::native_battery_stats_device_idle) fn add_duration(&mut self, duration_ms: i64, elapsed_ms: i64) {
        let now = elapsed_ms.wrapping_mul(1000);
        self.recompute(now, true);
        self.last_added_time_us = now;
        self.last_added_duration_us = duration_ms.wrapping_mul(1000);
        if self.in_discharge {
            self.total_time_us = self.total_time_us.wrapping_add(self.last_added_duration_us);
            self.count = self.count.wrapping_add(1);
        }
    }
    pub(in crate::native_battery_stats_device_idle) fn abort_last_duration(&mut self, elapsed_ms: i64) {
        self.recompute(elapsed_ms.wrapping_mul(1000), true);
    }
    pub(in crate::native_battery_stats_device_idle) fn on_time_started(&mut self, elapsed_us: i64) {
        self.recompute(elapsed_us, false);
        self.in_discharge = true;
        if self.last_added_time_us == elapsed_us {
            self.total_time_us = self.total_time_us.wrapping_add(self.last_added_duration_us);
        }
        // Timer.onTimeStarted is empty.
    }
    pub(in crate::native_battery_stats_device_idle) fn on_time_stopped(&mut self, elapsed_us: i64) {
        self.recompute(elapsed_us, false);
        self.in_discharge = false;
        // Timer.onTimeStopped invokes BatchTimer.computeRunTimeLocked. Its assignment
        // (not subtraction) and unchanged computeCurrentCountLocked are intentional here.
        let overage = self.overage(elapsed_us);
        if overage > 0 { self.total_time_us = overage; }
    }
    pub(in crate::native_battery_stats_device_idle) fn reset(&mut self, elapsed_us: i64) -> bool {
        self.recompute(elapsed_us, true);
        let still_active = self.last_added_time_us == elapsed_us;
        self.total_time_us = 0;
        self.time_before_mark_us = 0;
        self.count = 0;
        // Uid.reset(false) decides whether to detach/remove this same optional observer.
        !still_active
    }

    /// Timer.readSummaryFromParcelLocked after the Uid's optional vibrator marker.
    #[allow(dead_code)] // Called by the complete v212 Uid reader.
    pub(in crate::native_battery_stats_device_idle) fn read_summary(&mut self, input: &mut BatteryStatsParcel) {
        self.total_time_us = input.read_i64();
        self.count = input.read_i32();
        self.time_before_mark_us = self.total_time_us;
    }

    /// BatchTimer.computeRunTimeLocked may update its own total before writing Timer's
    /// summary. Keep that assignment in the same Uid rather than serializing a copy.
    #[allow(dead_code)] // Called by the complete v212 Uid writer.
    pub(in crate::native_battery_stats_device_idle) fn write_summary(&mut self, output: &mut BatteryStatsParcel,
        elapsed_realtime_us: i64) -> Result<()> {
        let overage = self.overage(elapsed_realtime_us);
        if overage > 0 {
            self.total_time_us = overage;
        }
        output.i64(self.total_time_us)?;
        output.i32(self.count)
    }
}
