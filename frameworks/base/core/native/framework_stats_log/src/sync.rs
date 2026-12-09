// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Generated FrameworkStatsLog.write_non_chained(SYNC_STATE_CHANGED, uid, null, name, state).
/// The one StatsEvent image encodes the nullable tag and complete UTF-8 bytes in field order.
/// StatsLog's void result never promotes a statistics socket failure to a Battery exception.
pub fn sync_state_changed(uid: i32, name: Option<&str>, start: bool) {
    let mut builder = native_stats_event::Builder::new_builder();
    builder.set_atom_id(7).write_uid_attribution(uid).write_string(name)
        .write_int(i32::from(start));
    builder.write();
}
