// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsImpl.RadioAccessTechnologyBatteryStats v212 summary value.
//! The three slots remain fields of the one Impl, under its existing monitor.

use crate::native_battery_stats_device_idle::interactive::{OnBatteryTimeBase, StopwatchTimer};
use crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounter;
use native_framework::native_battery_stats_history::{BatteryStatsParcel, Error, Result};

pub(in crate::native_battery_stats_device_idle) const RAT_COUNT: usize = 3; // OTHER, LTE, NR in BatteryStats API 34.
const NR_RAT: usize = 2;
const NR_FREQUENCIES: usize = 5;
const SIGNAL_LEVELS: usize = 5;

#[allow(dead_code)] // Used by the complete v212 Impl reader/writer and live RAT events.
pub(in crate::native_battery_stats_device_idle) struct RadioAccessTechnologyStats {
    active: bool,
    frequency_range: usize,
    signal_strength: usize,
    timers: Vec<[StopwatchTimer; SIGNAL_LEVELS]>,
    tx_duration_ms: Option<Vec<[LongSamplingCounter; SIGNAL_LEVELS]>>,
    rx_duration_ms: Option<Vec<LongSamplingCounter>>,
}

#[allow(dead_code)] // Only the complete v212 caller can publish or persist this state.
impl RadioAccessTechnologyStats {
    /// Reset counts in place. The original RAT keeps its active flag, frequency/signal
    /// selection and optional TX/RX counter arrays during resetAllStatsLocked.
    pub(in crate::native_battery_stats_device_idle) fn reset(&mut self, elapsed_us: i64, base: &OnBatteryTimeBase) {
        for row in &mut self.timers {
            for timer in row { timer.reset(elapsed_us, base); }
        }
        if let Some(rows) = &mut self.tx_duration_ms {
            for row in rows {
                for counter in row { *counter = LongSamplingCounter::default(); }
            }
        }
        if let Some(counters) = &mut self.rx_duration_ms {
            for counter in counters { *counter = LongSamplingCounter::default(); }
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn new(rat: usize) -> Self {
        let frequency_count = if rat == NR_RAT { NR_FREQUENCIES } else { 1 };
        Self {
            active: false,
            frequency_range: 0,
            signal_strength: 0,
            timers: (0..frequency_count)
                .map(|_| std::array::from_fn(|_| StopwatchTimer::default()))
                .collect(),
            tx_duration_ms: None,
            rx_duration_ms: None,
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn read(&mut self, input: &mut BatteryStatsParcel) -> Result<()> {
        let old_frequencies = input.read_i32();
        let old_strengths = input.read_i32();
        for frequency in 0..old_frequencies {
            for strength in 0..old_strengths {
                if let Some(timer) = self.timers.get_mut(frequency as usize)
                    .and_then(|row| row.get_mut(strength as usize)) {
                    timer.read_summary(input);
                } else {
                    // The original consumes an obsolete dimension into a temporary Timer.
                    StopwatchTimer::default().read_summary(input);
                }
            }
        }

        if input.read_i32() == 1 {
            if self.tx_duration_ms.is_none() {
                self.tx_duration_ms = Some((0..self.timers.len())
                    .map(|_| std::array::from_fn(|_| LongSamplingCounter::default()))
                    .collect());
            }
            let tx = self.tx_duration_ms.as_mut().expect("created above");
            for frequency in 0..old_frequencies {
                for strength in 0..old_strengths {
                    if let Some(counter) = tx.get_mut(frequency as usize)
                        .and_then(|row| row.get_mut(strength as usize)) {
                        counter.read_summary(input);
                    } else {
                        // Java first consumes a stale dimension, then its getTxDurationCounter
                        // returns null and dereferences it. Keep the failed-restore boundary.
                        StopwatchTimer::default().read_summary(input);
                        return Err(Error::Format(format!(
                            "BatteryStats RAT TX dimension {frequency}/{strength} is incompatible"
                        )));
                    }
                }
            }
        }

        if input.read_i32() == 1 {
            if self.rx_duration_ms.is_none() {
                self.rx_duration_ms = Some((0..self.timers.len())
                    .map(|_| LongSamplingCounter::default()).collect());
            }
            let rx = self.rx_duration_ms.as_mut().expect("created above");
            for frequency in 0..old_frequencies {
                if let Some(counter) = rx.get_mut(frequency as usize) {
                    counter.read_summary(input);
                } else {
                    StopwatchTimer::default().read_summary(input);
                }
            }
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn write(&self, output: &mut BatteryStatsParcel,
        now_realtime_us: i64, base: &OnBatteryTimeBase) -> Result<()> {
        output.i32(self.timers.len() as i32)?;
        output.i32(SIGNAL_LEVELS as i32)?;
        for row in &self.timers {
            for timer in row {
                timer.write_summary(output, now_realtime_us, base)?;
            }
        }
        if let Some(tx) = &self.tx_duration_ms {
            output.i32(1)?;
            for row in tx {
                for counter in row {
                    counter.write_summary(output)?;
                }
            }
        } else {
            output.i32(0)?;
        }
        if let Some(rx) = &self.rx_duration_ms {
            output.i32(1)?;
            for counter in rx {
                counter.write_summary(output)?;
            }
        } else {
            output.i32(0)?;
        }
        Ok(())
    }
}
