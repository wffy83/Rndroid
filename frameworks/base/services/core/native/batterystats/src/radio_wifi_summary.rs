// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Fixed BatteryStatsImpl v212 mobile-radio and Wi-Fi summary slots.
//! Controller activity remains the same Impl's separate value, at its original slot.

use crate::native_battery_stats_device_idle::interactive::{OnBatteryTimeBase, StopwatchTimer};
use crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounter;
use native_framework::native_battery_stats_history::{BatteryStatsParcel, Result};

const WIFI_STATES: usize = 8;
const WIFI_SUPPLICANT_STATES: usize = 13;
const WIFI_SIGNAL_STRENGTH_BINS: usize = 5;
const GNSS_SIGNAL_QUALITY_LEVELS: usize = 2;

#[derive(Default)]
#[allow(dead_code)] // Read and written only as part of the full Impl v212 summary.
pub(in crate::native_battery_stats_device_idle) struct RadioWifiSummary {
    mobile_radio_active: StopwatchTimer,
    mobile_radio_active_per_app: StopwatchTimer,
    mobile_radio_active_adjusted_time: LongSamplingCounter,
    mobile_radio_active_unknown_time: LongSamplingCounter,
    mobile_radio_active_unknown_count: LongSamplingCounter,
    wifi_multicast_wakelock: StopwatchTimer,
    wifi_on: StopwatchTimer,
    global_wifi_running: StopwatchTimer,
    wifi_state: [StopwatchTimer; WIFI_STATES],
    wifi_supplicant_state: [StopwatchTimer; WIFI_SUPPLICANT_STATES],
    wifi_signal_strength: [StopwatchTimer; WIFI_SIGNAL_STRENGTH_BINS],
    wifi_active: StopwatchTimer,
    gps_signal_quality: [StopwatchTimer; GNSS_SIGNAL_QUALITY_LEVELS],
}

#[allow(dead_code)] // The caller interleaves the same Impl's Wi-Fi activity counter.
impl RadioWifiSummary {
    /// resetAllStatsLocked clears each retained timer/counter without replacing its owner.
    pub(in crate::native_battery_stats_device_idle) fn reset(&mut self, elapsed_us: i64, base: &OnBatteryTimeBase) {
        for timer in [&mut self.mobile_radio_active, &mut self.mobile_radio_active_per_app,
            &mut self.wifi_multicast_wakelock, &mut self.wifi_on,
            &mut self.global_wifi_running, &mut self.wifi_active] {
            timer.reset(elapsed_us, base);
        }
        for timer in self.wifi_state.iter_mut()
            .chain(self.wifi_supplicant_state.iter_mut())
            .chain(self.wifi_signal_strength.iter_mut())
            .chain(self.gps_signal_quality.iter_mut()) {
            timer.reset(elapsed_us, base);
        }
        self.mobile_radio_active_adjusted_time = LongSamplingCounter::default();
        self.mobile_radio_active_unknown_time = LongSamplingCounter::default();
        self.mobile_radio_active_unknown_count = LongSamplingCounter::default();
    }

    pub(in crate::native_battery_stats_device_idle) fn read_before_wifi_activity(&mut self, input: &mut BatteryStatsParcel) {
        self.mobile_radio_active.read_summary(input);
        self.mobile_radio_active_per_app.read_summary(input);
        self.mobile_radio_active_adjusted_time.read_summary(input);
        self.mobile_radio_active_unknown_time.read_summary(input);
        self.mobile_radio_active_unknown_count.read_summary(input);
        self.wifi_multicast_wakelock.read_summary(input);
        self.wifi_on.read_summary(input);
        self.global_wifi_running.read_summary(input);
        for timer in &mut self.wifi_state {
            timer.read_summary(input);
        }
        for timer in &mut self.wifi_supplicant_state {
            timer.read_summary(input);
        }
        for timer in &mut self.wifi_signal_strength {
            timer.read_summary(input);
        }
        self.wifi_active.read_summary(input);
    }

    pub(in crate::native_battery_stats_device_idle) fn write_before_wifi_activity(&self, output: &mut BatteryStatsParcel,
        now_realtime_us: i64, base: &OnBatteryTimeBase) -> Result<()> {
        self.mobile_radio_active.write_summary(output, now_realtime_us, base)?;
        self.mobile_radio_active_per_app.write_summary(output, now_realtime_us, base)?;
        self.mobile_radio_active_adjusted_time.write_summary(output)?;
        self.mobile_radio_active_unknown_time.write_summary(output)?;
        self.mobile_radio_active_unknown_count.write_summary(output)?;
        self.wifi_multicast_wakelock.write_summary(output, now_realtime_us, base)?;
        self.wifi_on.write_summary(output, now_realtime_us, base)?;
        self.global_wifi_running.write_summary(output, now_realtime_us, base)?;
        for timer in &self.wifi_state {
            timer.write_summary(output, now_realtime_us, base)?;
        }
        for timer in &self.wifi_supplicant_state {
            timer.write_summary(output, now_realtime_us, base)?;
        }
        for timer in &self.wifi_signal_strength {
            timer.write_summary(output, now_realtime_us, base)?;
        }
        self.wifi_active.write_summary(output, now_realtime_us, base)
    }

    pub(in crate::native_battery_stats_device_idle) fn read_gps_quality(&mut self, input: &mut BatteryStatsParcel) {
        for timer in &mut self.gps_signal_quality {
            timer.read_summary(input);
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn write_gps_quality(&self, output: &mut BatteryStatsParcel,
        now_realtime_us: i64, base: &OnBatteryTimeBase) -> Result<()> {
        for timer in &self.gps_signal_quality {
            timer.write_summary(output, now_realtime_us, base)?;
        }
        Ok(())
    }
}
