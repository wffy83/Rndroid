/*
 * Copyright (C) 2020 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy at http://www.apache.org/licenses/LICENSE-2.0
 * Unless required by applicable law or agreed to in writing, software distributed under
 * the License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF
 * ANY KIND, either express or implied. See the License for the specific language
 * governing permissions and limitations under the License.
 */

//! ProtoStreamUtils' six required PowerStats output projections. Field numbers and write
//! order are from core/proto/android/server/powerstatsservice.proto and ProtoStreamUtils.java.
//! Encoding/default omission is the shared Framework ProtoOutputStream's responsibility.
//! Log readers use shared ProtoInputStream, including its mutating unknown-field diagnostics.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_power_stats_hal::{
    Channel, EnergyConsumer, EnergyConsumerResult, EnergyMeasurement, PowerEntity,
    StateResidencyResult,
};
use native_framework::native_proto_output::{Error, Output};
use native_framework::native_proto_input::{Error as InputError, Input};
use crate::native_power_stats_hal::{EnergyConsumerAttribution, StateResidency};

fn read_fields(input: &mut Input<'_>, context: &str,
    mut read: impl FnMut(&mut Input<'_>, i32) -> Result<bool, InputError>) -> Result<(), InputError> {
    loop {
        let result: Result<bool, InputError> = (|| {
            let field = input.next_field()?;
            if field == -1 { return Ok(false); }
            if !read(input, field)? {
                let message = format!("Unhandled field in {context}: {}", input.current_field_to_string()?);
                let _ = native_framework::native_log_println::println_buffer(3, 6,
                    &(*b"ProtoStreamUtils").map(u16::from), &message.to_utf16_vec());
            }
            Ok(true)
        })();
        match result {
            Ok(false) => return Ok(()),
            Ok(true) => {},
            Err(error) if error.is_wire_mismatch() => {
                let message = format!("Wire Type mismatch in {context}: {}", input.current_field_to_string()?);
                let _ = native_framework::native_log_println::println_buffer(3, 6,
                    &(*b"ProtoStreamUtils").map(u16::from), &message.to_utf16_vec());
            }
            Err(error) => return Err(error),
        }
    }
}
fn read_records<T>(data: &[u8], context: &str,
    mut read: impl FnMut(&mut Input<'_>) -> Result<T, InputError>) -> Result<Vec<T>, InputError> {
    let mut input = Input::from_stream_bytes(data)?;
    let mut records = Vec::new();
    read_fields(&mut input, context, |input, field| {
        if field != 2 { return Ok(false); }
        let token = input.start(field)?;
        let value = read(input)?;
        records.try_reserve(1)?;
        records.push(value);
        input.end(token)?;
        Ok(true)
    })?;
    Ok(records)
}
pub fn unpack_energy_measurements(data: &[u8]) -> Result<Vec<EnergyMeasurement>, InputError> {
    read_records(data, "proto", |input| {
        let mut value = EnergyMeasurement::default();
        read_fields(input, "EnergyMeasurementProto", |input, field| {
            match field {
                1 => value.id = input.read_int(field)?,
                2 => value.timestampMs = input.read_long(field)?,
                3 => value.energyUWs = input.read_long(field)?,
                4 => value.durationMs = input.read_long(field)?,
                _ => return Ok(false),
            }
            Ok(true)
        })?;
        Ok(value)
    })
}
pub fn unpack_energy_results(data: &[u8]) -> Result<Vec<EnergyConsumerResult>, InputError> {
    read_records(data, "proto", |input| {
        let mut value = EnergyConsumerResult::default();
        read_fields(input, "EnergyConsumerResultProto", |input, field| {
            match field {
                1 => value.id = input.read_int(field)?,
                2 => value.timestampMs = input.read_long(field)?,
                3 => value.energyUWs = input.read_long(field)?,
                4 => {
                    let token = input.start(field)?;
                    let mut attribution = EnergyConsumerAttribution::default();
                    read_fields(input, "EnergyConsumerAttributionProto", |input, field| {
                        match field {
                            1 => attribution.uid = input.read_int(field)?,
                            2 => attribution.energyUWs = input.read_long(field)?,
                            _ => return Ok(false),
                        }
                        Ok(true)
                    })?;
                    value.attribution.try_reserve(1)?;
                    value.attribution.push(attribution);
                    input.end(token)?;
                }
                _ => return Ok(false),
            }
            Ok(true)
        })?;
        Ok(value)
    })
}
pub fn unpack_state_residency(data: &[u8]) -> Result<Vec<StateResidencyResult>, InputError> {
    read_records(data, "PowerStatsServiceResidencyProto", |input| {
        let mut value = StateResidencyResult::default();
        read_fields(input, "StateResidencyResultProto", |input, field| {
            match field {
                1 => value.id = input.read_int(field)?,
                2 => {
                    let token = input.start(field)?;
                    let mut state = StateResidency::default();
                    read_fields(input, "StateResidencyProto", |input, field| {
                        match field {
                            1 => state.id = input.read_int(field)?,
                            2 => state.totalTimeInStateMs = input.read_long(field)?,
                            3 => state.totalStateEntryCount = input.read_long(field)?,
                            4 => state.lastEntryTimestampMs = input.read_long(field)?,
                            _ => return Ok(false),
                        }
                        Ok(true)
                    })?;
                    value.stateResidencyData.try_reserve(1)?;
                    value.stateResidencyData.push(state);
                    input.end(token)?;
                }
                _ => return Ok(false),
            }
            Ok(true)
        })?;
        Ok(value)
    })
}

pub fn power_entities(values: Option<&[PowerEntity]>) -> Result<Vec<u8>, Error> {
    let mut out = Output::new()?;
    pack_power_entities(values, &mut out)?;
    out.bytes()
}
pub fn pack_power_entities(values: Option<&[PowerEntity]>, out: &mut Output) -> Result<(), Error> {
    for value in values.unwrap_or_default() {
        out.repeated(1, |out| {
            out.int32(1, value.id)?;
            out.string(2, &value.name)?;
            // The original explicitly accepts null states (including the HIDL projection).
            for state in value.states.as_deref().unwrap_or_default() {
                out.repeated(3, |out| {
                    out.int32(1, state.id)?;
                    out.string(2, &state.name)
                })?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

pub fn channels(values: Option<&[Channel]>) -> Result<Vec<u8>, Error> {
    let mut out = Output::new()?;
    pack_channels(values, &mut out)?;
    out.bytes()
}
pub fn pack_channels(values: Option<&[Channel]>, out: &mut Output) -> Result<(), Error> {
    for value in values.unwrap_or_default() {
        out.repeated(1, |out| {
            out.int32(1, value.id)?;
            out.string(2, &value.name)?;
            out.string(3, &value.subsystem)
        })?;
    }
    Ok(())
}

pub fn energy_consumers(values: Option<&[EnergyConsumer]>) -> Result<Vec<u8>, Error> {
    let mut out = Output::new()?;
    pack_energy_consumers(values, &mut out)?;
    out.bytes()
}
pub fn pack_energy_consumers(
    values: Option<&[EnergyConsumer]>,
    out: &mut Output,
) -> Result<(), Error> {
    for value in values.unwrap_or_default() {
        out.repeated(1, |out| {
            out.int32(1, value.id)?;
            out.int32(2, value.ordinal)?;
            out.int32(3, i32::from(value.r#type.0))?;
            out.string(4, &value.name)
        })?;
    }
    Ok(())
}

pub fn state_residency(values: Option<&[StateResidencyResult]>) -> Result<Vec<u8>, Error> {
    let mut out = Output::new()?;
    pack_state_residency(values, &mut out)?;
    out.bytes()
}
pub fn pack_state_residency(
    values: Option<&[StateResidencyResult]>,
    out: &mut Output,
) -> Result<(), Error> {
    for value in values.unwrap_or_default() {
        out.repeated(2, |out| {
            out.int32(1, value.id)?;
            for state in &value.stateResidencyData {
                out.repeated(2, |out| {
                    out.int32(1, state.id)?;
                    out.int64(2, state.totalTimeInStateMs)?;
                    out.int64(3, state.totalStateEntryCount)?;
                    out.int64(4, state.lastEntryTimestampMs)
                })?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

pub fn energy_measurements(values: Option<&[EnergyMeasurement]>) -> Result<Vec<u8>, Error> {
    let mut out = Output::new()?;
    pack_energy_measurements(values, &mut out)?;
    out.bytes()
}
pub fn pack_energy_measurements(
    values: Option<&[EnergyMeasurement]>,
    out: &mut Output,
) -> Result<(), Error> {
    for value in values.unwrap_or_default() {
        out.repeated(2, |out| {
            out.int32(1, value.id)?;
            out.int64(2, value.timestampMs)?;
            // Java writes duration (field 4) BEFORE energy (field 3). Preserve bytes, not only
            // protobuf value equivalence: PowerStats compares metadata/cache byte arrays.
            out.int64(4, value.durationMs)?;
            out.int64(3, value.energyUWs)
        })?;
    }
    Ok(())
}

pub fn energy_results(
    values: Option<&[EnergyConsumerResult]>,
    include_attribution: bool,
) -> Result<Vec<u8>, Error> {
    let mut out = Output::new()?;
    pack_energy_results(values, &mut out, include_attribution)?;
    out.bytes()
}
pub fn pack_energy_results(
    values: Option<&[EnergyConsumerResult]>,
    out: &mut Output,
    include_attribution: bool,
) -> Result<(), Error> {
    for value in values.unwrap_or_default() {
        out.repeated(2, |out| {
            out.int32(1, value.id)?;
            out.int64(2, value.timestampMs)?;
            out.int64(3, value.energyUWs)?;
            if include_attribution {
                for attribution in &value.attribution {
                    out.repeated(4, |out| {
                        out.int32(1, attribution.uid)?;
                        out.int64(2, attribution.energyUWs)
                    })?;
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}

// Preserve Java long overflow and original in-place updates. The fixed logger startWallTime
// is supplied by its construction owner; no callback/current-clock recomputation is inserted.
pub fn adjust_residency_time(values: Option<&mut [StateResidencyResult]>, start_wall_time: i64) {
    for value in values.unwrap_or_default() {
        for state in &mut value.stateResidencyData {
            state.lastEntryTimestampMs = state.lastEntryTimestampMs.wrapping_add(start_wall_time);
        }
    }
}
pub fn adjust_measurement_time(values: Option<&mut [EnergyMeasurement]>, start_wall_time: i64) {
    for value in values.unwrap_or_default() {
        value.timestampMs = value.timestampMs.wrapping_add(start_wall_time);
    }
}
pub fn adjust_energy_time(values: Option<&mut [EnergyConsumerResult]>, start_wall_time: i64) {
    for value in values.unwrap_or_default() {
        value.timestampMs = value.timestampMs.wrapping_add(start_wall_time);
    }
}
