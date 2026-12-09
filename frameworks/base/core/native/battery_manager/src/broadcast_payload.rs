// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/BatteryManager.java
// Copyright (C) 2008 The Android Open Source Project

//! BatteryManager extras exchanged by BatteryService and the registered-receiver path.
//! AMS transports the unchanged payload bytes. BatteryService owns broadcast state and order.

use std::error::Error;
use std::fmt;

const CHANGED_MARKER: &[u8; 4] = b"NBC2";
const SEQUENCE_MARKER: &[u8; 4] = b"NBSQ";
const LEVEL_EVENTS_MARKER: &[u8; 4] = b"NBLE";

#[derive(Clone, Debug, Eq, PartialEq)]
/// Typed extras emitted with `ACTION_BATTERY_CHANGED`.
pub struct BatteryChangedExtras {
    /// Broadcast sequence number.
    pub sequence: i32,
    /// `BatteryManager.EXTRA_STATUS`.
    pub status: i32,
    /// `BatteryManager.EXTRA_HEALTH`.
    pub health: i32,
    /// `BatteryManager.EXTRA_PRESENT`.
    pub present: bool,
    /// `BatteryManager.EXTRA_LEVEL`.
    pub level: i32,
    /// `BatteryManager.EXTRA_BATTERY_LOW`.
    pub battery_low: bool,
    /// `BatteryManager.EXTRA_SCALE`.
    pub scale: i32,
    /// `BatteryManager.EXTRA_ICON_SMALL`.
    pub icon_small: i32,
    /// `BatteryManager.EXTRA_PLUGGED`.
    pub plugged: i32,
    /// `BatteryManager.EXTRA_VOLTAGE`.
    pub voltage: i32,
    /// `BatteryManager.EXTRA_TEMPERATURE`.
    pub temperature: i32,
    /// `BatteryManager.EXTRA_TECHNOLOGY`.
    pub technology: String,
    /// `BatteryManager.EXTRA_INVALID_CHARGER`.
    pub invalid_charger: i32,
    /// `BatteryManager.EXTRA_MAX_CHARGING_CURRENT`.
    pub max_charging_current: i32,
    /// `BatteryManager.EXTRA_MAX_CHARGING_VOLTAGE`.
    pub max_charging_voltage: i32,
    /// `BatteryManager.EXTRA_CHARGE_COUNTER`.
    pub charge_counter: i32,
    /// `BatteryManager.EXTRA_CYCLE_COUNT`.
    pub cycle_count: i32,
    /// `BatteryManager.EXTRA_CHARGING_STATUS`.
    pub charging_status: i32,
}

impl BatteryChangedExtras {
    /// Encodes the complete BatteryService-owned sticky-broadcast schema.
    pub fn encode(&self) -> Vec<u8> {
        let technology = self.technology.as_bytes();
        let mut out = Vec::with_capacity(80 + technology.len());
        out.extend_from_slice(CHANGED_MARKER);
        put_i32(&mut out, self.sequence);
        put_i32(&mut out, self.status);
        put_i32(&mut out, self.health);
        out.push(u8::from(self.present));
        put_i32(&mut out, self.level);
        out.push(u8::from(self.battery_low));
        put_i32(&mut out, self.scale);
        put_i32(&mut out, self.icon_small);
        put_i32(&mut out, self.plugged);
        put_i32(&mut out, self.voltage);
        put_i32(&mut out, self.temperature);
        put_i32(&mut out, self.invalid_charger);
        put_i32(&mut out, self.max_charging_current);
        put_i32(&mut out, self.max_charging_voltage);
        put_i32(&mut out, self.charge_counter);
        put_i32(&mut out, self.cycle_count);
        put_i32(&mut out, self.charging_status);
        put_u32(&mut out, technology.len() as u32);
        out.extend_from_slice(technology);
        out
    }

