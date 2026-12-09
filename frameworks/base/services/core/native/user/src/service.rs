// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production composition for Android 14's User authority.
//!
//! `UserRegistry` deliberately contains only User-owned state and ordered transition plans.  This
//! module is the one place where those plans are attached to the existing Package, Storage /
//! installd, LockSettings, AppOps, ActivityManager, ActivityTaskManager, Restrictions, Settings,
//! and Permission owners.  It owns neither a replacement of any of those authorities nor a
//! persistent worker: User's delayed work is attached to the already-created system_server main
//! Handler, and API-34's ordered USER_REMOVED completion starts one explicit cleanup thread.

#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[path = "journey.rs"]
mod journey;
pub use journey::UserJourneyLogger;

#[cfg(target_os = "android")]
#[path = "stats.rs"]
mod stats;

/// User-owned name state retained from the original pre-recovery resource initialization.
/// This boundary permits host fixtures without making Resources or the name cache optional in
/// the product constructor. Production uses the original UserNames component below.
pub trait UserNameCache: Send + Sync {
    fn configuration_changed(&self) -> Result<(), String>;
    fn user_with_name(
        &self,
        original: &crate::native_user_state::UserRecord,
    ) -> Result<crate::native_user_state::UserRecord, UserServiceError>;
}

#[cfg(target_os = "android")]
pub use crate::native_user_names::UserNames;

#[cfg(target_os = "android")]
impl UserNameCache for UserNames {
    fn configuration_changed(&self) -> Result<(), String> {
        self.on_configuration_broadcast(Some(ACTION_USER_CONFIGURATION_CHANGED))
    }
    fn user_with_name(&self, original: &crate::native_user_state::UserRecord)
        -> Result<crate::native_user_state::UserRecord, UserServiceError> {
        UserNames::user_with_name(self, original).map_err(UserServiceError::NameResource)
    }
}

use crate::native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority;
use crate::native_activity_manager_runtime::user_controller::{
    UserControllerStateSink, UserLifecycleState,
};
use super::user_visibility_mediator::UserVisibilityMediator;
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
#[cfg(target_os = "android")]
use crate::native_package_installer::PackageInstallerUserEnvironmentSource;
use crate::native_restrictions_state::{
    ApplicationRestrictionValue as RestrictionsApplicationRestrictionValue,
    ApplicationRestrictions as RestrictionsApplicationRestrictions, RestrictionsBroadcast,
    RestrictionsBroadcastSource, RestrictionsCaller, RestrictionsError, RestrictionsUserSource,
};
pub use crate::native_user_client::{
    UserActivityManagerEffects,
    UserAppOpsEffects,
    UserBroadcastEffects,
    UserDataPreparerPackageLock,
    UserDataPreparerPackageLockGuard,
    UserLifecycleListener,
    UserPackageEffects,
    UserPackageLock,
    UserRemovedBroadcastCompletion,
    UserRestrictionEffects,
    UserRestrictionsListener,
    UserStopCallback,
    UserStopResult,
    UserVoiceInteractionEffects,
    UserVoiceInteractionResult,
};
#[cfg(not(native_services_image))]
pub use crate::native_user_client::{UserPackageLockGuard};
use crate::native_user_client::{UserListenerDispatcher, UserSnapshotAuthority};
use crate::native_user_package_device_admin_inventory::UserPackageDeviceAdminInventory;
use crate::native_user_package_install_user_facts::{
    PackageInstallStorageFacts, PackageInstallStorageUserFacts, PackageInstallUserFact,
    PackageInstallUserFactsGeneration, PackageInstallUserFactsSnapshot,
    PackageInstallUserFactsSource, PackageInstallUserLifecycleFact, PackageInstallUserTarget,
};
use crate::native_user_runtime::{
    UserMainHandlerDiagnostic, UserMainHandlerError, UserMainHandlerHandle, UserMainHandlerQueue,
    UserMainHandlerSink,
};
pub use crate::native_user_runtime::UserVisibilityListener;
use crate::native_user_state::registry::{
    REMOVE_RESULT_DEFERRED, REMOVE_RESULT_ERROR_UNKNOWN, REMOVE_RESULT_REMOVED,
};
use crate::native_user_state::{
    is_valid_restriction, ApplicationRestrictionValue, ApplicationRestrictions,
    ApplicationRestrictionsDiagnostic,
    ApplicationRestrictionsStore, BootUserCleanup, CreateEffect, CreatePreflight, CreateRequest,
    DeferredUserWrite, ExistingSystemPackageState, LoadDiagnostic, PostCreateEffect,
    ReconcileDirectoryEntry, RemoveEffect, RemoveTransition, RemoveWhenPossiblePlan,
    RestrictionEffect, RestrictionSet, RestrictionTransition, SystemPackageInstallChange,
    SystemPackageUser, UserDataInstallerBackend, UserDataPreparer, UserDataPreparerBatchCompletion,
    UserDataPreparerCompletionEffects, UserDataPreparerReport, UserDataPreparerOperationError,
    UserMetadataEffect,
    UserMetadataTransition, UserProductConfig, UserRegistry, UserRegistryError, UserStorageBackend,
    UserStorageLifecycleEffect, UserStore, UserSystemPackageInstaller,
    UserUnlockedState, UserUnlockingOrUnlockedState, FLAG_QUIET_MODE, PER_USER_RANGE, USER_NULL, USER_SYSTEM,
};
use crate::native_user_storage_reset_facts::{
    UserStorageResetFactsGeneration, UserStorageResetFactsSnapshot, UserStorageResetFactsSource,
    UserStorageResetLifecycleState, UserStorageResetUnlockState, UserStorageResetUserFact,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard, Weak};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

/// The existing `Context.USER_SERVICE` registration name.  The final Native system_server owns
/// publication.  Construction requires only the owners which exist in the Package -> User -> AMS
/// boot cycle; later owners are attached explicitly and fail closed until attached.
pub const USER_SERVICE_NAME: &str = "user";

pub const ACTION_DISABLE_QUIET_MODE_AFTER_UNLOCK: &str =
    "com.android.server.pm.DISABLE_QUIET_MODE_AFTER_UNLOCK";
pub const ACTION_USER_CONFIGURATION_CHANGED: &str = "android.intent.action.CONFIGURATION_CHANGED";

/// User-owned operations reached by its two systemReady receiver dispatchers.
pub trait UserSystemReadyReceiverCallbacks: Send + Sync + 'static {
    fn disable_quiet_mode_after_unlock(&self, owner_payload: &[u8]) -> Result<(), String>;
    fn configuration_changed(&self) -> Result<(), String>;
}

/// Lifetime of the two real Context/AMS receiver registrations; not a callback bus.
pub trait UserSystemReadyReceiverRegistration: Send + Sync + 'static {}
impl<T: Send + Sync + 'static> UserSystemReadyReceiverRegistration for T {}

pub trait UserSystemReadyReceiverSource: Send + Sync {
    /// Register quiet-mode first, configuration second, both on this exact User MainHandler.
    fn register(
        &self,
        callbacks: Arc<dyn UserSystemReadyReceiverCallbacks>,
        main_handler: &Handler,
    ) -> Result<Box<dyn UserSystemReadyReceiverRegistration>, String>;
}

struct UserSystemReadyCallbacks {
    owner: Weak<NativeUserAuthority>,
    background: HandlerExecutor,
}

impl UserSystemReadyReceiverCallbacks for UserSystemReadyCallbacks {
    fn disable_quiet_mode_after_unlock(&self, owner_payload: &[u8]) -> Result<(), String> {
        // There is no native quiet-mode UI/IntentSender producer in the current minimum. Do not
        // reinterpret another owner's bytes or discard a target Binder. Empty extras retain the
        // original USER_NULL default and still take the actual android.bg dispatch boundary.
        if !owner_payload.is_empty() {
            return Err("User quiet-mode unlock payload reached an unclosed User/IntentSender producer branch".to_owned());
        }
        // The queued AOSP Runnable captures UserManagerService strongly. Retain the owner for
        // this task rather than attempting a weak upgrade after it has already been accepted.
        let owner = self
            .owner
            .upgrade()
            .ok_or_else(|| "User owner released before quiet-mode callback enqueue".to_owned())?;
        self.background
            .execute(move || {
                if let Err(error) = owner.disable_quiet_mode_after_unlock_without_target(USER_NULL)
                {
                    panic!("User quiet-mode unlock callback failed: {error}");
                }
            })
            .map_err(|error| format!("android.bg rejected User quiet-mode callback: {error}"))
    }

    fn configuration_changed(&self) -> Result<(), String> {
        let owner = self
            .owner
            .upgrade()
            .ok_or_else(|| "User owner released during configuration callback".to_owned())?;
        owner
            .on_configuration_changed()
            .map_err(|error| error.to_string())
    }
}

/// D03 lifecycle stage carried by the owner-specific Binder surface.
pub const USER_LIFECYCLE_BEFORE_START: i32 = 1;
/// D03 lifecycle stage carried by the owner-specific Binder surface.
pub const USER_LIFECYCLE_BEFORE_UNLOCK: i32 = 2;

const ROOT_UID: u32 = 0;
const SYSTEM_UID: u32 = 1_000;
const SHELL_UID: i32 = 2_000;

const PERMISSION_MANAGE_USERS: &str = "android.permission.MANAGE_USERS";
const PERMISSION_CREATE_USERS: &str = "android.permission.CREATE_USERS";
const PERMISSION_QUERY_USERS: &str = "android.permission.QUERY_USERS";
const PERMISSION_INTERACT_ACROSS_USERS: &str = "android.permission.INTERACT_ACROSS_USERS";
const PERMISSION_INTERACT_ACROSS_USERS_FULL: &str = "android.permission.INTERACT_ACROSS_USERS_FULL";

// API-34 `ALLOWED_FLAGS_FOR_CREATE_USERS_PERMISSION`.  Any other caller-supplied bit upgrades
// the boundary from CREATE_USERS to MANAGE_USERS before identity is cleared.
const ALLOWED_FLAGS_FOR_CREATE_USERS_PERMISSION: u32 = crate::native_user_state::FLAG_MANAGED_PROFILE
    | crate::native_user_state::FLAG_PROFILE
    | crate::native_user_state::FLAG_EPHEMERAL
    | crate::native_user_state::FLAG_RESTRICTED
    | crate::native_user_state::FLAG_GUEST
    | crate::native_user_state::FLAG_DEMO
    | crate::native_user_state::FLAG_FULL
    | crate::native_user_state::FLAG_FOR_TESTING;

// These are the UserManager restrictions read by API-34 Package install paths.  They stay as
// individual facts because Package still owns the caller/source/install-mode decisions that say
// which restriction applies to a particular transaction.
const DISALLOW_INSTALL_APPS: &str = "no_install_apps";
const DISALLOW_DEBUGGING_FEATURES: &str = "no_debugging_features";
const DISALLOW_INSTALL_UNKNOWN_SOURCES: &str = "no_install_unknown_sources";
const DISALLOW_INSTALL_UNKNOWN_SOURCES_GLOBALLY: &str = "no_install_unknown_sources_globally";

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn read_unpoisoned<T>(lock: &RwLock<T>) -> RwLockReadGuard<'_, T> {
    lock.read().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn write_unpoisoned<T>(lock: &RwLock<T>) -> RwLockWriteGuard<'_, T> {
    lock.write()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Captured Binder identity.  It is passed explicitly to policy checks before this owner clears
/// identity for privileged cross-owner work.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UserCaller {
    pub uid: u32,
    pub pid: i32,
}

impl UserCaller {
    pub fn user_id(self) -> Result<i32, UserServiceError> {
        let user_id = self.uid / PER_USER_RANGE as u32;
        i32::try_from(user_id).map_err(|_| {
            UserServiceError::InvalidArgument(format!(
                "calling UID {} has an out-of-range Android user ID",
                self.uid
            ))
        })
    }

    pub fn is_system_or_root(self) -> bool {
        self.uid == ROOT_UID || self.uid % PER_USER_RANGE as u32 == SYSTEM_UID
    }
}

/// Permission decision supplied by the real Permission owner.  Errors are denial, never an
/// implicit grant; this prevents User from inventing a local permission cache.
pub trait UserPermissionAuthority: Send + Sync + 'static {
    fn has_permission(&self, caller: UserCaller, permission: &str) -> Result<bool, String>;

    /// Checks a permission with the original Binder PID as required by PackageManager's
    /// `Context.checkCallingOrSelfPermission` path.  This remains distinct from UserManager's
    /// UID-only `ActivityManager.checkComponentPermission(..., pid = -1, ...)` calls.
    fn has_permission_for_pid(&self, caller: UserCaller, permission: &str) -> Result<bool, String>;
}

/// UserManagerService's exact process-local `ActivityManager.checkComponentPermission` adapter.
///
/// The API-34 static helper deliberately performs a UID-only check (`pid = -1`) before delegating
/// to Package/Permission.  Keeping that call shape here preserves root/system, isolated-UID,
/// owning-UID and exported short-circuit order without giving User a permission cache or a second
/// authority.
#[derive(Clone)]
pub struct NativeUserPermissionAdapter {
    activity_manager: Arc<ActivityManagerPermissionAuthority>,
}

impl NativeUserPermissionAdapter {
    pub fn new(activity_manager: Arc<ActivityManagerPermissionAuthority>) -> Self {
        Self { activity_manager }
    }
}

impl UserPermissionAuthority for NativeUserPermissionAdapter {
    fn has_permission(&self, caller: UserCaller, permission: &str) -> Result<bool, String> {
        let uid = i32::try_from(caller.uid)
            .map_err(|_| format!("Android UID {} exceeds the signed range", caller.uid))?;
        self.activity_manager
            .check_component_permission(Some(permission), -1, uid, -1, true)
    }

    fn has_permission_for_pid(&self, caller: UserCaller, permission: &str) -> Result<bool, String> {
        let uid = i32::try_from(caller.uid)
            .map_err(|_| format!("Android UID {} exceeds the signed range", caller.uid))?;
        self.activity_manager.check_component_permission(
            Some(permission),
            caller.pid,
            uid,
            -1,
            true,
        )
    }
}

/// Existing StorageManager/StorageManagerInternal key operations that remain outside UserDataPreparer.
pub trait UserStorageKeyEffects: Send + Sync + 'static {
    fn create_user_key(
        &self,
        user_id: i32,
        serial_number: i32,
        ephemeral: bool,
    ) -> Result<(), String>;

    /// API 34 catches only the key-absent `IllegalStateException` here (partially-created users
    /// may have no key) and continues with Package/data cleanup. Every other owner failure must
    /// be classified separately so User can fail closed instead of treating a lost Storage
    /// authority as that expected partial-user case.
    fn destroy_user_key(&self, user_id: i32) -> Result<(), UserStorageKeyDestroyError>;

    fn mark_ce_storage_prepared(&self, user_id: i32) -> Result<(), String>;

    /// The direct `StorageManager.isUserKeyUnlocked` query used only while a User lifecycle state
    /// is stopping or shutdown.  The User owner clears Binder identity around this call, as the
    /// API-34 static StorageManager helper does; a real Storage binder/death failure is not a
    /// locked-user default.
    fn is_user_key_unlocked(&self, user_id: i32) -> Result<bool, String>;

    /// Storage's one live snapshot of the key and CE-prepared facts needed by Package install.
    ///
    /// The implementation must return exactly one fact for each requested User
    /// storage-reconciliation ID, in strictly ascending order, from one Storage generation.  The
    /// default deliberately fails: older/partial Storage attachments must not make a package
    /// install assume users are locked or that CE storage is unprepared.
    fn package_install_user_storage_facts(
        &self,
        _user_ids: &[u32],
    ) -> Result<PackageInstallStorageFacts, String> {
        Err("Storage package-install user facts are not attached".to_owned())
    }
}

/// Storage's required classification for `destroyUserKey`.  The concrete Storage bridge maps
/// exactly the API-34 missing/partial-key exception to [`Self::KeyUnavailable`]; binder death,
/// permission failure, and all other errors are [`Self::Failure`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UserStorageKeyDestroyError {
    KeyUnavailable(String),
    Failure(String),
}

/// Read-only UserManagerInternal projection for consumers that need the direct-boot resolve
/// state but must not receive the mutable User authority.
///
/// The final Restrictions production adapter maps `true` to Package's
/// `PackageRestrictionsResolveUserState::UnlockingOrUnlocked` and `false` to `Locked`.  User
/// deliberately does not depend on Package to make that mapping.
pub trait UserUnlockStateSource: Send + Sync + 'static {
    fn is_user_unlocking_or_unlocked(&self, user_id: u32) -> Result<bool, String>;
}

/// Narrow LockSettings owner calls.  User never owns credential state.
pub trait UserLockSettingsEffects: Send + Sync + 'static {
    fn create_new_user(&self, user_id: i32, serial_number: i32) -> Result<(), String>;
    fn remove_user(&self, user_id: i32) -> Result<(), String>;
}

/// Internal distinction between a successfully submitted stop callback and AMS's normal refusal
/// to stop a user.  A refusal is returned as Android's removal result, while an unavailable AMS
/// dependency remains a fail-closed service error.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RemoveStartOutcome {
    Accepted,
    Rejected,
}

/// Narrow ActivityTaskManager owner injection used only by the pre-created-user removal path.
pub trait UserActivityTaskManagerEffects: Send + Sync + 'static {
    fn on_user_stopped(&self, user_id: i32) -> Result<(), String>;
}

/// Settings writes that User performs after Package has accepted a newly-created user.  Settings
/// retains its own provider/database authority and caller identity checks.
pub trait UserSettingsEffects: Send + Sync + 'static {
    fn put_default_system_setting(
        &self,
        user_id: i32,
        name: &str,
        value: &str,
    ) -> Result<(), String>;

    fn put_default_secure_setting(
        &self,
        user_id: i32,
        name: &str,
        value: &str,
    ) -> Result<(), String>;

    fn put_global_string_for_user(
        &self,
        user_id: i32,
        name: &str,
        value: &str,
    ) -> Result<(), String>;

    fn put_secure_int_for_user(&self, user_id: i32, name: &str, value: i32) -> Result<(), String>;

    fn get_global_int(&self, name: &str, default_value: i32) -> Result<i32, String>;

    fn put_global_int(&self, name: &str, value: i32) -> Result<(), String>;
}

/// Construction/runtime facts already available from the D01-D03 host.  The later
/// DeviceStorageMonitor query is deliberately not folded into this interface.
pub trait UserRuntimeEnvironment: Send + Sync + 'static {
    fn current_wall_time_millis(&self) -> Result<i64, String>;
    fn package_build_fingerprint(&self) -> Result<String, String>;
}

/// Production implementation of UserManagerService's two construction/runtime facts. Wall time
/// is read at each AOSP call site, while PackagePartitions' fingerprint remains owned by the live
/// Package snapshot supplied here. This adapter owns no cache, clock thread, or Package state.
pub struct NativeUserRuntimeEnvironment {
    package: Arc<dyn UserPackageEffects>,
}

impl NativeUserRuntimeEnvironment {
    pub fn new(package: Arc<dyn UserPackageEffects>) -> Arc<Self> {
        Arc::new(Self { package })
    }
}

impl UserRuntimeEnvironment for NativeUserRuntimeEnvironment {
    fn current_wall_time_millis(&self) -> Result<i64, String> {
        let millis = match SystemTime::now().duration_since(UNIX_EPOCH) {
            Ok(duration) => i128::try_from(duration.as_millis())
                .map_err(|_| "wall-clock milliseconds exceed the signed range".to_owned())?,
            Err(error) => -i128::try_from(error.duration().as_millis()).map_err(|_| {
                "pre-epoch wall-clock milliseconds exceed the signed range".to_owned()
            })?,
        };
        i64::try_from(millis)
            .map_err(|_| "wall-clock milliseconds exceed Android's signed long range".to_owned())
    }

    fn package_build_fingerprint(&self) -> Result<String, String> {
        self.package.package_partitions_fingerprint()
    }
}

/// The DeviceStorageMonitor fact queried only when allocating a fresh user.  API 34 does not
/// resolve this owner while constructing `UserManagerService`, so it is a named late attachment.
pub trait UserDeviceStorageMonitor: Send + Sync + 'static {
    fn is_memory_low(&self) -> Result<bool, String>;
}

/// Inputs required by the one production composition point.  These are exactly the dependencies
/// available in the Package -> User -> AMS construction cycle.  Later owners have no defaults and
/// are attached through the owner-named `attach_*_owner` methods below.
pub struct UserAuthorityInputs {
    /// User state loaded under PackageManager's exact outer monitor before Package boot scan.
    pub prepared_registry: PreparedUserRegistry,
    pub app_restrictions: ApplicationRestrictionsStore,
    pub system_package_installer: Arc<UserSystemPackageInstaller>,
    pub package_whitelist_mode: i32,
    pub permissions: Arc<dyn UserPermissionAuthority>,
    pub package: Arc<dyn UserPackageEffects>,
    pub activity_manager: Arc<dyn UserActivityManagerEffects>,
    pub broadcasts: Arc<dyn UserBroadcastEffects>,
    pub restriction_effects: Arc<dyn UserRestrictionEffects>,
    /// Live process-local VoiceInteraction lookup used only for pre-created-user conversion.
    pub voice_interaction: Arc<dyn UserVoiceInteractionEffects>,
    pub environment: Arc<dyn UserRuntimeEnvironment>,
    /// The already-created system_server main Handler; User creates only its Handler identity on
    /// this Looper through `UserMainHandlerQueue`.
    pub system_server_main_handler: Handler,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UserServiceDiagnostic {
    Load(String),
    State(String),
    Storage(String),
    Cleanup(String),
    StopAborted(i32),
    CleanupThreadStartFailed { user_id: i32, error: String },
}

/// Host-visible lifecycle readiness.  This is User's own `systemReady` / activity-manager-ready
/// ordering guard, not a second system_server readiness framework.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserServicePhase {
    Constructed,
    Published,
    SystemReady,
    ActivityManagerReady,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UserServiceError {
    Security(String),
    InvalidArgument(String),
    Operation { code: i32, message: String },
    Dependency(String),
    NotReady(String),
    State(String),
    ProductConfig(crate::native_user_state::UserProductConfigLoadError),
    #[cfg(target_os = "android")]
    Original { original: native_framework::native_handler_runtime::CallbackFailure,
        code: binder::ExceptionCode, message: String },
    #[cfg(target_os = "android")]
    PackageAppData(native_framework::native_handler_runtime::CallbackFailure),
    #[cfg(target_os = "android")]
    NameResource(native_framework::native_handler_runtime::CallbackFailure),
}

impl fmt::Display for UserServiceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Security(message)
            | Self::InvalidArgument(message)
            | Self::Dependency(message)
            | Self::NotReady(message)
            | Self::State(message) => formatter.write_str(message),
            Self::Operation { code, message } => {
                write!(formatter, "user operation {code} failed: {message}")
            }
            Self::ProductConfig(error) => error.fmt(formatter),
            #[cfg(target_os = "android")]
            Self::Original { message, .. } => formatter.write_str(message),
            #[cfg(target_os = "android")]
            Self::PackageAppData(original) | Self::NameResource(original) => original.fmt(formatter),
        }
    }
}

impl std::error::Error for UserServiceError {}

fn properties_illegal_argument(message: String) -> UserServiceError {
    #[cfg(target_os = "android")]
    { let original = native_throwable_sdk::illegal_argument_message(
        Some(&message.to_utf16_vec()));
      UserServiceError::Original { original, code: binder::ExceptionCode::ILLEGAL_ARGUMENT, message } }
    #[cfg(not(target_os = "android"))]
    { UserServiceError::InvalidArgument(message) }
}
fn properties_security(message: String) -> UserServiceError {
    #[cfg(target_os = "android")]
    { let original = native_throwable_sdk::security_message(
        Some(&message.to_utf16_vec()));
      UserServiceError::Original { original, code: binder::ExceptionCode::SECURITY, message } }
    #[cfg(not(target_os = "android"))]
    { UserServiceError::Security(message) }
}

#[cfg(target_os = "android")]
impl UserServiceError {
    /// Retain the exact Resources/Throwable producer across system-server construction.
    pub fn original_status(&self) -> Option<binder::Status> {
        match self {
            Self::ProductConfig(error) => error.original_status(),
            Self::Original { original, code, message } => Some(
                native_framework::native_binder_death::failure::callback_failure_with_status(
                    original.clone(), binder::Status::new_exception_str(*code, Some(message)))),
            Self::PackageAppData(original) => Some(
                native_framework::native_binder_death::failure::callback_failure_to_status(original.clone())),
            _ => None,
        }
    }

    /// Borrow the catch-block's original Log failure through this error's retained lease.
    pub fn original_output(&self) -> Option<&native_throwable_print_abi::CallResult> {
        match self { Self::ProductConfig(error) => error.original_output(), _ => None }
    }
}

/// WatchedUserStates put/delete and construction invalidate the same process-wide
/// UserManager cache that StorageManager also invalidates after key-state changes.
#[cfg(target_os = "android")]
fn invalidate_user_unlocked_cache() -> Result<(), UserServiceError> {
    let property = std::ffi::CStr::from_bytes_with_nul(b"cache_key.is_user_unlocked\0")
        .expect("literal UserManager cache property");
    native_framework::native_property_invalidated_cache::invalidate(property)
        .map_err(|error| dependency("UserManager unlocked cache invalidation", error.to_string()))
}

#[cfg(not(target_os = "android"))]
fn invalidate_user_unlocked_cache() -> Result<(), UserServiceError> { Ok(()) }

/// User-owned boot state loaded before Package scan while holding PackageManager's real outer
/// monitor. The final host may inspect only the immutable user-ID projection, then must consume
/// this value exactly once while constructing [`NativeUserAuthority`].
pub struct PreparedUserRegistry {
    names: Arc<dyn UserNameCache>,
    registry: Arc<RwLock<UserRegistry>>,
    local_service: UserSnapshotAuthority,
    listener_dispatcher: UserListenerDispatcher,
    load_diagnostics: Vec<LoadDiagnostic>,
    initial_user_ids: Vec<i32>,
    package_lock: Arc<dyn UserPackageLock>,
}

impl PreparedUserRegistry {
    /// Recovers `users.xml` and per-user metadata under Package's shared mutation lock.
    /// `product_config` must be the product's compiled framework-resource snapshot; this API has
    /// no Cuttlefish or other fixture fallback.  If D04 has not supplied those immutable facts,
    /// recovery is intentionally blocked at this narrow input boundary.
    pub fn load(
        store: UserStore,
        product_config: UserProductConfig,
        package_lock: Arc<dyn UserPackageLock>,
        names: Arc<dyn UserNameCache>,
    ) -> Result<Self, UserServiceError> {
        let (registry, load_diagnostics) = {
            let _package_guard = package_lock
                .acquire_user_mutation()
                .map_err(|error| dependency("Package lock", error))?;
            UserRegistry::open(store, product_config).map_err(registry_error)?
        };
        let initial_user_ids = registry.user_ids();
        let registry = Arc::new(RwLock::new(registry));
        let (local_service, listener_dispatcher) =
            UserSnapshotAuthority::new(Arc::clone(&registry));
        Ok(Self {
            names,
            registry,
            local_service,
            listener_dispatcher,
            load_diagnostics,
            initial_user_ids,
            package_lock,
        })
    }

    /// Complete user-ID list supplied to Package's boot reconciliation without exposing User
    /// records or mutable registry state.
    pub fn user_ids(&self) -> Result<Vec<u32>, UserServiceError> {
        self.initial_user_ids
            .iter()
            .copied()
            .map(|user_id| {
                u32::try_from(user_id).map_err(|_| {
                    UserServiceError::State(format!(
                        "User registry contains negative user ID {user_id}"
                    ))
                })
            })
            .collect()
    }

