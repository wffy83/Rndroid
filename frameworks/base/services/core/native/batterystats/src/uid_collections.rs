// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsImpl.Uid v212 variable-name and sensor summary state.
//! This value is embedded in the single Uid row, under the original Impl monitor.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_battery_stats_device_idle::duration_timer_summary::DualTimerSummary;
use crate::native_battery_stats_device_idle::history_step_details::ProcessBatteryCpuTimes;
use crate::native_battery_stats_device_idle::interactive::{OnBatteryTimeBase, StopwatchTimer};
use crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounter;
use native_framework::native_battery_stats_history::{BatteryStatsParcel, Error, Result};
use std::collections::BTreeMap;

const JOB_FRESHNESS_BUCKETS: usize = 5;

#[derive(Default)]
#[allow(dead_code)] // The complete v212 Uid stream and live Uid events own these entries.
pub(in crate::native_battery_stats_device_idle) struct UidCollections {
    // Original OverflowArrayMap owns Wakelock objects, not inline spare timers.
    wakelocks: BTreeMap<Option<Vec<u16>>, Box<WakelockSummary>>,
    active_wakelock_overflow: BTreeMap<Vec<u16>, i32>,
    wake_pids: BTreeMap<i32, PidWakeStats>,
    syncs: BTreeMap<Option<Vec<u16>>, DualTimerSummary>,
    active_sync_overflow: BTreeMap<Vec<u16>, i32>,
    jobs: BTreeMap<Option<Vec<u16>>, DualTimerSummary>,
    active_job_overflow: BTreeMap<Vec<u16>, i32>,
    job_completions: BTreeMap<Option<Vec<u16>>, BTreeMap<i32, i32>>,
    jobs_deferred_events: i32,
    jobs_deferred_count: i32,
    jobs_freshness_time_ms: LongSamplingCounter,
    jobs_freshness_buckets: [Option<i32>; JOB_FRESHNESS_BUCKETS],
    sensors: BTreeMap<i32, Option<DualTimerSummary>>,
    // Keep sparse per-UID package tables from reserving full values in empty node slots.
    packages: BTreeMap<Option<Vec<u16>>, Box<PackageSummary>>,
}

#[derive(Default)]
struct WakelockSummary {
    full: Option<StopwatchTimer>,
    partial: Option<DualTimerSummary>,
    window: Option<StopwatchTimer>,
    draw: Option<StopwatchTimer>,
}

#[derive(Default)]
struct PidWakeStats {
    nesting: i32,
    start_ms: i64,
    sum_ms: i64,
}

#[derive(Default)]
struct PackageSummary {
    wakeup_alarms: BTreeMap<Option<Vec<u16>>, i32>,
    services: BTreeMap<Option<Vec<u16>>, ServiceSummary>,
}

#[derive(Default)]
struct ServiceSummary {
    start_time_ms: i64,
    running_since_ms: i64,
    running: bool,
    starts: i32,
    launched_time_ms: i64,
    launched_since_ms: i64,
    launched: bool,
    launches: i32,
}

/// The four BatteryStatsService calls all address the same Uid.Pkg.Serv allocation.
pub(in crate::native_battery_stats_device_idle) enum ServiceActivity {
    Running(bool),
    Launched(bool),
}

