// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsImpl's v212 summary stream. The caller owns the original Impl monitor, Parcel,
//! AtomicFile and History; this module only orders the already owned fields in that same stream.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::BatteryStatsState;
use crate::native_battery_stats_device_idle::external_stats::CpuStatsCollector;
use crate::native_battery_stats_device_idle::history_step_details::UidHistoryStepTimes;
use crate::native_battery_stats_device_idle::summary::SummaryParcel;
use native_framework::native_battery_stats_history::{BatteryStatsParcel, Error, Result};
use native_framework::native_energy_consumer_stats::{EnergyConsumerConfig, EnergyConsumerStats};
use std::io::{Read, Write};
use std::sync::Arc;

const VERSION: i32 = 212;
const MAX_UIDS: i32 = 10_000;
const MILLISECONDS_IN_YEAR: i64 = 365 * 24 * 3600 * 1000;

pub(in crate::native_battery_stats_device_idle) enum ReadLockedOutcome {
    Restored,
    CorruptSummary,
    CorruptHistory,
}

fn process_state_names() -> Vec<Option<Vec<u16>>> {
    ["unspecified", "fg", "bg", "fgs", "cached"].iter()
        .map(|name| Some(name.to_utf16_vec())).collect()
}

#[allow(dead_code)] // The paired readLocked/writeSyncLocked AtomicFile boundary calls these.
impl BatteryStatsState {
    // BatteryStatsImpl.pullPendingStateUpdatesLocked is called before the first byte of a
    // summary is written. The Native on_battery field is set at the same transition as the
    // original mOnBatteryInternal; keep both cumulative and since-charge live counters.
    fn pull_pending_state_updates_locked(&mut self) {
        if !self.on_battery {
            return;
        }
        let state = self.screen.state();
        let level = self.discharge_current_level;
        if matches!(state, 2 | 5 | 6) {
            let diff = self.discharge_screen_on_unplug_level.wrapping_sub(level);
            if diff > 0 {
                self.discharge_amount_screen_on = self.discharge_amount_screen_on.wrapping_add(diff);
                self.discharge_amount_screen_on_since_charge =
                    self.discharge_amount_screen_on_since_charge.wrapping_add(diff);
            }
            self.discharge_screen_on_unplug_level = level;
            self.discharge_screen_off_unplug_level = 0;
            self.discharge_screen_doze_unplug_level = 0;
        } else if matches!(state, 3 | 4) {
            let diff = self.discharge_screen_doze_unplug_level.wrapping_sub(level);
            if diff > 0 {
                self.discharge_amount_screen_doze = self.discharge_amount_screen_doze.wrapping_add(diff);
                self.discharge_amount_screen_doze_since_charge =
                    self.discharge_amount_screen_doze_since_charge.wrapping_add(diff);
            }
            self.discharge_screen_on_unplug_level = 0;
            self.discharge_screen_doze_unplug_level = level;
            self.discharge_screen_off_unplug_level = 0;
        } else if state == 1 {
            let diff = self.discharge_screen_off_unplug_level.wrapping_sub(level);
            if diff > 0 {
                self.discharge_amount_screen_off = self.discharge_amount_screen_off.wrapping_add(diff);
                self.discharge_amount_screen_off_since_charge =
                    self.discharge_amount_screen_off_since_charge.wrapping_add(diff);
            }
            self.discharge_screen_on_unplug_level = 0;
            self.discharge_screen_doze_unplug_level = 0;
            self.discharge_screen_off_unplug_level = level;
        }
    }