    /// Early read-only UserManagerInternal projection used to restore Permission and construct
    /// AMS UserController before the mutable User Binder authority is published.
    pub fn snapshot_authority(&self) -> UserSnapshotAuthority {
        self.local_service.clone()
    }
}

fn registry_error(error: UserRegistryError) -> UserServiceError {
    match error {
        UserRegistryError::UserOperation { code, message } => {
            UserServiceError::Operation { code, message }
        }
        UserRegistryError::InvalidUserType(user_type) => {
            UserServiceError::InvalidArgument(format!("invalid user type {user_type}"))
        }
        UserRegistryError::InconsistentFlags(flags) => {
            UserServiceError::InvalidArgument(format!("inconsistent user flags {flags:#x}"))
        }
        UserRegistryError::InvalidRestriction(restriction) => {
            UserServiceError::InvalidArgument(format!("invalid user restriction {restriction}"))
        }
        UserRegistryError::UnknownUser(user_id) => {
            UserServiceError::State(format!("unknown user {user_id}"))
        }
        UserRegistryError::PendingCreationRequired(user_id) => {
            UserServiceError::State(format!("user {user_id} has no pending creation"))
        }
        UserRegistryError::Store(error) => UserServiceError::State(error),
        UserRegistryError::ProductConfig(error) => UserServiceError::ProductConfig(error),
    }
}

fn package_app_data_failure(error: crate::native_user_client::UserPackageAppDataFailure) -> UserServiceError {
    #[cfg(target_os = "android")]
    { UserServiceError::PackageAppData(error) }
    #[cfg(not(target_os = "android"))]
    { dependency("Package.reconcileAppsData", error) }
}

fn dependency(owner: &str, error: impl Into<String>) -> UserServiceError {
    UserServiceError::Dependency(format!("{owner} dependency failed: {}", error.into()))
}

fn owner_already_attached(owner: &str) -> UserServiceError {
    UserServiceError::State(format!("{owner} owner is already attached"))
}

/// Validates one of UserManagerService's cached user-ID arrays before it crosses the narrow
/// Package-install boundary.  `SparseArray` iteration makes the Android projection ascending
/// and unique; accepting another shape would let a consumer select a different user set than the
/// User authority published.
fn checked_user_ids(user_ids: Vec<i32>, projection: &str) -> Result<Vec<u32>, UserServiceError> {
    let user_ids = user_ids
        .into_iter()
        .map(|user_id| {
            u32::try_from(user_id).map_err(|_| {
                UserServiceError::State(format!(
                    "{projection} contains negative Android user ID {user_id}"
                ))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    if user_ids.windows(2).any(|ids| ids[0] >= ids[1]) {
        return Err(UserServiceError::State(format!(
            "{projection} is not strictly ascending and unique"
        )));
    }
    Ok(user_ids)
}

/// Combines one fresh User registry read with a completed, same-operation Storage snapshot.
///
/// The caller has already performed publication/readiness and generation checks.  This helper
/// intentionally has no retained state: it validates Storage's exact response before projecting
/// User's cached ID arrays, effective restrictions, profile metadata, and AMS state mirror.
fn build_package_install_user_facts_snapshot(
    registry: &UserRegistry,
    target: PackageInstallUserTarget,
    user_generation: u64,
    storage_facts: PackageInstallStorageFacts,
) -> Result<PackageInstallUserFactsSnapshot, UserServiceError> {
    let valid_user_ids =
        checked_user_ids(registry.user_ids(), "Package install valid-user projection")?;
    let user_ids_including_pre_created = checked_user_ids(
        registry.user_ids_including_pre_created(),
        "Package install included-pre-created projection",
    )?;
    let storage_user_ids = checked_user_ids(
        registry
            .reconcile_storage_users()
            .into_iter()
            .map(|user| user.user_id)
            .collect(),
        "Package install Storage-user projection",
    )?;

    let target_user_ids = match target {
        PackageInstallUserTarget::AllUsers => valid_user_ids.clone(),
        PackageInstallUserTarget::User(user_id) => {
            if user_ids_including_pre_created
                .binary_search(&user_id)
                .is_err()
            {
                return Err(UserServiceError::InvalidArgument(format!(
                    "Package install target user {user_id} is not in UserManager getUserIdsIncludingPreCreated()"
                )));
            }
            vec![user_id]
        }
    };

    let PackageInstallStorageFacts {
        generation: storage_generation,
        users: storage_users,
    } = storage_facts;
    if storage_users.len() != storage_user_ids.len()
        || storage_users
            .iter()
            .zip(&storage_user_ids)
            .any(|(storage, user_id)| storage.user_id != *user_id)
    {
        return Err(UserServiceError::State(
            "Storage key/CE projection does not exactly match User storage reconciliation".into(),
        ));
    }

    let mut user_ids = BTreeSet::new();
    user_ids.extend(valid_user_ids.iter().copied());
    user_ids.extend(user_ids_including_pre_created.iter().copied());
    let users = user_ids
        .into_iter()
        .map(|user_id| {
            let signed_user_id = i32::try_from(user_id).map_err(|_| {
                UserServiceError::State(format!(
                    "Package install User projection contains out-of-range user ID {user_id}"
                ))
            })?;
            let user = registry.user(signed_user_id).ok_or_else(|| {
                UserServiceError::State(format!(
                    "Package install User projection references missing user {user_id}"
                ))
            })?;
            let profile_parent_id = u32::try_from(registry.profile_parent_id(signed_user_id))
                .map_err(|_| {
                    UserServiceError::State(format!(
                        "Package install profile parent for user {user_id} is invalid"
                    ))
                })?;
            let restrictions = registry.effective_restrictions(signed_user_id);
            Ok(PackageInstallUserFact {
                user_id,
                profile_parent_id,
                is_profile: user.is_profile(),
                is_managed_profile: user.is_managed_profile(),
                quiet_mode_enabled: user.is_managed_profile() && user.flags & FLAG_QUIET_MODE != 0,
                user_initialized: user.is_initialized(),
                user_enabled: user.is_enabled(),
                partial: user.partial,
                pre_created: user.pre_created,
                removing: registry.is_user_removing(signed_user_id),
                disallow_install_apps: restrictions.contains(DISALLOW_INSTALL_APPS),
                disallow_debugging_features: restrictions.contains(DISALLOW_DEBUGGING_FEATURES),
                disallow_install_unknown_sources: restrictions
                    .contains(DISALLOW_INSTALL_UNKNOWN_SOURCES),
                disallow_install_unknown_sources_globally: restrictions
                    .contains(DISALLOW_INSTALL_UNKNOWN_SOURCES_GLOBALLY),
            })
        })
        .collect::<Result<Vec<_>, UserServiceError>>()?;

    let lifecycle = storage_user_ids
        .iter()
        .copied()
        .zip(storage_users)
        .map(|(user_id, storage)| {
            let signed_user_id = i32::try_from(user_id).map_err(|_| {
                UserServiceError::State(format!(
                    "Package install lifecycle projection contains out-of-range user ID {user_id}"
                ))
            })?;
            let PackageInstallStorageUserFacts {
                user_id: storage_user_id,
                key_unlocked,
                ce_storage_prepared,
            } = storage;
            debug_assert_eq!(storage_user_id, user_id);
            let unlocking_or_unlocked = match registry.unlocking_or_unlocked_state(signed_user_id) {
                UserUnlockingOrUnlockedState::Locked => false,
                UserUnlockingOrUnlockedState::UnlockingOrUnlocked => true,
                // API 34 asks Storage for the live key state in precisely these two terminal
                // AMS states.  It is legal for this to be true after `isUserRunning` is false.
                UserUnlockingOrUnlockedState::StoppingOrShutdown => key_unlocked,
            };
            Ok(PackageInstallUserLifecycleFact {
                user_id,
                running: registry.is_user_running(signed_user_id),
                unlocking_or_unlocked,
                key_unlocked,
                ce_storage_prepared,
            })
        })
        .collect::<Result<Vec<_>, UserServiceError>>()?;

    Ok(PackageInstallUserFactsSnapshot {
        generation: PackageInstallUserFactsGeneration {
            user_generation,
            storage_generation,
        },
        valid_user_ids,
        user_ids_including_pre_created,
        storage_user_ids,
        target_user_ids,
        users,
        lifecycle,
    })
}

/// Builds exactly the `UserManager.getUsers()` part of Storage's vold-reset input.
///
/// There is intentionally no Storage lookup here.  In particular, the stopping/shutdown branch
/// of `isUserUnlockingOrUnlocked` stays a typed `StorageKeyStateRequired` fact instead of causing
/// User to cache, default, or synchronously query Storage while holding its registry lock.
fn build_storage_reset_facts_snapshot(
    registry: &UserRegistry,
    user_generation: u64,
) -> Result<UserStorageResetFactsSnapshot, UserServiceError> {
    if user_generation == 0 || user_generation == u64::MAX {
        return Err(UserServiceError::State(
            "User reset-facts generation is no longer safely representable".into(),
        ));
    }

    // This is the same `getUsers(/* excludePartial= */ true, /* excludeDying= */ true,
    // /* excludePreCreated= */ true)` invocation made by
    // StorageManagerService.resetIfBootedAndConnected().  Do not substitute mUserIds: its
    // removal window and pre-created filtering are observably different.
    let users = registry
        .get_users(
            /* exclude_partial= */ true, /* exclude_dying= */ true,
            /* exclude_pre_created= */ true,
        )
        .into_iter()
        .map(|user| {
            let user_id = u32::try_from(user.id).map_err(|_| {
                UserServiceError::State(format!(
                    "Storage reset User projection contains negative user ID {}",
                    user.id
                ))
            })?;
            let lifecycle = storage_reset_lifecycle_state(registry.user_lifecycle_state(user.id))?;
            let is_user_running = registry.is_user_running(user.id);
            if is_user_running != lifecycle.is_user_running() {
                return Err(UserServiceError::State(format!(
                    "User running-state projection disagrees with mUserStates for user {}",
                    user.id
                )));
            }
            let unlock_state = match lifecycle {
                UserStorageResetLifecycleState::NotStartedOrStopped
                | UserStorageResetLifecycleState::Starting
                | UserStorageResetLifecycleState::RunningLocked => {
                    UserStorageResetUnlockState::Locked
                }
                UserStorageResetLifecycleState::Unlocking => UserStorageResetUnlockState::Unlocking,
                UserStorageResetLifecycleState::Unlocked => UserStorageResetUnlockState::Unlocked,
                UserStorageResetLifecycleState::Stopping
                | UserStorageResetLifecycleState::Shutdown => {
                    UserStorageResetUnlockState::StorageKeyStateRequired
                }
            };
            let media_shared_with_parent = media_shared_with_parent(registry, &user)?;
            let is_clone_profile = user.is_clone_profile();
            Ok(UserStorageResetUserFact {
                user_id,
                serial_number: user.serial_number,
                is_profile: user.is_profile(),
                is_clone_profile,
                profile_group_id: user.profile_group_id,
                media_shared_with_parent,
                // API 34 does not use `isMediaSharedWithParent()` for this argument. Only clone
                // profiles share vold storage with their profile group; retaining the raw signed
                // group ID also avoids silently changing a damaged-but-observable UserInfo.
                shares_storage_with_user_id: if is_clone_profile {
                    user.profile_group_id
                } else {
                    -1
                },
                lifecycle,
                unlock_state,
                is_user_running,
            })
        })
        .collect::<Result<Vec<_>, UserServiceError>>()?;

    if users
        .windows(2)
        .any(|pair| pair[0].user_id >= pair[1].user_id)
    {
        return Err(UserServiceError::State(
            "Storage reset User projection is not strictly ascending and unique".into(),
        ));
    }

    Ok(UserStorageResetFactsSnapshot {
        generation: UserStorageResetFactsGeneration { user_generation },
        users,
    })
}

fn storage_reset_lifecycle_state(
    state: Option<i32>,
) -> Result<UserStorageResetLifecycleState, UserServiceError> {
    match state {
        None => Ok(UserStorageResetLifecycleState::NotStartedOrStopped),
        Some(0) => Ok(UserStorageResetLifecycleState::Starting),
        Some(1) => Ok(UserStorageResetLifecycleState::RunningLocked),
        Some(2) => Ok(UserStorageResetLifecycleState::Unlocking),
        Some(3) => Ok(UserStorageResetLifecycleState::Unlocked),
        Some(4) => Ok(UserStorageResetLifecycleState::Stopping),
        Some(5) => Ok(UserStorageResetLifecycleState::Shutdown),
        Some(state) => Err(UserServiceError::State(format!(
            "User mUserStates contains invalid API-34 lifecycle state {state}"
        ))),
    }
}

fn media_shared_with_parent(
    registry: &UserRegistry,
    user: &crate::native_user_state::UserRecord,
) -> Result<bool, UserServiceError> {
    user_property_boolean(registry, user, "mediaSharedWithParent")
}

fn user_property_boolean(registry: &UserRegistry, user: &crate::native_user_state::UserRecord,
    name: &str) -> Result<bool, UserServiceError> {
    let details = registry
        .config()
        .user_types
        .get(&user.user_type)
        .ok_or_else(|| {
            UserServiceError::State(format!(
                "Storage reset User projection has unknown user type {} for user {}",
                user.user_type, user.id
            ))
        })?;
    user.user_properties
        .get(name)
        .or_else(|| details.default_user_properties.get(name))
        .and_then(|value| value.as_bool())
        .ok_or_else(|| {
            UserServiceError::State(format!(
                "User projection has no boolean {name} property for user {}",
                user.id
            ))
        })
}

fn required_owner<T: ?Sized>(
    slot: &Mutex<Option<Arc<T>>>,
    owner: &str,
) -> Result<Arc<T>, UserServiceError> {
    lock_unpoisoned(slot)
        .clone()
        .ok_or_else(|| UserServiceError::NotReady(format!("{owner} owner is not attached")))
}

struct UserEffectExecutor {
    package: Arc<dyn UserPackageEffects>,
    activity_manager: Arc<dyn UserActivityManagerEffects>,
    broadcasts: Arc<dyn UserBroadcastEffects>,
    restriction_effects: Arc<dyn UserRestrictionEffects>,
    voice_interaction: Arc<dyn UserVoiceInteractionEffects>,
}

/// Owners which API 34 resolves after `UserManagerService` construction.  Each slot is written
/// exactly once by its named owner attachment and is never cleared or replaced.
struct UserLateOwners {
    app_ops: Mutex<Option<Arc<dyn UserAppOpsEffects>>>,
    storage_keys: Mutex<Option<Arc<dyn UserStorageKeyEffects>>>,
    storage: Mutex<Option<Arc<dyn UserStorageBackend>>>,
    user_data_preparer_completion: Mutex<Option<Arc<dyn UserDataPreparerCompletionEffects>>>,
    installer: Mutex<Option<Arc<dyn UserDataInstallerBackend>>>,
    package_user_data_lock: Mutex<Option<Arc<dyn UserDataPreparerPackageLock>>>,
    lock_settings: Mutex<Option<Arc<dyn UserLockSettingsEffects>>>,
    activity_task_manager: Mutex<Option<Arc<dyn UserActivityTaskManagerEffects>>>,
    settings: Mutex<Option<Arc<dyn UserSettingsEffects>>>,
    restrictions_broadcasts: Mutex<Option<Arc<dyn RestrictionsBroadcastSource>>>,
    device_storage_monitor: Mutex<Option<Arc<dyn UserDeviceStorageMonitor>>>,
}

impl UserLateOwners {
    fn empty() -> Self {
        Self {
            app_ops: Mutex::new(None),
            storage_keys: Mutex::new(None),
            storage: Mutex::new(None),
            user_data_preparer_completion: Mutex::new(None),
            installer: Mutex::new(None),
            package_user_data_lock: Mutex::new(None),
            lock_settings: Mutex::new(None),
            activity_task_manager: Mutex::new(None),
            settings: Mutex::new(None),
            restrictions_broadcasts: Mutex::new(None),
            device_storage_monitor: Mutex::new(None),
        }
    }
}

struct AttachedMainHandler {
    // Retaining the queue retains User's distinct Handler identity on system_server's main
    // Looper.  It never owns or quits the shared Looper.
    queue: UserMainHandlerQueue,
    handle: UserMainHandlerHandle,
}

/// Production User authority.  Its registry is shared only through the existing narrow local
/// snapshot client; no other owner receives mutable User state.
pub struct NativeUserAuthority {
    journey_logger: Arc<UserJourneyLogger>,
    names: Arc<dyn UserNameCache>,
    registry: Arc<RwLock<UserRegistry>>,
    local_service: UserSnapshotAuthority,
    listener_dispatcher: UserListenerDispatcher,
    // UserVisibilityMediator.mLock is distinct from UserManagerService.mUsersLock.
    visibility_mediator: Mutex<UserVisibilityMediator>,
    // UserVisibilityMediator.mListeners: one retained object list, independent of User's
    // lifecycle and restriction listener registries.
    visibility_listeners: Mutex<Vec<Arc<dyn UserVisibilityListener>>>,
    package_lock: Arc<dyn UserPackageLock>,
    permissions: Arc<dyn UserPermissionAuthority>,
    system_package_installer: Arc<UserSystemPackageInstaller>,
    package_whitelist_mode: i32,
    environment: Arc<dyn UserRuntimeEnvironment>,
    effects: UserEffectExecutor,
    late_owners: UserLateOwners,
    app_restrictions: ApplicationRestrictionsStore,
    main_handler: Mutex<Option<AttachedMainHandler>>,
    // The real AppOps endpoint may be attached during construction, but AOSP's mAppOpsService
    // is not acquired for restriction callbacks until User.systemReady itself.
    app_ops_acquired: AtomicBool,
    system_ready_receivers: Mutex<Option<Box<dyn UserSystemReadyReceiverRegistration>>>,
    // These retain AOSP's independent lock roles.  The registry write lock remains the actual
    // User-state lock, while these guards prevent accidental User-owner lock-order inversions.
    restrictions_lock: Mutex<()>,
    app_restrictions_lock: Mutex<()>,
    lifecycle_transition_lock: Mutex<()>,
    phase: Mutex<UserServicePhase>,
    // A volatile version of the existing User registry/AMS-state projection.  This is not a
    // second user-state cache: writers advance it while holding the real registry lock, and each
    // narrow cross-owner source receives it only with one fresh snapshot for revalidation.
    user_facts_generation: AtomicU64,
    diagnostics: Mutex<Vec<UserServiceDiagnostic>>,
}

/// The sole User-owned adapter for Package/DPM's `USER_ALL` active-device-admin preflight.
///
/// It retains the existing User authority only to gate publication and issue a fresh narrow read;
/// it has no user-list cache, no worker, and no lifecycle authority of its own.
#[derive(Clone)]
pub struct NativeUserPackageDeviceAdminInventory {
    authority: Arc<NativeUserAuthority>,
}

/// UserManagerInternal's process-local device/profile-owner flags.  This projection retains the
/// sole User authority and owns no copy, queue, or lifecycle state.
#[derive(Clone)]
pub struct NativeUserDevicePolicyMirror {
    authority: Arc<NativeUserAuthority>,
}

impl NativeUserDevicePolicyMirror {
    /// Applies the complete owner relation produced by `Owners.load()` or an owner mutation.
    pub fn set_device_and_profile_owner_users(
        &self,
        device_managed: bool,
        profile_owner_user_ids: &BTreeSet<i32>,
    ) -> Result<(), String> {
        self.authority
            .registry
            .write()
            .map_err(|_| "User registry write lock poisoned".to_owned())?
            .set_device_and_profile_owner_users(device_managed, profile_owner_user_ids);
        Ok(())
    }

    /// Reads `UserManagerInternal.isDeviceManaged()` from User's volatile mirror.
    pub fn is_device_managed(&self) -> Result<bool, String> {
        Ok(self
            .authority
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .is_device_managed())
    }

    /// Reads `UserManagerInternal.isUserManaged()` from User's volatile mirror.
    pub fn is_user_managed(&self, user_id: i32) -> Result<bool, String> {
        Ok(self
            .authority
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .is_user_managed(user_id))
    }
}

/// User's stateless production projection for PackageInstaller authorization.
///
/// Every call reads the one live User registry. Permission checks retain the original Binder
/// UID/PID captured by PackageInstaller before it clears identity and delegate to the already
/// attached AMS/Permission authority.
#[derive(Clone)]
pub struct NativeUserPackageInstallerEnvironment {
    authority: Arc<NativeUserAuthority>,
}

struct PackageInstallerCrossUserRequest<'a> {
    calling_uid: i32,
    calling_pid: i32,
    user_id: i32,
    require_full: bool,
    check_shell: bool,
    operation: &'a str,
}

#[cfg(target_os = "android")]
impl PackageInstallerUserEnvironmentSource for NativeUserPackageInstallerEnvironment {
    fn ensure_ready(&self) -> Result<(), String> {
        self.authority.require_package_installer_ready()
    }

    fn enforce_cross_user(
        &self,
        calling_uid: i32,
        calling_pid: i32,
        user_id: i32,
        require_full: bool,
        check_shell: bool,
        operation: &str,
    ) -> Result<(), String> {
        self.authority
            .enforce_package_installer_cross_user(PackageInstallerCrossUserRequest {
                calling_uid,
                calling_pid,
                user_id,
                require_full,
                check_shell,
                operation,
            })
    }

    fn is_install_restricted(&self, user_id: i32) -> Result<bool, String> {
        self.authority
            .package_installer_has_restriction(user_id, DISALLOW_INSTALL_APPS)
    }

    fn profile_parent_for_session_commit(
        &self,
        original_session_user_id: i32,
    ) -> Result<Option<i32>, String> {
        NativeUserPackageInstallerEnvironment::profile_parent_for_session_commit(
            self,
            original_session_user_id,
        )
    }
}

impl NativeUserPackageInstallerEnvironment {
    /// Reads the nullable API-34 profile parent for one concrete PackageInstaller session user.
    ///
    /// PackageInstaller calls this only from its existing post-install Handler after its own
    /// activity-manager-ready broadcast gate.  The result remains nullable so the Package
    /// consumer, like `PackageManagerService.sendSessionCommitBroadcast`, can select the original
    /// session user only after User has reported no parent.  This is not a cross-user Binder
    /// authorization: that check consumed the original caller UID/PID earlier in the session
    /// operation, before PI cleared identity.
    pub fn profile_parent_for_session_commit(
        &self,
        original_session_user_id: i32,
    ) -> Result<Option<i32>, String> {
        self.authority
            .package_installer_profile_parent_for_session_commit(original_session_user_id)
    }
}

impl UserPackageDeviceAdminInventory for NativeUserPackageDeviceAdminInventory {
    fn get_user_ids(&self) -> Result<Vec<i32>, String> {
        self.authority
            .get_user_ids_for_package_device_admin()
            .map_err(|error| error.to_string())
    }
}

/// User's live API-34 profile-topology projection for CrossProfileApps.
///
/// Integration adapts this concrete type to CrossProfileApps' consumer-owned User trait.  It
/// retains only the one User authority and reads its existing registry for every operation; it
/// does not copy profile topology, Package state, permission state, or Binder identity.
#[derive(Clone)]
pub struct NativeUserCrossProfileAppsProjection {
    authority: Arc<NativeUserAuthority>,
}

impl NativeUserCrossProfileAppsProjection {
    /// Fails closed until the host has published User's one Binder service.
    ///
    /// API-34 starts CrossProfileApps before the later Package/User `systemReady` pass, so the
    /// published phase is sufficient.  Calls before publication cannot observe an otherwise
    /// live-looking early registry.
    pub fn ensure_cross_profile_apps_user_ready(&self) -> Result<(), String> {
        self.authority.require_cross_profile_apps_ready()
    }

    /// Mirrors `UserManager.getEnabledProfileIds` for CrossProfileApps.
    ///
    /// The User registry's `enabled_only` projection excludes disabled, partial, and removing
    /// records, but deliberately does not treat `FLAG_QUIET_MODE` as disabled.  Thus a quiet
    /// managed profile remains present exactly as it does in API 34.
    pub fn enabled_profile_ids_including_quiet(&self, user_id: u32) -> Result<Vec<u32>, String> {
        self.ensure_cross_profile_apps_user_ready()?;
        self.authority.local_service.profile_ids(user_id, true)
    }

    /// Mirrors `UserManager.getProfileIds(userId, enabledOnly)` through one fresh User registry
    /// read, preserving the distinct disabled, partial, removing, and quiet-mode predicates.
    pub fn profile_ids(&self, user_id: u32, enabled_only: bool) -> Result<Vec<u32>, String> {
        self.ensure_cross_profile_apps_user_ready()?;
        self.authority
            .local_service
            .profile_ids(user_id, enabled_only)
    }

    /// Mirrors `UserManager.isSameProfileGroup` while CrossProfileApps holds its existing clean
    /// Binder-identity scope.
    ///
    /// The caller owns identity clearing, matching the Java call site.  This method neither
    /// captures nor replaces that scope; it performs only the live User registry read.
    pub fn is_same_profile_group_after_identity_clear(
        &self,
        first_user_id: u32,
        second_user_id: u32,
    ) -> Result<bool, String> {
        self.ensure_cross_profile_apps_user_ready()?;
        self.authority
            .local_service
            .is_same_profile_group(first_user_id, second_user_id)
    }

    /// Mirrors `UserManager.isManagedProfile` while CrossProfileApps holds its existing clean
    /// Binder-identity scope.
    ///
    /// This follows API-34's `getProfileType` through `getUserInfoLU`: a partial user that is
    /// not yet in the removing set is hidden, while a removing record retains its type until
    /// final cleanup.  An absent/hidden user has no managed profile type and returns `false`.
    pub fn is_managed_profile_after_identity_clear(&self, user_id: u32) -> Result<bool, String> {
        self.ensure_cross_profile_apps_user_ready()?;
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))?;
        let registry = self
            .authority
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?;
        Ok(registry
            .user_info(user_id)
            .map(|user| user.is_managed_profile())
            .unwrap_or(false))
    }
}

/// UserManagerInternal facts consumed by API-34 PermissionPolicyService.
///
/// This handle retains only the one Native User authority. It owns no user-ID cache, lifecycle
/// state, Handler, or PermissionPolicy state: every call crosses User's publication gate and
/// reads the existing registry/state lock again. Keeping the ID scan and running predicate as
/// separate calls preserves the original start/stop/removal races observed by PermissionPolicy.
#[derive(Clone)]
pub struct NativeUserPermissionPolicyProjection {
    authority: Arc<NativeUserAuthority>,
}

impl NativeUserPermissionPolicyProjection {
    /// API-34 `UserManagerInternal.getUserIds()` in User's authoritative cached order.
    ///
    /// Partial and pre-created users are absent. A user whose removal has begun remains present
    /// until final metadata cleanup refreshes the cached IDs, exactly like `mUserIds`.
    pub fn user_ids(&self) -> Result<Vec<u32>, String> {
        self.authority.require_permission_policy_ready()?;
        let user_ids = self.authority.local_service.get_user_ids()?;
        if user_ids.windows(2).any(|ids| ids[0] >= ids[1]) {
            return Err(
                "User PermissionPolicy projection is not strictly ascending and unique".into(),
            );
        }
        Ok(user_ids)
    }

    /// API-34 `UserManagerInternal.isUserRunning(userId)` over the existing `mUserStates` mirror.
    ///
    /// BOOTING, RUNNING_LOCKED, RUNNING_UNLOCKING, and RUNNING_UNLOCKED are running; a missing
    /// state, STOPPING, and SHUTDOWN are not. This deliberately does not consult Storage key or
    /// CE-prepared state, including while a stopping user's key remains unlocked.
    pub fn is_user_running(&self, user_id: u32) -> Result<bool, String> {
        self.authority.require_permission_policy_ready()?;
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))?;
        Ok(self
            .authority
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .is_user_running(user_id))
    }
}

