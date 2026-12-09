// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Process-local `UserManagerInternal` snapshot consumed by other system-server owners.
//!
//! User retains the mutable registry and its lock. Consumers receive only the exact narrow reads
//! they use, and no consumer can mutate or retain a `UserRecord` beyond one read transaction.

#[cfg(not(native_services_image))]
extern crate self as native_user_client;
#[cfg(not(native_services_image))]
extern crate native_user_state;

use crate::native_user_state::UserRegistry;
pub use crate::native_user_state::{
    IntentFilter as UserIntentFilter, RestrictionSet as UserRestrictionSet,
    SystemPackage as UserSystemPackage, UserDataPreparerPackageLock,
    UserDataPreparerPackageLockGuard, UserRecord as UserLifecycleRecord,
};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use native_monitor_client::Monitor as ReentrantMonitor;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}


/// Opaque guard retaining PackageManager's existing reentrant mutation monitor.
///
/// Keeping this contract in User's process-local client boundary lets Package provide the real
/// lock without depending on User's Binder/service implementation.
pub trait UserPackageLockGuard {}

/// PackageManager's one outer monitor shared with UserManagerService during user mutations.
pub trait UserPackageLock: Send + Sync + 'static {
    /// Acquires PackageManager's reentrant mutation monitor for one User operation.
    fn acquire_user_mutation(&self) -> Result<Box<dyn UserPackageLockGuard + '_>, String>;
}

/// Narrow Package effects consumed by UserManagerService.
#[cfg(target_os = "android")]
pub type UserPackageAppDataFailure = native_handler_runtime::CallbackFailure;
/// Host-only Package test contracts have no Android Throwable runtime.
#[cfg(not(target_os = "android"))]
pub type UserPackageAppDataFailure = String;

/// Narrow Package effects consumed by UserManagerService.
pub trait UserPackageEffects: Send + Sync + 'static {
    /// Enumerates current parsed PackageState records for the original user-type policy query.
    /// No Package facts are captured when UserSystemPackageInstaller is constructed.
    fn system_packages(&self) -> Result<Vec<UserSystemPackage>, String>;
    /// Validates a package name using PackageManager's authority.
    fn validate_package_name(&self, package_name: &str) -> Result<(), String>;
    /// Resolves a package UID in one Android user.
    fn package_uid(&self, package_name: &str, user_id: i32) -> Result<Option<u32>, String>;
    /// Returns PackagePartitions' validated fingerprint from the same live Package snapshot used
    /// for boot reconciliation. User compares this with `lastLoggedInFingerprint`; it must not
    /// substitute `Build.FINGERPRINT` or rediscover mounted partitions.
    fn package_partitions_fingerprint(&self) -> Result<String, String>;
    /// Creates PackageManager state for a newly created user.
    fn create_new_user(
        &self,
        user_id: i32,
        user_type_installable_packages: Option<&BTreeSet<String>>,
        disallowed_packages: &[String],
    ) -> Result<(), String>;
    /// Completes PackageManager's post-create hook for a new or converted user.
    fn on_new_user_created(
        &self,
        user_id: i32,
        converted_from_pre_created: bool,
    ) -> Result<(), String>;
    /// Installs one default cross-profile intent filter owned by PackageManager.
    fn add_default_cross_profile_intent_filter(
        &self,
        source_user_id: i32,
        target_user_id: i32,
        filter: &UserIntentFilter,
        flags: u32,
    ) -> Result<(), String>;
    /// Reconciles application data for one user and storage mode.
    fn reconcile_apps_data(
        &self,
        user_id: i32,
        storage_flags: i32,
        migrate_apps_data: bool,
    ) -> Result<(), UserPackageAppDataFailure>;
    /// Removes PackageManager state for a deleted user.
    fn cleanup_user(&self, user_id: i32) -> Result<(), String>;
}

/// Narrow AppOps lifecycle/restriction effects consumed by UserManagerService.
pub trait UserAppOpsEffects: Send + Sync + 'static {
    /// Replaces AppOps user restrictions with User's current effective set.
    fn set_user_restrictions(
        &self,
        user_id: i32,
        restrictions: &UserRestrictionSet,
    ) -> Result<(), String>;
    /// Removes AppOps state owned by a deleted user.
    fn remove_user(&self, user_id: i32) -> Result<(), String>;
}

