// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsImpl.DurationTimer and DualTimer v212 summary fields.
//! They remain values of the owning Impl/Uid; no timer authority is moved to History.

use crate::native_battery_stats_device_idle::interactive::{OnBatteryTimeBase, StopwatchTimer};
use native_framework::native_battery_stats_history::{BatteryStatsParcel, Result};

#[allow(dead_code)] // The full Uid reader/writer and live timer events own these fields.
pub(in crate::native_battery_stats_device_idle) struct DurationTimerSummary {
    timer: StopwatchTimer,
    max_duration_ms: i64,
    total_duration_ms: i64,
    current_duration_ms: i64,
    start_time_ms: i64,
}

impl Default for DurationTimerSummary {
    fn default() -> Self {
        Self { timer: StopwatchTimer::default(), max_duration_ms: 0,
            total_duration_ms: 0, current_duration_ms: 0, start_time_ms: -1 }
    }
}

#[allow(dead_code)]
impl DurationTimerSummary {
    pub(in crate::native_battery_stats_device_idle) fn read(&mut self, input: &mut BatteryStatsParcel) {
        self.timer.read_summary(input);
        self.max_duration_ms = input.read_i64();
        self.total_duration_ms = input.read_i64();
        // The original summary reader stops the running duration timer here.
        self.start_time_ms = -1;
        self.current_duration_ms = 0;
    }

    pub(in crate::native_battery_stats_device_idle) fn write(&self, output: &mut BatteryStatsParcel,
        now_realtime_us: i64, base: &OnBatteryTimeBase) -> Result<()> {
        self.timer.write_summary(output, now_realtime_us, base)?;
        output.i64(self.max_duration_ms.max(self.current_duration_ms(now_realtime_us / 1000,
            base)))?;
        output.i64(self.total_duration_ms.wrapping_add(
            self.current_duration_ms(now_realtime_us / 1000, base)))
    }

    fn current_duration_ms(&self, elapsed_ms: i64, base: &OnBatteryTimeBase) -> i64 {
        self.current_duration_ms.wrapping_add(if self.timer.is_running() && base.is_running() {
            base.realtime(elapsed_ms.wrapping_mul(1000)) / 1000 - self.start_time_ms
        } else { 0 })
    }

    fn start(&mut self, elapsed_ms: i64, base: &OnBatteryTimeBase) {
        self.timer.start(elapsed_ms, base);
        if self.timer.is_running() && base.is_running() && self.start_time_ms == -1 {
            self.start_time_ms = base.realtime(elapsed_ms.wrapping_mul(1000)) / 1000;
        }
    }

    fn stop(&mut self, elapsed_ms: i64, base: &OnBatteryTimeBase) {
        if self.timer.is_running() {
            let duration = self.current_duration_ms(elapsed_ms, base);
            // Only the final nested stop commits one complete duration.
            self.timer.stop(elapsed_ms, base);
            if !self.timer.is_running() {
                self.total_duration_ms = self.total_duration_ms.wrapping_add(duration);
                self.max_duration_ms = self.max_duration_ms.max(duration);
                self.current_duration_ms = 0;
                self.start_time_ms = -1;
            }
        }
    }

    fn on_time_stopped(&mut self, battery_realtime_us: i64) {
        self.timer.on_time_stopped(battery_realtime_us);
        if self.timer.is_running() && self.start_time_ms >= 0 {
            self.current_duration_ms = self.current_duration_ms.wrapping_add(
                battery_realtime_us / 1000 - self.start_time_ms);
        }
        self.start_time_ms = -1;
    }

    fn on_time_started(&mut self, battery_realtime_us: i64) {
        if self.timer.is_running() { self.start_time_ms = battery_realtime_us / 1000; }
    }
}

#[derive(Default)]
#[allow(dead_code)] // One main and one sub DurationTimer in the same original Uid.
pub(in crate::native_battery_stats_device_idle) struct DualTimerSummary {
    main: DurationTimerSummary,
    sub: DurationTimerSummary,
}

#[allow(dead_code)]
impl DualTimerSummary {
    pub(in crate::native_battery_stats_device_idle) fn main_is_running(&self) -> bool { self.main.timer.is_running() }

    pub(in crate::native_battery_stats_device_idle) fn main_will_stop(&self) -> bool { self.main.timer.will_stop() }

    pub(in crate::native_battery_stats_device_idle) fn refresh_main_pool(&mut self, battery_realtime_us: i64,
        pool_size: usize) {
        self.main.timer.refresh_pool(battery_realtime_us, pool_size);
    }

    pub(in crate::native_battery_stats_device_idle) fn set_main_pool_size(&mut self, pool_size: usize) {
        self.main.timer.set_pool_size(pool_size);
    }

    pub(in crate::native_battery_stats_device_idle) fn start(&mut self, elapsed_ms: i64, main_base: &OnBatteryTimeBase,
        sub_base: &OnBatteryTimeBase) {
        self.main.start(elapsed_ms, main_base);
        self.sub.start(elapsed_ms, sub_base);
    }

    pub(in crate::native_battery_stats_device_idle) fn stop(&mut self, elapsed_ms: i64, main_base: &OnBatteryTimeBase,
        sub_base: &OnBatteryTimeBase) {
        self.main.stop(elapsed_ms, main_base);
        self.sub.stop(elapsed_ms, sub_base);
    }

    pub(in crate::native_battery_stats_device_idle) fn on_main_time_stopped(&mut self, battery_realtime_us: i64) {
        self.main.on_time_stopped(battery_realtime_us);
    }

    pub(in crate::native_battery_stats_device_idle) fn on_main_time_started(&mut self, battery_realtime_us: i64) {
        self.main.on_time_started(battery_realtime_us);
    }

    pub(in crate::native_battery_stats_device_idle) fn on_sub_time_stopped(&mut self, battery_realtime_us: i64) {
        self.sub.on_time_stopped(battery_realtime_us);
    }

    pub(in crate::native_battery_stats_device_idle) fn on_sub_time_started(&mut self, battery_realtime_us: i64) {
        self.sub.on_time_started(battery_realtime_us);
    }
    pub(in crate::native_battery_stats_device_idle) fn read(&mut self, input: &mut BatteryStatsParcel) {
        self.main.read(input);
        self.sub.read(input);
    }

    pub(in crate::native_battery_stats_device_idle) fn write(&self, output: &mut BatteryStatsParcel, now_realtime_us: i64,
        main_base: &OnBatteryTimeBase, sub_base: &OnBatteryTimeBase) -> Result<()> {
        self.main.write(output, now_realtime_us, main_base)?;
        self.sub.write(output, now_realtime_us, sub_base)
    }
}
