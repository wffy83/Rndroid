// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original generated service-launch overload through the shared StatsEvent owner.

/// FrameworkStatsLog.write is void. Preserve atom 100, the UID annotation,
/// package/class order, pooled buffer and the original StatsLog.write contract.
pub fn service_launch_reported(uid: i32, package: &str, service: &str) {
    let mut event = native_stats_event::Builder::new_builder();
    event.set_atom_id(100);
    event.write_int(uid).add_bool_annotation(1, true)
        .write_string(Some(package)).write_string(Some(service));
    event.write();
}
