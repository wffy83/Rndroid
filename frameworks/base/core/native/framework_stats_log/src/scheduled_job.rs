// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 generated FrameworkStatsLog's complete ScheduledJobStateChanged overload.
//! Payload encoding and socket delivery reuse the original shared StatsEvent/libstatssocket.
#![allow(missing_docs)]

/// Every field is supplied by the original Job owner at its original logging point. No defaults
/// or service lookups here: start/finish have different literal and live-state arguments.
pub struct ScheduledJobStateChanged<'a> {
    pub uid: i32,
    pub job_name: &'a str,
    pub state: i32,
    pub internal_stop_reason: i32,
    pub standby_bucket: i32,
    pub job_id: i64,
    pub has_charging_constraint: bool,
    pub has_battery_not_low_constraint: bool,
    pub has_storage_not_low_constraint: bool,
    pub has_timing_delay_constraint: bool,
    pub has_deadline_constraint: bool,
    pub has_idle_constraint: bool,
    pub has_connectivity_constraint: bool,
    pub has_content_trigger_constraint: bool,
    pub is_requested_expedited_job: bool,
    pub is_running_as_expedited_job: bool,
    pub public_stop_reason: i32,
    pub is_prefetch: bool,
    pub requested_priority: i32,
    pub effective_priority: i32,
    pub num_previous_attempts: i32,
    pub deadline_ms: i64,
    pub is_deadline_constraint_satisfied: bool,
    pub is_charging_constraint_satisfied: bool,
    pub is_battery_not_low_constraint_satisfied: bool,
    pub is_storage_not_low_constraint_satisfied: bool,
    pub is_timing_delay_constraint_satisfied: bool,
    pub is_idle_constraint_satisfied: bool,
    pub is_connectivity_constraint_satisfied: bool,
    pub is_content_trigger_constraint_satisfied: bool,
    pub job_start_latency_ms: i64,
    pub is_requested_as_user_initiated_job: bool,
    pub is_running_as_user_initiated_job: bool,
    pub is_periodic: bool,
    pub delay_ms: i64,
    pub estimated_download_bytes: i64,
    pub estimated_upload_bytes: i64,
    pub num_uncompleted_work_items: i32,
    pub proc_state: i32,
    pub namespace_hash: Option<&'a str>,
}

/// Generated write_non_chained(atom8, uid, null, ...), preserving all 40 original fields.
/// This overload has no field annotations in the API-34 generated FrameworkStatsLog.
pub fn scheduled_job_state_changed(value: &ScheduledJobStateChanged<'_>) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(8);
    event.write_uid_attribution(value.uid)
        .write_string(Some(value.job_name))
        .write_int(value.state)
        .write_int(value.internal_stop_reason)
        .write_int(value.standby_bucket)
        .write_long(value.job_id)
        .write_boolean(value.has_charging_constraint)
        .write_boolean(value.has_battery_not_low_constraint)
        .write_boolean(value.has_storage_not_low_constraint)
        .write_boolean(value.has_timing_delay_constraint)
        .write_boolean(value.has_deadline_constraint)
        .write_boolean(value.has_idle_constraint)
        .write_boolean(value.has_connectivity_constraint)
        .write_boolean(value.has_content_trigger_constraint)
        .write_boolean(value.is_requested_expedited_job)
        .write_boolean(value.is_running_as_expedited_job)
        .write_int(value.public_stop_reason)
        .write_boolean(value.is_prefetch)
        .write_int(value.requested_priority)
        .write_int(value.effective_priority)
        .write_int(value.num_previous_attempts)
        .write_long(value.deadline_ms)
        .write_boolean(value.is_deadline_constraint_satisfied)
        .write_boolean(value.is_charging_constraint_satisfied)
        .write_boolean(value.is_battery_not_low_constraint_satisfied)
        .write_boolean(value.is_storage_not_low_constraint_satisfied)
        .write_boolean(value.is_timing_delay_constraint_satisfied)
        .write_boolean(value.is_idle_constraint_satisfied)
        .write_boolean(value.is_connectivity_constraint_satisfied)
        .write_boolean(value.is_content_trigger_constraint_satisfied)
        .write_long(value.job_start_latency_ms)
        .write_boolean(value.is_requested_as_user_initiated_job)
        .write_boolean(value.is_running_as_user_initiated_job)
        .write_boolean(value.is_periodic)
        .write_long(value.delay_ms)
        .write_long(value.estimated_download_bytes)
        .write_long(value.estimated_upload_bytes)
        .write_int(value.num_uncompleted_work_items)
        .write_int(value.proc_state)
        .write_string(value.namespace_hash);
    event.write();
}
