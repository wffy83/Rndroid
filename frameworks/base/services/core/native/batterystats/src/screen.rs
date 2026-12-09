// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsImpl's original per-display brightness bins and non-pooled timers.
//! Screen-state transitions/external sync are still pending; never infer ON from brightness.
use super::{BatteryStatsResult, BatteryStatsState};
use crate::native_battery_stats_device_idle::interactive::{OnBatteryTimeBase, StopwatchTimer};
use native_framework::native_battery_stats_history::BatteryStatsParcel;
use std::fmt;

const ON: i32 = 2;
const OFF: i32 = 1;
const DOZE: i32 = 3;
const DOZE_SUSPEND: i32 = 4;
const BINS: usize = 5;
const STATE_SCREEN_ON: u32 = 1 << 20;
const STATE_SCREEN_DOZE: u32 = 1 << 18;

#[derive(Debug)]
struct SavedDisplayIndexOutOfBounds {
    index: i32,
    len: usize,
}
impl fmt::Display for SavedDisplayIndexOutOfBounds {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Index {} out of bounds for length {}", self.index, self.len)
    }
}
impl std::error::Error for SavedDisplayIndexOutOfBounds {}

struct DisplayBatteryStats {
    state: i32,
    brightness_bin: i32,
    on: StopwatchTimer,
    doze: StopwatchTimer,
    brightness: [StopwatchTimer; BINS],
}
impl DisplayBatteryStats {
    fn new() -> Self {
        Self { state: 0, brightness_bin: -1, on: StopwatchTimer::default(),
            doze: StopwatchTimer::default(), brightness: Default::default() }
    }
    fn timers(&mut self) -> impl Iterator<Item = &mut StopwatchTimer> {
        std::iter::once(&mut self.on).chain(std::iter::once(&mut self.doze))
            .chain(self.brightness.iter_mut())
    }
    fn read_summary(&mut self, input: &mut BatteryStatsParcel) {
        self.on.read_summary(input);
        self.doze.read_summary(input);
        for timer in &mut self.brightness {
            timer.read_summary(input);
        }
    }
    fn write_summary(&self, output: &mut BatteryStatsParcel, elapsed_us: i64,
        base: &OnBatteryTimeBase) -> native_framework::native_battery_stats_history::Result<()> {
        self.on.write_summary(output, elapsed_us, base)?;
        self.doze.write_summary(output, elapsed_us, base)?;
        for timer in &self.brightness {
            timer.write_summary(output, elapsed_us, base)?;
        }
        Ok(())
    }
}
pub(super) struct ScreenStats {
    state: i32,
    brightness_bin: i32,
    on: StopwatchTimer,
    doze: StopwatchTimer,
    brightness: [StopwatchTimer; BINS],
    displays: Vec<DisplayBatteryStats>,
    screen_wakelock: bool,
}
impl ScreenStats {
    pub(super) fn state(&self) -> i32 { self.state }
    pub(super) fn new() -> Self {
        // initTimersAndCounters creates one display; later setDisplayCountLocked replaces
        // this array. This is the original initial state, not a product display-count override.
        Self { state: 0, brightness_bin: -1, on: StopwatchTimer::default(),
            doze: StopwatchTimer::default(), brightness: Default::default(),
            displays: vec![DisplayBatteryStats::new()], screen_wakelock: false }
    }
    pub(super) fn set_display_count(&mut self, count: usize) {
        // BatteryStatsImpl.setDisplayCountLocked replaces its initial one-display array;
        // each new DisplayBatteryStats creates independent, unpooled timers.
        self.displays = (0..count).map(|_| DisplayBatteryStats::new()).collect();
    }
    fn timers(&mut self) -> impl Iterator<Item = &mut StopwatchTimer> {
        std::iter::once(&mut self.on).chain(std::iter::once(&mut self.doze))
            .chain(self.brightness.iter_mut()).chain(self.displays.iter_mut().flat_map(|d| d.timers()))
    }
    pub(super) fn reset(&mut self, elapsed_us: i64, base: &OnBatteryTimeBase) {
        // DisplayBatteryStats.reset does not reset screen state or the selected brightness bin.
        for timer in self.timers() { timer.reset(elapsed_us, base); }
    }
    pub(super) fn on_time_stopped(&mut self, battery_realtime_us: i64) {
        for timer in self.timers() { timer.on_time_stopped(battery_realtime_us); }
    }
    fn overall_brightness_bin(&self) -> i32 {
        self.displays.iter().filter(|display| display.state == ON)
            .map(|display| display.brightness_bin).fold(-1, i32::max)
    }
    fn overall_state(&self) -> i32 {
        let mut state = 0;
        for display in &self.displays {
            state = match (state, display.state) {
                (ON, _) | (_, ON) => ON,
                (DOZE, _) | (_, DOZE) => DOZE,
                (DOZE_SUSPEND, _) | (_, DOZE_SUSPEND) => DOZE_SUSPEND,
                (OFF, _) | (_, OFF) => OFF,
                _ => 0,
            };
        }
        state
    }
    pub(super) fn display_states(&self) -> Vec<i32> {
        self.displays.iter().map(|display| display.state).collect()
    }
    fn read_summary(&mut self, input: &mut BatteryStatsParcel)
        -> native_framework::native_battery_stats_history::Result<()> {
        // BatteryStatsImpl resets only the overall screen state before restoring timers.
        self.state = 0;
        self.on.read_summary(input);
        self.doze.read_summary(input);
        for timer in &mut self.brightness {
            timer.read_summary(input);
        }
        let num_displays = input.read_i32();
        for index in 0..num_displays {
            // Java indexes the existing mPerDisplayBatteryStats array, retaining all
            // earlier timer mutations if this saved count exceeds the current array.
            let len = self.displays.len();
            let display = self.displays.get_mut(index as usize).ok_or_else(|| {
                native_framework::native_battery_stats_history::Error::Dependency(Box::new(
                    SavedDisplayIndexOutOfBounds { index, len }
                ))
            })?;
            display.read_summary(input);
        }
        Ok(())
    }
    fn write_summary(&self, output: &mut BatteryStatsParcel, elapsed_us: i64,
        base: &OnBatteryTimeBase) -> native_framework::native_battery_stats_history::Result<()> {
        self.on.write_summary(output, elapsed_us, base)?;
        self.doze.write_summary(output, elapsed_us, base)?;
        for timer in &self.brightness {
            timer.write_summary(output, elapsed_us, base)?;
        }
        let count = i32::try_from(self.displays.len()).map_err(|_| {
            native_framework::native_battery_stats_history::Error::Format(
                "BatteryStatsImpl display count exceeds Parcel int".to_owned())
        })?;
        output.i32(count)?;
        for display in &self.displays {
            display.write_summary(output, elapsed_us, base)?;
        }
        Ok(())
    }
}
impl BatteryStatsState {
    #[allow(dead_code)] // Called after the full v212 scalar and EnergyConsumerStats prefix.
    pub(in crate::native_battery_stats_device_idle) fn read_screen_summary(&mut self, input: &mut BatteryStatsParcel)
        -> native_framework::native_battery_stats_history::Result<()> {
        self.screen.read_summary(input)
    }
    #[allow(dead_code)] // Called after the full v212 scalar and EnergyConsumerStats prefix.
    pub(in crate::native_battery_stats_device_idle) fn write_screen_summary(&self, output: &mut BatteryStatsParcel,
        elapsed_us: i64) -> native_framework::native_battery_stats_history::Result<()> {
        self.screen.write_summary(output, elapsed_us, &self.on_battery_time_base)
    }
    pub(in crate::native_battery_stats_device_idle) fn screen_sync_snapshot(&self) -> super::ScreenSyncState {
        super::ScreenSyncState {
            on_battery: self.on_battery,
            on_battery_screen_off: self.screen.state != ON,
            state: self.screen.state,
            display_states: self.screen.display_states(),
        }
    }
    pub(in crate::native_battery_stats_device_idle) fn apply_external_screen_snapshot(&mut self, snapshot: &super::ScreenSyncState) {
        self.external_screen_states = snapshot.display_states.clone();
        self.external_on_battery = Some(snapshot.on_battery);
        self.external_screen_off = Some(snapshot.on_battery_screen_off);
        self.external_overall_state = Some(snapshot.state);
    }
    pub(in crate::native_battery_stats_device_idle) fn note_screen_state(&mut self, display: i32, input_state: i32,
        elapsed_ms: i64, uptime_ms: i64, current_ms: i64) -> BatteryStatsResult<()> {
        let state = match input_state {
            0..=4 => input_state,
            5 | 6 => ON,
            _ => 0,
        };
        self.daily.record_if_needed(true, current_ms,
            &mut self.daily_discharge_step_tracker, &mut self.daily_charge_step_tracker)?;
        let Some(stats) = usize::try_from(display).ok().and_then(|i| self.screen.displays.get_mut(i)) else {
            native_framework::native_log_wtf::wtf_stack(native_framework::native_log_wtf::SYSTEM, "BatteryStatsImpl",
                &format!("Unexpected note screen state for display {display} (only {} displays exist...)",
                    self.screen.displays.len()));
            return Ok(());
        };
        let old_display = stats.state;
        if old_display == state { return Ok(()); }
        stats.state = state;
        match old_display {
            ON => {
                stats.on.stop(elapsed_ms, &self.on_battery_time_base);
                if stats.brightness_bin >= 0 { stats.brightness[stats.brightness_bin as usize].stop(elapsed_ms, &self.on_battery_time_base); }
            }
            DOZE if state != DOZE_SUSPEND => stats.doze.stop(elapsed_ms, &self.on_battery_time_base),
            DOZE_SUSPEND if state != DOZE => stats.doze.stop(elapsed_ms, &self.on_battery_time_base),
            _ => {}
        }
        match state {
            ON => {
                stats.on.start(elapsed_ms, &self.on_battery_time_base);
                if stats.brightness_bin >= 0 { stats.brightness[stats.brightness_bin as usize].start(elapsed_ms, &self.on_battery_time_base); }
            }
            DOZE if old_display != DOZE_SUSPEND => stats.doze.start(elapsed_ms, &self.on_battery_time_base),
            DOZE_SUSPEND if old_display != DOZE => stats.doze.start(elapsed_ms, &self.on_battery_time_base),
            _ => {}
        }
        let old_overall = self.screen.state;
        let overall = self.screen.overall_state();
        if old_overall != overall {
            if old_overall == ON {
                self.screen.on.stop(elapsed_ms, &self.on_battery_time_base);
                if self.screen.brightness_bin >= 0 { self.screen.brightness[self.screen.brightness_bin as usize].stop(elapsed_ms, &self.on_battery_time_base); }
            } else if matches!(old_overall, DOZE | DOZE_SUSPEND) {
                self.screen.doze.stop(elapsed_ms, &self.on_battery_time_base);
            }
            if overall == ON {
                self.screen.on.start(elapsed_ms, &self.on_battery_time_base);
                if self.screen.brightness_bin >= 0 { self.screen.brightness[self.screen.brightness_bin as usize].start(elapsed_ms, &self.on_battery_time_base); }
            } else if matches!(overall, DOZE | DOZE_SUSPEND) {
                self.screen.doze.start(elapsed_ms, &self.on_battery_time_base);
            }
            let start_flags = if overall == ON { STATE_SCREEN_ON } else { 0 }
                | if matches!(overall, DOZE | DOZE_SUSPEND) { STATE_SCREEN_DOZE } else { 0 };
            let stop_flags = if old_overall == ON { STATE_SCREEN_ON } else { 0 }
                | if matches!(old_overall, DOZE | DOZE_SUSPEND) { STATE_SCREEN_DOZE } else { 0 };
            {
                let mut access = self.calculator.for_history(&mut self.uid_stats,
                    &self.history_sync, Some(self.history_sync.platform_idle.as_ref()));
                self.history.record_state_change_event(elapsed_ms, uptime_ms, start_flags, stop_flags, &mut access)?;
            }
            if overall == ON {
                // noteScreenStateLocked updates timebases before acquiring the synthetic
                // screen wakelock on a transition into an on state.
                self.update_screen_off_uid_time_base(overall, uptime_ms, elapsed_ms);
            }
            if overall == ON && !self.screen.screen_wakelock {
                self.screen.screen_wakelock = true;
                self.note_wakelock(-1, -1, "screen", None, 0, Some(false),
                    elapsed_ms, uptime_ms)?;
            } else if overall != ON && self.screen.screen_wakelock {
                self.screen.screen_wakelock = false;
                self.note_wakelock(-1, -1, "screen", Some("screen"), 0, None,
                    elapsed_ms, uptime_ms)?;
            }
            if old_overall == ON && overall != ON {
                // On leaving an on state the original releases the wakelock first, then
                // toggles on-battery-screen-off attribution.
                self.update_screen_off_uid_time_base(overall, uptime_ms, elapsed_ms);
            }
            self.screen.state = overall;
            // The real external worker is reached through this same state owner; its full
            // energy/display attribution remains a later call-side extension.
        }
        self.maybe_update_overall_screen_brightness(self.screen.overall_brightness_bin(), elapsed_ms, uptime_ms)
    }
    fn update_screen_off_uid_time_base(&mut self, overall: i32, uptime_ms: i64,
        elapsed_ms: i64) {
        let running = self.on_battery && overall != ON;
        if self.on_battery_screen_off_time_base.set_running(
            running, uptime_ms.wrapping_mul(1000), elapsed_ms.wrapping_mul(1000),
        ) {
            let elapsed_us = elapsed_ms.wrapping_mul(1000);
            let realtime = self.on_battery_screen_off_time_base.realtime(elapsed_us);
            for uid in self.uid_stats.values_mut() {
                uid.collections.on_wake_screen_off_time_changed(running, realtime);
                uid.summary.on_wake_screen_off_time_changed(running, realtime);
                if let Some(process) = &mut uid.process_state {
                    let was_background = process.screen_off_background_time_base.is_running();
                    process.update_screen_off_time_base(running, uptime_ms, elapsed_ms);
                    if was_background != process.screen_off_background_time_base.is_running() {
                        let background = process.screen_off_background_time_base.is_running();
                        let realtime = process.screen_off_background_time_base.realtime(elapsed_us);
                        uid.collections.on_wake_background_time_changed(background, realtime);
                        uid.summary.on_wake_background_time_changed(background, realtime);
                    }
                }
            }
        }
    }
    pub(in crate::native_battery_stats_device_idle) fn note_screen_brightness(&mut self, display: i32, brightness: i32,
        elapsed_ms: i64, uptime_ms: i64) -> BatteryStatsResult<()> {
        // Java signed integer division followed by clamp, not scaling/rounding to [0, 255].
        let bin = (brightness / (256 / BINS as i32)).clamp(0, BINS as i32 - 1);
        let Some(stats) = usize::try_from(display).ok().and_then(|i| self.screen.displays.get_mut(i)) else {
            native_framework::native_log_wtf::wtf_stack(native_framework::native_log_wtf::SYSTEM, "BatteryStatsImpl",
                &format!("Unexpected note screen brightness for display {display} (only {} displays exist...)",
                    self.screen.displays.len()));
            return Ok(());
        };
        let old_bin = stats.brightness_bin;
        let overall = if old_bin == bin { self.screen.brightness_bin } else {
            stats.brightness_bin = bin;
            if stats.state == ON {
                if old_bin >= 0 { stats.brightness[old_bin as usize].stop(elapsed_ms, &self.on_battery_time_base); }
                stats.brightness[bin as usize].start(elapsed_ms, &self.on_battery_time_base);
            }
            self.screen.overall_brightness_bin()
        };
        self.maybe_update_overall_screen_brightness(overall, elapsed_ms, uptime_ms)
    }
    fn maybe_update_overall_screen_brightness(&mut self, bin: i32, elapsed_ms: i64,
        uptime_ms: i64) -> BatteryStatsResult<()> {
        let old_bin = self.screen.brightness_bin;
        if old_bin != bin {
            if bin >= 0 {
                let mut access = self.calculator.for_history(&mut self.uid_stats,
                    &self.history_sync, Some(self.history_sync.platform_idle.as_ref()));
                self.history.record_screen_brightness_event(elapsed_ms, uptime_ms, bin, &mut access)?;
            }
            if self.screen.state == ON {
                if old_bin >= 0 { self.screen.brightness[old_bin as usize].stop(elapsed_ms, &self.on_battery_time_base); }
                if bin >= 0 { self.screen.brightness[bin as usize].start(elapsed_ms, &self.on_battery_time_base); }
            }
            self.screen.brightness_bin = bin;
        }
        Ok(())
    }
}