/// AppHibernation's two UserManager calls from its stats pull executor. The view retains the
/// original User authority, not a user snapshot; each call applies UserManagerService's Binder
/// caller policy before reading the live registry or mUserStates/Storage key state.
#[derive(Clone)]
pub struct NativeUserAppHibernationProjection {
    authority: Arc<NativeUserAuthority>,
}

impl NativeUserAppHibernationProjection {
    fn ensure_published(&self) -> Result<(), UserServiceError> {
        let phase = lock_unpoisoned(&self.authority.phase);
        if *phase == UserServicePhase::Constructed {
            Err(UserServiceError::NotReady(
                "UserManager Binder is not published for AppHibernation".to_owned()))
        } else {
            Ok(())
        }
    }

    /// UserManager.getAliveUsers -> IUserManager.getUsers(true, true, true). The original
    /// permission check precedes mUsersLock, and userWithName runs under that lock even though
    /// AppHibernation subsequently reads only IDs; its resource failures remain observable.
    pub fn get_alive_users(&self, caller: UserCaller) -> Result<Vec<i32>, UserServiceError> {
        self.ensure_published()?;
        self.authority.enforce_create_users(caller, "query users")?;
        let registry = read_unpoisoned(&self.authority.registry);
        registry.get_users(true, true, true).into_iter().map(|user| {
            self.authority.names.user_with_name(&user)
                .map(|named| named.id)
        }).collect()
    }

    /// UserManager.isUserUnlockingOrUnlocked: same-profile-group callers bypass the cross-user
    /// grant, otherwise MANAGE_USERS or INTERACT_ACROSS_USERS is required before the existing
    /// UserManagerInternal state/Storage query. No cached running-user approximation is used.
    pub fn is_user_unlocking_or_unlocked(&self, caller: UserCaller, user_id: i32)
        -> Result<bool, UserServiceError> {
        self.ensure_published()?;
        let calling_user_id = caller.user_id()?;
        let same_group = read_unpoisoned(&self.authority.registry)
            .is_same_profile_group(calling_user_id, user_id);
        if calling_user_id != user_id && !same_group && !caller.is_system_or_root()
            && !self.authority.permissions.has_permission(caller, PERMISSION_MANAGE_USERS)
                .map_err(|error| dependency("Permission MANAGE_USERS", error))?
            && !self.authority.permissions.has_permission(caller, PERMISSION_INTERACT_ACROSS_USERS)
                .map_err(|error| dependency("Permission INTERACT_ACROSS_USERS", error))? {
            return Err(UserServiceError::Security(
                "You need INTERACT_ACROSS_USERS or MANAGE_USERS permission to: check isUserUnlockingOrUnlocked".to_owned()));
        }
        match u32::try_from(user_id) {
            Ok(user_id) => self.authority.is_user_unlocking_or_unlocked(user_id),
            // SparseIntArray.get(negativeId, STATE_NONE) in the original LocalService.
            Err(_) => Ok(false),
        }
    }

    /// UserManager.isUserUnlocked has the same cross-profile permission and caller identity as
    /// isUserUnlockingOrUnlocked, but `STATE_RUNNING_UNLOCKING` must still return false.
    pub fn is_user_unlocked(&self, caller: UserCaller, user_id: i32)
        -> Result<bool, UserServiceError> {
        self.ensure_published()?;
        let calling_user_id = caller.user_id()?;
        let same_group = read_unpoisoned(&self.authority.registry)
            .is_same_profile_group(calling_user_id, user_id);
        if calling_user_id != user_id && !same_group && !caller.is_system_or_root()
            && !self.authority.permissions.has_permission(caller, PERMISSION_MANAGE_USERS)
                .map_err(|error| dependency("Permission MANAGE_USERS", error))?
            && !self.authority.permissions.has_permission(caller, PERMISSION_INTERACT_ACROSS_USERS)
                .map_err(|error| dependency("Permission INTERACT_ACROSS_USERS", error))? {
            return Err(UserServiceError::Security(
                "You need INTERACT_ACROSS_USERS or MANAGE_USERS permission to: check isUserUnlocked".to_owned()));
        }
        match u32::try_from(user_id) {
            Ok(user_id) => self.authority.is_user_unlocked(user_id),
            Err(_) => Ok(false),
        }
    }
}

/// UserManager/UserManagerInternal facts consumed by the system-process SettingsProvider.
///
/// This is a live process-local view of the one User authority.  It deliberately does not retain
/// a user list, restriction set, profile graph, lifecycle state, Binder identity, or execution
/// context.  The Settings image owns its API policy and identity-clearing scopes; this projection
/// implements only the API-34 UserManagerService facts reached by those calls.
#[derive(Clone)]
pub struct NativeUserSettingsProviderProjection {
    authority: Arc<NativeUserAuthority>,
}

impl NativeUserSettingsProviderProjection {
    /// Registers SettingsProvider's permanent, same-process IUserRestrictionsListener target.
    ///
    /// API-34 calls the local Stub directly: no Binder hop, immediate replay, additional Handler
    /// or unregister operation is introduced here. The existing UserManagerInternal registry
    /// owns the strong listener and invokes it in its original restrictions-dispatch position.
    /// Local callback failures propagate; they must not be swallowed as RemoteException (that
    /// catch belongs only to a remote Binder target, which this system-process API does not take).
    pub fn add_settings_restrictions_listener(
        &self,
        listener: Arc<dyn UserRestrictionsListener>,
    ) -> Result<(), String> {
        self.require_system_settings_caller()?;
        self.authority.local_service.add_user_restrictions_listener(listener);
        Ok(())
    }

    fn require_system_settings_caller(&self) -> Result<(), String> {
        // Check the current Binder identity, not the original Settings mutation UID passed as
        // data to isSettingRestrictedForUser. Root and other users' system appIds are not UID 1000.
        if binder::ThreadState::get_calling_uid() != SYSTEM_UID {
            return Err("Non-system caller".to_owned());
        }
        self.ensure_settings_provider_user_ready()
    }

    /// Fails closed until the host has published User's existing Binder service.
    ///
    /// API 34 installs the system SettingsProvider before `UserManagerService.systemReady()`, so
    /// publication, rather than the later system-ready phases, is the exact availability gate.
    pub fn ensure_settings_provider_user_ready(&self) -> Result<(), String> {
        self.authority.require_settings_provider_ready()
    }

    /// Mirrors `UserManagerService.LocalService.exists`, including partial and pre-created users.
    pub fn user_exists(&self, user_id: i32) -> Result<bool, String> {
        self.ensure_settings_provider_user_ready()?;
        Ok(self
            .authority
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .user(user_id)
            .is_some())
    }

    /// Mechanical API-34 `UserRestrictionsUtils.isSettingRestrictedForUser` projection.
    ///
    /// The setting/value decision remains User-owned policy.  The caller supplies the original
    /// mutation UID retained by Settings across its clean-identity call into User.
    pub fn is_user_setting_restricted(
        &self,
        setting: &str,
        user_id: i32,
        value: Option<&str>,
        calling_uid: u32,
    ) -> Result<bool, String> {
        self.require_system_settings_caller()?;
        let restrictions = self
            .authority
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .effective_restrictions(user_id);

        let restriction = match setting {
            "location_mode" => {
                if restrictions.contains("no_config_location") && calling_uid != SYSTEM_UID {
                    return Ok(true);
                }
                if value == Some("0") {
                    return Ok(false);
                }
                "no_share_location"
            }
            "install_non_market_apps" => {
                if value == Some("0") {
                    return Ok(false);
                }
                "no_install_unknown_sources"
            }
            "adb_enabled" | "adb_wifi_enabled" => {
                if value == Some("0") {
                    return Ok(false);
                }
                "no_debugging_features"
            }
            "verifier_verify_adb_installs" => {
                if value == Some("1") {
                    return Ok(false);
                }
                "ensure_verify_apps"
            }
            "preferred_network_mode" => "no_config_mobile_networks",
            "always_on_vpn_app" | "always_on_vpn_lockdown" | "always_on_vpn_lockdown_whitelist" => {
                let app_id = calling_uid % PER_USER_RANGE as u32;
                if app_id == ROOT_UID || app_id == SYSTEM_UID {
                    return Ok(false);
                }
                "no_config_vpn"
            }
            "safe_boot_disallowed" => {
                if value == Some("1") {
                    return Ok(false);
                }
                "no_safe_boot"
            }
            "airplane_mode_on" => {
                if value == Some("0") {
                    return Ok(false);
                }
                "no_airplane_mode"
            }
            "doze_enabled"
            | "doze_always_on"
            | "doze_pulse_on_pick_up"
            | "doze_pulse_on_long_press"
            | "doze_pulse_on_double_tap" => {
                if value == Some("0") {
                    return Ok(false);
                }
                "no_ambient_display"
            }
            "screen_brightness" | "screen_brightness_float" | "screen_brightness_mode" => {
                if calling_uid == SYSTEM_UID {
                    return Ok(false);
                }
                "no_config_brightness"
            }
            "auto_time" | "auto_time_zone" => {
                if calling_uid == SYSTEM_UID {
                    return Ok(false);
                }
                "no_config_date_time"
            }
            "screen_off_timeout" => {
                if calling_uid == SYSTEM_UID {
                    return Ok(false);
                }
                "no_config_screen_timeout"
            }
            "private_dns_mode" | "private_dns_specifier" => {
                if calling_uid == SYSTEM_UID {
                    return Ok(false);
                }
                "disallow_config_private_dns"
            }
            _ if setting.starts_with("data_roaming") => {
                if value == Some("0") {
                    return Ok(false);
                }
                "no_data_roaming"
            }
            _ => return Ok(false),
        };
        Ok(restrictions.contains(restriction))
    }

    /// Mirrors nullable `UserManager.getProfileParent` from one User registry read.
    pub fn profile_parent(&self, user_id: i32) -> Result<Option<i32>, String> {
        self.ensure_settings_provider_user_ready()?;
        self.authority.profile_parent(user_id)
    }

    /// Mirrors `UserManager.getAliveUsers`: partial, dying, and pre-created users are excluded.
    pub fn get_alive_user_ids(&self) -> Result<Vec<i32>, String> {
        self.ensure_settings_provider_user_ready()?;
        Ok(self
            .authority
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .live_user_ids())
    }

    /// Mirrors `UserManager.getProfileIdsWithDisabled`, retaining disabled profiles while
    /// excluding partial and removing records.
    pub fn get_profile_ids_with_disabled(&self, user_id: i32) -> Result<Vec<i32>, String> {
        self.ensure_settings_provider_user_ready()?;
        Ok(self
            .authority
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .profile_ids(user_id, false))
    }

    /// Reads UserManagerService's existing `mUserStates` mirror.
    ///
    /// AMS/UserController remains the lifecycle producer through UserManagerInternal's state
    /// sink.  This method neither queries AMS nor creates a second lifecycle authority.
    pub fn is_user_running(&self, user_id: i32) -> Result<bool, String> {
        self.ensure_settings_provider_user_ready()?;
        Ok(self
            .authority
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .is_user_running(user_id))
    }
}

/// User's one live source for Package install user/profile/restriction and lifecycle facts.
///
/// It retains only the real User authority.  Every call checks the actual publication/readiness
/// state and re-reads the User registry plus Storage's current key/CE snapshot; it owns no cache,
/// worker, or alternate lifecycle state machine.
#[derive(Clone)]
pub struct NativePackageInstallUserFactsSource {
    authority: Arc<NativeUserAuthority>,
}

impl PackageInstallUserFactsSource for NativePackageInstallUserFactsSource {
    fn snapshot(
        &self,
        target: PackageInstallUserTarget,
    ) -> Result<PackageInstallUserFactsSnapshot, String> {
        self.authority
            .package_install_user_facts_snapshot(target)
            .map_err(|error| error.to_string())
    }
}

/// User's one live source for Storage's vold-reset roster and AMS lifecycle facts.
///
/// It retains the same authority as every other User local projection.  It does not attach a
/// Storage listener, retain a User list, or turn a UserController state transition into a new
/// callback path; callers re-read it at their existing lifecycle boundary.
#[derive(Clone)]
pub struct NativeUserStorageResetFactsSource {
    authority: Arc<NativeUserAuthority>,
}

impl UserStorageResetFactsSource for NativeUserStorageResetFactsSource {
    fn should_ignore_prepare_storage_errors(&self, user_id: i32) -> Result<bool, String> {
        let registry = read_unpoisoned(&self.authority.registry);
        Ok(registry.user(user_id).map_or(false, |user| user.ignore_prepare_storage_errors))
    }

    fn is_media_shared_with_parent(&self, user_id: i32) -> Result<bool, String> {
        let registry = self
            .authority
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?;
        match registry.user_info(user_id) {
            Some(user) => {
                media_shared_with_parent(&registry, user).map_err(|error| error.to_string())
            }
            None => Ok(false),
        }
    }

    fn storage_profile_group_id(&self, user_id: i32) -> Result<Option<i32>, String> {
        let registry = self
            .authority
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?;
        Ok(registry
            .user_info(user_id)
            .map(|user| user.profile_group_id))
    }

    fn snapshot(&self) -> Result<UserStorageResetFactsSnapshot, String> {
        self.authority
            .storage_reset_facts_snapshot()
            .map_err(|error| error.to_string())
    }

    fn is_current(&self, snapshot: &UserStorageResetFactsSnapshot) -> Result<bool, String> {
        if snapshot.generation.user_generation == 0 {
            return Ok(false);
        }
        Ok(self
            .authority
            .storage_reset_facts_snapshot()
            .map_err(|error| error.to_string())?
            == *snapshot)
    }
}

impl NativeUserAuthority {
    // LocalService's original mUserStates query has no Settings/permission-policy
    // readiness gate. Keep the existing registry lock and STATE_NONE fallback.
    pub(crate) fn is_user_running_local(&self, user_id: i32) -> bool {
        read_unpoisoned(&self.registry).is_user_running(user_id)
    }