/// Result of ActivityManager's asynchronous `stopUser` request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserStopResult {
    /// AMS accepted the request and owns its asynchronous completion callback.
    Accepted,
    /// AMS rejected the request and did not retain its callback.
    Rejected,
}

/// Completion from ActivityManager's existing user-stop callback path.
pub trait UserStopCallback: Send + Sync + 'static {
    /// Called exactly once from ActivityManager's existing UserController Handler after the user
    /// has reached the stopped state.  `stop_user` must never invoke this inline.
    fn user_stopped(&self, user_id: i32);

    /// Called exactly once from ActivityManager's existing UserController Handler if the accepted
    /// stop is later aborted.  `stop_user` must never invoke this inline.
    fn user_stop_aborted(&self, user_id: i32);
}

/// Narrow ActivityManager effects consumed by UserManagerService.
pub trait UserActivityManagerEffects: Send + Sync + 'static {
    /// Returns ActivityManagerInternal's one atomic current/target-user pair used by every User
    /// removal preflight.  The target is `USER_NULL` when no switch is in progress.  Older D03
    /// attachments deliberately fail closed: User must never trust IDs carried by its Binder
    /// caller or combine two independently sampled AMS reads.
    fn current_and_target_user_ids(&self) -> Result<(i32, i32), String> {
        Err("ActivityManager current/target user projection is not attached".to_owned())
    }

    /// Submits API-34 `ActivityManager.stopUser` to UserController.  `Accepted` means ownership of
    /// `callback` transferred to AMS until one asynchronous terminal callback; it does not mean
    /// the user is already stopped.  A rejected request must not retain or invoke the callback.
    fn stop_user(
        &self,
        user_id: i32,
        force: bool,
        callback: Arc<dyn UserStopCallback>,
    ) -> Result<UserStopResult, String>;

    /// Submits API-34 `startUserInBackground` for a newly pre-created user.
    fn start_pre_created_user(&self, user_id: i32) -> Result<(), String>;

    /// Takes AMS's synchronous running-user snapshot before User takes its restrictions lock.
    fn running_user_ids(&self) -> Result<Vec<i32>, String>;

    /// Returns ActivityManager's committed current user for
    /// `DISALLOW_RUN_IN_BACKGROUND` restriction application.
    fn current_user_id(&self) -> Result<i32, String>;

    /// Submits the same `stopUser(userId, false, null)` path used by
    /// `UserRestrictionsUtils`; no synthetic completion callback may be installed.
    fn stop_user_without_callback(
        &self,
        user_id: i32,
        force: bool,
    ) -> Result<UserStopResult, String>;

    /// Calls `ActivityManagerInternal.onUserRemoved` synchronously on the explicit cleanup thread,
    /// before User starts LockSettings/key/Package/data removal.
    fn on_user_removed(&self, user_id: i32) -> Result<(), String>;
}

/// Completion after AMS finishes the ordered `USER_REMOVED` broadcast.
pub trait UserRemovedBroadcastCompletion: Send + Sync + 'static {
    /// Invoked exactly once by D03's ordered-broadcast completion path, on the D03 Handler/Looper
    /// which owns that completion.  The broadcast adapter must not call this inline from
    /// `broadcast_user_removed` and must release it after the call.
    fn broadcast_finished(&self);
}

