// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BatteryStatsImpl.ControllerActivityCounterImpl v212 summary value.
//! Its multi-state counters use the one shared libbattery-backed Framework value owner.

use crate::native_battery_stats_device_idle::sampling_counter::LongSamplingCounter;
use native_framework::native_battery_stats_history::{BatteryStatsParcel, Clock, Error, Result};
use native_framework::native_long_multi_state_counter::LongMultiStateCounter;

const PROCESS_STATES: usize = 5;

#[allow(dead_code)] // Complete v212 summary caller and controller activity events own it.
/// idle_ms / member / original idle scalar / replacement or controller retirement.
/// rx_ms / member / original RX scalar / replacement or controller retirement.
/// tx_ms / member / original ordered TX scalars / replacement or controller retirement.
pub(in crate::native_battery_stats_device_idle) struct ControllerActivityCounterSummary {
    tx_states: usize,
    process_state: u16,
    idle_ms: Option<LongMultiStateCounter>,
    scan_ms: LongSamplingCounter,
    sleep_ms: LongSamplingCounter,
    rx_ms: Option<LongMultiStateCounter>,
    tx_ms: Option<Vec<LongMultiStateCounter>>,
    power_drain_ma_ms: LongSamplingCounter,
    monitored_rail_charge_ma_ms: LongSamplingCounter,
}

#[allow(dead_code)] // Only the complete Impl summary may persist this state.
impl ControllerActivityCounterSummary {
    /// ControllerActivityCounterImpl.reset preserves the existing optional counters and TX
    /// array shape while clearing their counts and retaining their native state identity.
    pub(in crate::native_battery_stats_device_idle) fn reset(&mut self) {
        if let Some(counter) = &self.idle_ms { counter.reset(); }
        self.scan_ms = LongSamplingCounter::default();
        self.sleep_ms = LongSamplingCounter::default();
        if let Some(counter) = &self.rx_ms { counter.reset(); }
        if let Some(counters) = &self.tx_ms {
            for counter in counters { counter.reset(); }
        }
        self.power_drain_ma_ms = LongSamplingCounter::default();
        self.monitored_rail_charge_ma_ms = LongSamplingCounter::default();
    }

    pub(in crate::native_battery_stats_device_idle) fn new(tx_states: usize) -> Self {
        Self {
            tx_states,
            process_state: 0,
            idle_ms: None,
            scan_ms: LongSamplingCounter::default(),
            sleep_ms: LongSamplingCounter::default(),
            rx_ms: None,
            tx_ms: None,
            power_drain_ma_ms: LongSamplingCounter::default(),
            monitored_rail_charge_ma_ms: LongSamplingCounter::default(),
        }
    }

    /// ControllerActivityCounterImpl.setState commits its field before the nullable
    /// idle, RX and ordered TX counter updates. It never creates a missing counter.
    pub(in crate::native_battery_stats_device_idle) fn set_state(&mut self, state: u16, elapsed_ms: i64)
        -> std::result::Result<(), String> {
        self.process_state = state;
        if let Some(counter) = &self.idle_ms { counter.set_state(i32::from(state), elapsed_ms).map_err(|error| error.to_string())?; }
        if let Some(counter) = &self.rx_ms { counter.set_state(i32::from(state), elapsed_ms).map_err(|error| error.to_string())?; }
        if let Some(counters) = &self.tx_ms {
            for counter in counters { counter.set_state(i32::from(state), elapsed_ms).map_err(|error| error.to_string())?; }
        }
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn read(&mut self, input: &mut BatteryStatsParcel,
        base_running: bool, clock: &dyn Clock) -> Result<()> {
        self.idle_ms = read_optional_counter(input, base_running, clock)?;
        self.scan_ms.read_summary(input);
        self.sleep_ms.read_summary(input);
        self.rx_ms = read_optional_counter(input, base_running, clock)?;
        self.tx_ms = if input.read_i32() != 0 {
            let count = input.read_i32();
            let count = usize::try_from(count).map_err(|_| Error::Format(
                "BatteryStats negative controller TX state count".to_owned()))?;
            let mut valid = count == self.tx_states;
            let mut counters = Vec::new();
            counters.try_reserve_exact(count).map_err(|error|
                Error::Format(format!("BatteryStats controller TX allocation: {error}")))?;
            for _ in 0..count {
                if let Some(counter) = read_counter(input, base_running, clock)? {
                    counters.push(counter);
                } else {
                    valid = false;
                }
            }
            valid.then_some(counters)
        } else {
            None
        };
        self.power_drain_ma_ms.read_summary(input);
        self.monitored_rail_charge_ma_ms.read_summary(input);
        Ok(())
    }

    pub(in crate::native_battery_stats_device_idle) fn write(&self, output: &mut BatteryStatsParcel) -> Result<()> {
        write_optional_counter(output, self.idle_ms.as_ref())?;
        self.scan_ms.write_summary(output)?;
        self.sleep_ms.write_summary(output)?;
        write_optional_counter(output, self.rx_ms.as_ref())?;
        if let Some(counters) = &self.tx_ms {
            output.i32(1)?;
            output.i32(counters.len() as i32)?;
            for counter in counters {
                write_counter(output, counter)?;
            }
        } else {
            output.i32(0)?;
        }
        self.power_drain_ma_ms.write_summary(output)?;
        self.monitored_rail_charge_ma_ms.write_summary(output)
    }
}

fn read_optional_counter(input: &mut BatteryStatsParcel, base_running: bool,
    clock: &dyn Clock) -> Result<Option<LongMultiStateCounter>> {
    if input.read_i32() == 0 {
        Ok(None)
    } else {
        read_counter(input, base_running, clock)
    }
}

fn read_counter(input: &mut BatteryStatsParcel, base_running: bool,
    clock: &dyn Clock) -> Result<Option<LongMultiStateCounter>> {
    let states = input.read_i32();
    let states = usize::try_from(states).map_err(|_| Error::Format(
        "BatteryStats negative controller process-state count".to_owned()))?;
    if states > input.size().saturating_sub(input.position()) / 8 {
        return Err(Error::Format(
            "BatteryStats controller process-state counts exceed Parcel data".to_owned()));
    }
    let mut values = Vec::new();
    values.try_reserve_exact(states).map_err(|error|
        Error::Format(format!("BatteryStats controller state allocation: {error}")))?;
    for _ in 0..states {
        values.push(input.read_i64());
    }
    if states != PROCESS_STATES {
        return Ok(None);
    }
    let counter = LongMultiStateCounter::from_counts(&values).map_err(|error| Error::Format(error.to_string()))?;
    counter.set_enabled(base_running, clock.elapsed_realtime_millis());
    Ok(Some(counter))
}

fn write_optional_counter(output: &mut BatteryStatsParcel,
    counter: Option<&LongMultiStateCounter>) -> Result<()> {
    if let Some(counter) = counter {
        output.i32(1)?;
        write_counter(output, counter)
    } else {
        output.i32(0)
    }
}

fn write_counter(output: &mut BatteryStatsParcel, counter: &LongMultiStateCounter) -> Result<()> {
    let values = counter.counts().map_err(|error| Error::Format(error.to_string()))?;
    output.i32(values.len() as i32)?;
    for value in values {
        output.i64(value)?;
    }
    Ok(())
}
