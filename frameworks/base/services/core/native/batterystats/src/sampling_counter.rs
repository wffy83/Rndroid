// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsImpl.LongSamplingCounter's on-battery long count and summary slot.
//! The original TimeBase observer callbacks are empty; the owning Impl supplies the
//! TimeBase.isRunning result at each addCountLocked call under its existing monitor.

use native_framework::native_battery_stats_history::{BatteryStatsParcel, Error, Result};

#[derive(Default)]
pub(in crate::native_battery_stats_device_idle) struct LongSamplingCounter {
    count: i64,
}

/// BatteryStatsImpl.LongSamplingCounterArray's nullable array of long counts.
/// The outer Option at each call site is the counter object; `counts == None` is its distinct
/// original `mCounts == null` state, encoded by Parcel.writeLongArray(null).
#[derive(Default)]
#[allow(dead_code)] // The full v212 Uid/global reader and writer own these array slots.
pub(in crate::native_battery_stats_device_idle) struct LongSamplingCounterArray {
    counts: Option<Vec<i64>>,
}

#[allow(dead_code)]
impl LongSamplingCounterArray {
    pub(in crate::native_battery_stats_device_idle) fn read_nullable(input: &mut BatteryStatsParcel) -> Result<Option<Self>> {
        if input.read_i32() == 0 {
            return Ok(None);
        }
        Ok(Some(Self::read_body(input)?))
    }

    pub(in crate::native_battery_stats_device_idle) fn read_body(input: &mut BatteryStatsParcel) -> Result<Self> {
        let length = input.read_i32();
        if length < 0 {
            return Ok(Self { counts: None });
        }
        let length = length as usize;
        if length > input.size().saturating_sub(input.position()) / 8 {
            return Err(Error::Format(
                "BatteryStats long array exceeds Parcel data".to_owned()));
        }
        let mut counts = Vec::new();
        counts.try_reserve_exact(length).map_err(|error|
            Error::Format(format!("BatteryStats long array allocation: {error}")))?;
        for _ in 0..length {
            counts.push(input.read_i64());
        }
        Ok(Self { counts: Some(counts) })
    }

    pub(in crate::native_battery_stats_device_idle) fn write_nullable(output: &mut BatteryStatsParcel,
        counter: Option<&Self>) -> Result<()> {
        if let Some(counter) = counter {
            output.i32(1)?;
            counter.write_body(output)?;
        } else {
            output.i32(0)?;
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn write_body(&self, output: &mut BatteryStatsParcel) -> Result<()> {
        if let Some(counts) = &self.counts {
            let count = i32::try_from(counts.len()).map_err(|_| Error::Format(
                "BatteryStats long array exceeds Parcel count".to_owned()))?;
            output.i32(count)?;
            for value in counts { output.i64(*value)?; }
        } else {
            output.i32(-1)?;
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn len(&self) -> usize {
        self.counts.as_ref().map_or(0, Vec::len)
    }

    pub(in crate::native_battery_stats_device_idle) fn reset_counts(&mut self) {
        if let Some(counts) = &mut self.counts {
            counts.fill(0);
        }
    }

    pub(in crate::native_battery_stats_device_idle) fn add_counts(&mut self, deltas: &[u64]) -> std::result::Result<(), String> {
        if let Some(counts) = &mut self.counts {
            if deltas.len() > counts.len() {
                return Err("BatteryStats LongSamplingCounterArray dimension increased".to_owned());
            }
            for (count, delta) in counts.iter_mut().zip(deltas) {
                *count = count.wrapping_add(*delta as i64);
            }
        } else {
            self.counts = Some(deltas.iter().map(|value| *value as i64).collect());
        }
        Ok(())
    }
}

impl LongSamplingCounter {
    #[allow(dead_code)] // Paired with the complete BatteryStatsImpl battery update path.
    pub(in crate::native_battery_stats_device_idle) fn add_count(&mut self, value: i64, time_base_running: bool) {
        if time_base_running {
            self.count = self.count.wrapping_add(value);
        }
    }

    #[allow(dead_code)] // Paired with the full v212 summary reader.
    pub(in crate::native_battery_stats_device_idle) fn read_summary(&mut self, input: &mut BatteryStatsParcel) {
        self.count = input.read_i64();
    }

    #[allow(dead_code)] // Paired with the full v212 summary writer.
    pub(in crate::native_battery_stats_device_idle) fn write_summary(
        &self,
        output: &mut BatteryStatsParcel,
    ) -> native_framework::native_battery_stats_history::Result<()> {
        output.i64(self.count)
    }
}