/// User/profile broadcasts produced by User and delivered by D03's existing broadcast authority.
///
/// Implementations enqueue through AMS's real BroadcastQueue/Handler topology.  The managed
/// profile manifest stage delegates to the existing DevicePolicy owner before D03's registered
/// delivery.  This adapter owns no broadcast, DevicePolicy, listener, or restriction state.
pub trait UserBroadcastEffects: Send + Sync + 'static {
    /// Sends `ACTION_USER_ADDED` to all users with `MANAGE_USERS`, include-background and
    /// registered-only-before-boot semantics.  For a profile, the matching parent-targeted
    /// registered-only foreground `ACTION_PROFILE_ADDED` follows it.
    fn broadcast_user_added(&self, user: &UserLifecycleRecord) -> Result<(), String>;

    /// Sends managed-profile manifest delivery first when applicable, then the parent-targeted
    /// registered-only foreground managed/general profile removal broadcasts.
    fn broadcast_profile_removed(
        &self,
        parent_id: i32,
        profile_id: i32,
        user_type: &str,
    ) -> Result<(), String>;

    /// Sends registered-only `ACTION_USER_INFO_CHANGED` to all users.
    fn broadcast_user_info_changed(&self, user_id: i32) -> Result<(), String>;

    /// Sends parent-targeted registered-only foreground `ACTION_PROFILE_ADDED`.
    fn broadcast_profile_added(&self, parent_id: i32, profile_id: i32) -> Result<(), String>;

    /// Enqueues `ACTION_USER_REMOVED` to all users with `MANAGE_USERS` and include-background
    /// semantics.  `Ok` transfers completion ownership until ordered delivery completes; `Err`
    /// must release it without invocation.
    fn broadcast_user_removed(
        &self,
        user_id: i32,
        completion: Arc<dyn UserRemovedBroadcastCompletion>,
    ) -> Result<(), String>;

    /// Sends `ACTION_USER_RESTRICTIONS_CHANGED` as the target user with registered-only and
    /// most-recent delivery-group semantics.
    fn broadcast_user_restrictions_changed(&self, user_id: i32) -> Result<(), String>;

    /// Sends the unordered all-user `ACTION_AIRPLANE_MODE_CHANGED` emitted when a newly applied
    /// restriction turns airplane mode off.
    fn broadcast_airplane_mode_changed(&self, enabled: bool) -> Result<(), String>;
}

/// External effects of API-34 `UserRestrictionsUtils.applyUserRestrictions`.
///
/// The User owner retains effective/applied state and listener ordering.  This adapter applies
/// the concrete Settings/service effects owned elsewhere and does not send the final broadcast.
pub trait UserRestrictionEffects: Send + Sync + 'static {
    /// Applies changed system-owned restriction effects before listener notification.
    fn apply_system_user_restrictions(
        &self,
        user_id: i32,
        current: &UserRestrictionSet,
        previous: &UserRestrictionSet,
    ) -> Result<(), String>;
}

/// Result of the live `LocalServices.getService(VoiceInteractionManagerInternal.class)` lookup.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserVoiceInteractionResult {
    /// No VoiceInteraction local service was registered at lookup time.
    NotRegistered,
    /// The registered VoiceInteraction owner accepted the conversion notification.
    Notified,
}

/// Process-local VoiceInteractionManagerInternal lookup and callback used only when converting a
/// pre-created user.  The implementation performs the live lookup at call time; construction-time
/// absence must not be cached because VoiceInteraction can register after User construction.
pub trait UserVoiceInteractionEffects: Send + Sync + 'static {
    /// Performs the live local-service lookup and notifies a pre-created-user conversion.
    fn on_pre_created_user_conversion(
        &self,
        user_id: i32,
    ) -> Result<UserVoiceInteractionResult, String>;
}

/// User-owned process-local restriction listener, mirroring `UserManagerInternal`.
pub trait UserRestrictionsListener: Send + Sync + 'static {
    /// Receives one effective-restrictions change after concrete effects are applied.
    fn on_user_restrictions_changed(
        &self,
        user_id: i32,
        current: &UserRestrictionSet,
        previous: &UserRestrictionSet,
    ) -> Result<(), String>;
}

/// User-owned process-local lifecycle listener, mirroring `UserManagerInternal`.
/// Implementations must not block the calling thread.
pub trait UserLifecycleListener: Send + Sync + 'static {
    /// Receives one committed user creation.
    fn on_user_created(&self, _user: &UserLifecycleRecord) -> Result<(), String> {
        Ok(())
    }

    /// Receives one committed user removal, including a missing prior record when applicable.
    fn on_user_removed(&self, _user: Option<&UserLifecycleRecord>) -> Result<(), String> {
        Ok(())
    }
}

#[derive(Default)]
struct UserListenerRegistry {
    restriction_listeners: Mutex<Vec<Arc<dyn UserRestrictionsListener>>>,
    lifecycle_monitor: ReentrantMonitor,
    lifecycle_listeners: Mutex<Vec<Arc<dyn UserLifecycleListener>>>,
}

/// Cloneable local-service handle over the User owner's registry.
#[derive(Clone)]
pub struct UserSnapshotAuthority {
    registry: Arc<RwLock<UserRegistry>>,
    listeners: Arc<UserListenerRegistry>,
}

