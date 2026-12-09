// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original per-vibration timestamps/counters and immutable report snapshot. No global cache,
//! timer, queue or HAL policy. StatsInfo's actual Handler queue remains in FrameworkStatsLogger.
#[cfg(native_services_image)]
use native_framework::native_system_time;
#[cfg(not(native_services_image))]
use native_system_time_client as native_system_time;

use crate::native_vibration::{CallerInfo, Status};
use native_framework::native_handler_runtime::uptime_millis;
use native_system_time::current_time_millis;
use std::{collections::BTreeMap, sync::{Mutex, atomic::{AtomicBool, AtomicI32, AtomicI64, Ordering::Relaxed}}};

// Separate original fields, not an aggregate new monitor/snapshot. Atomics prevent Rust data
// races between the service and worker without adding a Java volatile/readiness contract.
pub struct VibrationStats {
    create_uptime: AtomicI64, start_uptime: AtomicI64, end_uptime: AtomicI64,
    create_debug: AtomicI64, start_debug: AtomicI64, end_debug: AtomicI64,
    ended_by_uid: AtomicI32, ended_by_usage: AtomicI32, interrupted_usage: AtomicI32,
    repeat_count: AtomicI32, on_duration: AtomicI32, composition_size: AtomicI32, pwle_size: AtomicI32,
    on_count: AtomicI32, off_count: AtomicI32, amplitude_count: AtomicI32, external_count: AtomicI32,
    perform_count: AtomicI32, compose_count: AtomicI32, pwle_count: AtomicI32,
    effects_used: Mutex<BTreeMap<i32, bool>>, primitives_used: Mutex<BTreeMap<i32, bool>>,
}
fn add(field: &AtomicI32, value: i32) { field.store(field.load(Relaxed).wrapping_add(value), Relaxed); }
impl Default for VibrationStats { fn default() -> Self { Self::new() } }
impl VibrationStats {
    pub fn new() -> Self {
        let stats = Self {
            create_uptime: AtomicI64::new(0), start_uptime: AtomicI64::new(0), end_uptime: AtomicI64::new(0),
            create_debug: AtomicI64::new(0), start_debug: AtomicI64::new(0), end_debug: AtomicI64::new(0),
            ended_by_uid: AtomicI32::new(0), ended_by_usage: AtomicI32::new(0), interrupted_usage: AtomicI32::new(0),
            repeat_count: AtomicI32::new(0), on_duration: AtomicI32::new(0), composition_size: AtomicI32::new(0),
            pwle_size: AtomicI32::new(0), on_count: AtomicI32::new(0), off_count: AtomicI32::new(0),
            amplitude_count: AtomicI32::new(0), external_count: AtomicI32::new(0), perform_count: AtomicI32::new(0),
            compose_count: AtomicI32::new(0), pwle_count: AtomicI32::new(0),
            effects_used: Mutex::new(BTreeMap::new()), primitives_used: Mutex::new(BTreeMap::new()),
        };
        stats.create_uptime.store(uptime_millis() as i64, Relaxed);
        stats.create_debug.store(current_time_millis(), Relaxed);
        stats.ended_by_uid.store(-1, Relaxed);
        stats.ended_by_usage.store(-1, Relaxed);
        stats.interrupted_usage.store(-1, Relaxed);
        stats
    }
    pub fn create_uptime_millis(&self) -> i64 { self.create_uptime.load(Relaxed) }
    pub fn start_uptime_millis(&self) -> i64 { self.start_uptime.load(Relaxed) }
    pub fn end_uptime_millis(&self) -> i64 { self.end_uptime.load(Relaxed) }
    pub fn create_time_debug(&self) -> i64 { self.create_debug.load(Relaxed) }
    pub fn start_time_debug(&self) -> i64 { self.start_debug.load(Relaxed) }
    pub fn end_time_debug(&self) -> i64 { self.end_debug.load(Relaxed) }
    pub fn has_started(&self) -> bool { self.start_uptime_millis() > 0 }
    pub fn has_ended(&self) -> bool { self.end_uptime_millis() > 0 }
    pub fn duration_debug(&self) -> i64 {
        if self.has_ended() { self.end_uptime_millis().wrapping_sub(self.create_uptime_millis()) } else { -1 }
    }
    pub fn report_started(&self) {
        if self.has_ended() || self.start_uptime_millis() != 0 { return; }
        self.start_uptime.store(uptime_millis() as i64, Relaxed);
        self.start_debug.store(current_time_millis(), Relaxed);
    }
    pub fn report_ended(&self, ended_by: Option<&CallerInfo>) -> bool {
        if self.has_ended() { return false; }
        if let Some(caller) = ended_by {
            self.ended_by_uid.store(caller.uid(), Relaxed);
            self.ended_by_usage.store(caller.attributes().usage(), Relaxed);
        }
        self.end_uptime.store(uptime_millis() as i64, Relaxed);
        self.end_debug.store(current_time_millis(), Relaxed);
        true
    }
    pub fn report_interrupted_another_vibration(&self, caller: &CallerInfo) {
        if self.interrupted_usage.load(Relaxed) < 0 {
            self.interrupted_usage.store(caller.attributes().usage(), Relaxed);
        }
    }
    pub fn report_repetition(&self, loops: i32) { add(&self.repeat_count, loops); }
    pub fn report_vibrator_on(&self, hal_result: i64) {
        add(&self.on_count, 1);
        if hal_result > 0 { add(&self.on_duration, hal_result as i32); }
    }
    pub fn report_vibrator_off(&self) { add(&self.off_count, 1); }
    pub fn report_set_amplitude(&self) { add(&self.amplitude_count, 1); }
    pub fn report_set_external_control(&self) { add(&self.external_count, 1); }
    /// Immutable PrebakedSegment.getEffectId projection, preserving latest support result.
    pub fn report_perform_effect(&self, hal_result: i64, effect_id: i32) {
        add(&self.perform_count, 1);
        self.effects_used.lock().expect("effect support fields").insert(effect_id, hal_result > 0);
        if hal_result > 0 { add(&self.on_duration, hal_result as i32); }
    }
    // Compose/PWLE producers are not admitted yet. Their counters/maps retain original initial
    // values; there is no API accepting such operations while silently discarding their metrics.
}