    /// Original UserManagerInternal.getUserJourneyLogger, retaining UMS's one logger.
    pub fn user_journey_logger(&self) -> Arc<UserJourneyLogger> {
        Arc::clone(&self.journey_logger)
    }
    /// UserManagerService.onUserLoggedIn from UserController's completed-unlock callback.
    /// The live PackagePartitions fingerprint is read at this original point, then the same
    /// User registry is updated and its existing delayed writer persists user XML.
    pub fn on_user_logged_in(&self, user_id: i32) -> Result<(), UserServiceError> {
        let now = self.environment.current_wall_time_millis()
            .map_err(|error| dependency("User foreground wall clock", error))?;
        let fingerprint = self.environment.package_build_fingerprint()
            .map_err(|error| dependency("PackagePartitions fingerprint", error))?;
        let write = self.with_user_write(|registry| Ok(
            registry.on_user_logged_in(user_id, now, fingerprint)))?;
        if let Some(write) = write {
            match self.main_handler_handle()?.schedule_write(write) {
                Ok(()) | Err(UserMainHandlerError::QueueClosed) => (),
                Err(error) => return Err(main_handler_error(error)),
            }
        } else {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "UserManagerService",
                &format!("userForeground: unknown user #{user_id}"));
        }
        Ok(())
    }

    /// UserManager.makeInitialized retains its MANAGE_USERS check and only schedules a write
    /// when the same registry actually transitions FLAG_INITIALIZED.
    pub fn make_initialized(&self, caller: UserCaller, user_id: i32)
        -> Result<(), UserServiceError> {
        self.enforce_manage_users(caller, "makeInitialized")?;
        let write = self.with_user_write(|registry| Ok(registry.make_initialized(user_id)))?;
        if let Some(write) = write {
            match self.main_handler_handle()?.schedule_write(write) {
                Ok(()) | Err(UserMainHandlerError::QueueClosed) => (),
                Err(error) => return Err(main_handler_error(error)),
            }
        } else {
            let exists = read_unpoisoned(&self.registry).user_info(user_id).is_some();
            if !exists {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "UserManagerService",
                    &format!("makeInitialized: unknown user #{user_id}"));
            }
        }
        Ok(())
    }

    /// The PackagePartitions constant belongs to the same live Package owner used by UMS.
    pub fn package_partitions_fingerprint(&self) -> Result<String, UserServiceError> {
        self.environment.package_build_fingerprint()
            .map_err(|error| dependency("PackagePartitions fingerprint", error))
    }
    /// Returns UserManagerInternal's live DevicePolicy owner-flag endpoint.
    pub fn device_policy_mirror(self: &Arc<Self>) -> NativeUserDevicePolicyMirror {
        NativeUserDevicePolicyMirror {
            authority: Arc::clone(self),
        }
    }

    /// Reads API-34 `UserManagerService.getProfileParentLU` from the one live User registry.
    ///
    /// This is deliberately only the nullable topology fact.  Each consumer applies its own
    /// lifecycle/readiness boundary and retains its own caller-identity semantics around it.
    fn profile_parent(&self, user_id: i32) -> Result<Option<i32>, String> {
        Ok(self
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .profile_parent(user_id)
            .map(|parent| parent.id))
    }

    /// Consumes the one prepared registry, attaches one User Handler to system_server's existing
    /// main Looper. Registry recovery already updated the shared UserPackage cache. Binder creation
    /// is owned by the single composition API in `binder_service.rs`.
    pub(crate) fn open(inputs: UserAuthorityInputs) -> Result<Arc<Self>, UserServiceError> {
        #[cfg(target_os = "android")]
        let visibility = UserVisibilityMediator::new(
            native_framework::native_user_manager::visible_background_users_enabled()
                .map_err(|error| dependency("UserManager visible-background resources", error.to_string()))?,
            native_framework::native_user_manager::visible_background_users_on_default_display_enabled()
                .map_err(|error| dependency("UserManager default-display visibility resources", error.to_string()))?,
        ).map_err(UserServiceError::State)?;
        #[cfg(not(target_os = "android"))]
        let visibility = UserVisibilityMediator::new(false, false).map_err(UserServiceError::State)?;
        let UserAuthorityInputs {
            prepared_registry,
            app_restrictions,
            system_package_installer,
            package_whitelist_mode,
            permissions,
            package,
            activity_manager,
            broadcasts,
            restriction_effects,
            voice_interaction,
            environment,
            system_server_main_handler,
        } = inputs;
        let PreparedUserRegistry {
            names,
            registry,
            local_service,
            listener_dispatcher,
            load_diagnostics,
            initial_user_ids: _,
            package_lock,
        } = prepared_registry;
        let authority = Arc::new(Self {
            journey_logger: Arc::new(UserJourneyLogger::new()),
            names,
            registry,
            local_service,
            listener_dispatcher,
            visibility_mediator: Mutex::new(visibility),
            visibility_listeners: Mutex::new(Vec::new()),
            package_lock,
            permissions,
            system_package_installer,
            package_whitelist_mode,
            environment,
            effects: UserEffectExecutor {
                package,
                activity_manager,
                broadcasts,
                restriction_effects,
                voice_interaction,
            },
            late_owners: UserLateOwners::empty(),
            app_restrictions,
            main_handler: Mutex::new(None),
            app_ops_acquired: AtomicBool::new(false),
            system_ready_receivers: Mutex::new(None),
            restrictions_lock: Mutex::new(()),
            app_restrictions_lock: Mutex::new(()),
            lifecycle_transition_lock: Mutex::new(()),
            phase: Mutex::new(UserServicePhase::Constructed),
            user_facts_generation: AtomicU64::new(1),
            diagnostics: Mutex::new(
                load_diagnostics
                    .into_iter()
                    .map(|diagnostic| UserServiceDiagnostic::Load(format!("{diagnostic:?}")))
                    .collect(),
            ),
        });

        // Constructing UserManagerService's WatchedUserStates invalidates the original
        // UserManager cache before LocalService or Binder can observe this authority.
        invalidate_user_unlocked_cache()?;

        let sink: Arc<dyn UserMainHandlerSink> = authority.clone();
        let queue = UserMainHandlerQueue::attach_handler(system_server_main_handler, sink);
        let handle = queue.handle();
        *lock_unpoisoned(&authority.main_handler) = Some(AttachedMainHandler { queue, handle });

        // UMS constructor publishes its LocalService after recovered User state and the system
        // package installer exist, independently of later Binder publication/systemReady.
        #[cfg(target_os = "android")]
        super::local_service::publish(&authority)
            .map_err(|error| dependency("UserManagerInternal publication", error))?;

        Ok(authority)
    }

    /// Process-local UserManagerInternal-style read handle for Package, AppOps, Permission, and
    /// AMS.  This does not create a Binder hop or duplicate User state.
    pub fn snapshot_authority(&self) -> UserSnapshotAuthority {
        self.local_service.clone()
    }

    /// Returns User's live profile-topology projection for CrossProfileApps.
    ///
    /// The returned handle may be retained through later boot phases, but every operation checks
    /// the existing User publication gate and reads the authoritative registry again.  The host
    /// adapts it at the CrossProfileApps-owned trait boundary rather than giving that owner
    /// mutable User state or a copied topology.
    pub fn cross_profile_apps_projection(self: &Arc<Self>) -> NativeUserCrossProfileAppsProjection {
        NativeUserCrossProfileAppsProjection {
            authority: Arc::clone(self),
        }
    }

    /// Returns PermissionPolicy's live UserManagerInternal projection.
    ///
    /// Integration may retain the handle before publication, but all reads remain fail-closed
    /// until the existing User Binder publication boundary has completed.
    pub fn permission_policy_projection(self: &Arc<Self>) -> NativeUserPermissionPolicyProjection {
        NativeUserPermissionPolicyProjection {
            authority: Arc::clone(self),
        }
    }

    /// One live UserManager view for AppHibernation's registered stats callback.
    pub fn app_hibernation_projection(self: &Arc<Self>) -> NativeUserAppHibernationProjection {
        NativeUserAppHibernationProjection { authority: Arc::clone(self) }
    }

    /// Returns the live UserManager facts required by the system-process SettingsProvider.
    pub fn settings_provider_projection(self: &Arc<Self>) -> NativeUserSettingsProviderProjection {
        NativeUserSettingsProviderProjection {
            authority: Arc::clone(self),
        }
    }

    /// Returns PackageInstaller's live User-owned authorization projection.
    pub fn package_installer_environment(
        self: &Arc<Self>,
    ) -> NativeUserPackageInstallerEnvironment {
        NativeUserPackageInstallerEnvironment {
            authority: Arc::clone(self),
        }
    }

    /// Returns the one-method, live User inventory for Package/DPM's all-user device-admin
    /// deletion preflight.  The adapter remains unavailable for successful reads until the host
    /// has published User, and each later call re-reads the exact User-owned cached projection.
    pub fn package_device_admin_inventory(
        self: &Arc<Self>,
    ) -> Arc<dyn UserPackageDeviceAdminInventory> {
        Arc::new(NativeUserPackageDeviceAdminInventory {
            authority: Arc::clone(self),
        })
    }

    fn get_user_ids_for_package_device_admin(&self) -> Result<Vec<i32>, UserServiceError> {
        // `UserManagerInternal` is not a viable source for Package/DPM until the User authority
        // itself has crossed the existing Binder-publication boundary.  Do not substitute an
        // empty vector during construction: it would permit a package deletion before DPM can
        // observe every eligible user.
        let published = {
            let phase = self.phase.lock().map_err(|_| {
                UserServiceError::NotReady(
                    "User authority publication state is unavailable for package device-admin inventory"
                        .into(),
                )
            })?;
            *phase != UserServicePhase::Constructed
        };
        if !published {
            return Err(UserServiceError::NotReady(
                "User authority is not published for package device-admin inventory".into(),
            ));
        }

        // The local snapshot takes User's real registry read lock on every invocation.  Unlike
        // the service's internal recovery reads, it propagates a poisoned/read failure so this
        // security preflight is fail-closed.  `UserRegistry::user_ids()` is the mechanical
        // updateUserIds() projection: partial/pre-created excluded, removing not independently
        // filtered, ascending by SparseArray/BTreeMap key, and unique.
        let user_ids = self
            .local_service
            .get_user_ids()
            .map_err(|error| UserServiceError::NotReady(format!(
                "User package device-admin inventory is unavailable: {error}"
            )))?
            .into_iter()
            .map(|user_id| {
                i32::try_from(user_id).map_err(|_| {
                    UserServiceError::State(format!(
                        "User package device-admin inventory contains out-of-range user ID {user_id}"
                    ))
                })
            })
            .collect::<Result<Vec<_>, _>>()?;

        if user_ids.windows(2).any(|ids| ids[0] >= ids[1]) {
            return Err(UserServiceError::State(
                "User package device-admin inventory is not strictly ascending and unique".into(),
            ));
        }
        Ok(user_ids)
    }

    /// Returns User's narrow, live Package-install facts source.  The caller receives neither a
    /// mutable registry nor a snapshot retained by User; each `snapshot` invocation starts again
    /// at the User publication/readiness boundary.
    pub fn package_install_user_facts_source(
        self: &Arc<Self>,
    ) -> Arc<dyn PackageInstallUserFactsSource> {
        Arc::new(NativePackageInstallUserFactsSource {
            authority: Arc::clone(self),
        })
    }

    /// Returns User's one narrow source for Storage's vold reset and later lifecycle replay.
    ///
    /// The source is intentionally owner-neutral: it exposes no Storage Binder, volume, or
    /// unlocked-vold-user state.  Integration must retain Storage's existing reset generation and
    /// `mSystemUnlockedUsers` authority, then revalidate this source before it issues each
    /// derived vold operation.
    pub fn storage_reset_facts_source(self: &Arc<Self>) -> Arc<dyn UserStorageResetFactsSource> {
        Arc::new(NativeUserStorageResetFactsSource {
            authority: Arc::clone(self),
        })
    }

    fn storage_reset_facts_snapshot(
        &self,
    ) -> Result<UserStorageResetFactsSnapshot, UserServiceError> {
        // AOSP getUsersInternal/isUserRunning read the existing user/state tables even before
        // activityManagerReady. An absent mUserStates entry remains STATE_NONE, not readiness.
        // Storage owns the separate boot-completed/daemon-connected gate for actual vold reset.
        let registry = self.registry.read().map_err(|_| {
            UserServiceError::NotReady(
                "User registry is unavailable for Storage reset facts".into(),
            )
        })?;
        // Both the roster and this token are captured while holding User's real registry read
        // lock.  Every writer advances the token before releasing its corresponding write lock,
        // so a successful snapshot never labels a changed roster/state with an old generation.
        let generation = self.user_facts_generation.load(Ordering::Acquire);
        build_storage_reset_facts_snapshot(&registry, generation)
    }

    fn package_install_user_facts_snapshot(
        &self,
        target: PackageInstallUserTarget,
    ) -> Result<PackageInstallUserFactsSnapshot, UserServiceError> {
        self.require_package_install_user_facts_ready()?;
        let storage = self.package_install_storage_key_owner()?;

        // Capture the Package, Permission, and Storage User projections plus their in-lock
        // generation before asking Storage.  User must not hold mUsersLock across a Storage call;
        // after Storage returns, the same generation is required again under the User read lock
        // before building the result.
        let (expected_valid_user_ids, expected_storage_user_ids, user_generation) = {
            let registry = self.registry.read().map_err(|_| {
                UserServiceError::NotReady(
                    "User registry is unavailable for Package install user facts".into(),
                )
            })?;
            let user_ids =
                checked_user_ids(registry.user_ids(), "Package install valid-user projection")?;
            let storage_user_ids = checked_user_ids(
                registry
                    .reconcile_storage_users()
                    .into_iter()
                    .map(|user| user.user_id)
                    .collect(),
                "Package install Storage-user projection",
            )?;
            (
                user_ids,
                storage_user_ids,
                self.user_facts_generation.load(Ordering::Acquire),
            )
        };

        let storage_facts = storage
            .package_install_user_storage_facts(&expected_storage_user_ids)
            .map_err(|error| {
                UserServiceError::NotReady(format!(
                    "Storage package-install user facts are unavailable: {error}"
                ))
            })?;

        let registry = self.registry.read().map_err(|_| {
            UserServiceError::NotReady(
                "User registry is unavailable for Package install user facts".into(),
            )
        })?;
        let current_generation = self.user_facts_generation.load(Ordering::Acquire);
        if current_generation != user_generation {
            return Err(UserServiceError::NotReady(
                "User install facts changed while Storage key/CE facts were read".into(),
            ));
        }
        let snapshot = build_package_install_user_facts_snapshot(
            &registry,
            target,
            user_generation,
            storage_facts,
        )?;
        if snapshot.valid_user_ids != expected_valid_user_ids
            || snapshot.storage_user_ids != expected_storage_user_ids
        {
            return Err(UserServiceError::State(
                "User install projection changed without advancing its install-facts generation"
                    .into(),
            ));
        }
        Ok(snapshot)
    }

    /// Mirrors `UserManagerInternal.isUserUnlockingOrUnlocked` from the same User-owned
    /// `mUserStates` projection that D03 updates through
    /// [`Self::set_user_state_from_activity_manager`].
    ///
    /// This deliberately does not consult AMS's separate started-user map, create a cache, or
    /// hold User's registry lock across Storage.  API 34 returns true only for
    /// `STATE_RUNNING_UNLOCKING` and `STATE_RUNNING_UNLOCKED`; for `STATE_STOPPING` and
    /// `STATE_SHUTDOWN` it queries `StorageManager.isUserKeyUnlocked` after clearing identity.
    /// A missing Storage attachment is the static helper's early-boot no-`mount` result (false),
    /// while a real attached Storage failure remains observable to the caller.
    pub fn is_user_unlocking_or_unlocked(&self, user_id: u32) -> Result<bool, UserServiceError> {
        let user_id = i32::try_from(user_id).map_err(|_| {
            UserServiceError::InvalidArgument(format!(
                "Android user ID {user_id} exceeds the signed range"
            ))
        })?;
        let state = read_unpoisoned(&self.registry).unlocking_or_unlocked_state(user_id);
        match state {
            UserUnlockingOrUnlockedState::Locked => Ok(false),
            UserUnlockingOrUnlockedState::UnlockingOrUnlocked => Ok(true),
            UserUnlockingOrUnlockedState::StoppingOrShutdown => {
                let Some(storage_keys) = self.attached_storage_key_owner() else {
                    // StorageManager.isUserKeyUnlocked logs and returns false before `mount` is
                    // available.  Do not manufacture an unlocked state during this boot window.
                    return Ok(false);
                };
                let _identity = BinderCallingIdentity::clear();
                storage_keys
                    .is_user_key_unlocked(user_id)
                    .map_err(|error| dependency("StorageManager.isUserKeyUnlocked", error))
            }
        }
    }

    /// `UserManagerInternal.isUserUnlocked`: only RUNNING_UNLOCKED is true. The Storage key
    /// exception for STOPPING/SHUTDOWN is queried after dropping User's state lock and under
    /// cleared Binder identity, just as in the original LocalService.
    pub fn is_user_unlocked(&self, user_id: u32) -> Result<bool, UserServiceError> {
        let user_id = i32::try_from(user_id).map_err(|_| {
            UserServiceError::InvalidArgument(format!(
                "Android user ID {user_id} exceeds the signed range"
            ))
        })?;
        let state = read_unpoisoned(&self.registry).unlocked_state(user_id);
        match state {
            UserUnlockedState::Locked => Ok(false),
            UserUnlockedState::Unlocked => Ok(true),
            UserUnlockedState::StoppingOrShutdown => {
                let Some(storage_keys) = self.attached_storage_key_owner() else {
                    return Ok(false);
                };
                let _identity = BinderCallingIdentity::clear();
                storage_keys
                    .is_user_key_unlocked(user_id)
                    .map_err(|error| dependency("StorageManager.isUserKeyUnlocked", error))
            }
        }
    }

    /// Records the host's successful registration of the already-created Binder as `user`.
    /// `system_ready` is rejected until this one-way publication boundary has been crossed.
    pub(crate) fn publication_complete(&self) -> Result<(), UserServiceError> {
        let _lifecycle_transition = lock_unpoisoned(&self.lifecycle_transition_lock);
        self.advance_phase(UserServicePhase::Constructed, UserServicePhase::Published)
    }

    /// Attaches the AppOps owner at the same boundary where API-34 UMS resolves `appops`.
    pub fn attach_app_ops_owner(
        &self,
        owner: Arc<dyn UserAppOpsEffects>,
    ) -> Result<(), UserServiceError> {
        let mut slot = lock_unpoisoned(&self.late_owners.app_ops);
        if slot.is_some() {
            return Err(owner_already_attached("AppOps"));
        }
        *slot = Some(owner);
        Ok(())
    }

    /// Attaches PackageManagerService's existing whole-batch `mInstallLock` capability for
    /// UserDataPreparer. The host must source this from the exact same Package authority passed
    /// as [`UserAuthorityInputs::package`]; User receives no Package snapshot, install API, or
    /// app-data state through this edge.
    pub fn attach_package_user_data_lock_owner(
        &self,
        owner: Arc<dyn UserDataPreparerPackageLock>,
    ) -> Result<(), UserServiceError> {
        let mut slot = lock_unpoisoned(&self.late_owners.package_user_data_lock);
        if slot.is_some() {
            return Err(owner_already_attached(
                "Package UserDataPreparer mInstallLock",
            ));
        }
        *slot = Some(owner);
        Ok(())
    }

    /// Attaches StorageManager's key and storage-directory contracts as one owner transition.
    pub fn attach_storage_owner(
        &self,
        storage_keys: Arc<dyn UserStorageKeyEffects>,
        storage: Arc<dyn UserStorageBackend>,
        user_data_preparer_completion: Arc<dyn UserDataPreparerCompletionEffects>,
    ) -> Result<(), UserServiceError> {
        let mut key_slot = lock_unpoisoned(&self.late_owners.storage_keys);
        let mut storage_slot = lock_unpoisoned(&self.late_owners.storage);
        let mut completion_slot = lock_unpoisoned(&self.late_owners.user_data_preparer_completion);
        if key_slot.is_some() || storage_slot.is_some() || completion_slot.is_some() {
            return Err(owner_already_attached("StorageManager"));
        }
        *key_slot = Some(storage_keys);
        *storage_slot = Some(storage);
        *completion_slot = Some(user_data_preparer_completion);
        Ok(())
    }

    pub fn attach_installd_owner(
        &self,
        owner: Arc<dyn UserDataInstallerBackend>,
    ) -> Result<(), UserServiceError> {
        let mut slot = lock_unpoisoned(&self.late_owners.installer);
        if slot.is_some() {
            return Err(owner_already_attached("installd"));
        }
        *slot = Some(owner);
        Ok(())
    }

    /// Atomically installs UserDataPreparer's production Storage and installd dependencies.
    ///
    /// The User-owned production composition calls this only after it has constructed every
    /// stateless adapter. Keeping the existing lock order makes a failed duplicate attachment
    /// leave all four slots unchanged instead of exposing a partially attached backend.
    pub(crate) fn attach_user_data_storage_production(
        &self,
        storage_keys: Arc<dyn UserStorageKeyEffects>,
        storage: Arc<dyn UserStorageBackend>,
        user_data_preparer_completion: Arc<dyn UserDataPreparerCompletionEffects>,
        installer: Arc<dyn UserDataInstallerBackend>,
    ) -> Result<(), UserServiceError> {
        let mut key_slot = lock_unpoisoned(&self.late_owners.storage_keys);
        let mut storage_slot = lock_unpoisoned(&self.late_owners.storage);
        let mut completion_slot = lock_unpoisoned(&self.late_owners.user_data_preparer_completion);
        let mut installer_slot = lock_unpoisoned(&self.late_owners.installer);
        if key_slot.is_some()
            || storage_slot.is_some()
            || completion_slot.is_some()
            || installer_slot.is_some()
        {
            return Err(owner_already_attached(
                "StorageManager/installd UserDataPreparer",
            ));
        }
        *key_slot = Some(storage_keys);
        *storage_slot = Some(storage);
        *completion_slot = Some(user_data_preparer_completion);
        *installer_slot = Some(installer);
        Ok(())
    }

    pub fn attach_lock_settings_owner(
        &self,
        owner: Arc<dyn UserLockSettingsEffects>,
    ) -> Result<(), UserServiceError> {
        let mut slot = lock_unpoisoned(&self.late_owners.lock_settings);
        if slot.is_some() {
            return Err(owner_already_attached("LockSettings"));
        }
        *slot = Some(owner);
        Ok(())
    }

    pub fn attach_activity_task_manager_owner(
        &self,
        owner: Arc<dyn UserActivityTaskManagerEffects>,
    ) -> Result<(), UserServiceError> {
        let mut slot = lock_unpoisoned(&self.late_owners.activity_task_manager);
        if slot.is_some() {
            return Err(owner_already_attached("ActivityTaskManager"));
        }
        *slot = Some(owner);
        Ok(())
    }

    pub fn attach_settings_owner(
        &self,
        owner: Arc<dyn UserSettingsEffects>,
    ) -> Result<(), UserServiceError> {
        let mut slot = lock_unpoisoned(&self.late_owners.settings);
        if slot.is_some() {
            return Err(owner_already_attached("Settings"));
        }
        *slot = Some(owner);
        Ok(())
    }

    pub fn attach_restrictions_broadcast_owner(
        &self,
        owner: Arc<dyn RestrictionsBroadcastSource>,
    ) -> Result<(), UserServiceError> {
        let mut slot = lock_unpoisoned(&self.late_owners.restrictions_broadcasts);
        if slot.is_some() {
            return Err(owner_already_attached("RestrictionsBroadcastSource"));
        }
        *slot = Some(owner);
        Ok(())
    }

    pub fn attach_device_storage_monitor_owner(
        &self,
        owner: Arc<dyn UserDeviceStorageMonitor>,
    ) -> Result<(), UserServiceError> {
        let mut slot = lock_unpoisoned(&self.late_owners.device_storage_monitor);
        if slot.is_some() {
            return Err(owner_already_attached("DeviceStorageMonitor"));
        }
        *slot = Some(owner);
        Ok(())
    }

    pub fn diagnostics(&self) -> Vec<UserServiceDiagnostic> {
        lock_unpoisoned(&self.diagnostics).clone()
    }

    /// The host can surface asynchronous main-Handler owner failures instead of mistaking a
    /// posted restriction/application write for readiness.  The queue stays owned by User.
    pub fn main_handler_diagnostics(
        &self,
    ) -> Result<Vec<UserMainHandlerDiagnostic>, UserServiceError> {
        lock_unpoisoned(&self.main_handler)
            .as_ref()
            .map(|main| main.queue.diagnostics())
            .ok_or_else(|| UserServiceError::NotReady("User main Handler is not attached".into()))
    }

    pub fn phase(&self) -> UserServicePhase {
        *lock_unpoisoned(&self.phase)
    }

    fn require_cross_profile_apps_ready(&self) -> Result<(), String> {
        let phase = self
            .phase
            .lock()
            .map_err(|_| "User CrossProfileApps publication state is unavailable".to_owned())?;
        match *phase {
            UserServicePhase::Constructed => Err(
                "User CrossProfileApps projection is unavailable before user Binder publication"
                    .to_owned(),
            ),
            UserServicePhase::Published
            | UserServicePhase::SystemReady
            | UserServicePhase::ActivityManagerReady => Ok(()),
        }
    }

    fn require_settings_provider_ready(&self) -> Result<(), String> {
        let phase = self
            .phase
            .lock()
            .map_err(|_| "User SettingsProvider publication state is unavailable".to_owned())?;
        match *phase {
            UserServicePhase::Constructed => Err(
                "User SettingsProvider projection is unavailable before user Binder publication"
                    .to_owned(),
            ),
            UserServicePhase::Published
            | UserServicePhase::SystemReady
            | UserServicePhase::ActivityManagerReady => Ok(()),
        }
    }

    fn require_permission_policy_ready(&self) -> Result<(), String> {
        let phase = self
            .phase
            .lock()
            .map_err(|_| "User PermissionPolicy publication state is unavailable".to_owned())?;
        match *phase {
            UserServicePhase::Constructed => Err(
                "User PermissionPolicy projection is unavailable before user Binder publication"
                    .to_owned(),
            ),
            UserServicePhase::Published
            | UserServicePhase::SystemReady
            | UserServicePhase::ActivityManagerReady => Ok(()),
        }
    }

    /// PackageManagerService calls UserManagerService.systemReady before PackageInstaller's
    /// systemReady recovery. Earlier Binder operations still use the already-restored registry
    /// directly, matching API 34; this gate is the boot-recovery dependency fence only.
    fn require_package_installer_ready(&self) -> Result<(), String> {
        let phase = self
            .phase
            .lock()
            .map_err(|_| "User PackageInstaller readiness state is unavailable".to_owned())?;
        match *phase {
            UserServicePhase::Constructed | UserServicePhase::Published => Err(format!(
                "User PackageInstaller projection is unavailable before User systemReady (phase is {:?})",
                *phase
            )),
            UserServicePhase::SystemReady | UserServicePhase::ActivityManagerReady => Ok(()),
        }
    }

    /// The session-committed launcher broadcast is gated by PackageInstaller at
    /// `PHASE_ACTIVITY_MANAGER_READY`.  User must expose no earlier topology snapshot to that
    /// later Handler path because its own partial/pre-created cleanup finishes at the same phase.
    fn require_package_installer_session_commit_broadcast_ready(&self) -> Result<(), String> {
        let phase = self.phase.lock().map_err(|_| {
            "User PackageInstaller session-commit broadcast readiness state is unavailable"
                .to_owned()
        })?;
        if *phase != UserServicePhase::ActivityManagerReady {
            return Err(format!(
                "User PackageInstaller profile-parent projection is unavailable before activity-manager-ready (phase is {:?})",
                *phase
            ));
        }
        Ok(())
    }

    /// Live User query used only for PackageInstaller's post-install launcher delivery decision.
    ///
    /// A session has a concrete user; accepting `USER_ALL` or another negative sentinel would
    /// turn a corrupt D02 event into a broad delivery target.  For every valid user ID, preserve
    /// `getProfileParent`'s nullable behavior exactly: no profile, unknown user, or an absent
    /// parent returns `Ok(None)`.
    fn package_installer_profile_parent_for_session_commit(
        &self,
        original_session_user_id: i32,
    ) -> Result<Option<i32>, String> {
        if original_session_user_id < 0 {
            return Err(format!(
                "Invalid PackageInstaller session userId {original_session_user_id}"
            ));
        }
        self.require_package_installer_session_commit_broadcast_ready()?;
        self.profile_parent(original_session_user_id)
    }

    fn package_installer_has_restriction(
        &self,
        user_id: i32,
        restriction: &str,
    ) -> Result<bool, String> {
        if user_id < 0 {
            return Err(format!("Invalid userId {user_id}"));
        }
        Ok(self
            .registry
            .read()
            .map_err(|_| "User registry read lock poisoned".to_owned())?
            .effective_restrictions(user_id)
            .contains(restriction))
    }

    fn package_installer_has_permission(
        &self,
        caller: UserCaller,
        permission: &str,
    ) -> Result<bool, String> {
        self.permissions
            .has_permission_for_pid(caller, permission)
            .map_err(|error| dependency(permission, error).to_string())
    }

    fn enforce_package_installer_cross_user(
        &self,
        request: PackageInstallerCrossUserRequest<'_>,
    ) -> Result<(), String> {
        let PackageInstallerCrossUserRequest {
            calling_uid,
            calling_pid,
            user_id,
            require_full,
            check_shell,
            operation,
        } = request;
        if user_id < 0 {
            return Err(format!("Invalid userId {user_id}"));
        }
        let caller_uid =
            u32::try_from(calling_uid).map_err(|_| format!("Invalid calling UID {calling_uid}"))?;
        let caller = UserCaller {
            uid: caller_uid,
            pid: calling_pid,
        };

        // PackageManagerServiceUtils.enforceShellRestriction runs before the same-user and
        // system/root fast paths. Read the effective restriction once from User's live registry.
        if check_shell
            && calling_uid == SHELL_UID
            && self.package_installer_has_restriction(user_id, DISALLOW_DEBUGGING_FEATURES)?
        {
            return Err(format!(
                "Shell does not have permission to access user {user_id}"
            ));
        }

        let calling_user_id = i32::try_from(caller_uid / PER_USER_RANGE as u32)
            .map_err(|_| format!("calling UID {calling_uid} has an invalid Android user ID"))?;
        if calling_user_id == user_id {
            return Ok(());
        }
        // PackageManagerServiceUtils.isSystemOrRoot uses the complete UID, not appId.
        if calling_uid == ROOT_UID as i32 || calling_uid == SYSTEM_UID as i32 {
            return Ok(());
        }

        if self.package_installer_has_permission(caller, PERMISSION_INTERACT_ACROSS_USERS_FULL)?
            || (!require_full
                && self
                    .package_installer_has_permission(caller, PERMISSION_INTERACT_ACROSS_USERS)?)
        {
            return Ok(());
        }

        let mut message = format!(
            "{operation}: UID {calling_uid} requires {PERMISSION_INTERACT_ACROSS_USERS_FULL}"
        );
        if !require_full {
            message.push_str(" or ");
            message.push_str(PERMISSION_INTERACT_ACROSS_USERS);
        }
        message.push_str(&format!(" to access user {user_id}."));
        Err(message)
    }

    /// Original getMainUserId: checkQueryOrCreateUsersPermission before the same users lock.
    /// No identity clear, name/partial filtering, snapshot or primary-user substitution.
    pub fn main_user_id(&self, caller: UserCaller) -> Result<i32, UserServiceError> {
        if !caller.is_system_or_root()
            && !self.permissions.has_permission(caller, PERMISSION_MANAGE_USERS)
                .map_err(|error| dependency("Permission MANAGE_USERS", error))?
            && !self.permissions.has_permission(caller, PERMISSION_CREATE_USERS)
                .map_err(|error| dependency("Permission CREATE_USERS", error))?
            && !self.permissions.has_permission(caller, PERMISSION_QUERY_USERS)
                .map_err(|error| dependency("Permission QUERY_USERS", error))? {
            return Err(UserServiceError::Security(
                "You either need MANAGE_USERS, CREATE_USERS, or QUERY_USERS permission to: get main user id"
                    .to_owned()));
        }
        Ok(read_unpoisoned(&self.registry).main_user_id())
    }

    /// Original getUserSerialNumber: only mUsersLock/getUserInfoLU, no permission or name lookup.
    pub fn user_serial_number(&self, user_id: i32) -> i32 {
        let registry = read_unpoisoned(&self.registry);
        match registry.user_info(user_id) {
            Some(user) => user.serial_number,
            None => {
                if registry.user(user_id).is_some() {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "UserManagerService",
                        &format!("getUserInfo: unknown user #{user_id}"));
                }
                -1
            }
        }
    }
    /// Original getUserHandle: same mUsersLock/mUserIds order and getUserInfoLU
    /// filtering, with no permission/identity/name-completion or secondary queries.
    pub fn user_handle_for_serial(&self, serial: i32) -> i32 {
        let registry = read_unpoisoned(&self.registry);
        for user_id in registry.user_ids() {
            match registry.user_info(user_id) {
                Some(info) if info.serial_number == serial => return user_id,
                Some(_) => {},
                None if registry.user(user_id).is_some() => {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                        "UserManagerService", &format!("getUserInfo: unknown user #{user_id}"));
                },
                None => {},
            }
        }
        -1
    }
    /// Original UserManagerService.isQuietModeEnabled: acquire Package's outer monitor before
    /// mUsersLock, then inspect only an existing managed profile's live FLAG_QUIET_MODE.
    pub fn is_quiet_mode_enabled(&self, user_id: i32) -> Result<bool, UserServiceError> {
        let _package_guard = self.package_lock.acquire_user_mutation()
            .map_err(|error| dependency("Package lock", error))?;
        let info = {
            let registry = read_unpoisoned(&self.registry);
            let info = registry.user_info(user_id).cloned();
            if info.is_none() && registry.user(user_id).is_some() {
                // getUserInfoLU logs a partial, not-yet-removing user under mUsersLock.
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "UserManagerService",
                    &format!("getUserInfo: unknown user #{user_id}"));
            }
            info
        };
        Ok(info.as_ref().map_or(false, |info|
            info.is_managed_profile() && info.flags & FLAG_QUIET_MODE != 0))
    }
    /// Public getUserInfo semantics, distinct from Internal.exists and the all-user snapshot.
    /// Signed missing IDs return None after authorization, and names complete only the returned
    /// record while the original User registry lock remains held.
    pub fn user_info(&self, caller: UserCaller, user_id: i32)
        -> Result<Option<crate::native_user_state::UserRecord>, UserServiceError> {
        if !caller.is_system_or_root()
            && !self.permissions.has_permission(caller, PERMISSION_MANAGE_USERS)
                .map_err(|error| dependency("Permission MANAGE_USERS", error))?
            && !self.permissions.has_permission(caller, PERMISSION_CREATE_USERS)
                .map_err(|error| dependency("Permission CREATE_USERS", error))?
            && !self.permissions.has_permission(caller, PERMISSION_QUERY_USERS)
                .map_err(|error| dependency("Permission QUERY_USERS", error))? {
            return Err(UserServiceError::Security(
                "You either need MANAGE_USERS, CREATE_USERS, or QUERY_USERS permission to: query user"
                    .to_owned()));
        }
        let registry = read_unpoisoned(&self.registry);
        match registry.user_info(user_id) {
            Some(user) => self.names.user_with_name(user).map(Some),
            None => {
                if registry.user(user_id).is_some() {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "UserManagerService",
                        &format!("getUserInfo: unknown user #{user_id}"));
                }
                Ok(None)
            }
        }
    }

    /// Original public getProfileParent, not UserManagerInternal.profileParentId. Permission
    /// checking precedes mUsersLock and the nullable parent lookup does not complete user names.
    pub fn public_profile_parent(&self, caller: UserCaller, user_id: i32)
        -> Result<Option<crate::native_user_state::UserRecord>, UserServiceError> {
        if !caller.is_system_or_root()
            && !self.permissions.has_permission(caller, PERMISSION_MANAGE_USERS)
                .map_err(|error| dependency("Permission MANAGE_USERS", error))?
            && !self.permissions.has_permission(caller, PERMISSION_INTERACT_ACROSS_USERS)
                .map_err(|error| dependency("Permission INTERACT_ACROSS_USERS", error))? {
            return Err(UserServiceError::Security(
                "You need MANAGE_USERS or INTERACT_ACROSS_USERS permission to get the profile parent"
                    .to_owned()));
        }
        let registry = read_unpoisoned(&self.registry);
        Ok(Self::profile_parent_lu(&registry, user_id).cloned())
    }

    /// Original LocalService.getProfileParentId: no public Binder permission or publication
    /// gate. Missing/non-profile users keep their original signed identifier.
    pub fn get_profile_parent_id(&self, user_id: i32) -> i32 {
        let registry = read_unpoisoned(&self.registry);
        Self::profile_parent_lu(&registry, user_id).map_or(user_id, |parent| parent.id)
    }

    /// Original LocalService.isProfileAccessible, including the mUsersLock warning and
    /// exception boundaries. This is not the public getProfiles permission path.
    pub fn is_profile_accessible(&self, calling_user: i32, target_user: i32,
        debug_message: &str, throw_security_exception: bool)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        if target_user == calling_user { return Ok(true); }
        let registry = read_unpoisoned(&self.registry);
        let warn = |message: &str| {
            native_framework::native_log_output::warning_nullable(
                native_framework::native_log_output::SYSTEM,
                Some(&"UserManagerService".to_utf16_vec()),
                Some(&message.to_utf16_vec())).map(|_| ())
        };
        let user_info = |user_id: i32|
            -> Result<Option<&crate::native_user_state::UserRecord>,
                native_framework::native_handler_runtime::CallbackFailure> {
            let user = registry.user_info(user_id);
            if user.is_none() && registry.user(user_id).is_some() {
                warn(&format!("getUserInfo: unknown user #{user_id}"))?;
            }
            Ok(user)
        };
        let calling = user_info(calling_user)?;
        if calling.map_or(true, |user| user.is_profile()) {
            let message = format!("{debug_message} for another profile {target_user} from {calling_user}");
            if throw_security_exception {
                return Err(native_framework::native_throwable_sdk::security_message(
                    Some(&message.to_utf16_vec())));
            }
            warn(&message)?;
            return Ok(false);
        }
        let target = user_info(target_user)?;
        if target.map_or(true, |user| !user.is_enabled()) {
            if throw_security_exception {
                warn(&format!("{debug_message} for disabled profile {target_user} from {calling_user}"))?;
            }
            return Ok(false);
        }
        let calling = calling.expect("validated calling user");
        let target = target.expect("validated target user");
        if target.profile_group_id == USER_NULL || target.profile_group_id != calling.profile_group_id {
            if throw_security_exception {
                let message = format!("{debug_message} for unrelated profile {target_user}");
                return Err(native_framework::native_throwable_sdk::security_message(
                    Some(&message.to_utf16_vec())));
            }
            return Ok(false);
        }
        Ok(true)
    }

    // Both original public getProfileParent and LocalService.getProfileParentId share
    // getProfileParentLU, including each getUserInfoLU warning under mUsersLock.
    fn profile_parent_lu(registry: &UserRegistry, user_id: i32)
        -> Option<&crate::native_user_state::UserRecord> {
        let profile = match registry.user_info(user_id) {
            Some(profile) => profile,
            None => {
                if registry.user(user_id).is_some() {
                    native_framework::native_log_output::warning(
                        native_framework::native_log_output::SYSTEM, "UserManagerService",
                        &format!("getUserInfo: unknown user #{user_id}"));
                }
                return None;
            }
        };
        if profile.profile_group_id == user_id || profile.profile_group_id == USER_NULL {
            return None;
        }
        let parent_id = profile.profile_group_id;
        let parent = registry.user_info(parent_id);
        if parent.is_none() && registry.user(parent_id).is_some() {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM, "UserManagerService",
                &format!("getUserInfo: unknown user #{parent_id}"));
        }
        parent
    }

    fn require_badge_query(&self, caller: UserCaller, user_id: i32, operation: &str)
        -> Result<(), UserServiceError> {
        let calling_user = caller.user_id()?;
        if calling_user == user_id { return Ok(()); }
        if read_unpoisoned(&self.registry).is_same_profile_group(calling_user, user_id) { return Ok(()); }
        if caller.is_system_or_root() || self.permissions.has_permission(caller, PERMISSION_MANAGE_USERS)
            .map_err(|error| dependency("Permission MANAGE_USERS", error))? { return Ok(()); }
        if self.permissions.has_permission(caller, PERMISSION_INTERACT_ACROSS_USERS)
            .map_err(|error| dependency("Permission INTERACT_ACROSS_USERS", error))? { return Ok(()); }
        Err(UserServiceError::Security(format!(
            "You need INTERACT_ACROSS_USERS or MANAGE_USERS permission to: check {operation}")))
    }

    /// Original getUserTypeDetailsNoChecks after the badge query's permission
    /// gate. No Binder identity clear, user-name completion or client snapshot.
    pub fn has_badge(&self, caller: UserCaller, user_id: i32) -> Result<bool, UserServiceError> {
        self.require_badge_query(caller, user_id, "hasBadge")?;
        let registry = read_unpoisoned(&self.registry);
        let user = match registry.user_info(user_id) {
            Some(user) => user,
            None => {
                if registry.user(user_id).is_some() {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                        "UserManagerService", &format!("getUserInfo: unknown user #{user_id}"));
                }
                return Ok(false);
            },
        };
        Ok(registry.config().user_types.get(&user.user_type).map_or(false, |details| details.has_badge()))
    }

    /// Original getUserBadgeLabelResId, preserving the same profileBadge/type
    /// resource lookup and original non-badged-user error/ID_NULL result.
    pub fn user_badge_label_resource_id(&self, caller: UserCaller, user_id: i32)
        -> Result<i32, UserServiceError> {
        self.require_badge_query(caller, user_id, "getUserBadgeLabelResId")?;
        let registry = read_unpoisoned(&self.registry);
        let user = registry.user_info(user_id);
        if user.is_none() && registry.user(user_id).is_some() {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "UserManagerService", &format!("getUserInfo: unknown user #{user_id}"));
        }
        let value = user.and_then(|user| registry.config().user_types.get(&user.user_type)
            .filter(|details| details.has_badge())
            .map(|details| details.badge_resources.badge_label_res_id(user.profile_badge)));
        match value {
            Some(value) => Ok(value),
            None => {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                    "UserManagerService", &format!("Requested badge label for non-badged user {user_id}"));
                Ok(0)
            },
        }
    }

    /// UserManagerService.getProfileType: same profile group needs no permission; no identity
    /// clearing or user-name Resources lookup. Null and empty remain distinct.
    pub fn profile_type(&self, caller: UserCaller, user_id: i32)
        -> Result<Option<String>, UserServiceError> {
        let same_group = read_unpoisoned(&self.registry)
            .is_same_profile_group(caller.user_id()?, user_id);
        if !same_group && !caller.is_system_or_root()
            && !self.permissions.has_permission(caller, PERMISSION_MANAGE_USERS)
                .map_err(|error| dependency("Permission MANAGE_USERS", error))?
            && !self.permissions.has_permission(caller, PERMISSION_QUERY_USERS)
                .map_err(|error| dependency("Permission QUERY_USERS", error))?
            && !self.permissions.has_permission(caller, PERMISSION_INTERACT_ACROSS_USERS)
                .map_err(|error| dependency("Permission INTERACT_ACROSS_USERS", error))? {
            return Err(UserServiceError::Security("You need INTERACT_ACROSS_USERS, MANAGE_USERS, or QUERY_USERS permission to: check getProfileType".to_owned()));
        }
        let registry = read_unpoisoned(&self.registry);
        match registry.user_info(user_id) {
            Some(user) => Ok(Some(if user.is_profile() { user.user_type.clone() } else { String::new() })),
            None => {
                if registry.user(user_id).is_some() {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "UserManagerService",
                        &format!("getUserInfo: unknown user #{user_id}"));
                }
                Ok(None)
            }
        }
    }

    /// UserManagerService.getUserPropertiesCopy's selected original property fields. Access
    /// permission precedes getUserDataLU; copy permissions are then queried in original order.
    /// A stripped contacts field remains absent and throws only at its public getter.
    pub fn user_properties_copy(
        &self, caller: UserCaller, user_id: i32,
    ) -> Result<(bool, Option<bool>, bool), UserServiceError> {
        let same_group = read_unpoisoned(&self.registry)
            .is_same_profile_group(caller.user_id()?, user_id);
        if !same_group
            && !caller.is_system_or_root()
            && !self.permissions.has_permission(caller, PERMISSION_MANAGE_USERS)
                .map_err(|error| dependency("Permission MANAGE_USERS", error))?
            && !self.permissions.has_permission(caller, PERMISSION_QUERY_USERS)
                .map_err(|error| dependency("Permission QUERY_USERS", error))?
            && !self.permissions.has_permission(caller, PERMISSION_INTERACT_ACROSS_USERS)
                .map_err(|error| dependency("Permission INTERACT_ACROSS_USERS", error))?
        {
            return Err(properties_security(
                "You need INTERACT_ACROSS_USERS, MANAGE_USERS, or QUERY_USERS permission to: check getUserProperties".to_owned(),
            ));
        }
        // Existence/partial filtering precedes the copy constructor's permission queries.
        // This is the same canonical User record, not a second properties authority.
        let user = {
            let registry = read_unpoisoned(&self.registry);
            registry.user_info(user_id).cloned().ok_or_else(|| {
                properties_illegal_argument(format!(
                    "Cannot access properties for user {user_id}"))
            })?
        };
        let has_manage = self.permissions.has_permission(caller, PERMISSION_MANAGE_USERS)
            .map_err(|error| dependency("Permission MANAGE_USERS", error))?;
        // Original copy also queries QUERY_USERS, even though these selected fields do not use it.
        let _has_query = self.permissions.has_permission(caller, PERMISSION_QUERY_USERS)
            .map_err(|error| dependency("Permission QUERY_USERS", error))?;
        let registry = read_unpoisoned(&self.registry);
        let contacts = if has_manage {
            Some(user_property_boolean(&registry, &user, "useParentsContacts")?)
        } else { None };
        let media = media_shared_with_parent(&registry, &user)?;
        let credential = user_property_boolean(&registry, &user, "credentialShareableWithParent")?;
        Ok((media, contacts, credential))
    }

    /// Original UserManagerService.getUserStartRealtime: no permission or Context
    /// argument is added; Binder calling UID selects the user before mUsersLock.
    pub fn user_start_realtime(&self, caller: UserCaller) -> Result<i64, UserServiceError> {
        let user = caller.user_id()?;
        Ok(read_unpoisoned(&self.registry).user_start_realtime(user))
    }
    /// Original getUserUnlockRealtime uses the same live UserData and lock as its
    /// lifecycle writer. A missing/hidden user returns the original zero, not a cache default.
    pub fn user_unlock_realtime(&self, caller: UserCaller) -> Result<i64, UserServiceError> {
        let user = caller.user_id()?;
        Ok(read_unpoisoned(&self.registry).user_unlock_realtime(user))
    }

    /// Original LocalService.hasUserRestriction. No public user-existence,
    /// cross-user permission or unknown-key logging is added to this path.
    pub fn has_user_restriction_local(&self, key: &str, user_id: i32) -> bool {
        if !is_valid_restriction(key) { return false; }
        read_unpoisoned(&self.registry).effective_restrictions_for_local_service(user_id).contains(key)
    }

    /// `UserManagerService.hasUserRestriction`: the original Binder query tests the cached
    /// mUserIds before permissions, then uses the same User-owned effective restriction state as
    /// its LocalService. Storage's mount handler calls this via its Context-cached UserManager.
    pub fn has_user_restriction_for_user(
        &self, caller: UserCaller, restriction_key: &str, user_id: i32,
    ) -> Result<bool, UserServiceError> {
        if !read_unpoisoned(&self.registry).user_ids().contains(&user_id) {
            return Ok(false);
        }
        let calling_user_id = caller.user_id()?;
        let same_group = read_unpoisoned(&self.registry)
            .is_same_profile_group(calling_user_id, user_id);
        if calling_user_id != user_id
            && !same_group
            && !caller.is_system_or_root()
            && !self.permissions.has_permission(caller, PERMISSION_MANAGE_USERS)
                .map_err(|error| dependency("Permission MANAGE_USERS", error))?
            && !self.permissions.has_permission(caller, PERMISSION_INTERACT_ACROSS_USERS)
                .map_err(|error| dependency("Permission INTERACT_ACROSS_USERS", error))?
        {
            return Err(UserServiceError::Security(
                "You need INTERACT_ACROSS_USERS or MANAGE_USERS permission to: check hasUserRestriction".to_owned(),
            ));
        }
        if !is_valid_restriction(restriction_key) {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "UserRestrictionsUtils",
                &format!("Unknown restriction queried by uid {}: {restriction_key}", caller.uid));
            return Ok(false);
        }
        Ok(read_unpoisoned(&self.registry)
            .effective_restrictions(user_id)
            .contains(restriction_key))
    }

    /// Original UMS mode query under its user lock. Missing user 0 is not a default-property
    /// lookup: Binder preserves the original null-dereference category for that invalid state.
    pub fn headless_system_user_mode(&self) -> Option<bool> {
        read_unpoisoned(&self.registry).user(USER_SYSTEM).map(|user| !user.is_full())
    }

    /// Original LifeCycle.onUserUnlocking: no Package lock, Handler hop, XML write, or
    /// lifecycle transition. Read the clock only after the live UserData lookup succeeds.
    pub fn on_user_unlocking(&self, user_id: i32) {
        let mut registry = write_unpoisoned(&self.registry);
        if registry.user_info(user_id).is_some() {
            registry.set_user_unlock_realtime(user_id,
                native_framework::native_handler_runtime::elapsed_realtime_millis() as i64);
        }
    }

    /// UserManagerService.LifeCycle.onUserStarting's first system-user callback. The full-user
    /// fact belongs to SSM's TargetUser snapshot, while UserData is looked up under mUsersLock.
    /// This callback does not start/unlock the user or advance UserController's state.
    pub fn on_system_user_starting(&self, target_is_full: bool) -> Result<(), UserServiceError> {
        self.with_user_write(|registry| {
            if registry.user_info(USER_SYSTEM).is_none() {
                return Ok(());
            }
            registry.set_user_start_realtime(
                USER_SYSTEM, native_framework::native_handler_runtime::elapsed_realtime_millis() as i64);
            if target_is_full {
                let now = self.environment.current_wall_time_millis()
                    .map_err(|error| dependency("User foreground wall clock", error))?;
                let write = registry.set_last_entered_foreground_time(USER_SYSTEM, now)
                    .map_err(registry_error)?;
                // AOSP schedules while holding mUsersLock and ignores sendMessageDelayed's
                // false return. The later writer takes Package then User locks on MainHandler.
                match self.main_handler_handle()?.schedule_write(write) {
                    Ok(()) | Err(UserMainHandlerError::QueueClosed) => (),
                    Err(error) => return Err(main_handler_error(error)),
                }
            }
            Ok(())
        })
    }

    /// UserManagerInternal.addUserVisibilityListener retains the exact listener object. The
    /// original CopyOnWriteArrayList permits duplicates and does not replay current visibility.
    pub fn add_user_visibility_listener(&self, listener: Arc<dyn UserVisibilityListener>) {
        lock_unpoisoned(&self.visibility_listeners).push(listener);
    }

    /// API-34 UserManagerInternal.isUserVisible, from the original mediator's live state.
    pub fn is_user_visible(&self, user_id: i32) -> bool {
        lock_unpoisoned(&self.visibility_mediator).is_user_visible(user_id)
    }

    /// LocalService.getUserAssignedToDisplay reads the same mediator and its original fallback.
    pub fn get_user_assigned_to_display(&self, display_id: i32) -> i32 {
        lock_unpoisoned(&self.visibility_mediator).get_user_assigned_to_display(display_id)
    }

    /// Original assignUserToDisplayOnStart writer. AMS calls this after obtaining UserInfo and
    /// before inserting the started-user state; listener dispatch occurs outside mediator.mLock.
    pub fn assign_user_to_display_on_start(&self, user_id: i32, profile_group_id: i32,
        start_mode: i32, display_id: i32) -> Result<i32, UserServiceError> {
        let (result, before, after) = {
            let mut mediator = lock_unpoisoned(&self.visibility_mediator);
            let before = mediator.visible_users();
            let result = mediator.assign_on_start(user_id, profile_group_id, start_mode, display_id)
                .map_err(UserServiceError::InvalidArgument)?;
            let after = mediator.visible_users();
            (result, before, after)
        };
        self.dispatch_visibility_difference(&before, &after)?;
        Ok(result)
    }

    /// Original unassignUserFromDisplayOnStop writer, called after AMS records STOPPING.
    pub fn unassign_user_from_display_on_stop(&self, user_id: i32)
        -> Result<(), UserServiceError> {
        let (before, after) = {
            let mut mediator = lock_unpoisoned(&self.visibility_mediator);
            let before = mediator.visible_users();
            mediator.unassign_on_stop(user_id);
            (before, mediator.visible_users())
        };
        self.dispatch_visibility_difference(&before, &after)
    }

    fn dispatch_visibility_difference(&self, before: &[i32], after: &[i32])
        -> Result<(), UserServiceError> {
        for user_id in before.iter().copied().filter(|id| !after.contains(id)) {
            self.dispatch_user_visibility_changed(user_id, false)?;
        }
        for user_id in after.iter().copied().filter(|id| !before.contains(id)) {
            self.dispatch_user_visibility_changed(user_id, true)?;
        }
        Ok(())
    }

    fn dispatch_user_visibility_changed(&self, user_id: i32, visible: bool)
        -> Result<(), UserServiceError> {
        #[cfg(target_os = "android")]
        {
            use native_framework::native_event_log_client::{write_event_array, EventItem};
            let _ = write_event_array(30091, Some(&[EventItem::Int32(user_id),
                EventItem::Int32(i32::from(visible))]));
        }
        let handler = self.main_handler_handle()?;
        let mut index = 0;
        loop {
            let listener = lock_unpoisoned(&self.visibility_listeners).get(index).cloned();
            let Some(listener) = listener else { break; };
            let _ = handler.post_user_visibility_changed(listener, user_id, visible);
            index += 1;
        }
        Ok(())
    }

    /// Removes only the first matching listener object, leaving already-posted callbacks alive.
    pub fn remove_user_visibility_listener(&self, listener: &Arc<dyn UserVisibilityListener>) {
        let mut listeners = lock_unpoisoned(&self.visibility_listeners);
        // Java CopyOnWriteArrayList.remove uses object identity here. Compare only the data
        // address: separate dyn-trait vtables can describe the same retained listener object.
        if let Some(index) = listeners.iter().position(|entry| {
            std::ptr::eq(
                Arc::as_ptr(entry).cast::<()>(),
                Arc::as_ptr(listener).cast::<()>(),
            )
        }) {
            listeners.remove(index);
        }
    }

    /// UserManagerInternal.onSystemUserVisibilityChanged through the one UserVisibilityMediator.
    /// EventLog is written even without listeners; every listener gets its own posted Runnable on
    /// the User main Handler. Handler.post's false-on-quit result is intentionally ignored.
    pub fn on_system_user_visibility_changed(&self, visible: bool)
        -> Result<(), UserServiceError> {
        self.dispatch_user_visibility_changed(USER_SYSTEM, visible)
    }

    /// Original isDemoUser: cross-user MANAGE_USERS enforcement then getUserInfoLU.
    pub fn is_demo_user(&self, caller: UserCaller, user_id: i32)
        -> Result<bool, UserServiceError> {
        if caller.user_id()? != user_id && !caller.is_system_or_root()
            && !self.permissions.has_permission(caller, PERMISSION_MANAGE_USERS)
                .map_err(|error| dependency("Permission MANAGE_USERS", error))? {
            return Err(UserServiceError::Security(format!(
                "You need MANAGE_USERS permission to query if u={user_id} is a demo user")));
        }
        let registry = read_unpoisoned(&self.registry);
        match registry.user_info(user_id) {
            Some(user) => Ok(user.is_demo()),
            None => {
                if registry.user(user_id).is_some() {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                        "UserManagerService", &format!("getUserInfo: unknown user #{user_id}"));
                }
                Ok(false)
            }
        }
    }

    /// Explicit-user UserManager.isRestrictedProfile, without profile-type cache or name lookup.
    pub fn is_restricted(&self, caller: UserCaller, user_id: i32)
        -> Result<bool, UserServiceError> {
        if user_id != caller.user_id()? {
            self.enforce_create_users(caller, &format!("query isRestricted for user {user_id}"))?;
        }
        let registry = read_unpoisoned(&self.registry);
        match registry.user_info(user_id) {
            Some(user) => Ok(user.is_restricted()),
            None => {
                if registry.user(user_id).is_some() {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "UserManagerService",
                        &format!("getUserInfo: unknown user #{user_id}"));
                }
                Ok(false)
            }
        }
    }

    /// Public UserManager.getUsers() overload. Permission precedes the users lock; original
    /// name completion happens under that lock, and dying users are deliberately retained.
    pub fn users(&self, caller: UserCaller)
        -> Result<Vec<crate::native_user_state::UserRecord>, UserServiceError> {
        self.enforce_create_users(caller, "query users")?;
        let registry = read_unpoisoned(&self.registry);
        registry.get_users(true, false, true).into_iter()
            .map(|user| self.names.user_with_name(&user))
            .collect()
    }

    /// Original UserManager.getAliveUsers -> getUsers(true, true, true), returning the full
    /// named records from one users-lock snapshot. Permission and userWithName evaluation
    /// retain the same positions as the existing getUsers/ID-only consumers.
    pub fn alive_users(&self, caller: UserCaller)
        -> Result<Vec<crate::native_user_state::UserRecord>, UserServiceError> {
        self.enforce_create_users(caller, "query users")?;
        let registry = read_unpoisoned(&self.registry);
        registry.get_users(true, true, true).into_iter()
            .map(|user| self.names.user_with_name(&user))
            .collect()
    }

    /// Public getProfiles: authorize before clearing identity, filter under the original users
    /// lock, and redact PII for same-user callers without create/manage permission.
    pub fn profiles(&self, caller: UserCaller, user_id: i32, enabled_only: bool)
        -> Result<Vec<crate::native_user_state::UserRecord>, UserServiceError> {
        let has_create = caller.is_system_or_root()
            || self.permissions.has_permission(caller, PERMISSION_MANAGE_USERS)
                .map_err(|error| dependency("Permission MANAGE_USERS", error))?
            || self.permissions.has_permission(caller, PERMISSION_CREATE_USERS)
                .map_err(|error| dependency("Permission CREATE_USERS", error))?;
        let full_info = if user_id != caller.user_id()? {
            if !has_create && !self.permissions.has_permission(caller, PERMISSION_QUERY_USERS)
                .map_err(|error| dependency("Permission QUERY_USERS", error))? {
                return Err(UserServiceError::Security(format!(
                    "You either need MANAGE_USERS, CREATE_USERS, or QUERY_USERS permission to: getting profiles related to user {user_id}")));
            }
            true
        } else { has_create };
        let _identity = BinderCallingIdentity::clear();
        let registry = read_unpoisoned(&self.registry);
        if registry.user_info(user_id).is_none() && registry.user(user_id).is_some() {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "UserManagerService",
                &format!("getUserInfo: unknown user #{user_id}"));
        }
        registry.profile_ids(user_id, enabled_only).into_iter().map(|id| {
            let user = registry.user(id).expect("profile IDs are read under the same users lock");
            if full_info {
                self.names.user_with_name(user)
            } else {
                let mut user = user.clone();
                user.name = None;
                user.icon_path = None;
                Ok(user)
            }
        }).collect()
    }

    /// Public UserManager.getProfileIds: authorize only cross-user access, then read only IDs
    /// under the original users lock. Unlike getProfiles, no PII/name completion is performed.
    pub fn profile_ids_for_caller(&self, caller: UserCaller, user_id: i32, enabled_only: bool)
        -> Result<Vec<i32>, UserServiceError> {
        if user_id != caller.user_id()?
            && !caller.is_system_or_root()
            && !self.permissions.has_permission(caller, PERMISSION_MANAGE_USERS)
                .map_err(|error| dependency("Permission MANAGE_USERS", error))?
            && !self.permissions.has_permission(caller, PERMISSION_CREATE_USERS)
                .map_err(|error| dependency("Permission CREATE_USERS", error))?
            && !self.permissions.has_permission(caller, PERMISSION_QUERY_USERS)
                .map_err(|error| dependency("Permission QUERY_USERS", error))? {
            return Err(UserServiceError::Security(format!(
                "You either need MANAGE_USERS, CREATE_USERS, or QUERY_USERS permission to: getting profiles related to user {user_id}")));
        }
        let _identity = BinderCallingIdentity::clear();
        Ok(read_unpoisoned(&self.registry).profile_ids(user_id, enabled_only))
    }

    pub fn user_snapshot(
        &self,
        caller: UserCaller,
    ) -> Result<Vec<crate::native_user_state::UserRecord>, UserServiceError> {
        self.enforce_query_users(caller, "query users")?;
        Ok(read_unpoisoned(&self.registry).get_users(
            /* exclude_partial= */ false, /* exclude_dying= */ false,
            /* exclude_pre_created= */ false,
        ))
    }

    /// UserManager.getUserHandles(excludeDying): the public create-users permission check precedes the
    /// clean-identity registry read, and the returned set excludes partial and pre-created users.
    pub fn user_handles(
        &self,
        caller: UserCaller,
        exclude_dying: bool,
    ) -> Result<Vec<i32>, UserServiceError> {
        self.enforce_create_users(caller, "query users")?;
        let _identity = BinderCallingIdentity::clear();
        self.snapshot_authority()
            .queried_user_ids(exclude_dying, true)
            .map_err(|error| dependency("User registry", error))?
            .into_iter()
            .map(|id| {
                i32::try_from(id).map_err(|_| {
                    UserServiceError::State(format!(
                        "User registry contains ID outside Android's signed range: {id}"
                    ))
                })
            })
            .collect()
    }

    /// `systemReady`: AppOps must already be an injected real authority; User first posts the
    /// system-user restriction projection, registers its two receivers on that same Handler,
    /// and only then marks ephemeral users for later AM-ready cleanup.
    pub fn system_ready(
        self: &Arc<Self>,
        receivers: &dyn UserSystemReadyReceiverSource,
        background_handler: &Handler,
    ) -> Result<(), UserServiceError> {
        let _lifecycle_transition = lock_unpoisoned(&self.lifecycle_transition_lock);
        self.require_phase(UserServicePhase::Published, "run User systemReady")?;
        let _identity = BinderCallingIdentity::clear();
        // Original User systemReady acquires the AppOps interface; it does not invoke
        // an AppOps readiness handshake. The existing retained owner is checked here.
        self.app_ops_owner()?;
        self.app_ops_acquired.store(true, Ordering::Release);
        let handler = self.main_handler_handle()?;
        let restrictions = lock_unpoisoned(&self.restrictions_lock);
        let transition = {
            self.with_user_write(|registry| Ok(registry.reapply_user_restrictions(USER_SYSTEM)))?
        };
        handler
            .enqueue_restriction_transition(self.prepare_restriction_transition(transition))
            .map_err(main_handler_error)?;
        drop(restrictions);
        let registrations = receivers
            .register(
                Arc::new(UserSystemReadyCallbacks {
                    owner: Arc::downgrade(self),
                    background: HandlerExecutor::new(background_handler),
                }),
                &handler.handler(),
            )
            .map_err(|error| dependency("User systemReady receivers", error))?;
        *lock_unpoisoned(&self.system_ready_receivers) = Some(registrations);
        self.with_user_write(|registry| {
            registry.mark_ephemeral_users_for_removal();
            Ok(())
        })?;
        self.advance_phase(UserServicePhase::Published, UserServicePhase::SystemReady)
    }

    fn disable_quiet_mode_after_unlock_without_target(
        &self,
        user_id: i32,
    ) -> Result<(), UserServiceError> {
        let registry = read_unpoisoned(&self.registry);
        let profile = registry
            .user_info(user_id)
            .filter(|profile| profile.is_managed_profile())
            .ok_or_else(|| {
                UserServiceError::InvalidArgument(format!("User {user_id} is not a profile"))
            })?;
        if profile.flags & FLAG_QUIET_MODE == 0 {
            return Ok(());
        }
        Err(UserServiceError::NotReady("User quiet-mode mutation is outside the current startup path; original Package/AppOps/AMS/DevicePolicy effects are not attached".to_owned()))
    }

    fn on_configuration_changed(&self) -> Result<(), UserServiceError> {
        self.names.configuration_changed().map_err(|error| dependency("User name Resources", error))
    }

    /// LifeCycle phase550 first marks under mUsersLock, then removes each selected user outside
    /// that lock. Empty cleanup does not acquire Package/Storage/LockSettings or clear identity.
    fn cleanup_partial_users(&self) -> Result<(), UserServiceError> {
        let partial = self.with_user_write(|registry| Ok(registry.begin_cleanup_partial_users()))?;
        for cleanup in partial {
            let name = read_unpoisoned(&self.registry).user(cleanup.user_id)
                .and_then(|user| user.name.clone()).unwrap_or_else(|| "null".to_owned());
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "UserManagerService",
                &format!("Removing partially created user {} (name={name})", cleanup.user_id));
            self.complete_boot_cleanup(cleanup)?;
        }
        Ok(())
    }

    fn cleanup_pre_created_users(&self) -> Result<(), UserServiceError> {
        let pre_created = self.with_user_write(|registry| Ok(registry.begin_cleanup_pre_created_users()))?;
        for cleanup in pre_created {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "UserManagerService",
                &format!("Removing pre-created user {}", cleanup.user_id));
            self.complete_boot_cleanup(cleanup)?;
        }
        Ok(())
    }

    /// UserManagerService's volume reconciliation, supplied with Storage's concrete mounted
    /// volume identity.  The snapshot excludes partial/dying users but includes pre-created users.
    pub fn reconcile_storage_users(
        &self,
        volume_uuid: Option<&str>,
    ) -> Result<(), UserServiceError> {
        let _identity = BinderCallingIdentity::clear();
        let users = read_unpoisoned(&self.registry).reconcile_storage_users();
        let report = self
            .data_preparer()?
            .reconcile_users(volume_uuid, &users)
            .map_err(|error| dependency("Storage/installd reconciliation", error))?;
        self.record_storage_report("reconcile users", report);
        Ok(())
    }

    /// Package's first-boot / OTA consumer asks User for the exact per-user system-package
    /// mutation plan.  Package must take its authoritative snapshot and apply the returned
    /// changes in one existing Package mutation while that snapshot is still valid; User never
    /// caches or writes Package state.  `None` retains the AOSP "nothing to do" result.
    pub fn plan_whitelisted_system_package_changes(
        &self,
        caller: UserCaller,
        is_first_boot: bool,
        is_upgrade: bool,
        pre_existing_packages: Option<&BTreeSet<String>>,
        package_states: &BTreeMap<(i32, String), ExistingSystemPackageState>,
    ) -> Result<Option<Vec<SystemPackageInstallChange>>, UserServiceError> {
        self.enforce_system_or_root(caller, "plan system package installation by user type")?;
        let _identity = BinderCallingIdentity::clear();
        // `mUserIds` excludes partial and pre-created users.  A snapshot avoids holding the
        // User lock while Package validates its own per-user package states.
        let users = read_unpoisoned(&self.registry)
            .get_users(
                /* exclude_partial= */ true, /* exclude_dying= */ false,
                /* exclude_pre_created= */ true,
            )
            .into_iter()
            .map(|user| SystemPackageUser {
                user_id: user.id,
                user_type: user.user_type,
            })
            .collect::<Vec<_>>();
        self.system_package_installer
            .plan_install_whitelisted_system_packages(
                self.package_whitelist_mode,
                is_first_boot,
                is_upgrade,
                pre_existing_packages,
                &users,
                package_states,
                || self.effects.package.system_packages(),
            )
            .map_err(|error| {
                UserServiceError::NotReady(format!(
                    "Package first-boot/OTA snapshot contract failed: {error}"
                ))
            })
    }

    /// Creates a user through the exact create/preflight/storage/Package sequence.  The caller is
    /// checked before identity is cleared; all effects then run under system identity and outside
    /// the Package-before-User critical section.
    pub fn create_user(
        self: &Arc<Self>,
        caller: UserCaller,
        request: UserCreateRequest,
    ) -> Result<crate::native_user_state::UserRecord, UserServiceError> {
        let (permission_flags, pre_create_eligible, default_flags) = {
            let registry = read_unpoisoned(&self.registry);
            let default_flags = registry.user_type_default_flags(&request.user_type);
            (
                if request.pre_create {
                    request.flags | default_flags.unwrap_or(0)
                } else {
                    request.flags
                },
                registry.user_type_eligible_for_pre_creation(&request.user_type),
                default_flags,
            )
        };
        self.enforce_create_users_for_flags(caller, permission_flags, "create user")?;
        if request.pre_create {
            // The Java pre-create API has no name, parent, disallowed-package, or caller-flags
            // parameters.  The coarse Native parcel must not turn its unchecked allocator into
            // a more privileged creation API.
            let valid_pre_create_shape = request.name.is_none()
                && request.parent_id == USER_NULL
                && request.disallowed_packages.is_empty()
                && (request.flags == 0 || Some(request.flags) == default_flags);
            if !pre_create_eligible || !valid_pre_create_shape {
                return Err(UserServiceError::InvalidArgument(format!(
                    "cannot pre-create user of type {} with caller-supplied creation attributes",
                    request.user_type
                )));
            }
        }
        let _identity = BinderCallingIdentity::clear();
        let caller_user_id = caller.user_id()?;
        let now_wall_millis = self
            .environment
            .current_wall_time_millis()
            .map_err(|error| dependency("time", error))?;
        let build_fingerprint = self
            .environment
            .package_build_fingerprint()
            .map_err(|error| dependency("Package fingerprint", error))?;
        let installable_packages = self
            .system_package_installer
            .installable_packages_for_user_type(&request.user_type, self.package_whitelist_mode,
                || self.effects.package.system_packages())
            .map_err(|error| dependency("Package system-package enumeration", error))?;
        let registry_request = CreateRequest {
            name: request.name,
            user_type: request.user_type,
            flags: request.flags,
            parent_id: request.parent_id,
            pre_create: request.pre_create,
            // AOSP pre-creation takes the unchecked path; ordinary Binder creation does not.
            override_restriction: request.pre_create,
            caller_user_id,
            user_type_installable_packages: installable_packages,
            disallowed_packages: request.disallowed_packages,
            now_wall_millis,
            build_fingerprint,
        };

        // Pre-created-user conversion is intentionally before the low-storage query.  The
        // registry revalidates limits after that query before allocating a fresh ID.
        let preflight = self.with_package_user_write(|registry| {
            registry
                .preflight_create(registry_request)
                .map_err(registry_error)
        })?;
        match preflight {
            CreatePreflight::Converted(transition) => {
                self.record_registry_diagnostics(
                    "convert pre-created user",
                    transition.diagnostics.clone(),
                );
                self.execute_post_create_effects(&transition.immediate_post_create_effects)?;
                Ok(transition.user)
            }
            CreatePreflight::Pending(prepared) => {
                // Preflight is read-only unless it converts a pre-created user.  A fresh-user
                // path must resolve every late owner used by its ordered create/post-create
                // effects before the partial record is allocated.
                self.require_user_data_owners()?;
                self.lock_settings_owner()?;
                self.settings_owner()?;
                // API 34's createUserInternalUncheckedNoTracing() does not touch AppOps.
                // Restriction propagation (and its AppOps projection) remains owned by
                // onBeforeStartUser; requiring it here would make otherwise valid creation
                // depend on an unrelated late-owner attachment.
                let low_storage = self
                    .device_storage_monitor_owner()?
                    .is_memory_low()
                    .map_err(|error| dependency("DeviceStorageMonitor", error))?;
                let created = self.with_package_user_write(|registry| {
                    registry
                        .begin_create_after_storage_check(prepared, low_storage)
                        .map_err(registry_error)
                })?;
                self.record_registry_diagnostics(
                    "begin user creation",
                    created.diagnostics.clone(),
                );
                self.execute_create_effects(&created.effects)?;
                let completed = self.with_package_user_write(|registry| {
                    registry
                        .complete_create(created.user.id)
                        .map_err(registry_error)
                })?;
                self.record_registry_diagnostics(
                    "complete user creation",
                    completed.diagnostics.clone(),
                );
                // complete_create updated UserPackage before default restrictions/settings.
                self.execute_post_create_effects(&completed.immediate_post_create_effects)?;
                Ok(completed.user)
            }
        }
    }

    /// Coarse public removal path.  The profile-first wrapper preserves the AOSP interleaving:
    /// each profile's partial marker is committed before its AppOps/broadcast/AMS stop effects,
    /// and a failed profile marks the full parent ephemeral before its own removal is attempted.
    pub fn remove_user(
        self: &Arc<Self>,
        caller: UserCaller,
        mut request: UserRemovalRequest,
    ) -> Result<i32, UserServiceError> {
        self.enforce_create_users(caller, "remove user")?;
        let _identity = BinderCallingIdentity::clear();
        let calling_user_id = caller.user_id()?;
        let (current_user_id, target_user_id) = self
            .effects
            .activity_manager
            .current_and_target_user_ids()
            .map_err(|error| dependency("ActivityManager current/target users", error))?;
        // The parcel fields are retained only for the current development ABI.  They are never
        // authority: every operation replaces them with the one atomic AMS-owned projection.
        request.current_user_id = current_user_id;
        request.target_user_id = target_user_id;
        if request.remove_when_possible {
            return self.remove_user_when_possible(calling_user_id, request);
        }

        let removal_order = read_unpoisoned(&self.registry).removal_order(request.user_id);
        if removal_order.is_empty() {
            return self.start_single_removal(request.user_id, calling_user_id, &request);
        }
        let parent_id = *removal_order.last().expect("non-empty removal order");
        for profile_id in removal_order.iter().copied().filter(|id| *id != parent_id) {
            match self.start_single_removal(profile_id, calling_user_id, &request) {
                Ok(REMOVE_RESULT_REMOVED) => {}
                Ok(_) => {
                    // This is intentionally the full parent (not the failed profile), matching
                    // removeUserWithProfilesUnchecked's current API-34 implementation.
                    self.mark_parent_ephemeral_after_profile_remove_failure(parent_id)?;
                }
                Err(error) => {
                    // An unavailable real owner is not Java's ordinary false return. Persist the
                    // same recovery marker, then fail closed instead of continuing into parent
                    // deletion with a dependency transition of unknown state.
                    self.mark_parent_ephemeral_after_profile_remove_failure(parent_id)?;
                    return Err(error);
                }
            }
        }
        self.start_single_removal(parent_id, calling_user_id, &request)
    }

    /// D03 invokes this only from the accepted `stopUser` callback.  Pre-created users go through
    /// ATMS and synchronous cleanup; ordinary users first notify listeners and await the ordered
    /// USER_REMOVED broadcast completion.
    pub fn finish_remove_after_user_stopped(
        self: &Arc<Self>,
        user_id: i32,
    ) -> Result<(), UserServiceError> {
        self.require_removal_owners(user_id)?;
        let _identity = BinderCallingIdentity::clear();
        let transition = self.with_user_write(|registry| Ok(registry.finish_remove(user_id)))?;
        self.execute_finish_remove_effects(transition)
    }

    /// Called by D03 before a user starts.  Storage/Package work stays synchronous on D03's
    /// existing lifecycle path; only restriction callbacks are posted to User's main Handler.
    pub fn on_before_start_user(&self, user_id: i32) -> Result<(), UserServiceError> {
        // Match the framework's initial getUserInfo() no-op before resolving any late owner.  A
        // stale D03 lifecycle callback must not turn an absent User record into a D05/AppOps
        // readiness error.
        if read_unpoisoned(&self.registry).user(user_id).is_none() {
            return Ok(());
        }
        self.require_user_data_owners()?;
        // Registry::before_start_user emits ApplyRestrictions exactly for existing non-system
        // users.  Check its named owner before the transition mutates User's applied-policy
        // projection, so a missing attachment fails closed without a half-delivered reapply.
        if user_id != USER_SYSTEM {
            self.app_ops_owner()?;
        }
        let _identity = BinderCallingIdentity::clear();
        let fingerprint = self
            .environment
            .package_build_fingerprint()
            .map_err(|error| dependency("Package fingerprint", error))?;
        let transition =
            self.with_user_write(|registry| Ok(registry.before_start_user(user_id, &fingerprint)))?;
        let Some(transition) = transition else {
            return Ok(());
        };
        self.execute_storage_lifecycle_effects(transition.effects)
    }

    /// Called by D03 on its original foreground lifecycle worker; User creates no executor or
    /// worker for CE preparation.
    pub fn on_before_unlock_user(&self, user_id: i32) -> Result<(), UserServiceError> {
        // As in API 34, the missing-user check happens before resolving D05-owned storage.
        if read_unpoisoned(&self.registry).user(user_id).is_none() {
            return Ok(());
        }
        self.require_user_data_owners()?;
        let _identity = BinderCallingIdentity::clear();
        let fingerprint = self
            .environment
            .package_build_fingerprint()
            .map_err(|error| dependency("Package fingerprint", error))?;
        // API 34's onBeforeUnlockUser only prepares CE storage and reconciles package data.
        // It deliberately has no AppOps/restriction effect.
        let transition = read_unpoisoned(&self.registry).before_unlock_user(user_id, &fingerprint);
        let Some(transition) = transition else {
            return Ok(());
        };
        self.execute_storage_lifecycle_effects(transition.effects)
    }

    /// Binder-only D03 handoff. The coarse public surface is intentionally limited to the two
    /// lifecycle points that must cross the owner boundary; ordinary host calls use the local
    /// methods above and retain their original scheduler placement.
    pub fn on_before_start_user_for_binder(
        &self,
        caller: UserCaller,
        user_id: i32,
    ) -> Result<(), UserServiceError> {
        self.enforce_system_or_root(caller, "dispatch User before-start lifecycle")?;
        let _identity = BinderCallingIdentity::clear();
        self.on_before_start_user(user_id)
    }

    /// Binder-only D03 handoff for CE preparation. Authorization is checked before clearing
    /// identity, exactly as the framework service boundary requires.
    pub fn on_before_unlock_user_for_binder(
        &self,
        caller: UserCaller,
        user_id: i32,
    ) -> Result<(), UserServiceError> {
        self.enforce_system_or_root(caller, "dispatch User before-unlock lifecycle")?;
        let _identity = BinderCallingIdentity::clear();
        self.on_before_unlock_user(user_id)
    }

    /// D03's process state handoff is system-only.  No external owner can use this to fabricate a
    /// user running/unlocked state.
    ///
    /// D03 must invoke this synchronously on its existing UserController lifecycle path after
    /// every committed API-34 state transition (including stop/restart transitions), before any
    /// later consumer can resolve direct-boot components.  This is UserManagerService's own
    /// `mUserStates` mirror, not a replacement AMS state table or a queued callback.
    pub fn set_user_state_from_activity_manager(
        &self,
        caller: UserCaller,
        user_id: i32,
        state: i32,
    ) -> Result<(), UserServiceError> {
        self.enforce_system_or_root(caller, "set User running state")?;
        self.with_user_write(|registry| {
            registry.set_user_state(user_id, state);
            invalidate_user_unlocked_cache()?;
            Ok(())
        })
    }

    pub fn remove_user_state_from_activity_manager(
        &self,
        caller: UserCaller,
        user_id: i32,
    ) -> Result<(), UserServiceError> {
        // D03 calls this at the existing stopped-user terminal point, matching
        // UserManagerInternal.removeUserState rather than caching a stopped/locked result.
        self.enforce_system_or_root(caller, "remove User running state")?;
        self.with_user_write(|registry| {
            registry.remove_user_state(user_id);
            invalidate_user_unlocked_cache()?;
            Ok(())
        })
    }

    /// DevicePolicy's complete restriction replacement.  It preserves the main-Handler
    /// reapply-before-direct-reapply ordering and never asks AMS for running users under User's
    /// restrictions lock.
    pub fn replace_device_policy_user_restrictions(
        &self,
        caller: UserCaller,
        global: RestrictionSet,
        local: BTreeMap<i32, RestrictionSet>,
    ) -> Result<(), UserServiceError> {
        self.enforce_system_or_root(caller, "replace device-policy user restrictions")?;
        let _identity = BinderCallingIdentity::clear();
        let handler = self.main_handler_handle()?;
        let _restrictions = lock_unpoisoned(&self.restrictions_lock);
        let mut transition = {
            self.with_user_write(|registry| {
                Ok(registry.replace_device_policy_user_restrictions(global, local))
            })?
        };
        transition.direct_restriction_transitions = transition
            .direct_restriction_transitions
            .into_iter()
            .map(|transition| self.prepare_restriction_transition(transition))
            .collect();
        handler
            .enqueue_device_policy_restrictions_transition(transition)
            .map_err(main_handler_error)
    }

    pub fn set_base_restriction(
        &self,
        caller: UserCaller,
        user_id: i32,
        restriction: &str,
        value: bool,
    ) -> Result<(), UserServiceError> {
        self.enforce_system_or_root(caller, "set base user restriction")?;
        let _identity = BinderCallingIdentity::clear();
        let handler = self.main_handler_handle()?;
        let _restrictions = lock_unpoisoned(&self.restrictions_lock);
        let transition = {
            self.with_user_write(|registry| {
                registry
                    .set_base_restriction(user_id, restriction, value)
                    .map_err(registry_error)
            })?
        };
        handler
            .enqueue_restriction_transition(self.prepare_restriction_transition(transition))
            .map_err(main_handler_error)
    }

    pub fn default_guest_restrictions(
        &self,
        caller: UserCaller,
    ) -> Result<RestrictionSet, UserServiceError> {
        self.enforce_manage_users(caller, "get default guest restrictions")?;
        Ok(read_unpoisoned(&self.registry).default_guest_restrictions())
    }

    /// Preserves `setDefaultGuestRestrictions`: update each existing guest's effective policy in
    /// order on User's main Handler, then persist the shared default list under Package-before-
    /// User locking. No DevicePolicy or AppOps state is duplicated here.
    pub fn set_default_guest_restrictions(
        &self,
        caller: UserCaller,
        restrictions: RestrictionSet,
    ) -> Result<(), UserServiceError> {
        self.enforce_manage_users(caller, "set default guest restrictions")?;
        let _identity = BinderCallingIdentity::clear();
        let handler = self.main_handler_handle()?;
        let restrictions_guard = lock_unpoisoned(&self.restrictions_lock);
        let transition = {
            self.with_user_write(|registry| {
                Ok(registry.begin_set_default_guest_restrictions(restrictions))
            })?
        };
        for (_, guest_transition) in transition.guest_transitions {
            handler
                .enqueue_restriction_transition(
                    self.prepare_restriction_transition(guest_transition),
                )
                .map_err(main_handler_error)?;
        }
        drop(restrictions_guard);
        let diagnostics = self.with_package_user_write(|registry| {
            Ok(registry.persist_default_guest_restrictions())
        })?;
        self.record_registry_diagnostics("persist default guest restrictions", diagnostics);
        Ok(())
    }

    pub fn set_user_name(
        &self,
        caller: UserCaller,
        user_id: i32,
        name: Option<String>,
    ) -> Result<(), UserServiceError> {
        self.enforce_manage_users(caller, "set user name")?;
        let _identity = BinderCallingIdentity::clear();
        let transition =
            self.with_package_user_write(|registry| Ok(registry.set_user_name(user_id, name)))?;
        self.execute_metadata_effects(transition)
    }

    pub fn set_user_account(
        &self,
        caller: UserCaller,
        user_id: i32,
        account: Option<String>,
    ) -> Result<(), UserServiceError> {
        self.enforce_manage_user_and_across_users_full(caller, user_id, "set user account")?;
        let _identity = BinderCallingIdentity::clear();
        let transition = self
            .with_package_user_write(|registry| Ok(registry.set_user_account(user_id, account)))?;
        self.execute_metadata_effects(transition)
    }

    pub fn user_account(
        &self,
        caller: UserCaller,
        user_id: i32,
    ) -> Result<Option<String>, UserServiceError> {
        self.enforce_manage_user_and_across_users_full(caller, user_id, "get user account")?;
        read_unpoisoned(&self.registry)
            .user_account(user_id)
            .map_err(registry_error)
    }

    /// Durable application restrictions are User state, but their public notification is produced
    /// by the existing RestrictionsBroadcastSource/D03 path after the file mutation commits.
    pub fn set_application_restrictions(
        &self,
        caller: UserCaller,
        package_name: &str,
        user_id: i32,
        restrictions: ApplicationRestrictions,
    ) -> Result<(), UserServiceError> {
        self.enforce_system_or_root(caller, "set application restrictions")?;
        if user_id < 0 {
            return Err(UserServiceError::InvalidArgument(format!(
                "invalid application-restrictions user {user_id}"
            )));
        }
        self.effects
            .package
            .validate_package_name(package_name)
            .map_err(|error| {
                UserServiceError::InvalidArgument(format!("invalid package: {error}"))
            })?;
        let restrictions_broadcasts = self.restrictions_broadcast_owner()?;
        let _identity = BinderCallingIdentity::clear();
        let changed = {
            let _app_restrictions = lock_unpoisoned(&self.app_restrictions_lock);
            if restrictions.is_empty() {
                let (changed, diagnostics) = self.app_restrictions.clear(user_id, package_name);
                self.record_app_restriction_diagnostics(diagnostics);
                changed
            } else {
                let diagnostics = self
                    .app_restrictions
                    .write(user_id, package_name, &restrictions);
                self.record_app_restriction_diagnostics(diagnostics);
                // UMS sends the registered-receiver broadcast for every non-empty write, even if
                // it cannot prove a semantic delta.
                true
            }
        };
        if !changed {
            return Ok(());
        }
        restrictions_broadcasts
            .enqueue_restrictions_broadcast(RestrictionsBroadcast::ApplicationRestrictionsChanged {
                target_package: package_name.to_owned(),
                user_id: u32::try_from(user_id).map_err(|_| {
                    UserServiceError::InvalidArgument(format!("invalid user {user_id}"))
                })?,
            })
            .map_err(|error| dependency("RestrictionsBroadcastSource", error))
    }

    /// Same-user application-restrictions read. This retains the public
    /// `getApplicationRestrictions(String)` identity boundary and therefore must run before the
    /// Restrictions owner clears Binder identity.
    pub fn get_application_restrictions(
        &self,
        caller: UserCaller,
        package_name: &str,
    ) -> Result<ApplicationRestrictions, UserServiceError> {
        self.get_application_restrictions_for_user(caller, package_name, caller.user_id()?)
    }

    /// API-34 `getApplicationRestrictionsForUser`: a caller may read only its own installed
    /// package in its own user. Cross-user access, a different package, and package-not-found
    /// all require the pre-existing system/root boundary; this is deliberately evaluated before
    /// any app-restrictions file path is constructed.
    pub fn get_application_restrictions_for_user(
        &self,
        caller: UserCaller,
        package_name: &str,
        user_id: i32,
    ) -> Result<ApplicationRestrictions, UserServiceError> {
        if user_id < 0 {
            return Err(UserServiceError::InvalidArgument(format!(
                "invalid application-restrictions user {user_id}"
            )));
        }
        self.effects
            .package
            .validate_package_name(package_name)
            .map_err(|error| {
                UserServiceError::InvalidArgument(format!("invalid package: {error}"))
            })?;
        if !caller.is_system_or_root() {
            let caller_user_id = caller.user_id()?;
            // UserManagerService clears identity only around Package's MATCH_ANY_USER lookup;
            // preserve the original caller above for the ensuing same-app comparison.
            let package_uid = {
                let _identity = BinderCallingIdentity::clear();
                self.effects
                    .package
                    .package_uid(package_name, user_id)
                    .map_err(|error| dependency("Package application-restrictions UID", error))?
            };
            if caller_user_id != user_id || package_uid != Some(caller.uid) {
                return Err(UserServiceError::Security(format!(
                    "caller {} may not read application restrictions for {package_name} in user {user_id}",
                    caller.uid,
                )));
            }
        }
        let _app_restrictions = lock_unpoisoned(&self.app_restrictions_lock);
        let (restrictions, diagnostics) = self.app_restrictions.read(user_id, package_name);
        self.record_app_restriction_diagnostics(diagnostics);
        Ok(restrictions)
    }

    fn remove_user_when_possible(
        self: &Arc<Self>,
        calling_user_id: i32,
        request: UserRemovalRequest,
    ) -> Result<i32, UserServiceError> {
        let plan = self.with_package_user_write(|registry| {
            Ok(registry.plan_remove_when_possible(
                request.user_id,
                calling_user_id,
                request.current_user_id,
                request.target_user_id,
                request.override_device_policy,
            ))
        })?;
        match plan {
            RemoveWhenPossiblePlan::Complete(transition) => {
                self.record_registry_diagnostics(
                    "plan remove user when possible",
                    transition.diagnostics,
                );
                Ok(transition.result)
            }
            RemoveWhenPossiblePlan::Immediate { removal_order } => {
                let parent_id = *removal_order.last().ok_or_else(|| {
                    UserServiceError::State("empty immediate removal order".into())
                })?;
                for profile_id in removal_order
                    .iter()
                    .copied()
                    .filter(|user_id| *user_id != parent_id)
                {
                    match self.start_single_removal(profile_id, calling_user_id, &request) {
                        Ok(REMOVE_RESULT_REMOVED) => {}
                        Ok(_) => {
                            self.mark_parent_ephemeral_after_profile_remove_failure(parent_id)?
                        }
                        Err(error) => {
                            self.mark_parent_ephemeral_after_profile_remove_failure(parent_id)?;
                            return Err(error);
                        }
                    }
                }
                match self.start_single_removal(parent_id, calling_user_id, &request) {
                    Ok(REMOVE_RESULT_REMOVED) => Ok(REMOVE_RESULT_REMOVED),
                    // `removeUserWhenPossible` turns any failure after its immediate attempt into
                    // a durable ephemeral marker and reports the distinct deferred result.
                    Ok(_) => {
                        self.mark_parent_ephemeral_after_profile_remove_failure(parent_id)?;
                        Ok(REMOVE_RESULT_DEFERRED)
                    }
                    Err(error) => {
                        self.mark_parent_ephemeral_after_profile_remove_failure(parent_id)?;
                        Err(error)
                    }
                }
            }
        }
    }

    fn mark_parent_ephemeral_after_profile_remove_failure(
        &self,
        parent_id: i32,
    ) -> Result<(), UserServiceError> {
        let diagnostics = self.with_package_user_write(|registry| {
            Ok(registry.mark_parent_ephemeral_after_profile_remove_failure(parent_id))
        })?;
        self.record_registry_diagnostics(
            "mark parent ephemeral after profile removal failure",
            diagnostics,
        );
        Ok(())
    }

    fn start_single_removal(
        self: &Arc<Self>,
        user_id: i32,
        calling_user_id: i32,
        request: &UserRemovalRequest,
    ) -> Result<i32, UserServiceError> {
        // `begin_remove` persists the partial marker.  Do not enter it unless both the immediate
        // stop path and the accepted-stop continuation can reach every owner needed by this
        // particular user; ATMS is required only by the pre-created-user path.
        self.require_removal_owners(user_id)?;
        let transition = self.with_package_user_write(|registry| {
            Ok(registry.begin_remove(
                user_id,
                calling_user_id,
                request.current_user_id,
                request.target_user_id,
                request.override_device_policy,
            ))
        })?;
        self.record_registry_diagnostics("begin user removal", transition.diagnostics.clone());
        if transition.result != REMOVE_RESULT_REMOVED {
            return Ok(transition.result);
        }
        match self.execute_begin_remove_effects(transition.effects)? {
            RemoveStartOutcome::Accepted => Ok(REMOVE_RESULT_REMOVED),
            RemoveStartOutcome::Rejected => Ok(REMOVE_RESULT_ERROR_UNKNOWN),
        }
    }

    fn execute_create_effects(&self, effects: &[CreateEffect]) -> Result<(), UserServiceError> {
        for effect in effects {
            match effect {
                CreateEffect::CreateStorageKey {
                    user_id,
                    serial_number,
                    ephemeral,
                } => self
                    .storage_key_owner()?
                    .create_user_key(*user_id, *serial_number, *ephemeral)
                    .map_err(|error| dependency("Storage.createUserKey", error))?,
                CreateEffect::PrepareDeviceEncryptedStorage {
                    user_id,
                    serial_number,
                    storage_flags,
                } => {
                    let report = self
                        .data_preparer()?
                        .prepare_user_data(*user_id, *serial_number, *storage_flags)
                        .map_err(|error| dependency("UserDataPreparer.prepareUserData", error))?;
                    self.record_storage_report("prepare DE user data", report);
                }
                CreateEffect::CreateLockSettingsUser {
                    user_id,
                    serial_number,
                } => self
                    .lock_settings_owner()?
                    .create_new_user(*user_id, *serial_number)
                    .map_err(|error| dependency("LockSettings.createNewUser", error))?,
                CreateEffect::CreatePackageUser {
                    user_id,
                    user_type: _,
                    user_type_installable_packages,
                    disallowed_packages,
                } => self
                    .effects
                    .package
                    .create_new_user(
                        *user_id,
                        user_type_installable_packages.as_ref(),
                        disallowed_packages,
                    )
                    .map_err(|error| dependency("Package.createNewUser", error))?,
            }
        }
        Ok(())
    }

    fn execute_post_create_effects(
        &self,
        effects: &[PostCreateEffect],
    ) -> Result<(), UserServiceError> {
        for effect in effects {
            match effect {
                PostCreateEffect::PackageUserCreated {
                    user_id,
                    converted_from_pre_created,
                } => self
                    .effects
                    .package
                    .on_new_user_created(*user_id, *converted_from_pre_created)
                    .map_err(|error| dependency("Package.onNewUserCreated", error))?,
                PostCreateEffect::PutDefaultSystemSetting {
                    user_id,
                    name,
                    value,
                } => self
                    .settings_owner()?
                    .put_default_system_setting(*user_id, name, value)
                    .map_err(|error| dependency("Settings.System", error))?,
                PostCreateEffect::PutDefaultSecureSetting {
                    user_id,
                    name,
                    value,
                } => self
                    .settings_owner()?
                    .put_default_secure_setting(*user_id, name, value)
                    .map_err(|error| dependency("Settings.Secure", error))?,
                PostCreateEffect::AddDefaultCrossProfileIntentFilter {
                    source_user_id,
                    target_user_id,
                    filter,
                    flags,
                } => self
                    .effects
                    .package
                    .add_default_cross_profile_intent_filter(
                        *source_user_id,
                        *target_user_id,
                        filter,
                        *flags,
                    )
                    .map_err(|error| dependency("Package cross-profile filter", error))?,
                PostCreateEffect::StartPreCreatedUser(user_id) => self
                    .effects
                    .activity_manager
                    .start_pre_created_user(*user_id)
                    .map_err(|error| dependency("ActivityManager.startUserInBackground", error))?,
                PostCreateEffect::DispatchUserAdded(user) => {
                    self.notify_user_created_then_broadcast(user)?
                }
                PostCreateEffect::NotifyVoiceInteractionPreCreatedConversion(user_id) => {
                    let _lookup: UserVoiceInteractionResult = self
                        .effects
                        .voice_interaction
                        .on_pre_created_user_conversion(*user_id)
                        .map_err(|error| {
                            dependency("VoiceInteraction pre-created conversion", error)
                        })?;
                }
            }
        }
        Ok(())
    }

    fn execute_begin_remove_effects(
        self: &Arc<Self>,
        effects: Vec<RemoveEffect>,
    ) -> Result<RemoveStartOutcome, UserServiceError> {
        for effect in effects {
            match effect {
                RemoveEffect::RemoveAppOpsUser(user_id) => {
                    // API 34 catches RemoteException from AppOps, logs it, and still proceeds to
                    // the profile broadcast and AMS stop.  Attachment absence was rejected by
                    // `require_removal_owners` before the durable partial marker was written.
                    if let Err(error) = self.app_ops_owner()?.remove_user(user_id) {
                        self.record_diagnostic(UserServiceDiagnostic::Cleanup(format!(
                            "AppOps.removeUser({user_id}) failed, continuing removal: {error}"
                        )));
                    }
                }
                RemoveEffect::DispatchProfileRemoved {
                    parent_id,
                    profile_id,
                    user_type,
                } => self
                    .effects
                    .broadcasts
                    .broadcast_profile_removed(parent_id, profile_id, &user_type)
                    .map_err(|error| dependency("D03 PROFILE_REMOVED dispatch", error))?,
                RemoveEffect::StopUser { user_id, force } => {
                    let callback: Arc<dyn UserStopCallback> = Arc::new(RemoveStopCallback {
                        authority: Arc::clone(self),
                    });
                    let stop_result = match self
                        .effects
                        .activity_manager
                        .stop_user(user_id, force, callback)
                    {
                        Ok(result) => result,
                        Err(error) => {
                            // The Java Binder call returns false after RemoteException; the
                            // partial marker remains for boot recovery.
                            self.record_diagnostic(UserServiceDiagnostic::Cleanup(format!(
                                "ActivityManager.stopUser({user_id}) failed: {error}"
                            )));
                            return Ok(RemoveStartOutcome::Rejected);
                        }
                    };
                    match stop_result {
                        UserStopResult::Accepted => {}
                        UserStopResult::Rejected => {
                            return Ok(RemoveStartOutcome::Rejected);
                        }
                    }
                }
                // These occur only after D03's stop callback and are handled by the dedicated
                // continuation below.  Seeing one here would silently reorder user deletion.
                other => {
                    return Err(UserServiceError::State(format!(
                        "unexpected early user-removal effect {other:?}"
                    )));
                }
            }
        }
        Ok(RemoveStartOutcome::Accepted)
    }

    fn execute_finish_remove_effects(
        self: &Arc<Self>,
        transition: RemoveTransition,
    ) -> Result<(), UserServiceError> {
        // The two legal paths are mutually exclusive: an ordinary user awaits the ordered
        // USER_REMOVED completion before cleanup, while a pre-created user does every cleanup
        // effect synchronously after ATMS.  Validate the plan before making either externally
        // visible call so a malformed future transition cannot bypass the broadcast barrier.
        let has_removed_broadcast = transition.effects.iter().any(|effect| {
            matches!(
                effect,
                RemoveEffect::BroadcastUserRemovedThenStartCleanupThread(_)
            )
        });
        let has_cleanup = transition.effects.iter().any(is_remove_cleanup_effect);
        if has_removed_broadcast && has_cleanup {
            return Err(UserServiceError::State(
                "USER_REMOVED broadcast and synchronous removal cleanup cannot share a transition"
                    .into(),
            ));
        }

        let mut cleanup_effects = Vec::new();
        let mut cleanup_user_id = None;
        for effect in transition.effects {
            match effect {
                RemoveEffect::NotifyActivityTaskManagerUserStopped(user_id) => self
                    .activity_task_manager_owner()?
                    .on_user_stopped(user_id)
                    .map_err(|error| dependency("ActivityTaskManager.onUserStopped", error))?,
                RemoveEffect::NotifyLifecycleListeners { user } => {
                    self.notify_user_removed(user.as_ref())?
                }
                RemoveEffect::BroadcastUserRemovedThenStartCleanupThread(user_id) => {
                    let completion: Arc<dyn UserRemovedBroadcastCompletion> =
                        Arc::new(RemoveBroadcastCompletion {
                            authority: Arc::clone(self),
                            user_id,
                        });
                    self.effects
                        .broadcasts
                        .broadcast_user_removed(user_id, completion)
                        .map_err(|error| dependency("D03 ordered USER_REMOVED broadcast", error))?;
                }
                effect @ (RemoveEffect::NotifyActivityManagerUserRemoved(_)
                | RemoveEffect::RemoveLockSettingsUser(_)
                | RemoveEffect::DestroyStorageKey(_)
                | RemoveEffect::CleanupPackageUser(_)
                | RemoveEffect::DestroyUserData { .. }) => {
                    let effect_user_id = remove_effect_user_id(&effect)?;
                    if let Some(expected_user_id) = cleanup_user_id {
                        if expected_user_id != effect_user_id {
                            return Err(UserServiceError::State(format!(
                                "removal cleanup mixes users {expected_user_id} and {effect_user_id}"
                            )));
                        }
                    } else {
                        cleanup_user_id = Some(effect_user_id);
                    }
                    cleanup_effects.push(effect);
                }
                other => {
                    return Err(UserServiceError::State(format!(
                        "unexpected stopped-user effect {other:?}"
                    )));
                }
            }
        }
        if let Some(user_id) = cleanup_user_id {
            // `removeUserState()` commits user metadata only after LockSettings, key eviction,
            // Package cleanup, and DE|CE data destruction have all been attempted in order.
            self.execute_remove_cleanup_effects(&cleanup_effects)?;
            self.commit_remove_metadata_after_cleanup(user_id)?;
        }
        Ok(())
    }

    fn execute_storage_lifecycle_effects(
        &self,
        effects: Vec<UserStorageLifecycleEffect>,
    ) -> Result<(), UserServiceError> {
        for effect in effects {
            match effect {
                UserStorageLifecycleEffect::PrepareUserData {
                    user_id,
                    serial_number,
                    storage_flags,
                } => {
                    let report = self
                        .data_preparer()?
                        .prepare_user_data(user_id, serial_number, storage_flags)
                        .map_err(|error| dependency("UserDataPreparer.prepareUserData", error))?;
                    self.record_storage_report("prepare lifecycle user data", report);
                }
                UserStorageLifecycleEffect::ReconcilePackageAppData {
                    user_id,
                    storage_flags,
                    migrate_apps_data,
                } => self
                    .effects
                    .package
                    .reconcile_apps_data(user_id, storage_flags, migrate_apps_data)
                    .map_err(package_app_data_failure)?,
                UserStorageLifecycleEffect::MarkCeStoragePrepared(user_id) => self
                    .storage_key_owner()?
                    .mark_ce_storage_prepared(user_id)
                    .map_err(|error| {
                        dependency("StorageManagerInternal.markCeStoragePrepared", error)
                    })?,
                UserStorageLifecycleEffect::ApplyRestrictions(transition) => self
                    .main_handler_handle()?
                    .enqueue_restriction_transition(self.prepare_restriction_transition(transition))
                    .map_err(main_handler_error)?,
            }
        }
        Ok(())
    }

    fn execute_remove_cleanup_effects(
        &self,
        effects: &[RemoveEffect],
    ) -> Result<(), UserServiceError> {
        for effect in effects {
            match effect {
                RemoveEffect::NotifyActivityManagerUserRemoved(user_id) => self
                    .effects
                    .activity_manager
                    .on_user_removed(*user_id)
                    .map_err(|error| dependency("ActivityManager.onUserRemoved", error))?,
                RemoveEffect::RemoveLockSettingsUser(user_id) => self
                    .lock_settings_owner()?
                    .remove_user(*user_id)
                    .map_err(|error| dependency("LockSettings.removeUser", error))?,
                RemoveEffect::DestroyStorageKey(user_id) => {
                    match self.storage_key_owner()?.destroy_user_key(*user_id) {
                        Ok(()) => {}
                        // AOSP logs and continues for this one expected partially-created-user
                        // case. It is deliberately not a blanket catch of Storage failures.
                        Err(UserStorageKeyDestroyError::KeyUnavailable(error)) => {
                            self.record_diagnostic(UserServiceDiagnostic::Cleanup(format!(
                                "Storage.destroyUserKey({user_id}) had no key, continuing: {error}"
                            )));
                        }
                        Err(UserStorageKeyDestroyError::Failure(error)) => {
                            return Err(dependency("Storage.destroyUserKey", error));
                        }
                    }
                }
                RemoveEffect::CleanupPackageUser(user_id) => self
                    .effects
                    .package
                    .cleanup_user(*user_id)
                    .map_err(|error| dependency("Package.cleanUpUser", error))?,
                RemoveEffect::DestroyUserData {
                    user_id,
                    storage_flags,
                } => {
                    let report = self
                        .data_preparer()?
                        .destroy_user_data(*user_id, *storage_flags)
                        .map_err(|error| dependency("UserDataPreparer.destroyUserData", error))?;
                    self.record_storage_report("destroy user data", report);
                }
                other => {
                    return Err(UserServiceError::State(format!(
                        "unexpected cleanup effect {other:?}"
                    )));
                }
            }
        }
        Ok(())
    }

    fn complete_boot_cleanup(&self, cleanup: BootUserCleanup) -> Result<(), UserServiceError> {
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "UserManagerService",
            &format!("Removing user state of user {}", cleanup.user_id));
        self.execute_remove_cleanup_effects(&cleanup.effects)?;
        self.commit_remove_metadata_after_cleanup(cleanup.user_id)
    }

    fn commit_remove_metadata_after_cleanup(&self, user_id: i32) -> Result<(), UserServiceError> {
        self.with_user_write(|registry| {
            if registry.remove_metadata_state(user_id) {
                // Original applyUserRestrictionsForAllUsersLR posts while holding its state
                // lock, before writeUserListLP and deletion. Handler false is ignored.
                match self.main_handler_handle()?.enqueue_running_user_restriction_reapply() {
                    Ok(()) | Err(UserMainHandlerError::QueueClosed) => (),
                    Err(error) => return Err(main_handler_error(error)),
                }
            }
            Ok(())
        })?;
        let store = read_unpoisoned(&self.registry).removal_file_store();
        let diagnostics = {
            let _package_guard = self.package_lock.acquire_user_mutation()
                .map_err(|error| dependency("Package lock", error))?;
            store.write_user_list_snapshot(|| read_unpoisoned(&self.registry).user_list_snapshot())
        };
        self.record_registry_diagnostics("commit user removal list", diagnostics);
        let diagnostics = store.delete_user_files(user_id);
        self.record_registry_diagnostics("delete removed user files", diagnostics);
        self.with_user_write(|registry| { registry.refresh_user_ids_after_removal(); Ok(()) })?;
        Ok(())
    }

    fn execute_metadata_effects(
        &self,
        transition: UserMetadataTransition,
    ) -> Result<(), UserServiceError> {
        self.record_registry_diagnostics("write user metadata", transition.diagnostics.clone());
        if !transition.changed {
            return Ok(());
        }
        for effect in transition.effects {
            match effect {
                UserMetadataEffect::DispatchUserInfoChanged(user_id) => self
                    .effects
                    .broadcasts
                    .broadcast_user_info_changed(user_id)
                    .map_err(|error| dependency("D03 USER_INFO_CHANGED dispatch", error))?,
                UserMetadataEffect::DispatchProfileAdded {
                    parent_id,
                    profile_id,
                } => self
                    .effects
                    .broadcasts
                    .broadcast_profile_added(parent_id, profile_id)
                    .map_err(|error| dependency("D03 PROFILE_ADDED dispatch", error))?,
            }
        }
        Ok(())
    }

    fn notify_user_created_then_broadcast(
        &self,
        user: &crate::native_user_state::UserRecord,
    ) -> Result<(), UserServiceError> {
        self.listener_dispatcher
            .notify_user_created(user)
            .map_err(|error| dependency("User lifecycle onUserCreated", error))?;
        self.effects
            .broadcasts
            .broadcast_user_added(user)
            .map_err(|error| dependency("D03 USER_ADDED broadcast", error))
    }

    fn notify_user_removed(
        &self,
        user: Option<&crate::native_user_state::UserRecord>,
    ) -> Result<(), UserServiceError> {
        self.listener_dispatcher
            .notify_user_removed(user)
            .map_err(|error| dependency("User lifecycle onUserRemoved", error))
    }

    fn notify_restriction_listeners_then_broadcast(
        &self,
        user_id: i32,
        current: &RestrictionSet,
        previous: &RestrictionSet,
    ) -> Result<(), UserServiceError> {
        self.listener_dispatcher
            .notify_user_restrictions_changed(user_id, current, previous)
            .map_err(|error| dependency("User restrictions listener", error))?;
        self.effects
            .broadcasts
            .broadcast_user_restrictions_changed(user_id)
            .map_err(|error| dependency("D03 USER_RESTRICTIONS_CHANGED broadcast", error))
    }


    fn main_handler_handle(&self) -> Result<UserMainHandlerHandle, UserServiceError> {
        lock_unpoisoned(&self.main_handler)
            .as_ref()
            .map(|main| main.handle.clone())
            .ok_or_else(|| UserServiceError::NotReady("User main Handler is not attached".into()))
    }

    fn prepare_restriction_transition(
        &self,
        mut transition: RestrictionTransition,
    ) -> RestrictionTransition {
        // updateUserRestrictionsInternalLR tests mAppOpsService at enqueue time, not when its
        // Runnable later executes. A pre-systemReady update must not turn into a late AppOps call.
        if !self.app_ops_acquired.load(Ordering::Acquire) {
            transition.main_handler_effects.retain(|effect| {
                !matches!(effect, RestrictionEffect::SetAppOpsUserRestrictions { .. })
            });
        }
        transition
    }

    fn require_phase(
        &self,
        expected: UserServicePhase,
        operation: &str,
    ) -> Result<(), UserServiceError> {
        let actual = self.phase();
        if actual == expected {
            Ok(())
        } else {
            Err(UserServiceError::NotReady(format!(
                "cannot {operation}: User phase is {actual:?}, expected {expected:?}"
            )))
        }
    }

    /// Package install consumes User's effective restrictions and AMS lifecycle mirror only after
    /// `systemReady` has applied User policy and AM-ready cleanup has finalized stale partial
    /// records.  Returning a partial early-boot list would let Package or Storage manufacture a
    /// successful install from incomplete User authority, so this source has no optimistic
    /// readiness state.
    fn require_package_install_user_facts_ready(&self) -> Result<(), UserServiceError> {
        let phase = self.phase.lock().map_err(|_| {
            UserServiceError::NotReady(
                "User publication/readiness state is unavailable for Package install facts".into(),
            )
        })?;
        if *phase != UserServicePhase::ActivityManagerReady {
            return Err(UserServiceError::NotReady(format!(
                "User install facts are unavailable before activity-manager-ready (phase is {:?})",
                *phase
            )));
        }
        Ok(())
    }

    /// Storage's reset path runs only after boot completion, by which point API 34 has already
    /// completed User's activity-manager-ready cleanup.  Publishing an earlier roster could
    /// replay partial/pre-created recovery records into vold, so this source has the same
    /// fail-closed lifecycle boundary as the existing complete User projections.
    fn advance_phase(
        &self,
        expected: UserServicePhase,
        next: UserServicePhase,
    ) -> Result<(), UserServiceError> {
        let mut phase = lock_unpoisoned(&self.phase);
        if *phase != expected {
            return Err(UserServiceError::NotReady(format!(
                "cannot advance User phase from {:?} to {next:?}; expected {expected:?}",
                *phase
            )));
        }
        *phase = next;
        Ok(())
    }

    fn app_ops_owner(&self) -> Result<Arc<dyn UserAppOpsEffects>, UserServiceError> {
        required_owner(&self.late_owners.app_ops, "AppOps")
    }

    fn storage_key_owner(&self) -> Result<Arc<dyn UserStorageKeyEffects>, UserServiceError> {
        required_owner(&self.late_owners.storage_keys, "StorageManager")
    }

    /// Fallible variant used by the Package-install preflight.  Ordinary lifecycle code keeps
    /// API-34's poisoned-lock recovery, but this security/persistence input must fail closed on a
    /// Storage attachment read failure rather than reusing a potentially inconsistent owner slot.
    fn package_install_storage_key_owner(
        &self,
    ) -> Result<Arc<dyn UserStorageKeyEffects>, UserServiceError> {
        self.late_owners
            .storage_keys
            .lock()
            .map_err(|_| {
                UserServiceError::NotReady(
                    "Storage attachment state is unavailable for Package install facts".into(),
                )
            })?
            .clone()
            .ok_or_else(|| {
                UserServiceError::NotReady(
                    "StorageManager is not attached for Package install facts".into(),
                )
            })
    }

    /// The static API-34 `StorageManager.isUserKeyUnlocked` helper returns false when `mount`
    /// has not been published yet.  Its other failures occur only after a real owner has been
    /// obtained and are propagated by the caller.
    fn attached_storage_key_owner(&self) -> Option<Arc<dyn UserStorageKeyEffects>> {
        lock_unpoisoned(&self.late_owners.storage_keys).clone()
    }

    fn storage_owner(&self) -> Result<Arc<dyn UserStorageBackend>, UserServiceError> {
        required_owner(&self.late_owners.storage, "StorageManager")
    }

    fn user_data_preparer_completion_owner(
        &self,
    ) -> Result<Arc<dyn UserDataPreparerCompletionEffects>, UserServiceError> {
        required_owner(
            &self.late_owners.user_data_preparer_completion,
            "StorageManager UserDataPreparer completion",
        )
    }

    fn installd_owner(&self) -> Result<Arc<dyn UserDataInstallerBackend>, UserServiceError> {
        required_owner(&self.late_owners.installer, "installd")
    }

    fn package_user_data_lock_owner(
        &self,
    ) -> Result<Arc<dyn UserDataPreparerPackageLock>, UserServiceError> {
        required_owner(
            &self.late_owners.package_user_data_lock,
            "Package UserDataPreparer mInstallLock",
        )
    }

    fn lock_settings_owner(&self) -> Result<Arc<dyn UserLockSettingsEffects>, UserServiceError> {
        required_owner(&self.late_owners.lock_settings, "LockSettings")
    }

    fn activity_task_manager_owner(
        &self,
    ) -> Result<Arc<dyn UserActivityTaskManagerEffects>, UserServiceError> {
        required_owner(
            &self.late_owners.activity_task_manager,
            "ActivityTaskManager",
        )
    }

    fn settings_owner(&self) -> Result<Arc<dyn UserSettingsEffects>, UserServiceError> {
        required_owner(&self.late_owners.settings, "Settings")
    }

    fn restrictions_broadcast_owner(
        &self,
    ) -> Result<Arc<dyn RestrictionsBroadcastSource>, UserServiceError> {
        required_owner(
            &self.late_owners.restrictions_broadcasts,
            "RestrictionsBroadcastSource",
        )
    }

    fn device_storage_monitor_owner(
        &self,
    ) -> Result<Arc<dyn UserDeviceStorageMonitor>, UserServiceError> {
        required_owner(
            &self.late_owners.device_storage_monitor,
            "DeviceStorageMonitor",
        )
    }

    fn require_user_data_owners(&self) -> Result<(), UserServiceError> {
        self.storage_key_owner()?;
        self.storage_owner()?;
        self.user_data_preparer_completion_owner()?;
        self.installd_owner()?;
        self.package_user_data_lock_owner()?;
        Ok(())
    }

    fn require_removal_owners(&self, user_id: i32) -> Result<(), UserServiceError> {
        self.app_ops_owner()?;
        self.require_user_data_owners()?;
        self.lock_settings_owner()?;
        let pre_created = read_unpoisoned(&self.registry)
            .user(user_id)
            .map(|user| user.pre_created)
            .unwrap_or(false);
        if pre_created {
            self.activity_task_manager_owner()?;
        }
        Ok(())
    }

    fn data_preparer(
        &self,
    ) -> Result<
        UserDataPreparer<
            StorageBackendArc,
            InstallerBackendArc,
            CompletionBackendArc,
            PackageInstallLockBackendArc,
        >,
        UserServiceError,
    > {
        Ok(UserDataPreparer::new(
            StorageBackendArc(self.storage_owner()?),
            InstallerBackendArc(self.installd_owner()?),
            CompletionBackendArc {
                owner: self.user_data_preparer_completion_owner()?,
            },
            PackageInstallLockBackendArc(self.package_user_data_lock_owner()?),
        ))
    }

    fn with_package_user_write<T>(
        &self,
        operation: impl FnOnce(&mut UserRegistry) -> Result<T, UserServiceError>,
    ) -> Result<T, UserServiceError> {
        // Do not reorder these acquisitions.  Package is AOSP's outer lock whenever both owners
        // participate; the opaque guard remains live through the entire User write transition.
        let _package_guard = self
            .package_lock
            .acquire_user_mutation()
            .map_err(|error| dependency("Package lock", error))?;
        let mut registry = write_unpoisoned(&self.registry);
        let result = operation(&mut registry);
        // Keep the version change inside User's real registry write critical section.  An error
        // may follow a partially-mutated legacy transition, so advancing conservatively is safer
        // than letting a reader reuse an earlier generation.  The counter is only a
        // revalidation token; no consumer-visible User state is copied.
        self.advance_user_facts_generation();
        result
    }

    fn with_user_write<T>(
        &self,
        operation: impl FnOnce(&mut UserRegistry) -> Result<T, UserServiceError>,
    ) -> Result<T, UserServiceError> {
        let mut registry = write_unpoisoned(&self.registry);
        let result = operation(&mut registry);
        self.advance_user_facts_generation();
        result
    }

    /// Advances the one volatile token shared by User's live cross-owner projections.
    ///
    /// The token is only a currentness proof, never a user-state authority.  Reaching the final
    /// representable value permanently makes sources fail closed rather than wrapping an ancient
    /// snapshot back to a seemingly-current generation.  This helper intentionally does not make
    /// a real User metadata mutation fail after it has committed.
    fn advance_user_facts_generation(&self) {
        let mut generation = self.user_facts_generation.load(Ordering::Relaxed);
        loop {
            if generation == u64::MAX {
                return;
            }
            match self.user_facts_generation.compare_exchange_weak(
                generation,
                generation + 1,
                Ordering::Release,
                Ordering::Relaxed,
            ) {
                Ok(_) => return,
                Err(current) => generation = current,
            }
        }
    }

    fn enforce_system_or_root(
        &self,
        caller: UserCaller,
        operation: &str,
    ) -> Result<(), UserServiceError> {
        if caller.is_system_or_root() {
            Ok(())
        } else {
            Err(UserServiceError::Security(format!(
                "only system or root may {operation}"
            )))
        }
    }

    fn enforce_manage_users(
        &self,
        caller: UserCaller,
        operation: &str,
    ) -> Result<(), UserServiceError> {
        if caller.is_system_or_root()
            || self
                .permissions
                .has_permission(caller, PERMISSION_MANAGE_USERS)
                .map_err(|error| dependency("Permission MANAGE_USERS", error))?
        {
            Ok(())
        } else {
            Err(UserServiceError::Security(format!(
                "MANAGE_USERS is required to {operation}"
            )))
        }
    }

    fn enforce_create_users(
        &self,
        caller: UserCaller,
        operation: &str,
    ) -> Result<(), UserServiceError> {
        if caller.is_system_or_root()
            || self
                .permissions
                .has_permission(caller, PERMISSION_MANAGE_USERS)
                .map_err(|error| dependency("Permission MANAGE_USERS", error))?
            || self
                .permissions
                .has_permission(caller, PERMISSION_CREATE_USERS)
                .map_err(|error| dependency("Permission CREATE_USERS", error))?
        {
            Ok(())
        } else {
            Err(UserServiceError::Security(format!(
                "You either need MANAGE_USERS or CREATE_USERS permission to: {operation}"
            )))
        }
    }

    fn enforce_create_users_for_flags(
        &self,
        caller: UserCaller,
        flags: u32,
        operation: &str,
    ) -> Result<(), UserServiceError> {
        if flags & !ALLOWED_FLAGS_FOR_CREATE_USERS_PERMISSION == 0 {
            self.enforce_create_users(caller, operation)
        } else {
            self.enforce_manage_users(caller, operation)
        }
    }

    fn enforce_query_users(
        &self,
        caller: UserCaller,
        operation: &str,
    ) -> Result<(), UserServiceError> {
        if caller.is_system_or_root()
            || self
                .permissions
                .has_permission(caller, PERMISSION_MANAGE_USERS)
                .map_err(|error| dependency("Permission MANAGE_USERS", error))?
            || self
                .permissions
                .has_permission(caller, PERMISSION_QUERY_USERS)
                .map_err(|error| dependency("Permission QUERY_USERS", error))?
        {
            Ok(())
        } else {
            Err(UserServiceError::Security(format!(
                "MANAGE_USERS or QUERY_USERS is required to {operation}"
            )))
        }
    }

    fn enforce_manage_user_and_across_users_full(
        &self,
        caller: UserCaller,
        user_id: i32,
        operation: &str,
    ) -> Result<(), UserServiceError> {
        // Unlike the other User permission helpers, API 34 grants this fast path only to the
        // exact root/system UIDs.  Same-user callers and system-appId UIDs in another user still
        // need both permissions.
        if caller.uid == ROOT_UID || caller.uid == SYSTEM_UID {
            return Ok(());
        }
        let has_manage_users = self
            .permissions
            .has_permission(caller, PERMISSION_MANAGE_USERS)
            .map_err(|error| dependency("Permission MANAGE_USERS", error))?;
        if has_manage_users
            && self
                .permissions
                .has_permission(caller, PERMISSION_INTERACT_ACROSS_USERS_FULL)
                .map_err(|error| dependency("Permission INTERACT_ACROSS_USERS_FULL", error))?
        {
            Ok(())
        } else {
            Err(UserServiceError::Security(format!(
                "MANAGE_USERS and INTERACT_ACROSS_USERS_FULL are required to {operation} for user {user_id}"
            )))
        }
    }

    fn record_storage_report(&self, operation: &str, report: UserDataPreparerReport) {
        for diagnostic in report.diagnostics {
            self.record_diagnostic(UserServiceDiagnostic::Storage(format!(
                "{operation}: {diagnostic:?}"
            )));
        }
    }

    fn record_registry_diagnostics(&self, operation: &str, diagnostics: Vec<LoadDiagnostic>) {
        for diagnostic in diagnostics {
            self.record_diagnostic(UserServiceDiagnostic::State(format!(
                "{operation}: {diagnostic:?}"
            )));
        }
    }

    fn record_app_restriction_diagnostics(
        &self,
        diagnostics: Vec<ApplicationRestrictionsDiagnostic>,
    ) {
        for diagnostic in diagnostics {
            self.record_diagnostic(UserServiceDiagnostic::State(format!(
                "application restrictions: {diagnostic:?}"
            )));
        }
    }

    fn record_diagnostic(&self, diagnostic: UserServiceDiagnostic) {
        lock_unpoisoned(&self.diagnostics).push(diagnostic);
    }

    fn start_cleanup_after_removed_broadcast(self: &Arc<Self>, user_id: i32) {
        // API 34's ordered-broadcast receiver calls `new Thread(...).start()` here.  This is a
        // per-removal continuation, not shared AsyncTask work and not User's main Handler.
        let authority = Arc::clone(self);
        let spawn = thread::Builder::new().spawn(move || {
            if let Err(error) = authority.cleanup_after_removed_broadcast(user_id) {
                authority.record_diagnostic(UserServiceDiagnostic::Cleanup(format!(
                    "USER_REMOVED cleanup for {user_id} failed: {error}"
                )));
            }
        });
        if let Err(error) = spawn {
            self.record_diagnostic(UserServiceDiagnostic::CleanupThreadStartFailed {
                user_id,
                error: error.to_string(),
            });
        }
    }

    fn cleanup_after_removed_broadcast(
        self: &Arc<Self>,
        user_id: i32,
    ) -> Result<(), UserServiceError> {
        let _identity = BinderCallingIdentity::clear();
        let transition =
            read_unpoisoned(&self.registry).cleanup_after_user_removed_broadcast(user_id);
        self.execute_remove_cleanup_effects(&transition.effects)?;
        self.commit_remove_metadata_after_cleanup(user_id)
    }
}

