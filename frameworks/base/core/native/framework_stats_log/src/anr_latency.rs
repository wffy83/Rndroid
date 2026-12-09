// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 generated FrameworkStatsLog.ANR_LATENCY_REPORTED (516), shared StatsEvent encoder.

/// Original generated atom fields, in their declared order. Durations are milliseconds.
pub struct AnrLatencyReported {
    /// Total time since the original timeout trigger.
    pub total_duration: i64,
    /// Trigger to first-PID dumping start.
    pub triggering_to_stack_dump_duration: i64,
    /// Trigger to AnrHelper entry.
    pub triggering_to_app_not_responding_duration: i64,
    /// AnrHelper entry to queue insertion.
    pub app_not_responding_duration: i64,
    /// Time spent waiting on the ANR queue.
    pub anr_record_placed_on_queue_duration: i64,
    /// Consumer entry to stack-dump helper entry.
    pub anr_processing_duration: i64,
    /// Sum of first, native and extra PID group durations.
    pub dump_stack_traces_duration: i64,
    /// Accumulated updateCpuStatsNow latency.
    pub update_cpu_stats_now_total_duration: i64,
    /// Accumulated PSI sampling latency.
    pub current_psi_state_total_duration: i64,
    /// Accumulated ProcessCpuTracker latency.
    pub process_cpu_tracker_methods_total_duration: i64,
    /// Accumulated critical-event header latency.
    pub critical_event_log_duration: i64,
    /// Accumulated original GlobalLock contention.
    pub global_lock_total_contention: i64,
    /// Accumulated original PID lock contention.
    pub pid_lock_total_contention: i64,
    /// Accumulated original AMS lock contention.
    pub ams_lock_total_contention: i64,
    /// Accumulated original process lock contention.
    pub proc_lock_total_contention: i64,
    /// Accumulated original ANR queue lock contention.
    pub anr_record_lock_total_contention: i64,
    /// Original queue size before inserting this record.
    pub anr_queue_size_when_pushed: i32,
    /// Generated android.anr.AnrType value.
    pub anr_type: i32,
    /// Original AtomicInteger count of completed PID dump attempts.
    pub dumped_processes_count: i32,
}

/// Original write(long x16, int x3) overload: no additional annotations or error result.
/// The existing shared StatsEvent owner retains pooling and the void statistics write behavior.
pub fn anr_latency_reported(value: &AnrLatencyReported) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(516);
    event.write_long(value.total_duration);
    event.write_long(value.triggering_to_stack_dump_duration);
    event.write_long(value.triggering_to_app_not_responding_duration);
    event.write_long(value.app_not_responding_duration);
    event.write_long(value.anr_record_placed_on_queue_duration);
    event.write_long(value.anr_processing_duration);
    event.write_long(value.dump_stack_traces_duration);
    event.write_long(value.update_cpu_stats_now_total_duration);
    event.write_long(value.current_psi_state_total_duration);
    event.write_long(value.process_cpu_tracker_methods_total_duration);
    event.write_long(value.critical_event_log_duration);
    event.write_long(value.global_lock_total_contention);
    event.write_long(value.pid_lock_total_contention);
    event.write_long(value.ams_lock_total_contention);
    event.write_long(value.proc_lock_total_contention);
    event.write_long(value.anr_record_lock_total_contention);
    event.write_int(value.anr_queue_size_when_pushed);
    event.write_int(value.anr_type);
    event.write_int(value.dumped_processes_count);
    event.write();
}
