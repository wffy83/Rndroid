// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppOps' process-local consumer of ActivityManager UID facts.

use super::uid_state::AppOpsUidStateEnvironment;
use crate::native_activity_manager_runtime::uid_observer::UidStateAuthority;
use std::sync::Arc;

/// Narrow AppOps adapter over Android 14's `ActivityManagerInternal` UID facts.
pub struct ActivityManagerAppOpsUidEnvironment {
    authority: Arc<UidStateAuthority>,
}

impl ActivityManagerAppOpsUidEnvironment {
    /// Binds AppOps to the ActivityManager authority in the shared system-server process.
    pub fn new(authority: Arc<UidStateAuthority>) -> Self {
        Self { authority }
    }
}

impl AppOpsUidStateEnvironment for ActivityManagerAppOpsUidEnvironment {
    fn is_pending_top_uid(&self, uid: u32) -> bool {
        i32::try_from(uid)
            .map(|uid| self.authority.is_pending_top_uid(uid))
            .unwrap_or(false)
    }

    fn is_temp_allowlisted_for_fgs_while_in_use(&self, uid: u32) -> bool {
        i32::try_from(uid)
            .map(|uid| self.authority.is_temp_allowlisted_for_fgs_while_in_use(uid))
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::AppOpsActivityManagerQueue;
    use crate::native_activity_manager_runtime::uid_observer::UidObserverController;

    #[test]
    fn reads_pending_top_and_fgs_allowlist_from_the_activity_manager_owner() {
        let queue = AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap();
        let controller = UidObserverController::attach(queue.owner_handler());
        let authority = Arc::new(UidStateAuthority::new(controller.clone(), Default::default()));
        let environment = ActivityManagerAppOpsUidEnvironment::new(authority.clone());

        assert!(!environment.is_pending_top_uid(10_001));
        assert!(authority.add_pending_top(10_001, 123).unwrap());
        assert!(environment.is_pending_top_uid(10_001));
        let added = authority.pending_top_pid_time(10_001, 123);
        assert!(authority.delete_pending_top(10_001, added).unwrap());
        assert!(!environment.is_pending_top_uid(10_001));

        assert!(!environment.is_temp_allowlisted_for_fgs_while_in_use(10_001));
        authority.temp_allow_while_in_use_permission_in_fgs(10_001, 1_000);
        assert!(environment.is_temp_allowlisted_for_fgs_while_in_use(10_001));
        assert!(!environment.is_pending_top_uid(u32::MAX));
        controller.shutdown();
        queue.quit(false);
    }
}
