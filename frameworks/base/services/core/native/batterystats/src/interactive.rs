// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsImpl's shared non-pooled StopwatchTimer and its on-battery time base.
//! All operations run under the existing Impl lock. No wall clock, timer task or new owner.
//! Full BatteryStats summary restore/write is still an unwired owner path; do not persist a
//! private interactive-only file or claim this in-memory accounting proves recovery.

use native_framework::native_battery_stats_history::BatteryStatsParcel;

#[derive(Default)]
pub(in crate::native_battery_stats_device_idle) struct OnBatteryTimeBase {
    running: bool,
    saved_uptime_us: i64,
    saved_realtime_us: i64,
    past_uptime_us: i64,
    uptime_start_us: i64,
    past_realtime_us: i64,
    realtime_start_us: i64,
}
impl OnBatteryTimeBase {
    pub(in crate::native_battery_stats_device_idle) fn is_running(&self) -> bool { self.running }
    pub(in crate::native_battery_stats_device_idle) fn uptime(&self, uptime_us: i64) -> i64 {
        self.past_uptime_us.wrapping_add(if self.running {
            uptime_us.wrapping_sub(self.uptime_start_us)
        } else { 0 })
    }
    pub(in crate::native_battery_stats_device_idle) fn realtime(&self, elapsed_us: i64) -> i64 {
        self.past_realtime_us.wrapping_add(if self.running {
            elapsed_us.wrapping_sub(self.realtime_start_us)
        } else { 0 })
    }
    #[allow(dead_code)] // Consumed when the complete BatteryStatsImpl summary is wired.
    pub(in crate::native_battery_stats_device_idle) fn read_summary(&mut self, input: &mut BatteryStatsParcel) {
        // TimeBase.readSummaryFromParcel only replaces these two saved totals; it does not
        // overwrite the current boot's start/past/running fields initialized by initTimes.
        self.saved_uptime_us = input.read_i64();
        self.saved_realtime_us = input.read_i64();
    }
    #[allow(dead_code)] // Consumed when the complete BatteryStatsImpl summary is wired.
    pub(in crate::native_battery_stats_device_idle) fn write_summary(&self, out: &mut BatteryStatsParcel,
        uptime_us: i64, elapsed_us: i64) -> native_framework::native_battery_stats_history::Result<()> {
        out.i64(self.saved_uptime_us.wrapping_add(self.uptime(uptime_us)))?;
        out.i64(self.saved_realtime_us.wrapping_add(self.realtime(elapsed_us)))
    }
    pub(in crate::native_battery_stats_device_idle) fn set_running(&mut self, running: bool, uptime_us: i64, elapsed_us: i64) -> bool {
        if running == self.running { return false; }
        if running {
            self.uptime_start_us = uptime_us;
            self.realtime_start_us = elapsed_us;
        } else {
            self.past_uptime_us = self.uptime(uptime_us);
            self.past_realtime_us = self.realtime(elapsed_us);
        }
        self.running = running;
        true
    }
    pub(in crate::native_battery_stats_device_idle) fn init(&mut self, uptime_us: i64, elapsed_us: i64) {
        // resetAllStatsLocked calls initTimes -> TimeBase.init, not TimeBase.reset.
        // init preserves the running flag but clears accumulated time in BOTH states.
        self.saved_uptime_us = 0;
        self.saved_realtime_us = 0;
        self.uptime_start_us = uptime_us;
        self.realtime_start_us = elapsed_us;
        self.past_uptime_us = 0;
        self.past_realtime_us = 0;
    }
}

#[derive(Default)]
pub(in crate::native_battery_stats_device_idle) struct InteractiveTimer {
    interactive: bool,
    timer: StopwatchTimer,
}
impl InteractiveTimer {
    #[allow(dead_code)] // Called after the per-display timers in the full v212 reader.
    pub(in crate::native_battery_stats_device_idle) fn read_summary(&mut self, input: &mut BatteryStatsParcel) {
        // BatteryStatsImpl resets mInteractive before restoring the timer summary.
        self.interactive = false;
        self.timer.read_summary(input);
    }
    #[allow(dead_code)] // Called after the per-display timers in the full v212 writer.
    pub(in crate::native_battery_stats_device_idle) fn write_summary(&self, output: &mut BatteryStatsParcel,
        elapsed_us: i64, base: &OnBatteryTimeBase)
        -> native_framework::native_battery_stats_history::Result<()> {
        self.timer.write_summary(output, elapsed_us, base)
    }
    pub(in crate::native_battery_stats_device_idle) fn note(&mut self, interactive: bool, elapsed_ms: i64, base: &OnBatteryTimeBase) {
        if interactive == self.interactive { return; }
        // Original noteInteractiveLocked commits its boolean before calling the timer.
        self.interactive = interactive;
        if interactive { self.timer.start(elapsed_ms, base); }
        else { self.timer.stop(elapsed_ms, base); }
    }
    pub(in crate::native_battery_stats_device_idle) fn on_time_stopped(&mut self, battery_realtime_us: i64) {
        self.timer.on_time_stopped(battery_realtime_us);
    }
    pub(in crate::native_battery_stats_device_idle) fn reset(&mut self, elapsed_us: i64, base: &OnBatteryTimeBase) {
        self.timer.reset(elapsed_us, base);
    }
}