/// User-owner-only half of the local service.  `NativeUserAuthority` retains this capability so
/// read/listener consumers cannot manufacture lifecycle events.
#[derive(Clone)]
pub struct UserListenerDispatcher {
    listeners: Arc<UserListenerRegistry>,
}

impl UserSnapshotAuthority {
    /// UserManagerInternal.getUserProperties(userId) projection used only after AMS observes a
    /// started user. Null user remains null; overrides precede user-type defaults.
    pub fn credential_shareable_with_parent(&self, user_id: i32)
        -> Result<Option<bool>, String> {
        let registry = self.registry.read().map_err(|_| "User registry read lock poisoned")?;
        let Some(user) = registry.user_info(user_id) else { return Ok(None); };
        let details = registry.config().user_types.get(&user.user_type)
            .ok_or_else(|| format!("unknown User type {} for user {}",
                user.user_type, user.id))?;
        let value = user.user_properties.get("credentialShareableWithParent")
            .or_else(|| details.default_user_properties.get("credentialShareableWithParent"))
            .and_then(|value| value.as_bool())
            .ok_or_else(|| format!("User {} lacks credentialShareableWithParent property",
                user.id))?;
        Ok(Some(value))
    }

    /// Same UserManagerInternal.getUserProperties projection for Package's original HOME
    /// resolver strategy. A non-profile/null user cannot select the no-filtering strategy.
    pub fn cross_profile_intent_resolution_strategy(&self, user_id: i32)
        -> Result<Option<i32>, String> {
        let registry = self.registry.read().map_err(|_| "User registry read lock poisoned")?;
        let Some(user) = registry.user_info(user_id).filter(|user| user.is_profile()) else {
            return Ok(None);
        };
        let details = registry.config().user_types.get(&user.user_type)
            .ok_or_else(|| format!("unknown User type {} for user {}", user.user_type, user.id))?;
        Ok(Some(user.user_properties.get("crossProfileIntentResolutionStrategy")
            .or_else(|| details.default_user_properties.get("crossProfileIntentResolutionStrategy"))
            .and_then(|value| value.as_i32()).unwrap_or(0)))
    }

    /// Canonical UserProperties.getInheritDevicePolicy used by the policy engine's original
    /// profile-removal suffix. Overrides precede the same user-type defaults.
    pub fn inherit_device_policy_from_parent(&self, user_id: i32) -> Result<Option<bool>, String> {
        let registry = self.registry.read().map_err(|_| "User registry read lock poisoned")?;
        let Some(user) = registry.user_info(user_id) else { return Ok(None); };
        let details = registry.config().user_types.get(&user.user_type)
            .ok_or_else(|| format!("unknown User type {} for user {}", user.user_type, user.id))?;
        Ok(Some(user.user_properties.get("inheritDevicePolicy")
            .or_else(|| details.default_user_properties.get("inheritDevicePolicy"))
            .and_then(|value| value.as_i32()).unwrap_or(0) == 1))
    }
    /// Original getAliveUsers plus UserInfo.supportsSwitchTo, from one users-lock snapshot.
    pub fn alive_user_switchability(&self) -> Result<Vec<(u32, bool)>, String> {
        let registry = self.registry.read().map_err(|_| "User registry read lock poisoned")?;
        let headless = registry.config().can_switch_to_headless_system_user;
        registry.get_users(true, true, true).into_iter().map(|user| {
            let id = u32::try_from(user.id).map_err(|_| "negative Android user ID")?;
            Ok((id, user.supports_switch_to(headless)))
        }).collect()
    }

    /// Creates the paired consumer and owner halves of one Native User local service.
    pub fn new(registry: Arc<RwLock<UserRegistry>>) -> (Self, UserListenerDispatcher) {
        let listeners = Arc::new(UserListenerRegistry::default());
        (
            Self {
                registry,
                listeners: Arc::clone(&listeners),
            },
            UserListenerDispatcher { listeners },
        )
    }

    /// Adds one restriction listener to User's authoritative local-service registry.  Duplicate
    /// registrations are retained, matching API-34 `ArrayList.add`.
    pub fn add_user_restrictions_listener(&self, listener: Arc<dyn UserRestrictionsListener>) {
        lock_unpoisoned(&self.listeners.restriction_listeners).push(listener);
    }

