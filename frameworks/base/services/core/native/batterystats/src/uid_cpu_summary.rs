// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The v212 CPU summary slots of the one BatteryStatsImpl.Uid row. The live CPU reader and
//! restored counters share these fields; this module does not allocate a second UID table.

use crate::native_battery_stats_device_idle::history_step_details::{UidBatteryCpuTimes, UidHistoryStepTimes};
use crate::native_battery_stats_device_idle::sampling_counter::{LongSamplingCounter, LongSamplingCounterArray};
use crate::native_battery_stats_device_idle::uid_process_state::{ArrayCounter, BATTERY_CONSUMER_PROCESS_STATE_COUNT,
    PROC_STATE_TIME_COUNTER_STATE_COUNT};
use crate::native_battery_stats_device_idle::uid_summary::read_multi_state_body;
use native_framework::native_battery_stats_history::{BatteryStatsParcel, Clock, Error, Result};
use native_framework::native_power_profile::PowerProfileCpuProjection;

fn count(value: i32, what: &str) -> Result<usize> {
    usize::try_from(value).map_err(|_| Error::Format(format!(
        "BatteryStats negative {what} count {value}")))
}

fn output_count(value: usize, what: &str) -> Result<i32> {
    i32::try_from(value).map_err(|_| Error::Format(format!(
        "BatteryStats {what} exceeds Parcel count range")))
}