// Original StatsInfo scalars. Durations are Java int AFTER long subtraction/max/narrowing;
// the generated atom's int64 fields must receive sign-extension, not re-computed wide values.
#[repr(C)]
struct ReportFields {
    uid: i32, vibration_type: i32, usage: i32, status: i32, ended_by_same_uid: bool,
    ended_by_usage: i32, interrupted_usage: i32, repeat_count: i32,
    total_duration: i32, on_duration: i32, start_latency: i32, end_latency: i32,
    compose_count: i32, pwle_count: i32, on_count: i32, off_count: i32, perform_count: i32,
    amplitude_count: i32, external_count: i32, composition_size: i32, pwle_size: i32,
}
#[repr(C)]
struct IntArray { data: *const i32, length: usize }
impl IntArray {
    fn from(value: Option<&Vec<i32>>) -> Self {
        value.map_or(Self { data: std::ptr::null(), length: 0 }, |value|
            Self { data: value.as_ptr(), length: value.len() })
    }
}
extern "C" {
    fn native_vibrator_stats_write_report(fields: *const ReportFields,
        supported_primitives: IntArray, supported_effects: IntArray,
        unsupported_primitives: IntArray, unsupported_effects: IntArray);
}
pub struct StatsInfo {
    fields: ReportFields,
    supported_primitives: Option<Vec<i32>>, supported_effects: Option<Vec<i32>>,
    unsupported_primitives: Option<Vec<i32>>, unsupported_effects: Option<Vec<i32>>,
    written: AtomicBool,
}
fn filtered_keys(values: &Mutex<BTreeMap<i32, bool>>, supported: bool) -> Option<Vec<i32>> {
    let keys: Vec<i32> = values.lock().expect("support fields").iter()
        .filter_map(|(&key, &value)| (value == supported).then_some(key)).collect();
    if keys.is_empty() { None } else { Some(keys) }
}
fn duration(end: i64, start: i64) -> i32 { end.wrapping_sub(start).max(0) as i32 }
impl StatsInfo {
    /// Caller retains the original service/worker ordering; this does not aggregate-lock stats.
    pub fn new(uid: i32, vibration_type: i32, usage: i32, status: Status,
        stats: &VibrationStats, completion_uptime: i64) -> Self {
        let ended_by_same_uid = uid == stats.ended_by_uid.load(Relaxed);
        let ended_by_usage = stats.ended_by_usage.load(Relaxed);
        let interrupted_usage = stats.interrupted_usage.load(Relaxed);
        let repeat_count = stats.repeat_count.load(Relaxed);
        let total_duration = duration(completion_uptime, stats.create_uptime_millis());
        let on_duration = stats.on_duration.load(Relaxed);
        let (start_latency, end_latency) = if stats.has_started() {
            (duration(stats.start_uptime_millis(), stats.create_uptime_millis()),
             duration(completion_uptime, stats.end_uptime_millis()))
        } else { (0, 0) };
        let fields = ReportFields { uid, vibration_type, usage, status: status as i32,
            ended_by_same_uid, ended_by_usage, interrupted_usage, repeat_count,
            total_duration, on_duration, start_latency, end_latency,
            compose_count: stats.compose_count.load(Relaxed), pwle_count: stats.pwle_count.load(Relaxed),
            on_count: stats.on_count.load(Relaxed), off_count: stats.off_count.load(Relaxed),
            perform_count: stats.perform_count.load(Relaxed), amplitude_count: stats.amplitude_count.load(Relaxed),
            external_count: stats.external_count.load(Relaxed), composition_size: stats.composition_size.load(Relaxed),
            pwle_size: stats.pwle_size.load(Relaxed) };
        Self { fields,
            supported_primitives: filtered_keys(&stats.primitives_used, true),
            supported_effects: filtered_keys(&stats.effects_used, true),
            unsupported_primitives: filtered_keys(&stats.primitives_used, false),
            unsupported_effects: filtered_keys(&stats.effects_used, false), written: AtomicBool::new(false) }
    }
    pub fn is_written(&self) -> bool { self.written.load(Relaxed) }
    pub fn write_vibration_reported(&self) {
        if self.is_written() {
            native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM, "VibrationStats",
                &format!("Writing same vibration stats multiple times for uid={}", self.fields.uid), None);
        }
        self.written.store(true, Relaxed);
        // AOSP warns but DOES write again. The flag is set before the original native write.
        unsafe { native_vibrator_stats_write_report(&self.fields,
            IntArray::from(self.supported_primitives.as_ref()), IntArray::from(self.supported_effects.as_ref()),
            IntArray::from(self.unsupported_primitives.as_ref()), IntArray::from(self.unsupported_effects.as_ref())); }
    }
}