impl ServiceSummary {
    fn note(&mut self, activity: ServiceActivity, uptime_ms: i64,
        base: &OnBatteryTimeBase) {
        match activity {
            ServiceActivity::Running(true) if !self.running => {
                self.starts = self.starts.wrapping_add(1);
                self.running_since_ms = base.uptime(uptime_ms.wrapping_mul(1000)) / 1000;
                self.running = true;
            }
            ServiceActivity::Running(false) if self.running => {
                let time_ms = (base.uptime(uptime_ms.wrapping_mul(1000)) / 1000)
                    .wrapping_sub(self.running_since_ms);
                if time_ms > 0 {
                    self.start_time_ms = self.start_time_ms.wrapping_add(time_ms);
                } else {
                    self.starts = self.starts.wrapping_sub(1);
                }
                self.running = false;
            }
            ServiceActivity::Launched(true) if !self.launched => {
                self.launches = self.launches.wrapping_add(1);
                self.launched_since_ms = base.uptime(uptime_ms.wrapping_mul(1000)) / 1000;
                self.launched = true;
            }
            ServiceActivity::Launched(false) if self.launched => {
                let time_ms = (base.uptime(uptime_ms.wrapping_mul(1000)) / 1000)
                    .wrapping_sub(self.launched_since_ms);
                if time_ms > 0 {
                    self.launched_time_ms = self.launched_time_ms.wrapping_add(time_ms);
                } else {
                    self.launches = self.launches.wrapping_sub(1);
                }
                self.launched = false;
            }
            _ => {}
        }
    }

    fn start_time_to_now(&self, battery_uptime_ms: i64) -> i64 {
        if self.running {
            self.start_time_ms.wrapping_add(battery_uptime_ms)
                .wrapping_sub(self.running_since_ms)
        } else {
            self.start_time_ms
        }
    }
}

fn excessive_count(count: i32, max: i32, item: &str) -> Result<()> {
    if count > max {
        Err(Error::Format(format!("File corrupt: too many {item} {count}")))
    } else {
        Ok(())
    }
}

fn parcel_count(len: usize, item: &str) -> Result<i32> {
    i32::try_from(len).map_err(|_| {
        Error::Format(format!("BatteryStats {item} exceed Parcel count range"))
    })
}

fn read_optional_stopwatch(input: &mut BatteryStatsParcel) -> Option<StopwatchTimer> {
    if input.read_i32() == 0 {
        None
    } else {
        let mut timer = StopwatchTimer::default();
        timer.read_summary(input);
        Some(timer)
    }
}

fn write_optional_stopwatch(output: &mut BatteryStatsParcel,
    timer: Option<&StopwatchTimer>, now_us: i64, base: &OnBatteryTimeBase) -> Result<()> {
    if let Some(timer) = timer {
        output.i32(1)?;
        timer.write_summary(output, now_us, base)
    } else {
        output.i32(0)
    }
}

fn read_optional_dual(input: &mut BatteryStatsParcel) -> Option<DualTimerSummary> {
    if input.read_i32() == 0 {
        None
    } else {
        let mut timer = DualTimerSummary::default();
        timer.read(input);
        Some(timer)
    }
}

fn write_optional_dual(output: &mut BatteryStatsParcel,
    timer: Option<&DualTimerSummary>, now_us: i64,
    base: &OnBatteryTimeBase, background: &OnBatteryTimeBase) -> Result<()> {
    if let Some(timer) = timer {
        output.i32(1)?;
        timer.write(output, now_us, base, background)
    } else {
        output.i32(0)
    }
}

#[allow(dead_code)] // Full Impl summary calls these at the original per-Uid stream slots.
impl UidCollections {
    /// Original Uid.Pkg.noteWakeupAlarmLocked/Counter.stepAtomic. All access to this same
    /// package/tag i32 slot is under Impl's monitor; the original Counter's time-start/stop
    /// callbacks are empty. Borrow its live screen-off TimeBase at the increment, without a
    /// second observer registry. The existing v212 slot and reset_packages own restore/drop.
    pub(in crate::native_battery_stats_device_idle) fn note_wakeup_alarm(&mut self, package: Option<&str>, tag: Option<&str>,
        screen_off_base: &OnBatteryTimeBase) {
        let count = self.packages.entry(package.map(|name| name.to_utf16_vec()))
            .or_default().wakeup_alarms.entry(tag.map(|name| name.to_utf16_vec()))
            .or_default();
        // Construct the zero Counter even when the screen is on; only stepAtomic is gated.
        if screen_off_base.is_running() { *count = count.wrapping_add(1); }
    }