    // getStartClockTime records an event when an RTC correction makes the original start time
    // implausible. The returned correction is intentionally not assigned to mStartClockTimeMs.
    fn get_start_clock_time_locked(&mut self) -> Result<i64> {
        let current_ms = self.clock.current_time_millis();
        if (current_ms > MILLISECONDS_IN_YEAR
            && self.start_clock_time_ms < current_ms.wrapping_sub(MILLISECONDS_IN_YEAR))
            || self.start_clock_time_ms > current_ms
        {
            let elapsed_ms = self.clock.elapsed_realtime_millis();
            let uptime_ms = self.clock.uptime_millis();
            let mut access = self.calculator.for_history(&mut self.uid_stats,
                &self.history_sync, Some(self.history_sync.platform_idle.as_ref()));
            self.history.record_current_time_change(elapsed_ms, uptime_ms, current_ms,
                &mut access)?;
            Ok(current_ms.wrapping_sub(elapsed_ms.wrapping_sub(self.realtime_start_us / 1000)))
        } else {
            Ok(self.start_clock_time_ms)
        }
    }

    /// BatteryStatsImpl.readLocked after construction and PowerProfile installation. Daily
    /// XML is read before the summary catch/reset boundary; a corrupt summary or History
    /// takes the original resetAllStatsLocked path before the service is published.
    pub(in crate::native_battery_stats_device_idle) fn read_locked_v212(&mut self, cpu: &mut CpuStatsCollector)
        -> std::result::Result<ReadLockedOutcome, String> {
        self.daily.read_file(&self.daily_file).map_err(|error| error.to_string())?;
        self.uid_stats.clear();
        let mut parcel_extent = None;
        // Only the AtomicFile/Parcel stage sits inside readLocked's catch(Exception). The
        // daily reader is before it, and History.readSummary has its own false/reset result.
        let summary = (|| -> std::result::Result<(), String> {
            if let Some(mut parcel) = self.read_stats_parcel()? {
                self.read_v212_summary(&mut parcel, cpu).map_err(|error| error.to_string())?;
                parcel_extent = Some((parcel.position(), parcel.size()));
            }
            Ok(())
        })();
        if let Err(error) = summary {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "BatteryStatsImpl",
                &format!("Error reading battery statistics: {error}"));
            return Ok(ReadLockedOutcome::CorruptSummary);
        }
        let valid_history = self.read_history_summary_v212()?;
        if !valid_history {
            return Ok(ReadLockedOutcome::CorruptHistory);
        }
        self.finish_read_locked_v212()?;
        if let Some((cursor, size)) = parcel_extent {
            // This read-only evidence precedes the first constructor-scheduled AtomicFile
            // write. AOSP permits trailing data, so report rather than reject that case.
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "BatteryStatsImpl",
                &format!("v212 restore Parcel cursor={cursor}/{size} uids={} startCount={}",
                    self.uid_stats.len(), self.start_count));
        }
        Ok(ReadLockedOutcome::Restored)
    }

    pub(in crate::native_battery_stats_device_idle) fn read_history_summary_v212(&mut self)
        -> std::result::Result<bool, String> {
        {
            let mut access = self.calculator.for_history(&mut self.uid_stats,
                &self.history_sync, Some(self.history_sync.platform_idle.as_ref()));
            self.history.read_summary(&mut access).map_err(|error| error.to_string())
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn finish_read_locked_v212(&mut self) -> std::result::Result<(), String> {
        self.finish_summary_restore_platform_version()?;
        {
            let mut access = self.calculator.for_history(&mut self.uid_stats,
                &self.history_sync, Some(self.history_sync.platform_idle.as_ref()));
            self.history.continue_recording_history(&mut access)
                .map_err(|error| error.to_string())?;
        }
        self.daily.record_if_needed(false, self.clock.current_time_millis(),
            &mut self.daily_discharge_step_tracker, &mut self.daily_charge_step_tracker)
            .map_err(|error| error.to_string())
    }

    /// The readLocked corrupt-file reset on the still-unpublished Impl. This is reached only
    /// after the daily file has been read and before the first battery event, so no live Uid
    /// timer or display transition can be active. The reset persists the empty complete
    /// summary and History under the same Impl monitor, then the caller queues external sync
    /// and the asynchronous MSG_REPORT_RESET_STATS callback in the original order.
    pub(in crate::native_battery_stats_device_idle) fn reset_corrupt_file_during_create(&mut self)
        -> std::result::Result<(), String> {
        let uptime_us = self.clock.uptime_millis().wrapping_mul(1000);
        let elapsed_us = self.clock.elapsed_realtime_millis().wrapping_mul(1000);
        self.prepare_for_battery_stats_reset(crate::native_battery_stats_device_idle::usage_stats_store::RESET_REASON_CORRUPT_FILE)
            .map_err(|error| error.to_string())?;
        self.start_count = 0;
        self.start_clock_time_ms = self.clock.current_time_millis();
        self.on_battery_time_base.init(uptime_us, elapsed_us);
        self.on_battery_screen_off_time_base.init(uptime_us, elapsed_us);
        self.uptime_us = 0;
        self.realtime_us = 0;
        self.uptime_start_us = uptime_us;
        self.realtime_start_us = elapsed_us;
        self.realtime_start_millis = elapsed_us / 1000;
        self.screen.reset(elapsed_us, &self.on_battery_time_base);
        self.interactive_timer.reset(elapsed_us, &self.on_battery_time_base);
        self.global_timer_summary.reset(elapsed_us, &self.on_battery_time_base);
        for stats in self.per_rat.iter_mut().flatten() {
            stats.reset(elapsed_us, &self.on_battery_time_base);
        }
        self.radio_wifi_summary.reset(elapsed_us, &self.on_battery_time_base);
        self.wifi_activity.reset();
        self.bluetooth_activity.reset();
        self.modem_activity.reset();
        self.global_tail_summary.reset(elapsed_us, &self.on_battery_time_base);
        self.estimated_battery_capacity_mah = self.power_profile.as_ref()
            .map_or(-1, |profile| profile.profile.battery_capacity_mah() as i32);
        self.last_learned_battery_capacity_uah = -1;
        self.min_learned_battery_capacity_uah = -1;
        self.max_learned_battery_capacity_uah = -1;
        self.uid_stats.clear();
        self.rpm_timers.clear();
        self.screen_off_rpm_timers.clear();
        self.kernel_wakelock_timers.clear();
        self.kernel_memory_timers.clear();
        self.wakeup_reason_timers.clear();
        self.rail_stats.reset_totals();
        if let Some(energy) = self.global_energy_consumer_stats.as_mut() { energy.reset(); }
        if let Some(counter) = self.binder_thread_cpu_times_us.as_mut() { counter.reset_counts(); }
        self.low_discharge_amount_since_charge = 0;
        self.high_discharge_amount_since_charge = 0;
        self.discharge_amount_screen_on = 0;
        self.discharge_amount_screen_off = 0;
        self.discharge_amount_screen_doze = 0;
        self.discharge_amount_screen_on_since_charge = 0;
        self.discharge_amount_screen_off_since_charge = 0;
        self.discharge_amount_screen_doze_since_charge = 0;
        self.discharge_step_tracker.init();
        self.charge_step_tracker.init();
        self.discharge_counter = Default::default();
        self.discharge_screen_off_counter = Default::default();
        self.discharge_screen_doze_counter = Default::default();
        self.discharge_light_doze_counter = Default::default();
        self.discharge_deep_doze_counter = Default::default();
        {
            let mut access = self.calculator.for_history(&mut self.uid_stats,
                &self.history_sync, Some(self.history_sync.platform_idle.as_ref()));
            self.history.reset(&mut access).map_err(|error| error.to_string())?;
        }
        self.write_sync_locked()?;
        // resetAllStatsLocked sets this only after persisting the empty summary and History.
        // ExternalStatsWorker clears it after the queued full reset collection finishes.
        self.ignore_next_external_stats = true;
        Ok(())
    }

    /// The original AtomicFile.readFully/openRead authority, before Parcel.unmarshall.
    /// readLocked owns the catch/reset boundary; the caller must not reclassify a corrupt
    /// summary as an absent file.
    pub(in crate::native_battery_stats_device_idle) fn read_stats_parcel(&self) -> std::result::Result<Option<BatteryStatsParcel>, String> {
        if !native_framework::native_atomic_file::atomic_file_exists(&self.stats_file)
            .map_err(|error| error.to_string())? {
            return Ok(None);
        }
        let mut raw = Vec::new();
        native_framework::native_atomic_file::open_atomic_read(&self.stats_file)
            .map_err(|error| error.to_string())?
            .read_to_end(&mut raw).map_err(|error| error.to_string())?;
        BatteryStatsParcel::from_bytes(&raw).map(Some).map_err(|error| error.to_string())
    }

    /// writeStatsLocked's original Parcel-then-AtomicFile boundary. The same mWriteLock is
    /// separate from the Impl monitor, and mLastWriteTime advances before startWrite, even
    /// when the latter raises IOException.
    pub(in crate::native_battery_stats_device_idle) fn write_stats_atomic_locked(&mut self) -> std::result::Result<(), String> {
        if self.shutting_down {
            return Ok(());
        }
        let mut parcel = BatteryStatsParcel::new().map_err(|error| error.to_string())?;
        self.write_v212_summary(&mut parcel).map_err(|error| error.to_string())?;
        self.last_write_time_ms = self.clock.elapsed_realtime_millis();
        let _write = self.stats_write_lock.lock().unwrap_or_else(|error| error.into_inner());
        let start_ms = self.clock.uptime_millis();
        match native_framework::native_atomic_file::start_atomic_write(&self.stats_file) {
            Ok((mut stream, _new_path)) => {
                let written = stream.write_all(parcel.bytes())
                    .and_then(|_| stream.flush())
                    .and_then(|_| native_framework::native_atomic_file::finish_atomic_write(
                        &self.stats_file, &stream));
                if let Err(error) = written {
                    if !native_framework::native_atomic_file::is_io_error(&error) {
                        return Err(error.to_string());
                    }
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "BatteryStatsImpl",
                        &format!("Error writing battery statistics: {error}"));
                    native_framework::native_atomic_file::fail_atomic_write(&self.stats_file, &stream)
                        .map_err(|error| error.to_string())?;
                } else {
                    self.diagnostics.commit_sys_config_file("batterystats",
                        self.clock.uptime_millis().wrapping_sub(start_ms));
                }
            }
            Err(error) if native_framework::native_atomic_file::is_io_error(&error) => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "BatteryStatsImpl",
                    &format!("Error writing battery statistics: {error}"));
            }
            Err(error) => return Err(error.to_string()),
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn read_v212_summary(
        &mut self,
        input: &mut BatteryStatsParcel,
        cpu: &mut CpuStatsCollector,
    ) -> Result<()> {
        let version = input.read_i32();
        if version != VERSION {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "BatteryStats",
                &format!("readFromParcel: version got {version}, expected {VERSION}; erasing old stats"));
            return Ok(());
        }
        self.history.read_summary_from_parcel(input)?;
        self.read_summary_header(input)?;
        self.read_discharge_scalar_summary(input);
        self.read_level_step_summary(&mut SummaryParcel(input))
            .map_err(|error| Error::Dependency(Box::new(error)))?;
        self.read_discharge_counter_summary(input);
        self.daily.read_summary(input)?;
        self.charge_time_to_full_seconds = input.read_i64();

        let saved_config = EnergyConsumerConfig::read_optional_summary(
            &mut SummaryParcel(input)).map_err(Error::Format)?;
        let saved_global = EnergyConsumerStats::read_optional_summary(
            self.energy_config.clone(), &mut SummaryParcel(input), |file, current| {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "BatteryStatsImpl",
                    &format!("Global EnergyConsumerStats bucket count {file}, expected {current}"));
            }).map_err(Error::Format)?;
        if let Some(config) = saved_config.filter(|config|
            config.state_names == process_state_names()) {
            self.energy_config = Some(Arc::new(config));
            self.global_energy_consumer_stats = saved_global;
        }
        self.advance_start_count_after_energy_summary();

        self.read_screen_summary(input)?;
        self.interactive_timer.read_summary(input);
        self.read_fixed_global_timer_summary(input);
        self.read_rat_summary(input)?;
        self.read_radio_wifi_before_activity(input);
        self.read_wifi_activity_summary(input)?;
        self.read_gps_quality_summary(input);
        self.read_bluetooth_modem_activity_summary(input)?;
        self.read_global_tail_summary(input);
        self.read_global_timer_maps(input)?;

        let uid_count = input.read_i32();
        if uid_count > MAX_UIDS {
            return Err(Error::Format(format!("File corrupt: too many uids {uid_count}")));
        }
        let elapsed_ms = self.clock.elapsed_realtime_millis();
        let uptime_ms = self.clock.uptime_millis();
        for _ in 0..uid_count {
            let uid = input.read_i32();
            self.uid_stats.insert(uid, Box::new(UidHistoryStepTimes::new(elapsed_ms, uptime_ms)));
            let profile = self.power_profile.as_ref().map(|profile| profile.profile.as_ref());
            let mut frequency_count = || -> std::result::Result<usize, native_framework::native_handler_runtime::CallbackFailure> {
                self.cpu_frequencies.count(cpu, profile)
            };
            self.uid_stats.get_mut(&uid).expect("Uid inserted above").read_v212_summary(
                input, &self.on_battery_time_base,
                self.on_battery_screen_off_time_base.is_running(), profile,
                &mut frequency_count, self.energy_config.clone(),
                if self.low_ram { 40 } else { 200 }, self.clock.as_ref())?;
        }
        self.read_binder_thread_cpu_summary(input)
    }

    pub(in crate::native_battery_stats_device_idle) fn write_v212_summary(
        &mut self,
        output: &mut BatteryStatsParcel,
    ) -> Result<()> {
        self.pull_pending_state_updates_locked();
        self.get_start_clock_time_locked()?;
        let now_uptime_us = self.clock.uptime_millis().wrapping_mul(1000);
        let now_realtime_us = self.clock.elapsed_realtime_millis().wrapping_mul(1000);
        output.i32(VERSION)?;
        self.history.write_summary_to_parcel(output)?;
        self.write_summary_header(output, now_uptime_us, now_realtime_us)?;
        self.write_discharge_scalar_summary(output)?;
        self.write_level_step_summary(&mut SummaryParcel(output))
            .map_err(|error| Error::Dependency(Box::new(error)))?;
        self.write_discharge_counter_summary(output)?;
        self.daily.write_summary(output)?;
        output.i64(self.charge_time_to_full_seconds)?;
        EnergyConsumerConfig::write_optional_summary(
            self.energy_config.as_deref(), &mut SummaryParcel(output))
            .map_err(Error::Format)?;
        EnergyConsumerStats::write_optional_summary(
            self.global_energy_consumer_stats.as_ref(), &mut SummaryParcel(output))
            .map_err(Error::Format)?;

        self.write_screen_summary(output, now_realtime_us)?;
        self.interactive_timer.write_summary(output, now_realtime_us,
            &self.on_battery_time_base)?;
        self.write_fixed_global_timer_summary(output, now_realtime_us)?;
        self.write_rat_summary(output, now_realtime_us)?;
        self.write_radio_wifi_before_activity(output, now_realtime_us)?;
        self.write_wifi_activity_summary(output)?;
        self.write_gps_quality_summary(output, now_realtime_us)?;
        self.write_bluetooth_modem_activity_summary(output)?;
        self.write_global_tail_summary(output, now_realtime_us)?;
        self.write_global_timer_maps(output)?;

        let count = i32::try_from(self.uid_stats.len()).map_err(|_| Error::Format(
            "BatteryStats Uid map exceeds Parcel count".to_owned()))?;
        output.i32(count)?;
        for (uid, row) in &mut self.uid_stats {
            output.i32(*uid)?;
            row.write_v212_summary(output, now_uptime_us, now_realtime_us,
                &self.on_battery_time_base, &self.on_battery_screen_off_time_base)?;
        }
        self.write_binder_thread_cpu_summary(output)
    }
}
