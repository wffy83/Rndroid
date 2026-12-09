// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsImpl v212 Uid stream, in the original partial-mutation order. Each row is
//! inserted into mUidStats before these reads; a malformed later slot retains that prefix
//! until readLocked's original corrupt-file reset.

use crate::native_battery_stats_device_idle::batch_timer::BatchTimer;
use crate::native_battery_stats_device_idle::history_step_details::UidHistoryStepTimes;
use crate::native_battery_stats_device_idle::interactive::OnBatteryTimeBase;
use crate::native_battery_stats_device_idle::summary::SummaryParcel;
use crate::native_battery_stats_device_idle::uid_summary::{read_mobile_radio_active_time, write_mobile_radio_active_time};
use native_framework::native_battery_stats_history::{BatteryStatsParcel, Clock, Error, Result};
use native_framework::native_energy_consumer_stats::{EnergyConsumerConfig, EnergyConsumerStats};
use native_framework::native_power_profile::PowerProfileCpuProjection;
use std::sync::Arc;

#[allow(dead_code)] // The full Impl reader/writer calls these at the Uid loop boundary.
impl UidHistoryStepTimes {
    // Each input is sampled at a distinct original Uid/readLocked point. Collapsing the live
    // timebases, profile, CPU-frequency query and Clock into a precomputed bundle would move
    // failure and partial-mutation boundaries in the v212 stream.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::native_battery_stats_device_idle) fn read_v212_summary(
        &mut self,
        input: &mut BatteryStatsParcel,
        global_battery_base: &OnBatteryTimeBase,
        on_battery_screen_off: bool,
        profile: Option<&PowerProfileCpuProjection>,
        cpu_frequency_count: &mut dyn FnMut() -> std::result::Result<usize, native_framework::native_handler_runtime::CallbackFailure>,
        energy_config: Option<Arc<EnergyConsumerConfig>>,
        max_wakelocks_per_uid: i32,
        clock: &dyn Clock,
    ) -> Result<()> {
        self.read_time_base_summaries(input)?;
        self.summary.read_before_process_state(input);
        self.process_state.as_mut().ok_or_else(|| Error::Format(
            "BatteryStats Uid lacks constructor process state".to_owned()))?
            .read_timer_summaries(input);
        if input.read_i32() != 0 {
            self.vibrator_on_timer.get_or_insert_with(||
                BatchTimer::new(global_battery_base)).read_summary(input);
        }
        self.summary.read_after_vibrator(input);
        if self.summary.has_network_activity() {
            self.process_state.as_mut().expect("Uid process state above")
                .mobile_radio_active_time = read_mobile_radio_active_time(input,
                    global_battery_base.is_running(), clock.elapsed_realtime_millis())?;
            self.summary.read_mobile_radio_active_count(input);
        }
        self.read_cpu_summary(input, profile, cpu_frequency_count,
            global_battery_base.is_running(), on_battery_screen_off, clock)?;
        self.energy_consumer_stats = EnergyConsumerStats::read_optional_summary(
            energy_config, &mut SummaryParcel(input), |file, current| {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "BatteryStatsImpl",
                    &format!("Uid EnergyConsumerStats bucket count {file}, expected {current}"));
            }).map_err(Error::Format)?;
        self.collections.read_wakelocks(input, max_wakelocks_per_uid)?;
        self.collections.read_syncs_and_jobs(input, max_wakelocks_per_uid)?;
        self.collections.read_job_completions_and_deferred(input)?;
        self.collections.read_sensors(input)?;
        self.collections.read_processes(input, &mut self.cpu.processes)?;
        self.collections.read_packages(input)
    }

    pub(in crate::native_battery_stats_device_idle) fn write_v212_summary(
        &mut self,
        output: &mut BatteryStatsParcel,
        now_uptime_us: i64,
        now_realtime_us: i64,
        global_battery_base: &OnBatteryTimeBase,
        screen_off_battery_base: &OnBatteryTimeBase,
    ) -> Result<()> {
        self.write_time_base_summaries(output, now_uptime_us, now_realtime_us)?;
        let process = self.process_state.as_ref().ok_or_else(|| Error::Format(
            "BatteryStats Uid lacks constructor process state".to_owned()))?;
        self.summary.write_before_process_state(output, now_realtime_us,
            global_battery_base, screen_off_battery_base,
            &process.background_time_base,
            &process.screen_off_background_time_base)?;
        process.write_timer_summaries(output, now_realtime_us, global_battery_base)?;
        if let Some(vibrator) = &mut self.vibrator_on_timer {
            output.i32(1)?;
            vibrator.write_summary(output, now_realtime_us)?;
        } else {
            output.i32(0)?;
        }
        self.summary.write_after_vibrator_before_mobile_radio_time(output)?;
        if self.summary.has_network_activity() {
            write_mobile_radio_active_time(output,
                process.mobile_radio_active_time.as_ref())?;
            self.summary.write_mobile_radio_active_count(output)?;
        }
        self.write_cpu_summary(output)?;
        EnergyConsumerStats::write_optional_summary(
            self.energy_consumer_stats.as_ref(), &mut SummaryParcel(output))
            .map_err(Error::Format)?;
        self.collections.write_wakelocks(output, now_realtime_us,
            global_battery_base, screen_off_battery_base,
            &process.screen_off_background_time_base)?;
        self.collections.write_syncs_and_jobs(output, now_realtime_us,
            global_battery_base, &process.background_time_base)?;
        self.collections.write_job_completions_and_deferred(output)?;
        self.collections.write_sensors(output, now_realtime_us,
            global_battery_base, &process.background_time_base)?;
        self.collections.write_processes(output, &self.cpu.processes)?;
        self.collections.write_packages(output, now_uptime_us, global_battery_base)
    }
}
