// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ImeTrackerService History completion atom, through shared libstatslog.
extern "C" {
    fn native_framework_stats_log_ime_request_finished(
        uid: i32, duration: i64, kind: i32, status: i32, reason: i32, origin: i32, phase: i32);
}
/// FrameworkStatsLog.write is void; a statistics transport error does not alter
/// the original token/History commit or escape as an IMMS Binder failure.
pub fn ime_request_finished(uid: i32, duration: i64, kind: i32, status: i32,
    reason: i32, origin: i32, phase: i32) {
    unsafe { native_framework_stats_log_ime_request_finished(uid, duration, kind,
        status, reason, origin, phase); }
}