impl UserUnlockStateSource for NativeUserAuthority {
    fn is_user_unlocking_or_unlocked(&self, user_id: u32) -> Result<bool, String> {
        NativeUserAuthority::is_user_unlocking_or_unlocked(self, user_id)
            .map_err(|error| error.to_string())
    }
}

/// The late process-local half of `UserManagerInternal.setUserState/removeUserState` consumed by
/// AMS's pre-PMS UserController.  `UserControllerAuthority::attach_user_owner_sources` owns the
/// write-once attachment and replays its already-committed system-user `BOOTING` state before
/// publishing this sink.  No Handler hop or second AMS/User state cache is introduced here.
impl UserControllerStateSink for NativeUserAuthority {
    fn set_user_state(&self, user_id: u32, state: UserLifecycleState) -> Result<(), String> {
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))?;
        self.with_user_write(|registry| {
            registry.set_user_state(user_id, state as i32);
            invalidate_user_unlocked_cache()?;
            Ok(())
        })
        .map_err(|error| error.to_string())
    }

    fn remove_user_state(&self, user_id: u32) -> Result<(), String> {
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))?;
        self.with_user_write(|registry| {
            registry.remove_user_state(user_id);
            invalidate_user_unlocked_cache()?;
            Ok(())
        })
        .map_err(|error| error.to_string())
    }

    fn unassign_user_from_display_on_stop(&self, user_id: u32) -> Result<(), String> {
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))?;
        NativeUserAuthority::unassign_user_from_display_on_stop(self, user_id)
            .map_err(|error| error.to_string())
    }
}

