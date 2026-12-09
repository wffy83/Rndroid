// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow, live User facts required by Package install transactions.
//!
//! This contract deliberately carries only UserManager's user/profile/restriction projection and
//! the Storage-owned key/CE facts that UserManager reads at its lifecycle boundary.  Permission
//! policy initialization remains a PermissionPolicy-owned input and is not represented here.

#![allow(missing_docs)]

#[cfg(not(native_services_image))]
extern crate self as native_user_package_install_user_facts;

/// The Package install target selected by the caller.
///
/// `AllUsers` is the API-34 `USER_ALL` expansion over UserManagerService's cached
/// `getUserIds()` projection.  `User` is an explicit install target from the cached
/// `getUserIdsIncludingPreCreated()` projection.  User validates membership but deliberately
/// leaves Package's install-mode and caller-policy decisions to Package.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageInstallUserTarget {
    AllUsers,
    User(u32),
}

/// The two owner generations observed while obtaining one install-user snapshot.
///
/// `user_generation` changes with a committed User registry/lifecycle projection.  The
/// `storage_generation` is supplied by Storage's one atomic key/CE snapshot.  Consumers that
/// span another owner commit can re-read this source and compare both values rather than retaining
/// a stale user list or lifecycle copy.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageInstallUserFactsGeneration {
    pub user_generation: u64,
    pub storage_generation: u64,
}

/// Storage-owned key facts for one User storage-reconciliation user.
///
/// Storage returns one complete, strictly ascending, duplicate-free projection for exactly the
/// supplied user IDs.  User never retains this vector after the caller's snapshot returns.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageInstallStorageUserFacts {
    pub user_id: u32,
    pub key_unlocked: bool,
    pub ce_storage_prepared: bool,
}

/// One atomic Storage projection consumed transiently by User's install facts source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallStorageFacts {
    pub generation: u64,
    pub users: Vec<PackageInstallStorageUserFacts>,
}

/// User-owned identity, profile, quiet-mode, and effective install-restriction facts.
///
/// `users` in [`PackageInstallUserFactsSnapshot`] contains the sorted union of the two supplied
/// UserManager cached ID arrays.  Membership in `valid_user_ids` or
/// `user_ids_including_pre_created` is determined from those arrays, rather than inferred from
/// these flags.  This retains the API-34 window in which a user being removed remains in
/// `getUserIds()` but has already become partial/removing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageInstallUserFact {
    pub user_id: u32,
    pub profile_parent_id: u32,
    pub is_profile: bool,
    pub is_managed_profile: bool,
    pub quiet_mode_enabled: bool,
    pub user_initialized: bool,
    pub user_enabled: bool,
    pub partial: bool,
    pub pre_created: bool,
    pub removing: bool,
    pub disallow_install_apps: bool,
    pub disallow_debugging_features: bool,
    pub disallow_install_unknown_sources: bool,
    pub disallow_install_unknown_sources_globally: bool,
}

/// User/AMS/Storage lifecycle facts for one valid user.
///
/// `unlocking_or_unlocked` intentionally may be true while `running` is false: API 34 asks
/// Storage for the key state while a user is stopping or shut down.  Consumers must not normalize
/// that state away.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PackageInstallUserLifecycleFact {
    pub user_id: u32,
    pub running: bool,
    pub unlocking_or_unlocked: bool,
    pub key_unlocked: bool,
    pub ce_storage_prepared: bool,
}

/// Complete live User projection needed by one Package install transaction.
///
/// A successful result is itself the readiness guarantee: User has crossed its publication and
/// activity-manager-ready boundaries, its effective restriction/profile state was readable, and
/// Storage supplied a complete key/CE projection.  Any unavailable owner, lock failure, invalid
/// projection, or concurrent User generation change is returned as an error for fail-closed
/// handling.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageInstallUserFactsSnapshot {
    pub generation: PackageInstallUserFactsGeneration,
    /// Exact API-34 `UserManagerService.getUserIds()` / Package valid-user projection.
    pub valid_user_ids: Vec<u32>,
    /// Exact API-34 `getUserIdsIncludingPreCreated()` projection used by Permission's USER_ALL
    /// reconciliation.
    pub user_ids_including_pre_created: Vec<u32>,
    /// User's storage-reconciliation IDs: partial/dying users excluded and pre-created users
    /// included, matching the existing User-owned storage reconciliation projection.
    pub storage_user_ids: Vec<u32>,
    /// The selected target: one included-pre-created user or the complete `valid_user_ids` array
    /// for USER_ALL.
    pub target_user_ids: Vec<u32>,
    /// Sorted union of `valid_user_ids` and `user_ids_including_pre_created`.
    pub users: Vec<PackageInstallUserFact>,
    /// One fact for each `storage_user_ids` entry in the same ascending order.  Its
    /// `running`/`unlocking_or_unlocked`/`key_unlocked` fields map directly to Storage's
    /// `replace_install_user_facts`; `ce_storage_prepared` remains Storage-owned readback.
    pub lifecycle: Vec<PackageInstallUserLifecycleFact>,
}

/// User-owned live source for Package install policy/lifecycle inputs.
///
/// The concrete implementation must not cache the returned vectors.  Permission combines the
/// included-pre-created user IDs with its independently-authoritative PermissionPolicy readiness;
/// Storage consumes the three lifecycle fields through its existing replacement API and retains
/// CE-prepared readiness itself.
pub trait PackageInstallUserFactsSource: Send + Sync + 'static {
    fn snapshot(
        &self,
        target: PackageInstallUserTarget,
    ) -> Result<PackageInstallUserFactsSnapshot, String>;
}
