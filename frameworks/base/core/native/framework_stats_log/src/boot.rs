// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original FrameworkStatsLog boot elapsed atom; encoding stays in shared StatsEvent.

/// BOOT_TIME_EVENT_ELAPSED_TIME_REPORTED / SYSTEM_SERVER_READY, after synchronous startup.
/// The generated Java overload emits event20 followed by the elapsed-realtime long.
pub fn system_server_ready(elapsed_ms: i64) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(240);
    event.write_int(20).write_long(elapsed_ms);
    event.write();
}

/// BOOT_TIME_EVENT_ELAPSED_TIME_REPORTED / FRAMEWORK_BOOT_COMPLETED, in milliseconds.
/// Like the generated Java overload, socket failure does not escape this void operation.
pub fn framework_boot_completed(elapsed_ms: i64) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(240);
    event.write_int(13).write_long(elapsed_ms);
    event.write();
}

/// BOOT_TIME_EVENT_ELAPSED_TIME_REPORTED / FRAMEWORK_LOCKED_BOOT_COMPLETED.
/// Uses the generated overload's original event12 and ignores the StatsEvent socket status.
pub fn framework_locked_boot_completed(elapsed_ms: i64) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(240);
    event.write_int(12).write_long(elapsed_ms);
    event.write();
}