    /// Removes the first identity-equal restriction listener.
    pub fn remove_user_restrictions_listener(
        &self,
        listener: &Arc<dyn UserRestrictionsListener>,
    ) -> bool {
        let mut listeners = lock_unpoisoned(&self.listeners.restriction_listeners);
        let Some(index) = listeners
            .iter()
            .position(|registered| {
                std::ptr::eq(
                    Arc::as_ptr(registered) as *const (),
                    Arc::as_ptr(listener) as *const (),
                )
            })
        else {
            return false;
        };
        listeners.remove(index);
        true
    }

    /// Adds one lifecycle listener under User's API-34 reentrant monitor.
    pub fn add_user_lifecycle_listener(&self, listener: Arc<dyn UserLifecycleListener>) {
        let _monitor = self.listeners.lifecycle_monitor.enter();
        lock_unpoisoned(&self.listeners.lifecycle_listeners).push(listener);
    }

    /// Removes the first identity-equal lifecycle listener.  A lifecycle callback may re-enter
    /// this method on its current Handler thread without deadlocking.
    pub fn remove_user_lifecycle_listener(
        &self,
        listener: &Arc<dyn UserLifecycleListener>,
    ) -> bool {
        let _monitor = self.listeners.lifecycle_monitor.enter();
        let mut listeners = lock_unpoisoned(&self.listeners.lifecycle_listeners);
        let Some(index) = listeners
            .iter()
            .position(|registered| {
                std::ptr::eq(
                    Arc::as_ptr(registered) as *const (),
                    Arc::as_ptr(listener) as *const (),
                )
            })
        else {
            return false;
        };
        listeners.remove(index);
        true
    }

