// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UserManager's original UserJourneyLogger and current lifecycle-event writes.
//! Journey begin/finish APIs for other user operations remain unimplemented, not empty success.

use native_monitor_client::Monitor;
use std::collections::BTreeMap;
use std::sync::Mutex;

/// Original UserManager-owned logger. Its session map starts empty in the UMS constructor;
/// system-user direct SSM start creates no journey, unlike USER_START_MSG/startUserInternal.
pub struct UserJourneyLogger {
    monitor: Monitor,
    sessions: Mutex<BTreeMap<i32, i64>>,
}

impl UserJourneyLogger {
    /// Constructs the same independent mLock and empty SparseArray as the original logger.
    pub fn new() -> Self {
        Self { monitor: Monitor::new(), sessions: Mutex::new(BTreeMap::new()) }
    }

    /// Logs the first SparseArray session for the actual user, or the original -1/error atom.
    /// The session read finishes before FrameworkStatsLog writes; no user-state lock is taken.
    pub fn log_user_lifecycle_event(&self, user_id: i32, event: i32, state: i32) {
        let session = {
            let _monitor = self.monitor.enter();
            self.sessions.lock().expect("UserJourneyLogger session lock")
                .iter().find_map(|(key, session)| (*key / 100 == user_id).then_some(*session))
        };
        let (session, state, error) = match session {
            Some(session) => (session, state, -1),
            None => (-1, 4, 0), // ERROR, ERROR_CODE_INVALID_SESSION_ID, not skipped.
        };
        let mut atom = native_framework::native_stats_event_types::Builder::new_builder();
        atom.set_atom_id(265);
        atom.write_long(session).write_int(user_id).write_int(event)
            .write_int(state).write_int(error);
        atom.write();
    }
}

impl Default for UserJourneyLogger {
    fn default() -> Self { Self::new() }
}