    /// Decodes the complete BatteryService-owned sticky-broadcast schema.
    pub fn decode(encoded: &[u8]) -> Result<Self, BatteryChangedPayloadError> {
        let mut input = encoded
            .strip_prefix(CHANGED_MARKER)
            .ok_or(BatteryChangedPayloadError::ForeignFormat)?;
        let result = Self {
            sequence: take_i32(&mut input)?,
            status: take_i32(&mut input)?,
            health: take_i32(&mut input)?,
            present: take_bool(&mut input)?,
            level: take_i32(&mut input)?,
            battery_low: take_bool(&mut input)?,
            scale: take_i32(&mut input)?,
            icon_small: take_i32(&mut input)?,
            plugged: take_i32(&mut input)?,
            voltage: take_i32(&mut input)?,
            temperature: take_i32(&mut input)?,
            invalid_charger: take_i32(&mut input)?,
            max_charging_current: take_i32(&mut input)?,
            max_charging_voltage: take_i32(&mut input)?,
            charge_counter: take_i32(&mut input)?,
            cycle_count: take_i32(&mut input)?,
            charging_status: take_i32(&mut input)?,
            technology: take_string(&mut input)?,
        };
        if !input.is_empty() {
            return Err(BatteryChangedPayloadError::Malformed);
        }
        Ok(result)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Sequence extra for power connected/disconnected and battery low/okay broadcasts.
pub struct BatterySequencePayload {
    /// Broadcast sequence number.
    pub sequence: i32,
}

impl BatterySequencePayload {
    /// Encodes the sequence payload.
    pub fn encode(self) -> Vec<u8> {
        let mut out = SEQUENCE_MARKER.to_vec();
        put_i32(&mut out, self.sequence);
        out
    }

    /// Reads `EXTRA_SEQUENCE` for BatteryService's low/okay and power broadcasts.
    /// A missing extra retains the receiver's previous sequence, as `getIntExtra` does;
    /// a recognized but malformed owner payload is a distinct failure.
    pub fn decode_optional(encoded: &[u8]) -> Result<Option<Self>, BatteryChangedPayloadError> {
        let Some(mut input) = encoded.strip_prefix(SEQUENCE_MARKER) else {
            return Ok(None);
        };
        let sequence = take_i32(&mut input)?;
        if !input.is_empty() {
            return Err(BatteryChangedPayloadError::Malformed);
        }
        Ok(Some(Self { sequence }))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// One entry in the throttled `ACTION_BATTERY_LEVEL_CHANGED` payload.
pub struct BatteryLevelEvent {
    /// Broadcast sequence number.
    pub sequence: i32,
    /// Battery status.
    pub status: i32,
    /// Battery health.
    pub health: i32,
    /// Whether a battery is present.
    pub present: bool,
    /// Battery level.
    pub level: i32,
    /// Whether BatteryService considers the battery low.
    pub battery_low: bool,
    /// Battery level scale.
    pub scale: i32,
    /// Plug type bit field.
    pub plugged: i32,
    /// Battery voltage in millivolts.
    pub voltage: i32,
    /// Battery temperature in tenths of a degree Celsius.
    pub temperature: i32,
    /// Charge counter in microampere-hours.
    pub charge_counter: i32,
    /// Elapsed-realtime event timestamp in nanoseconds.
    pub event_timestamp: i64,
    /// Battery cycle count.
    pub cycle_count: i32,
    /// Battery charging policy status.
    pub charging_status: i32,
}

/// Encodes the bounded list carried by `ACTION_BATTERY_LEVEL_CHANGED`.
pub fn encode_battery_level_events(events: &[BatteryLevelEvent]) -> Vec<u8> {
    let mut out = LEVEL_EVENTS_MARKER.to_vec();
    put_u32(&mut out, events.len() as u32);
    for event in events {
        put_i32(&mut out, event.sequence);
        put_i32(&mut out, event.status);
        put_i32(&mut out, event.health);
        out.push(u8::from(event.present));
        put_i32(&mut out, event.level);
        out.push(u8::from(event.battery_low));
        put_i32(&mut out, event.scale);
        put_i32(&mut out, event.plugged);
        put_i32(&mut out, event.voltage);
        put_i32(&mut out, event.temperature);
        put_i32(&mut out, event.charge_counter);
        out.extend_from_slice(&event.event_timestamp.to_le_bytes());
        put_i32(&mut out, event.cycle_count);
        put_i32(&mut out, event.charging_status);
    }
    out
}

fn put_i32(out: &mut Vec<u8>, value: i32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn put_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn take_i32(input: &mut &[u8]) -> Result<i32, BatteryChangedPayloadError> {
    Ok(i32::from_le_bytes(take(input, 4)?.try_into().unwrap()))
}

fn take_bool(input: &mut &[u8]) -> Result<bool, BatteryChangedPayloadError> {
    match take(input, 1)?[0] {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(BatteryChangedPayloadError::Malformed),
    }
}

fn take_string(input: &mut &[u8]) -> Result<String, BatteryChangedPayloadError> {
    let size = u32::from_le_bytes(take(input, 4)?.try_into().unwrap()) as usize;
    String::from_utf8(take(input, size)?.to_vec())
        .map_err(|_| BatteryChangedPayloadError::Malformed)
}

fn take<'a>(input: &mut &'a [u8], size: usize) -> Result<&'a [u8], BatteryChangedPayloadError> {
    if input.len() < size {
        return Err(BatteryChangedPayloadError::Malformed);
    }
    let (value, rest) = input.split_at(size);
    *input = rest;
    Ok(value)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
/// Failure to decode a BatteryService-owned broadcast payload.
pub enum BatteryChangedPayloadError {
    /// The bytes do not identify a BatteryService payload understood by this build.
    ForeignFormat,
    /// The bytes identify a supported payload but its structure is invalid.
    Malformed,
}

impl fmt::Display for BatteryChangedPayloadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ForeignFormat => formatter.write_str("foreign battery broadcast payload"),
            Self::Malformed => formatter.write_str("malformed battery broadcast payload"),
        }
    }
}

impl Error for BatteryChangedPayloadError {}