// All reached display/interactive timers have a null pool and zero timeout. The original
// Timer.onTimeStarted is empty: starting the time base does NOT acquire/count the timer.
#[derive(Default)]
pub(in crate::native_battery_stats_device_idle) struct StopwatchTimer {
    nesting: i32,
    total_us: i64,
    time_before_mark_us: i64,
    update_us: i64,
    acquire_us: Option<i64>,
    count: i32,
    // Only Uid.Wakelock's main partial timer has the Impl mPartialTimers pool. Null means
    // the original non-pooled timer used by display, interactive and aggregate Uid timers.
    pool_size: Option<usize>,
}
impl StopwatchTimer {
    #[allow(dead_code)] // Complete BatteryStatsImpl summary caller is the remaining P1 gate.
    pub(in crate::native_battery_stats_device_idle) fn read_summary(&mut self, input: &mut BatteryStatsParcel) {
        self.total_us = input.read_i64();
        self.count = input.read_i32();
        self.time_before_mark_us = self.total_us;
    }
    #[allow(dead_code)] // Complete BatteryStatsImpl summary caller is the remaining P1 gate.
    pub(in crate::native_battery_stats_device_idle) fn write_summary(&self, out: &mut BatteryStatsParcel,
        elapsed_us: i64, base: &OnBatteryTimeBase) -> native_framework::native_battery_stats_history::Result<()> {
        out.i64(self.total(base.realtime(elapsed_us)))?;
        out.i32(self.count)
    }
    pub(in crate::native_battery_stats_device_idle) fn is_running(&self) -> bool {
        self.nesting > 0
    }
    pub(in crate::native_battery_stats_device_idle) fn will_stop(&self) -> bool { self.nesting == 1 }
    pub(in crate::native_battery_stats_device_idle) fn start(&mut self, elapsed_ms: i64, base: &OnBatteryTimeBase) {
        let nesting = self.nesting;
        self.nesting = nesting.wrapping_add(1);
        if nesting == 0 {
            self.update_us = base.realtime(elapsed_ms.wrapping_mul(1000));
            if base.running {
                self.count = self.count.wrapping_add(1);
                self.acquire_us = Some(self.total_us);
            } else { self.acquire_us = None; }
        }
    }
    pub(in crate::native_battery_stats_device_idle) fn stop(&mut self, elapsed_ms: i64, base: &OnBatteryTimeBase) {
        if self.nesting == 0 { return; }
        self.nesting = self.nesting.wrapping_sub(1);
        if self.nesting == 0 {
            // Original temporarily restores nesting while computing the final running time.
            self.nesting = 1;
            self.total_us = self.total(base.realtime(elapsed_ms.wrapping_mul(1000)));
            self.nesting = 0;
            if self.acquire_us.map_or(false, |time| time >= 0 && time == self.total_us) {
                self.count = self.count.wrapping_sub(1);
            }
            self.pool_size = None;
        }
    }
    pub(in crate::native_battery_stats_device_idle) fn refresh_pool(&mut self, battery_realtime_us: i64, pool_size: usize) {
        if self.nesting > 0 && pool_size > 0 {
            let held = battery_realtime_us.wrapping_sub(self.update_us);
            if held > 0 {
                self.total_us = self.total_us.wrapping_add(held / pool_size as i64);
            }
            self.update_us = battery_realtime_us;
        }
    }
    pub(in crate::native_battery_stats_device_idle) fn set_pool_size(&mut self, pool_size: usize) {
        self.pool_size = (pool_size > 0).then_some(pool_size);
    }
    fn total(&self, battery_realtime_us: i64) -> i64 {
        self.total_us.wrapping_add(if self.nesting > 0 {
            battery_realtime_us.wrapping_sub(self.update_us)
                / self.pool_size.unwrap_or(1) as i64
        } else { 0 })
    }
    pub(in crate::native_battery_stats_device_idle) fn on_time_stopped(&mut self, battery_realtime_us: i64) {
        if self.nesting > 0 {
            self.total_us = self.total(battery_realtime_us);
            self.update_us = battery_realtime_us;
        }
    }
    pub(in crate::native_battery_stats_device_idle) fn reset(&mut self, elapsed_us: i64, base: &OnBatteryTimeBase) {
        self.total_us = 0;
        self.time_before_mark_us = 0;
        self.count = 0;
        if self.nesting > 0 { self.update_us = base.realtime(elapsed_us); }
        self.acquire_us = None;
    }
}