impl UserMainHandlerSink for NativeUserAuthority {
    fn flush_deferred_user_write(&self, write: DeferredUserWrite) -> Result<(), String> {
        self.with_package_user_write(|registry| {
            registry.flush_deferred_write(write);
            Ok(())
        })
        .map_err(|error| error.to_string())
    }

    fn dispatch_user_restriction_effect(&self, effect: RestrictionEffect) -> Result<(), String> {
        let result = match effect {
            RestrictionEffect::SetAppOpsUserRestrictions { user_id, effective } => self
                .app_ops_owner()
                .map_err(|error| error.to_string())?
                .set_user_restrictions(user_id, &effective)
                .map_err(|error| dependency("AppOps.setUserRestrictions", error)),
            RestrictionEffect::PropagateRestrictions {
                user_id,
                current,
                previous,
            } => {
                // API-34 posts one propagation Runnable. In particular, a failed application
                // must not leave a separately queued successful notification/broadcast behind.
                self.effects
                    .restriction_effects
                    .apply_system_user_restrictions(user_id, &current, &previous)
                    .map_err(|error| {
                        dependency("system restriction application", error).to_string()
                    })?;
                self.notify_restriction_listeners_then_broadcast(user_id, &current, &previous)
            }
        };
        result.map_err(|error| error.to_string())
    }