    /// Mirrors `UserManagerInternal.exists`, including partial and pre-created users.
    pub fn exists(&self, user_id: u32) -> Result<bool, String> {
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))?;
        self.exists_no_checks(user_id)
    }

    /// LocalService.exists -> getUserInfoNoChecks: same mUsers authority and signed lookup,
    /// with no Binder permission, partial-user filtering or system-ready prerequisite.
    pub fn exists_no_checks(&self, user_id: i32) -> Result<bool, String> {
        let registry = self
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?;
        Ok(registry.user(user_id).is_some())
    }

    /// Lock-scoped `UserManagerInternal.getUserInfo` projection used by AMS lifecycle code.
    pub fn user_record(&self, user_id: u32) -> Result<Option<UserLifecycleRecord>, String> {
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))?;
        self.user_record_signed(user_id)
    }

    /// Original LocalService.getUserInfo signed lookup, including USER_ALL and partial users.
    /// Negative IDs still enter the same mUsers read, rather than bypassing its lock.
    pub fn user_record_signed(&self, user_id: i32) -> Result<Option<UserLifecycleRecord>, String> {
        Ok(self
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .user(user_id)
            .cloned())
    }

    /// UserManagerService.getUserInfo's original partial/removing-user visibility, distinct
    /// from LocalService's raw UserRecord reads. Returned fields are one owned lock-scoped copy.
    pub fn user_info(&self, user_id: i32) -> Result<Option<UserLifecycleRecord>, String> {
        Ok(self.registry.read().map_err(|_| "User registry read lock poisoned")?
            .user_info(user_id).cloned())
    }

    /// Mirrors cached `UserManagerInternal.getUserIds`.  Each API-34 `updateUserIds()` refresh
    /// excludes partial and pre-created records, but beginning removal does not refresh that cache
    /// and this method does not add the independent `excludeDying`/`mRemovingUserIds` filter used
    /// by `getUsers(true)`.  Keeping this exact projection is important for callers such as
    /// DomainVerification.
    pub fn get_user_ids(&self) -> Result<Vec<u32>, String> {
        self.registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .user_ids()
            .into_iter()
            .map(|user_id| {
                u32::try_from(user_id)
                    .map_err(|_| format!("User registry contains negative user ID {user_id}"))
            })
            .collect()
    }

    /// DPMS's LocalService.getUsers(true) -> getUsersInternal(true, true, true), not
    /// the permission-checked Binder entry. Preserve the owner's signed IDs and order.
    /// Rust lock poisoning is not an Android query exception; like the original monitor,
    /// this read continues to use the same authoritative state, never a fallback snapshot.
    pub fn users_excluding_dying_ids(&self) -> Vec<i32> {
        self.registry.read().unwrap_or_else(|poisoned| poisoned.into_inner())
            .get_users(true, true, true).into_iter().map(|user| user.id).collect()
    }

    /// Projects `UserManagerService.getUsers(true, excludeDying, excludePreCreated)` IDs.
    /// Unlike cached getUserIds, this consults the live removal and pre-creation state.
    pub fn queried_user_ids(
        &self, exclude_dying: bool, exclude_pre_created: bool,
    ) -> Result<Vec<u32>, String> {
        self.registry.read().map_err(|_| "User registry read lock poisoned".to_owned())?
            .get_users(true, exclude_dying, exclude_pre_created).into_iter()
            .map(|user| u32::try_from(user.id)
                .map_err(|_| format!("User registry contains negative user ID {}", user.id)))
            .collect()
    }

    /// Mirrors `UserManagerInternal.getProfileIds` under one User registry read lock.  The
    /// result includes the anchor user when eligible and excludes partial/removing profiles;
    /// `enabled_only` additionally excludes disabled records.
    pub fn profile_ids(&self, user_id: u32, enabled_only: bool) -> Result<Vec<u32>, String> {
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))?;
        self.registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .profile_ids(user_id, enabled_only)
            .into_iter()
            .map(|profile_id| {
                u32::try_from(profile_id)
                    .map_err(|_| format!("User registry contains negative profile ID {profile_id}"))
            })
            .collect()
    }

    /// LocalService.getProfileIds keeps signed Android user IDs and the original ascending
    /// mUsers iteration order. This is one read of the live User registry, not UserProfiles.
    pub fn profile_ids_signed(&self, user_id: i32, enabled_only: bool) -> Result<Vec<i32>, String> {
        Ok(self.registry.read().map_err(|_| "User registry read lock poisoned".to_owned())?
            .profile_ids(user_id, enabled_only))
    }

    /// PMS.updateFlagsForPackage calls UMS.hasProfile(USER_SYSTEM), not getProfileIds.
    /// This read deliberately includes partial, removing, disabled and pre-created profiles.
    pub fn system_user_has_profile(&self) -> Result<bool, String> {
        self.registry.read().map_err(|_| "User registry read lock poisoned".to_owned())?
            .has_profile(0).map_err(|error| error.to_string())
    }

    /// Current profile-group cache seed consumed once by UserController.onSystemReady.  This is
    /// API-34 `getUsers(excludeDying = false)`: partial and pre-created records are excluded, but
    /// no separate removing-user predicate is added.
    pub fn profile_group_snapshot(&self) -> Result<Vec<(u32, u32)>, String> {
        let registry = self
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?;
        let mut groups = Vec::new();
        for user in registry.get_users(
            /* exclude_partial= */ true, /* exclude_dying= */ false,
            /* exclude_pre_created= */ true,
        ) {
            if user.profile_group_id < 0 {
                continue;
            }
            groups.push((
                u32::try_from(user.id)
                    .map_err(|_| format!("User registry contains negative user ID {}", user.id))?,
                u32::try_from(user.profile_group_id).map_err(|_| {
                    format!(
                        "User registry contains negative profile parent {}",
                        user.profile_group_id
                    )
                })?,
            ));
        }
        Ok(groups)
    }

    /// Mirrors `UserManager.getUsers()` for AppOps' `USER_ALL` expansion.
    pub fn live_user_ids(&self) -> Result<Vec<u32>, String> {
        self.registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .live_user_ids()
            .into_iter()
            .map(|user_id| {
                u32::try_from(user_id)
                    .map_err(|_| format!("User registry contains negative user ID {user_id}"))
            })
            .collect()
    }

    /// Mirrors UserManagerService's cached IDs including pre-created users. The User owner keeps
    /// the registry authoritative, so this is one lock-scoped snapshot rather than a cache or
    /// copied projection in a consumer.
    pub fn user_ids_including_pre_created(&self) -> Result<Vec<u32>, String> {
        self.registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .user_ids_including_pre_created()
            .into_iter()
            .map(|user_id| {
                u32::try_from(user_id)
                    .map_err(|_| format!("User registry contains negative user ID {user_id}"))
            })
            .collect()
    }

    /// Mirrors Permission's `UserUtils.isUserExistent` alive-user handle projection.
    pub fn is_user_existent(&self, user_id: u32) -> Result<bool, String> {
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))?;
        Ok(self
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .live_user_ids()
            .contains(&user_id))
    }

    /// Returns one effective UserManager restriction for Role's shell cross-user gate.
    pub fn has_user_restriction(&self, user_id: u32, restriction: &str) -> Result<bool, String> {
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))?;
        Ok(self
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .effective_restrictions(user_id)
            .contains(restriction))
    }

    /// Mirrors `UserManagerInternal.isSameProfileGroup` for ActivityManager's incoming-user gate.
    pub fn is_same_profile_group(&self, user_id: u32, other_user_id: u32) -> Result<bool, String> {
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))?;
        let other_user_id = i32::try_from(other_user_id)
            .map_err(|_| format!("Android user ID {other_user_id} exceeds the signed range"))?;
        Ok(self
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .is_same_profile_group(user_id, other_user_id))
    }

    /// Returns the profile parent, or the input user for a full user or an unknown user.
    pub fn profile_parent_id(&self, user_id: i32) -> Result<i32, String> {
        // UserManagerInternal.getProfileParentId accepts the original signed Android user
        // identifier. Unknown/special users return themselves, not a Native range error.
        Ok(self
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .profile_parent_id(user_id))
    }
}