#[allow(dead_code)] // The complete v212 Uid stream calls these at its CPU slot.
impl UidHistoryStepTimes {
    pub(in crate::native_battery_stats_device_idle) fn read_cpu_summary(
        &mut self,
        input: &mut BatteryStatsParcel,
        profile: Option<&PowerProfileCpuProjection>,
        cpu_frequency_count: &mut dyn FnMut() -> std::result::Result<usize, native_framework::native_handler_runtime::CallbackFailure>,
        on_battery: bool,
        on_battery_screen_off: bool,
        clock: &dyn Clock,
    ) -> Result<()> {
        self.cpu.user_time_us = input.read_i64() as u64;
        self.cpu.system_time_us = input.read_i64() as u64;
        self.cpu.read_cluster_speed_times(input, profile)?;
        self.cpu.frequency_times_ms = LongSamplingCounterArray::read_nullable(input)?;
        self.cpu.screen_off_frequency_times_ms =
            LongSamplingCounterArray::read_nullable(input)?;

        let process = self.process_state.as_mut().ok_or_else(|| Error::Format(
            "BatteryStats Uid lacks constructor process state".to_owned()))?;
        if input.read_i32() != 0 {
            process.cpu_active_time = read_multi_state_body(input,
                usize::from(BATTERY_CONSUMER_PROCESS_STATE_COUNT), on_battery,
                clock.elapsed_realtime_millis())?;
        }
        self.cpu.cluster_times_ms = LongSamplingCounterArray::read_body(input)?;

        process.on_battery_frequency_times = None;
        if input.read_i32() != 0 {
            let expected_frequency_count = cpu_frequency_count().map_err(|error| Error::Dependency(Box::new(error)))?;
            process.on_battery_frequency_times = ArrayCounter::read_from_parcel(input,
                PROC_STATE_TIME_COUNTER_STATE_COUNT, expected_frequency_count,
                on_battery, clock.elapsed_realtime_millis())?;
        }
        process.screen_off_frequency_times = None;
        if input.read_i32() != 0 {
            let expected_frequency_count = cpu_frequency_count().map_err(|error| Error::Dependency(Box::new(error)))?;
            process.screen_off_frequency_times = ArrayCounter::read_from_parcel(input,
                PROC_STATE_TIME_COUNTER_STATE_COUNT, expected_frequency_count,
                on_battery_screen_off, clock.elapsed_realtime_millis())?;
        }
        self.cpu.mobile_radio_ap_wakeup_count = read_optional_long(input);
        self.cpu.wifi_radio_ap_wakeup_count = read_optional_long(input);
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn write_cpu_summary(&self, output: &mut BatteryStatsParcel) -> Result<()> {
        output.i64(self.cpu.user_time_us as i64)?;
        output.i64(self.cpu.system_time_us as i64)?;
        self.cpu.write_cluster_speed_times(output)?;
        LongSamplingCounterArray::write_nullable(output,
            self.cpu.frequency_times_ms.as_ref())?;
        LongSamplingCounterArray::write_nullable(output,
            self.cpu.screen_off_frequency_times_ms.as_ref())?;

        let process = self.process_state.as_ref().ok_or_else(|| Error::Format(
            "BatteryStats Uid lacks constructor process state".to_owned()))?;
        if let Some(counter) = &process.cpu_active_time {
            let counts = counter.counts().map_err(|error| Error::Format(error.to_string()))?;
            output.i32(output_count(counts.len(), "CPU active states")?)?;
            output.i32(output_count(counts.len(), "CPU active states")?)?;
            for value in counts { output.i64(value)?; }
        } else {
            output.i32(0)?;
        }
        self.cpu.cluster_times_ms.write_body(output)?;
        write_frequency_state_counter(output, process.on_battery_frequency_times.as_ref())?;
        write_frequency_state_counter(output, process.screen_off_frequency_times.as_ref())?;
        write_optional_long(output, self.cpu.mobile_radio_ap_wakeup_count.as_ref())?;
        write_optional_long(output, self.cpu.wifi_radio_ap_wakeup_count.as_ref())
    }
}

fn read_optional_long(input: &mut BatteryStatsParcel) -> Option<LongSamplingCounter> {
    if input.read_i32() == 0 {
        None
    } else {
        let mut counter = LongSamplingCounter::default();
        counter.read_summary(input);
        Some(counter)
    }
}

fn write_optional_long(output: &mut BatteryStatsParcel,
    counter: Option<&LongSamplingCounter>) -> Result<()> {
    if let Some(counter) = counter {
        output.i32(1)?;
        counter.write_summary(output)
    } else {
        output.i32(0)
    }
}

fn write_frequency_state_counter(output: &mut BatteryStatsParcel,
    counter: Option<&ArrayCounter>) -> Result<()> {
    if let Some(counter) = counter {
        output.i32(i32::from(counter.state_count()))?;
        counter.write_to_parcel(output)
    } else {
        output.i32(0)
    }
}

#[allow(dead_code)] // Called by the complete v212 Uid reader/writer.
impl UidBatteryCpuTimes {
    fn read_cluster_speed_times(&mut self, input: &mut BatteryStatsParcel,
        profile: Option<&PowerProfileCpuProjection>) -> Result<()> {
        if input.read_i32() == 0 {
            self.cluster_speed_times_us = None;
            return Ok(());
        }
        let clusters = count(input.read_i32(), "CPU cluster")?;
        if profile.map_or(false, |profile| profile.cpu_cluster_count() != clusters) {
            return Err(Error::Format("Incompatible cpu cluster arrangement".to_owned()));
        }
        let mut values = Vec::new();
        values.try_reserve_exact(clusters).map_err(|error|
            Error::Format(format!("BatteryStats CPU cluster allocation: {error}")))?;
        for cluster in 0..clusters {
            if input.read_i32() == 0 {
                values.push(None);
                continue;
            }
            let speeds = count(input.read_i32(), "CPU speed bin")?;
            if profile.map_or(false, |profile| profile.speed_steps_in_cluster(cluster) != speeds) {
                return Err(Error::Format(format!(
                    "File corrupt: too many speed bins {speeds}")));
            }
            let mut bins = Vec::new();
            bins.try_reserve_exact(speeds).map_err(|error|
                Error::Format(format!("BatteryStats CPU speed allocation: {error}")))?;
            for _ in 0..speeds {
                bins.push(read_optional_long(input));
            }
            values.push(Some(bins));
        }
        self.cluster_speed_times_us = Some(values);
        Ok(())
    }

    fn write_cluster_speed_times(&self, output: &mut BatteryStatsParcel) -> Result<()> {
        let Some(clusters) = &self.cluster_speed_times_us else {
            return output.i32(0);
        };
        output.i32(1)?;
        output.i32(output_count(clusters.len(), "CPU clusters")?)?;
        for speeds in clusters {
            if let Some(speeds) = speeds {
                output.i32(1)?;
                output.i32(output_count(speeds.len(), "CPU speed bins")?)?;
                for counter in speeds {
                    write_optional_long(output, counter.as_ref())?;
                }
            } else {
                output.i32(0)?;
            }
        }
        Ok(())
    }
}