    /// getServiceStatsLocked creates the package and service even for a STOP event.
    /// Serv's TimeBase observer callbacks are empty; each operation reads the same live
    /// global battery-uptime base instead of retaining a second clock or observer state.
    pub(in crate::native_battery_stats_device_idle) fn note_service(&mut self, package: &str, service: &str,
        activity: ServiceActivity, uptime_ms: i64, base: &OnBatteryTimeBase) {
        self.packages.entry(Some(package.to_utf16_vec())).or_default()
            .services.entry(Some(service.to_utf16_vec())).or_default()
            .note(activity, uptime_ms, base);
    }

    /// Uid.reset detaches package/service observers then clears this original map.
    /// Their observer callbacks are empty; dropping the same rows removes their implicit
    /// TimeBase borrowing without an additional registry or strong ownership cycle.
    pub(in crate::native_battery_stats_device_idle) fn reset_packages(&mut self) {
        self.packages.clear();
    }

    /// OverflowArrayMap.startObject selects the existing name, a currently overflowed name,
    /// or a new/overflow timer before StopwatchTimer.startRunningLocked tests mNesting.
    pub(in crate::native_battery_stats_device_idle) fn partial_will_enter_pool(&self, name: &[u16], max_names: usize) -> bool {
        let key = Some(name.to_vec());
        let selected = if self.wakelocks.contains_key(&key) { key }
            else if self.active_wakelock_overflow.contains_key(name)
                || self.wakelocks.len() >= max_names {
                Some("*overflow*".to_utf16_vec())
            } else { return true };
        self.wakelocks.get(&selected).and_then(|wake| wake.partial.as_ref())
            .map_or(true, |timer| !timer.main_is_running())
    }

    /// Stop only refreshes the pool when the selected StopwatchTimer is on its final nesting.
    pub(in crate::native_battery_stats_device_idle) fn partial_will_leave_pool(&self, name: &[u16]) -> bool {
        let key = Some(name.to_vec());
        let selected = if self.wakelocks.contains_key(&key) { key }
            else if self.active_wakelock_overflow.contains_key(name) {
                Some("*overflow*".to_utf16_vec())
            } else { return false };
        self.wakelocks.get(&selected).and_then(|wake| wake.partial.as_ref())
            .map_or(false, |timer| timer.main_will_stop())
    }

    // One original OverflowArrayMap<Wakelock>, shared by all timer types.
    fn start_wakelock_object(&mut self, name: &[u16], max_names: usize) -> Option<Vec<u16>> {
        let key = Some(name.to_vec());
        let overflow = Some("*overflow*".to_utf16_vec());
        if self.wakelocks.contains_key(&key) { key }
            else if let Some(count) = self.active_wakelock_overflow.get_mut(name) {
                *count = count.wrapping_add(1);
                overflow
            } else if self.wakelocks.len() >= max_names {
                self.active_wakelock_overflow.insert(name.to_vec(), 1);
                overflow
            } else { key }
    }

    fn stop_wakelock_object(&mut self, name: &[u16]) -> Option<Option<Vec<u16>>> {
        let key = Some(name.to_vec());
        if self.wakelocks.contains_key(&key) { Some(key) }
        else if let Some(count) = self.active_wakelock_overflow.get_mut(name) {
            *count = count.wrapping_sub(1);
            if *count <= 0 { self.active_wakelock_overflow.remove(name); }
            Some(Some("*overflow*".to_utf16_vec()))
        } else { None }
    }

    pub(in crate::native_battery_stats_device_idle) fn start_partial_wakelock(&mut self, pid: i32, name: &[u16],
        elapsed_ms: i64, max_names: usize, main: &OnBatteryTimeBase,
        background: &OnBatteryTimeBase) -> (Vec<u16>, bool) {
        let selected = self.start_wakelock_object(name, max_names);
        let selected_name = selected.clone().expect("non-null wakelock name");
        let timer = self.wakelocks.entry(selected).or_default().partial
            .get_or_insert_with(Default::default);
        let first = !timer.main_is_running();
        timer.start(elapsed_ms, main, background);
        if pid >= 0 {
            let state = self.wake_pids.entry(pid).or_default();
            if state.nesting == 0 { state.start_ms = elapsed_ms; }
            state.nesting = state.nesting.wrapping_add(1);
        }
        (selected_name, first)
    }