    fn reapply_restrictions_for_running_users(&self) -> Result<(), String> {
        // The AMS snapshot is deliberately first; taking User's restrictions lock before this
        // call would invert the dependency documented by applyUserRestrictionsForAllUsersLR().
        let running_user_ids = self
            .effects
            .activity_manager
            .running_user_ids()
            .map_err(|error| dependency("ActivityManager running users", error).to_string())?;
        let handler = self
            .main_handler_handle()
            .map_err(|error| error.to_string())?;
        let _restrictions = lock_unpoisoned(&self.restrictions_lock);
        let transitions = {
            self.with_user_write(|registry| {
                Ok(running_user_ids
                    .iter()
                    .map(|user_id| registry.reapply_user_restrictions(*user_id))
                    .collect::<Vec<_>>())
            })
            .map_err(|error| error.to_string())?
        };
        for transition in transitions {
            handler
                .enqueue_restriction_transition(self.prepare_restriction_transition(transition))
                .map_err(|error| main_handler_error(error).to_string())?;
        }
        Ok(())
    }
}

impl RestrictionsUserSource for NativeUserAuthority {
    fn get_application_restrictions(
        &self,
        caller: RestrictionsCaller,
        package_name: &str,
    ) -> Result<RestrictionsApplicationRestrictions, RestrictionsError> {
        let caller = UserCaller {
            uid: caller.uid,
            pid: caller.pid,
        };
        self.get_application_restrictions(caller, package_name)
            .map(application_restrictions_to_restrictions_owner)
            .map_err(restrictions_error)
    }
}

