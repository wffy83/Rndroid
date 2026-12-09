// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! UserManagerService registry and AOSP-ordered lifecycle transition plans.

use super::persistence::{LoadDiagnostic, PersistedUsers, UserStore, UserStoreError};
use super::types::*;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;

pub const USER_OPERATION_ERROR_UNKNOWN: i32 = 1;
pub const USER_OPERATION_ERROR_LOW_STORAGE: i32 = 5;
pub const USER_OPERATION_ERROR_MAX_USERS: i32 = 6;

pub const REMOVE_RESULT_REMOVED: i32 = 0;
pub const REMOVE_RESULT_DEFERRED: i32 = 1;
pub const REMOVE_RESULT_ALREADY_BEING_REMOVED: i32 = 2;
pub const REMOVE_RESULT_ERROR_UNKNOWN: i32 = -1;
pub const REMOVE_RESULT_ERROR_USER_RESTRICTION: i32 = -2;
pub const REMOVE_RESULT_ERROR_USER_NOT_FOUND: i32 = -3;
pub const REMOVE_RESULT_ERROR_SYSTEM_USER: i32 = -4;
pub const REMOVE_RESULT_ERROR_MAIN_USER_PERMANENT_ADMIN: i32 = -5;

/// The only lifecycle distinction consumed by
/// `UserManagerInternal.isUserUnlockingOrUnlocked`.
///
/// This is a lock-scoped projection of UserManagerService's `mUserStates`, not a second
/// lifecycle state machine.  `StoppingOrShutdown` must consult Storage's live key state after
/// User releases its registry lock, exactly as API 34 does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserUnlockingOrUnlockedState {
    Locked,
    UnlockingOrUnlocked,
    StoppingOrShutdown,
}

/// The distinct `UserManagerInternal.isUserUnlocked` projection of the same `mUserStates`.
/// `STATE_RUNNING_UNLOCKING` is not unlocked, while stopping/shutdown still consults Storage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserUnlockedState {
    Locked,
    Unlocked,
    StoppingOrShutdown,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeferredUserWrite {
    User(i32),
    UserList,
}

/// Effects emitted by User-owned metadata mutations and consumed by D03 after the User state
/// and its resilient file have been committed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UserMetadataEffect {
    DispatchUserInfoChanged(i32),
    DispatchProfileAdded { parent_id: i32, profile_id: i32 },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserMetadataTransition {
    pub changed: bool,
    pub effects: Vec<UserMetadataEffect>,
    pub diagnostics: Vec<LoadDiagnostic>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DefaultGuestRestrictionsTransition {
    pub guest_transitions: Vec<(i32, RestrictionTransition)>,
}

/// A replacement of DevicePolicy's complete global/local restriction projection.
///
/// `UserManagerService` does not receive one independent callback per effective user.  It first
/// replaces the complete `RestrictionsSet`, then asks the main Handler to reapply every running
/// user and directly reapplies the user IDs that were present in either the old or new local
/// set.  Keeping those phases explicit prevents a DevicePolicy client from flattening global
/// policy into a per-user base restriction or silently skipping AppOps propagation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePolicyRestrictionsTransition {
    /// Whether the persisted global/local policy facts changed.
    pub changed: bool,
    /// Mirrors `applyUserRestrictionsForAllUsersLR()`; the system-server main Handler obtains
    /// the running-user snapshot at dispatch time, not when the Binder transaction arrived.
    pub reapply_all_running_users: bool,
    /// Mirrors the subsequent `updatedUserIds` loop.  Duplicates are intentional: API 34 keeps
    /// an ID present in both the old and new local `RestrictionsSet` twice in this `IntArray`.
    pub direct_user_ids: Vec<i32>,
    /// The ordered direct `applyUserRestrictionsLR()` calls for `direct_user_ids`.  These are
    /// computed while the User restrictions state is still held, so the host must enqueue them
    /// in this order rather than recomputing a later, possibly different projection.
    pub direct_restriction_transitions: Vec<RestrictionTransition>,
}

/// One boot-time stale-user cleanup transaction.  The host executes `effects` in order and then
/// calls [`UserRegistry::commit_remove_metadata`].  It is deliberately distinct from normal
/// removal: AOSP's `cleanupPartialUsers()` and OTA pre-created cleanup do not notify AppOps,
/// ActivityManager, lifecycle listeners, or send `USER_REMOVED`.
#[derive(Clone, Debug, PartialEq)]
pub struct BootUserCleanup {
    pub user_id: i32,
    pub effects: Vec<RemoveEffect>,
}

