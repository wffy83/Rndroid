// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppHibernationService.StatsPullAtomCallbackImpl for the two phase-500 registrations.
//! The callback runs on the service's existing scheduled executor. UserManager and AppHib state
//! remain separate live owners; neither list nor enabled flag is cached in StatsManager.

use native_framework::native_stats_event_types::{Builder, StatsEvent};
use native_framework::native_stats_manager::StatsPullAtomCallback;
use native_framework::native_context_impl::NativeContextUserManager;
use std::sync::Arc;

pub(in crate::native_app_hibernation_service) const USER_LEVEL_HIBERNATED_APPS: i32 = 10_107;
pub(in crate::native_app_hibernation_service) const GLOBAL_HIBERNATED_APPS: i32 = 10_109;
const PULL_SUCCESS: i32 = 0;
const PULL_SKIP: i32 = 1;
const MEGABYTE_IN_BYTES: i64 = 1_000_000;

/// `UserManager.getAliveUsers` and `isUserUnlockingOrUnlocked` at their original call sites.
pub(in crate::native_app_hibernation_service) trait PullUserSource: Send + Sync + 'static {
    fn alive_user_ids(&self) -> binder::Result<Vec<i32>>;
    fn is_user_unlocking_or_unlocked(&self, user_id: i32) -> binder::Result<bool>;
}

// `Context.getSystemService(UserManager.class)` returns this cached view. It owns the
// 32-entry PropertyInvalidatedCache for isUserUnlockingOrUnlocked; the User authority view is
// only its live loader and must not be called directly from the pull callback.
impl PullUserSource for NativeContextUserManager {
    fn alive_user_ids(&self) -> binder::Result<Vec<i32>> {
        NativeContextUserManager::alive_user_ids(self)
    }

    fn is_user_unlocking_or_unlocked(&self, user_id: i32) -> binder::Result<bool> {
        NativeContextUserManager::is_user_unlocking_or_unlocked(self, user_id)
    }
}

/// Reads the one AppHibernationService's live state and its original Binder-style query path.
pub(in crate::native_app_hibernation_service) trait PullStateSource: Send + Sync + 'static {
    /// Must call `getHibernatingPackagesForUser`, including its repeated user/visibility checks.
    fn hibernating_packages_for_user(&self, user_id: i32) -> binder::Result<Vec<String>>;
    /// Counts under the service's one mLock; use Java long wrapping for savedByte summation.
    fn global_hibernated_totals(&self) -> binder::Result<(i32, i64)>;
}

pub(in crate::native_app_hibernation_service) struct AppHibernationStatsPullCallback {
    // Context.getSystemService(UserManager.class) may have returned null during construction.
    // The original service retains that null and fails only when this pull reads the manager.
    users: Option<Arc<dyn PullUserSource>>,
    state: Arc<dyn PullStateSource>,
}

impl AppHibernationStatsPullCallback {
    pub fn new(users: Option<Arc<dyn PullUserSource>>, state: Arc<dyn PullStateSource>) -> Arc<Self> {
        Arc::new(Self { users, state })
    }
}

impl StatsPullAtomCallback for AppHibernationStatsPullCallback {
    fn on_pull_atom(&self, atom: i32, events: &mut Vec<StatsEvent>) -> binder::Result<i32> {
        if !crate::native_app_hibernation_service::phase500::is_service_enabled()
            && (atom == USER_LEVEL_HIBERNATED_APPS || atom == GLOBAL_HIBERNATED_APPS) {
            return Ok(PULL_SUCCESS);
        }
        match atom {
            USER_LEVEL_HIBERNATED_APPS => {
                let users = self.users.as_ref().ok_or_else(|| binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER,
                    Some("AppHibernationService.mUserManager is null")))?;
                // getAliveUsers is one ordered UserManager result. Each subsequent user-state
                // test and AppHib query remains separate to preserve live changes/races.
                for user_id in users.alive_user_ids()? {
                    if users.is_user_unlocking_or_unlocked(user_id)? {
                        let count = self.state.hibernating_packages_for_user(user_id)?.len();
                        let count = i32::try_from(count).map_err(|_| binder::Status::new_exception_str(
                            binder::ExceptionCode::ILLEGAL_STATE,
                            Some("AppHibernation user package count exceeds Java List.size")))?;
                        let mut builder = Builder::new_builder();
                        builder.set_atom_id(atom);
                        builder.write_int(count).write_int(user_id);
                        events.push(builder.build());
                    }
                }
            }
            GLOBAL_HIBERNATED_APPS => {
                let (count, saved_bytes) = self.state.global_hibernated_totals()?;
                let mut builder = Builder::new_builder();
                builder.set_atom_id(atom);
                builder.write_int(count).write_long(saved_bytes / MEGABYTE_IN_BYTES);
                events.push(builder.build());
            }
            _ => return Ok(PULL_SKIP),
        }
        Ok(PULL_SUCCESS)
    }
}
