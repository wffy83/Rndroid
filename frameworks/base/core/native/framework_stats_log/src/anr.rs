// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 generated FrameworkStatsLog ANR atoms, using the shared StatsEvent encoder.

/// Original ANR_OCCURRED fields for the selected actual null IncrementalMetrics branch.
/// The caller must evaluate the real path/service predicates before supplying this case.
pub struct AnrOccurred<'a> {
    /// Original ProcessRecord.uid.
    pub uid: i32,
    /// Same original processName.
    pub process: &'a str,
    /// Actual activity short name, or the generated caller's "unknown" fallback.
    pub activity: &'a str,
    /// Same TimeoutRecord.mReason, including embedded NUL as actual String data.
    pub reason: &'a [u16],
    /// Generated unavailable/false/true value, from ApplicationInfo's real flags.
    pub instant_app: i32,
    /// Generated background/foreground value, from the original current predicate.
    pub foreground: i32,
    /// Original ProcessRecord.getProcessClassEnum.
    pub process_class: i32,
    /// Original ApplicationInfo.packageName.
    pub package: &'a str,
    /// Actual nullable PMI.getIncrementalStatesInfo result's progress (initial 1 if null).
    pub loading_progress: f32,
}
/// Original write(code,String), before expensive collection and after TraceErrorLogger.
pub fn anr_occurred_processing_started(process: &str) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(376);
    event.write_string(Some(process));
    event.write();
}
/// Original generated atom 79 with its UID annotation. Defaults below are the
/// original metrics==null expressions, not invented data for an unpaired service.
pub fn anr_occurred(value: &AnrOccurred<'_>) -> Result<(), native_handler_runtime::CallbackFailure> {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(79);
    event.write_int(value.uid).add_bool_annotation(1, true)
        .write_string(Some(value.process)).write_string(Some(value.activity));
    // The original field encodes String with UTF_8 here, after the preceding
    // fields. The same Core encoder replaces unpaired units as Charset does.
    let reason_bytes = native_string_factory_sdk::utf8_bytes(value.reason)?;
    let reason = std::str::from_utf8(&reason_bytes)
        .expect("Core UTF_8 encoder returns valid UTF-8");
    event.write_string(Some(reason)).write_int(value.instant_app)
        .write_int(value.foreground).write_int(value.process_class)
        .write_string(Some(value.package)).write_boolean(false)
        .write_float(value.loading_progress).write_long(-1).write_int(-1).write_int(-1)
        .write_boolean(false).write_long(-1).write_long(-1).write_int(-1)
        .write_int(-1).write_int(-1).write_long(-1).write_int(0).write_long(-1);
    event.write();
    Ok(())
}