    pub(in crate::native_battery_stats_device_idle) fn stop_partial_wakelock(&mut self, pid: i32, name: &[u16],
        elapsed_ms: i64, main: &OnBatteryTimeBase, background: &OnBatteryTimeBase)
        -> Option<Vec<u16>> {
        let selected = self.stop_wakelock_object(name);
        let stopped = if let Some(timer) = selected.as_ref().and_then(|key| self.wakelocks.get_mut(key))
            .and_then(|wake| wake.partial.as_mut()) {
            let running = timer.main_is_running();
            timer.stop(elapsed_ms, main, background);
            if running && !timer.main_is_running() {
                selected.clone().flatten()
            } else { None }
        } else {
            native_framework::native_log_wtf::wtf_stack(native_framework::native_log_wtf::SYSTEM, "BatteryStatsImpl",
                "Stopping partial wakelock timer without an active name");
            None
        };
        if pid >= 0 {
            if let Some(state) = self.wake_pids.get_mut(&pid) {
                if state.nesting > 0 {
                    state.nesting -= 1;
                    if state.nesting == 0 {
                        state.sum_ms = state.sum_ms.wrapping_add(elapsed_ms - state.start_ms);
                        state.start_ms = 0;
                    }
                }
            }
        }
        stopped
    }

    pub(in crate::native_battery_stats_device_idle) fn refresh_partial_pool(&mut self, name: &[u16],
        battery_realtime_us: i64, pool_size: usize) {
        if let Some(timer) = self.wakelocks.get_mut(&Some(name.to_vec()))
            .and_then(|wake| wake.partial.as_mut()) {
            timer.refresh_main_pool(battery_realtime_us, pool_size);
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn set_partial_pool_size(&mut self, name: &[u16], size: usize) {
        if let Some(timer) = self.wakelocks.get_mut(&Some(name.to_vec()))
            .and_then(|wake| wake.partial.as_mut()) {
            timer.set_main_pool_size(size);
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn full_will_enter_pool(&self, name: &[u16], max_names: usize) -> bool {
        let key = Some(name.to_vec());
        let selected = if self.wakelocks.contains_key(&key) { key }
            else if self.active_wakelock_overflow.contains_key(name)
                || self.wakelocks.len() >= max_names {
                Some("*overflow*".to_utf16_vec())
            } else { return true };
        self.wakelocks.get(&selected).and_then(|wake| wake.full.as_ref())
            .map_or(true, |timer| !timer.is_running())
    }

    pub(in crate::native_battery_stats_device_idle) fn full_will_leave_pool(&self, name: &[u16]) -> bool {
        let key = Some(name.to_vec());
        let selected = if self.wakelocks.contains_key(&key) { key }
            else if self.active_wakelock_overflow.contains_key(name) {
                Some("*overflow*".to_utf16_vec())
            } else { return false };
        self.wakelocks.get(&selected).and_then(|wake| wake.full.as_ref())
            .map_or(false, |timer| timer.will_stop())
    }

    pub(in crate::native_battery_stats_device_idle) fn start_full_wakelock(&mut self, name: &[u16], elapsed_ms: i64,
        max_names: usize, base: &OnBatteryTimeBase) -> (Vec<u16>, bool) {
        let selected = self.start_wakelock_object(name, max_names);
        let selected_name = selected.clone().expect("non-null wakelock name");
        let timer = self.wakelocks.entry(selected).or_default().full
            .get_or_insert_with(Default::default);
        let first = !timer.is_running();
        timer.start(elapsed_ms, base);
        (selected_name, first)
    }

    pub(in crate::native_battery_stats_device_idle) fn stop_full_wakelock(&mut self, name: &[u16], elapsed_ms: i64,
        base: &OnBatteryTimeBase) -> Option<Vec<u16>> {
        let selected = self.stop_wakelock_object(name);
        if let Some(wake) = selected.as_ref().and_then(|key| self.wakelocks.get_mut(key)) {
            // getWakelockTimerLocked constructs a type-specific timer even on STOP.
            let timer = wake.full.get_or_insert_with(Default::default);
            let running = timer.is_running();
            timer.stop(elapsed_ms, base);
            if running && !timer.is_running() { selected.flatten() } else { None }
        } else {
            native_framework::native_log_wtf::wtf_stack(native_framework::native_log_wtf::SYSTEM, "BatteryStatsImpl",
                "Stopping full wakelock timer without an active name");
            None
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn refresh_full_pool(&mut self, name: &[u16], now_us: i64, size: usize) {
        if let Some(timer) = self.wakelocks.get_mut(&Some(name.to_vec()))
            .and_then(|wake| wake.full.as_mut()) {
            timer.refresh_pool(now_us, size);
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn set_full_pool_size(&mut self, name: &[u16], size: usize) {
        if let Some(timer) = self.wakelocks.get_mut(&Some(name.to_vec()))
            .and_then(|wake| wake.full.as_mut()) {
            timer.set_pool_size(size);
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn on_full_wake_time_stopped(&mut self, now_us: i64) {
        for timer in self.wakelocks.values_mut().filter_map(|wake| wake.full.as_mut()) {
            timer.on_time_stopped(now_us);
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn reset_full_wakelocks(&mut self, elapsed_us: i64,
        base: &OnBatteryTimeBase) -> bool {
        let mut active = false;
        self.wakelocks.retain(|_, wake| {
            let Some(timer) = wake.full.as_mut() else { return true; };
            timer.reset(elapsed_us, base);
            if timer.is_running() {
                active = true;
            } else if !wake.partial.as_ref().map_or(false, |timer| timer.main_is_running())
                && !wake.window.as_ref().map_or(false, |timer| timer.is_running())
                && !wake.draw.as_ref().map_or(false, |timer| timer.is_running()) {
                // Wakelock.reset detaches its timers only when no type is active.
                // Leave the pre-existing other-type accounting/reset path untouched.
                wake.full = None;
            }
            wake.full.is_some() || wake.partial.is_some() || wake.window.is_some() || wake.draw.is_some()
        });
        active
    }

    pub(in crate::native_battery_stats_device_idle) fn on_wake_screen_off_time_changed(&mut self, running: bool,
        battery_realtime_us: i64) {
        for timer in self.wakelocks.values_mut().filter_map(|wake| wake.partial.as_mut()) {
            if running { timer.on_main_time_started(battery_realtime_us); }
            else { timer.on_main_time_stopped(battery_realtime_us); }
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn on_wake_background_time_changed(&mut self, running: bool,
        battery_realtime_us: i64) {
        for timer in self.wakelocks.values_mut().filter_map(|wake| wake.partial.as_mut()) {
            if running { timer.on_sub_time_started(battery_realtime_us); }
            else { timer.on_sub_time_stopped(battery_realtime_us); }
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn start_sync(&mut self, name: &[u16], elapsed_ms: i64,
        max_names: usize, main: &OnBatteryTimeBase, background: &OnBatteryTimeBase) {
        let key = Some(name.to_vec());
        let overflow = Some("*overflow*".to_utf16_vec());
        let selected = if self.syncs.contains_key(&key) { key }
            else if let Some(count) = self.active_sync_overflow.get_mut(name) {
                *count = count.wrapping_add(1);
                overflow
            } else if self.syncs.len() >= max_names {
                self.active_sync_overflow.insert(name.to_vec(), 1);
                overflow
            } else { key };
        self.syncs.entry(selected).or_default().start(elapsed_ms, main, background);
    }

    pub(in crate::native_battery_stats_device_idle) fn stop_sync(&mut self, name: &[u16], elapsed_ms: i64,
        main: &OnBatteryTimeBase, background: &OnBatteryTimeBase) {
        let key = Some(name.to_vec());
        if let Some(timer) = self.syncs.get_mut(&key) {
            timer.stop(elapsed_ms, main, background);
        } else if let Some(count) = self.active_sync_overflow.get_mut(name) {
            let overflow = Some("*overflow*".to_utf16_vec());
            if let Some(timer) = self.syncs.get_mut(&overflow) {
                *count = count.wrapping_sub(1);
                if *count <= 0 { self.active_sync_overflow.remove(name); }
                timer.stop(elapsed_ms, main, background);
            } else {
                native_framework::native_log_wtf::wtf_stack(native_framework::native_log_wtf::SYSTEM,
                    "BatteryStatsImpl", "Active Sync overflow has no overflow timer");
            }
        } else {
            native_framework::native_log_wtf::wtf_stack(native_framework::native_log_wtf::SYSTEM,
                "BatteryStatsImpl", "Stopping Sync timer with no matching sync name or active overflow");
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn start_job(&mut self, name: &[u16], elapsed_ms: i64,
        max_names: usize, main: &OnBatteryTimeBase, background: &OnBatteryTimeBase) {
        let key = Some(name.to_vec());
        let overflow = Some("*overflow*".to_utf16_vec());
        let selected = if self.jobs.contains_key(&key) { key }
            else if let Some(count) = self.active_job_overflow.get_mut(name) {
                *count = count.wrapping_add(1);
                overflow
            } else if self.jobs.len() >= max_names {
                self.active_job_overflow.insert(name.to_vec(), 1);
                overflow
            } else { key };
        self.jobs.entry(selected).or_default().start(elapsed_ms, main, background);
    }

    pub(in crate::native_battery_stats_device_idle) fn stop_job(&mut self, name: &[u16], elapsed_ms: i64,
        main: &OnBatteryTimeBase, background: &OnBatteryTimeBase,
        on_battery: bool, stop_reason: i32) {
        let key = Some(name.to_vec());
        if let Some(timer) = self.jobs.get_mut(&key) {
            timer.stop(elapsed_ms, main, background);
        } else if let Some(count) = self.active_job_overflow.get_mut(name) {
            let overflow = Some("*overflow*".to_utf16_vec());
            if let Some(timer) = self.jobs.get_mut(&overflow) {
                *count = count.wrapping_sub(1);
                if *count <= 0 { self.active_job_overflow.remove(name); }
                timer.stop(elapsed_ms, main, background);
            } else {
                native_framework::native_log_wtf::wtf_stack(native_framework::native_log_wtf::SYSTEM, "BatteryStatsImpl",
                    "Active Job overflow has no overflow timer");
            }
        } else {
            native_framework::native_log_wtf::wtf_stack(native_framework::native_log_wtf::SYSTEM, "BatteryStatsImpl",
                "Stopping Job timer with no matching job name or active overflow");
        }
        if on_battery {
            let count = self.job_completions.entry(key).or_default()
                .entry(stop_reason).or_default();
            *count = count.wrapping_add(1);
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn on_job_main_time_changed(&mut self, running: bool,
        battery_realtime_us: i64) {
        for timer in self.jobs.values_mut().chain(self.syncs.values_mut()) {
            if running { timer.on_main_time_started(battery_realtime_us); }
            else { timer.on_main_time_stopped(battery_realtime_us); }
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn on_job_background_time_changed(&mut self, running: bool,
        battery_realtime_us: i64) {
        for timer in self.jobs.values_mut().chain(self.syncs.values_mut()) {
            if running { timer.on_sub_time_started(battery_realtime_us); }
            else { timer.on_sub_time_stopped(battery_realtime_us); }
        }
    }
    pub(in crate::native_battery_stats_device_idle) fn read_sensors(&mut self, input: &mut BatteryStatsParcel) -> Result<()> {
        let count = input.read_i32();
        excessive_count(count, 1_000, "sensors")?;
        for _ in 0..count {
            let sensor = input.read_i32();
            let timer = read_optional_dual(input);
            self.sensors.insert(sensor, timer);
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn write_sensors(&self, output: &mut BatteryStatsParcel,
        now_us: i64, on_battery: &OnBatteryTimeBase,
        on_battery_background: &OnBatteryTimeBase) -> Result<()> {
        output.i32(parcel_count(self.sensors.len(), "sensors")?)?;
        for (sensor, timer) in &self.sensors {
            output.i32(*sensor)?;
            write_optional_dual(output, timer.as_ref(), now_us,
                on_battery, on_battery_background)?;
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn read_processes(&mut self, input: &mut BatteryStatsParcel,
        processes: &mut BTreeMap<Option<Vec<u16>>, ProcessBatteryCpuTimes>) -> Result<()> {
        let count = input.read_i32();
        excessive_count(count, 1_000, "processes")?;
        for _ in 0..count {
            let name = input.read_string16()?;
            processes.entry(name).or_default().read_summary(input)?;
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn write_processes(&self, output: &mut BatteryStatsParcel,
        processes: &BTreeMap<Option<Vec<u16>>, ProcessBatteryCpuTimes>) -> Result<()> {
        output.i32(parcel_count(processes.len(), "processes")?)?;
        for (name, process) in processes {
            output.string16(name.as_deref())?;
            process.write_summary(output)?;
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn read_packages(&mut self, input: &mut BatteryStatsParcel) -> Result<()> {
        let count = input.read_i32();
        excessive_count(count, 10_000, "packages")?;
        for _ in 0..count {
            let name = input.read_string16()?;
            let package = self.packages.entry(name).or_default();
            let alarms = input.read_i32();
            excessive_count(alarms, 10_000, "wakeup alarms")?;
            package.wakeup_alarms.clear();
            for _ in 0..alarms {
                package.wakeup_alarms.insert(input.read_string16()?, input.read_i32());
            }
            let services = input.read_i32();
            excessive_count(services, 10_000, "services")?;
            for _ in 0..services {
                let service = package.services.entry(input.read_string16()?).or_default();
                service.start_time_ms = input.read_i64();
                service.starts = input.read_i32();
                service.launches = input.read_i32();
            }
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn write_packages(&self, output: &mut BatteryStatsParcel,
        now_uptime_us: i64, base: &OnBatteryTimeBase) -> Result<()> {
        output.i32(parcel_count(self.packages.len(), "packages")?)?;
        for (name, package) in &self.packages {
            output.string16(name.as_deref())?;
            output.i32(parcel_count(package.wakeup_alarms.len(), "wakeup alarms")?)?;
            for (alarm, count) in &package.wakeup_alarms {
                output.string16(alarm.as_deref())?;
                output.i32(*count)?;
            }
            output.i32(parcel_count(package.services.len(), "services")?)?;
            for (service_name, service) in &package.services {
                output.string16(service_name.as_deref())?;
                output.i64(service.start_time_to_now(base.uptime(now_uptime_us) / 1000))?;
                output.i32(service.starts)?;
                output.i32(service.launches)?;
            }
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn read_wakelocks(&mut self, input: &mut BatteryStatsParcel,
        max_wakelocks_per_uid: i32) -> Result<()> {
        let count = input.read_i32();
        excessive_count(count, max_wakelocks_per_uid + 1, "wake locks")?;
        for _ in 0..count {
            let name = input.read_string16()?;
            let wake = self.wakelocks.entry(name).or_default();
            wake.full = read_optional_stopwatch(input);
            wake.partial = read_optional_dual(input);
            wake.window = read_optional_stopwatch(input);
            wake.draw = read_optional_stopwatch(input);
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn write_wakelocks(&self, output: &mut BatteryStatsParcel,
        now_us: i64, on_battery: &OnBatteryTimeBase,
        on_battery_screen_off: &OnBatteryTimeBase,
        on_battery_screen_off_background: &OnBatteryTimeBase) -> Result<()> {
        output.i32(parcel_count(self.wakelocks.len(), "wake locks")?)?;
        for (name, wake) in &self.wakelocks {
            output.string16(name.as_deref())?;
            write_optional_stopwatch(output, wake.full.as_ref(), now_us, on_battery)?;
            write_optional_dual(output, wake.partial.as_ref(), now_us,
                on_battery_screen_off, on_battery_screen_off_background)?;
            write_optional_stopwatch(output, wake.window.as_ref(), now_us, on_battery)?;
            write_optional_stopwatch(output, wake.draw.as_ref(), now_us, on_battery)?;
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn read_syncs_and_jobs(&mut self, input: &mut BatteryStatsParcel,
        max_wakelocks_per_uid: i32) -> Result<()> {
        read_dual_map(input, &mut self.syncs, max_wakelocks_per_uid, "syncs")?;
        read_dual_map(input, &mut self.jobs, max_wakelocks_per_uid, "job timers")
    }

    pub(in crate::native_battery_stats_device_idle) fn write_syncs_and_jobs(&self, output: &mut BatteryStatsParcel,
        now_us: i64, on_battery: &OnBatteryTimeBase,
        on_battery_background: &OnBatteryTimeBase) -> Result<()> {
        write_dual_map(output, &self.syncs, now_us, on_battery, on_battery_background)?;
        write_dual_map(output, &self.jobs, now_us, on_battery, on_battery_background)
    }

    pub(in crate::native_battery_stats_device_idle) fn read_job_completions_and_deferred(
        &mut self, input: &mut BatteryStatsParcel) -> Result<()> {
        let jobs = input.read_i32();
        for _ in 0..jobs {
            let name = input.read_string16()?;
            let types = input.read_i32();
            if types > 0 {
                let mut counts = BTreeMap::new();
                for _ in 0..types {
                    counts.insert(input.read_i32(), input.read_i32());
                }
                self.job_completions.insert(name, counts);
            }
        }
        self.jobs_deferred_events = input.read_i32();
        self.jobs_deferred_count = input.read_i32();
        self.jobs_freshness_time_ms.read_summary(input);
        for bucket in &mut self.jobs_freshness_buckets {
            *bucket = if input.read_i32() != 0 { Some(input.read_i32()) } else { None };
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn write_job_completions_and_deferred(
        &self, output: &mut BatteryStatsParcel) -> Result<()> {
        output.i32(parcel_count(self.job_completions.len(), "job completions")?)?;
        for (name, types) in &self.job_completions {
            output.string16(name.as_deref())?;
            output.i32(parcel_count(types.len(), "job completion types")?)?;
            for (kind, count) in types {
                output.i32(*kind)?;
                output.i32(*count)?;
            }
        }
        output.i32(self.jobs_deferred_events)?;
        output.i32(self.jobs_deferred_count)?;
        self.jobs_freshness_time_ms.write_summary(output)?;
        for bucket in &self.jobs_freshness_buckets {
            if let Some(count) = bucket {
                output.i32(1)?;
                output.i32(*count)?;
            } else {
                output.i32(0)?;
            }
        }
        Ok(())
    }
}

fn read_dual_map(input: &mut BatteryStatsParcel,
    map: &mut BTreeMap<Option<Vec<u16>>, DualTimerSummary>,
    max_wakelocks_per_uid: i32, item: &str) -> Result<()> {
    let count = input.read_i32();
    excessive_count(count, max_wakelocks_per_uid + 1, item)?;
    for _ in 0..count {
        let name = input.read_string16()?;
        map.entry(name).or_default().read(input);
    }
    Ok(())
}

fn write_dual_map(output: &mut BatteryStatsParcel,
    map: &BTreeMap<Option<Vec<u16>>, DualTimerSummary>, now_us: i64,
    on_battery: &OnBatteryTimeBase,
    on_battery_background: &OnBatteryTimeBase) -> Result<()> {
    output.i32(parcel_count(map.len(), "dual timers")?)?;
    for (name, timer) in map {
        output.string16(name.as_deref())?;
        timer.write(output, now_us, on_battery, on_battery_background)?;
    }
    Ok(())
}
