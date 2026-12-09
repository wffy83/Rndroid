// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original StatsPullAtomCallbackImpl metadata and two consumed pull bodies.
//! Context lookup, default metadata and both original DIRECT_EXECUTOR registrations.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::power_stats_service::{lock, Channel, PowerStatsInternal, Query, Result};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::GetError;
use native_framework::native_stats_event_types::{Builder, StatsEvent};
use std::{collections::HashMap, sync::{Arc, Mutex}};

// FrameworkStatsLog/atoms.proto: both signatures are string,string,long,long with no annotations.
pub const SUBSYSTEM_SLEEP_STATE: i32 = 10005;
pub const ON_DEVICE_POWER_MEASUREMENT: i32 = 10038;
pub const PULL_SUCCESS: i32 = 0;
pub const PULL_SKIP: i32 = 1;
const TAG: &str = "StatsPullAtomCallbackImpl";
const TIMEOUT_MS: i64 = 2000;

#[derive(Default)]
struct Metadata {
    channels: HashMap<i32, Channel>,
    entity_names: HashMap<i32, String>,
    state_names: HashMap<i32, HashMap<i32, String>>,
}
pub struct StatsPullAtomCallback {
    _context: NativeApplicationContext,
    internal: Option<Arc<PowerStatsInternal>>,
    metadata: Mutex<Metadata>,
}
fn error(message: &str) {
    native_framework::native_log_println::println_buffer(3, 6, &TAG.to_utf16_vec(),
        &message.to_utf16_vec());
}
fn null(message: &str) -> binder::Status {
    binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER, Some(message))
}
impl StatsPullAtomCallback {
    /// Original constructor order. In particular, do not prefetch both metadata sets before
    /// the first registration. A first successful registration survives a later failure.
    pub fn new(context: NativeApplicationContext, internal: Option<Arc<PowerStatsInternal>>) -> Result<Arc<Self>> {
        let owner = Arc::new(Self { _context: context.clone(), internal,
            metadata: Mutex::new(Metadata::default()) });
        if owner.internal.is_none() {
            error("Failed to start PowerStatsService statsd pullers");
            return Ok(owner);
        }
        let manager = context.stats_manager()?;
        if owner.init_on_device_power_measurement()? {
            manager.set_pull_atom_callback_direct(ON_DEVICE_POWER_MEASUREMENT, None, owner.clone())?;
        }
        if owner.init_subsystem_sleep_state()? {
            manager.set_pull_atom_callback_direct(SUBSYSTEM_SLEEP_STATE, None, owner.clone())?;
        }
        Ok(owner)
    }
    fn internal(&self) -> Result<&PowerStatsInternal> {
        self.internal.as_deref().ok_or_else(|| null("PowerStatsInternal is null").into())
    }
    pub fn init_on_device_power_measurement(&self) -> Result<bool> {
        let channels = self.internal()?.get_energy_meter_info()?;
        let Some(channels) = channels.filter(|channels| !channels.is_empty()) else {
            error("Failed to init OnDevicePowerMeasurement puller");
            return Ok(false);
        };
        let mut metadata = lock(&self.metadata);
        for channel in channels { metadata.channels.insert(channel.id, channel); }
        Ok(true)
    }
    pub fn init_subsystem_sleep_state(&self) -> Result<bool> {
        let entities = self.internal()?.get_power_entity_info()?;
        let Some(entities) = entities.filter(|entities| !entities.is_empty()) else {
            error("Failed to init SubsystemSleepState puller");
            return Ok(false);
        };
        let mut metadata = lock(&self.metadata);
        for entity in entities {
            // HIDL may return null states. Original array dereference throws; it is not an
            // empty list or a reason to silently disable this puller after partial init.
            let states = entity.states.ok_or_else(|| null("PowerEntity.states is null"))?;
            let states = states.into_iter().map(|state| (state.id, state.name)).collect();
            metadata.entity_names.insert(entity.id, entity.name);
            metadata.state_names.insert(entity.id, states);
        }
        Ok(true)
    }
    fn pull_atom(&self, atom: i32, events: &mut Vec<StatsEvent>) -> binder::Result<i32> {
        match atom {
            ON_DEVICE_POWER_MEASUREMENT => self.pull_meter(atom, events),
            SUBSYSTEM_SLEEP_STATE => self.pull_residency(atom, events),
            _ => Err(binder::Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
                Some(&format!("Unknown tagId={atom}")))),
        }
    }
    fn pull_meter(&self, atom: i32, events: &mut Vec<StatsEvent>) -> binder::Result<i32> {
        let query = self.internal.as_ref().map(|internal| internal.read_energy_meter_async(Arc::from([])));
        let Some(results) = wait(query, "Failed to readEnergyMeterAsync") else { return Ok(PULL_SKIP); };
        let Some(results) = results.as_ref() else { return Ok(PULL_SKIP); };
        let metadata = lock(&self.metadata);
        for measurement in results {
            if measurement.durationMs == measurement.timestampMs {
                // The lookup and encoding are OUTSIDE the original query Exception catch.
                let channel = metadata.channels.get(&measurement.id)
                    .ok_or_else(|| null("PowerStats channel metadata is null"))?;
                let mut event = Builder::new_builder();
        event.set_atom_id(atom);
                event.write_string(Some(&channel.subsystem)).write_string(Some(&channel.name))
                    .write_long(measurement.durationMs).write_long(measurement.energyUWs);
                events.push(event.build());
            }
        }
        Ok(PULL_SUCCESS)
    }
    fn pull_residency(&self, atom: i32, events: &mut Vec<StatsEvent>) -> binder::Result<i32> {
        let query = self.internal.as_ref().map(|internal| internal.get_state_residency_async(Arc::from([])));
        let Some(results) = wait(query, "Failed to getStateResidencyAsync") else { return Ok(PULL_SKIP); };
        let Some(results) = results.as_ref() else { return Ok(PULL_SKIP); };
        let metadata = lock(&self.metadata);
        for result in results {
            for residency in &result.stateResidencyData {
                let entity_name = metadata.entity_names.get(&result.id).map(String::as_str);
                let states = metadata.state_names.get(&result.id)
                    .ok_or_else(|| null("PowerStats state metadata map is null"))?;
                let state_name = states.get(&residency.id).map(String::as_str);
                // Missing string values flow through StatsEvent's null->empty conversion;
                // a missing outer state map above is a dereference failure, not that case.
                let mut event = Builder::new_builder();
        event.set_atom_id(atom);
                event.write_string(entity_name).write_string(state_name)
                    .write_long(residency.totalStateEntryCount).write_long(residency.totalTimeInStateMs);
                events.push(event.build());
            }
        }
        Ok(PULL_SUCCESS)
    }
}

impl native_framework::native_stats_manager::StatsPullAtomCallback for StatsPullAtomCallback {
    fn on_pull_atom(&self, atom: i32, events: &mut Vec<StatsEvent>) -> binder::Result<i32> {
        self.pull_atom(atom, events)
    }
}

fn wait<T: Send + Sync + 'static>(query: Option<Query<T>>, message: &str) -> Option<Arc<Option<Vec<T>>>> {
    let query = match query {
        Some(query) => query,
        None => {
            let failure = null("PowerStatsInternal is null");
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG, &format!("{message}\n{failure}"));
            return None;
        }
    };
    match query.get_timeout_millis(TIMEOUT_MS) {
        Ok(value) => Some(value),
        Err(failure) => {
            // No timeout thread/cancellation: the original future may still complete later.
            let cause = match failure { GetError::Interrupted => "java.lang.InterruptedException",
                GetError::Timeout => "java.util.concurrent.TimeoutException" };
            // Complete Throwable creation-stack reporting remains a shared logging boundary;
            // these types/skip behavior do not constitute that runtime verification.
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG, &format!("{message}\n{cause}"));
            None
        }
    }
}
