// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow, live User facts consumed by Storage's vold-reset replay.
//!
//! The types in this crate deliberately contain no Storage Binder or volume type.  They are the
//! UserManagerService half of `StorageManagerService.resetIfBootedAndConnected()`: the exact
//! `getUsers(true, true, true)` roster and the current `mUserStates` projection.  Storage remains
//! the owner of vold's unlocked-user history and of key-state reads.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_user_storage_reset_facts;

/// A generation of User's authoritative registry plus `mUserStates` projection.
///
/// A successful snapshot carries a non-zero value.  A consumer must use
/// [`UserStorageResetFactsSource::is_current`] immediately before issuing work derived from the
/// snapshot; a changed User record, removal state, profile property, or committed AMS lifecycle
/// state makes the previous snapshot stale.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UserStorageResetFactsGeneration {
    pub user_generation: u64,
}

/// Exact UserManagerInternal `mUserStates` state relevant to a Storage reset.
///
/// `NotStartedOrStopped` is Java's absent `SparseIntArray` entry (`STATE_NONE`).  API 34 removes
/// that entry at the stopped-user terminal callback, but an existing user that has never started
/// has the same observable state.  Consumers must therefore never turn this value, or mere
/// membership in `users`, into a vold `onUserStarted` call.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserStorageResetLifecycleState {
    NotStartedOrStopped,
    /// `UserState.STATE_BOOTING`; this is the existing UserController starting state.
    Starting,
    RunningLocked,
    Unlocking,
    Unlocked,
    Stopping,
    Shutdown,
}

impl UserStorageResetLifecycleState {
    /// Mechanical `UserManagerInternal.isUserRunning` result for this state.
    pub fn is_user_running(self) -> bool {
        !matches!(
            self,
            Self::NotStartedOrStopped | Self::Stopping | Self::Shutdown
        )
    }
}

/// The part of `UserManagerInternal.isUserUnlockingOrUnlocked` that User can state without
/// querying Storage.
///
/// API 34 delegates stopping/shutdown states to `StorageManager.isUserKeyUnlocked`; returning a
/// boolean in those states would manufacture a key fact.  The consumer must make that real
/// Storage-owned read only if its original call path reaches that branch.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserStorageResetUnlockState {
    Locked,
    Unlocking,
    Unlocked,
    StorageKeyStateRequired,
}

/// One exact `UserManager.getUsers()` entry plus its current lifecycle projection.
///
/// Every entry is an API-34 vold `onUserAdded(user_id, serial_number,
/// shares_storage_with_user_id)` candidate.  `shares_storage_with_user_id` is deliberately the
/// original signed vold argument: clone profiles carry their raw `profile_group_id`; every other
/// profile/user carries `-1`.  `media_shared_with_parent` is separate: it is the effective
/// UserProperties fact used by Storage's later volume lifecycle and is not inferred from clone
/// type.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UserStorageResetUserFact {
    pub user_id: u32,
    pub serial_number: i32,
    pub is_profile: bool,
    pub is_clone_profile: bool,
    /// Raw `UserInfo.profileGroupId`, including `NO_PROFILE_GROUP_ID` when applicable.
    pub profile_group_id: i32,
    pub media_shared_with_parent: bool,
    pub shares_storage_with_user_id: i32,
    pub lifecycle: UserStorageResetLifecycleState,
    pub unlock_state: UserStorageResetUnlockState,
    /// Mechanical `UserManagerInternal.isUserRunning` result, retained explicitly so a consumer
    /// does not infer it from roster membership.
    pub is_user_running: bool,
}

/// Complete, strictly ascending API-34 `UserManager.getUsers()` projection for one reset.
///
/// `users` excludes partial, removing/dying, and pre-created records.  A removed user is absent
/// from this roster after User's removal transition commits; the generation changes at both the
/// removal marking and metadata deletion boundaries, invalidating any earlier add candidate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserStorageResetFactsSnapshot {
    pub generation: UserStorageResetFactsGeneration,
    pub users: Vec<UserStorageResetUserFact>,
}

/// User-owned source for vold reset and later lifecycle consumers.
///
/// This source owns no observer list, worker, Storage handle, or copied registry.  Each call
/// reads User's existing registry and AMS-fed `mUserStates` projection.  Integration must attach
/// it once to the existing User/Storage composition and drive consumption from the original
/// UserController and Storage lifecycle boundaries; this source never posts a lifecycle event.
pub trait UserStorageResetFactsSource: Send + Sync + 'static {
    /// Original UserManagerInternal query under mUsersLock, including partial legacy users.
    /// This is the existing per-user field, not a reset/public-roster readiness projection.
    fn should_ignore_prepare_storage_errors(&self, user_id: i32) -> Result<bool, String>;

    /// System-server Storage read of UserManager.isMediaSharedWithParent for the volume user.
    /// Uses getUserDataLU visibility, not the filtered reset roster; absent users return false.
    fn is_media_shared_with_parent(&self, user_id: i32) -> Result<bool, String>;

    /// Separate, live getUserInfo projection used after the media-sharing read. None means
    /// absent/hidden UserInfo, not NO_PROFILE_GROUP_ID. No reset/AM-ready gate applies.
    fn storage_profile_group_id(&self, user_id: i32) -> Result<Option<i32>, String>;

    /// Returns one complete `UserManager.getUsers()` roster and its current User lifecycle facts.
    fn snapshot(&self) -> Result<UserStorageResetFactsSnapshot, String>;

    /// Re-derives the full User fact set and rejects stale, altered, or not-ready snapshots.
    ///
    /// `Ok(false)` is an ordinary concurrent User mutation/lifecycle transition. `Err` means the
    /// User authority is unavailable. There is no AM-ready gate on these AOSP reads. Neither
    /// result permits a consumer to continue a vold replay from the prior snapshot.
    fn is_current(&self, snapshot: &UserStorageResetFactsSnapshot) -> Result<bool, String>;
}
