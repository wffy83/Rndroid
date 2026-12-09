// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Reached FrameworkStatsLog Job atoms, backed by AOSP's shared statistics encoder and writer.

#[cfg(not(native_framework_libcore))]
extern crate self as native_framework_stats_log_job_client;
#[cfg(not(native_framework_libcore))]
extern crate native_power_manager_interface;

mod scheduled_job;
pub use scheduled_job::{scheduled_job_state_changed, ScheduledJobStateChanged};
mod sync;
pub use sync::sync_state_changed;
mod ime_request;
pub use ime_request::ime_request_finished;
mod service_launch;
pub use service_launch::service_launch_reported;
#[cfg(target_os = "android")]
mod wakeup_alarm;
#[cfg(target_os = "android")]
pub use wakeup_alarm::{wakeup_alarm_occurred, wakeup_alarm_occurred_non_chained};

/// Original WTF_OCCURRED fields from the ActivityManager system-server report.
#[cfg(target_os = "android")]
pub fn system_server_wtf_occurred(uid: i32, tag: &str, process: &str, pid: i32) {
    let mut event = native_stats_event::Builder::new(80);
    event.write_int(uid)
        .add_bool_annotation(1, true)
        .write_string(Some(tag))
        .write_string(Some(process))
        .write_int(pid)
        .write_int(0);
    event.write();
}

/// Original BiometricLogger/Sensor call selects generated write(code,int,int,int),
/// not the separate write(code,int,int,bool,int) overload suggested by the atom's
/// newer schema. Preserve its actual three-int field order without inventing debug.
pub fn biometric_system_health_issue_detected(modality: i32, issue: i32, sensor: i32) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(148);
    event.write_int(modality).write_int(issue).write_int(sensor);
    event.write();
}

extern "C" {
    fn native_framework_stats_log_device_wide_job_constraint_changed(
        proto_constraint: i32, satisfied: i32);
}

/// Original `StateController.logDeviceWideConstraintStateToStatsd` write after
/// `JobStatus.getProtoConstraint`; the caller supplies that exact proto constraint.
/// FrameworkStatsLog's void API does not turn a stats socket failure into a Job error.
pub fn device_wide_job_constraint_changed(proto_constraint: i32, satisfied: bool) {
    unsafe {
        native_framework_stats_log_device_wide_job_constraint_changed(
            proto_constraint, i32::from(satisfied));
    }
}


mod anr_latency;
/// Original FrameworkStatsLog.ANR_LATENCY_REPORTED generated writer and field set.
pub use anr_latency::{anr_latency_reported, AnrLatencyReported};

mod anr;
pub use anr::{anr_occurred, anr_occurred_processing_started, AnrOccurred};
