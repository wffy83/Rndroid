// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Rust half of the original PowerStatsHAL10WrapperImpl. All HIDL state, locking, connection
//! and death handling remain in the existing C++ owner; these are synchronous borrowed views.
use super::{Channel, EnergyMeasurement, PowerEntity, State, StateResidency, StateResidencyResult};
use std::ffi::{c_char, c_void, CStr};

#[repr(C)]
struct StateView {
    id: u32,
    name: *const c_char,
}
#[repr(C)]
struct EntityView {
    id: u32,
    name: *const c_char,
    states_present: bool,
    states: *const StateView,
    state_count: usize,
}
#[repr(C)]
struct ResidencyView {
    id: u32,
    total_time_ms: u64,
    entry_count: u64,
    last_entry_ms: u64,
}
#[repr(C)]
struct ResidencyResultView {
    id: u32,
    states: *const ResidencyView,
    state_count: usize,
}
#[repr(C)]
struct ChannelView {
    id: u32,
    name: *const c_char,
    subsystem: *const c_char,
}
#[repr(C)]
struct EnergyView {
    id: u32,
    timestamp_ms: u64,
    energy_uws: u64,
}

type Callback<T> = unsafe extern "C" fn(*mut c_void, bool, *const T, usize);
extern "C" {
    fn native_power_stats_hidl_init() -> bool;
    fn native_power_stats_hidl_entities(context: *mut c_void, result: Callback<EntityView>);
    fn native_power_stats_hidl_residency(
        ids: *const i32,
        count: usize,
        context: *mut c_void,
        result: Callback<ResidencyResultView>,
    );
    fn native_power_stats_hidl_channels(context: *mut c_void, result: Callback<ChannelView>);
    fn native_power_stats_hidl_energy(
        ids: *const i32,
        count: usize,
        context: *mut c_void,
        result: Callback<EnergyView>,
    );
}

// Empty borrowed arrays may have a null data pointer; presence is a separate ABI field.
unsafe fn borrowed<'a, T>(data: *const T, count: usize) -> &'a [T] {
    if count == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(data, count)
    }
}

unsafe fn name(data: *const c_char) -> String {
    // HIDL names are UTF-8. Retain the original terminated-string input boundary, including
    // truncation at embedded NUL; no Java string object or JNI runtime is retained.
    CStr::from_ptr(data).to_string_lossy().into_owned()
}

/// Per-wrapper construction snapshot; it is not a second live-HAL cache.
pub struct PowerStatsHal10Wrapper {
    initialized: bool,
}
impl Default for PowerStatsHal10Wrapper {
    fn default() -> Self {
        Self::new()
    }
}
impl PowerStatsHal10Wrapper {
    pub fn new() -> Self {
        Self {
            initialized: unsafe { native_power_stats_hidl_init() },
        }
    }
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    pub fn get_power_entity_info(&self) -> Option<Vec<PowerEntity>> {
        unsafe extern "C" fn receive(
            context: *mut c_void,
            present: bool,
            data: *const EntityView,
            count: usize,
        ) {
            let result = present.then(|| {
                borrowed(data, count)
                    .iter()
                    .map(|entity| PowerEntity {
                        id: entity.id as i32,
                        name: name(entity.name),
                        states: entity.states_present.then(|| {
                            borrowed(entity.states, entity.state_count)
                                .iter()
                                .map(|state| State {
                                    id: state.id as i32,
                                    name: name(state.name),
                                })
                                .collect()
                        }),
                    })
                    .collect()
            });
            *context.cast::<Option<Vec<PowerEntity>>>() = result;
        }
        let mut result: Option<Vec<PowerEntity>> = None;
        unsafe {
            native_power_stats_hidl_entities(
                (&mut result as *mut Option<Vec<PowerEntity>>).cast(),
                receive,
            );
        }
        result
    }

    pub fn get_state_residency(&self, ids: &[i32]) -> Option<Vec<StateResidencyResult>> {
        unsafe extern "C" fn receive(
            context: *mut c_void,
            present: bool,
            data: *const ResidencyResultView,
            count: usize,
        ) {
            let result = present.then(|| {
                borrowed(data, count)
                    .iter()
                    .map(|entity| StateResidencyResult {
                        id: entity.id as i32,
                        stateResidencyData: borrowed(entity.states, entity.state_count)
                            .iter()
                            .map(|state| StateResidency {
                                id: state.id as i32,
                                totalTimeInStateMs: state.total_time_ms as i64,
                                totalStateEntryCount: state.entry_count as i64,
                                lastEntryTimestampMs: state.last_entry_ms as i64,
                            })
                            .collect(),
                    })
                    .collect()
            });
            *context.cast::<Option<Vec<StateResidencyResult>>>() = result;
        }
        let mut result: Option<Vec<StateResidencyResult>> = None;
        unsafe {
            native_power_stats_hidl_residency(
                ids.as_ptr(),
                ids.len(),
                (&mut result as *mut Option<Vec<StateResidencyResult>>).cast(),
                receive,
            );
        }
        result
    }

    pub fn get_energy_meter_info(&self) -> Option<Vec<Channel>> {
        unsafe extern "C" fn receive(
            context: *mut c_void,
            present: bool,
            data: *const ChannelView,
            count: usize,
        ) {
            let result = present.then(|| {
                borrowed(data, count)
                    .iter()
                    .map(|channel| Channel {
                        id: channel.id as i32,
                        name: name(channel.name),
                        subsystem: name(channel.subsystem),
                    })
                    .collect()
            });
            *context.cast::<Option<Vec<Channel>>>() = result;
        }
        let mut result: Option<Vec<Channel>> = None;
        unsafe {
            native_power_stats_hidl_channels(
                (&mut result as *mut Option<Vec<Channel>>).cast(),
                receive,
            );
        }
        result
    }

    pub fn read_energy_meter(&self, ids: &[i32]) -> Option<Vec<EnergyMeasurement>> {
        unsafe extern "C" fn receive(
            context: *mut c_void,
            present: bool,
            data: *const EnergyView,
            count: usize,
        ) {
            let result = present.then(|| {
                borrowed(data, count)
                    .iter()
                    .map(|energy| EnergyMeasurement {
                        id: energy.id as i32,
                        timestampMs: energy.timestamp_ms as i64,
                        // Original HIDL adapter uses timestamp for BOTH timestampMs and durationMs.
                        durationMs: energy.timestamp_ms as i64,
                        energyUWs: energy.energy_uws as i64,
                    })
                    .collect()
            });
            *context.cast::<Option<Vec<EnergyMeasurement>>>() = result;
        }
        let mut result: Option<Vec<EnergyMeasurement>> = None;
        unsafe {
            native_power_stats_hidl_energy(
                ids.as_ptr(),
                ids.len(),
                (&mut result as *mut Option<Vec<EnergyMeasurement>>).cast(),
                receive,
            );
        }
        result
    }
}