struct RemoveStopCallback {
    authority: Arc<NativeUserAuthority>,
}

impl UserStopCallback for RemoveStopCallback {
    fn user_stopped(&self, user_id: i32) {
        if let Err(error) = self.authority.finish_remove_after_user_stopped(user_id) {
            self.authority
                .record_diagnostic(UserServiceDiagnostic::Cleanup(format!(
                    "stop completion for user {user_id} failed: {error}"
                )));
        }
    }

    fn user_stop_aborted(&self, user_id: i32) {
        self.authority
            .record_diagnostic(UserServiceDiagnostic::StopAborted(user_id));
    }
}

struct RemoveBroadcastCompletion {
    authority: Arc<NativeUserAuthority>,
    user_id: i32,
}

impl UserRemovedBroadcastCompletion for RemoveBroadcastCompletion {
    fn broadcast_finished(&self) {
        self.authority
            .start_cleanup_after_removed_broadcast(self.user_id);
    }
}

/// Binder-neutral creation input.  Runtime facts and caller user identity are intentionally not
/// caller fields; they are supplied by the real User construction environment.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserCreateRequest {
    pub name: Option<String>,
    pub user_type: String,
    pub flags: u32,
    pub parent_id: i32,
    pub pre_create: bool,
    pub disallowed_packages: Vec<String>,
}

/// Binder-neutral removal input.  The current development parcel still carries current/target
/// fields, but the service replaces them with AMS's atomic projection before any mutation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UserRemovalRequest {
    pub user_id: i32,
    pub current_user_id: i32,
    pub target_user_id: i32,
    pub remove_when_possible: bool,
    pub override_device_policy: bool,
}

fn main_handler_error(error: UserMainHandlerError) -> UserServiceError {
    UserServiceError::NotReady(format!("User main Handler rejected work: {error}"))
}

fn is_remove_cleanup_effect(effect: &RemoveEffect) -> bool {
    matches!(
        effect,
        RemoveEffect::NotifyActivityManagerUserRemoved(_)
            | RemoveEffect::RemoveLockSettingsUser(_)
            | RemoveEffect::DestroyStorageKey(_)
            | RemoveEffect::CleanupPackageUser(_)
            | RemoveEffect::DestroyUserData { .. }
    )
}

fn remove_effect_user_id(effect: &RemoveEffect) -> Result<i32, UserServiceError> {
    match effect {
        RemoveEffect::NotifyActivityManagerUserRemoved(user_id)
        | RemoveEffect::RemoveLockSettingsUser(user_id)
        | RemoveEffect::DestroyStorageKey(user_id)
        | RemoveEffect::CleanupPackageUser(user_id) => Ok(*user_id),
        RemoveEffect::DestroyUserData { user_id, .. } => Ok(*user_id),
        other => Err(UserServiceError::State(format!(
            "removal effect has no cleanup user ID: {other:?}"
        ))),
    }
}

fn restrictions_error(error: UserServiceError) -> RestrictionsError {
    match error {
        UserServiceError::Security(message) => RestrictionsError::Security(message),
        UserServiceError::InvalidArgument(message) => RestrictionsError::IllegalArgument(message),
        UserServiceError::Operation { code, message } => {
            RestrictionsError::IllegalState(format!("user operation {code}: {message}"))
        }
        UserServiceError::Dependency(message)
        | UserServiceError::NotReady(message)
        | UserServiceError::State(message) => RestrictionsError::IllegalState(message),
        UserServiceError::ProductConfig(_) => unreachable!(
            "application restrictions do not construct or parse UserTypeFactory resources"),
        #[cfg(target_os = "android")]
        UserServiceError::Original { .. } | UserServiceError::PackageAppData(_) => unreachable!(
            "getUserPropertiesCopy failures do not enter application restrictions"),
        #[cfg(target_os = "android")]
        // This adapter is used only by get_application_restrictions(_for_user):
        // caller/package validation and the app-restrictions file reader never
        // call names.user_with_name, the sole NameResource producer. Its actual
        // UserInfo readers keep their original typed CF through service_status.
        UserServiceError::NameResource(_) => unreachable!(
            "userWithName resource failures do not enter application restrictions"),
    }
}

fn application_restrictions_to_restrictions_owner(
    restrictions: ApplicationRestrictions,
) -> RestrictionsApplicationRestrictions {
    restrictions
        .into_iter()
        .map(|(key, value)| {
            (
                key,
                application_restriction_value_to_restrictions_owner(value),
            )
        })
        .collect()
}

fn application_restriction_value_to_restrictions_owner(
    value: ApplicationRestrictionValue,
) -> RestrictionsApplicationRestrictionValue {
    match value {
        ApplicationRestrictionValue::Boolean(value) => {
            RestrictionsApplicationRestrictionValue::Boolean(value)
        }
        ApplicationRestrictionValue::Integer(value) => {
            RestrictionsApplicationRestrictionValue::Integer(value)
        }
        ApplicationRestrictionValue::String(value) => {
            RestrictionsApplicationRestrictionValue::String(Some(value))
        }
        ApplicationRestrictionValue::StringArray(values) => {
            RestrictionsApplicationRestrictionValue::StringArray(Some(
                values.into_iter().map(Some).collect(),
            ))
        }
        ApplicationRestrictionValue::Bundle(values) => {
            RestrictionsApplicationRestrictionValue::Bundle(
                application_restrictions_to_restrictions_owner(values),
            )
        }
        ApplicationRestrictionValue::BundleArray(values) => {
            RestrictionsApplicationRestrictionValue::BundleArray(
                values
                    .into_iter()
                    .map(application_restrictions_to_restrictions_owner)
                    .collect(),
            )
        }
    }
}

/// Thin forwarding adapters keep UserDataPreparer generic without teaching it about trait-object
/// ownership.  The actual Storage and installd authorities remain the attached objects above.
struct CompletionBackendArc {
    owner: Arc<dyn UserDataPreparerCompletionEffects>,
}

impl UserDataPreparerCompletionEffects for CompletionBackendArc {
    fn complete_batch(
        &self,
        completion: &UserDataPreparerBatchCompletion,
    ) -> Result<(), String> {
        // mInstallLock protects the actual UserDataPreparer batch. Android does not cancel
        // already-performed directory effects when unrelated User metadata changes.
        self.owner.complete_batch(completion)
    }
}

struct StorageBackendArc(Arc<dyn UserStorageBackend>);

impl UserStorageBackend for StorageBackendArc {
    fn writable_private_volume_uuids(&self) -> Result<Vec<String>, String> {
        self.0.writable_private_volume_uuids()
    }

    fn prepare_user_storage(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        serial_number: i32,
        storage_flags: i32,
    ) -> Result<(), UserDataPreparerOperationError> {
        self.0
            .prepare_user_storage(volume_uuid, user_id, serial_number, storage_flags)
    }

    fn destroy_user_storage(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        storage_flags: i32,
    ) -> Result<(), UserDataPreparerOperationError> {
        self.0
            .destroy_user_storage(volume_uuid, user_id, storage_flags)
    }

    fn enforce_user_serial_numbers(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        serial_number: i32,
        storage_flags: i32,
    ) -> Result<(), String> {
        self.0
            .enforce_user_serial_numbers(volume_uuid, user_id, serial_number, storage_flags)
    }

    fn enforce_serial_number(&self, directory: &Path, serial_number: i32) -> Result<(), String> {
        self.0.enforce_serial_number(directory, serial_number)
    }

    fn destroy_internal_user_system_data(
        &self,
        user_id: i32,
        storage_flags: i32,
    ) -> Result<(), String> {
        self.0
            .destroy_internal_user_system_data(user_id, storage_flags)
    }

    fn set_system_property(&self, name: &str, value: &str) -> Result<(), String> {
        self.0.set_system_property(name, value)
    }

    fn reboot_prompt_and_wipe_user_data(&self, reason: &str) -> Result<(), String> {
        self.0.reboot_prompt_and_wipe_user_data(reason)
    }

    fn list_user_directories(
        &self,
        volume_uuid: Option<&str>,
    ) -> Result<Vec<ReconcileDirectoryEntry>, String> {
        self.0.list_user_directories(volume_uuid)
    }
}

struct InstallerBackendArc(Arc<dyn UserDataInstallerBackend>);

impl UserDataInstallerBackend for InstallerBackendArc {
    fn create_user_data(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        serial_number: i32,
        storage_flags: i32,
    ) -> Result<(), UserDataPreparerOperationError> {
        self.0
            .create_user_data(volume_uuid, user_id, serial_number, storage_flags)
    }

    fn destroy_user_data(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        storage_flags: i32,
    ) -> Result<(), UserDataPreparerOperationError> {
        self.0
            .destroy_user_data(volume_uuid, user_id, storage_flags)
    }
}

/// Thin ownership adapter for Package's opaque `mInstallLock` capability. The Package owner
/// remains responsible for validating the exact user/DE|CE tuple and retaining the real guard;
/// this type exposes neither Package state nor an installd operation to UserDataPreparer.
struct PackageInstallLockBackendArc(Arc<dyn UserDataPreparerPackageLock>);

impl UserDataPreparerPackageLock for PackageInstallLockBackendArc {
    fn acquire_user_data_preparer_batch(
        &self,
        user_id: i32,
        storage_flags: i32,
    ) -> Result<Box<dyn UserDataPreparerPackageLockGuard + '_>, String> {
        self.0
            .acquire_user_data_preparer_batch(user_id, storage_flags)
    }
}

#[cfg(test)]
mod package_install_user_facts_tests {
    use super::*;
    use crate::native_activity_manager_runtime::user_controller::UserLifecycleState;
    use crate::native_user_package_install_user_facts::{
        PackageInstallStorageFacts, PackageInstallStorageUserFacts, PackageInstallUserTarget,
    };
    use crate::native_user_state::{
        CreatePreflight, CreateRequest, UserProductConfig, UserStore, USER_NULL, USER_SYSTEM,
        USER_TYPE_FULL_SECONDARY, USER_TYPE_PROFILE_CLONE, USER_TYPE_PROFILE_MANAGED,
    };
    use std::fs;
    use std::path::PathBuf;
    use std::process;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    fn temp_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "native-user-package-install-facts-{label}-{}-{}",
            process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ))
    }

    fn open_registry(label: &str) -> (UserRegistry, PathBuf) {
        let root = temp_root(label);
        let (registry, _) = UserRegistry::open(
            UserStore::under_data_directory(&root),
            UserProductConfig::aosp_cf_phone_userdebug(),
        )
        .unwrap();
        (registry, root)
    }

    fn create_user(registry: &mut UserRegistry, request: CreateRequest) -> u32 {
        let prepared = match registry.preflight_create(request).unwrap() {
            CreatePreflight::Pending(prepared) => prepared,
            CreatePreflight::Converted(_) => panic!("unexpected pre-created-user conversion"),
        };
        let transition = registry
            .begin_create_after_storage_check(prepared, false)
            .unwrap();
        registry.complete_create(transition.user.id).unwrap();
        u32::try_from(transition.user.id).unwrap()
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
    fn package_install_facts_keep_cached_id_windows_and_reject_incomplete_storage() {
        let (mut registry, root) = open_registry("cached-ids");
        let normal_user = create_user(&mut registry, secondary_request(false));
        let pre_created_user = create_user(&mut registry, secondary_request(true));
        registry
            .set_base_restriction(USER_SYSTEM, DISALLOW_INSTALL_APPS, true)
            .unwrap();
        registry
            .set_base_restriction(USER_SYSTEM, DISALLOW_DEBUGGING_FEATURES, true)
            .unwrap();
        registry
            .set_base_restriction(USER_SYSTEM, DISALLOW_INSTALL_UNKNOWN_SOURCES, true)
            .unwrap();
        registry
            .set_base_restriction(USER_SYSTEM, DISALLOW_INSTALL_UNKNOWN_SOURCES_GLOBALLY, true)
            .unwrap();
        assert_eq!(
            registry
                .begin_remove(normal_user as i32, USER_SYSTEM, USER_NULL, USER_NULL, false,)
                .result,
            REMOVE_RESULT_REMOVED
        );

        let storage = PackageInstallStorageFacts {
            generation: 29,
            users: vec![
                PackageInstallStorageUserFacts {
                    user_id: USER_SYSTEM as u32,
                    key_unlocked: false,
                    ce_storage_prepared: false,
                },
                PackageInstallStorageUserFacts {
                    user_id: pre_created_user,
                    key_unlocked: true,
                    ce_storage_prepared: true,
                },
            ],
        };
        let snapshot = build_package_install_user_facts_snapshot(
            &registry,
            PackageInstallUserTarget::AllUsers,
            17,
            storage.clone(),
        )
        .unwrap();

        // `getUserIds()` retains the removal window; the other cached array adds a completed
        // pre-created user.  Neither condition is inferred from a hand-filtered live-user list.
        assert_eq!(
            snapshot.valid_user_ids,
            vec![USER_SYSTEM as u32, normal_user]
        );
        assert_eq!(
            snapshot.user_ids_including_pre_created,
            vec![USER_SYSTEM as u32, normal_user, pre_created_user]
        );
        assert_eq!(
            snapshot.storage_user_ids,
            vec![USER_SYSTEM as u32, pre_created_user]
        );
        assert_eq!(snapshot.target_user_ids, snapshot.valid_user_ids);
        assert_eq!(
            snapshot
                .users
                .iter()
                .map(|fact| fact.user_id)
                .collect::<Vec<_>>(),
            vec![USER_SYSTEM as u32, normal_user, pre_created_user]
        );
        let system = snapshot
            .users
            .iter()
            .find(|fact| fact.user_id == USER_SYSTEM as u32)
            .unwrap();
        assert!(system.disallow_install_apps);
        assert!(system.disallow_debugging_features);
        assert!(system.disallow_install_unknown_sources);
        assert!(system.disallow_install_unknown_sources_globally);
        let removing = snapshot
            .users
            .iter()
            .find(|fact| fact.user_id == normal_user)
            .unwrap();
        assert!(removing.partial);
        assert!(removing.removing);
        assert!(
            snapshot.lifecycle[0].running,
            "STATE_BOOTING is running in UserManagerInternal.isUserRunning"
        );
        assert!(!snapshot.lifecycle[1].running);
        assert!(!snapshot.lifecycle[1].unlocking_or_unlocked);
        assert_eq!(snapshot.lifecycle[1].user_id, pre_created_user);

        assert_eq!(
            build_package_install_user_facts_snapshot(
                &registry,
                PackageInstallUserTarget::User(pre_created_user),
                17,
                storage.clone(),
            )
            .unwrap()
            .target_user_ids,
            vec![pre_created_user]
        );
        assert!(matches!(
            build_package_install_user_facts_snapshot(
                &registry,
                PackageInstallUserTarget::User(99_999),
                17,
                storage.clone(),
            ),
            Err(UserServiceError::InvalidArgument(_))
        ));
        assert!(matches!(
            build_package_install_user_facts_snapshot(
                &registry,
                PackageInstallUserTarget::AllUsers,
                17,
                PackageInstallStorageFacts {
                    generation: 30,
                    users: vec![PackageInstallStorageUserFacts {
                        user_id: USER_SYSTEM as u32,
                        key_unlocked: false,
                        ce_storage_prepared: false,
                    }],
                },
            ),
            Err(UserServiceError::State(_))
        ));

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn package_install_facts_keep_profile_and_stopping_key_state_separate() {
        let (mut registry, root) = open_registry("profile-lifecycle");
        let profile_user = create_user(
            &mut registry,
            CreateRequest {
                name: Some("Work".into()),
                user_type: USER_TYPE_PROFILE_MANAGED.into(),
                flags: 0,
                parent_id: USER_SYSTEM,
                pre_create: false,
                override_restriction: false,
                caller_user_id: USER_SYSTEM,
                user_type_installable_packages: None,
                disallowed_packages: Vec::new(),
                now_wall_millis: 1_725_000_000_000,
                build_fingerprint: "fingerprint".into(),
            },
        );
        registry.set_user_state(USER_SYSTEM, UserLifecycleState::Stopping as i32);
        registry.set_user_state(
            profile_user as i32,
            UserLifecycleState::RunningUnlocked as i32,
        );

        let snapshot = build_package_install_user_facts_snapshot(
            &registry,
            PackageInstallUserTarget::User(profile_user),
            41,
            PackageInstallStorageFacts {
                generation: 43,
                users: vec![
                    PackageInstallStorageUserFacts {
                        user_id: USER_SYSTEM as u32,
                        key_unlocked: true,
                        ce_storage_prepared: false,
                    },
                    PackageInstallStorageUserFacts {
                        user_id: profile_user,
                        key_unlocked: false,
                        ce_storage_prepared: true,
                    },
                ],
            },
        )
        .unwrap();

        assert_eq!(snapshot.target_user_ids, vec![profile_user]);
        assert_eq!(snapshot.generation.user_generation, 41);
        assert_eq!(snapshot.generation.storage_generation, 43);
        let profile = snapshot
            .users
            .iter()
            .find(|fact| fact.user_id == profile_user)
            .unwrap();
        assert_eq!(profile.profile_parent_id, USER_SYSTEM as u32);
        assert!(profile.is_profile);
        assert!(profile.is_managed_profile);
        assert!(!profile.quiet_mode_enabled);
        let stopping = &snapshot.lifecycle[0];
        assert!(!stopping.running);
        assert!(stopping.key_unlocked);
        assert!(stopping.unlocking_or_unlocked);
        assert!(!stopping.ce_storage_prepared);
        let profile_lifecycle = &snapshot.lifecycle[1];
        assert!(profile_lifecycle.running);
        assert!(profile_lifecycle.unlocking_or_unlocked);
        assert!(!profile_lifecycle.key_unlocked);
        assert!(profile_lifecycle.ce_storage_prepared);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn storage_reset_facts_follow_get_users_clone_and_ams_states() {
        let (mut registry, root) = open_registry("storage-reset");
        let clone_profile = create_user(
            &mut registry,
            CreateRequest {
                name: Some("Clone".into()),
                user_type: USER_TYPE_PROFILE_CLONE.into(),
                flags: 0,
                parent_id: USER_SYSTEM,
                pre_create: false,
                override_restriction: false,
                caller_user_id: USER_SYSTEM,
                user_type_installable_packages: None,
                disallowed_packages: Vec::new(),
                now_wall_millis: 1_725_000_000_000,
                build_fingerprint: "fingerprint".into(),
            },
        );
        let managed_profile = create_user(
            &mut registry,
            CreateRequest {
                name: Some("Work".into()),
                user_type: USER_TYPE_PROFILE_MANAGED.into(),
                flags: 0,
                parent_id: USER_SYSTEM,
                pre_create: false,
                override_restriction: false,
                caller_user_id: USER_SYSTEM,
                user_type_installable_packages: None,
                disallowed_packages: Vec::new(),
                now_wall_millis: 1_725_000_000_000,
                build_fingerprint: "fingerprint".into(),
            },
        );
        let secondary_user = create_user(&mut registry, secondary_request(false));
        let pre_created_user = create_user(&mut registry, secondary_request(true));

        registry.set_user_state(USER_SYSTEM, UserLifecycleState::Stopping as i32);
        registry.set_user_state(
            clone_profile as i32,
            UserLifecycleState::RunningUnlocked as i32,
        );
        registry.set_user_state(
            managed_profile as i32,
            UserLifecycleState::RunningUnlocking as i32,
        );
        registry.set_user_state(secondary_user as i32, UserLifecycleState::Shutdown as i32);

        let snapshot = build_storage_reset_facts_snapshot(&registry, 61).unwrap();
        assert_eq!(snapshot.generation.user_generation, 61);
        assert_eq!(
            snapshot
                .users
                .iter()
                .map(|user| user.user_id)
                .collect::<Vec<_>>(),
            vec![
                USER_SYSTEM as u32,
                clone_profile,
                managed_profile,
                secondary_user,
            ]
        );
        assert!(
            snapshot
                .users
                .iter()
                .all(|user| user.user_id != pre_created_user),
            "pre-created records are not UserManager.getUsers() reset entries"
        );

        let system = &snapshot.users[0];
        assert_eq!(system.lifecycle, UserStorageResetLifecycleState::Stopping);
        assert!(!system.is_user_running);
        assert_eq!(
            system.unlock_state,
            UserStorageResetUnlockState::StorageKeyStateRequired,
            "User must not manufacture the stopping user's Storage key state"
        );

        let clone = snapshot
            .users
            .iter()
            .find(|user| user.user_id == clone_profile)
            .unwrap();
        assert!(clone.is_profile);
        assert!(clone.is_clone_profile);
        assert_eq!(clone.profile_group_id, USER_SYSTEM);
        assert_eq!(clone.shares_storage_with_user_id, USER_SYSTEM);
        assert!(clone.media_shared_with_parent);
        assert_eq!(clone.lifecycle, UserStorageResetLifecycleState::Unlocked);
        assert_eq!(clone.unlock_state, UserStorageResetUnlockState::Unlocked);
        assert!(clone.is_user_running);

        let managed = snapshot
            .users
            .iter()
            .find(|user| user.user_id == managed_profile)
            .unwrap();
        assert!(managed.is_profile);
        assert!(!managed.is_clone_profile);
        assert_eq!(managed.shares_storage_with_user_id, -1);
        assert_eq!(managed.lifecycle, UserStorageResetLifecycleState::Unlocking);
        assert_eq!(managed.unlock_state, UserStorageResetUnlockState::Unlocking);
        assert!(managed.is_user_running);

        let shutdown = snapshot
            .users
            .iter()
            .find(|user| user.user_id == secondary_user)
            .unwrap();
        assert_eq!(shutdown.lifecycle, UserStorageResetLifecycleState::Shutdown);
        assert!(!shutdown.is_user_running);
        assert_eq!(
            shutdown.unlock_state,
            UserStorageResetUnlockState::StorageKeyStateRequired
        );

        // Marking removal immediately changes the exact `getUsers()` roster; a caller must use
        // the next source generation and must not replay the stale secondary-user add fact.
        assert_eq!(
            registry
                .begin_remove(
                    secondary_user as i32,
                    USER_SYSTEM,
                    USER_NULL,
                    USER_NULL,
                    false,
                )
                .result,
            REMOVE_RESULT_REMOVED
        );
        let after_removal = build_storage_reset_facts_snapshot(&registry, 62).unwrap();
        assert!(after_removal
            .users
            .iter()
            .all(|user| user.user_id != secondary_user));
        assert_ne!(snapshot, after_removal);

        registry.set_user_state(clone_profile as i32, 99);
        assert!(matches!(
            build_storage_reset_facts_snapshot(&registry, 63),
            Err(UserServiceError::State(_))
        ));

        fs::remove_dir_all(root).unwrap();
    }
}
