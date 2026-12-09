// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The BatteryStatsImpl summary uses the same libbinder Parcel as BatteryStatsHistory.
//! This adapter lets the original EnergyConsumerStats value own its own Parcel layout.

use native_framework::native_battery_stats_history::BatteryStatsParcel;
use native_framework::native_battery_stats_level_step::{LevelStepParcel, LevelStepTracker};
use native_framework::native_energy_consumer_stats::EnergySummaryParcel;

/// Borrow of the single original Parcel, not a second buffer or serialization authority.
pub(in crate::native_battery_stats_device_idle) struct SummaryParcel<'a>(pub(in crate::native_battery_stats_device_idle) &'a mut BatteryStatsParcel);

impl EnergySummaryParcel for SummaryParcel<'_> {
    fn position(&self) -> usize {
        self.0.position()
    }
    fn seek(&mut self, position: usize) {
        self.0.seek(position);
    }
    fn remaining_bytes(&self) -> usize {
        self.0.size().saturating_sub(self.0.position())
    }
    fn write_i32(&mut self, value: i32) -> Result<(), String> {
        self.0.i32(value).map_err(|error| error.to_string())
    }
    fn write_i64(&mut self, value: i64) -> Result<(), String> {
        self.0.i64(value).map_err(|error| error.to_string())
    }
    fn write_string16(&mut self, value: Option<&[u16]>) -> Result<(), String> {
        self.0.string16(value).map_err(|error| error.to_string())
    }
    fn read_i32(&mut self) -> i32 {
        self.0.read_i32()
    }
    fn read_i64(&mut self) -> i64 {
        self.0.read_i64()
    }
    fn read_string16(&mut self) -> Result<Option<Vec<u16>>, String> {
        self.0.read_string16().map_err(|error| error.to_string())
    }
}

impl LevelStepParcel for SummaryParcel<'_> {
    fn read_i32(&mut self) -> i32 {
        self.0.read_i32()
    }
    fn read_i64(&mut self) -> i64 {
        self.0.read_i64()
    }
    fn write_i32(&mut self, value: i32) -> Result<(), String> {
        self.0.i32(value).map_err(|error| error.to_string())
    }
    fn write_i64(&mut self, value: i64) -> Result<(), String> {
        self.0.i64(value).map_err(|error| error.to_string())
    }
}

/// The four trackers occupy this exact slot after the discharge scalar fields in v212.
pub(in crate::native_battery_stats_device_idle) fn read_level_step_trackers(
    input: &mut SummaryParcel<'_>,
    discharge: &mut LevelStepTracker,
    charge: &mut LevelStepTracker,
    daily_discharge: &mut LevelStepTracker,
    daily_charge: &mut LevelStepTracker,
) -> Result<(), native_framework::native_battery_stats_level_step::LevelStepError> {
    discharge.read_from_parcel(input)?;
    charge.read_from_parcel(input)?;
    daily_discharge.read_from_parcel(input)?;
    daily_charge.read_from_parcel(input)
}

/// The same four trackers occupy the same slot and order in the v212 writer.
pub(in crate::native_battery_stats_device_idle) fn write_level_step_trackers(
    output: &mut SummaryParcel<'_>,
    discharge: &LevelStepTracker,
    charge: &LevelStepTracker,
    daily_discharge: &LevelStepTracker,
    daily_charge: &LevelStepTracker,
) -> Result<(), native_framework::native_battery_stats_level_step::LevelStepError> {
    discharge.write_to_parcel(output)?;
    charge.write_to_parcel(output)?;
    daily_discharge.write_to_parcel(output)?;
    daily_charge.write_to_parcel(output)
}