/// Metadata work that follows a completed user-data cleanup.
///
/// `removeUserState()` removes any local DevicePolicy restriction for the user and, when one was
/// present, posts a running-user reapply.  It is a separate event rather than a direct callback:
/// querying AMS while the User restriction state is held would invert AOSP's lock ordering.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoveMetadataTransition {
    pub diagnostics: Vec<LoadDiagnostic>,
    pub reapply_all_running_users: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SeedAccountData {
    pub name: Option<String>,
    pub account_type: Option<String>,
    pub options: Option<PersistedNode>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RestrictionEffect {
    SetAppOpsUserRestrictions {
        user_id: i32,
        effective: RestrictionSet,
    },
    /// One `propagateUserRestrictionsLR` Runnable: apply restrictions, notify the current
    /// listener snapshot, then broadcast, without another main-loop dispatch between them.
    PropagateRestrictions {
        user_id: i32,
        current: RestrictionSet,
        previous: RestrictionSet,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RestrictionTransition {
    pub changed: bool,
    pub deferred_write: Option<DeferredUserWrite>,
    pub main_handler_effects: Vec<RestrictionEffect>,
}

pub const STORAGE_FLAG_DE: i32 = 0x1;
pub const STORAGE_FLAG_CE: i32 = 0x2;

/// Ordered UserManager lifecycle work consumed by the existing Package and Storage owners.
///
/// These are not background jobs: AMS invokes the User owner at its existing before-start and
/// before-unlock points, and the host invokes each owner synchronously in this order.
/// `ApplyRestrictions` then posts its contained callbacks onto User's existing main Handler,
/// matching `applyUserRestrictionsLR()` rather than performing cross-owner callbacks inline.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UserStorageLifecycleEffect {
    PrepareUserData {
        user_id: i32,
        serial_number: i32,
        storage_flags: i32,
    },
    ReconcilePackageAppData {
        user_id: i32,
        storage_flags: i32,
        migrate_apps_data: bool,
    },
    MarkCeStoragePrepared(i32),
    ApplyRestrictions(RestrictionTransition),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserStorageLifecycleTransition {
    pub user_id: i32,
    pub effects: Vec<UserStorageLifecycleEffect>,
}

/// The User facts passed to `UserDataPreparer.reconcileUsers`; partial and dying users are not
/// valid storage owners, while pre-created users remain valid exactly as in API 34.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ReconcileStorageUser {
    pub user_id: i32,
    pub serial_number: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreateRequest {
    pub name: Option<String>,
    pub user_type: String,
    pub flags: u32,
    pub parent_id: i32,
    pub pre_create: bool,
    /// `create*EvenWhenDisallowed` and pre-creation enter the AOSP unchecked path.
    pub override_restriction: bool,
    pub caller_user_id: i32,
    /// Result of `UserSystemPackageInstaller.getInstallablePackagesForUserType`.  `None` is the
    /// AOSP null contract: Package must initially install every eligible system package; a set is
    /// an enforced allowlist whose package names (not manifest names) Package intersects with
    /// `disallowed_packages`.
    pub user_type_installable_packages: Option<BTreeSet<String>>,
    pub disallowed_packages: Vec<String>,
    pub now_wall_millis: i64,
    pub build_fingerprint: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum CreateEffect {
    CreateStorageKey {
        user_id: i32,
        serial_number: i32,
        ephemeral: bool,
    },
    PrepareDeviceEncryptedStorage {
        user_id: i32,
        serial_number: i32,
        storage_flags: i32,
    },
    CreateLockSettingsUser {
        user_id: i32,
        serial_number: i32,
    },
    CreatePackageUser {
        user_id: i32,
        user_type: String,
        user_type_installable_packages: Option<BTreeSet<String>>,
        disallowed_packages: Vec<String>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum PostCreateEffect {
    PackageUserCreated {
        user_id: i32,
        converted_from_pre_created: bool,
    },
    PutDefaultSystemSetting {
        user_id: i32,
        name: String,
        value: String,
    },
    PutDefaultSecureSetting {
        user_id: i32,
        name: String,
        value: String,
    },
    AddDefaultCrossProfileIntentFilter {
        source_user_id: i32,
        target_user_id: i32,
        filter: IntentFilter,
        flags: u32,
    },
    StartPreCreatedUser(i32),
    DispatchUserAdded(UserRecord),
    NotifyVoiceInteractionPreCreatedConversion(i32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct CreateTransition {
    pub user: UserRecord,
    pub converted_from_pre_created: bool,
    pub effects: Vec<CreateEffect>,
    pub immediate_post_create_effects: Vec<PostCreateEffect>,
    pub diagnostics: Vec<LoadDiagnostic>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PreparedCreate {
    request: CreateRequest,
    details: UserTypeDetails,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CreatePreflight {
    /// A compatible initialized pre-created user was converted before DeviceStorageMonitor is
    /// queried, exactly as in API 34.
    Converted(CreateTransition),
    /// The service must query DeviceStorageMonitor with no Package lock held, then enter the
    /// Package-before-User critical section through `begin_create_after_storage_check`.
    Pending(PreparedCreate),
}

#[derive(Clone, Debug, PartialEq)]
pub enum RemoveEffect {
    RemoveAppOpsUser(i32),
    DispatchProfileRemoved {
        parent_id: i32,
        profile_id: i32,
        user_type: String,
    },
    StopUser {
        user_id: i32,
        force: bool,
    },
    NotifyActivityTaskManagerUserStopped(i32),
    NotifyLifecycleListeners {
        user: Option<UserRecord>,
    },
    /// D03 sends the ordered USER_REMOVED broadcast.  Its completion callback creates exactly
    /// AOSP's one transient cleanup thread and then asks User for the cleanup transition below.
    BroadcastUserRemovedThenStartCleanupThread(i32),
    NotifyActivityManagerUserRemoved(i32),
    RemoveLockSettingsUser(i32),
    DestroyStorageKey(i32),
    CleanupPackageUser(i32),
    DestroyUserData {
        user_id: i32,
        storage_flags: i32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct RemoveTransition {
    pub result: i32,
    pub effects: Vec<RemoveEffect>,
    pub diagnostics: Vec<LoadDiagnostic>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RemoveWhenPossiblePlan {
    /// The service must execute each single-user removal in this exact order and interleave that
    /// user's persisted partial marker with its AppOps/profile/stop effects.
    Immediate { removal_order: Vec<i32> },
    /// Validation failed or the current/target user was marked ephemeral for deferred removal.
    Complete(RemoveTransition),
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub enum UserRegistryError {
    Store(String),
    ProductConfig(super::product_config::UserProductConfigLoadError),
    InvalidUserType(String),
    InconsistentFlags(u32),
    UserOperation { code: i32, message: String },
    UnknownUser(i32),
    InvalidRestriction(String),
    PendingCreationRequired(i32),
}

impl fmt::Display for UserRegistryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(error) => write!(formatter, "User store failed: {error}"),
            Self::ProductConfig(error) => error.fmt(formatter),
            Self::InvalidUserType(user_type) => write!(formatter, "invalid user type {user_type}"),
            Self::InconsistentFlags(flags) => {
                write!(formatter, "inconsistent user flags {flags:#x}")
            }
            Self::UserOperation { code, message } => {
                write!(formatter, "user operation {code} failed: {message}")
            }
            Self::UnknownUser(user_id) => write!(formatter, "unknown user {user_id}"),
            Self::InvalidRestriction(restriction) => {
                write!(formatter, "invalid user restriction {restriction}")
            }
            Self::PendingCreationRequired(user_id) => {
                write!(formatter, "user {user_id} is not a pending creation")
            }
        }
    }
}

impl std::error::Error for UserRegistryError {}

impl From<UserStoreError> for UserRegistryError {
    fn from(error: UserStoreError) -> Self {
        match error {
            UserStoreError::Storage(error) => Self::Store(error),
            UserStoreError::ProductConfig(error) => Self::ProductConfig(error),
        }
    }
}

/// User authority registry.  The service owns the outer Package-before-User lock order; this
/// value is never shared directly across owner boundaries.
pub struct UserRegistry {
    store: UserStore,
    config: UserProductConfig,
    state: PersistedUsers,
    /// `mDevicePolicyUserRestrictions[USER_ALL]`.  It is deliberately one User-owner fact,
    /// rather than a copy baked into each user record.
    device_policy_global_restrictions: RestrictionSet,
    /// `mDevicePolicyUserRestrictions` entries other than `USER_ALL`.  Per-user XML contains a
    /// persistence projection of this map; it is not the authority while system_server is alive.
    device_policy_local_restrictions: BTreeMap<i32, RestrictionSet>,
    /// API-34 `mUserIds`.  This is refreshed only at `updateUserIds()` call sites; in particular,
    /// beginning removal marks the record partial without removing its ID from this projection.
    user_ids: Vec<i32>,
    /// API-34 `mUserIdsIncludingPreCreated`, refreshed atomically with `user_ids`.
    user_ids_including_pre_created: Vec<i32>,
    removing_user_ids: BTreeSet<i32>,
    recently_removed_ids: VecDeque<i32>,
    user_states: BTreeMap<i32, i32>,
    applied_restrictions: BTreeMap<i32, RestrictionSet>,
    boot_user_id: i32,
    /// API-34 `UserManagerService.mIsDeviceManaged`; volatile and guarded by the User registry
    /// lock, never persisted in User XML.
    is_device_managed: bool,
    /// API-34 `UserManagerService.mIsUserManaged`; populated by `Owners.load()` and subsequent
    /// owner mutations through `UserManagerInternal`.
    is_user_managed: BTreeMap<i32, bool>,
}

impl UserRegistry {
    pub fn open(
        store: UserStore,
        config: UserProductConfig,
    ) -> Result<(Self, Vec<LoadDiagnostic>), UserRegistryError> {
        let (mut state, mut diagnostics) = store.load_or_initialize(&config)?;
        // AOSP keeps DevicePolicy restrictions in a `RestrictionsSet` independent of UserData.
        // The XML writer projects the same global set into every user file; the parser accepts
        // current per-user tags as well as the API-34 legacy tag.  SparseArray load order is
        // ascending user ID, so the last current global projection wins if a damaged store
        // contains conflicting copies.
        let mut device_policy_global_restrictions = RestrictionSet::new();
        let mut device_policy_local_restrictions = BTreeMap::new();
        for user in state.users.values() {
            if user.device_policy_global_restrictions_present {
                device_policy_global_restrictions = user.device_policy_global_restrictions.clone();
            }
            if !user.device_policy_local_restrictions.is_empty() {
                device_policy_local_restrictions
                    .insert(user.id, user.device_policy_local_restrictions.clone());
            }
        }
        for user in state.users.values_mut() {
            user.device_policy_global_restrictions = device_policy_global_restrictions.clone();
            user.device_policy_local_restrictions = device_policy_local_restrictions
                .get(&user.id)
                .cloned()
                .unwrap_or_default();
            user.device_policy_local_restrictions_present = false;
            user.device_policy_global_restrictions_present = false;
        }
        let mut registry = Self {
            store,
            config,
            state,
            device_policy_global_restrictions,
            device_policy_local_restrictions,
            user_ids: Vec::new(),
            user_ids_including_pre_created: Vec::new(),
            removing_user_ids: BTreeSet::new(),
            recently_removed_ids: VecDeque::new(),
            user_states: BTreeMap::from([(USER_SYSTEM, 0)]),
            applied_restrictions: BTreeMap::new(),
            boot_user_id: USER_NULL,
            is_device_managed: false,
            is_user_managed: BTreeMap::new(),
        };
        // readUserListLP updates User IDs and the shared UserPackage cache before upgrade.
        // Fallback also reaches updateUserIds, without the upgrade pass.
        registry.update_user_ids();
        // readUserListLP returns directly after fallbackToSingleUserLP; it does not read the
        // version again or run upgradeUserTypesLU on freshly initialized state.
        if !diagnostics.iter().any(|entry| matches!(entry, LoadDiagnostic::FallbackToSingleUser)) {
            diagnostics.extend(registry.upgrade_if_necessary()?);
        }
        if registry.config.device_initial_sdk >= 33 {
            for user in registry.state.users.values_mut() {
                user.ignore_prepare_storage_errors = false;
            }
        }
        Ok((registry, diagnostics))
    }

    pub fn config(&self) -> &UserProductConfig {
        &self.config
    }

    pub fn user(&self, user_id: i32) -> Option<&UserRecord> {
        self.state.users.get(&user_id)
    }

    pub fn users(&self) -> impl Iterator<Item = &UserRecord> {
        self.state.users.values()
    }

    /// `getUserDataLU`: a partial user is hidden unless it is already being removed.
    pub fn user_info(&self, user_id: i32) -> Option<&UserRecord> {
        let user = self.state.users.get(&user_id)?;
        if user.partial && !self.removing_user_ids.contains(&user_id) {
            None
        } else {
            Some(user)
        }
    }

    pub fn get_users(
        &self,
        exclude_partial: bool,
        exclude_dying: bool,
        exclude_pre_created: bool,
    ) -> Vec<UserRecord> {
        self.state
            .users
            .values()
            .filter(|user| {
                (!exclude_partial || !user.partial)
                    && (!exclude_dying || !self.removing_user_ids.contains(&user.id))
                    && (!exclude_pre_created || !user.pre_created)
            })
            .cloned()
            .collect()
    }

    pub fn primary_user(&self) -> Option<&UserRecord> {
        self.state.users.values().find(|user| {
            user.flags & FLAG_PRIMARY != 0 && !self.removing_user_ids.contains(&user.id)
        })
    }

    pub fn main_user_id(&self) -> i32 {
        self.state
            .users
            .values()
            .find(|user| user.is_main() && !self.removing_user_ids.contains(&user.id))
            .map(|user| user.id)
            .unwrap_or(USER_NULL)
    }

    pub fn previous_full_user_to_enter_foreground(&self, current_user_id: i32) -> i32 {
        self.state
            .users
            .values()
            .filter(|user| {
                user.id != current_user_id
                    && user.is_full()
                    && !user.partial
                    && !self.removing_user_ids.contains(&user.id)
            })
            // SparseArray iteration is ascending user ID and AOSP only replaces on `>`.
            .max_by_key(|user| (user.last_entered_foreground_time_millis, -user.id))
            .filter(|user| user.last_entered_foreground_time_millis > 0)
            .map(|user| user.id)
            .unwrap_or(USER_NULL)
    }

    pub fn profile_parent(&self, user_id: i32) -> Option<&UserRecord> {
        let profile = self.user_info(user_id)?;
        if profile.profile_group_id == user_id || profile.profile_group_id == USER_NULL {
            None
        } else {
            self.user_info(profile.profile_group_id)
        }
    }

    pub fn profile_parent_id(&self, user_id: i32) -> i32 {
        self.profile_parent(user_id)
            .map(|parent| parent.id)
            .unwrap_or(user_id)
    }

    pub fn is_same_profile_group(&self, user_id: i32, other_user_id: i32) -> bool {
        if user_id == other_user_id {
            return true;
        }
        let Some(user) = self.user_info(user_id) else {
            return false;
        };
        let Some(other) = self.user_info(other_user_id) else {
            return false;
        };
        user.profile_group_id != USER_NULL
            && other.profile_group_id != USER_NULL
            && user.profile_group_id == other.profile_group_id
    }

    pub fn serial_number(&self, user_id: i32) -> i32 {
        self.user_info(user_id)
            .map(|user| user.serial_number)
            .unwrap_or(-1)
    }

    pub fn user_handle_for_serial(&self, serial_number: i32) -> i32 {
        self.user_ids()
            .into_iter()
            .find(|user_id| self.serial_number(*user_id) == serial_number)
            .unwrap_or(-1)
    }

    pub fn user_type_enabled(&self, user_type: &str) -> bool {
        self.config
            .user_types
            .get(user_type)
            .map(|details| details.enabled || self.config.is_creation_override_enabled())
            .unwrap_or(false)
    }

    /// Exact `isUserTypeEligibleForPreCreation` query used by the Binder pre-create entry before
    /// it enters the unchecked allocator.
    pub fn user_type_eligible_for_pre_creation(&self, user_type: &str) -> bool {
        self.config
            .user_types
            .get(user_type)
            .map(eligible_for_pre_creation)
            .unwrap_or(false)
    }

    /// Default `UserInfo` flags used by API 34's flag-less `preCreateUserWithThrow` boundary.
    pub fn user_type_default_flags(&self, user_type: &str) -> Option<u32> {
        self.config
            .user_types
            .get(user_type)
            .map(UserTypeDetails::default_flags)
    }

    /// API-34's public `canAddMoreUsersOfType` only applies the per-type ceiling.
    pub fn can_add_more_users_of_type(&self, user_type: &str) -> bool {
        let Some(details) = self.config.user_types.get(user_type) else {
            return false;
        };
        if !self.user_type_enabled(user_type) {
            return false;
        }
        details
            .max_allowed
            .map(|max| {
                self.number_of_users_of_type(user_type) < max
                    || self.config.is_creation_override_enabled()
            })
            .unwrap_or(true)
    }

    pub fn remaining_creatable_user_count(&self, user_type: &str) -> usize {
        let Some(details) = self.config.user_types.get(user_type) else {
            return 0;
        };
        if !self.user_type_enabled(user_type) {
            return 0;
        }
        let user_count = self.alive_users_excluding_guests();
        let mut remaining = if user_type == USER_TYPE_FULL_GUEST || user_type == USER_TYPE_FULL_DEMO
        {
            usize::MAX
        } else {
            self.config.max_supported_users.saturating_sub(user_count)
        };
        if user_type == USER_TYPE_PROFILE_MANAGED {
            if !self.config.managed_users_feature {
                return 0;
            }
            if remaining == 0 && user_count == 1 {
                remaining = 1;
            }
        }
        if let Some(max) = details.max_allowed {
            remaining = remaining.min(max.saturating_sub(self.number_of_users_of_type(user_type)));
        }
        remaining
    }

    pub fn remaining_creatable_profile_count(
        &self,
        user_type: &str,
        parent_id: i32,
        allowed_to_remove_one: bool,
    ) -> usize {
        let Some(details) = self.config.user_types.get(user_type) else {
            return 0;
        };
        if !self.user_type_enabled(user_type)
            || (user_type == USER_TYPE_PROFILE_MANAGED && !self.config.managed_users_feature)
        {
            return 0;
        }
        let Some(parent) = self.user_info(parent_id) else {
            return 0;
        };
        if !parent.can_have_profile() {
            return 0;
        }
        let profile_count = self
            .profile_ids_of_type(parent_id, Some(user_type), false)
            .len();
        let removed = usize::from(allowed_to_remove_one && profile_count > 0);
        let users_after_removing = self.alive_users_excluding_guests().saturating_sub(removed);
        let mut remaining = self
            .config
            .max_supported_users
            .saturating_sub(users_after_removing);
        if remaining == 0 && user_type == USER_TYPE_PROFILE_MANAGED && users_after_removing == 1 {
            remaining = 1;
        }
        if let Some(max) = self.config.max_users_of_type_per_parent(details) {
            remaining = remaining.min(max.saturating_sub(profile_count.saturating_sub(removed)));
        }
        if let Some(max) = details.max_allowed {
            remaining = remaining.min(
                max.saturating_sub(
                    self.number_of_users_of_type(user_type)
                        .saturating_sub(removed),
                ),
            );
        }
        remaining
    }

    pub fn guest_users(&self) -> Vec<&UserRecord> {
        self.state
            .users
            .values()
            .filter(|user| {
                user.is_guest()
                    && !user.guest_to_remove
                    && !user.pre_created
                    && !self.removing_user_ids.contains(&user.id)
            })
            .collect()
    }

    pub fn default_guest_restrictions(&self) -> RestrictionSet {
        self.state.guest_restrictions.clone()
    }

    /// Cached UserManager IDs.  `updateUserIds()` excludes partial and pre-created users but not
    /// merely disabled users; beginning removal deliberately does not refresh this cache.
    pub fn user_ids(&self) -> Vec<i32> {
        self.user_ids.clone()
    }

    /// Applies the complete `Owners` projection under the same lock used by all User records.
    pub fn set_device_and_profile_owner_users(
        &mut self,
        device_managed: bool,
        profile_owner_user_ids: &BTreeSet<i32>,
    ) {
        self.is_device_managed = device_managed;
        self.is_user_managed.clear();
        for user_id in &self.user_ids {
            self.is_user_managed
                .insert(*user_id, profile_owner_user_ids.contains(user_id));
        }
    }

    /// Returns `UserManagerInternal.isDeviceManaged()` from the volatile owner mirror.
    pub fn is_device_managed(&self) -> bool {
        self.is_device_managed
    }

    /// Returns `UserManagerInternal.isUserManaged()` from the volatile owner mirror.
    pub fn is_user_managed(&self, user_id: i32) -> bool {
        self.is_user_managed.get(&user_id).copied().unwrap_or(false)
    }

    pub fn user_ids_including_pre_created(&self) -> Vec<i32> {
        self.user_ids_including_pre_created.clone()
    }

    /// Original updateUserIds: both ID fields and Framework UserPackage are updated under the
    /// same User registry write lock (or during private construction). No Package IPC/projection.
    fn update_user_ids(&mut self) {
        self.user_ids = self
            .state
            .users
            .values()
            .filter(|user| !user.partial && !user.pre_created)
            .map(|user| user.id)
            .collect();
        self.user_ids_including_pre_created = self
            .state
            .users
            .values()
            .filter(|user| !user.partial)
            .map(|user| user.id)
            .collect();
        native_framework::native_user_package::set_valid_user_ids(&self.user_ids);
    }

    /// Exact `UserManager.getUsers(excludeDying = true)` projection consumed by AppOps USER_ALL
    /// expansion.  This is intentionally distinct from `UserManagerInternal.getUserIds()`.
    pub fn live_user_ids(&self) -> Vec<i32> {
        self.state
            .users
            .values()
            .filter(|user| {
                !user.partial && !user.pre_created && !self.removing_user_ids.contains(&user.id)
            })
            .map(|user| user.id)
            .collect()
    }

    /// Mirrors `UserManagerInternal.isUserRunning` from its `mUserStates` projection.  This is
    /// intentionally separate from `live_user_ids()`: a valid, non-removing user can be stopped,
    /// while a stopping/shutdown user retains a UserState entry but is not running.
    pub fn is_user_running(&self, user_id: i32) -> bool {
        let state = self.user_states.get(&user_id).copied().unwrap_or(-1);
        state != -1 && !matches!(state, 4 | 5)
    }

    /// Returns the raw API-34 `mUserStates` value, or `None` for `STATE_NONE`.
    ///
    /// This remains an internal User-owner read over the existing map.  Callers that need a
    /// cross-owner projection must use the service's typed source so they also receive the
    /// corresponding registry generation and readiness gate.
    pub fn user_lifecycle_state(&self, user_id: i32) -> Option<i32> {
        self.user_states.get(&user_id).copied()
    }

    /// Returns whether removal has reached UserManagerService's independent
    /// `mRemovingUserIds` projection.  `getUserIds()` deliberately does not use this predicate,
    /// so a just-removing user can still be present in that cached array.
    pub fn is_user_removing(&self, user_id: i32) -> bool {
        self.removing_user_ids.contains(&user_id)
    }

    /// `systemReady()` marks non-system ephemeral users for removal without writing metadata.
    ///
    /// The partial/disabled marker is intentionally only in memory here.  A process crash before
    /// `PHASE_ACTIVITY_MANAGER_READY` leaves the on-disk user as it was, exactly like
    /// `markEphemeralUsersForRemoval()`; the next boot repeats this pass before cleanup.
    pub fn mark_ephemeral_users_for_removal(&mut self) -> Vec<i32> {
        let user_ids: Vec<i32> = self
            .state
            .users
            .values()
            .filter(|user| user.id != USER_SYSTEM && user.is_ephemeral() && !user.pre_created)
            .map(|user| user.id)
            .collect();
        for user_id in &user_ids {
            self.add_removing_user_id(*user_id);
            if let Some(user) = self.state.users.get_mut(user_id) {
                user.partial = true;
                user.flags |= FLAG_DISABLED;
            }
        }
        user_ids
    }

    /// Starts the `PHASE_ACTIVITY_MANAGER_READY` cleanup of partial and expired-guest users.
    ///
    /// Each returned plan must run its four storage/package effects and then be committed with
    /// [`Self::commit_remove_metadata`] before any subsequent pre-created-user OTA cleanup.  No
    /// AppOps removal, ActivityManager notification, lifecycle listener, or `USER_REMOVED`
    /// broadcast belongs to this boot-recovery path.
    pub fn begin_cleanup_partial_users(&mut self) -> Vec<BootUserCleanup> {
        let user_ids: Vec<i32> = self
            .state
            .users
            .values()
            .filter(|user| user.id != USER_SYSTEM && (user.partial || user.guest_to_remove))
            .map(|user| user.id)
            .collect();
        for user_id in &user_ids {
            if !self.removing_user_ids.contains(user_id) {
                self.add_removing_user_id(*user_id);
            }
            if let Some(user) = self.state.users.get_mut(user_id) {
                user.partial = true;
            }
        }
        self.boot_cleanup_plans(user_ids)
    }

    /// Starts the OTA-only `cleanupPreCreatedUsers()` pass.
    ///
    /// The caller invokes this after fully committing [`Self::begin_cleanup_partial_users`], as
    /// the Java implementation has already removed any overlapping partial record by then.
    pub fn begin_cleanup_pre_created_users(&mut self) -> Vec<BootUserCleanup> {
        let user_ids: Vec<i32> = self
            .state
            .users
            .values()
            .filter(|user| user.pre_created)
            .map(|user| user.id)
            .collect();
        for user_id in &user_ids {
            self.add_removing_user_id(*user_id);
            if let Some(user) = self.state.users.get_mut(user_id) {
                user.flags |= FLAG_DISABLED;
                user.partial = true;
            }
        }
        self.boot_cleanup_plans(user_ids)
    }

    pub fn profile_ids(&self, user_id: i32, enabled_only: bool) -> Vec<i32> {
        self.profile_ids_of_type(user_id, None, enabled_only)
    }

    /// Original hasProfile scans all mUsers records, without getProfileIds' filters.
    pub fn has_profile(&self, user_id: i32) -> Result<bool, UserRegistryError> {
        let anchor = self.user_info(user_id);
        for profile in self.state.users.values() {
            if profile.id == user_id { continue; }
            let anchor = anchor.ok_or(UserRegistryError::UnknownUser(user_id))?;
            if anchor.profile_group_id != USER_NULL && anchor.profile_group_id == profile.profile_group_id {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub fn profile_ids_of_type(
        &self,
        user_id: i32,
        user_type: Option<&str>,
        enabled_only: bool,
    ) -> Vec<i32> {
        let Some(anchor) = self.state.users.get(&user_id) else {
            return Vec::new();
        };
        if anchor.partial && !self.removing_user_ids.contains(&user_id) {
            return Vec::new();
        }
        self.state
            .users
            .values()
            .filter(|user| {
                !user.partial
                    && !self.removing_user_ids.contains(&user.id)
                    && (!enabled_only || user.is_enabled())
                    && user_type.map(|kind| kind == user.user_type).unwrap_or(true)
                    && (user.id == user_id
                        || (anchor.profile_group_id != USER_NULL
                            && anchor.profile_group_id == user.profile_group_id))
            })
            .map(|user| user.id)
            .collect()
    }

    /// LocalService's getEffectiveUserRestrictions has no userExists preflight.
    /// A missing base-user Bundle is empty, while the SAME per-user and global
    /// DPMS restrictions are still unioned, without another restriction cache.
    pub fn effective_restrictions_for_local_service(&self, user_id: i32) -> RestrictionSet {
        self.state.users.get(&user_id).into_iter()
            .flat_map(|user| user.base_restrictions.iter())
            .chain(self.device_policy_local_restrictions.get(&user_id).into_iter().flatten())
            .chain(self.device_policy_global_restrictions.iter())
            .cloned().collect()
    }

    pub fn effective_restrictions(&self, user_id: i32) -> RestrictionSet {
        let Some(user) = self.state.users.get(&user_id) else {
            return RestrictionSet::new();
        };
        user.base_restrictions
            .iter()
            .chain(
                self.device_policy_local_restrictions
                    .get(&user_id)
                    .into_iter()
                    .flatten(),
            )
            .chain(self.device_policy_global_restrictions.iter())
            .cloned()
            .collect()
    }

    /// Replaces the complete DevicePolicy global/local restriction projection.
    ///
    /// This is the User-owner half of
    /// `setDevicePolicyUserRestrictionsInner(originatingUserId, global, local, ...)`: an empty
    /// bundle is absent from `RestrictionsSet`, prior local IDs are deliberately retained before
    /// new local IDs are appended, and every non-`USER_ALL` entry is re-applied in that exact
    /// order.  The host must first enqueue the returned running-user reapply event on the
    /// system_server main Handler, then enqueue `direct_restriction_transitions` in sequence.
    pub fn replace_device_policy_user_restrictions(
        &mut self,
        global: RestrictionSet,
        local: BTreeMap<i32, RestrictionSet>,
    ) -> DevicePolicyRestrictionsTransition {
        // `RestrictionsSet` stores only non-empty bundles.  Its public Java type can technically
        // carry USER_ALL in `local`; API 34 applies that entry after `global`, so preserve that
        // unusual but observable ordering instead of silently merging it.
        let mut local: BTreeMap<i32, RestrictionSet> = local
            .into_iter()
            .filter(|(_, restrictions)| !restrictions.is_empty())
            .collect();
        let global = local.remove(&USER_ALL).unwrap_or(global);

        let mut direct_user_ids: Vec<i32> = self
            .device_policy_local_restrictions
            .keys()
            .copied()
            .collect();
        let changed = self.device_policy_global_restrictions != global
            || self.device_policy_local_restrictions != local;
        self.device_policy_global_restrictions = global;
        self.device_policy_local_restrictions = local;

        let user_ids: Vec<i32> = self.state.users.keys().copied().collect();
        for user_id in user_ids {
            self.sync_device_policy_restrictions_for_user(user_id);
        }

        direct_user_ids.extend(self.device_policy_local_restrictions.keys().copied());
        let direct_restriction_transitions = direct_user_ids
            .iter()
            .copied()
            .filter(|user_id| *user_id != USER_ALL)
            .map(|user_id| self.reapply_user_restrictions(user_id))
            .collect();
        DevicePolicyRestrictionsTransition {
            changed,
            reapply_all_running_users: true,
            direct_user_ids,
            direct_restriction_transitions,
        }
    }

    /// Recomputes and propagates an already-existing restriction source for one user.
    ///
    /// This is `applyUserRestrictionsLR(userId)`: even an unchanged effective set posts the
    /// AppOps projection, but does not schedule a per-user XML write: newBaseRestrictions is null
    /// in this path. Persistence belongs to the operation that changes a restriction source.
    /// It intentionally accepts an ID
    /// that no longer has a UserRecord, because the Java path can receive a stale local-policy ID
    /// while cleanup races the Handler; the resulting empty AppOps projection remains observable.
    pub fn reapply_user_restrictions(&mut self, user_id: i32) -> RestrictionTransition {
        let previous = self
            .applied_restrictions
            .get(&user_id)
            .cloned()
            .unwrap_or_default();
        let current = self.effective_restrictions(user_id);
        let changed = current != previous;
        self.applied_restrictions.insert(user_id, current.clone());
        RestrictionTransition {
            changed,
            deferred_write: None,
            main_handler_effects: restriction_effects(user_id, &current, &previous),
        }
    }

    /// `UserManagerService.onBeforeStartUser`: prepare DE, reconcile Package app data, then
    /// apply non-system-user restrictions.  `package_build_fingerprint` is PackagePartitions'
    /// current fingerprint and is compared before any storage call, as in API 34.
    pub fn before_start_user(
        &mut self,
        user_id: i32,
        package_build_fingerprint: &str,
    ) -> Option<UserStorageLifecycleTransition> {
        let user = self.user_info(user_id)?.clone();
        let migrate_apps_data =
            user.last_logged_in_fingerprint.as_deref() != Some(package_build_fingerprint);
        let mut effects = vec![
            UserStorageLifecycleEffect::PrepareUserData {
                user_id,
                serial_number: user.serial_number,
                storage_flags: STORAGE_FLAG_DE,
            },
            UserStorageLifecycleEffect::ReconcilePackageAppData {
                user_id,
                storage_flags: STORAGE_FLAG_DE,
                migrate_apps_data,
            },
        ];
        if user_id != USER_SYSTEM {
            effects.push(UserStorageLifecycleEffect::ApplyRestrictions(
                self.reapply_user_restrictions(user_id),
            ));
        }
        Some(UserStorageLifecycleTransition { user_id, effects })
    }

    /// `UserManagerService.onBeforeUnlockUser`: prepare CE, publish CE readiness, then reconcile
    /// Package CE app data.  It intentionally does not reapply restrictions.
    pub fn before_unlock_user(
        &self,
        user_id: i32,
        package_build_fingerprint: &str,
    ) -> Option<UserStorageLifecycleTransition> {
        let user = self.user_info(user_id)?;
        let migrate_apps_data =
            user.last_logged_in_fingerprint.as_deref() != Some(package_build_fingerprint);
        Some(UserStorageLifecycleTransition {
            user_id,
            effects: vec![
                UserStorageLifecycleEffect::PrepareUserData {
                    user_id,
                    serial_number: user.serial_number,
                    storage_flags: STORAGE_FLAG_CE,
                },
                UserStorageLifecycleEffect::MarkCeStoragePrepared(user_id),
                UserStorageLifecycleEffect::ReconcilePackageAppData {
                    user_id,
                    storage_flags: STORAGE_FLAG_CE,
                    migrate_apps_data,
                },
            ],
        })
    }

    /// User's narrow valid-user snapshot for storage-volume reconciliation.
    pub fn reconcile_storage_users(&self) -> Vec<ReconcileStorageUser> {
        self.get_users(
            /* exclude_partial= */ true, /* exclude_dying= */ true,
            /* exclude_pre_created= */ false,
        )
        .into_iter()
        .map(|user| ReconcileStorageUser {
            user_id: user.id,
            serial_number: user.serial_number,
        })
        .collect()
    }

    pub fn set_base_restriction(
        &mut self,
        user_id: i32,
        restriction: &str,
        value: bool,
    ) -> Result<RestrictionTransition, UserRegistryError> {
        if !is_valid_restriction(restriction) {
            return Err(UserRegistryError::InvalidRestriction(restriction.into()));
        }
        if !self.user_ids().contains(&user_id) {
            return Ok(RestrictionTransition {
                changed: false,
                deferred_write: None,
                main_handler_effects: Vec::new(),
            });
        }
        let previous = self
            .applied_restrictions
            .get(&user_id)
            .cloned()
            .unwrap_or_default();
        let user = self
            .state
            .users
            .get_mut(&user_id)
            .ok_or(UserRegistryError::UnknownUser(user_id))?;
        let changed = if value {
            user.base_restrictions.insert(restriction.into())
        } else {
            user.base_restrictions.remove(restriction)
        };
        let current = self.effective_restrictions(user_id);
        self.applied_restrictions.insert(user_id, current.clone());
        let main_handler_effects = restriction_effects(user_id, &current, &previous);
        Ok(RestrictionTransition {
            changed,
            deferred_write: changed.then_some(DeferredUserWrite::User(user_id)),
            main_handler_effects,
        })
    }

    /// First half of `setDefaultGuestRestrictions`.  The caller must enqueue each returned
    /// restriction transition in order, then call [`Self::persist_default_guest_restrictions`].
    pub fn begin_set_default_guest_restrictions(
        &mut self,
        restrictions: RestrictionSet,
    ) -> DefaultGuestRestrictionsTransition {
        self.state.guest_restrictions = restrictions.clone();
        let guest_ids: Vec<i32> = self.guest_users().into_iter().map(|user| user.id).collect();
        let mut guest_transitions = Vec::with_capacity(guest_ids.len());
        for user_id in guest_ids {
            let previous = self
                .applied_restrictions
                .get(&user_id)
                .cloned()
                .unwrap_or_default();
            let changed = self
                .state
                .users
                .get_mut(&user_id)
                .map(|user| {
                    if user.base_restrictions == restrictions {
                        false
                    } else {
                        user.base_restrictions = restrictions.clone();
                        true
                    }
                })
                .unwrap_or(false);
            let current = self.effective_restrictions(user_id);
            self.applied_restrictions.insert(user_id, current.clone());
            guest_transitions.push((
                user_id,
                RestrictionTransition {
                    changed,
                    deferred_write: changed.then_some(DeferredUserWrite::User(user_id)),
                    main_handler_effects: restriction_effects(user_id, &current, &previous),
                },
            ));
        }
        DefaultGuestRestrictionsTransition { guest_transitions }
    }

    pub fn persist_default_guest_restrictions(&self) -> Vec<LoadDiagnostic> {
        best_effort(self.store.write_user_list(&self.state))
    }

    pub fn set_user_name(&mut self, user_id: i32, name: Option<String>) -> UserMetadataTransition {
        let changed = match self.state.users.get_mut(&user_id) {
            Some(user) if !user.partial && user.name != name => {
                user.name = name;
                true
            }
            _ => false,
        };
        let diagnostics = if changed {
            self.write_user_now(user_id)
        } else {
            Vec::new()
        };
        UserMetadataTransition {
            changed,
            effects: changed
                .then_some(UserMetadataEffect::DispatchUserInfoChanged(user_id))
                .into_iter()
                .collect(),
            diagnostics,
        }
    }

    /// `setUserAccount` deliberately uses the raw user map, so a partial record is writable.
    pub fn set_user_account(
        &mut self,
        user_id: i32,
        account_name: Option<String>,
    ) -> UserMetadataTransition {
        let changed = match self.state.users.get_mut(&user_id) {
            Some(user) if user.account != account_name => {
                user.account = account_name;
                true
            }
            _ => false,
        };
        UserMetadataTransition {
            changed,
            effects: Vec::new(),
            diagnostics: if changed {
                self.write_user_now(user_id)
            } else {
                Vec::new()
            },
        }
    }

    /// Unlike most User queries, API 34 dereferences the raw record for this call.  Preserve its
    /// unknown-user failure while returning an owned Native value.
    pub fn user_account(&self, user_id: i32) -> Result<Option<String>, UserRegistryError> {
        self.state
            .users
            .get(&user_id)
            .map(|user| user.account.clone())
            .ok_or(UserRegistryError::UnknownUser(user_id))
    }

    pub fn set_seed_account_data(
        &mut self,
        user_id: i32,
        data: SeedAccountData,
        persist: bool,
    ) -> UserMetadataTransition {
        let visible = self.user_info(user_id).is_some();
        if !visible {
            return unchanged_metadata_transition();
        }
        let user = self.state.users.get_mut(&user_id).unwrap();
        let changed = user.seed_account_name != data.name
            || user.seed_account_type != data.account_type
            || user.seed_account_options != data.options
            || user.persist_seed_data != persist;
        user.seed_account_name = data.name;
        user.seed_account_type = data.account_type;
        user.seed_account_options = data.options;
        user.persist_seed_data = persist;
        UserMetadataTransition {
            changed,
            effects: Vec::new(),
            // AOSP writes whenever `persist` is true, even if the values did not change.
            diagnostics: if persist {
                self.write_user_now(user_id)
            } else {
                Vec::new()
            },
        }
    }

    pub fn seed_account_data(&self, user_id: i32) -> Option<SeedAccountData> {
        let user = self.user_info(user_id)?;
        Some(SeedAccountData {
            name: user.seed_account_name.clone(),
            account_type: user.seed_account_type.clone(),
            options: user.seed_account_options.clone(),
        })
    }

    pub fn clear_seed_account_data(&mut self, user_id: i32) -> UserMetadataTransition {
        if self.user_info(user_id).is_none() {
            return unchanged_metadata_transition();
        }
        let user = self.state.users.get_mut(&user_id).unwrap();
        let changed = user.seed_account_name.is_some()
            || user.seed_account_type.is_some()
            || user.seed_account_options.is_some()
            || user.persist_seed_data;
        user.seed_account_name = None;
        user.seed_account_type = None;
        user.seed_account_options = None;
        user.persist_seed_data = false;
        UserMetadataTransition {
            changed,
            effects: Vec::new(),
            // `clearSeedAccountData` also writes an already-clear record.
            diagnostics: self.write_user_now(user_id),
        }
    }

    pub fn some_user_has_seed_account(&self, account_name: &str, account_type: &str) -> bool {
        self.state.users.values().any(|user| {
            !user.is_initialized()
                && !self.removing_user_ids.contains(&user.id)
                && user.seed_account_name.as_deref() == Some(account_name)
                && user.seed_account_type.as_deref() == Some(account_type)
        })
    }

    pub fn set_user_enabled(&mut self, user_id: i32) -> UserMetadataTransition {
        if self.user_info(user_id).is_none() {
            return unchanged_metadata_transition();
        }
        let user = self.state.users.get_mut(&user_id).unwrap();
        if user.is_enabled() {
            return unchanged_metadata_transition();
        }
        user.flags ^= FLAG_DISABLED;
        let effect = user
            .is_profile()
            .then_some(UserMetadataEffect::DispatchProfileAdded {
                parent_id: user.profile_group_id,
                profile_id: user_id,
            });
        UserMetadataTransition {
            changed: true,
            effects: effect.into_iter().collect(),
            diagnostics: self.write_user_now(user_id),
        }
    }

    pub fn set_user_admin(&mut self, user_id: i32, admin: bool) -> UserMetadataTransition {
        if self.user_info(user_id).is_none() {
            return unchanged_metadata_transition();
        }
        let user = self.state.users.get_mut(&user_id).unwrap();
        if user.is_admin() == admin {
            return unchanged_metadata_transition();
        }
        user.flags ^= FLAG_ADMIN;
        UserMetadataTransition {
            changed: true,
            effects: Vec::new(),
            diagnostics: self.write_user_now(user_id),
        }
    }

    pub fn set_user_ephemeral(
        &mut self,
        user_id: i32,
        enable_ephemeral: bool,
    ) -> (bool, UserMetadataTransition) {
        let Some(user) = self.state.users.get_mut(&user_id) else {
            return (false, unchanged_metadata_transition());
        };
        if user.flags & FLAG_EPHEMERAL_ON_CREATE != 0 && !enable_ephemeral {
            return (false, unchanged_metadata_transition());
        }
        if user.is_ephemeral() == enable_ephemeral {
            return (true, unchanged_metadata_transition());
        }
        user.flags ^= FLAG_EPHEMERAL;
        (
            true,
            UserMetadataTransition {
                changed: true,
                effects: Vec::new(),
                diagnostics: self.write_user_now(user_id),
            },
        )
    }

    pub fn make_initialized(&mut self, user_id: i32) -> Option<DeferredUserWrite> {
        let user = self.state.users.get_mut(&user_id)?;
        if user.partial || user.is_initialized() {
            return None;
        }
        user.flags |= FLAG_INITIALIZED;
        Some(DeferredUserWrite::User(user_id))
    }

    pub fn mark_guest_for_deletion(
        &mut self,
        user_id: i32,
        calling_user_id: i32,
    ) -> (bool, UserMetadataTransition) {
        if self
            .effective_restrictions(calling_user_id)
            .contains("no_remove_user")
            || user_id == USER_SYSTEM
            || self.removing_user_ids.contains(&user_id)
        {
            return (false, unchanged_metadata_transition());
        }
        let Some(user) = self.state.users.get_mut(&user_id) else {
            return (false, unchanged_metadata_transition());
        };
        if !user.is_guest() {
            return (false, unchanged_metadata_transition());
        }
        user.guest_to_remove = true;
        user.flags |= FLAG_DISABLED;
        (
            true,
            UserMetadataTransition {
                changed: true,
                effects: Vec::new(),
                diagnostics: self.write_user_now(user_id),
            },
        )
    }

    pub fn on_user_logged_in(
        &mut self,
        user_id: i32,
        now_wall_millis: i64,
        build_fingerprint: String,
    ) -> Option<DeferredUserWrite> {
        let user = self.state.users.get_mut(&user_id)?;
        if user.partial {
            return None;
        }
        if valid_creation_time(now_wall_millis) != 0 {
            user.last_logged_in_time_millis = now_wall_millis;
        }
        user.last_logged_in_fingerprint = Some(build_fingerprint);
        Some(DeferredUserWrite::User(user_id))
    }

    pub fn set_last_entered_foreground_time(
        &mut self,
        user_id: i32,
        now_wall_millis: i64,
    ) -> Result<DeferredUserWrite, UserRegistryError> {
        let user = self
            .state
            .users
            .get_mut(&user_id)
            .ok_or(UserRegistryError::UnknownUser(user_id))?;
        user.last_entered_foreground_time_millis = now_wall_millis;
        Ok(DeferredUserWrite::User(user_id))
    }

    /// LifeCycle.onUserStarting updates the same UserData returned by getUserDataLU.
    /// Missing and hidden partial users retain the original no-op branch.
    pub fn set_user_start_realtime(&mut self, user_id: i32, elapsed_millis: i64) {
        if self.user_info(user_id).is_some() {
            self.state.users.get_mut(&user_id).unwrap().start_realtime_millis = elapsed_millis;
        }
    }
    /// Original getUserDataLU(startRealtime), called under the actual mUsersLock.
    pub fn user_start_realtime(&self, user_id: i32) -> i64 {
        self.user_info(user_id).map_or(0, |user| user.start_realtime_millis)
    }
    /// Original getUserDataLU(unlockRealtime), separate from Storage key/CE facts.
    pub fn user_unlock_realtime(&self, user_id: i32) -> i64 {
        self.user_info(user_id).map_or(0, |user| user.unlock_realtime_millis)
    }

    /// LifeCycle.onUserUnlocking uses the same getUserDataLU lookup under mUsersLock.
    /// This volatile timestamp is not a CE-ready receipt or a persisted user mutation.
    pub fn set_user_unlock_realtime(&mut self, user_id: i32, elapsed_millis: i64) {
        if self.user_info(user_id).is_some() {
            self.state.users.get_mut(&user_id).unwrap().unlock_realtime_millis = elapsed_millis;
        }
    }

    pub fn set_boot_user(&mut self, user_id: i32) {
        self.boot_user_id = user_id;
    }

    pub fn boot_user(&self, current_user_id: i32) -> Result<i32, UserRegistryError> {
        if let Some(user) = self.state.users.get(&self.boot_user_id) {
            if user.supports_switch_to(self.config.can_switch_to_headless_system_user) {
                return Ok(self.boot_user_id);
            }
        }
        if !self.is_headless_system_user_mode() {
            return Ok(USER_SYSTEM);
        }
        let previous = self.previous_full_user_to_enter_foreground(current_user_id);
        if previous != USER_NULL {
            return Ok(previous);
        }
        self.state
            .users
            .values()
            .find(|user| user.supports_switch_to(self.config.can_switch_to_headless_system_user))
            .map(|user| user.id)
            .ok_or_else(|| operation_error(USER_OPERATION_ERROR_UNKNOWN, "no switchable users"))
    }

    pub fn is_headless_system_user_mode(&self) -> bool {
        self.state
            .users
            .get(&USER_SYSTEM)
            .map(|user| !user.is_full())
            .unwrap_or(self.config.headless_system_user_mode)
    }

    pub fn has_restricted_profiles(&self, user_id: i32) -> bool {
        self.state
            .users
            .values()
            .any(|user| user.id != user_id && user.restricted_profile_parent_id == user_id)
    }

    pub fn flush_deferred_write(&self, write: DeferredUserWrite) -> Vec<LoadDiagnostic> {
        match write {
            DeferredUserWrite::User(user_id) => self
                .state
                .users
                .get(&user_id)
                .map(|user| best_effort(self.store.write_user(user)))
                .unwrap_or_default(),
            DeferredUserWrite::UserList => best_effort(self.store.write_user_list(&self.state)),
        }
    }

    fn write_user_now(&self, user_id: i32) -> Vec<LoadDiagnostic> {
        self.state
            .users
            .get(&user_id)
            .map(|user| best_effort(self.store.write_user(user)))
            .unwrap_or_default()
    }

    /// Test-only convenience. Production cannot bypass the AOSP split around the external
    /// DeviceStorageMonitor query.
    #[cfg(test)]
    fn begin_create(
        &mut self,
        request: CreateRequest,
    ) -> Result<CreateTransition, UserRegistryError> {
        match self.preflight_create(request)? {
            CreatePreflight::Converted(transition) => Ok(transition),
            CreatePreflight::Pending(prepared) => {
                self.begin_create_after_storage_check(prepared, false)
            }
        }
    }

    /// Runs restriction/type/flag checks and pre-created conversion before the low-storage query.
    pub fn preflight_create(
        &mut self,
        mut request: CreateRequest,
    ) -> Result<CreatePreflight, UserRegistryError> {
        if !request.pre_create && !request.override_restriction {
            let restriction = creation_restriction(&request.user_type);
            if self
                .effective_restrictions(request.caller_user_id)
                .contains(restriction)
            {
                return Err(operation_error(
                    USER_OPERATION_ERROR_UNKNOWN,
                    format!("Cannot add user: {restriction} is enabled"),
                ));
            }
        }
        let details = self
            .config
            .user_types
            .get(&request.user_type)
            .cloned()
            .ok_or_else(|| UserRegistryError::InvalidUserType(request.user_type.clone()))?;
        request.flags |= details.default_flags();
        if !check_user_type_consistency(request.flags) || request.flags & FLAG_SYSTEM != 0 {
            return Err(UserRegistryError::InconsistentFlags(request.flags));
        }
        if !details.enabled && !self.config.is_creation_override_enabled() {
            return Err(operation_error(
                USER_OPERATION_ERROR_MAX_USERS,
                format!("disabled user type {}", request.user_type),
            ));
        }
        if self.config.force_ephemeral_users {
            request.flags |= FLAG_EPHEMERAL;
        }

        if !request.pre_create && request.parent_id < 0 && eligible_for_pre_creation(&details) {
            if let Some(transition) = self.convert_pre_created(&request)? {
                return Ok(CreatePreflight::Converted(transition));
            }
        }
        Ok(CreatePreflight::Pending(PreparedCreate {
            request,
            details,
        }))
    }

    /// Enters the Package-owned creation transaction after DeviceStorageMonitor was queried.
    pub fn begin_create_after_storage_check(
        &mut self,
        prepared: PreparedCreate,
        low_storage: bool,
    ) -> Result<CreateTransition, UserRegistryError> {
        if low_storage {
            return Err(operation_error(
                USER_OPERATION_ERROR_LOW_STORAGE,
                "not enough space on disk",
            ));
        }
        let PreparedCreate {
            mut request,
            details,
        } = prepared;
        let parent = if request.parent_id != USER_NULL {
            Some(
                self.user_info(request.parent_id)
                    .cloned()
                    .ok_or(UserRegistryError::UnknownUser(request.parent_id))?,
            )
        } else {
            None
        };
        self.validate_creation_limits(&request, &details)?;
        let user_id = self.next_available_id()?;
        let mut diagnostics = self.store.prepare_user_system_directory(user_id);
        if let Some(parent) = &parent {
            if parent.is_ephemeral() {
                request.flags |= FLAG_EPHEMERAL;
            }
        }
        if request.pre_create {
            request.flags &= !FLAG_EPHEMERAL;
        }
        if request.flags & FLAG_EPHEMERAL != 0 {
            request.flags |= FLAG_EPHEMERAL_ON_CREATE;
        }

        let profile_badge = if details.badge_count > 0 && request.parent_id != USER_NULL {
            self.free_profile_badge(request.parent_id, &request.user_type, &details)
        } else {
            0
        };
        let mut user = UserRecord {
            id: user_id,
            serial_number: self.state.next_serial_number,
            name: request.name.clone(),
            icon_path: None,
            flags: request.flags,
            user_type: request.user_type.clone(),
            creation_time_millis: valid_creation_time(request.now_wall_millis),
            last_logged_in_time_millis: 0,
            last_logged_in_fingerprint: Some(request.build_fingerprint.clone()),
            last_entered_foreground_time_millis: 0,
            start_realtime_millis: 0,
            unlock_realtime_millis: 0,
            profile_group_id: USER_NULL,
            profile_badge,
            restricted_profile_parent_id: USER_NULL,
            partial: true,
            pre_created: request.pre_create,
            converted_from_pre_created: false,
            guest_to_remove: false,
            account: None,
            seed_account_name: None,
            seed_account_type: None,
            seed_account_options: None,
            persist_seed_data: false,
            user_properties: BTreeMap::new(),
            last_quiet_mode_request_millis: 0,
            ignore_prepare_storage_errors: false,
            base_restrictions: RestrictionSet::new(),
            device_policy_local_restrictions: RestrictionSet::new(),
            device_policy_global_restrictions: self.device_policy_global_restrictions.clone(),
            device_policy_local_restrictions_present: false,
            device_policy_global_restrictions_present: false,
        };
        self.state.next_serial_number += 1;
        self.state.users.insert(user_id, user.clone());
        diagnostics.extend(best_effort(self.store.write_user(&user)));
        diagnostics.extend(best_effort(self.store.write_user_list(&self.state)));

        if let Some(parent) = parent {
            if details.is_profile() {
                let group_id = if parent.profile_group_id == USER_NULL {
                    let parent_record = self.state.users.get_mut(&parent.id).unwrap();
                    parent_record.profile_group_id = parent.id;
                    diagnostics.extend(best_effort(self.store.write_user(parent_record)));
                    parent.id
                } else {
                    parent.profile_group_id
                };
                user.profile_group_id = group_id;
            } else if user.is_restricted() {
                let restricted_parent = if parent.restricted_profile_parent_id == USER_NULL {
                    let parent_record = self.state.users.get_mut(&parent.id).unwrap();
                    parent_record.restricted_profile_parent_id = parent.id;
                    diagnostics.extend(best_effort(self.store.write_user(parent_record)));
                    parent.id
                } else {
                    parent.restricted_profile_parent_id
                };
                user.restricted_profile_parent_id = restricted_parent;
            }
            *self.state.users.get_mut(&user_id).unwrap() = user.clone();
        }

        Ok(CreateTransition {
            user: user.clone(),
            converted_from_pre_created: false,
            effects: vec![
                CreateEffect::CreateStorageKey {
                    user_id,
                    serial_number: user.serial_number,
                    ephemeral: user.is_ephemeral(),
                },
                CreateEffect::PrepareDeviceEncryptedStorage {
                    user_id,
                    serial_number: user.serial_number,
                    storage_flags: STORAGE_FLAG_DE,
                },
                CreateEffect::CreateLockSettingsUser {
                    user_id,
                    serial_number: user.serial_number,
                },
                CreateEffect::CreatePackageUser {
                    user_id,
                    user_type: request.user_type,
                    user_type_installable_packages: request.user_type_installable_packages,
                    disallowed_packages: request.disallowed_packages,
                },
            ],
            immediate_post_create_effects: Vec::new(),
            diagnostics,
        })
    }

    /// Completes a scratch creation only after all four ordered external effects succeeded.
    pub fn complete_create(&mut self, user_id: i32) -> Result<CreateTransition, UserRegistryError> {
        let user_type = self
            .state
            .users
            .get(&user_id)
            .ok_or(UserRegistryError::UnknownUser(user_id))?
            .user_type
            .clone();
        let details = self
            .config
            .user_types
            .get(&user_type)
            .ok_or_else(|| UserRegistryError::InvalidUserType(user_type.clone()))?
            .clone();
        let user = self.state.users.get_mut(&user_id).unwrap();
        if !user.partial {
            return Err(UserRegistryError::PendingCreationRequired(user_id));
        }
        user.partial = false;
        let restrictions = if user.is_guest() {
            self.state.guest_restrictions.clone()
        } else {
            details.default_restrictions.clone()
        };
        let diagnostics = best_effort(self.store.write_user(user));
        self.update_user_ids();
        let user = self.state.users.get_mut(&user_id).unwrap();
        user.base_restrictions = restrictions.clone();
        let completed = user.clone();
        let mut post = vec![PostCreateEffect::PackageUserCreated {
            user_id,
            converted_from_pre_created: false,
        }];
        post.extend(
            details
                .default_system_settings
                .iter()
                .cloned()
                .map(|(name, value)| PostCreateEffect::PutDefaultSystemSetting {
                    user_id,
                    name,
                    value,
                }),
        );
        post.extend(
            details
                .default_secure_settings
                .iter()
                .cloned()
                .map(|(name, value)| PostCreateEffect::PutDefaultSecureSetting {
                    user_id,
                    name,
                    value,
                }),
        );
        if completed.is_profile() {
            let disallow_sharing_into_profile = restrictions.contains("no_sharing_into_profile");
            post.extend(
                details
                    .default_cross_profile_intent_filters
                    .iter()
                    .filter(|filter| {
                        !disallow_sharing_into_profile || !filter.lets_personal_data_into_profile
                    })
                    .map(|filter| {
                        let (source_user_id, target_user_id) = match filter.direction {
                            CrossProfileDirection::ToParent => {
                                (user_id, completed.profile_group_id)
                            }
                            CrossProfileDirection::ToProfile => {
                                (completed.profile_group_id, user_id)
                            }
                        };
                        PostCreateEffect::AddDefaultCrossProfileIntentFilter {
                            source_user_id,
                            target_user_id,
                            filter: filter.filter.clone(),
                            flags: filter.flags,
                        }
                    }),
            );
        }
        if completed.pre_created {
            post.push(PostCreateEffect::StartPreCreatedUser(user_id));
        } else {
            post.push(PostCreateEffect::DispatchUserAdded(completed.clone()));
        }
        Ok(CreateTransition {
            user: completed,
            converted_from_pre_created: false,
            effects: Vec::new(),
            immediate_post_create_effects: post,
            diagnostics,
        })
    }

    /// Begins AOSP's single-user `removeUserUnchecked` transaction.  A full user's associated
    /// profiles must be passed through this method first in [`Self::removal_order`].
    pub fn begin_remove(
        &mut self,
        user_id: i32,
        calling_user_id: i32,
        current_user_id: i32,
        target_user_id: i32,
        override_restriction: bool,
    ) -> RemoveTransition {
        let mut diagnostics = Vec::new();
        let Some(existing) = self.state.users.get(&user_id).cloned() else {
            return remove_result(REMOVE_RESULT_ERROR_USER_NOT_FOUND);
        };
        let removal_restriction = if existing.is_managed_profile() {
            "no_remove_managed_profile"
        } else {
            "no_remove_user"
        };
        if !override_restriction
            && self
                .effective_restrictions(calling_user_id)
                .contains(removal_restriction)
        {
            return remove_result(REMOVE_RESULT_ERROR_USER_RESTRICTION);
        }
        if user_id == USER_SYSTEM {
            return remove_result(REMOVE_RESULT_ERROR_SYSTEM_USER);
        }
        if self.config.main_user_permanent_admin && existing.is_main() && existing.is_admin() {
            return remove_result(REMOVE_RESULT_ERROR_MAIN_USER_PERMANENT_ADMIN);
        }
        if self.removing_user_ids.contains(&user_id) {
            return remove_result(REMOVE_RESULT_ALREADY_BEING_REMOVED);
        }
        if user_id == current_user_id || user_id == target_user_id {
            return remove_result(REMOVE_RESULT_ERROR_UNKNOWN);
        }

        self.add_removing_user_id(user_id);
        let user = self.state.users.get_mut(&user_id).unwrap();
        user.partial = true;
        user.flags |= FLAG_DISABLED;
        diagnostics.extend(best_effort(self.store.write_user(user)));
        let mut effects = vec![RemoveEffect::RemoveAppOpsUser(user_id)];
        if existing.is_profile() && existing.profile_group_id != USER_NULL {
            effects.push(RemoveEffect::DispatchProfileRemoved {
                parent_id: existing.profile_group_id,
                profile_id: user_id,
                user_type: existing.user_type,
            });
        }
        effects.push(RemoveEffect::StopUser {
            user_id,
            force: true,
        });
        RemoveTransition {
            result: REMOVE_RESULT_REMOVED,
            effects,
            diagnostics,
        }
    }

    /// Exact profile-first order used by `removeUserWithProfilesUnchecked`.
    pub fn removal_order(&self, user_id: i32) -> Vec<i32> {
        let Some(user) = self.state.users.get(&user_id) else {
            return Vec::new();
        };
        let mut order = Vec::new();
        if !user.is_profile() {
            order.extend(
                self.profile_ids(user_id, false)
                    .into_iter()
                    .filter(|profile_id| *profile_id != user_id),
            );
        }
        order.push(user_id);
        order
    }

    /// Implements the distinct `removeUserWhenPossible` preflight/deferred path.  For an
    /// immediately removable full user, the service executes [`Self::removal_order`] one entry at
    /// a time so each profile's state write precedes its AppOps/broadcast/stop effects.
    pub fn plan_remove_when_possible(
        &mut self,
        user_id: i32,
        calling_user_id: i32,
        current_user_id: i32,
        target_user_id: i32,
        override_restriction: bool,
    ) -> RemoveWhenPossiblePlan {
        let Some(existing) = self.state.users.get(&user_id).cloned() else {
            return RemoveWhenPossiblePlan::Complete(remove_result(
                REMOVE_RESULT_ERROR_USER_NOT_FOUND,
            ));
        };
        let removal_restriction = if existing.is_managed_profile() {
            "no_remove_managed_profile"
        } else {
            "no_remove_user"
        };
        if !override_restriction
            && self
                .effective_restrictions(calling_user_id)
                .contains(removal_restriction)
        {
            return RemoveWhenPossiblePlan::Complete(remove_result(
                REMOVE_RESULT_ERROR_USER_RESTRICTION,
            ));
        }
        if user_id == USER_SYSTEM {
            return RemoveWhenPossiblePlan::Complete(remove_result(
                REMOVE_RESULT_ERROR_SYSTEM_USER,
            ));
        }
        if self.config.main_user_permanent_admin && existing.is_main() && existing.is_admin() {
            return RemoveWhenPossiblePlan::Complete(remove_result(
                REMOVE_RESULT_ERROR_MAIN_USER_PERMANENT_ADMIN,
            ));
        }
        if self.removing_user_ids.contains(&user_id) {
            return RemoveWhenPossiblePlan::Complete(remove_result(
                REMOVE_RESULT_ALREADY_BEING_REMOVED,
            ));
        }
        if user_id != current_user_id && user_id != target_user_id {
            return RemoveWhenPossiblePlan::Immediate {
                removal_order: self.removal_order(user_id),
            };
        }

        let user = self.state.users.get_mut(&user_id).unwrap();
        user.flags |= FLAG_EPHEMERAL;
        let diagnostics = best_effort(self.store.write_user(user));
        RemoveWhenPossiblePlan::Complete(RemoveTransition {
            result: REMOVE_RESULT_DEFERRED,
            effects: Vec::new(),
            diagnostics,
        })
    }

    /// AOSP's profile-first wrapper marks the full parent ephemeral when an associated profile
    /// could not be removed immediately (including the API-34 implementation's parent selection).
    pub fn mark_parent_ephemeral_after_profile_remove_failure(
        &mut self,
        parent_id: i32,
    ) -> Vec<LoadDiagnostic> {
        let Some(parent) = self.state.users.get_mut(&parent_id) else {
            return Vec::new();
        };
        parent.flags |= FLAG_EPHEMERAL;
        best_effort(self.store.write_user(parent))
    }

    /// Called from D03's successful stop callback.  Normal users stop after scheduling the
    /// ordered broadcast; pre-created users skip both lifecycle listeners and USER_REMOVED and
    /// immediately return their cleanup effects.
    pub fn finish_remove(&mut self, user_id: i32) -> RemoveTransition {
        let user = self.user_info(user_id).cloned();
        if user.as_ref().map(|user| user.pre_created).unwrap_or(false) {
            let mut effects = vec![RemoveEffect::NotifyActivityTaskManagerUserStopped(user_id)];
            effects.extend(remove_state_effects(user_id, false));
            return RemoveTransition {
                result: REMOVE_RESULT_REMOVED,
                effects,
                diagnostics: Vec::new(),
            };
        }
        let effects = vec![
            RemoveEffect::NotifyLifecycleListeners { user },
            RemoveEffect::BroadcastUserRemovedThenStartCleanupThread(user_id),
        ];
        RemoveTransition {
            result: REMOVE_RESULT_REMOVED,
            effects,
            diagnostics: Vec::new(),
        }
    }

    /// Called on the transient AOSP cleanup thread created by D03's broadcast completion.
    pub fn cleanup_after_user_removed_broadcast(&self, user_id: i32) -> RemoveTransition {
        RemoveTransition {
            result: REMOVE_RESULT_REMOVED,
            effects: remove_state_effects(user_id, true),
            diagnostics: Vec::new(),
        }
    }

    /// Final local metadata removal after every cleanup effect in `finish_remove` has run.
    ///
    /// State-only fixture entry. Production separates the memory mutation, queued restriction
    /// reapply, Package-locked list write, file deletion and user-ID refresh below.
    pub fn commit_remove_metadata(&mut self, user_id: i32) -> RemoveMetadataTransition {
        let reapply_all_running_users = self.remove_metadata_state(user_id);
        let mut diagnostics = self.write_removed_user_list();
        diagnostics.extend(self.delete_removed_user_files(user_id));
        self.refresh_user_ids_after_removal();
        RemoveMetadataTransition { diagnostics, reapply_all_running_users }
    }

    /// removeUserState's memory mutation, before restriction reapply and Package-locked write.
    pub fn remove_metadata_state(&mut self, user_id: i32) -> bool {
        self.state.users.remove(&user_id);
        self.user_states.remove(&user_id);
        self.applied_restrictions.remove(&user_id);
        self.is_user_managed.remove(&user_id);
        self
            .device_policy_local_restrictions
            .remove(&user_id)
            .is_some()
    }

    pub fn write_removed_user_list(&mut self) -> Vec<LoadDiagnostic> {
        best_effort(self.store.write_user_list(&self.state))
    }

    pub fn removal_file_store(&self) -> UserStore { self.store.clone() }

    pub fn user_list_snapshot(&self) -> super::persistence::UserListSnapshot {
        super::persistence::UserListSnapshot::new(&self.state)
    }

    pub fn delete_removed_user_files(&mut self, user_id: i32) -> Vec<LoadDiagnostic> {
        self.store.delete_user_files(user_id)
    }

    pub fn refresh_user_ids_after_removal(&mut self) {
        self.update_user_ids();
    }

    pub fn set_user_state(&mut self, user_id: i32, state: i32) {
        self.user_states.insert(user_id, state);
    }

    pub fn remove_user_state(&mut self, user_id: i32) {
        self.user_states.remove(&user_id);
    }

    /// Mirrors the `mUserStates` portion of
    /// `UserManagerInternal.isUserUnlockingOrUnlocked`.
    ///
    /// A missing entry is Java's `SparseIntArray.get(userId, STATE_NONE)`: it and every state
    /// other than the API-34 values below are locked.  The caller must perform the
    /// `StoppingOrShutdown` key-state query only after dropping the registry lock.
    pub fn unlocking_or_unlocked_state(&self, user_id: i32) -> UserUnlockingOrUnlockedState {
        match self.user_states.get(&user_id).copied() {
            Some(2 | 3) => UserUnlockingOrUnlockedState::UnlockingOrUnlocked,
            Some(4 | 5) => UserUnlockingOrUnlockedState::StoppingOrShutdown,
            _ => UserUnlockingOrUnlockedState::Locked,
        }
    }

    /// API-34 `UserManagerInternal.isUserUnlocked` reads the same `mUserStates` under its lock.
    pub fn unlocked_state(&self, user_id: i32) -> UserUnlockedState {
        match self.user_states.get(&user_id).copied() {
            Some(3) => UserUnlockedState::Unlocked,
            Some(4 | 5) => UserUnlockedState::StoppingOrShutdown,
            _ => UserUnlockedState::Locked,
        }
    }

    fn convert_pre_created(
        &mut self,
        request: &CreateRequest,
    ) -> Result<Option<CreateTransition>, UserRegistryError> {
        let candidate_id = self
            .state
            .users
            .values()
            .find(|user| {
                user.pre_created
                    && !user.partial
                    && user.is_initialized()
                    && user.user_type == request.user_type
                    && !self.user_states.contains_key(&user.id)
            })
            .map(|user| user.id);
        let Some(user_id) = candidate_id else {
            return Ok(None);
        };
        let user = self.state.users.get_mut(&user_id).unwrap();
        let flags = user.flags | request.flags;
        if !check_user_type_consistency(flags) {
            return Ok(None);
        }
        user.name = request.name.clone();
        user.flags = flags;
        user.pre_created = false;
        user.converted_from_pre_created = true;
        user.creation_time_millis = valid_creation_time(request.now_wall_millis);
        let converted = user.clone();
        let mut diagnostics = best_effort(self.store.write_user(user));
        diagnostics.extend(best_effort(self.store.write_user_list(&self.state)));
        self.update_user_ids();
        Ok(Some(CreateTransition {
            user: converted.clone(),
            converted_from_pre_created: true,
            effects: Vec::new(),
            immediate_post_create_effects: vec![
                PostCreateEffect::PackageUserCreated {
                    user_id,
                    converted_from_pre_created: true,
                },
                PostCreateEffect::DispatchUserAdded(converted),
                PostCreateEffect::NotifyVoiceInteractionPreCreatedConversion(user_id),
            ],
            diagnostics,
        }))
    }

    fn validate_creation_limits(
        &self,
        request: &CreateRequest,
        details: &UserTypeDetails,
    ) -> Result<(), UserRegistryError> {
        if !request.pre_create && !self.can_add_more_users_of_type(&request.user_type) {
            return Err(operation_error(
                USER_OPERATION_ERROR_MAX_USERS,
                "maximum users of type reached",
            ));
        }
        let is_managed = request.user_type == USER_TYPE_PROFILE_MANAGED;
        let is_guest = request.user_type == USER_TYPE_FULL_GUEST;
        let is_demo = request.user_type == USER_TYPE_FULL_DEMO;
        if !is_guest
            && !is_managed
            && !is_demo
            && self.alive_users_excluding_guests() >= self.config.max_supported_users
            && !self.config.is_creation_override_enabled()
        {
            return Err(operation_error(
                USER_OPERATION_ERROR_MAX_USERS,
                "maximum user limit reached",
            ));
        }
        if details.is_profile()
            && !self.can_add_more_profiles_to_user(&request.user_type, request.parent_id)
        {
            return Err(operation_error(
                USER_OPERATION_ERROR_MAX_USERS,
                "maximum profiles reached",
            ));
        }
        if request.user_type == USER_TYPE_FULL_RESTRICTED
            && request.parent_id != USER_SYSTEM
            && !self.config.is_creation_override_enabled()
        {
            return Err(operation_error(
                USER_OPERATION_ERROR_UNKNOWN,
                "restricted profile parent must be system",
            ));
        }
        Ok(())
    }

    /// Mechanical `UserManagerService.canAddMoreProfilesToUser`: the mutable creation override
    /// is intentionally evaluated after the remaining-count query, so it remains a live property
    /// read at the exact AOSP decision point.
    fn can_add_more_profiles_to_user(&self, user_type: &str, parent_id: i32) -> bool {
        self.remaining_creatable_profile_count(user_type, parent_id, false) > 0
            || self.config.is_creation_override_enabled()
    }

    fn alive_users_excluding_guests(&self) -> usize {
        self.state
            .users
            .values()
            .filter(|user| {
                !self.removing_user_ids.contains(&user.id) && !user.is_guest() && !user.pre_created
            })
            .count()
    }

    fn number_of_users_of_type(&self, user_type: &str) -> usize {
        self.state
            .users
            .values()
            .filter(|user| {
                user.user_type == user_type
                    && !user.guest_to_remove
                    && !self.removing_user_ids.contains(&user.id)
                    && !user.pre_created
            })
            .count()
    }

    fn next_available_id(&mut self) -> Result<i32, UserRegistryError> {
        if let Some(id) = self.scan_next_available_id() {
            return Ok(id);
        }
        self.removing_user_ids.clear();
        self.removing_user_ids
            .extend(self.recently_removed_ids.iter().copied());
        self.scan_next_available_id()
            .ok_or_else(|| operation_error(USER_OPERATION_ERROR_UNKNOWN, "no user id available"))
    }

    fn scan_next_available_id(&self) -> Option<i32> {
        (MIN_SECONDARY_USER_ID..MAX_SECONDARY_USER_ID)
            .find(|id| !self.state.users.contains_key(id) && !self.removing_user_ids.contains(id))
    }

    fn free_profile_badge(
        &self,
        parent_id: i32,
        user_type: &str,
        details: &UserTypeDetails,
    ) -> i32 {
        let used: BTreeSet<i32> = self
            .state
            .users
            .values()
            .filter(|user| {
                user.user_type == user_type
                    && user.profile_group_id == parent_id
                    && !self.removing_user_ids.contains(&user.id)
            })
            .map(|user| user.profile_badge)
            .collect();
        (0..self
            .config
            .max_users_of_type_per_parent(details)
            .unwrap_or(i32::MAX as usize))
            .find(|badge| !used.contains(&(*badge as i32)))
            .unwrap_or(0) as i32
    }

    fn add_removing_user_id(&mut self, user_id: i32) {
        self.removing_user_ids.insert(user_id);
        self.recently_removed_ids.push_back(user_id);
        if self.recently_removed_ids.len() > MAX_RECENTLY_REMOVED_IDS_SIZE {
            self.recently_removed_ids.pop_front();
        }
    }

    fn boot_cleanup_plans(&self, user_ids: Vec<i32>) -> Vec<BootUserCleanup> {
        user_ids
            .into_iter()
            .map(|user_id| BootUserCleanup {
                user_id,
                effects: remove_state_effects(user_id, false),
            })
            .collect()
    }

    fn sync_device_policy_restrictions_for_user(&mut self, user_id: i32) {
        let local = self
            .device_policy_local_restrictions
            .get(&user_id)
            .cloned()
            .unwrap_or_default();
        if let Some(user) = self.state.users.get_mut(&user_id) {
            user.device_policy_global_restrictions = self.device_policy_global_restrictions.clone();
            user.device_policy_local_restrictions = local;
            user.device_policy_local_restrictions_present = false;
            user.device_policy_global_restrictions_present = false;
        }
    }

    fn upgrade_if_necessary(&mut self) -> Result<Vec<LoadDiagnostic>, UserRegistryError> {
        let mut version = self.state.user_version;
        let original_version = version;
        let original_user_type_version = self.state.user_type_version;
        let mut changed_users = BTreeSet::new();
        if version < 1 {
            if let Some(system) = self.state.users.get_mut(&USER_SYSTEM) {
                if system.name.as_deref() == Some("Primary") {
                    system.name = Some("Owner".into());
                    changed_users.insert(USER_SYSTEM);
                }
            }
            version = 1;
        }
        if version < 2 {
            if let Some(system) = self.state.users.get_mut(&USER_SYSTEM) {
                system.flags |= FLAG_INITIALIZED;
                changed_users.insert(USER_SYSTEM);
            }
            version = 2;
        }
        if version < 4 {
            version = 4;
        }
        if version < 5 {
            self.state.guest_restrictions = restrictions(&[
                "no_sms",
                "no_install_unknown_sources",
                "no_config_wifi",
                "no_config_credentials",
                "no_outgoing_calls",
            ]);
            version = 5;
        }
        if version < 6 {
            for user in self.state.users.values_mut() {
                if user.is_restricted() && user.restricted_profile_parent_id == USER_NULL {
                    user.restricted_profile_parent_id = USER_SYSTEM;
                    changed_users.insert(user.id);
                }
            }
            version = 6;
        }
        if version < 7 {
            version = 7;
        }
        if version < 8 {
            for user in self.state.users.values_mut() {
                if user.id == USER_SYSTEM {
                    user.flags |= FLAG_SYSTEM;
                    if !self.config.headless_system_user_mode {
                        user.flags |= FLAG_FULL;
                    }
                } else if user.flags & FLAG_MANAGED_PROFILE == 0 {
                    user.flags |= FLAG_FULL;
                }
                changed_users.insert(user.id);
            }
            version = 8;
        }
        if version < 9 {
            for user in self.state.users.values_mut() {
                user.user_type = legacy_type_for_upgrade(user.flags)?.into();
                let details =
                    self.config.user_types.get(&user.user_type).ok_or_else(|| {
                        UserRegistryError::InvalidUserType(user.user_type.clone())
                    })?;
                user.flags |= details.default_flags();
                changed_users.insert(user.id);
            }
            version = 9;
        }
        if version < 10 {
            for user in self.state.users.values_mut() {
                if !self.config.user_types.contains_key(&user.user_type) {
                    return Err(UserRegistryError::InvalidUserType(user.user_type.clone()));
                }
                user.user_properties.clear();
                changed_users.insert(user.id);
            }
            version = 10;
        }
        if version < 11 {
            if self.config.headless_system_user_mode {
                if self.config.main_user_permanent_admin {
                    if let Some(user) = self
                        .state
                        .users
                        .values_mut()
                        .filter(|user| user.is_full() && user.is_admin())
                        .min_by_key(|user| user.creation_time_millis)
                    {
                        user.flags |= FLAG_MAIN;
                        changed_users.insert(user.id);
                    }
                }
            } else if let Some(system) = self.state.users.get_mut(&USER_SYSTEM) {
                system.flags |= FLAG_MAIN;
                changed_users.insert(USER_SYSTEM);
            }
            version = 11;
        }
        let new_user_type_version = self.config.current_user_type_version()
            .map_err(UserRegistryError::ProductConfig)?;
        if new_user_type_version > original_user_type_version {
            self.upgrade_user_types_if_necessary(original_user_type_version, &mut changed_users)?;
        }
        self.state.user_version = version;
        self.state.user_type_version = new_user_type_version;
        let mut diagnostics = Vec::new();
        if original_version < version || original_user_type_version < new_user_type_version
        {
            for user_id in changed_users {
                if let Some(user) = self.state.users.get(&user_id) {
                    diagnostics.extend(best_effort(self.store.write_user(user)));
                }
            }
            diagnostics.extend(best_effort(self.store.write_user_list(&self.state)));
        }
        Ok(diagnostics)
    }

    /// Mechanical `upgradeUserTypesLU()`: one config-version comparison gates the whole ordered
    /// list, and every operation uses that former version rather than a value advanced by a prior
    /// operation. This is deliberately separate from `USER_VERSION` upgrades above.
    fn upgrade_user_types_if_necessary(
        &mut self,
        former_user_type_version: i32,
        changed_users: &mut BTreeSet<i32>,
    ) -> Result<(), UserRegistryError> {
        for upgrade in self.config.current_user_type_upgrades()
            .map_err(UserRegistryError::ProductConfig)? {
            if former_user_type_version > upgrade.when_version_leq {
                continue;
            }
            // Original String.equals is invoked on fromType once the first user is visited.
            // A null source is not a no-match; an empty registry never dereferences it.
            if upgrade.from_type.is_none() && !self.state.users.is_empty() {
                return Err(UserRegistryError::ProductConfig(
                    super::product_config::upgrade_consumer_error("java.lang.NullPointerException", None)));
            }
            let user_ids = self
                .state
                .users
                .values()
                .filter(|user| Some(user.user_type.as_str()) == upgrade.from_type.as_deref())
                .map(|user| user.id)
                .collect::<Vec<_>>();
            for user_id in user_ids {
                // Destination lookup precedes upgradeProfileToTypeLU's existing-user checks.
                let new_details = upgrade.to_type.as_ref().and_then(|to_type| self.config.user_types.get(to_type))
                    .cloned()
                    .ok_or_else(|| UserRegistryError::ProductConfig(
                        super::product_config::upgrade_consumer_error("java.lang.IllegalStateException",
                            Some(&format!("Upgrade destination user type not defined: {}",
                                upgrade.to_type.as_deref().unwrap_or("null"))))))?;
                let to_type = upgrade.to_type.as_ref().expect("a resolved destination type has a non-null name");
                let (old_flags, parent_id) = {
                    let user = self
                        .state
                        .users
                        .get(&user_id)
                        .ok_or(UserRegistryError::UnknownUser(user_id))?;
                    // `upgradeProfileToTypeLU()` rejects a non-profile even when the XML upgrade
                    // names it. The existing user flags, not merely the old type declaration,
                    // determine this check.
                    if !user.is_profile() {
                        return Err(UserRegistryError::ProductConfig(
                            super::product_config::upgrade_consumer_error("java.lang.IllegalStateException",
                                Some(&format!("Can only upgrade profile types. {} is not a profile type.", user.user_type)))));
                    }
                    let old_flags = self
                        .config
                        .user_types
                        .get(&user.user_type)
                        .map(UserTypeDetails::default_flags)
                        // API-34 assumes PROFILE when an OTA removed the old configuration type.
                        .unwrap_or(FLAG_PROFILE);
                    (old_flags, user.profile_group_id)
                };
                {
                    let user = self
                        .state
                        .users
                        .get_mut(&user_id)
                        .ok_or(UserRegistryError::UnknownUser(user_id))?;
                    // Keep Java's XOR formulation rather than simplifying it to an AND-NOT:
                    // malformed historic flags are observable and must receive the same result.
                    user.user_type = to_type.clone();
                    user.flags = new_details.default_flags() | (user.flags ^ old_flags);
                    user.base_restrictions
                        .extend(new_details.default_restrictions.iter().cloned());
                }
                // Java mutates the type before asking for a free badge, so the just-converted
                // profile participates in the occupied-badge scan.
                let badge = self.free_profile_badge(parent_id, to_type, &new_details);
                let user = self
                    .state
                    .users
                    .get_mut(&user_id)
                    .ok_or(UserRegistryError::UnknownUser(user_id))?;
                user.profile_badge = badge;
                changed_users.insert(user_id);
            }
        }
        Ok(())
    }
}

fn restriction_effects(
    user_id: i32,
    current: &RestrictionSet,
    previous: &RestrictionSet,
) -> Vec<RestrictionEffect> {
    let mut effects = vec![RestrictionEffect::SetAppOpsUserRestrictions {
        user_id,
        effective: current.clone(),
    }];
    if current != previous {
        effects.push(RestrictionEffect::PropagateRestrictions {
            user_id,
            current: current.clone(),
            previous: previous.clone(),
        });
    }
    effects
}

fn unchanged_metadata_transition() -> UserMetadataTransition {
    UserMetadataTransition {
        changed: false,
        effects: Vec::new(),
        diagnostics: Vec::new(),
    }
}

fn remove_state_effects(user_id: i32, notify_activity_manager: bool) -> Vec<RemoveEffect> {
    let mut effects = Vec::with_capacity(if notify_activity_manager { 5 } else { 4 });
    if notify_activity_manager {
        effects.push(RemoveEffect::NotifyActivityManagerUserRemoved(user_id));
    }
    effects.extend([
        RemoveEffect::RemoveLockSettingsUser(user_id),
        RemoveEffect::DestroyStorageKey(user_id),
        RemoveEffect::CleanupPackageUser(user_id),
        RemoveEffect::DestroyUserData {
            user_id,
            storage_flags: STORAGE_FLAG_DE | STORAGE_FLAG_CE,
        },
    ]);
    effects
}

fn creation_restriction(user_type: &str) -> &'static str {
    match user_type {
        USER_TYPE_PROFILE_CLONE => "no_add_clone_profile",
        USER_TYPE_PROFILE_MANAGED => "no_add_managed_profile",
        _ => "no_add_user",
    }
}

fn eligible_for_pre_creation(details: &UserTypeDetails) -> bool {
    !details.is_profile() && details.name != USER_TYPE_FULL_RESTRICTED
}

fn valid_creation_time(now_millis: i64) -> i64 {
    const EPOCH_PLUS_30_YEARS: i64 = 30 * 365 * 24 * 60 * 60 * 1_000;
    if now_millis > EPOCH_PLUS_30_YEARS {
        now_millis
    } else {
        0
    }
}

fn legacy_type_for_upgrade(flags: u32) -> Result<&'static str, UserRegistryError> {
    if flags & FLAG_SYSTEM != 0 {
        return Ok(if flags & FLAG_FULL != 0 {
            USER_TYPE_FULL_SYSTEM
        } else {
            USER_TYPE_SYSTEM_HEADLESS
        });
    }
    match flags & (FLAG_GUEST | FLAG_RESTRICTED | FLAG_MANAGED_PROFILE | FLAG_DEMO) {
        0 => Ok(USER_TYPE_FULL_SECONDARY),
        FLAG_GUEST => Ok(USER_TYPE_FULL_GUEST),
        FLAG_RESTRICTED => Ok(USER_TYPE_FULL_RESTRICTED),
        FLAG_MANAGED_PROFILE => Ok(USER_TYPE_PROFILE_MANAGED),
        FLAG_DEMO => Ok(USER_TYPE_FULL_DEMO),
        _ => Err(UserRegistryError::InconsistentFlags(flags)),
    }
}

fn operation_error(code: i32, message: impl Into<String>) -> UserRegistryError {
    UserRegistryError::UserOperation {
        code,
        message: message.into(),
    }
}

fn best_effort(result: Result<Vec<LoadDiagnostic>, std::io::Error>) -> Vec<LoadDiagnostic> {
    result.unwrap_or_else(|error| vec![LoadDiagnostic::NonFatalWrite(error.to_string())])
}

fn remove_result(result: i32) -> RemoveTransition {
    RemoveTransition {
        result,
        effects: Vec::new(),
        diagnostics: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn registry(name: &str) -> (UserRegistry, PathBuf) {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let data = std::env::temp_dir().join(format!(
            "native-user-registry-{name}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&data).unwrap();
        let (registry, _) = UserRegistry::open(
            UserStore::under_data_directory(&data),
            UserProductConfig::aosp_cf_phone_userdebug(),
        )
        .unwrap();
        (registry, data)
    }

    fn secondary_request() -> CreateRequest {
        CreateRequest {
            name: Some("Secondary".into()),
            user_type: USER_TYPE_FULL_SECONDARY.into(),
            flags: 0,
            parent_id: USER_NULL,
            pre_create: false,
            override_restriction: false,
            caller_user_id: USER_SYSTEM,
            user_type_installable_packages: None,
            disallowed_packages: Vec::new(),
            now_wall_millis: 1_725_000_000_000,
            build_fingerprint: "fingerprint".into(),
        }
    }

    #[test]
    fn create_is_partial_on_disk_before_ordered_external_effects() {
        let (mut registry, data) = registry("create");
        let transition = registry.begin_create(secondary_request()).unwrap();
        assert_eq!(transition.user.id, 10);
        assert!(transition.user.partial);
        assert_eq!(transition.user.serial_number, 10);
        assert!(matches!(
            transition.effects[0],
            CreateEffect::CreateStorageKey { .. }
        ));
        assert!(matches!(
            transition.effects[1],
            CreateEffect::PrepareDeviceEncryptedStorage { .. }
        ));
        assert!(matches!(
            transition.effects[2],
            CreateEffect::CreateLockSettingsUser { .. }
        ));
        assert!(matches!(
            transition.effects[3],
            CreateEffect::CreatePackageUser { .. }
        ));
        assert_eq!(registry.user_ids(), vec![0]);

        let completed = registry.complete_create(10).unwrap();
        assert!(!completed.user.partial);
        assert_eq!(registry.user_ids(), vec![0, 10]);
        assert!(completed.user.base_restrictions.contains("no_sms"));
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn profile_creation_assigns_parent_group_and_exact_badges() {
        let (mut registry, data) = registry("profile");
        let mut request = secondary_request();
        request.user_type = USER_TYPE_PROFILE_MANAGED.into();
        request.parent_id = USER_SYSTEM;
        let pending = registry.begin_create(request).unwrap();
        assert_eq!(pending.user.profile_group_id, USER_SYSTEM);
        assert_eq!(pending.user.profile_badge, 0);
        assert!(registry.has_profile(USER_SYSTEM).unwrap());
        assert_eq!(registry.profile_ids(USER_SYSTEM, false), vec![USER_SYSTEM]);
        let completed = registry.complete_create(pending.user.id).unwrap();
        assert!(completed.user.base_restrictions.contains("no_wallpaper"));
        assert_eq!(registry.profile_ids(USER_SYSTEM, false), vec![0, 10]);
        assert!(registry.has_profile(USER_SYSTEM).unwrap());
        assert!(matches!(
            completed.immediate_post_create_effects[0],
            PostCreateEffect::PackageUserCreated { .. }
        ));
        assert_eq!(
            &completed.immediate_post_create_effects[1..3],
            &[
                PostCreateEffect::PutDefaultSecureSetting {
                    user_id: 10,
                    name: "managed_profile_contact_remote_search".into(),
                    value: "1".into(),
                },
                PostCreateEffect::PutDefaultSecureSetting {
                    user_id: 10,
                    name: "cross_profile_calendar_enabled".into(),
                    value: "1".into(),
                },
            ]
        );
        let filter_effects = &completed.immediate_post_create_effects[3..23];
        assert_eq!(filter_effects.len(), 20);
        assert!(matches!(
            &filter_effects[0],
            PostCreateEffect::AddDefaultCrossProfileIntentFilter {
                source_user_id: 10,
                target_user_id: USER_SYSTEM,
                flags: 2,
                ..
            }
        ));
        assert!(matches!(
            completed.immediate_post_create_effects.last(),
            Some(PostCreateEffect::DispatchUserAdded(_))
        ));
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn restriction_change_defers_write_and_posts_appops_before_propagation() {
        let (mut registry, data) = registry("restriction");
        let reapplied = registry.reapply_user_restrictions(USER_SYSTEM);
        assert!(!reapplied.changed);
        assert_eq!(reapplied.deferred_write, None);
        assert_eq!(reapplied.main_handler_effects.len(), 1);
        assert!(matches!(
            reapplied.main_handler_effects[0],
            RestrictionEffect::SetAppOpsUserRestrictions { .. }
        ));
        let transition = registry
            .set_base_restriction(USER_SYSTEM, "no_camera", true)
            .unwrap();
        assert!(transition.changed);
        assert_eq!(transition.deferred_write, Some(DeferredUserWrite::User(0)));
        assert!(matches!(
            transition.main_handler_effects[0],
            RestrictionEffect::SetAppOpsUserRestrictions { .. }
        ));
        assert!(matches!(
            transition.main_handler_effects[1],
            RestrictionEffect::PropagateRestrictions { .. }
        ));
        assert_eq!(transition.main_handler_effects.len(), 2);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn removal_marks_partial_before_appops_and_d03_stop() {
        let (mut registry, data) = registry("remove");
        let pending = registry.begin_create(secondary_request()).unwrap();
        assert!(registry.user_info(pending.user.id).is_none());
        assert!(registry.user_info(-1).is_none());
        assert!(registry.profile_ids(pending.user.id, false).is_empty());
        assert!(registry.profile_ids(-1, false).is_empty());
        registry.complete_create(pending.user.id).unwrap();
        assert_eq!(registry.profile_ids(pending.user.id, false), vec![pending.user.id]);
        let remove = registry.begin_remove(10, 0, 0, USER_NULL, false);
        assert_eq!(remove.result, REMOVE_RESULT_REMOVED);
        assert!(registry.user(10).unwrap().partial);
        // Public getUserInfo must keep a partial record visible once removal has started.
        assert!(registry.user_info(10).unwrap().partial);
        // Unlike getUserInfo, getProfiles excludes even an anchor currently being removed.
        assert!(registry.profile_ids(10, false).is_empty());
        assert!(registry.user(10).unwrap().flags & FLAG_DISABLED != 0);
        assert_eq!(remove.effects[0], RemoveEffect::RemoveAppOpsUser(10));
        assert_eq!(
            remove.effects[1],
            RemoveEffect::StopUser {
                user_id: 10,
                force: true
            }
        );
        assert_eq!(registry.user_ids(), vec![0, 10]);
        assert_eq!(registry.live_user_ids(), vec![0]);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn removal_waits_for_ordered_broadcast_before_transient_thread_cleanup() {
        let (mut registry, data) = registry("remove-callback-order");
        let user_id = registry.begin_create(secondary_request()).unwrap().user.id;
        registry.complete_create(user_id).unwrap();
        assert_eq!(
            registry
                .begin_remove(user_id, 0, 0, USER_NULL, false)
                .result,
            REMOVE_RESULT_REMOVED
        );

        let finish = registry.finish_remove(user_id);
        assert!(matches!(
            &finish.effects[..],
            [
                RemoveEffect::NotifyLifecycleListeners { user: Some(_) },
                RemoveEffect::BroadcastUserRemovedThenStartCleanupThread(id),
            ] if *id == user_id
        ));
        let cleanup = registry.cleanup_after_user_removed_broadcast(user_id);
        assert_eq!(
            cleanup.effects,
            vec![
                RemoveEffect::NotifyActivityManagerUserRemoved(user_id),
                RemoveEffect::RemoveLockSettingsUser(user_id),
                RemoveEffect::DestroyStorageKey(user_id),
                RemoveEffect::CleanupPackageUser(user_id),
                RemoveEffect::DestroyUserData {
                    user_id,
                    storage_flags: STORAGE_FLAG_DE | STORAGE_FLAG_CE,
                },
            ]
        );
        registry.commit_remove_metadata(user_id);
        assert_eq!(registry.user_ids(), vec![0]);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn precreated_removal_skips_lifecycle_and_user_removed_broadcast() {
        let (mut registry, data) = registry("remove-precreated");
        let mut request = secondary_request();
        request.pre_create = true;
        let user_id = registry.begin_create(request).unwrap().user.id;
        registry.complete_create(user_id).unwrap();
        assert_eq!(
            registry
                .begin_remove(user_id, 0, 0, USER_NULL, false)
                .result,
            REMOVE_RESULT_REMOVED
        );
        let finish = registry.finish_remove(user_id);
        assert_eq!(
            finish.effects,
            vec![
                RemoveEffect::NotifyActivityTaskManagerUserStopped(user_id),
                RemoveEffect::RemoveLockSettingsUser(user_id),
                RemoveEffect::DestroyStorageKey(user_id),
                RemoveEffect::CleanupPackageUser(user_id),
                RemoveEffect::DestroyUserData {
                    user_id,
                    storage_flags: STORAGE_FLAG_DE | STORAGE_FLAG_CE,
                },
            ]
        );
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn normal_current_user_removal_fails_without_mutating_user() {
        let (mut registry, data) = registry("deferred-remove");
        let pending = registry.begin_create(secondary_request()).unwrap();
        registry.complete_create(pending.user.id).unwrap();
        let remove = registry.begin_remove(10, 0, 10, USER_NULL, false);
        assert_eq!(remove.result, REMOVE_RESULT_ERROR_UNKNOWN);
        assert!(remove.effects.is_empty());
        assert!(!registry.user(10).unwrap().is_ephemeral());
        assert!(!registry.user(10).unwrap().partial);

        let deferred = registry.plan_remove_when_possible(10, 0, 10, USER_NULL, false);
        assert!(matches!(
            deferred,
            RemoveWhenPossiblePlan::Complete(RemoveTransition {
                result: REMOVE_RESULT_DEFERRED,
                ..
            })
        ));
        assert!(registry.user(10).unwrap().is_ephemeral());
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn full_user_removal_plan_lists_profiles_before_parent() {
        let (mut registry, data) = registry("remove-order");
        let mut full_request = secondary_request();
        full_request.flags = FLAG_MAIN;
        let full = registry.begin_create(full_request).unwrap().user.id;
        registry.complete_create(full).unwrap();
        let mut profile_request = secondary_request();
        profile_request.user_type = USER_TYPE_PROFILE_MANAGED.into();
        profile_request.parent_id = full;
        let profile = registry.begin_create(profile_request).unwrap().user.id;
        registry.complete_create(profile).unwrap();

        assert_eq!(registry.removal_order(full), vec![profile, full]);
        assert_eq!(
            registry.plan_remove_when_possible(full, 0, 0, USER_NULL, false),
            RemoveWhenPossiblePlan::Immediate {
                removal_order: vec![profile, full]
            }
        );
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn create_restriction_precedes_type_validation_and_unchecked_bypasses_it() {
        let (mut registry, data) = registry("create-restriction");
        registry
            .set_base_restriction(USER_SYSTEM, "no_add_user", true)
            .unwrap();
        let mut request = secondary_request();
        request.user_type = "invalid.type".into();
        let error = registry.begin_create(request.clone()).unwrap_err();
        assert!(matches!(
            error,
            UserRegistryError::UserOperation {
                code: USER_OPERATION_ERROR_UNKNOWN,
                ..
            }
        ));
        request.override_restriction = true;
        assert!(matches!(
            registry.begin_create(request),
            Err(UserRegistryError::InvalidUserType(_))
        ));
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn create_preflight_places_storage_query_after_validation_and_precreated_conversion() {
        let (mut registry, data) = registry("create-preflight");
        let mut invalid = secondary_request();
        invalid.user_type = "invalid.type".into();
        assert!(matches!(
            registry.preflight_create(invalid),
            Err(UserRegistryError::InvalidUserType(_))
        ));

        let mut precreate = secondary_request();
        precreate.pre_create = true;
        let precreated_id = registry.begin_create(precreate).unwrap().user.id;
        registry.complete_create(precreated_id).unwrap();
        assert_eq!(
            registry.make_initialized(precreated_id),
            Some(DeferredUserWrite::User(precreated_id))
        );

        let convert = secondary_request();
        assert!(matches!(
            registry.preflight_create(convert).unwrap(),
            CreatePreflight::Converted(CreateTransition {
                converted_from_pre_created: true,
                ..
            })
        ));
        assert!(!registry.user(precreated_id).unwrap().pre_created);

        let pending = match registry.preflight_create(secondary_request()).unwrap() {
            CreatePreflight::Pending(prepared) => prepared,
            CreatePreflight::Converted(_) => panic!("converted without a pre-created user"),
        };
        assert!(matches!(
            registry.begin_create_after_storage_check(pending, true),
            Err(UserRegistryError::UserOperation {
                code: USER_OPERATION_ERROR_LOW_STORAGE,
                ..
            })
        ));
        assert_eq!(registry.user_ids(), vec![0, precreated_id]);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn cached_ids_do_not_add_the_live_projection_removing_filter() {
        let (mut registry, data) = registry("user-all");

        let created = registry.begin_create(secondary_request()).unwrap();
        let removing_id = created.user.id;
        registry.complete_create(removing_id).unwrap();
        // `updateUserIds()` has no mRemovingUserIds predicate.  Production removal also marks the
        // record partial, but keeping the predicates independent prevents callers from silently
        // substituting getUsers(excludeDying = true) for UserManagerInternal.getUserIds().
        registry.add_removing_user_id(removing_id);

        let mut precreate = secondary_request();
        precreate.pre_create = true;
        let pending = registry.begin_create(precreate).unwrap();
        registry.complete_create(pending.user.id).unwrap();
        assert_eq!(registry.user_ids(), vec![0, removing_id]);
        assert_eq!(
            registry.user_ids_including_pre_created(),
            vec![0, removing_id, pending.user.id]
        );
        assert_eq!(registry.live_user_ids(), vec![0]);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn partial_visibility_and_serial_mapping_match_get_user_data_lu() {
        let (mut registry, data) = registry("partial-visibility");
        let pending = registry.begin_create(secondary_request()).unwrap();
        assert!(registry.user(pending.user.id).is_some());
        assert!(registry.user_info(pending.user.id).is_none());
        assert_eq!(registry.serial_number(pending.user.id), -1);
        assert_eq!(
            registry.user_account(pending.user.id).unwrap(),
            None,
            "getUserAccount uses the raw record"
        );
        assert!(
            registry
                .set_user_account(pending.user.id, Some("partial-account".into()))
                .changed
        );
        assert_eq!(
            registry.user_account(pending.user.id).unwrap().as_deref(),
            Some("partial-account")
        );

        registry.complete_create(pending.user.id).unwrap();
        assert_eq!(registry.serial_number(pending.user.id), 10);
        assert_eq!(registry.user_handle_for_serial(10), pending.user.id);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn metadata_mutations_emit_only_the_aosp_post_commit_effects() {
        let (mut registry, data) = registry("metadata");
        let pending = registry.begin_create(secondary_request()).unwrap();
        registry.complete_create(pending.user.id).unwrap();

        let renamed = registry.set_user_name(pending.user.id, Some("Renamed".into()));
        assert!(renamed.changed);
        assert_eq!(
            renamed.effects,
            vec![UserMetadataEffect::DispatchUserInfoChanged(pending.user.id)]
        );
        assert!(
            !registry
                .set_user_name(pending.user.id, Some("Renamed".into()))
                .changed
        );

        assert!(registry.set_user_admin(pending.user.id, true).changed);
        assert!(registry.user_info(pending.user.id).unwrap().is_admin());
        assert!(!registry.set_user_admin(pending.user.id, true).changed);
        assert!(registry.set_user_admin(pending.user.id, false).changed);

        let (accepted, changed) = registry.set_user_ephemeral(pending.user.id, true);
        assert!(accepted && changed.changed);
        let (accepted, changed) = registry.set_user_ephemeral(pending.user.id, false);
        assert!(accepted && changed.changed);

        let reopened = UserRegistry::open(
            UserStore::under_data_directory(&data),
            UserProductConfig::aosp_cf_phone_userdebug(),
        )
        .unwrap()
        .0;
        assert_eq!(
            reopened.user(pending.user.id).unwrap().name.as_deref(),
            Some("Renamed")
        );
        assert!(!reopened.user(pending.user.id).unwrap().is_admin());
        assert!(!reopened.user(pending.user.id).unwrap().is_ephemeral());
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn seed_account_persistence_and_initialized_filter_match_api34() {
        let (mut registry, data) = registry("seed");
        let pending = registry.begin_create(secondary_request()).unwrap();
        registry.complete_create(pending.user.id).unwrap();
        let seed = SeedAccountData {
            name: Some("name".into()),
            account_type: Some("type".into()),
            options: Some(PersistedNode::empty("seedAccountOptions")),
        };
        assert!(
            registry
                .set_seed_account_data(pending.user.id, seed.clone(), true)
                .changed
        );
        assert!(registry.some_user_has_seed_account("name", "type"));
        assert_eq!(registry.seed_account_data(pending.user.id), Some(seed));

        assert_eq!(
            registry.make_initialized(pending.user.id),
            Some(DeferredUserWrite::User(pending.user.id))
        );
        assert!(!registry.some_user_has_seed_account("name", "type"));
        registry.flush_deferred_write(DeferredUserWrite::User(pending.user.id));
        assert!(registry.clear_seed_account_data(pending.user.id).changed);
        assert_eq!(
            registry.seed_account_data(pending.user.id),
            Some(SeedAccountData {
                name: None,
                account_type: None,
                options: None,
            })
        );
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn default_guest_restrictions_update_each_guest_before_user_list_write() {
        let (mut registry, data) = registry("guest-restrictions");
        let mut request = secondary_request();
        request.user_type = USER_TYPE_FULL_GUEST.into();
        let guest_id = registry.begin_create(request).unwrap().user.id;
        registry.complete_create(guest_id).unwrap();

        let replacement = restrictions(&["no_camera", "no_sms"]);
        let transition = registry.begin_set_default_guest_restrictions(replacement.clone());
        assert_eq!(transition.guest_transitions.len(), 1);
        let (id, guest_transition) = &transition.guest_transitions[0];
        assert_eq!(*id, guest_id);
        assert_eq!(
            guest_transition.deferred_write,
            Some(DeferredUserWrite::User(guest_id))
        );
        assert!(matches!(
            guest_transition.main_handler_effects.first(),
            Some(RestrictionEffect::SetAppOpsUserRestrictions { .. })
        ));
        assert_eq!(registry.default_guest_restrictions(), replacement);
        registry.persist_default_guest_restrictions();

        registry
            .set_base_restriction(USER_SYSTEM, "no_remove_user", true)
            .unwrap();
        assert!(!registry.mark_guest_for_deletion(guest_id, USER_SYSTEM).0);
        registry
            .set_base_restriction(USER_SYSTEM, "no_remove_user", false)
            .unwrap();
        assert!(registry.mark_guest_for_deletion(guest_id, USER_SYSTEM).0);
        assert!(registry.guest_users().is_empty());
        assert!(registry.user(guest_id).unwrap().guest_to_remove);
        assert!(!registry.user(guest_id).unwrap().is_enabled());
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn type_limits_profile_relationships_and_boot_selection_match_reference_product() {
        let (mut registry, data) = registry("queries");
        assert!(registry.user_type_enabled(USER_TYPE_FULL_SECONDARY));
        assert!(!registry.user_type_enabled("missing"));
        assert_eq!(
            registry.remaining_creatable_user_count(USER_TYPE_FULL_SECONDARY),
            3
        );
        assert_eq!(
            registry.remaining_creatable_profile_count(
                USER_TYPE_PROFILE_MANAGED,
                USER_SYSTEM,
                false
            ),
            1
        );

        let mut secondary = secondary_request();
        secondary.flags = FLAG_MAIN;
        let secondary_id = registry.begin_create(secondary).unwrap().user.id;
        registry.complete_create(secondary_id).unwrap();
        let mut profile = secondary_request();
        profile.user_type = USER_TYPE_PROFILE_MANAGED.into();
        profile.parent_id = secondary_id;
        let profile_id = registry.begin_create(profile).unwrap().user.id;
        registry.complete_create(profile_id).unwrap();
        assert!(registry.is_same_profile_group(secondary_id, profile_id));
        assert_eq!(registry.profile_parent_id(profile_id), secondary_id);
        assert_eq!(
            registry.profile_ids_of_type(secondary_id, Some(USER_TYPE_PROFILE_MANAGED), false),
            vec![profile_id]
        );
        assert_eq!(
            registry.remaining_creatable_profile_count(
                USER_TYPE_PROFILE_MANAGED,
                secondary_id,
                false
            ),
            0
        );

        registry.set_boot_user(secondary_id);
        assert_eq!(registry.boot_user(USER_SYSTEM).unwrap(), secondary_id);
        registry.set_boot_user(9999);
        assert_eq!(registry.boot_user(USER_SYSTEM).unwrap(), USER_SYSTEM);
        fs::remove_dir_all(data).unwrap();
    }
}
