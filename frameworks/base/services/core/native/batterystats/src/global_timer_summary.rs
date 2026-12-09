// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsImpl's fixed global timer and network-counter v212 summary slots.
//! These fields live under the one Impl monitor; the full stream caller retains order,
//! AtomicFile authority, and the partial-state-on-error behavior.

use crate::native_battery_stats_device_idle::interactive::{OnBatteryTimeBase, StopwatchTimer};
use crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounter;
use native_framework::native_battery_stats_history::{BatteryStatsParcel, Result};

// Android 14 CellSignalStrength.getNumSignalStrengthLevels(), BatteryStats' data
// connection and network-activity constants (the latter includes background Wi-Fi).
const SIGNAL_LEVELS: usize = 5;
const DATA_CONNECTION_TYPES: usize = 23;
const NETWORK_ACTIVITY_TYPES: usize = 10;

#[derive(Default)]
#[allow(dead_code)] // Consumed by the complete BatteryStatsImpl v212 summary stream.
pub(in crate::native_battery_stats_device_idle) struct FixedGlobalTimerSummary {
    pub(in crate::native_battery_stats_device_idle) phone_on: bool,
    power_save_mode_enabled: StopwatchTimer,
    longest_light_idle_ms: i64,
    longest_full_idle_ms: i64,
    device_idle_mode_light: StopwatchTimer,
    device_idle_mode_full: StopwatchTimer,
    device_light_idling: StopwatchTimer,
    device_idling: StopwatchTimer,
    phone_on_timer: StopwatchTimer,
    phone_signal_strength: [StopwatchTimer; SIGNAL_LEVELS],
    phone_signal_scanning: StopwatchTimer,
    phone_data_connection: [StopwatchTimer; DATA_CONNECTION_TYPES],
    network_bytes: [LongSamplingCounter; NETWORK_ACTIVITY_TYPES],
    network_packets: [LongSamplingCounter; NETWORK_ACTIVITY_TYPES],
}

#[allow(dead_code)] // Paired with the complete v212 reader and writer, not a partial file.
impl FixedGlobalTimerSummary {
    pub(in crate::native_battery_stats_device_idle) fn note_power_save_mode(&mut self, enabled: bool, elapsed_ms: i64,
        base: &OnBatteryTimeBase) {
        if enabled {
            self.power_save_mode_enabled.start(elapsed_ms, base);
        } else {
            self.power_save_mode_enabled.stop(elapsed_ms, base);
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn power_save_time_stopped(&mut self, battery_realtime_us: i64) {
        self.power_save_mode_enabled.on_time_stopped(battery_realtime_us);
    }

    /// resetAllStatsLocked resets the timers and network counters, but not mPhoneOn.
    pub(in crate::native_battery_stats_device_idle) fn reset(&mut self, elapsed_us: i64, base: &OnBatteryTimeBase) {
        self.power_save_mode_enabled.reset(elapsed_us, base);
        self.longest_light_idle_ms = 0;
        self.longest_full_idle_ms = 0;
        for timer in [&mut self.device_idle_mode_light, &mut self.device_idle_mode_full,
            &mut self.device_light_idling, &mut self.device_idling,
            &mut self.phone_on_timer, &mut self.phone_signal_scanning] {
            timer.reset(elapsed_us, base);
        }
        for timer in self.phone_signal_strength.iter_mut()
            .chain(self.phone_data_connection.iter_mut()) {
            timer.reset(elapsed_us, base);
        }
        for counter in self.network_bytes.iter_mut().chain(self.network_packets.iter_mut()) {
            *counter = LongSamplingCounter::default();
        }
    }

    /// Starts immediately after the interactive timer in readSummaryFromParcel.
    pub(in crate::native_battery_stats_device_idle) fn read(&mut self, input: &mut BatteryStatsParcel) {
        self.phone_on = false;
        self.power_save_mode_enabled.read_summary(input);
        self.longest_light_idle_ms = input.read_i64();
        self.longest_full_idle_ms = input.read_i64();
        self.device_idle_mode_light.read_summary(input);
        self.device_idle_mode_full.read_summary(input);
        self.device_light_idling.read_summary(input);
        self.device_idling.read_summary(input);
        self.phone_on_timer.read_summary(input);
        for timer in &mut self.phone_signal_strength {
            timer.read_summary(input);
        }
        self.phone_signal_scanning.read_summary(input);
        for timer in &mut self.phone_data_connection {
            timer.read_summary(input);
        }
        for (bytes, packets) in self.network_bytes.iter_mut().zip(&mut self.network_packets) {
            bytes.read_summary(input);
            packets.read_summary(input);
        }
    }

    /// Emits the matching slots before the optional per-RAT array in writeSummaryToParcel.
    pub(in crate::native_battery_stats_device_idle) fn write(&self, output: &mut BatteryStatsParcel, now_realtime_us: i64,
        base: &OnBatteryTimeBase) -> Result<()> {
        self.power_save_mode_enabled.write_summary(output, now_realtime_us, base)?;
        output.i64(self.longest_light_idle_ms)?;
        output.i64(self.longest_full_idle_ms)?;
        self.device_idle_mode_light.write_summary(output, now_realtime_us, base)?;
        self.device_idle_mode_full.write_summary(output, now_realtime_us, base)?;
        self.device_light_idling.write_summary(output, now_realtime_us, base)?;
        self.device_idling.write_summary(output, now_realtime_us, base)?;
        self.phone_on_timer.write_summary(output, now_realtime_us, base)?;
        for timer in &self.phone_signal_strength {
            timer.write_summary(output, now_realtime_us, base)?;
        }
        self.phone_signal_scanning.write_summary(output, now_realtime_us, base)?;
        for timer in &self.phone_data_connection {
            timer.write_summary(output, now_realtime_us, base)?;
        }
        for (bytes, packets) in self.network_bytes.iter().zip(&self.network_packets) {
            bytes.write_summary(output)?;
            packets.write_summary(output)?;
        }
        Ok(())
    }
}
