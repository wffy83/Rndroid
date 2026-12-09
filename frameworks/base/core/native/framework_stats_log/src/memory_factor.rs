// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! AppProfiler's original FrameworkStatsLog atom, using the shared generated encoder.
extern "C" {
    fn native_framework_stats_log_memory_factor_state_changed(factor: i32);
}

/// Writes MEMORY_FACTOR_STATE_CHANGED (15) with the original unadjusted memFactor.
/// The shared encoder retains the exclusive-state annotation and void write behavior.
pub fn memory_factor_state_changed(factor: i32) {
    unsafe { native_framework_stats_log_memory_factor_state_changed(factor) }
}

/// One original ProcessStats package-holder sample; values are KiB, not EventLog bytes.
pub struct ProcessMemoryStatReported<'a> {
    /// ApplicationInfo UID.
    pub uid: i32,
    /// Name of the holder's original ProcessState.
    pub process_name: &'a str,
    /// Package of the holder's original ProcessState.
    pub package_name: &'a str,
    /// Proportional resident memory, in KiB.
    pub pss_kb: i64,
    /// Unique resident memory, in KiB.
    pub uss_kb: i64,
    /// Total resident memory, in KiB.
    pub rss_kb: i64,
    /// Original ProcessStats sampling reason.
    pub stat_type: i32,
    /// Time spent collecting this sample, in milliseconds.
    pub duration_ms: i64,
    /// Package holder's long version code.
    pub app_version: i64,
    /// Current hosting components bitmask from the same profile.
    pub current_hosting_component_types: i32,
    /// Historical hosting components bitmask from the same profile.
    pub historical_hosting_component_types: i32,
}

/// API-34 generated write(int,int,String,String,long,long,long,int,long,long,int,int).
/// This overload has no UID or other field annotations in the original generated code.
pub fn process_memory_stat_reported(value: &ProcessMemoryStatReported<'_>) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(18);
    event.write_int(value.uid)
        .write_string(Some(value.process_name))
        .write_string(Some(value.package_name))
        .write_long(value.pss_kb)
        .write_long(value.uss_kb)
        .write_long(value.rss_kb)
        .write_int(value.stat_type)
        .write_long(value.duration_ms)
        .write_long(value.app_version)
        .write_int(value.current_hosting_component_types)
        .write_int(value.historical_hosting_component_types);
    event.write();
}