impl UserListenerDispatcher {
    /// User-owner dispatch half of `dispatchUserAdded`.  Notification holds the live-list
    /// reentrant monitor exactly as API 34.
    pub fn notify_user_created(&self, user: &UserLifecycleRecord) -> Result<(), String> {
        let _monitor = self.listeners.lifecycle_monitor.enter();
        let mut index = 0;
        loop {
            let listener = {
                let listeners = lock_unpoisoned(&self.listeners.lifecycle_listeners);
                listeners.get(index).cloned()
            };
            let Some(listener) = listener else {
                break;
            };
            listener.on_user_created(user)?;
            index += 1;
        }
        Ok(())
    }

    /// User-owner dispatch half of `finishRemoveUser`.
    pub fn notify_user_removed(&self, user: Option<&UserLifecycleRecord>) -> Result<(), String> {
        let _monitor = self.listeners.lifecycle_monitor.enter();
        let mut index = 0;
        loop {
            let listener = {
                let listeners = lock_unpoisoned(&self.listeners.lifecycle_listeners);
                listeners.get(index).cloned()
            };
            let Some(listener) = listener else {
                break;
            };
            listener.on_user_removed(user)?;
            index += 1;
        }
        Ok(())
    }

    /// User-owner dispatch half of restriction propagation.  API 34 snapshots this registry under
    /// its lock, then calls the snapshot with no listener lock held.
    pub fn notify_user_restrictions_changed(
        &self,
        user_id: i32,
        current: &UserRestrictionSet,
        previous: &UserRestrictionSet,
    ) -> Result<(), String> {
        let listeners = lock_unpoisoned(&self.listeners.restriction_listeners).clone();
        for listener in listeners {
            listener.on_user_restrictions_changed(user_id, current, previous)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_user_state::{
        CreateRequest, UserProductConfig, UserStore, USER_NULL, USER_SYSTEM,
        USER_TYPE_FULL_SECONDARY,
    };
    use std::fs;
    use std::path::PathBuf;
    use std::process;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    fn temp_root() -> PathBuf {
        std::env::temp_dir().join(format!(
            "native-user-client-{}-{}",
            process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn local_snapshot_reads_the_user_owner_without_copying_state() {
        let root = temp_root();
        let (mut registry, _) = UserRegistry::open(
            UserStore::under_data_directory(&root),
            UserProductConfig::aosp_cf_phone_userdebug(),
        )
        .unwrap();
        registry
            .set_base_restriction(0, "no_debugging_features", true)
            .unwrap();
        let (authority, _dispatcher) = UserSnapshotAuthority::new(Arc::new(RwLock::new(registry)));

        assert!(authority.exists(0).unwrap());
        assert!(!authority.exists(10).unwrap());
        assert_eq!(authority.get_user_ids().unwrap(), vec![0]);
        assert_eq!(authority.profile_ids(0, false).unwrap(), vec![0]);
        assert_eq!(authority.live_user_ids().unwrap(), vec![0]);
        assert!(authority.is_user_existent(0).unwrap());
        assert!(!authority.is_user_existent(10).unwrap());
        assert!(authority
            .has_user_restriction(0, "no_debugging_features")
            .unwrap());
        assert!(!authority
            .has_user_restriction(10, "no_debugging_features")
            .unwrap());

        fs::remove_dir_all(root).unwrap();
    }

    fn secondary_request(pre_create: bool) -> CreateRequest {
        CreateRequest {
            name: Some("Secondary".into()),
            user_type: USER_TYPE_FULL_SECONDARY.into(),
            flags: 0,
            parent_id: USER_NULL,
            pre_create,
            override_restriction: pre_create,
            caller_user_id: USER_SYSTEM,
            user_type_installable_packages: None,
            disallowed_packages: Vec::new(),
            now_wall_millis: 1_725_000_000_000,
            build_fingerprint: "fingerprint".into(),
        }
    }

    #[test]
    fn get_user_ids_is_live_and_keeps_the_aosp_partial_precreated_removal_projection() {
        let root = temp_root();
        let (registry, _) = UserRegistry::open(
            UserStore::under_data_directory(&root),
            UserProductConfig::aosp_cf_phone_userdebug(),
        )
        .unwrap();
        let registry = Arc::new(RwLock::new(registry));
        let (authority, _dispatcher) = UserSnapshotAuthority::new(Arc::clone(&registry));

        assert_eq!(authority.get_user_ids().unwrap(), vec![0]);
        assert_eq!(authority.users_excluding_dying_ids(), vec![0]);

        let normal_user = {
            let mut registry = registry.write().unwrap();
            let crate::native_user_state::CreatePreflight::Pending(prepared) = registry
                .preflight_create(secondary_request(false)).unwrap() else {
                    panic!("fixture unexpectedly converted a pre-created user");
                };
            let created = registry.begin_create_after_storage_check(prepared, false).unwrap();
            registry.complete_create(created.user.id).unwrap();
            created.user.id
        };
        assert_eq!(
            authority.get_user_ids().unwrap(),
            vec![0, normal_user as u32]
        );

        let pre_created_user = {
            let mut registry = registry.write().unwrap();
            let crate::native_user_state::CreatePreflight::Pending(prepared) = registry
                .preflight_create(secondary_request(true)).unwrap() else {
                    panic!("pre-create fixture unexpectedly converted a user");
                };
            let created = registry.begin_create_after_storage_check(prepared, false).unwrap();
            registry.complete_create(created.user.id).unwrap();
            created.user.id
        };
        assert_eq!(
            authority.get_user_ids().unwrap(),
            vec![0, normal_user as u32],
            "getUserIds excludes a completed pre-created user"
        );
        assert_eq!(authority.users_excluding_dying_ids(), vec![0, normal_user]);

        {
            let mut registry = registry.write().unwrap();
            let removal =
                registry.begin_remove(normal_user, USER_SYSTEM, USER_NULL, USER_NULL, false);
            assert_eq!(removal.result, 0);
        }
        assert_eq!(
            authority.get_user_ids().unwrap(),
            vec![0, normal_user as u32],
            "beginning removal is not an independent getUserIds/excludeDying refresh"
        );
        assert_eq!(authority.users_excluding_dying_ids(), vec![0],
            "DPMS LocalService.getUsers(true) consults current removal state, not cached IDs");

        {
            let mut registry = registry.write().unwrap();
            registry.commit_remove_metadata(normal_user);
        }
        assert_eq!(authority.get_user_ids().unwrap(), vec![0]);
        assert!(pre_created_user > normal_user);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn get_user_ids_fails_closed_when_the_user_registry_read_lock_is_poisoned() {
        let root = temp_root();
        let (registry, _) = UserRegistry::open(
            UserStore::under_data_directory(&root),
            UserProductConfig::aosp_cf_phone_userdebug(),
        )
        .unwrap();
        let registry = Arc::new(RwLock::new(registry));
        let poisoned_registry = Arc::clone(&registry);
        assert!(std::thread::spawn(move || {
            let _write = poisoned_registry.write().unwrap();
            panic!("poison User registry for fail-closed inventory test");
        })
        .join()
        .is_err());

        let (authority, _dispatcher) = UserSnapshotAuthority::new(registry);
        assert!(authority.get_user_ids().is_err());

        fs::remove_dir_all(root).unwrap();
    }
}
