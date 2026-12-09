// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 DevicePolicy owner state and its narrow owner-boundary contracts.
//!
//! This crate owns only DevicePolicy's active-admin, device/profile-owner, policy-engine, and
//! persistence state.  Package, User, Account/provisioning, AppOps, ActivityManager/TaskManager,
//! cache publication, and receiver/service delivery remain at their AOSP owners and are injected
//! below as typed DevicePolicy-specific contracts.

#![allow(missing_docs)]

#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(target_os = "android")]
use native_framework::native_intent;

#[cfg(not(native_services_image))]
extern crate self as native_device_policy_state;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod persistence;
mod policy;
mod policy_migration;
mod policy_cache;
mod user_start;
mod registered_user;
mod engine_removal;
mod keyguard;

use native_intent::ComponentName;
use native_monitor_client::{Guard as MonitorGuard, Monitor};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
#[cfg(target_os = "android")]
use native_framework::native_array_map::ArrayMap;
#[cfg(not(target_os = "android"))]
use native_array_map::ArrayMap;

pub use persistence::DevicePolicyStore;
pub use policy_migration::{DevicePolicyMigrationFailure, DevicePolicyMigrationReceiver};
pub use policy_cache::DevicePolicyCache;
pub use user_start::{DevicePolicyUserStartFailure, DevicePolicyUserStartReceiver,
    DevicePolicyUserStartUser};

pub const DEVICE_POLICY_SERVICE: &str = "device_policy";
pub const PER_USER_RANGE: u32 = 100_000;
/// The internal all-users sentinel used by Package's uninstall preflight.
pub const USER_ALL: UserId = -1;
pub const USER_SYSTEM: UserId = 0;
pub const USER_NULL: UserId = -10_000;
/// Android's root UID is a process identity, not an app-id family.
pub const ROOT_UID: u32 = 0;
pub const SHELL_UID: u32 = 2_000;
/// `UserHandle.isSameApp(uid, Process.SYSTEM_UID)` compares this app-id, rather than requiring
/// the literal process UID to be 1000.
pub const SYSTEM_UID: u32 = 1_000;

pub const PERMISSION_MANAGE_DEVICE_ADMINS: &str = "android.permission.MANAGE_DEVICE_ADMINS";
pub const PERMISSION_MANAGE_PROFILE_AND_DEVICE_OWNERS: &str =
    "android.permission.MANAGE_PROFILE_AND_DEVICE_OWNERS";
pub const PERMISSION_INTERACT_ACROSS_USERS_FULL: &str =
    "android.permission.INTERACT_ACROSS_USERS_FULL";
pub const PERMISSION_READ_PHONE_STATE: &str = "android.permission.READ_PHONE_STATE";
pub const PERMISSION_MANAGE_DEVICE_POLICY_CERTIFICATES: &str =
    "android.permission.MANAGE_DEVICE_POLICY_CERTIFICATES";
pub const PERMISSION_MARK_DEVICE_ORGANIZATION_OWNED: &str =
    "android.permission.MARK_DEVICE_ORGANIZATION_OWNED";
pub const PERMISSION_MANAGE_ROLE_HOLDERS: &str = "android.permission.MANAGE_ROLE_HOLDERS";

pub const DELEGATION_APP_RESTRICTIONS: &str = "delegation-app-restrictions";
pub const DELEGATION_CERT_INSTALL: &str = "delegation-cert-install";
pub const FIRST_APPLICATION_UID: u32 = 10_000;
pub const DEVICE_OWNER_TYPE_DEFAULT: i32 = 0;

pub type UserId = i32;

/// The Binder facts captured before any identity clearing scope is entered.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DevicePolicyCaller {
    pub uid: u32,
    pub pid: i32,
}

impl DevicePolicyCaller {
    pub fn user_id(self) -> UserId {
        (self.uid / PER_USER_RANGE) as UserId
    }

    pub fn app_id(self) -> u32 {
        self.uid % PER_USER_RANGE
    }

    fn is_same_app(self, uid: u32) -> bool {
        self.app_id() == uid % PER_USER_RANGE
    }

    fn is_system_or_root(self) -> bool {
        self.app_id() == SYSTEM_UID || self.uid == ROOT_UID
    }

    fn is_adb(self) -> bool {
        self.uid == ROOT_UID || self.uid == SHELL_UID
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DevicePolicyError {
    Security(String),
    IllegalArgument(String),
    IllegalState(String),
    Environment(String),
    /// Original unchecked persistence producer; not a new IllegalStateException.
    PersistenceFailure(native_handler_runtime::CallbackFailure),
}
impl From<String> for DevicePolicyError {
    fn from(error: String) -> Self { Self::Environment(error) }
}

impl fmt::Display for DevicePolicyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Security(message)
            | Self::IllegalArgument(message)
            | Self::IllegalState(message)
            | Self::Environment(message) => formatter.write_str(message),
            Self::PersistenceFailure(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for DevicePolicyError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::PersistenceFailure(error) => Some(error), _ => None }
    }
}

/// The six Bundle value shapes DevicePolicyManager may persist through application
/// restrictions.  A null String/array remains distinct from an absent key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DevicePolicyValue {
    Boolean(bool),
    Integer(i32),
    String(Option<String>),
    StringArray(Option<Vec<Option<String>>>),
    Bundle(DevicePolicyBundle),
    BundleArray(Vec<DevicePolicyBundle>),
}

pub type DevicePolicyBundle = BTreeMap<String, DevicePolicyValue>;

/// Android's `PersistableBundle` value set.  This is deliberately separate from
/// [`DevicePolicyBundle`]: application restrictions allow only the six `Bundle` shapes above,
/// whereas ownership transfer, user-initialization, and trust-agent configuration retain the
/// wider `PersistableBundle` contract.  `Double` stores IEEE-754 bits so the DevicePolicy state
/// remains `Eq` in memory and across Binder transport; XML deliberately follows Android's
/// textual `Double` encoding, including its normal NaN canonicalization on recovery.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DevicePolicyPersistableValue {
    /// A raw null in Android's map XML.  Android does not retain a declared subtype for null.
    Null,
    Boolean(bool),
    Integer(i32),
    Long(i64),
    Double(u64),
    String(String),
    BooleanArray(Vec<bool>),
    IntegerArray(Vec<i32>),
    LongArray(Vec<i64>),
    DoubleArray(Vec<u64>),
    StringArray(Vec<String>),
    PersistableBundle(DevicePolicyPersistableBundle),
}

/// Owner-local representation of `android.os.PersistableBundle`.  The framework's public
/// `PersistableBundle` permits a raw null map key, but DPMS validates every externally supplied
/// key before persistence; this native Binder surface rejects that unaddressable form instead of
/// silently losing it in an owner-local map.
pub type DevicePolicyPersistableBundle = BTreeMap<String, DevicePolicyPersistableValue>;

/// Exact `ActiveAdmin.TrustAgentInfo` record.  It is intentionally not a generic Bundle: the
/// component and its `PersistableBundle` options have distinct Android authority and XML.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePolicyTrustAgent {
    pub component: ComponentName,
    pub options: Option<DevicePolicyPersistableBundle>,
}

/// Values used by the Android 14 DevicePolicyData and ActiveAdmin XML records.  These are
/// deliberately separate from application restrictions: the latter are a public Bundle shape,
/// while these values model DevicePolicy's owner-local persisted policy fields.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DevicePolicyPropertyValue {
    Boolean(bool),
    Integer(i32),
    Long(i64),
    String(Option<String>),
    Strings(Option<Vec<String>>),
    /// The Android 14 persistent-preferred-activity policy value.  It is deliberately distinct
    /// from a flattened String so `ComponentNamePolicySerializer` can retain package/class XML.
    Component(ComponentName),
    Bundle(DevicePolicyBundle),
    Bundles(Vec<DevicePolicyBundle>),
    TrustAgents(Vec<DevicePolicyTrustAgent>),
    PersistableBundle(DevicePolicyPersistableBundle),
}

/// One named Android 14 DevicePolicy property.  A missing value means clear; the name is always
/// validated against the owner-local ActiveAdmin or DevicePolicyData schema before persistence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePolicyProperty {
    pub name: String,
    pub value: Option<DevicePolicyPropertyValue>,
}

/// A collapsed owner-specific mutation for the legacy DevicePolicyManager setter families.  The
/// original Java overloads differ mostly by parent/user plumbing; retaining that plumbing here
/// preserves authority without exporting a method-for-method Java Binder facade.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePolicyAdminPropertyRequest {
    pub admin: ComponentName,
    pub admin_user_id: UserId,
    pub parent: bool,
    pub properties: Vec<DevicePolicyProperty>,
}

/// DevicePolicyData mutation for per-user state which is not held by an individual ActiveAdmin
/// (lock-task, certificate approval, logging timestamps, provisioning state, and similar fields).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePolicyUserPropertyRequest {
    pub admin: ComponentName,
    pub admin_user_id: UserId,
    pub target_user_id: UserId,
    pub properties: Vec<DevicePolicyProperty>,
}

/// A device-owner-only mutation for `OwnersData` records held in `device_owner_2.xml`: system
/// update policy, freeze record, pending OTA state, and legacy protected-package recovery data.
/// Profile-owner records remain separate `profile_owner.xml` owner identity records.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePolicyOwnerPropertyRequest {
    pub admin: ComponentName,
    pub owner_user_id: UserId,
    pub properties: Vec<DevicePolicyProperty>,
}

/// A DevicePolicyEngine mutation.  `identifier` is an Android 14
/// `DevicePolicyIdentifiers` value, optionally parameterized by `key_argument` (for example a
/// package, account type, package/permission pair, or normalized intent filter key).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePolicyEngineRequest {
    pub admin: ComponentName,
    pub admin_user_id: UserId,
    pub target_user_id: UserId,
    pub global: bool,
    pub identifier: String,
    pub key_argument: Option<String>,
    pub value: Option<DevicePolicyPropertyValue>,
}

/// A resolved policy is handed to the original owner only after the DevicePolicy transaction has
/// committed.  It is the native equivalent of `PolicyEnforcerCallbacks`, not a generic event bus.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePolicyResolvedPolicy {
    pub identifier: String,
    pub key_argument: Option<String>,
    pub user_id: UserId,
    pub global: bool,
    pub value: Option<DevicePolicyPropertyValue>,
    /// The resolved source remains a full Android `EnforcingAdmin`, not merely a component:
    /// Role authorities deliberately have no `ComponentName` in AOSP.
    pub enforcing_admin: Option<DevicePolicyEnforcingAdmin>,
}

/// Owner-specific projection of Android 14's `EnforcingAdmin` for the policy-enforcer handoff.
/// It is not a shared package/role record; Package and Role remain the authoritative adapters.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePolicyEnforcingAdmin {
    pub package_name: String,
    pub component: Option<ComponentName>,
    pub user_id: UserId,
    pub authority: DevicePolicyEnforcingAuthority,
}

/// The Android 14 authority family of a DevicePolicy policy setter.  Role values are the exact
/// `role:<role-name>` strings returned by the narrow Role adapter; an empty set represents the
/// AOSP persisted role record before its current holders have been reloaded.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DevicePolicyEnforcingAuthority {
    Enterprise,
    DeviceAdmin,
    /// AOSP's non-role `default` authority, used for a permission-based/unknown policy setter.
    Permission,
    /// A non-role authority set unknown to this API level.  It is retained losslessly so XML
    /// recovery never promotes it into a Role authority.
    Unknown(BTreeSet<String>),
    Role(BTreeSet<String>),
}

/// Package-owned receiver facts resolved while the original Binder identity is still active.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedDeviceAdmin {
    pub uid: u32,
    pub uses_policies: BTreeSet<i32>,
    pub test_only: bool,
    pub supports_transfer_ownership: bool,
    pub receiver_requires_bind_device_admin: bool,
    pub installed_in_internal_storage: bool,
    pub instant_app: bool,
}

/// Failure of the original IPackageManager UID-membership query. Only a real
/// checked RemoteException belongs to DPMS's original catch.
#[derive(Debug)]
pub enum DevicePolicyPackagesForUidFailure {
    /// Original checked RemoteException, retained until the catch consumes it.
    Remote(native_handler_runtime::CallbackFailure),
    /// Original unchecked/opaque failure; never a negative owner decision.
    Original(native_handler_runtime::CallbackFailure),
}

/// Narrow Package/identity adapter. Implementations must not use a DevicePolicy
/// package cache; Package and Permission remain the actual authorities.
pub trait DevicePolicyIdentity: Send + Sync {
    /// Canonical Package-owner validation equivalent to
    /// `FrameworkParsingPackageUtils.validateName(packageName, false, false)`.  DevicePolicy
    /// performs it before a target package can become part of a persisted policy key; this must
    /// not be reimplemented as a local string heuristic.
    fn validate_package_name(&self, package_name: &str) -> Result<(), DevicePolicyError>;

    fn package_belongs_to_uid(
        &self,
        caller: DevicePolicyCaller,
        package_name: &str,
        user_id: UserId,
    ) -> Result<bool, DevicePolicyError>;

    /// Exact system-server `getUidForPackage(packageName, userId)` projection used by
    /// `DevicePolicyManagerInternal.getApplicationRestrictionsPerAdminForUser`.  This lookup is
    /// deliberately independent of the original app's package visibility: DPMS compares the
    /// returned UID with the captured Binder UID itself before deciding whether the caller may
    /// read the per-admin records.  The Package adapter performs only this lookup under its own
    /// scoped cleared identity; it must not replace the captured DevicePolicy caller identity or
    /// return a visibility-filtered answer.
    fn uid_for_package(
        &self,
        package_name: &str,
        user_id: UserId,
    ) -> Result<Option<u32>, DevicePolicyError>;

    /// Exact Package-owner projection used by
    /// `DevicePolicyManagerInternal.isActiveDeviceOwner`.  Android asks Package for every
    /// package currently associated with the complete target UID and compares the current
    /// device-owner package against that set. A null result and checked RemoteException
    /// both mean "not the device owner" at this call site. Other original failures
    /// must remain distinct; the implementation must not substitute
    /// a persisted DevicePolicy admin UID, a user-independent appId, or a caller-visibility
    /// filtered package set.
    fn packages_for_uid(&self, uid: u32)
        -> Result<Option<Vec<String>>, DevicePolicyPackagesForUidFailure>;

    fn has_calling_permission(
        &self,
        caller: DevicePolicyCaller,
        permission: &str,
    ) -> Result<bool, DevicePolicyError>;

    /// The original DPMS Context.checkCallingOrSelfPermission used by the two
    /// nullable owner-component reads. Preserve the actual Permission failure.
    fn check_calling_or_self_permission_original(&self, permission: &str)
        -> Result<bool, native_handler_runtime::CallbackFailure>;

    fn has_permission_for_pid_uid(
        &self,
        permission: &str,
        pid: i32,
        uid: u32,
    ) -> Result<bool, DevicePolicyError>;

    fn package_has_permission(
        &self,
        permission: &str,
        package_name: &str,
        user_id: UserId,
    ) -> Result<bool, DevicePolicyError>;

    /// Real DeviceConfig-backed API-34 permission-check flag sampled on every owner decision.
    fn device_policy_permission_check_enabled(&self) -> Result<bool, DevicePolicyError>;

    /// Live DeviceConfig value for API-34's finance policy-engine migration.  DevicePolicy
    /// samples it at each branch just as the Java service does; it is never snapshotted at boot.
    fn policy_engine_for_finance_enabled(&self) -> Result<bool, DevicePolicyError>;

    /// Stateless projection of the same original static Finance flag. The cache
    /// must not retain this service's unrelated Package/identity ownership roots.
    fn screen_capture_finance_flags(&self) -> Arc<dyn DevicePolicyFinanceFlags>;

    /// Exact resource-and-signing-certificate qualification for the configured default device
    /// policy management role holder.  Package remains authoritative for the certificate check;
    /// DevicePolicy owns only the observer decision which consumes this boolean.
    fn is_default_device_policy_management_role_holder(
        &self,
        package_name: &str,
    ) -> Result<bool, DevicePolicyError>;

    fn is_native_system_server(
        &self,
        caller: DevicePolicyCaller,
    ) -> Result<bool, DevicePolicyError>;

    fn resolve_device_admin(
        &self,
        user_id: UserId,
        component: &ComponentName,
    ) -> Result<Option<ResolvedDeviceAdmin>, DevicePolicyError>;

    /// API-34 `PolicyUpgraderDataProvider.getPlatformSuspendedPackages`.  Package remains the
    /// owner of suspension state; DevicePolicy samples it only while upgrading version 3 to 4
    /// and persists the result on the corresponding owner admin.
    fn platform_suspended_packages(
        &self,
        user_id: UserId,
    ) -> Result<Vec<String>, DevicePolicyError>;
}

/// Narrow User/Account/provisioning adapter.  It deliberately returns decisions and topology,
/// never a copied UserManager data model.
pub trait DevicePolicyUsers: Send + Sync {
    /// Managed profiles from one current UserManager.getUsers() result, in its original order.
    /// Called under the DPMS lock with cleared Binder identity by the subscription-policy getter.
    fn managed_profiles_for_subscription_policy(&self) -> Result<Vec<UserId>, DevicePolicyError>;
    fn user_exists(&self, user_id: UserId) -> Result<bool, DevicePolicyError>;
    fn user_unlocked(&self, user_id: UserId) -> Result<bool, DevicePolicyError>;
    fn is_managed_profile(&self, user_id: UserId) -> Result<bool, DevicePolicyError>;
    fn parent_of(&self, user_id: UserId) -> Result<Option<UserId>, DevicePolicyError>;
    /// Complete API-34 provisioning precondition, including caller kind, Account compatibility,
    /// setup/paired/user topology, headless-system-user support, and the test-only exception.
    fn can_set_device_owner(
        &self,
        user_id: UserId,
        admin: &ComponentName,
        caller_is_adb: bool,
        admin_test_only: bool,
    ) -> Result<bool, DevicePolicyError>;
    fn can_set_profile_owner(
        &self,
        user_id: UserId,
        admin: &ComponentName,
        caller_is_adb: bool,
        admin_test_only: bool,
    ) -> Result<bool, DevicePolicyError>;
    /// Account/provisioning decision used only by the ADB organization-owned-profile path.
    fn can_mark_profile_owner_organization_owned(
        &self,
        user_id: UserId,
        admin: &ComponentName,
    ) -> Result<bool, DevicePolicyError>;
    fn is_valid_user_restriction(&self, restriction: &str) -> Result<bool, DevicePolicyError>;
    fn users_affected_by_global_policy(
        &self,
        user_id: UserId,
    ) -> Result<Vec<UserId>, DevicePolicyError>;
    /// Direct managed profiles that have `INHERIT_DEVICE_POLICY_FROM_PARENT`, matching
    /// `DevicePolicyEngine.applyToInheritableProfiles`.
    fn inheriting_profiles_of(
        &self,
        parent_user_id: UserId,
    ) -> Result<Vec<UserId>, DevicePolicyError>;

    /// API-34's combined `!nonTestNonPrecreatedUsersExist && !hasIncompatibleAccountsOnAnyUser`
    /// qualification.  User/Account own those live facts; DevicePolicy owns when to sample them.
    fn may_bypass_device_policy_management_role_qualification(
        &self,
    ) -> Result<bool, DevicePolicyError>;

    /// Current `UserManager.getUsers()` order used by the financed-device state broadcast fanout.
    fn user_ids_for_financing_state_changed(&self) -> Result<Vec<UserId>, DevicePolicyError>;

    /// Legacy `UserManagerService.getApplicationRestrictions` fallback used only when no
    /// DevicePolicyEngine admin record exists for a package.  The DevicePolicy Binder adapter
    /// calls this under a scoped cleared Binder identity *after* the per-admin caller check;
    /// this adapter must not derive a second policy copy or emit a broadcast.
    fn legacy_application_restrictions(
        &self,
        user_id: UserId,
        package_name: &str,
    ) -> Result<Option<DevicePolicyBundle>, DevicePolicyError>;
}

/// Narrow Role-owner edge used by the API-34 USER_ALL observer and persisted role
/// `EnforcingAdmin` refresh. DPMS never copies role state: callbacks and the one rejection
/// mutation remain on Role's authority and its host-selected main executor.
pub trait DevicePolicyRoles: Send + Sync {
    /// Returns raw Android role names held by `package_name` on `user_id` (without the `role:`
    /// prefix).  An empty result is meaningful and maps to AOSP's `default` role authority.
    fn roles_for_package(
        &self,
        package_name: &str,
        user_id: UserId,
    ) -> Result<BTreeSet<String>, DevicePolicyError>;

    /// RoleManager's ordered holder list.  DPMS observes only the first holder for these API-34
    /// role paths, including the meaningful empty-list case.
    fn role_holders(
        &self,
        role_name: &str,
        user_id: UserId,
    ) -> Result<Vec<String>, DevicePolicyError>;

    /// Post-commit Role-owner mutation used when the DPM role observer rejects a changed holder.
    /// Integration must enqueue Role's completion on the already-selected DPM main executor.
    fn remove_role_holder(
        &self,
        role_name: &str,
        package_name: &str,
        user_id: UserId,
    ) -> Result<(), DevicePolicyError>;
}

/// DPM-owned package-delete preflight edge over User's live all-user inventory and Role's live
/// device-policy-management first-holder projection.  Implementations retain neither result.
pub trait DevicePolicyPackageDeletePreflightSource: Send + Sync {
    fn user_ids_for_package_device_admin(&self) -> Result<Vec<UserId>, DevicePolicyError>;
    fn device_policy_management_first_holder(
        &self,
        user_id: UserId,
    ) -> Result<Option<String>, DevicePolicyError>;
}

/// A persisted owner record.  `device_owner_type` is meaningful only for a device owner.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePolicyOwner {
    pub admin: ComponentName,
    pub user_id: UserId,
    pub name: Option<String>,
    /// Kept in the original `OwnersData.OwnerInfo` record; only the owner-service plumbing may
    /// expose it to the remote bugreport path.
    pub remote_bugreport_uri: Option<String>,
    /// Paired with `remote_bugreport_uri` and persisted atomically with the owner record.
    pub remote_bugreport_hash: Option<String>,
    pub organization_owned: bool,
    pub device_owner_type: i32,
}

/// Typed, owner-local projection of the policy-update receiver contract.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePolicyUpdate {
    pub kind: i32,
    pub result: i32,
    pub user_id: UserId,
    pub target_user_id: UserId,
    pub global: bool,
    /// Complete owner-local engine key, retaining the original PolicyKey argument as well as
    /// its identifier. This is not an encoded broadcast payload.
    pub policy_key: String,
    /// Package-targeted PolicyUpdateReceiver identity. Role enforcing admins have no component,
    /// so this is the authoritative delivery target for both result and changed actions.
    pub admin_package_name: String,
    pub admin: Option<ComponentName>,
}

pub const POLICY_UPDATE_SET_RESULT: i32 = 1;
pub const POLICY_UPDATE_CHANGED_RESULT: i32 = 2;
pub const POLICY_UPDATE_RESULT_POLICY_SET: i32 = 0;
pub const POLICY_UPDATE_RESULT_CONFLICTING_ADMIN_POLICY: i32 = 1;
pub const POLICY_UPDATE_RESULT_POLICY_CLEARED: i32 = 2;
pub const POLICY_UPDATE_RESULT_SUCCESS: i32 = POLICY_UPDATE_RESULT_POLICY_SET;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeviceAdminCommand {
    Enabled,
    PasswordFailed { credential_user: UserId },
    PasswordSucceeded { credential_user: UserId },
    /// Ordered `ACTION_DEVICE_ADMIN_DISABLED`; the delivery owner's result callback must invoke
    /// `completeAdminRemoval` after the receiver finishes, even when no receiver resolves.
    Disable,
    OwnershipTransferComplete,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeviceAdminServiceChange {
    Start,
    Stop,
}

/// The two owner-state broadcasts emitted by DPMS after the corresponding OwnersData commit.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DevicePolicyOwnerChangedKind {
    DeviceOwner,
    ProfileOwner,
}

/// `DeviceAdminServiceController` is keyed by package/user.  Traditional active admins retain a
/// component for receiver delivery, while role and permission enforcing admins intentionally do
/// not; carrying both prevents a fabricated component from entering service lifecycle state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePolicyAdminServiceTarget {
    pub package_name: String,
    pub component: Option<ComponentName>,
}

impl DevicePolicyAdminServiceTarget {
    fn component(component: ComponentName) -> Self {
        Self {
            package_name: component.package_name().to_owned(),
            component: Some(component),
        }
    }

    fn enforcing_admin(admin: &EnforcingAdmin) -> Self {
        Self {
            package_name: admin.package_name.clone(),
            component: admin.component.clone(),
        }
    }
}

/// A committed DevicePolicy effect.  The Binder adapter drains these only under a scoped clean
/// Binder identity, after the corresponding DevicePolicy XML has been committed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePolicyPropertyChange {
    pub admin: Option<ComponentName>,
    pub user_id: UserId,
    pub parent: bool,
    pub properties: Vec<DevicePolicyProperty>,
}

/// A committed DevicePolicy effect.  The Binder adapter drains these only under a scoped clean
/// Binder identity, after the corresponding DevicePolicy XML has been committed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DevicePolicyEffect {
    OwnerMirrors(DevicePolicyOwnerState),
    UserRestrictions {
        user_id: UserId,
        restrictions: BTreeSet<String>,
    },
    ApplicationRestrictions {
        user_id: UserId,
        package_name: String,
        restrictions: Option<DevicePolicyBundle>,
    },
    /// `clearApplicationRestrictions`: User owns the installed-package enumeration and its
    /// existing background Handler; DevicePolicy supplies only the committed target user.
    ClearApplicationRestrictions {
        user_id: UserId,
    },
    /// Each field family is dispatched only to the original Android owner.  This intentionally
    /// avoids a generic property/event bridge across Package, User, KeyChain, LockSettings,
    /// Networking, logging, provisioning, or organization state.
    PasswordAndKeyguard(DevicePolicyPropertyChange),
    CertificateState(DevicePolicyPropertyChange),
    PermissionState(DevicePolicyPropertyChange),
    Logging(DevicePolicyPropertyChange),
    Networking(DevicePolicyPropertyChange),
    PackageAndUser(DevicePolicyPropertyChange),
    NewPackageInstalled {
        user_id: UserId,
        package_name: String,
    },
    ProfileOwnerOrganizationOwned {
        profile_user_id: UserId,
        parent_user_id: UserId,
        enabled: bool,
    },
    Provisioning(DevicePolicyPropertyChange),
    /// Post-unlock provisioning/disclaimer work from `Lifecycle.onUserUnlocked`, distinct from
    /// the earlier `onUserUnlocking` owner-service start edge.
    UserUnlocked {
        user_id: UserId,
    },
    StatusBar(DevicePolicyPropertyChange),
    Organization(DevicePolicyPropertyChange),
    OwnerRecords(DevicePolicyPropertyChange),
    /// Android 14 DevicePolicyEngine result routed to the corresponding
    /// `PolicyEnforcerCallbacks` owner.
    EnginePolicy(DevicePolicyResolvedPolicy),
    AdminCommand {
        command: DeviceAdminCommand,
        admin: ComponentName,
        user_id: UserId,
        transfer_target: Option<ComponentName>,
        /// Present only for `OwnershipTransferComplete`; delivered as the exact Android
        /// `EXTRA_TRANSFER_OWNERSHIP_ADMIN_EXTRAS_BUNDLE` payload.
        transfer_extras: Option<DevicePolicyPersistableBundle>,
    },
    AdminService {
        change: DeviceAdminServiceChange,
        target: DevicePolicyAdminServiceTarget,
        user_id: UserId,
    },
    /// One explicit owner-changed broadcast through ActivityManager's existing queue.  It is
    /// deliberately separate from the Package/User/AMS/ATMS owner mirrors and from the ordered
    /// DeviceAdmin disable command.
    OwnerChangedBroadcast {
        kind: DevicePolicyOwnerChangedKind,
        user_id: UserId,
    },
    /// Deletes the recovery journal only after the incoming owner's transfer-complete command
    /// has been accepted by the real receiver delivery path and before owner-changed is sent.
    FinalizeOwnershipTransfer {
        user_id: UserId,
    },
    /// BackupManager owner handoff.  Owner creation performs the inactive transition through its
    /// pre-commit hook; owner clearing reactivates backup after the owner record has committed.
    BackupServiceActive {
        user_id: UserId,
        active: bool,
    },
    /// Revoke a rejected device-policy-management holder through the original Role authority.
    RemoveRoleHolder {
        role_name: String,
        package_name: String,
        user_id: UserId,
    },
    /// One explicit `ACTION_DEVICE_FINANCING_STATE_CHANGED` package delivery.  The lifecycle
    /// consumer resolves every manifest receiver and applies INCLUDE_BACKGROUND exactly once.
    FinancingStateChanged {
        package_name: String,
        user_id: UserId,
    },
    /// PermissionManager's all-apps FLAG_PERMISSION_POLICY_FIXED clear after owner state commit.
    ClearPermissionPolicyFixedFlags {
        user_id: UserId,
    },
    PolicyUpdate(DevicePolicyUpdate),
    InvalidateCaches {
        user_id: UserId,
    },
    /// Original process-global PropertyInvalidatedCache invalidation after startOwnerService.
    InvalidateAllCaches,
}

/// Snapshot only; Package/AMS/ATMS/AppOps remain the owners of the corresponding mirrors.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DevicePolicyOwnerState {
    pub device_owner: Option<DevicePolicyOwner>,
    pub profile_owners: BTreeMap<UserId, DevicePolicyOwner>,
}

/// PackageManagerInternal's owner-package mirror.  Package remains authoritative for resolving
/// these packages and for all visibility/UID facts.
pub trait DevicePolicyPackageOwnerConsumer: Send + Sync {
    fn set_device_and_profile_owner_packages(
        &self,
        owners: &DevicePolicyOwnerState,
    ) -> Result<(), DevicePolicyError>;
}

/// UserManagerInternal/DeviceStateCache owner-managed flags.  This does not transfer user state
/// into DevicePolicy; it applies only the recovered owner relation to the User authority.
pub trait DevicePolicyUserOwnerConsumer: Send + Sync {
    fn set_device_and_profile_owner_users(
        &self,
        owners: &DevicePolicyOwnerState,
    ) -> Result<(), DevicePolicyError>;
}

/// AMS owner UID mirrors.  The adapter resolves UIDs through Package using the same
/// MATCH_ALL | MATCH_KNOWN_PACKAGES semantics as `Owners`.
pub trait DevicePolicyActivityManagerOwnerConsumer: Send + Sync {
    fn set_device_and_profile_owner_uids(
        &self,
        owners: &DevicePolicyOwnerState,
    ) -> Result<(), DevicePolicyError>;
}

/// ATMS owner UID mirrors, delivered after the normal Owners notification fanout exactly as
/// `pushDeviceOwnerUidToActivityTaskManagerLocked`/`pushProfileOwnerUidsToActivityTaskManagerLocked`.
pub trait DevicePolicyActivityTaskManagerOwnerConsumer: Send + Sync {
    fn set_device_and_profile_owner_uids(
        &self,
        owners: &DevicePolicyOwnerState,
    ) -> Result<(), DevicePolicyError>;
}

/// AppOps owner UID mirror, first activated at `Owners.systemReady` and updated synchronously for
/// later owner changes.  The implementation must use AppOps's existing AMS-owned execution path.
pub trait DevicePolicyAppOpsOwnerConsumer: Send + Sync {
    fn set_device_and_profile_owners(
        &self,
        owners: &DevicePolicyOwnerState,
    ) -> Result<(), DevicePolicyError>;
}

pub trait DevicePolicyUserPolicyConsumer: Send + Sync {
    fn update_user_restrictions(
        &self,
        user_id: UserId,
        restrictions: &BTreeSet<String>,
    ) -> Result<(), DevicePolicyError>;
    /// Commits the backward-compatible effective restriction to the User owner.  User's own
    /// post-commit path enqueues `RestrictionsBroadcast::ApplicationRestrictionsChanged` through
    /// its injected `RestrictionsBroadcastSource`/AMS exactly once when applicable.  DevicePolicy
    /// never imports that source, sends a second broadcast, waits for a receiver, or accepts a
    /// callback from it; this call is only the committed owner-to-User handoff.
    fn update_application_restrictions(
        &self,
        user_id: UserId,
        package_name: &str,
        restrictions: Option<&DevicePolicyBundle>,
    ) -> Result<(), DevicePolicyError>;
    fn clear_application_restrictions(&self, user_id: UserId) -> Result<(), DevicePolicyError>;
    fn set_profile_owner_organization_restrictions(
        &self,
        profile_user_id: UserId,
        parent_user_id: UserId,
        enabled: bool,
    ) -> Result<(), DevicePolicyError>;
}

/// Permission-owner effects emitted only after the corresponding DevicePolicyData commit.
pub trait DevicePolicyPermissionPolicyConsumer: Send + Sync {
    fn apply_permission_state(
        &self,
        change: &DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError>;
    fn clear_permission_policy_fixed_flags(&self, user_id: UserId)
        -> Result<(), DevicePolicyError>;
}

pub trait DevicePolicySecurityPolicyConsumer: Send + Sync {
    fn apply_password_and_keyguard(
        &self,
        change: &DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError>;
    fn apply_certificate_state(
        &self,
        change: &DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError>;
}

pub trait DevicePolicyLoggingPolicyConsumer: Send + Sync {
    fn apply_logging(&self, change: &DevicePolicyPropertyChange) -> Result<(), DevicePolicyError>;
}

pub trait DevicePolicyNetworkingPolicyConsumer: Send + Sync {
    fn apply_networking(
        &self,
        change: &DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError>;
}

pub trait DevicePolicyPackageAndUserPolicyConsumer: Send + Sync {
    fn apply_package_and_user(
        &self,
        change: &DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError>;
    fn on_new_package_installed(
        &self,
        user_id: UserId,
        package_name: &str,
    ) -> Result<(), DevicePolicyError>;
}

pub trait DevicePolicyProvisioningPolicyConsumer: Send + Sync {
    fn apply_provisioning(
        &self,
        change: &DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError>;
    fn apply_organization(
        &self,
        change: &DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError>;
    fn apply_owner_records(
        &self,
        change: &DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError>;
    fn on_user_unlocked(&self, user_id: UserId) -> Result<(), DevicePolicyError>;
}

pub trait DevicePolicyStatusBarPolicyConsumer: Send + Sync {
    fn apply_status_bar(
        &self,
        change: &DevicePolicyPropertyChange,
    ) -> Result<(), DevicePolicyError>;
}

/// Original DevicePolicy static Finance flag access, not another flag cache.
pub trait DevicePolicyFinanceFlags: Send + Sync {
    fn screen_capture_policy_engine_enabled(&self)
        -> Result<bool, native_handler_runtime::CallbackFailure>;
}

pub trait DevicePolicyEnginePolicyConsumer: Send + Sync {
    fn enforce_engine_policy(
        &self,
        policy: &DevicePolicyResolvedPolicy,
    ) -> Result<(), DevicePolicyEnginePolicyFailure>;
}

/// PolicyEnforcerCallbacks may throw an original framework failure as well as
/// the DevicePolicy owner's typed authority failure. Both remain owned to the
/// original caller; the engine does not replace either with formatted text.
pub type DevicePolicyEnginePolicyFailure = Box<dyn std::error::Error + Send + Sync>;

pub trait DevicePolicyAdminLifecycleConsumer: Send + Sync {
    /// `DeviceAdminCommand::Disable` is ordered delivery.  The delivery owner must invoke the
    /// internal completion endpoint after its result callback (including the no-receiver case);
    /// DevicePolicy retains `removing_admins` until that exact edge arrives.
    fn dispatch_admin_command(
        &self,
        command: DeviceAdminCommand,
        admin: &ComponentName,
        user_id: UserId,
        transfer_target: Option<&ComponentName>,
        transfer_extras: Option<&DevicePolicyPersistableBundle>,
    ) -> Result<(), DevicePolicyError>;
    fn change_device_admin_service(
        &self,
        change: DeviceAdminServiceChange,
        target: &DevicePolicyAdminServiceTarget,
        user_id: UserId,
    ) -> Result<(), DevicePolicyError>;
    fn dispatch_financing_state_changed(
        &self,
        package_name: &str,
        user_id: UserId,
    ) -> Result<(), DevicePolicyError>;
}

/// D03's sole BroadcastQueue consumer for owner-record changes.  DevicePolicy chooses the typed
/// action and committed target user; receiver resolution and process delivery remain in AMS.
pub trait DevicePolicyOwnerChangedBroadcastConsumer: Send + Sync {
    fn dispatch_owner_changed(
        &self,
        kind: DevicePolicyOwnerChangedKind,
        user_id: UserId,
    ) -> Result<(), DevicePolicyError>;
}

pub trait DevicePolicyPolicyUpdateConsumer: Send + Sync {
    fn publish_policy_update(&self, update: &DevicePolicyUpdate) -> Result<(), DevicePolicyError>;
}

pub trait DevicePolicyCacheConsumer: Send + Sync {
    fn invalidate_all_device_policy_caches(&self)
        -> Result<(), native_handler_runtime::CallbackFailure>;
    fn invalidate_device_policy_caches(&self, user_id: UserId)
        -> Result<(), native_handler_runtime::CallbackFailure>;
}

#[derive(Clone, Debug)]
pub struct DevicePolicyTransaction<T> {
    pub value: T,
    pub effects: Vec<DevicePolicyEffect>,
}

/// Non-fatal boot recovery diagnostics.  Android continues with the remaining authoritative
/// records when one XML file is absent or malformed, rather than manufacturing an owner.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct DevicePolicyLoadReport {
    pub recovered_files: Vec<String>,
}

/// DevicePolicy-owned facts synchronously frozen by `loadAdminDataAsync` before handing the
/// values to UsageStats and NetworkPolicy on SystemServerInitThreadPool.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePolicyBootAdminData {
    pub user_id: UserId,
    /// `None` is Java's null set when the user has no active legacy admins.
    pub active_admin_packages: Option<BTreeSet<String>>,
    /// This set is always non-null and comes only from the device/profile owner for this user.
    pub metered_restricted_packages: BTreeSet<String>,
}

impl<T> DevicePolicyTransaction<T> {
    fn new(value: T, effects: Vec<DevicePolicyEffect>) -> Self {
        Self { value, effects }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct DevicePolicyData {
    pub(crate) user_id: UserId,
    pub(crate) admins: BTreeMap<ComponentName, ActiveAdmin>,
    pub(crate) admin_order: Vec<ComponentName>,
    pub(crate) removing_admins: BTreeSet<ComponentName>,
    pub(crate) permission_based_admin: Option<ActiveAdmin>,
    pub(crate) restrictions_provider: Option<ComponentName>,
    pub(crate) delegations: ArrayMap<String, BTreeSet<String>>,
    pub(crate) user_setup_complete: bool,
    pub(crate) paired: bool,
    pub(crate) provisioning_state: i32,
    pub(crate) permission_policy: i32,
    pub(crate) affiliation_ids: BTreeSet<String>,
    pub(crate) apps_suspended: bool,
    pub(crate) password_owner: i32,
    pub(crate) failed_password_attempts: i32,
    pub(crate) secondary_lockscreen_enabled: bool,
    /// DevicePolicyData.mLastMaximumTimeToLock is a process cache, never an XML field.
    pub(crate) last_maximum_time_to_lock: i64,
    /// The remaining Android 14 DevicePolicyData fields keyed by their AOSP XML tag.  Structural
    /// state above stays explicit because it participates in owner/permission invariants.
    pub(crate) properties: BTreeMap<String, DevicePolicyPropertyValue>,
}

impl Default for DevicePolicyData {
    fn default() -> Self {
        Self {
            user_id: USER_SYSTEM,
            admins: BTreeMap::new(),
            admin_order: Vec::new(),
            removing_admins: BTreeSet::new(),
            permission_based_admin: None,
            restrictions_provider: None,
            delegations: ArrayMap::new(),
            user_setup_complete: false,
            paired: false,
            provisioning_state: 0,
            permission_policy: 0,
            affiliation_ids: BTreeSet::new(),
            apps_suspended: false,
            password_owner: -1,
            failed_password_attempts: 0,
            secondary_lockscreen_enabled: false,
            last_maximum_time_to_lock: -1,
            properties: BTreeMap::new(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ActiveAdmin {
    pub(crate) component: ComponentName,
    pub(crate) uid: u32,
    pub(crate) uses_policies: BTreeSet<i32>,
    pub(crate) test_only: bool,
    pub(crate) supports_transfer_ownership: bool,
    pub(crate) permission_based: bool,
    pub(crate) parent: Option<Box<ActiveAdmin>>,
    /// Android 14 ActiveAdmin fields keyed by their exact AOSP XML tag.  Values are typed and
    /// schema-validated in `policy`, so this is not an untyped XML extension bag.
    pub(crate) properties: BTreeMap<String, DevicePolicyPropertyValue>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct OwnersData {
    pub(crate) device_owner: Option<DevicePolicyOwner>,
    pub(crate) profile_owners: BTreeMap<UserId, DevicePolicyOwner>,
    pub(crate) device_owner_types: BTreeMap<String, i32>,
    pub(crate) migrated_to_policy_engine: bool,
    /// Device-owner XML fields outside the owner records themselves (system update policy, freeze
    /// record, pending OTA info, protected packages, and resource/version metadata).
    pub(crate) properties: BTreeMap<String, DevicePolicyPropertyValue>,
}

#[derive(Clone, Debug)]
pub(crate) struct EnforcingAdmin {
    pub(crate) package_name: String,
    /// Role authority records have no component in Android's persisted XML.
    pub(crate) component: Option<ComponentName>,
    pub(crate) user_id: UserId,
    pub(crate) authority: EnforcingAuthority,
}

pub(crate) type EnforcingAuthority = DevicePolicyEnforcingAuthority;

impl EnforcingAdmin {
    fn public_record(&self) -> DevicePolicyEnforcingAdmin {
        DevicePolicyEnforcingAdmin {
            package_name: self.package_name.clone(),
            component: self.component.clone(),
            user_id: self.user_id,
            authority: self.authority.clone(),
        }
    }

    fn is_role_authority(&self) -> bool {
        matches!(&self.authority, EnforcingAuthority::Role(_))
    }
}

/// Android treats any role authority for the same package/user as the same enforcing identity:
/// roles can change between calls and are deliberately not persisted.  Non-role records retain
/// their exact component and authority set identity.
impl PartialEq for EnforcingAdmin {
    fn eq(&self, other: &Self) -> bool {
        self.package_name == other.package_name
            && self.component == other.component
            && self.user_id == other.user_id
            && match (&self.authority, &other.authority) {
                (EnforcingAuthority::Role(_), EnforcingAuthority::Role(_)) => true,
                (left, right) => left == right,
            }
    }
}

impl Eq for EnforcingAdmin {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum EnginePolicyValue {
    Property(DevicePolicyPropertyValue),
    /// `PolicyState` can persist an enforcing admin without a policy-value entry.  Android keeps
    /// that nullable map value through XML recovery, so native state must not manufacture a
    /// default scalar for it.
    None,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct AdminPolicy {
    pub(crate) admin: EnforcingAdmin,
    pub(crate) value: EnginePolicyValue,
}

/// Insertion order is semantically significant.  Updating an entry removes then appends it like
/// Android's `LinkedHashMap` in `PolicyState.addPolicy`.
#[derive(Clone, Debug, Default)]
pub(crate) struct PolicyState {
    pub(crate) policies: Vec<AdminPolicy>,
    /// Android's `PolicyState.mCurrentResolvedPolicy`, persisted in `resolved-value-entry`.
    /// Non-coexistable definitions intentionally keep this absent and are enforced directly by
    /// their setter, matching `setNonCoexistableLocalPolicyLocked`.
    pub(crate) resolved: Option<EnginePolicyValue>,
    pub(crate) non_coexistable: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct DevicePolicyEngineState {
    pub(crate) local: BTreeMap<UserId, BTreeMap<String, PolicyState>>,
    pub(crate) global: BTreeMap<String, PolicyState>,
    /// Mirrors `DevicePolicyEngine.mEnforcingAdmins`, which owns non-DPC service lifetime and
    /// role-change cleanup independently of the policy maps.
    pub(crate) enforcing_admins: BTreeMap<UserId, Vec<EnforcingAdmin>>,
}

#[derive(Clone, Debug)]
pub(crate) struct TransferMetadata {
    pub(crate) user_id: UserId,
    pub(crate) source: ComponentName,
    pub(crate) target: ComponentName,
    pub(crate) device_owner: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct AuthorityState {
    pub(crate) users: BTreeMap<UserId, DevicePolicyData>,
    pub(crate) owners: OwnersData,
    pub(crate) engine: DevicePolicyEngineState,
    pub(crate) transfer: Option<TransferMetadata>,
}

/// DPMS's one reentrant logical lock. The Mutex below protects Rust field borrowing only.
pub struct DevicePolicyAuthority {
    monitor: Monitor,
    state: Mutex<AuthorityState>,
    store: DevicePolicyStore,
    identity: Arc<dyn DevicePolicyIdentity>,
    users: Arc<dyn DevicePolicyUsers>,
    roles: Arc<dyn DevicePolicyRoles>,
    package_delete_preflight: Arc<dyn DevicePolicyPackageDeletePreflightSource>,
    policy_cache: Arc<DevicePolicyCache>,
    state_cache: registered_user::DeviceStateCache,
}

struct DevicePolicyStateGuard<'a> {
    // Field release must precede exit from the original monitor.
    fields: MutexGuard<'a, AuthorityState>,
    _monitor: MonitorGuard<'a>,
}
impl std::ops::Deref for DevicePolicyStateGuard<'_> {
    type Target = AuthorityState;
    fn deref(&self) -> &Self::Target { &self.fields }
}
impl std::ops::DerefMut for DevicePolicyStateGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.fields }
}
fn lock_state(authority: &DevicePolicyAuthority) -> DevicePolicyStateGuard<'_> {
    let monitor = authority.monitor.enter();
    let fields = authority.state.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    DevicePolicyStateGuard { fields, _monitor: monitor }
}

impl DevicePolicyAuthority {
    pub(crate) fn permitted_accessibility_packages(
        &self, profiles: impl FnOnce() -> Result<Vec<UserId>, native_handler_runtime::CallbackFailure>,
    ) -> Result<Option<Vec<String>>, native_handler_runtime::CallbackFailure> {
        if !self.identity.check_calling_or_self_permission_original("android.permission.MANAGE_USERS")?
            && !self.identity.check_calling_or_self_permission_original("android.permission.QUERY_ADMIN_POLICY")? {
            return Err(native_throwable_sdk::security_message(Some(
                &"Calling identity is not authorized".to_utf16_vec())));
        }
        let _monitor = self.monitor.enter();
        let profiles = profiles()?;
        let state = lock_state(self);
        let mut permitted: Option<Vec<String>> = None;
        for user in profiles {
            let Some(data) = state.users.get(&user) else { continue; };
            for admin in data.admin_order.iter().filter_map(|name| data.admins.get(name)) {
                match admin.properties.get("permitted-accessiblity-services") {
                    Some(DevicePolicyPropertyValue::Strings(Some(packages))) => match &mut permitted {
                        Some(list) => list.retain(|package| packages.contains(package)),
                        None => permitted = Some(packages.clone()),
                    },
                    Some(DevicePolicyPropertyValue::Strings(None)) | None => (),
                    Some(_) => return Err(native_handler_runtime::CallbackFailure::new(
                        std::io::Error::other("Invalid DevicePolicy accessibility package list"))),
                }
            }
        }
        Ok(permitted)
    }

    /// LocalService's original getLockObject monitor. Rust field-list borrows
    /// are short and are released before any foreign callback.
    pub fn with_local_widget_listener_lock<T>(&self, operation: impl FnOnce() -> T) -> T {
        let _monitor = self.monitor.enter(); operation()
    }
    /// Widget consumes the original non-escaping get-list/contains pair.
    /// Look at the SAME Owners/admin property list, without cloning it into a
    /// Widget cache or treating unknown positive state as an empty policy.
    pub fn cross_profile_widget_provider_contains(&self, user: UserId, package: &str)
        -> Result<bool, DevicePolicyError> {
        let state = lock_state(self);
        let Some(owner) = state.owners.profile_owners.get(&user) else { return Ok(false); };
        let data = state.users.get(&user).ok_or_else(|| DevicePolicyError::Environment(
            "DPMS profile owner exists without its recovered actual DevicePolicyData".to_owned()))?;
        let Some(admin) = data.admins.get(&owner.admin) else { return Ok(false); };
        match admin.properties.get("cross-profile-widget-providers") {
            None | Some(DevicePolicyPropertyValue::Strings(None)) => Ok(false),
            Some(DevicePolicyPropertyValue::Strings(Some(providers))) =>
                Ok(providers.iter().any(|provider| provider == package)),
            Some(_) => Err(DevicePolicyError::Environment(
                "DPMS cross-profile widget list has an unpaired actual property type".to_owned())),
        }
    }
    /// API-34 getManagedSubscriptionsPolicy: no caller permission/user filter. Select the first
    /// organization-owned managed profile under the owner lock, using User's live ordered query.
    pub fn managed_subscriptions_policy(&self) -> Result<i32, DevicePolicyError> {
        let _monitor = self.monitor.enter();
        let policy = {
            let _identity = native_binder_process::BinderCallingIdentity::clear();
            let mut selected = None;
            for user in self.users.managed_profiles_for_subscription_policy()? {
                let state = lock_state(self);
                let Some(owner) = state.owners.profile_owners.get(&user) else { continue; };
                if !owner.organization_owned { continue; }
                selected = state.users.get(&user).and_then(|data| data.admins.get(&owner.admin))
                    .filter(|admin| admin.component == owner.admin)
                    .and_then(|admin| admin.properties.get("managed_subscriptions_policy")).cloned();
                // Missing ActiveAdmin/policy on the first matching owner does not select a later one.
                break;
            }
            selected
        };
        match policy {
            None => Ok(0), // TYPE_ALL_PERSONAL_SUBSCRIPTIONS
            Some(DevicePolicyPropertyValue::Bundle(bundle)) => match bundle.get("policy_type") {
                Some(DevicePolicyValue::Integer(value @ (0 | 1))) => Ok(*value),
                _ => Err(DevicePolicyError::IllegalArgument("Invalid policy type".to_owned())),
            },
            _ => Err(DevicePolicyError::IllegalArgument("Invalid policy type".to_owned())),
        }
    }

    pub fn new(
        store: DevicePolicyStore,
        identity: Arc<dyn DevicePolicyIdentity>,
        users: Arc<dyn DevicePolicyUsers>,
        roles: Arc<dyn DevicePolicyRoles>,
        package_delete_preflight: Arc<dyn DevicePolicyPackageDeletePreflightSource>,
    ) -> Self {
        Self {
            monitor: Monitor::new(),
            state: Mutex::new(AuthorityState::default()),
            store,
            identity: Arc::clone(&identity),
            users,
            roles,
            package_delete_preflight,
            policy_cache: Arc::new(DevicePolicyCache::new(identity.screen_capture_finance_flags())),
            state_cache: registered_user::DeviceStateCache::default(),
        }
    }

    /// Process-local DPMS owner-state fact used by `DevicePolicyManagerInternal` consumers.
    /// The caller owns the AOSP clean-identity scope; this method neither performs a Binder
    /// permission check nor publishes a second owner snapshot.
    pub fn profile_owner_component_for_local_service(
        &self,
        user_id: UserId,
    ) -> Option<ComponentName> {
        lock_state(self)
            .owners
            .profile_owners
            .get(&user_id)
            .map(|owner| owner.admin.clone())
    }

    /// The exact owner-state decision behind
    /// `DevicePolicyManagerInternal.getProfileOwnerOrDeviceOwnerSupervisionComponent`.
    ///
    /// The caller supplies DPMS's constructor-sampled device-admin feature, current observed
    /// `DevicePolicyConstants` bit, and the same live Context Resources reads. Resource reads
    /// occur only for non-null candidates and while the DPMS monitor is held, matching the
    /// original PO-first/DO-second normal branch and DO-first/PO-second test-admin branch.
    pub fn supervision_component_for_local_service<F, G, E>(
        &self,
        user_id: UserId,
        has_device_admin_feature: bool,
        use_test_admin: bool,
        mut default_component: F,
        mut system_supervision_package: G,
    ) -> Result<Option<ComponentName>, E>
    where
        F: FnMut() -> Result<String, E>,
        G: FnMut() -> Result<String, E>,
    {
        if !has_device_admin_feature {
            return Ok(None);
        }
        let _monitor = self.monitor.enter();
        let (device_owner, profile_owner) = {
            let state = lock_state(self);
            let device_owner = state.owners.device_owner.as_ref().map(|owner| owner.admin.clone());
            let profile_owner = state.owners.profile_owners.get(&user_id)
                .map(|owner| owner.admin.clone());
        if use_test_admin {
            let is_test_only = |component: &Option<ComponentName>| component.as_ref()
                .and_then(|component| state.users.get(&user_id)
                    .and_then(|data| data.admins.get(component)))
                .map_or(false, |admin| admin.test_only);
            if is_test_only(&device_owner) {
                return Ok(device_owner);
            }
            if is_test_only(&profile_owner) {
                return Ok(profile_owner);
            }
        }
            (device_owner, profile_owner)
        };
        let mut is_configured_supervision = |component: &Option<ComponentName>|
            -> Result<bool, E> {
            let Some(component) = component else { return Ok(false); };
            if ComponentName::unflatten(&default_component()?)
                .as_ref().map_or(false, |configured| configured == component) {
                return Ok(true);
            }
            Ok(component.package_name() == system_supervision_package()?)
        };
        if is_configured_supervision(&profile_owner)? {
            return Ok(profile_owner);
        }
        if is_configured_supervision(&device_owner)? {
            return Ok(device_owner);
        }
        Ok(None)
    }

    /// Whether any profile-owner record is present in the one recovered DPMS authority.
    pub fn has_profile_owner_for_local_service(&self) -> bool {
        !lock_state(self).owners.profile_owners.is_empty()
    }

    /// Loads persisted state without inventing replacement owners.  An interrupted ownership
    /// transfer is reverted before the authority is published, exactly as DPMS does at boot.
    pub fn load_at_boot(
        &self,
        known_users: &[UserId],
    ) -> Result<DevicePolicyTransaction<DevicePolicyLoadReport>, DevicePolicyError> {
        let mut upgrade_report = self.store.upgrade_policy(known_users, |user_id| {
            self.identity.platform_suspended_packages(user_id)
        })?;
        let (mut loaded, mut report) = self.store.load(known_users)?;
        upgrade_report.append(&mut report.recovered_files);
        report.recovered_files = upgrade_report;
        let reconciled_admins = self.reconcile_loaded_admins(&mut loaded, &mut report)?;
        self.reload_role_authorities(&mut loaded)?;
        // PolicyState's resolved value and mEnforcingAdmins are independent persisted
        // records. Loading must not resolve policies or synthesize missing admin entries.

        let mut effects = Vec::new();
        let mut repaired_transfer_user = None;
        if let Some(transfer) = loaded.transfer.clone() {
            revert_interrupted_transfer(&mut loaded, &transfer);
            loaded.transfer = None;
            repaired_transfer_user = Some(transfer.user_id);
            effects.push(DevicePolicyEffect::AdminService {
                change: DeviceAdminServiceChange::Start,
                target: DevicePolicyAdminServiceTarget::component(transfer.source),
                user_id: transfer.user_id,
            });
        }
        if reconciled_admins || repaired_transfer_user.is_some() {
            self.store.save(&loaded)?;
        }
        if let Some(user_id) = repaired_transfer_user {
            self.store.delete_transfer_bundle(user_id)?;
        }
        // `Owners.load()` immediately publishes Package/AMS/ATMS mirrors.  AppOps receives the
        // same snapshot from `Owners.systemReady`; the production dispatcher retains that phase
        // distinction while using this one recovered record as the source for both fanouts.
        effects.insert(
            0,
            DevicePolicyEffect::OwnerMirrors(owner_snapshot(&loaded.owners)),
        );
        // API 34's constructor calls `loadOwners()`, not `handleStartUser()` and not
        // `pushUserRestrictions()`.  Per-user DevicePolicyData is read lazily and its User-owned
        // effects begin from `onLockSettingsReady()`/the SystemService user lifecycle.  Keeping
        // the recovered records in this authority is harmless, but publishing their effects here
        // would manufacture constructor-time User dependencies and reorder an observable
        // restriction callback ahead of phase 480.
        // `DevicePolicyEngine.load()` re-applies every persisted resolved policy before DPMS is
        // published.  Replay only after all XML has recovered into one coherent authority state.
        effects.extend(engine_reapply_effects(&loaded));
        // DevicePolicyEngine.load() does not start admin services. Those effects belong to
        // handleStartUser/updateDeviceAdminsServicesForUser and later policy mutations, whose
        // existing paths retain them; restoring enforcing-admin records is not a user start.
        *lock_state(self) = loaded;
        Ok(DevicePolicyTransaction::new(report, effects))
    }

    fn reconcile_loaded_admins(
        &self,
        state: &mut AuthorityState,
        report: &mut DevicePolicyLoadReport,
    ) -> Result<bool, DevicePolicyError> {
        let owners = state.owners.clone();
        let mut changed = false;
        for (user_id, data) in &mut state.users {
            let persisted = data.admin_order.clone();
            for component in persisted {
                match self.identity.resolve_device_admin(*user_id, &component)? {
                    Some(resolved) if valid_admin_receiver(&resolved) => {
                        if let Some(admin) = data.admins.get_mut(&component) {
                            // AOSP retains stored declared policies for a legacy device admin,
                            // preventing an APK update from silently gaining new authority.
                            changed |= admin.uid != resolved.uid
                                || admin.test_only != resolved.test_only
                                || admin.supports_transfer_ownership
                                    != resolved.supports_transfer_ownership;
                            admin.uid = resolved.uid;
                            if is_owner_component(&owners, *user_id, &component) {
                                changed |= admin.uses_policies != resolved.uses_policies;
                                admin.uses_policies = resolved.uses_policies;
                            }
                            admin.test_only = resolved.test_only;
                            admin.supports_transfer_ownership =
                                resolved.supports_transfer_ownership;
                        }
                    }
                    _ => {
                        changed = true;
                        data.admins.remove(&component);
                        data.admin_order.retain(|candidate| candidate != &component);
                        data.removing_admins.remove(&component);
                        report.recovered_files.push(format!(
                            "dropped unavailable device admin {} for user {}",
                            component.flatten_to_string(),
                            user_id
                        ));
                    }
                }
            }
        }
        Ok(changed)
    }

    /// Mirrors `EnforcingAdmin.reloadRoleAuthorities`: role XML intentionally saves only package
    /// and user, so the Role owner is consulted during recovery rather than treating a stale
    /// persisted role as an authority grant.
    fn reload_role_authorities(&self, state: &mut AuthorityState) -> Result<(), DevicePolicyError> {
        let mut identities = BTreeSet::<(String, UserId)>::new();
        for policy in state.engine.global.values().chain(
            state
                .engine
                .local
                .values()
                .flat_map(|policies| policies.values()),
        ) {
            for entry in &policy.policies {
                if entry.admin.is_role_authority() {
                    identities.insert((entry.admin.package_name.clone(), entry.admin.user_id));
                }
            }
        }
        for admins in state.engine.enforcing_admins.values() {
            for admin in admins {
                if admin.is_role_authority() {
                    identities.insert((admin.package_name.clone(), admin.user_id));
                }
            }
        }
        for (package_name, user_id) in identities {
            let authorities = self
                .roles
                .roles_for_package(&package_name, user_id)?
                .into_iter()
                .map(|role| {
                    if role.starts_with("role:") {
                        role
                    } else {
                        format!("role:{role}")
                    }
                })
                .collect::<BTreeSet<_>>();
            refresh_role_authority_in_state(state, &package_name, user_id, &authorities);
        }
        Ok(())
    }

    fn transact<T>(
        &self,
        operation: impl FnOnce(
            &mut AuthorityState,
        ) -> Result<(T, Vec<DevicePolicyEffect>), DevicePolicyError>,
    ) -> Result<DevicePolicyTransaction<T>, DevicePolicyError> {
        let mut current = lock_state(self);
        let mut candidate = current.clone();
        let (value, effects) = operation(&mut candidate)?;
        self.store.save(&candidate)?;
        *current = candidate;
        Ok(DevicePolicyTransaction::new(value, effects))
    }

    fn require_permission(
        &self,
        caller: DevicePolicyCaller,
        permission: &str,
    ) -> Result<(), DevicePolicyError> {
        if self.identity.has_calling_permission(caller, permission)? {
            Ok(())
        } else {
            Err(DevicePolicyError::Security(format!(
                "uid {} requires {permission}",
                caller.uid
            )))
        }
    }

    fn require_internal(&self, caller: DevicePolicyCaller) -> Result<(), DevicePolicyError> {
        if self.identity.is_native_system_server(caller)? {
            Ok(())
        } else {
            Err(DevicePolicyError::Security(
                "DevicePolicy internal lifecycle endpoint requires native system_server".to_owned(),
            ))
        }
    }

    /// Host-facing guard for internal Binder transactions and direct owner injection.  It exposes
    /// no DevicePolicy state and keeps the system-server identity check in the authority owner.
    pub fn enforce_internal_caller(
        &self,
        caller: DevicePolicyCaller,
    ) -> Result<(), DevicePolicyError> {
        self.require_internal(caller)
    }

    fn require_cross_user(
        &self,
        caller: DevicePolicyCaller,
        target_user: UserId,
    ) -> Result<(), DevicePolicyError> {
        if caller.user_id() == target_user {
            return Ok(());
        }
        self.require_permission(caller, PERMISSION_INTERACT_ACROSS_USERS_FULL)
    }

    fn require_existing_user(&self, user_id: UserId) -> Result<(), DevicePolicyError> {
        if self.users.user_exists(user_id)? {
            Ok(())
        } else {
            Err(DevicePolicyError::IllegalArgument(format!(
                "unknown user {user_id}"
            )))
        }
    }

    fn require_component_caller(
        &self,
        caller: DevicePolicyCaller,
        component: &ComponentName,
        user_id: UserId,
    ) -> Result<(), DevicePolicyError> {
        self.require_cross_user(caller, user_id)?;
        if self
            .identity
            .package_belongs_to_uid(caller, component.package_name(), user_id)?
        {
            Ok(())
        } else {
            Err(DevicePolicyError::Security(format!(
                "uid {} does not own {} on user {user_id}",
                caller.uid,
                component.package_name()
            )))
        }
    }

    /// Android `setActiveAdmin`: privileged, cross-user checked, receiver metadata verified, and
    /// persisted before the enabled receiver is scheduled.
    pub fn set_active_admin(
        &self,
        caller: DevicePolicyCaller,
        component: ComponentName,
        user_id: UserId,
        refreshing: bool,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        self.require_permission(caller, PERMISSION_MANAGE_DEVICE_ADMINS)?;
        self.require_cross_user(caller, user_id)?;
        self.require_existing_user(user_id)?;
        let resolved = self
            .identity
            .resolve_device_admin(user_id, &component)?
            .ok_or_else(|| {
                DevicePolicyError::IllegalArgument(format!(
                    "{} is not an installed device-admin receiver",
                    component.flatten_to_string()
                ))
            })?;
        if !valid_admin_receiver(&resolved) {
            return Err(DevicePolicyError::Security(format!(
                "{} is not a valid BIND_DEVICE_ADMIN internal receiver",
                component.flatten_to_string()
            )));
        }
        self.transact(move |state| {
            let data = user_data_mut(state, user_id);
            if data.removing_admins.contains(&component) {
                return Err(DevicePolicyError::IllegalArgument(
                    "cannot activate an admin while its removal is pending".to_owned(),
                ));
            }
            let existing_test_only = data.admins.get(&component).map(|admin| admin.test_only);
            let existing = existing_test_only.is_some();
            if existing && !refreshing {
                return Err(DevicePolicyError::IllegalArgument(format!(
                    "{} is already active for user {user_id}",
                    component.flatten_to_string()
                )));
            }
            let admin = ActiveAdmin {
                component: component.clone(),
                uid: resolved.uid,
                uses_policies: resolved.uses_policies,
                // Refresh replaces ActiveAdmin policy state but API 34 preserves the original
                // test-only bit so a later APK update cannot gain force-removal authority.
                test_only: existing_test_only.unwrap_or(resolved.test_only),
                supports_transfer_ownership: resolved.supports_transfer_ownership,
                permission_based: false,
                parent: None,
                properties: BTreeMap::new(),
            };
            data.admins.insert(component.clone(), admin);
            if !existing {
                data.admin_order.push(component.clone());
            }
            Ok((
                (),
                vec![
                    DevicePolicyEffect::AdminCommand {
                        command: DeviceAdminCommand::Enabled,
                        admin: component.clone(),
                        user_id,
                        transfer_target: None,
                        transfer_extras: None,
                    },
                    DevicePolicyEffect::InvalidateCaches { user_id },
                ],
            ))
        })
    }

    /// `removeActiveAdmin` is intentionally asynchronous.  The component remains in the
    /// removing set until the injected receiver lifecycle invokes `complete_admin_removal`.
    pub fn remove_active_admin(
        &self,
        caller: DevicePolicyCaller,
        component: ComponentName,
        user_id: UserId,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        self.require_existing_user(user_id)?;
        let own_component =
            self.identity
                .package_belongs_to_uid(caller, component.package_name(), user_id)?;
        let manage_admins = self
            .identity
            .has_calling_permission(caller, PERMISSION_MANAGE_DEVICE_ADMINS)?;
        if !own_component && !manage_admins {
            return Err(DevicePolicyError::Security(
                "removing another app's device admin requires MANAGE_DEVICE_ADMINS".to_owned(),
            ));
        }
        self.require_cross_user(caller, user_id)?;
        if !self.users.user_unlocked(user_id)? {
            return Err(DevicePolicyError::IllegalState(format!(
                "user {user_id} must be unlocked before removing a device admin"
            )));
        }
        self.transact(move |state| {
            if is_owner_component(&state.owners, user_id, &component) {
                // API 34 logs and returns without scheduling the disable receiver; callers must
                // use the dedicated owner-clear path.
                return Ok(((), Vec::new()));
            }
            let data = user_data_mut(state, user_id);
            if !data.admins.contains_key(&component) {
                return Ok(((), Vec::new()));
            }
            if !data.removing_admins.insert(component.clone()) {
                return Ok(((), Vec::new()));
            }
            // DPMS enqueues the ordered disabled receiver first, then synchronously removes the
            // enterprise EnforcingAdmin's engine policies before the public call returns.  The
            // ActiveAdmin record itself remains until the ordered receiver completion edge.
            let mut effects = vec![DevicePolicyEffect::AdminCommand {
                command: DeviceAdminCommand::Disable,
                admin: component.clone(),
                user_id,
                transfer_target: None,
                transfer_extras: None,
            }];
            effects.extend(remove_enforcing_admin_policies(
                state,
                &enterprise_admin(component, user_id),
            ));
            Ok(((), effects))
        })
    }

    /// Internal completion from the real DeviceAdmin receiver lifecycle.  An arbitrary app cannot
    /// force the final deletion by calling this endpoint because the Binder caller is rechecked.
    pub fn complete_admin_removal(
        &self,
        caller: DevicePolicyCaller,
        component: ComponentName,
        user_id: UserId,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        self.require_internal(caller)?;
        self.transact(move |state| {
            let marked = state
                .users
                .get(&user_id)
                .map(|data| data.removing_admins.contains(&component))
                .unwrap_or(false);
            if !marked {
                return Ok(((), Vec::new()));
            }
            // The ordered ACTION_DEVICE_ADMIN_DISABLED receiver has already completed.  Final
            // artifact removal has no second DeviceAdmin broadcast in API 34.
            Ok(((), remove_admin_artifacts(state, user_id, &component)))
        })
    }

    pub fn is_admin_active(
        &self,
        caller: DevicePolicyCaller,
        component: &ComponentName,
        user_id: UserId,
    ) -> Result<bool, DevicePolicyError> {
        self.require_cross_user(caller, user_id)?;
        Ok(lock_state(self)
            .users
            .get(&user_id)
            .map(|data| data.admins.contains_key(component))
            .unwrap_or(false))
    }

    /// Process-local `PackageManagerService.isPackageDeviceAdmin` decision used before an
    /// uninstall mutates Package state.
    ///
    /// The caller is the native system-server host, not the app requesting deletion.  For
    /// `USER_ALL`, the user set comes from User's live `getUserIds()` authority rather than DPM's
    /// per-user policy map.  DevicePolicy reads its live active-admin and owner records under its
    /// owner lock, then consults Role outside that lock for API-34's first
    /// device-policy-management role holder.  A User/Role failure is propagated: an unavailable
    /// cross-owner fact must never turn into permission to delete an admin.
    pub fn is_package_device_admin(
        &self,
        caller: DevicePolicyCaller,
        package_name: &str,
        user_id: UserId,
    ) -> Result<bool, DevicePolicyError> {
        self.require_internal(caller)?;

        let user_ids = self.device_admin_scope_user_ids(user_id)?;
        {
            let state = lock_state(self);
            if package_has_persisted_admin_or_owner(&state, package_name, &user_ids) {
                return Ok(true);
            }
        }

        let mut management_role_holder = false;
        for user_id in &user_ids {
            management_role_holder |= self
                .package_delete_preflight
                .device_policy_management_first_holder(*user_id)?
                .as_deref()
                == Some(package_name);
        }

        // Role calls deliberately ran without the DevicePolicy lock.  Re-read DPM's persisted
        // facts so an admin/owner committed while those calls were in flight is not missed.
        let current_user_ids = self.device_admin_scope_user_ids(user_id)?;
        if current_user_ids != user_ids {
            return Err(DevicePolicyError::Environment(
                "User inventory changed during DevicePolicy package-removal preflight".to_owned(),
            ));
        }
        let state = lock_state(self);
        Ok(management_role_holder
            || package_has_persisted_admin_or_owner(&state, package_name, &current_user_ids))
    }

    fn device_admin_scope_user_ids(
        &self,
        user_id: UserId,
    ) -> Result<Vec<UserId>, DevicePolicyError> {
        if user_id == USER_ALL {
            return validate_device_admin_all_user_ids(
                self.package_delete_preflight
                    .user_ids_for_package_device_admin()?,
            );
        }
        if user_id < 0 {
            return Err(DevicePolicyError::IllegalArgument(format!(
                "invalid device-admin user {user_id}"
            )));
        }
        Ok(vec![user_id])
    }

    /// Original getDeviceOwnerComponent(true): read the same Owners state under its lock,
    /// exposing a component only to the device-owner user. No package-ownership check is made.
    pub fn device_owner_component_on_calling_user(
        &self,
        caller: DevicePolicyCaller,
    ) -> Option<ComponentName> {
        let state = lock_state(self);
        state.owners.device_owner.as_ref()
            .filter(|owner| owner.user_id == caller.user_id())
            .map(|owner| owner.admin.clone())
    }

    /// Original getDeviceOwnerComponent(false), after the service's feature gate.
    pub fn device_owner_component_on_any_user(&self)
        -> Result<Option<ComponentName>, native_handler_runtime::CallbackFailure> {
        if !self.identity.check_calling_or_self_permission_original(
                "android.permission.MANAGE_USERS")?
            && !self.identity.check_calling_or_self_permission_original(
                PERMISSION_MANAGE_PROFILE_AND_DEVICE_OWNERS)? {
            return Err(native_throwable_sdk::security_message(Some(
                &"Calling identity is not authorized".to_utf16_vec())));
        }
        Ok(lock_state(self).owners.device_owner.as_ref().map(|owner| owner.admin.clone()))
    }

    /// Original getProfileOwnerAsUser, not the management/raw-record API.
    pub fn profile_owner_component_as_user(&self, caller: DevicePolicyCaller, user: UserId)
        -> Result<Option<ComponentName>, native_handler_runtime::CallbackFailure> {
        if user < 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Invalid userId".to_utf16_vec())));
        }
        if user != caller.user_id() && !caller.is_same_app(SYSTEM_UID) && !caller.is_same_app(ROOT_UID)
            && !self.identity.check_calling_or_self_permission_original(
                "android.permission.INTERACT_ACROSS_USERS")?
            && !self.identity.check_calling_or_self_permission_original(
                PERMISSION_INTERACT_ACROSS_USERS_FULL)? {
            return Err(native_throwable_sdk::security_message(Some(
                &"Calling identity is not authorized".to_utf16_vec())));
        }
        Ok(lock_state(self).owners.profile_owners.get(&user).map(|owner| owner.admin.clone()))
    }

    /// Raw owner records are a system API.  Public apps use the owner-app predicates below and do
    /// not receive another user's owner component as an ambient capability.
    pub fn get_device_owner(
        &self,
        caller: DevicePolicyCaller,
    ) -> Result<Option<DevicePolicyOwner>, DevicePolicyError> {
        self.require_permission(caller, PERMISSION_MANAGE_PROFILE_AND_DEVICE_OWNERS)?;
        Ok(lock_state(self).owners.device_owner.clone())
    }

    pub fn get_profile_owner(
        &self,
        caller: DevicePolicyCaller,
        user_id: UserId,
    ) -> Result<Option<DevicePolicyOwner>, DevicePolicyError> {
        self.require_permission(caller, PERMISSION_MANAGE_PROFILE_AND_DEVICE_OWNERS)?;
        self.require_cross_user(caller, user_id)?;
        Ok(lock_state(self)
            .owners
            .profile_owners
            .get(&user_id)
            .cloned())
    }

    pub fn is_device_owner_app(
        &self,
        caller: DevicePolicyCaller,
        package_name: &str,
    ) -> Result<bool, DevicePolicyError> {
        let user_id = caller.user_id();
        if !self
            .identity
            .package_belongs_to_uid(caller, package_name, user_id)?
        {
            return Ok(false);
        }
        Ok(lock_state(self)
            .owners
            .device_owner
            .as_ref()
            .map(|owner| owner.user_id == user_id && owner.admin.package_name() == package_name)
            .unwrap_or(false))
    }

    pub fn is_profile_owner_app(
        &self,
        caller: DevicePolicyCaller,
        package_name: &str,
    ) -> Result<bool, DevicePolicyError> {
        let user_id = caller.user_id();
        if !self
            .identity
            .package_belongs_to_uid(caller, package_name, user_id)?
        {
            return Ok(false);
        }
        Ok(lock_state(self)
            .owners
            .profile_owners
            .get(&user_id)
            .map(|owner| owner.admin.package_name() == package_name)
            .unwrap_or(false))
    }

    /// Original LocalService.isActiveProfileOwner, including its clean-identity
    /// getProfileOwnerAsUser call inside the same reentrant DPMS monitor.
    pub fn is_active_profile_owner_uid(&self, uid: i32, has_feature: bool)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let _monitor = self.monitor.enter();
        let user_id = uid / PER_USER_RANGE as i32;
        let profile = {
            let _identity = native_binder_process::BinderCallingIdentity::clear();
            if !has_feature { None } else {
                if user_id < 0 {
                    return Err(native_throwable_sdk::illegal_argument_message(Some(
                        &"Invalid userId".to_utf16_vec())));
                }
                // Cleared system identity satisfies the original cross-user check.
                self.profile_owner_component_for_local_service(user_id)
            }
        };
        let Some(profile) = profile else { return Ok(false); };
        let state = lock_state(self);
        let data = state.users.get(&user_id).ok_or_else(||
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "DPMS profile owner has no recovered actual DevicePolicyData")))?;
        Ok(data.admin_order.iter().any(|component| component == &profile
            && data.admins.get(component).map_or(false, |admin| i64::from(admin.uid) == i64::from(uid))))
    }

    /// Original LocalService.isActiveDeviceOwner -> isDefaultDeviceOwner.
    /// Keep the original monitor across Package IPC, but not a Rust field borrow.
    pub fn is_active_device_owner_uid(&self, uid: i32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let _monitor = self.monitor.enter();
        let package = {
            let state = lock_state(self);
            let Some(owner) = state.owners.device_owner.as_ref() else { return Ok(false); };
            if owner.user_id != uid / PER_USER_RANGE as i32 { return Ok(false); }
            owner.admin.package_name().to_owned()
        };
        let packages = match self.identity.packages_for_uid(uid as u32) {
            Ok(Some(packages)) => packages,
            Ok(None) | Err(DevicePolicyPackagesForUidFailure::Remote(_)) => return Ok(false),
            Err(DevicePolicyPackagesForUidFailure::Original(failure)) => return Err(failure),
        };
        if !packages.iter().any(|candidate| candidate == &package) { return Ok(false); }
        // Original && evaluates the current owner's type AFTER isDeviceOwnerLocked.
        // A reentrant owner change is not replaced by a new revalidation/rollback.
        let state = lock_state(self);
        let kind = state.owners.device_owner.as_ref().map_or(DEVICE_OWNER_TYPE_DEFAULT,
            |owner| device_owner_type(&state.owners, owner.admin.package_name()));
        Ok(kind == DEVICE_OWNER_TYPE_DEFAULT)
    }

    /// Process-local `DevicePolicyManagerInternal` decision used by Permission's retail-demo
    /// protection flag.
    ///
    /// API 34 evaluates the profile-owner branch first.  It requires the exact complete UID of
    /// the active profile-owner admin.  The device-owner branch additionally requires the
    /// default device-owner type and dynamically confirms that Package still associates the
    /// current owner package with that same complete UID.  No Binder caller identity participates
    /// in this local query: `uid` is the target package identity supplied by Permission.
    pub fn is_active_profile_or_device_owner_uid(&self, uid: u32) -> bool {
        let device_owner_candidate = {
            let state = lock_state(self);
            if is_uid_profile_owner(&state, uid) {
                return true;
            }

            let Some(owner) = state.owners.device_owner.as_ref() else {
                return false;
            };
            if owner.user_id != (uid / PER_USER_RANGE) as UserId
                || device_owner_type(&state.owners, owner.admin.package_name())
                    != DEVICE_OWNER_TYPE_DEFAULT
            {
                return false;
            }
            (owner.user_id, owner.admin.package_name().to_owned())
        };

        // DPMS deliberately treats Package's null/RemoteException paths as false here.  Keep the
        // Package call outside the DevicePolicy lock, then revalidate the owner record so an owner
        // transfer/removal racing this lookup cannot authorize the stale package.
        let packages = match self.identity.packages_for_uid(uid) {
            Ok(Some(packages)) => packages,
            Ok(None) | Err(_) => return false,
        };
        if !packages
            .iter()
            .any(|package| package == &device_owner_candidate.1)
        {
            return false;
        }

        let state = lock_state(self);
        state
            .owners
            .device_owner
            .as_ref()
            .map(|owner| {
                owner.user_id == device_owner_candidate.0
                    && owner.admin.package_name() == device_owner_candidate.1
                    && device_owner_type(&state.owners, owner.admin.package_name())
                        == DEVICE_OWNER_TYPE_DEFAULT
            })
            .unwrap_or(false)
    }

    /// DevicePolicy half of `LegacyPermissionManager.checkDeviceIdentifierAccess`.
    ///
    /// The LegacyPermission owner has already evaluated privileged-phone-state and the
    /// READ_DEVICE_IDENTIFIERS AppOp before calling this method.  DevicePolicy must still verify
    /// the original Binder caller, the supplied package/uid pair, READ_PHONE_STATE, and the exact
    /// device-owner/profile-owner/delegation rules.  No Binder identity is cleared here: the
    /// Package integration adapter receives the caller/target identity explicitly and routes
    /// permission projections to the already-composed Permission authority.
    pub fn check_device_identifier_access(
        &self,
        caller: DevicePolicyCaller,
        package_name: &str,
        pid: i32,
        uid: u32,
    ) -> Result<bool, DevicePolicyError> {
        if caller.app_id() >= FIRST_APPLICATION_UID && (caller.uid != uid || caller.pid != pid) {
            return Err(DevicePolicyError::Security(format!(
                "calling uid {}, pid {} cannot check device identifier access for {package_name} (uid={uid}, pid={pid})",
                caller.uid, caller.pid
            )));
        }

        // `doesPackageMatchUid` returns false for both a missing ApplicationInfo and Package's
        // RemoteException so an internal Package failure cannot crash the requesting app.  A
        // concrete mismatched UID remains the SecurityException path below.
        let package_uid = match self
            .identity
            .uid_for_package(package_name, (uid / PER_USER_RANGE) as UserId)
        {
            Ok(package_uid) => package_uid,
            Err(_) => return Ok(false),
        };
        let Some(package_uid) = package_uid else {
            return Ok(false);
        };
        if package_uid != uid {
            return Err(DevicePolicyError::Security(format!(
                "package {package_name} uid {package_uid} does not match provided uid {uid}"
            )));
        }
        if !self
            .identity
            .has_permission_for_pid_uid(PERMISSION_READ_PHONE_STATE, pid, uid)?
        {
            return Ok(false);
        }

        let user_id = (uid / PER_USER_RANGE) as UserId;
        let permission_check_enabled = self.identity.device_policy_permission_check_enabled()?;
        let state = lock_state(self);
        if permission_check_enabled
            && !is_uid_device_owner(&state, uid)
            && !is_uid_profile_owner(&state, uid)
        {
            drop(state);
            return self.identity.package_has_permission(
                PERMISSION_MANAGE_DEVICE_POLICY_CERTIFICATES,
                package_name,
                user_id,
            );
        }

        let delegated = state
            .users
            .get(&user_id)
            .and_then(|data| data.delegations.get(package_name))
            .map(|scopes| scopes.contains(DELEGATION_CERT_INSTALL))
            .unwrap_or(false);
        if state
            .owners
            .device_owner
            .as_ref()
            .map(|owner| owner.admin.package_name() == package_name)
            .unwrap_or(false)
            || (state.owners.device_owner.is_some() && delegated)
        {
            return Ok(true);
        }

        let profile_owner = state.owners.profile_owners.get(&user_id);
        let profile_owner_or_delegate = profile_owner
            .map(|owner| owner.admin.package_name() == package_name || delegated)
            .unwrap_or(false);
        Ok(profile_owner_or_delegate
            && (profile_owner
                .map(|owner| owner.organization_owned)
                .unwrap_or(false)
                || is_user_affiliated_with_device(&state, user_id)))
    }

    /// Recovered owner snapshot used only by the pre-publication/systemReady composition fanout.
    pub fn current_owner_state(&self) -> DevicePolicyOwnerState {
        owner_snapshot(&lock_state(self).owners)
    }

    /// Exact owner-local snapshot used by the matched user0/no-admin
    /// `loadAdminDataAsync` branch. A different recovered topology is a scope edge, not an excuse
    /// to approximate UserManager ordering or expand the complete admin domain here.
    pub fn boot_admin_data_for_matched_path(
        &self,
    ) -> Result<Vec<DevicePolicyBootAdminData>, DevicePolicyError> {
        let state = lock_state(self);
        let system = state.users.get(&USER_SYSTEM).ok_or_else(|| {
            DevicePolicyError::Environment(
                "matched DevicePolicy boot state omitted system user 0".to_owned(),
            )
        })?;
        // AOSP keeps the permission-based admin in DevicePolicyData but excludes it from
        // mAdminList/getActiveAdminPackagesLocked(); it is therefore valid on this no-active-admin
        // boot path and must not make the loadAdminDataAsync projection fail closed.
        if state.users.len() != 1
            || state.owners.device_owner.is_some()
            || !state.owners.profile_owners.is_empty()
            || !system.admin_order.is_empty()
            || !system.admins.is_empty()
        {
            return Err(DevicePolicyError::Environment(
                "DevicePolicy boot admin data left the matched user0/no-owner/no-admin path"
                    .to_owned(),
            ));
        }
        Ok(vec![DevicePolicyBootAdminData {
            user_id: USER_SYSTEM,
            active_admin_packages: None,
            metered_restricted_packages: BTreeSet::new(),
        }])
    }

    /// Monotonic API-34 setup observation. A reset Settings value never clears durable DPMS
    /// state, and an unchanged observation performs no policy-file write.
    pub fn observe_user_setup_complete(
        &self,
        user_id: UserId,
        observed_complete: bool,
    ) -> Result<bool, DevicePolicyError> {
        if !observed_complete {
            return Ok(false);
        }
        let mut current = lock_state(self);
        if current
            .users
            .get(&user_id)
            .map(|data| data.user_setup_complete)
            .unwrap_or(false)
        {
            return Ok(false);
        }
        let mut candidate = current.clone();
        user_data_mut(&mut candidate, user_id).user_setup_complete = true;
        self.store.save(&candidate)?;
        *current = candidate;
        Ok(true)
    }

    /// Matched no-owner `SetupContentObserver` device-provisioned callback. API 34 only updates
    /// the device-owner-present system property here; without a recovered device owner the
    /// observable result remains absent. A different topology is a scope change, not a no-op.
    pub fn observe_device_provisioned_for_matched_path(&self) -> Result<(), DevicePolicyError> {
        let state = lock_state(self);
        if state.owners.device_owner.is_some() || !state.owners.profile_owners.is_empty() {
            return Err(DevicePolicyError::Environment(
                "device-provisioned observer left the matched no-owner path".to_owned(),
            ));
        }
        Ok(())
    }

    /// API-34 user-originated DEFAULT_INPUT_METHOD observer branch for the matched no-owner
    /// topology. Owner-originated pending-change suppression is unreachable without an owner;
    /// the durable presence-boolean is cleared and the policy file is written on every delivered
    /// notification, matching `saveSettingsLocked` even when it was already false.
    pub fn observe_default_input_method_changed_for_matched_path(
        &self,
        user_id: UserId,
    ) -> Result<(), DevicePolicyError> {
        let mut current = lock_state(self);
        if current.owners.device_owner.is_some() || !current.owners.profile_owners.is_empty() {
            return Err(DevicePolicyError::Environment(
                "default-IME observer requires the full owner pending-change state".to_owned(),
            ));
        }
        if !current.users.contains_key(&user_id) {
            return Err(DevicePolicyError::IllegalArgument(format!(
                "default-IME observer delivered unknown user {user_id}"
            )));
        }
        let mut candidate = current.clone();
        candidate
            .users
            .get_mut(&user_id)
            .expect("validated DevicePolicy user disappeared from cloned state")
            .properties
            .remove("current-ime-set");
        self.store.save(&candidate)?;
        *current = candidate;
        Ok(())
    }

    pub fn has_organization_owned_profile(&self) -> bool {
        lock_state(self)
            .owners
            .profile_owners
            .values()
            .any(|owner| owner.organization_owned)
    }

    /// Phase 1000 performs no RecoverySystem or AMS call on the matched state: there is no
    /// delayed factory reset and no device-owner user to start.
    pub fn validate_boot_completed_for_matched_path(&self) -> Result<(), DevicePolicyError> {
        let current = lock_state(self);
        let system = current.users.get(&USER_SYSTEM).ok_or_else(|| {
            DevicePolicyError::Environment(
                "matched DevicePolicy boot state omitted system user 0".to_owned(),
            )
        })?;
        let reset_flags = match system.properties.get("factory-reset-flags") {
            None => 0,
            Some(DevicePolicyPropertyValue::Integer(flags)) => *flags,
            Some(_) => {
                return Err(DevicePolicyError::Environment(
                    "DevicePolicy factory-reset flags have an invalid persisted type".to_owned(),
                ))
            }
        };
        if reset_flags != 0 || current.owners.device_owner.is_some() {
            return Err(DevicePolicyError::Environment(
                "phase-1000 left the matched no-reset/no-device-owner path".to_owned(),
            ));
        }
        Ok(())
    }

    pub fn set_device_owner(
        &self,
        caller: DevicePolicyCaller,
        owner: DevicePolicyOwner,
        disable_backup_before_commit: impl FnOnce() -> Result<(), DevicePolicyError>,
    ) -> Result<DevicePolicyTransaction<bool>, DevicePolicyError> {
        if owner.name.is_some()
            || owner.remote_bugreport_uri.is_some()
            || owner.remote_bugreport_hash.is_some()
            || !owner.organization_owned
            || owner.device_owner_type != DEVICE_OWNER_TYPE_DEFAULT
        {
            return Err(DevicePolicyError::IllegalArgument(
                "new device-owner record contains fields not accepted by API 34 setDeviceOwner"
                    .to_owned(),
            ));
        }
        if !caller.is_adb() {
            self.require_permission(caller, PERMISSION_MANAGE_PROFILE_AND_DEVICE_OWNERS)?;
        }
        self.require_existing_user(owner.user_id)?;
        let admin_test_only = lock_state(self)
            .users
            .get(&owner.user_id)
            .and_then(|data| data.admins.get(&owner.admin))
            .map(|admin| admin.test_only)
            .unwrap_or(false);
        if !self.users.can_set_device_owner(
            owner.user_id,
            &owner.admin,
            caller.is_adb(),
            admin_test_only,
        )? {
            // API 34 returns false for the non-exceptional provisioning veto (for example a
            // non-test ADB owner with existing accounts); the User/Account adapter returns Err
            // for preconditions whose Java contract throws.
            return Ok(DevicePolicyTransaction::new(false, Vec::new()));
        }
        if !self
            .identity
            .resolve_device_admin(owner.user_id, &owner.admin)?
            .as_ref()
            .map(valid_admin_receiver)
            .unwrap_or(false)
        {
            return Err(DevicePolicyError::IllegalArgument(format!(
                "invalid device-owner component {} for user {}",
                owner.admin.flatten_to_string(),
                owner.user_id
            )));
        }
        self.transact(move |state| {
            if state.owners.device_owner.is_some() {
                return Err(DevicePolicyError::IllegalState(
                    "a device owner is already set".to_owned(),
                ));
            }
            if state.owners.profile_owners.contains_key(&owner.user_id) {
                return Err(DevicePolicyError::IllegalState(format!(
                    "user {} already has a profile owner",
                    owner.user_id
                )));
            }
            let data = state.users.get(&owner.user_id).ok_or_else(|| {
                DevicePolicyError::IllegalArgument(format!("unknown user {}", owner.user_id))
            })?;
            if !data.admins.contains_key(&owner.admin)
                || data.removing_admins.contains(&owner.admin)
            {
                return Err(DevicePolicyError::IllegalArgument(
                    "device owner must be an active admin".to_owned(),
                ));
            }
            // API 34 disables the system user's BackupManager while holding the DPMS lock and
            // before OwnersData is changed.  The Binder adapter supplies the clean-identity,
            // typed D05 call; keeping it here preserves the validation/commit crash window.
            disable_backup_before_commit()?;
            state.owners.device_owner = Some(owner.clone());
            Ok((
                true,
                vec![
                    DevicePolicyEffect::OwnerMirrors(owner_snapshot(&state.owners)),
                    DevicePolicyEffect::OwnerChangedBroadcast {
                        kind: DevicePolicyOwnerChangedKind::DeviceOwner,
                        user_id: owner.user_id,
                    },
                    DevicePolicyEffect::AdminService {
                        change: DeviceAdminServiceChange::Start,
                        target: DevicePolicyAdminServiceTarget::component(owner.admin.clone()),
                        user_id: owner.user_id,
                    },
                    DevicePolicyEffect::InvalidateCaches {
                        user_id: owner.user_id,
                    },
                ],
            ))
        })
    }

    pub fn set_profile_owner(
        &self,
        caller: DevicePolicyCaller,
        owner: DevicePolicyOwner,
        disable_backup_before_commit: impl FnOnce() -> Result<(), DevicePolicyError>,
    ) -> Result<DevicePolicyTransaction<bool>, DevicePolicyError> {
        if owner.name.is_some()
            || owner.remote_bugreport_uri.is_some()
            || owner.remote_bugreport_hash.is_some()
            || owner.organization_owned
            || owner.device_owner_type != DEVICE_OWNER_TYPE_DEFAULT
        {
            return Err(DevicePolicyError::IllegalArgument(
                "new profile-owner record contains fields not accepted by API 34 setProfileOwner"
                    .to_owned(),
            ));
        }
        if !caller.is_adb() {
            self.require_permission(caller, PERMISSION_MANAGE_PROFILE_AND_DEVICE_OWNERS)?;
        }
        self.require_existing_user(owner.user_id)?;
        let admin_test_only = lock_state(self)
            .users
            .get(&owner.user_id)
            .and_then(|data| data.admins.get(&owner.admin))
            .map(|admin| admin.test_only)
            .unwrap_or(false);
        if !self.users.can_set_profile_owner(
            owner.user_id,
            &owner.admin,
            caller.is_adb(),
            admin_test_only,
        )? {
            // The parent DISALLOW_ADD_MANAGED_PROFILE veto is a normal false result in API 34;
            // exception-producing provisioning failures are returned as Err by the adapter.
            return Ok(DevicePolicyTransaction::new(false, Vec::new()));
        }
        if !self
            .identity
            .resolve_device_admin(owner.user_id, &owner.admin)?
            .as_ref()
            .map(valid_admin_receiver)
            .unwrap_or(false)
        {
            return Err(DevicePolicyError::IllegalArgument(format!(
                "invalid profile-owner component {} for user {}",
                owner.admin.flatten_to_string(),
                owner.user_id
            )));
        }
        self.transact(move |state| {
            if state.owners.profile_owners.contains_key(&owner.user_id) {
                return Err(DevicePolicyError::IllegalState(format!(
                    "a profile owner is already set for user {}",
                    owner.user_id
                )));
            }
            if state
                .owners
                .device_owner
                .as_ref()
                .map(|device_owner| device_owner.user_id == owner.user_id)
                .unwrap_or(false)
            {
                return Err(DevicePolicyError::IllegalState(
                    "a device owner and profile owner cannot share a user".to_owned(),
                ));
            }
            let data = state.users.get(&owner.user_id).ok_or_else(|| {
                DevicePolicyError::IllegalArgument(format!("unknown user {}", owner.user_id))
            })?;
            if !data.admins.contains_key(&owner.admin)
                || data.removing_admins.contains(&owner.admin)
            {
                return Err(DevicePolicyError::IllegalArgument(
                    "profile owner must be an active admin".to_owned(),
                ));
            }
            disable_backup_before_commit()?;
            state
                .owners
                .profile_owners
                .insert(owner.user_id, owner.clone());
            Ok((
                true,
                vec![
                    DevicePolicyEffect::OwnerMirrors(owner_snapshot(&state.owners)),
                    DevicePolicyEffect::OwnerChangedBroadcast {
                        kind: DevicePolicyOwnerChangedKind::ProfileOwner,
                        user_id: owner.user_id,
                    },
                    DevicePolicyEffect::AdminService {
                        change: DeviceAdminServiceChange::Start,
                        target: DevicePolicyAdminServiceTarget::component(owner.admin.clone()),
                        user_id: owner.user_id,
                    },
                    DevicePolicyEffect::InvalidateCaches {
                        user_id: owner.user_id,
                    },
                ],
            ))
        })
    }

    pub fn clear_device_owner(
        &self,
        caller: DevicePolicyCaller,
        package_name: &str,
        user_id: UserId,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        // The public Android API derives this user from the calling UID.  The native collapsed
        // transport carries it explicitly, so reject a mismatched value before consulting a
        // package that may be installed under the same app-id in another user.
        if caller.user_id() != user_id {
            return Err(DevicePolicyError::Security(
                "clearDeviceOwner may only target the calling user".to_owned(),
            ));
        }
        self.require_existing_user(user_id)?;
        if !self
            .identity
            .package_belongs_to_uid(caller, package_name, user_id)?
        {
            return Err(DevicePolicyError::Security(
                "only the current device owner package may clear device ownership".to_owned(),
            ));
        }
        if !self.users.user_unlocked(user_id)? {
            return Err(DevicePolicyError::IllegalState(format!(
                "user {user_id} must be unlocked before clearing device ownership"
            )));
        }
        let finance_policy_engine = self.identity.policy_engine_for_finance_enabled()?;
        let transaction = self.transact(move |state| {
            let owner = state.owners.device_owner.clone().ok_or_else(|| {
                DevicePolicyError::IllegalState("there is no device owner".to_owned())
            })?;
            if owner.user_id != user_id || owner.admin.package_name() != package_name {
                return Err(DevicePolicyError::Security(
                    "only the current device owner may clear device ownership".to_owned(),
                ));
            }
            let mut effects = vec![DevicePolicyEffect::AdminService {
                change: DeviceAdminServiceChange::Stop,
                target: DevicePolicyAdminServiceTarget::component(owner.admin.clone()),
                user_id,
            }];
            effects.extend(clear_owner_admin_fields(state, &owner, true));
            effects.extend(clear_user_policies(
                state,
                user_id,
                Some(owner.admin.clone()),
                finance_policy_engine,
            ));
            effects.push(DevicePolicyEffect::ClearApplicationRestrictions { user_id });
            state.owners.device_owner = None;
            state.owners.device_owner_types.remove(package_name);
            let engine_effects = remove_owner_policies(state, &owner);
            {
                let data = user_data_mut(state, user_id);
                data.removing_admins.insert(owner.admin.clone());
            }
            effects.extend([
                DevicePolicyEffect::OwnerMirrors(owner_snapshot(&state.owners)),
                DevicePolicyEffect::BackupServiceActive {
                    user_id: USER_SYSTEM,
                    active: true,
                },
                DevicePolicyEffect::AdminCommand {
                    command: DeviceAdminCommand::Disable,
                    admin: owner.admin.clone(),
                    user_id,
                    transfer_target: None,
                    transfer_extras: None,
                },
                DevicePolicyEffect::OwnerChangedBroadcast {
                    kind: DevicePolicyOwnerChangedKind::DeviceOwner,
                    user_id,
                },
                // OwnersData has committed before the asynchronous disable receiver runs, so
                // consumers must not retain the just-cleared owner until completion.
                DevicePolicyEffect::InvalidateCaches { user_id },
            ]);
            effects.extend(engine_effects);
            Ok(((), effects))
        })?;
        self.store.delete_transfer_bundle(user_id)?;
        Ok(transaction)
    }

    pub fn set_profile_owner_organization_owned(
        &self,
        caller: DevicePolicyCaller,
        admin: ComponentName,
        user_id: UserId,
        organization_owned: bool,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        let privileged = caller.is_adb()
            || self
                .identity
                .has_calling_permission(caller, PERMISSION_MARK_DEVICE_ORGANIZATION_OWNED)?
            || self
                .identity
                .has_calling_permission(caller, PERMISSION_MANAGE_PROFILE_AND_DEVICE_OWNERS)?;
        if !privileged {
            return Err(DevicePolicyError::Security(
                "only ADB or a caller with organization-owner permission may mark a profile owner"
                    .to_owned(),
            ));
        }
        // API 34 checks test-only authority before Account/topology work.  Besides preserving the
        // exception order, this prevents an unmark request for an unrelated component from
        // learning profile/account state.
        if !organization_owned
            && !lock_state(self)
                .users
                .get(&user_id)
                .and_then(|data| data.admins.get(&admin))
                .map(|active| active.test_only)
                .unwrap_or(false)
        {
            return Err(DevicePolicyError::Security(
                "only a test admin may be unmarked as organization-owned".to_owned(),
            ));
        }
        if caller.is_adb()
            && !self
                .users
                .can_mark_profile_owner_organization_owned(user_id, &admin)?
        {
            return Err(DevicePolicyError::Security(
                "ADB may mark an organization-owned profile only when accounts are compatible"
                    .to_owned(),
            ));
        }
        if !caller.is_adb()
            && lock_state(self)
                .users
                .get(&USER_SYSTEM)
                .map(|data| data.user_setup_complete)
                .unwrap_or(false)
        {
            return Err(DevicePolicyError::IllegalState(
                "cannot mark an organization-owned profile after system-user setup".to_owned(),
            ));
        }
        {
            let state = lock_state(self);
            if state
                .owners
                .profile_owners
                .get(&user_id)
                .map(|owner| owner.admin != admin)
                .unwrap_or(true)
            {
                return Err(DevicePolicyError::IllegalArgument(format!(
                    "component {} is not profile owner of user {user_id}",
                    admin.flatten_to_string()
                )));
            }
        }
        // Resolve User topology outside the DevicePolicy lock, then revalidate the owner in the
        // transaction.  This preserves AOSP's decision order without introducing a new
        // DevicePolicy->User lock cycle in the native composition.
        let parent_user_id = self
            .users
            .parent_of(user_id)?
            .filter(|parent| *parent != user_id)
            .ok_or_else(|| {
                DevicePolicyError::IllegalState(format!("user {user_id} is not a profile"))
            })?;

        self.transact(move |state| {
            let owner = state.owners.profile_owners.get(&user_id).ok_or_else(|| {
                DevicePolicyError::IllegalArgument(format!(
                    "component {} is not profile owner of user {user_id}",
                    admin.flatten_to_string()
                ))
            })?;
            if owner.admin != admin {
                return Err(DevicePolicyError::IllegalArgument(format!(
                    "component {} is not profile owner of user {user_id}",
                    admin.flatten_to_string()
                )));
            }
            let active = state
                .users
                .get(&user_id)
                .and_then(|data| data.admins.get(&admin))
                .ok_or_else(|| {
                    DevicePolicyError::IllegalState(
                        "profile owner has no active-admin record".to_owned(),
                    )
                })?;
            if !organization_owned && !active.test_only {
                return Err(DevicePolicyError::Security(
                    "only a test admin may be unmarked as organization-owned".to_owned(),
                ));
            }
            if !caller.is_adb()
                && state
                    .users
                    .get(&USER_SYSTEM)
                    .map(|data| data.user_setup_complete)
                    .unwrap_or(false)
            {
                return Err(DevicePolicyError::IllegalState(
                    "cannot mark an organization-owned profile after system-user setup".to_owned(),
                ));
            }
            state
                .owners
                .profile_owners
                .get_mut(&user_id)
                .expect("profile owner revalidated above")
                .organization_owned = organization_owned;
            Ok((
                (),
                vec![DevicePolicyEffect::ProfileOwnerOrganizationOwned {
                    profile_user_id: user_id,
                    parent_user_id,
                    enabled: organization_owned,
                }],
            ))
        })
    }

    pub fn clear_profile_owner(
        &self,
        caller: DevicePolicyCaller,
        admin: ComponentName,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        // Android's public `clearProfileOwner(ComponentName)` derives the target user from the
        // caller and verifies the exact active-admin component.  Keep that component rather than
        // collapsing it to a package: another admin in the same UID must not clear this owner.
        let user_id = caller.user_id();
        self.require_existing_user(user_id)?;
        self.require_component_caller(caller, &admin, user_id)?;
        let active = lock_state(self)
            .users
            .get(&user_id)
            .map(|data| data.admins.contains_key(&admin))
            .unwrap_or(false);
        if !active {
            return Err(DevicePolicyError::Security(
                "clearProfileOwner requires the calling active-admin component".to_owned(),
            ));
        }
        // DPMS rejects this deprecated API from a managed profile even when that profile has a
        // profile owner.  Managed-profile removal follows its provisioning/lifecycle path.
        if self.users.is_managed_profile(user_id)? {
            return Err(DevicePolicyError::Security(
                "clearProfileOwner may not be called from a managed profile".to_owned(),
            ));
        }
        if !self.users.user_unlocked(user_id)? {
            return Err(DevicePolicyError::IllegalState(format!(
                "user {user_id} must be unlocked before clearing profile ownership"
            )));
        }
        let finance_policy_engine = self.identity.policy_engine_for_finance_enabled()?;
        let transaction = self.transact(move |state| {
            let owner = state
                .owners
                .profile_owners
                .get(&user_id)
                .cloned()
                .ok_or_else(|| {
                    DevicePolicyError::IllegalState("there is no profile owner".to_owned())
                })?;
            if owner.admin != admin {
                return Err(DevicePolicyError::Security(
                    "only the current profile-owner component may clear profile ownership"
                        .to_owned(),
                ));
            }
            let mut effects = vec![DevicePolicyEffect::AdminService {
                change: DeviceAdminServiceChange::Stop,
                target: DevicePolicyAdminServiceTarget::component(owner.admin.clone()),
                user_id,
            }];
            effects.extend(clear_owner_admin_fields(state, &owner, false));
            effects.extend(clear_user_policies(
                state,
                user_id,
                Some(owner.admin.clone()),
                finance_policy_engine,
            ));
            effects.push(DevicePolicyEffect::ClearApplicationRestrictions { user_id });
            state.owners.profile_owners.remove(&user_id);
            let engine_effects = remove_owner_policies(state, &owner);
            {
                let data = user_data_mut(state, user_id);
                data.removing_admins.insert(owner.admin.clone());
            }
            effects.extend([
                DevicePolicyEffect::OwnerMirrors(owner_snapshot(&state.owners)),
                DevicePolicyEffect::BackupServiceActive {
                    user_id,
                    active: true,
                },
                DevicePolicyEffect::AdminCommand {
                    command: DeviceAdminCommand::Disable,
                    admin: owner.admin.clone(),
                    user_id,
                    transfer_target: None,
                    transfer_extras: None,
                },
                DevicePolicyEffect::OwnerChangedBroadcast {
                    kind: DevicePolicyOwnerChangedKind::ProfileOwner,
                    user_id,
                },
                DevicePolicyEffect::InvalidateCaches { user_id },
            ]);
            effects.extend(engine_effects);
            Ok(((), effects))
        })?;
        self.store.delete_transfer_bundle(user_id)?;
        Ok(transaction)
    }

    /// Ownership transfer uses an AtomicFile journal before modifying either active-admin or owner
    /// state.  A boot that observes the journal reverses target back to source before publishing.
    pub fn transfer_ownership(
        &self,
        caller: DevicePolicyCaller,
        source: ComponentName,
        target: ComponentName,
        user_id: UserId,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        self.transfer_ownership_with_bundle(
            caller,
            source,
            target,
            user_id,
            DevicePolicyPersistableBundle::new(),
        )
    }

    /// The ownership-transfer extras use their dedicated `PersistableBundle` AtomicFile and are
    /// delivered only with the target's completion command.  The ownership journal remains the
    /// rollback source of truth; an interrupted journal deletes these extras during boot repair.
    pub fn transfer_ownership_with_bundle(
        &self,
        caller: DevicePolicyCaller,
        source: ComponentName,
        target: ComponentName,
        user_id: UserId,
        transfer_extras: DevicePolicyPersistableBundle,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        if source == target || source.package_name() == target.package_name() {
            return Err(DevicePolicyError::IllegalArgument(
                "transfer source and target must be different packages".to_owned(),
            ));
        }
        self.require_component_caller(caller, &source, user_id)?;
        if !self.users.user_unlocked(user_id)? {
            return Err(DevicePolicyError::IllegalState(format!(
                "user {user_id} must be unlocked before ownership transfer"
            )));
        }
        let target_info = self
            .identity
            .resolve_device_admin(user_id, &target)?
            .ok_or_else(|| {
                DevicePolicyError::IllegalArgument(
                    "ownership transfer target is not a device-admin receiver".to_owned(),
                )
            })?;
        if !valid_admin_receiver(&target_info) || !target_info.supports_transfer_ownership {
            return Err(DevicePolicyError::IllegalArgument(
                "ownership transfer target does not support ownership transfer".to_owned(),
            ));
        }

        policy::validate_persistable_bundle(&transfer_extras, "transfer ownership bundle")?;

        // DPMS holds its owner lock from journal creation through replacing the active admin,
        // owner record, and policy-engine enforcer.  Do the same so another lifecycle mutation
        // cannot invalidate the transfer after its recovery journal has been written.
        let mut current = lock_state(self);
        let device_owner = current
            .owners
            .device_owner
            .as_ref()
            .map(|owner| owner.user_id == user_id && owner.admin == source)
            .unwrap_or(false);
        let profile_owner = current
            .owners
            .profile_owners
            .get(&user_id)
            .map(|owner| owner.admin == source)
            .unwrap_or(false);
        if !device_owner && !profile_owner {
            return Err(DevicePolicyError::Security(
                "only the current device or profile owner may transfer ownership".to_owned(),
            ));
        }
        let transfer = TransferMetadata {
            user_id,
            source: source.clone(),
            target: target.clone(),
            device_owner,
        };
        self.store
            .save_transfer_bundle_before_owner_change(user_id, &transfer_extras)?;
        self.store.save_transfer_before_owner_change(&transfer)?;

        let mut candidate = current.clone();
        {
            let current_owner = if device_owner {
                candidate.owners.device_owner.as_ref()
            } else {
                candidate.owners.profile_owners.get(&user_id)
            }
            .ok_or_else(|| {
                DevicePolicyError::IllegalState("owner disappeared during transfer".to_owned())
            })?;
            if current_owner.admin != source {
                return Err(DevicePolicyError::Security(
                    "ownership transfer source is no longer the current owner".to_owned(),
                ));
            }
            {
                let data = user_data_mut(&mut candidate, user_id);
                let mut old_admin = data.admins.remove(&source).ok_or_else(|| {
                    DevicePolicyError::IllegalState(
                        "transfer source is not an active admin".to_owned(),
                    )
                })?;
                old_admin.component = target.clone();
                old_admin.uid = target_info.uid;
                old_admin.uses_policies = target_info.uses_policies;
                old_admin.test_only = target_info.test_only;
                old_admin.supports_transfer_ownership = target_info.supports_transfer_ownership;
                data.admins.insert(target.clone(), old_admin);
                for component in &mut data.admin_order {
                    if *component == source {
                        *component = target.clone();
                    }
                }
                data.removing_admins.remove(&source);
            }
            if device_owner {
                let owner = candidate.owners.device_owner.as_mut().ok_or_else(|| {
                    DevicePolicyError::IllegalState(
                        "device owner disappeared during transfer".to_owned(),
                    )
                })?;
                owner.admin = target.clone();
            } else {
                let owner = candidate
                    .owners
                    .profile_owners
                    .get_mut(&user_id)
                    .ok_or_else(|| {
                        DevicePolicyError::IllegalState(
                            "profile owner disappeared during transfer".to_owned(),
                        )
                    })?;
                owner.admin = target.clone();
            }
            // Keep the boot-recovery journal authoritative through receiver enqueue.  API 34's
            // `postTransfer` deletes it only after TRANSFER_OWNERSHIP_COMPLETE was sent.
            candidate.transfer = Some(transfer);
            let mut effects = transfer_enforcing_admin_policies(
                &mut candidate,
                &enterprise_admin(source.clone(), user_id),
                &enterprise_admin(target.clone(), user_id),
            );
            let command = DevicePolicyEffect::AdminCommand {
                command: DeviceAdminCommand::OwnershipTransferComplete,
                admin: target.clone(),
                user_id,
                transfer_target: Some(source),
                transfer_extras: Some(transfer_extras),
            };
            let owner_changed = DevicePolicyEffect::OwnerChangedBroadcast {
                kind: if device_owner {
                    DevicePolicyOwnerChangedKind::DeviceOwner
                } else {
                    DevicePolicyOwnerChangedKind::ProfileOwner
                },
                user_id,
            };
            effects.extend([
                // `transferActiveAdminUncheckedLocked` persists the replacement ActiveAdmin and
                // schedules its enabled command before Owners publishes the new component.
                DevicePolicyEffect::AdminCommand {
                    command: DeviceAdminCommand::Enabled,
                    admin: target.clone(),
                    user_id,
                    transfer_target: None,
                    transfer_extras: None,
                },
                DevicePolicyEffect::OwnerMirrors(owner_snapshot(&candidate.owners)),
                DevicePolicyEffect::AdminService {
                    change: DeviceAdminServiceChange::Start,
                    target: DevicePolicyAdminServiceTarget::component(target),
                    user_id,
                },
                command,
                DevicePolicyEffect::FinalizeOwnershipTransfer { user_id },
                owner_changed,
                DevicePolicyEffect::InvalidateCaches { user_id },
            ]);
            self.store.save(&candidate)?;
            *current = candidate;
            Ok(DevicePolicyTransaction::new((), effects))
        }
    }

    /// `getTransferOwnershipBundle` is owner-only.  Package ownership is checked through the
    /// original Package authority using the untouched Binder caller identity, then the owner is
    /// rechecked while the DevicePolicy lock protects the AtomicFile read.  This preserves
    /// DPMS's atomic owner-check/read relation without calling Package while that lock is held.
    pub fn get_transfer_ownership_bundle(
        &self,
        caller: DevicePolicyCaller,
    ) -> Result<Option<DevicePolicyPersistableBundle>, DevicePolicyError> {
        let user_id = caller.user_id();
        let package_name = {
            let state = lock_state(self);
            state
                .owners
                .device_owner
                .as_ref()
                .filter(|owner| owner.user_id == user_id)
                .or_else(|| state.owners.profile_owners.get(&user_id))
                .map(|owner| owner.admin.package_name().to_owned())
        }
        .ok_or_else(|| {
            DevicePolicyError::Security(
                "only the current device or profile owner may read transfer ownership extras"
                    .to_owned(),
            )
        })?;
        if !self
            .identity
            .package_belongs_to_uid(caller, &package_name, user_id)?
        {
            return Err(DevicePolicyError::Security(
                "transfer ownership extras caller is not the current owner package".to_owned(),
            ));
        }
        let state = lock_state(self);
        let still_current_owner = state
            .owners
            .device_owner
            .as_ref()
            .filter(|owner| owner.user_id == user_id)
            .or_else(|| state.owners.profile_owners.get(&user_id))
            .map(|owner| owner.admin.package_name() == package_name)
            .unwrap_or(false);
        if !still_current_owner {
            return Err(DevicePolicyError::Security(
                "transfer ownership extras caller is no longer the current owner".to_owned(),
            ));
        }
        self.store.read_transfer_bundle(user_id)
    }

    /// Final transfer edge invoked after the incoming owner's
    /// `ACTION_TRANSFER_OWNERSHIP_COMPLETE` enqueue succeeds.  The target is revalidated under
    /// the DPMS lock before the boot-recovery journal is deleted.
    pub fn finalize_ownership_transfer(&self, user_id: UserId) -> Result<(), DevicePolicyError> {
        let mut state = lock_state(self);
        let transfer = state.transfer.as_ref().ok_or_else(|| {
            DevicePolicyError::IllegalState(
                "ownership transfer journal is absent at completion".to_owned(),
            )
        })?;
        if transfer.user_id != user_id {
            return Err(DevicePolicyError::IllegalState(format!(
                "ownership transfer completion user {user_id} does not match journal user {}",
                transfer.user_id
            )));
        }
        let current_target = if transfer.device_owner {
            state
                .owners
                .device_owner
                .as_ref()
                .filter(|owner| owner.user_id == user_id)
        } else {
            state.owners.profile_owners.get(&user_id)
        }
        .map(|owner| &owner.admin);
        if current_target != Some(&transfer.target) {
            return Err(DevicePolicyError::IllegalState(
                "ownership transfer target changed before journal completion".to_owned(),
            ));
        }
        self.store.delete_transfer_metadata()?;
        state.transfer = None;
        Ok(())
    }

    pub fn set_application_restrictions(
        &self,
        caller: DevicePolicyCaller,
        admin: ComponentName,
        package_name: String,
        user_id: UserId,
        restrictions: DevicePolicyBundle,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        let definition = policy::engine_definition(policy::APPLICATION_RESTRICTIONS)
            .expect("application restrictions definition");
        self.identity.validate_package_name(&package_name)?;
        // Do not let a caller inject the owner-local policy-key separators (or an empty package)
        // into persistent DevicePolicyEngine state.  DPMS validates the target package before it
        // reaches `PolicyDefinition.APPLICATION_RESTRICTIONS(packageName)`.
        policy::validate_engine_value(definition, Some(&package_name), None)?;
        self.require_existing_user(user_id)?;
        self.require_component_caller(caller, &admin, user_id)?;
        self.transact(move |state| {
            require_owner_admin(state, user_id, &admin)?;
            let enforcing = enterprise_admin(admin.clone(), user_id);
            let key = application_policy_key(&package_name);
            // DPMS treats a null or empty Bundle as removal of this admin's non-coexistable
            // policy.  The typed parcel has no null top-level Bundle, so an empty map carries
            // that same public API meaning; retaining it as an empty policy incorrectly leaks a
            // per-admin entry and prevents UserManager's legacy restriction from being cleared.
            let setting = !restrictions.is_empty();
            // `setBackwardsCompatibleAppRestrictions` writes the submitted non-empty Bundle,
            // even if another admin's insertion-ordered policy is the effective fallback.  Only
            // removal switches UserManager back to the first remaining per-admin value.
            let backwards_compatible_restrictions = setting.then(|| restrictions.clone());
            set_engine_policy_state(
                state,
                &key,
                definition,
                user_id,
                false,
                enforcing.clone(),
                setting.then_some(DevicePolicyPropertyValue::Bundle(restrictions)),
            );
            let backwards_compatible_restrictions = backwards_compatible_restrictions
                .or_else(|| effective_application_restrictions(state, user_id, &package_name));
            let mut effects = Vec::new();
            if setting {
                if let Some(effect) = register_engine_enforcing_admin(state, &enforcing) {
                    effects.push(effect);
                }
            } else if let Some(effect) = unregister_engine_enforcing_admin(state, &enforcing) {
                effects.push(effect);
            }
            // Application restrictions are a non-coexistable policy.  API 34 stores the
            // per-admin value and updates UserManager's compatibility projection, but does not
            // send PolicyUpdateReceiver set/changed callbacks for this policy family.
            effects.push(DevicePolicyEffect::ApplicationRestrictions {
                user_id,
                package_name,
                restrictions: backwards_compatible_restrictions,
            });
            Ok(((), effects))
        })
    }

    /// Internal DevicePolicy policy snapshot.  This does not itself authorize a Binder caller;
    /// use [`Self::application_restrictions_per_admin_for_caller`] at the Restrictions boundary.
    pub fn application_restrictions_for_user(
        &self,
        user_id: UserId,
        package_name: &str,
    ) -> Option<DevicePolicyBundle> {
        effective_application_restrictions(&lock_state(self), user_id, package_name)
    }

    fn application_restrictions_per_admin_for_user(
        &self,
        user_id: UserId,
        package_name: &str,
    ) -> Vec<DevicePolicyBundle> {
        per_admin_application_restrictions(&lock_state(self), user_id, package_name)
    }

    /// Exact `DevicePolicyManagerInternal.getApplicationRestrictionsPerAdminForUser` gate.
    ///
    /// The query retains the original Binder caller through the same-user/same-app check.  Only
    /// the system app-id and root may query another package or user.  In particular, a
    /// Restrictions host must not clear Binder identity before this method: doing so would turn
    /// every app request into a system query.  Its final same-process adapter calls this owner
    /// directly with the captured caller; it must not make a nested DevicePolicy Binder round
    /// trip that substitutes the system-server UID.
    pub fn application_restrictions_per_admin_for_caller(
        &self,
        caller: DevicePolicyCaller,
        user_id: UserId,
        package_name: &str,
    ) -> Result<Vec<DevicePolicyBundle>, DevicePolicyError> {
        let package_uid = self.identity.uid_for_package(package_name, user_id)?;
        let caller_matches_requested_package = caller.user_id() == user_id
            && package_uid
                .map(|package_uid| caller.is_same_app(package_uid))
                .unwrap_or(false);
        if !caller_matches_requested_package && !caller.is_system_or_root() {
            return Err(DevicePolicyError::Security(format!(
                "only system may read application restrictions for another user or app {package_name}"
            )));
        }
        Ok(self.application_restrictions_per_admin_for_user(user_id, package_name))
    }

    /// Legacy UserManager fallback for the per-admin query.  Callers must first use
    /// [`Self::application_restrictions_per_admin_for_caller`] under the original Binder
    /// identity, and invoke this only under a scoped `clearCallingIdentity` when that result is
    /// empty.  This keeps User's persisted application-restrictions authority downstream of
    /// DevicePolicy and prevents a Restrictions caller from gaining ambient system identity.
    pub fn legacy_application_restrictions_for_user(
        &self,
        user_id: UserId,
        package_name: &str,
    ) -> Result<Option<DevicePolicyBundle>, DevicePolicyError> {
        self.users
            .legacy_application_restrictions(user_id, package_name)
    }

    pub fn set_user_restriction(
        &self,
        caller: DevicePolicyCaller,
        request: UserRestrictionRequest,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        let UserRestrictionRequest {
            admin,
            admin_user_id,
            target_user_id,
            restriction,
            enabled,
            global,
        } = request;
        self.require_existing_user(admin_user_id)?;
        self.require_existing_user(target_user_id)?;
        self.require_component_caller(caller, &admin, admin_user_id)?;
        if !self.users.is_valid_user_restriction(&restriction)? {
            return Err(DevicePolicyError::IllegalArgument(format!(
                "{restriction} is not a valid Android user restriction"
            )));
        }
        let parent = self.users.parent_of(admin_user_id)?;
        if !global && admin_user_id != target_user_id && parent != Some(target_user_id) {
            return Err(DevicePolicyError::Security(
                "a profile-owner parent policy may only target its direct parent".to_owned(),
            ));
        }
        let affected_users = if global {
            self.users.users_affected_by_global_policy(target_user_id)?
        } else {
            vec![target_user_id]
        };
        self.transact(move |state| {
            require_owner_admin(state, admin_user_id, &admin)?;
            if global && !is_device_owner_component(&state.owners, admin_user_id, &admin) {
                return Err(DevicePolicyError::Security(
                    "global user restrictions require the device owner".to_owned(),
                ));
            }
            let key = user_restriction_policy_key(&restriction);
            let enforcing = enterprise_admin(admin.clone(), admin_user_id);
            let previous_global_resolved = state
                .engine
                .global
                .get(&key)
                .and_then(|policy| policy.resolved.clone());
            let observed_local_users = if global {
                state
                    .engine
                    .local
                    .iter()
                    .filter_map(|(user_id, policies)| {
                        policies.contains_key(&key).then_some(*user_id)
                    })
                    .collect::<Vec<_>>()
            } else {
                vec![target_user_id]
            };
            let previous_local_resolved = observed_local_users
                .iter()
                .map(|user_id| {
                    (
                        *user_id,
                        state
                            .engine
                            .local
                            .get(user_id)
                            .and_then(|policies| policies.get(&key))
                            .and_then(|policy| policy.resolved.clone()),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            let policies = if global {
                &mut state.engine.global
            } else {
                state.engine.local.entry(target_user_id).or_default()
            };
            if !enabled && !global && !policies.contains_key(&key) {
                // `removeLocalPolicy` returns before enforcement, callbacks, service lifetime,
                // or persistence when the local policy state does not exist.
                return Ok(((), Vec::new()));
            }
            if enabled {
                let policy = policies.entry(key.clone()).or_default();
                policy.non_coexistable = false;
                policy.upsert(
                    enforcing.clone(),
                    EnginePolicyValue::Property(DevicePolicyPropertyValue::Boolean(true)),
                );
            } else {
                let empty = if let Some(policy) = policies.get_mut(&key) {
                    policy.remove(&enforcing);
                    policy.policies.is_empty()
                } else {
                    false
                };
                if empty {
                    policies.remove(&key);
                }
            }
            refresh_engine_resolved_states(
                state,
                &key,
                policy::engine_definition(&key)
                    .expect("validated Android user-restriction definition"),
            );
            let admin_service_effect = if enabled {
                register_engine_enforcing_admin(state, &enforcing)
            } else {
                unregister_engine_enforcing_admin(state, &enforcing)
            };
            let mut effects = Vec::new();
            for affected_user_id in affected_users {
                effects.push(user_restriction_effect(state, affected_user_id));
            }
            let current_global_resolved = state
                .engine
                .global
                .get(&key)
                .and_then(|policy| policy.resolved.clone());
            if global && previous_global_resolved != current_global_resolved {
                effects.extend(policy_changed_effects(
                    state.engine.global.get(&key),
                    &enforcing,
                    &key,
                    USER_NULL,
                ));
            }
            for user_id in observed_local_users {
                let local_state = state
                    .engine
                    .local
                    .get(&user_id)
                    .and_then(|policies| policies.get(&key));
                let current_local_resolved = local_state.and_then(|policy| policy.resolved.clone());
                if previous_local_resolved.get(&user_id).cloned().flatten()
                    != current_local_resolved
                {
                    effects.extend(policy_changed_effects(
                        local_state,
                        &enforcing,
                        &key,
                        user_id,
                    ));
                    effects.extend(policy_changed_effects(
                        state.engine.global.get(&key),
                        &enforcing,
                        &key,
                        user_id,
                    ));
                }
            }
            effects.push(DevicePolicyEffect::PolicyUpdate(DevicePolicyUpdate {
                kind: POLICY_UPDATE_SET_RESULT,
                result: if enabled {
                    POLICY_UPDATE_RESULT_POLICY_SET
                } else {
                    POLICY_UPDATE_RESULT_POLICY_CLEARED
                },
                user_id: admin_user_id,
                target_user_id: if global { USER_NULL } else { target_user_id },
                global,
                policy_key: key,
                admin_package_name: admin.package_name().to_owned(),
                admin: Some(admin),
            }));
            if let Some(effect) = admin_service_effect {
                effects.push(effect);
            }
            Ok(((), effects))
        })
    }

    /// Applies Android 14 `ActiveAdmin` fields as one atomic owner transaction.  This is the
    /// native projection used by the password, keyguard, certificate, logging, networking,
    /// package, user-management, provisioning, and organization API families.
    pub fn set_admin_properties(
        &self,
        caller: DevicePolicyCaller,
        request: DevicePolicyAdminPropertyRequest,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        policy::validate_admin_properties(&request.properties)?;
        self.require_existing_user(request.admin_user_id)?;
        self.require_component_caller(caller, &request.admin, request.admin_user_id)?;
        if request.parent && self.users.parent_of(request.admin_user_id)?.is_none() {
            return Err(DevicePolicyError::Security(
                "a parent ActiveAdmin requires a managed-profile parent".to_owned(),
            ));
        }
        self.transact(move |state| {
            let owner = is_owner_component(&state.owners, request.admin_user_id, &request.admin);
            let data = state.users.get_mut(&request.admin_user_id).ok_or_else(|| {
                DevicePolicyError::IllegalArgument(format!(
                    "unknown user {}",
                    request.admin_user_id
                ))
            })?;
            let active = data.admins.get_mut(&request.admin).ok_or_else(|| {
                DevicePolicyError::Security("operation requires an active device admin".to_owned())
            })?;
            for property in &request.properties {
                if policy::admin_property_requires_owner(&property.name) && !owner {
                    return Err(DevicePolicyError::Security(format!(
                        "{} requires the active device or profile owner",
                        property.name
                    )));
                }
                if let Some(required_policy) =
                    policy::legacy_admin_policy_for_property(&property.name)
                {
                    if !active.uses_policies.contains(&required_policy) {
                        return Err(DevicePolicyError::Security(format!(
                            "{} was not declared by this device-admin receiver",
                            property.name
                        )));
                    }
                }
            }
            let target = if request.parent {
                let template = parent_admin_template(active);
                active
                    .parent
                    .get_or_insert_with(|| Box::new(template))
                    .as_mut()
            } else {
                active
            };
            apply_properties(&mut target.properties, &request.properties);
            let mut effects = property_effects(
                Some(request.admin.clone()),
                request.admin_user_id,
                request.parent,
                &request.properties,
                policy::admin_property_domain,
            );
            effects.extend(request.properties.iter().map(|property| {
                DevicePolicyEffect::PolicyUpdate(DevicePolicyUpdate {
                    kind: POLICY_UPDATE_SET_RESULT,
                    result: POLICY_UPDATE_RESULT_SUCCESS,
                    user_id: request.admin_user_id,
                    target_user_id: request.admin_user_id,
                    global: false,
                    policy_key: format!("activeAdmin:{}", property.name),
                    admin_package_name: request.admin.package_name().to_owned(),
                    admin: Some(request.admin.clone()),
                })
            }));
            effects.push(DevicePolicyEffect::InvalidateCaches {
                user_id: request.admin_user_id,
            });
            Ok(((), effects))
        })
    }

    pub fn get_admin_properties(
        &self,
        caller: DevicePolicyCaller,
        admin: &ComponentName,
        admin_user_id: UserId,
        parent: bool,
    ) -> Result<Vec<DevicePolicyProperty>, DevicePolicyError> {
        self.require_existing_user(admin_user_id)?;
        self.require_component_caller(caller, admin, admin_user_id)?;
        let state = lock_state(self);
        let active = state
            .users
            .get(&admin_user_id)
            .and_then(|data| data.admins.get(admin))
            .ok_or_else(|| {
                DevicePolicyError::Security("operation requires an active device admin".to_owned())
            })?;
        let properties = if parent {
            active.parent.as_ref().map(|parent| &parent.properties)
        } else {
            Some(&active.properties)
        };
        Ok(property_snapshot(properties))
    }

    /// Atomically updates Android 14 `DevicePolicyData` state.  Mutations remain owner-only and
    /// are dispatched to the original subsystem only after the JournaledFile commit.
    pub fn set_user_properties(
        &self,
        caller: DevicePolicyCaller,
        request: DevicePolicyUserPropertyRequest,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        policy::validate_data_properties(&request.properties)?;
        if request
            .properties
            .iter()
            .any(|property| property.name == "bypass-role-qualifications")
        {
            return Err(DevicePolicyError::Security(
                "role qualification state may only be changed by MANAGE_ROLE_HOLDERS".to_owned(),
            ));
        }
        self.require_existing_user(request.admin_user_id)?;
        self.require_existing_user(request.target_user_id)?;
        self.require_component_caller(caller, &request.admin, request.admin_user_id)?;
        self.require_cross_user(caller, request.target_user_id)?;
        let parent = self.users.parent_of(request.admin_user_id)?;
        self.transact(move |state| {
            require_owner_admin(state, request.admin_user_id, &request.admin)?;
            let device_owner =
                is_device_owner_component(&state.owners, request.admin_user_id, &request.admin);
            if request.target_user_id != request.admin_user_id
                && parent != Some(request.target_user_id)
                && !device_owner
            {
                return Err(DevicePolicyError::Security(
                    "profile-owner DevicePolicyData may only target its direct parent".to_owned(),
                ));
            }
            let data = user_data_mut(state, request.target_user_id);
            apply_data_properties(data, &request.properties)?;
            let mut effects = property_effects(
                Some(request.admin),
                request.target_user_id,
                false,
                &request.properties,
                policy::data_property_domain,
            );
            effects.push(DevicePolicyEffect::InvalidateCaches {
                user_id: request.target_user_id,
            });
            Ok(((), effects))
        })
    }

    pub fn get_user_properties(
        &self,
        caller: DevicePolicyCaller,
        admin: &ComponentName,
        admin_user_id: UserId,
        target_user_id: UserId,
    ) -> Result<Vec<DevicePolicyProperty>, DevicePolicyError> {
        self.require_existing_user(target_user_id)?;
        self.require_component_caller(caller, admin, admin_user_id)?;
        self.require_cross_user(caller, target_user_id)?;
        let state = lock_state(self);
        require_owner_admin(&state, admin_user_id, admin)?;
        Ok(state
            .users
            .get(&target_user_id)
            .map(data_property_snapshot)
            .unwrap_or_default())
    }

    pub fn reset_device_policy_management_role_qualification(
        &self,
        caller: DevicePolicyCaller,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        if !self
            .identity
            .has_calling_permission(caller, PERMISSION_MANAGE_ROLE_HOLDERS)?
        {
            return Err(DevicePolicyError::Security(
                "resetting DPM role qualification requires MANAGE_ROLE_HOLDERS".to_owned(),
            ));
        }
        self.transact(|state| {
            let changed = user_data_mut(state, USER_SYSTEM)
                .properties
                .remove("bypass-role-qualifications")
                .is_some();
            Ok((
                (),
                changed
                    .then_some(DevicePolicyEffect::InvalidateCaches {
                        user_id: USER_SYSTEM,
                    })
                    .into_iter()
                    .collect(),
            ))
        })
    }

    pub fn should_allow_bypassing_device_policy_management_role_qualification(
        &self,
        caller: DevicePolicyCaller,
    ) -> Result<bool, DevicePolicyError> {
        if !self
            .identity
            .has_calling_permission(caller, PERMISSION_MANAGE_ROLE_HOLDERS)?
        {
            return Err(DevicePolicyError::Security(
                "querying DPM role qualification requires MANAGE_ROLE_HOLDERS".to_owned(),
            ));
        }
        let persisted_bypass = {
            let state = lock_state(self);
            state
                .users
                .get(&USER_SYSTEM)
                .and_then(current_device_policy_management_role_holder)
                .is_some()
        };
        if persisted_bypass {
            return Ok(true);
        }
        self.users
            .may_bypass_device_policy_management_role_qualification()
    }

    /// Persists Android 14 `OwnersData` records in their own AtomicFile.  Only the active device
    /// owner can mutate these device-wide records; a profile owner cannot acquire this authority
    /// merely by naming user 0.
    pub fn set_owner_properties(
        &self,
        caller: DevicePolicyCaller,
        request: DevicePolicyOwnerPropertyRequest,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        policy::validate_owner_properties(&request.properties)?;
        self.require_existing_user(request.owner_user_id)?;
        self.require_component_caller(caller, &request.admin, request.owner_user_id)?;
        self.transact(move |state| {
            if !is_device_owner_component(&state.owners, request.owner_user_id, &request.admin) {
                return Err(DevicePolicyError::Security(
                    "OwnersData mutations require the current device owner".to_owned(),
                ));
            }
            apply_properties(&mut state.owners.properties, &request.properties);
            let mut effects = property_effects(
                Some(request.admin.clone()),
                request.owner_user_id,
                false,
                &request.properties,
                policy::owner_property_domain,
            );
            effects.extend(request.properties.iter().map(|property| {
                DevicePolicyEffect::PolicyUpdate(DevicePolicyUpdate {
                    kind: POLICY_UPDATE_SET_RESULT,
                    result: POLICY_UPDATE_RESULT_SUCCESS,
                    user_id: request.owner_user_id,
                    target_user_id: USER_NULL,
                    global: true,
                    policy_key: format!("ownersData:{}", property.name),
                    admin_package_name: request.admin.package_name().to_owned(),
                    admin: Some(request.admin.clone()),
                })
            }));
            effects.push(DevicePolicyEffect::InvalidateCaches {
                user_id: request.owner_user_id,
            });
            Ok(((), effects))
        })
    }

    pub fn get_owner_properties(
        &self,
        caller: DevicePolicyCaller,
        admin: &ComponentName,
        owner_user_id: UserId,
    ) -> Result<Vec<DevicePolicyProperty>, DevicePolicyError> {
        self.require_existing_user(owner_user_id)?;
        self.require_component_caller(caller, admin, owner_user_id)?;
        let state = lock_state(self);
        if !is_device_owner_component(&state.owners, owner_user_id, admin) {
            return Err(DevicePolicyError::Security(
                "OwnersData queries require the current device owner".to_owned(),
            ));
        }
        Ok(property_snapshot(Some(&state.owners.properties)))
    }

    /// Android 14 DevicePolicyEngine set/clear path.  It carries the actual policy identifier,
    /// policy-key argument, scope, and typed serializer value rather than inventing a common
    /// settings interface outside the DevicePolicy owner.
    pub fn set_engine_policy(
        &self,
        caller: DevicePolicyCaller,
        request: DevicePolicyEngineRequest,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        let definition = policy::engine_definition(&request.identifier).ok_or_else(|| {
            DevicePolicyError::IllegalArgument(format!(
                "{} is not an Android 14 DevicePolicyEngine definition",
                request.identifier
            ))
        })?;
        policy::validate_engine_value(
            definition,
            request.key_argument.as_deref(),
            request.value.as_ref(),
        )?;
        self.require_existing_user(request.admin_user_id)?;
        self.require_existing_user(request.target_user_id)?;
        self.require_component_caller(caller, &request.admin, request.admin_user_id)?;
        self.require_cross_user(caller, request.target_user_id)?;
        let parent = self.users.parent_of(request.admin_user_id)?;
        let affected_users = if request.global {
            self.users
                .users_affected_by_global_policy(request.target_user_id)?
        } else {
            vec![request.target_user_id]
        };
        let inheriting_users = if !request.global && definition.inheritable() {
            self.users.inheriting_profiles_of(request.target_user_id)?
        } else {
            Vec::new()
        };
        self.transact(move |state| {
            require_owner_admin(state, request.admin_user_id, &request.admin)?;
            let is_device_owner =
                is_device_owner_component(&state.owners, request.admin_user_id, &request.admin);
            if request.global && !is_device_owner {
                return Err(DevicePolicyError::Security(
                    "global DevicePolicyEngine policies require the device owner".to_owned(),
                ));
            }
            if definition.global_only() && !request.global {
                return Err(DevicePolicyError::IllegalArgument(
                    "this Android policy definition is global-only".to_owned(),
                ));
            }
            if definition.local_only() && request.global {
                return Err(DevicePolicyError::IllegalArgument(
                    "this Android policy definition is local-only".to_owned(),
                ));
            }
            if !request.global
                && request.target_user_id != request.admin_user_id
                && parent != Some(request.target_user_id)
                && !is_device_owner
            {
                return Err(DevicePolicyError::Security(
                    "profile-owner policy may only target its direct parent".to_owned(),
                ));
            }
            let key =
                policy::engine_storage_key(&request.identifier, request.key_argument.as_deref());
            let enforcing = enterprise_admin(request.admin.clone(), request.admin_user_id);
            let scoped_policy_existed = if request.global {
                state.engine.global.contains_key(&key)
            } else {
                state
                    .engine
                    .local
                    .get(&request.target_user_id)
                    .map(|policies| policies.contains_key(&key))
                    .unwrap_or(false)
            };
            if request.value.is_none() && !request.global && !scoped_policy_existed {
                // API-34 `removeLocalPolicy` is an exact no-op when the local PolicyState does
                // not exist: it sends neither a clear result nor an enforcement callback.
                return Ok(((), Vec::new()));
            }
            let inheriting_users = if request.value.is_none() {
                inheriting_users
                    .into_iter()
                    .filter(|user_id| {
                        state
                            .engine
                            .local
                            .get(user_id)
                            .map(|policies| policies.contains_key(&key))
                            .unwrap_or(false)
                    })
                    .collect::<Vec<_>>()
            } else {
                inheriting_users
            };
            let mut observed_local_users = if request.global {
                state
                    .engine
                    .local
                    .iter()
                    .filter_map(|(user_id, policies)| {
                        policies.contains_key(&key).then_some(*user_id)
                    })
                    .collect::<Vec<_>>()
            } else {
                let mut users = vec![request.target_user_id];
                users.extend(inheriting_users.iter().copied());
                users
            };
            observed_local_users.sort_unstable();
            observed_local_users.dedup();
            let previous_global_resolved = state
                .engine
                .global
                .get(&key)
                .and_then(|policy| policy.resolved.clone());
            let previous_local_resolved = observed_local_users
                .iter()
                .map(|user_id| {
                    (
                        *user_id,
                        state
                            .engine
                            .local
                            .get(user_id)
                            .and_then(|policies| policies.get(&key))
                            .and_then(|policy| policy.resolved.clone()),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            set_engine_policy_state(
                state,
                &key,
                definition,
                request.target_user_id,
                request.global,
                enforcing.clone(),
                request.value.clone(),
            );
            for inheriting_user_id in &inheriting_users {
                set_engine_policy_state(
                    state,
                    &key,
                    definition,
                    *inheriting_user_id,
                    false,
                    enforcing.clone(),
                    request.value.clone(),
                );
            }
            let admin_service_effect = if request.value.is_some() {
                register_engine_enforcing_admin(state, &enforcing)
            } else {
                unregister_engine_enforcing_admin(state, &enforcing)
            };
            let mut effects = Vec::new();
            let mut local_engine_users = if request.global {
                // A global policy is applied once to USER_ALL.  API 34 recomputes a per-user
                // resolved value only for users that already have this same local PolicyState.
                state
                    .engine
                    .local
                    .iter()
                    .filter_map(|(user_id, policies)| {
                        policies.contains_key(&key).then_some(*user_id)
                    })
                    .collect::<Vec<_>>()
            } else {
                let mut users = vec![request.target_user_id];
                users.extend(inheriting_users);
                users
            };
            local_engine_users.sort_unstable();
            local_engine_users.dedup();
            // AOSP applies a global policy once to USER_ALL, then recomputes each affected local
            // state so that a user's local policy can override that same admin's global entry.
            if request.global {
                effects.push(DevicePolicyEffect::EnginePolicy(resolved_engine_policy(
                    state,
                    &request.identifier,
                    request.key_argument.as_deref(),
                    USER_NULL,
                    true,
                )));
            }
            for user_id in local_engine_users.iter().copied() {
                if !request.global || !definition.global_only() {
                    effects.push(DevicePolicyEffect::EnginePolicy(resolved_engine_policy(
                        state,
                        &request.identifier,
                        request.key_argument.as_deref(),
                        user_id,
                        false,
                    )));
                }
                if request.identifier == policy::APPLICATION_RESTRICTIONS {
                    if let Some(package_name) = request.key_argument.as_ref() {
                        effects.push(DevicePolicyEffect::ApplicationRestrictions {
                            user_id,
                            package_name: package_name.clone(),
                            restrictions: effective_application_restrictions(
                                state,
                                user_id,
                                package_name,
                            ),
                        });
                    }
                }
            }
            if definition.user_restriction() {
                let mut restriction_users = if request.global {
                    affected_users
                } else {
                    local_engine_users.clone()
                };
                restriction_users.sort_unstable();
                restriction_users.dedup();
                effects.extend(
                    restriction_users
                        .into_iter()
                        .map(|user_id| user_restriction_effect(state, user_id)),
                );
            }
            if !definition.non_coexistable() {
                let current_global_resolved = state
                    .engine
                    .global
                    .get(&key)
                    .and_then(|policy| policy.resolved.clone());
                if request.global && previous_global_resolved != current_global_resolved {
                    effects.extend(policy_changed_effects(
                        state.engine.global.get(&key),
                        &enforcing,
                        &key,
                        USER_NULL,
                    ));
                }
                for user_id in local_engine_users.iter().copied() {
                    let local_state = state
                        .engine
                        .local
                        .get(&user_id)
                        .and_then(|policies| policies.get(&key));
                    let current_local_resolved =
                        local_state.and_then(|policy| policy.resolved.clone());
                    if previous_local_resolved.get(&user_id).cloned().flatten()
                        != current_local_resolved
                    {
                        effects.extend(policy_changed_effects(
                            local_state,
                            &enforcing,
                            &key,
                            user_id,
                        ));
                        effects.extend(policy_changed_effects(
                            state.engine.global.get(&key),
                            &enforcing,
                            &key,
                            user_id,
                        ));
                    }
                }
                let result_for = |target_user_id| match request.value.as_ref() {
                    None => POLICY_UPDATE_RESULT_POLICY_CLEARED,
                    Some(value) => {
                        let applied = if request.global {
                            global_engine_value_applied(
                                state,
                                &request.identifier,
                                request.key_argument.as_deref(),
                                value,
                            )
                        } else {
                            engine_value_applied_on_user(
                                state,
                                &request.identifier,
                                request.key_argument.as_deref(),
                                target_user_id,
                                value,
                            )
                        };
                        if applied {
                            POLICY_UPDATE_RESULT_POLICY_SET
                        } else {
                            POLICY_UPDATE_RESULT_CONFLICTING_ADMIN_POLICY
                        }
                    }
                };
                let result_users = if request.global {
                    vec![USER_NULL]
                } else {
                    local_engine_users
                };
                effects.extend(result_users.into_iter().map(|target_user_id| {
                    DevicePolicyEffect::PolicyUpdate(DevicePolicyUpdate {
                        kind: POLICY_UPDATE_SET_RESULT,
                        result: result_for(target_user_id),
                        user_id: request.admin_user_id,
                        target_user_id,
                        global: request.global,
                        policy_key: key.clone(),
                        admin_package_name: request.admin.package_name().to_owned(),
                        admin: Some(request.admin.clone()),
                    })
                }));
            }
            if let Some(effect) = admin_service_effect {
                effects.push(effect);
            }
            Ok(((), effects))
        })
    }

    pub fn get_engine_policy(
        &self,
        caller: DevicePolicyCaller,
        request: DevicePolicyEngineRequest,
    ) -> Result<Option<DevicePolicyPropertyValue>, DevicePolicyError> {
        let definition = policy::engine_definition(&request.identifier).ok_or_else(|| {
            DevicePolicyError::IllegalArgument("unknown Android policy definition".to_owned())
        })?;
        policy::validate_engine_value(definition, request.key_argument.as_deref(), None)?;
        self.require_existing_user(request.admin_user_id)?;
        self.require_existing_user(request.target_user_id)?;
        if definition.global_only() && !request.global {
            return Err(DevicePolicyError::IllegalArgument(
                "this Android policy definition is global-only".to_owned(),
            ));
        }
        if definition.local_only() && request.global {
            return Err(DevicePolicyError::IllegalArgument(
                "this Android policy definition is local-only".to_owned(),
            ));
        }
        self.require_component_caller(caller, &request.admin, request.admin_user_id)?;
        self.require_cross_user(caller, request.target_user_id)?;
        let state = lock_state(self);
        require_owner_admin(&state, request.admin_user_id, &request.admin)?;
        Ok(resolved_engine_policy(
            &state,
            &request.identifier,
            request.key_argument.as_deref(),
            request.target_user_id,
            request.global,
        )
        .value)
    }

    pub fn user_restriction_enabled(
        &self,
        caller: DevicePolicyCaller,
        user_id: UserId,
        restriction: &str,
    ) -> Result<bool, DevicePolicyError> {
        self.require_internal(caller)?;
        Ok(effective_user_restrictions(&lock_state(self), user_id).contains(restriction))
    }

    pub fn set_restrictions_provider(
        &self,
        caller: DevicePolicyCaller,
        admin: ComponentName,
        provider: Option<ComponentName>,
        user_id: UserId,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        self.require_existing_user(user_id)?;
        self.require_component_caller(caller, &admin, user_id)?;
        self.transact(move |state| {
            // `setRestrictionsProvider(who, permissionProvider)` authorizes `who`, while the
            // stored provider may be a distinct component and may be null to clear it.
            require_owner_admin(state, user_id, &admin)?;
            user_data_mut(state, user_id).restrictions_provider = provider;
            Ok(((), vec![DevicePolicyEffect::InvalidateCaches { user_id }]))
        })
    }

    /// Internal handoff queried by RestrictionsManagerService after it has captured the requesting
    /// app identity.  The restrictions provider remains DevicePolicyData state.
    pub fn restrictions_provider_for_user(&self, user_id: UserId) -> Option<ComponentName> {
        lock_state(self)
            .users
            .get(&user_id)
            .and_then(|data| data.restrictions_provider.clone())
    }

    pub fn get_restrictions_provider(
        &self,
        caller: DevicePolicyCaller,
        user_id: UserId,
    ) -> Result<Option<ComponentName>, DevicePolicyError> {
        self.require_internal(caller)?;
        Ok(self.restrictions_provider_for_user(user_id))
    }

    pub fn on_lifecycle(
        &self,
        caller: DevicePolicyCaller,
        lifecycle: DevicePolicyLifecycle,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        self.require_internal(caller)?;
        if lifecycle.kind == LIFECYCLE_ROLE_CHANGED {
            return self.on_role_changed(lifecycle);
        }
        if lifecycle.kind == LIFECYCLE_USER_STARTING {
            return Err(DevicePolicyError::Environment(
                "UserStarting requires its constructor-retained live receiver".to_owned()));
        }
        if lifecycle.kind == LIFECYCLE_PACKAGE_ADDED {
            let package_name = lifecycle.package_name.ok_or_else(|| {
                DevicePolicyError::IllegalArgument(
                    "package-added lifecycle event lacks package name".to_owned(),
                )
            })?;
            self.identity.validate_package_name(&package_name)?;
            let suspend_personal_apps = lock_state(self)
                .users
                .get(&lifecycle.user_id)
                .map(|data| data.apps_suspended)
                .unwrap_or(false);
            if !suspend_personal_apps {
                return Ok(DevicePolicyTransaction::new((), Vec::new()));
            }
            return Ok(DevicePolicyTransaction::new(
                (),
                vec![DevicePolicyEffect::NewPackageInstalled {
                    user_id: lifecycle.user_id,
                    package_name,
                }],
            ));
        }
        if lifecycle.kind == LIFECYCLE_USER_UNLOCKED {
            // handleOnUserUnlocked only reads the original per-user disclaimer under
            // getLockObject; it does not run the policy mutation/save transaction.
            let _monitor = self.monitor.enter();
            let mut state = lock_state(self);
            let data = state.users.entry(lifecycle.user_id).or_insert_with(||
                DevicePolicyData { user_id: lifecycle.user_id, ..DevicePolicyData::default() });
            let needed = matches!(data.properties.get("new-user-disclaimer"),
                Some(DevicePolicyPropertyValue::String(Some(value))) if value == "needed");
            return Ok(DevicePolicyTransaction::new((), if needed {
                vec![DevicePolicyEffect::UserUnlocked { user_id: lifecycle.user_id }]
            } else { Vec::new() }));
        }
        let changed_admins = if lifecycle.kind == LIFECYCLE_PACKAGE_CHANGED {
            if let Some(package_name) = lifecycle.package_name.as_ref() {
                self.identity.validate_package_name(package_name)?;
            }
            let components = lock_state(self)
                .users
                .get(&lifecycle.user_id)
                .map(|data| {
                    data.admin_order
                        .iter()
                        .filter(|component| {
                            lifecycle
                                .package_name
                                .as_ref()
                                .map_or(true, |package_name| {
                                    component.package_name() == package_name
                                })
                        })
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let mut resolved = BTreeMap::new();
            for component in components {
                resolved.insert(
                    component.clone(),
                    self.identity
                        .resolve_device_admin(lifecycle.user_id, &component)?,
                );
            }
            Some(resolved)
        } else {
            None
        };
        let changed_delegates = if lifecycle.kind == LIFECYCLE_PACKAGE_CHANGED {
            let packages = lock_state(self)
                .users
                .get(&lifecycle.user_id)
                .map(|data| {
                    data.delegations
                        .keys()
                        .filter(|package_name| {
                            lifecycle
                                .package_name
                                .as_ref()
                                .map_or(true, |changed| changed == *package_name)
                        })
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let mut installed = BTreeMap::new();
            for package_name in packages {
                // `isRemovedPackage` catches Package's RemoteException and leaves the delegate
                // untouched.  A failed Package lookup is therefore not evidence that authority
                // disappeared; only the authoritative not-found result removes the record.
                let exists = self
                    .identity
                    .uid_for_package(&package_name, lifecycle.user_id)
                    .map(|uid| uid.is_some())
                    .unwrap_or(true);
                installed.insert(package_name, exists);
            }
            Some(installed)
        } else {
            None
        };
        let user_runtime_flags = matches!(
            lifecycle.kind,
            LIFECYCLE_USER_UNLOCKING | LIFECYCLE_USER_STOPPING
        )
        .then(|| {
            Ok::<_, DevicePolicyError>((
                self.identity.device_policy_permission_check_enabled()?,
                self.identity.policy_engine_for_finance_enabled()?,
            ))
        })
        .transpose()?;
        let removed_user = (lifecycle.kind == LIFECYCLE_USER_REMOVED).then_some(lifecycle.user_id);
        let transaction = self.transact(move |state| {
            let mut effects = Vec::new();
            match lifecycle.kind {
                LIFECYCLE_USER_UNLOCKING => {
                    if let Some(component) = owner_component_for_user(state, lifecycle.user_id) {
                        effects.push(DevicePolicyEffect::AdminService {
                            change: DeviceAdminServiceChange::Start,
                            target: DevicePolicyAdminServiceTarget::component(component),
                            user_id: lifecycle.user_id,
                        });
                    }
                    let (permission_check_enabled, policy_engine_enabled) =
                        user_runtime_flags.expect("user-unlocking runtime flags were sampled");
                    if permission_check_enabled || policy_engine_enabled {
                        for admin in engine_admins_for_user(state, lifecycle.user_id) {
                            if !matches!(&admin.authority, EnforcingAuthority::Enterprise) {
                                effects.push(DevicePolicyEffect::AdminService {
                                    change: DeviceAdminServiceChange::Start,
                                    target: DevicePolicyAdminServiceTarget::enforcing_admin(&admin),
                                    user_id: lifecycle.user_id,
                                });
                            }
                        }
                    }
                }
                LIFECYCLE_USER_STOPPING => {
                    if let Some(component) = owner_component_for_user(state, lifecycle.user_id) {
                        effects.push(DevicePolicyEffect::AdminService {
                            change: DeviceAdminServiceChange::Stop,
                            target: DevicePolicyAdminServiceTarget::component(component),
                            user_id: lifecycle.user_id,
                        });
                    }
                    let (permission_check_enabled, policy_engine_enabled) =
                        user_runtime_flags.expect("user-stopping runtime flags were sampled");
                    if permission_check_enabled || policy_engine_enabled {
                        for admin in engine_admins_for_user(state, lifecycle.user_id) {
                            if !matches!(&admin.authority, EnforcingAuthority::Enterprise) {
                                effects.push(DevicePolicyEffect::AdminService {
                                    change: DeviceAdminServiceChange::Stop,
                                    target: DevicePolicyAdminServiceTarget::enforcing_admin(&admin),
                                    user_id: lifecycle.user_id,
                                });
                            }
                        }
                    }
                }
                LIFECYCLE_PACKAGE_CHANGED => {
                    let package_name = lifecycle.package_name;
                    let mut removed_admin = false;
                    for (component, resolved) in changed_admins
                        .as_ref()
                        .expect("package-changed reconciliation prepared before owner lock")
                    {
                        let owner_component =
                            is_owner_component(&state.owners, lifecycle.user_id, component);
                        if let Some(resolved) =
                            resolved.as_ref().filter(|info| valid_admin_receiver(info))
                        {
                            if let Some(admin) = state
                                .users
                                .get_mut(&lifecycle.user_id)
                                .and_then(|data| data.admins.get_mut(component))
                            {
                                admin.uid = resolved.uid;
                                if owner_component {
                                    admin.uses_policies = resolved.uses_policies.clone();
                                }
                                admin.test_only = resolved.test_only;
                                admin.supports_transfer_ownership =
                                    resolved.supports_transfer_ownership;
                            }
                            if owner_component {
                                effects.push(DevicePolicyEffect::AdminService {
                                    change: DeviceAdminServiceChange::Start,
                                    target: DevicePolicyAdminServiceTarget::component(
                                        component.clone(),
                                    ),
                                    user_id: lifecycle.user_id,
                                });
                            }
                        } else {
                            removed_admin = true;
                            effects.extend(remove_admin_artifacts(
                                state,
                                lifecycle.user_id,
                                component,
                            ));
                            effects.push(DevicePolicyEffect::AdminService {
                                change: DeviceAdminServiceChange::Stop,
                                target: DevicePolicyAdminServiceTarget::component(
                                    component.clone(),
                                ),
                                user_id: lifecycle.user_id,
                            });
                        }
                    }
                    if let Some(data) = state.users.get_mut(&lifecycle.user_id) {
                        for (delegate, installed) in changed_delegates
                            .as_ref()
                            .expect("package-changed delegate checks prepared before owner lock")
                        {
                            if !installed {
                                data.delegations.remove(delegate);
                            }
                        }
                    }
                    if removed_admin {
                        effects.retain(|effect| {
                            !matches!(
                                effect,
                                DevicePolicyEffect::UserRestrictions { user_id, .. }
                                    if *user_id == lifecycle.user_id
                            )
                        });
                        effects.push(user_restriction_effect(state, lifecycle.user_id));
                    }
                    let engine_admins = match package_name.as_deref() {
                        Some(package_name) => {
                            engine_admins_for_package(state, lifecycle.user_id, package_name)
                        }
                        None => engine_admins_for_user(state, lifecycle.user_id),
                    };
                    for admin in engine_admins {
                        if !matches!(&admin.authority, EnforcingAuthority::Enterprise) {
                            effects.push(DevicePolicyEffect::AdminService {
                                change: DeviceAdminServiceChange::Start,
                                target: DevicePolicyAdminServiceTarget::enforcing_admin(&admin),
                                user_id: lifecycle.user_id,
                            });
                        }
                    }
                }
                LIFECYCLE_PACKAGE_REMOVED => {
                    let package_name = lifecycle.package_name.ok_or_else(|| {
                        DevicePolicyError::IllegalArgument(
                            "package lifecycle event lacks package name".to_owned(),
                        )
                    })?;
                    let components = state
                        .users
                        .get(&lifecycle.user_id)
                        .map(|data| {
                            data.admin_order
                                .iter()
                                .filter(|component| component.package_name() == package_name)
                                .cloned()
                                .collect::<Vec<_>>()
                        })
                        .unwrap_or_default();
                    let removed_admin = !components.is_empty();
                    if let Some(data) = state.users.get_mut(&lifecycle.user_id) {
                        data.delegations.remove(&package_name);
                    }
                    for component in components {
                        effects.extend(remove_admin_artifacts(
                            state,
                            lifecycle.user_id,
                            &component,
                        ));
                        effects.push(DevicePolicyEffect::AdminService {
                            change: DeviceAdminServiceChange::Stop,
                            target: DevicePolicyAdminServiceTarget::component(component),
                            user_id: lifecycle.user_id,
                        });
                    }
                    // Role/permission policy setters do not necessarily have an ActiveAdmin
                    // component, so package removal must clean their engine records explicitly.
                    let engine_admins =
                        engine_admins_for_package(state, lifecycle.user_id, &package_name);
                    let policy_admin_removed = !engine_admins.is_empty();
                    for admin in engine_admins {
                        effects.extend(remove_enforcing_admin_policies(state, &admin));
                    }
                    if removed_admin || policy_admin_removed {
                        effects.retain(|effect| {
                            !matches!(
                                effect,
                                DevicePolicyEffect::UserRestrictions { user_id, .. }
                                    if *user_id == lifecycle.user_id
                            )
                        });
                        effects.push(user_restriction_effect(state, lifecycle.user_id));
                    }
                    // `handlePackagesChanged` removes a missing ActiveAdmin and then lets the
                    // policy engine discard that package's policies.  It deliberately does not
                    // clear `Owners`: owner removal has its own authorized clear/user-removal
                    // paths, and an unexpected missing owner package must remain diagnosable as
                    // the same inconsistent AOSP state rather than silently deprovisioning the
                    // device here.
                }
                LIFECYCLE_USER_REMOVED => {
                    self.policy_cache.on_user_removed(lifecycle.user_id);
                    if let Some(data) = state.users.remove(&lifecycle.user_id) {
                        for component in data.admin_order {
                            effects.push(DevicePolicyEffect::AdminService {
                                change: DeviceAdminServiceChange::Stop,
                                target: DevicePolicyAdminServiceTarget::component(component),
                                user_id: lifecycle.user_id,
                            });
                        }
                    }
                    // `DevicePolicyEngine.handleUserRemoved` also removes global and other-user
                    // local policies set by every enforcing admin that belonged to this user.
                    // Do this before dropping the per-user map so role/permission records without
                    // an ActiveAdmin component receive the same cleanup.
                    for admin in engine_admins_for_user(state, lifecycle.user_id) {
                        effects.extend(remove_enforcing_admin_policies(state, &admin));
                    }
                    state.engine.local.remove(&lifecycle.user_id);
                    state.engine.enforcing_admins.remove(&lifecycle.user_id);
                    let removed_device_owner_package = state
                        .owners
                        .device_owner
                        .as_ref()
                        .filter(|owner| owner.user_id == lifecycle.user_id)
                        .map(|owner| owner.admin.package_name().to_owned());
                    if let Some(package_name) = removed_device_owner_package {
                        state.owners.device_owner = None;
                        // `device-owner-type` is keyed by the owner package in the separate
                        // OwnersData AtomicFile.  Leaving it behind after user deletion turns a
                        // removed owner into durable provisioning state on the next boot.
                        state.owners.device_owner_types.remove(&package_name);
                    }
                    state.owners.profile_owners.remove(&lifecycle.user_id);
                    effects.push(DevicePolicyEffect::OwnerMirrors(owner_snapshot(
                        &state.owners,
                    )));
                }
                kind => {
                    return Err(DevicePolicyError::IllegalArgument(format!(
                        "unknown DevicePolicy lifecycle event {kind}"
                    )))
                }
            }
            Ok(((), effects))
        })?;
        if let Some(user_id) = removed_user {
            self.store.delete_user_data(user_id)?;
            self.store.delete_transfer_bundle(user_id)?;
        }
        Ok(transaction)
    }

    /// API-34's one USER_ALL role observer first hands every event to DevicePolicyEngine, then
    /// runs the management-role or financed-kiosk branch for those exact role names.
    fn on_role_changed(
        &self,
        lifecycle: DevicePolicyLifecycle,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        let role_name = lifecycle.role_name.ok_or_else(|| {
            DevicePolicyError::IllegalArgument(
                "DevicePolicy role lifecycle event lacks its role name".to_owned(),
            )
        })?;
        match role_name.as_str() {
            DEVICE_LOCK_CONTROLLER_ROLE => {
                self.handle_device_lock_controller_role_changed(lifecycle.user_id)
            }
            DEVICE_POLICY_MANAGEMENT_ROLE => {
                self.handle_device_policy_management_role_changed(lifecycle.user_id)
            }
            FINANCED_DEVICE_KIOSK_ROLE => self.handle_financed_device_kiosk_role_changed(),
            _ => Ok(DevicePolicyTransaction::new((), Vec::new())),
        }
    }

    /// DevicePolicyEngine's role-only branch. Holder lookup occurs before the owner lock, then
    /// the persisted role EnforcingAdmin is refreshed and a lost controller is removed.
    fn handle_device_lock_controller_role_changed(
        &self,
        user_id: UserId,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        let identities = {
            let state = lock_state(self);
            role_admin_identities(&state, user_id)
                .into_iter()
                .filter(|package_name| {
                    role_admin_had_authority(
                        &state,
                        package_name,
                        user_id,
                        DEVICE_LOCK_CONTROLLER_ROLE,
                    )
                })
                .collect::<BTreeSet<_>>()
        };
        let mut refreshed = BTreeMap::<String, BTreeSet<String>>::new();
        for package_name in identities {
            let roles = self.roles.roles_for_package(&package_name, user_id)?;
            refreshed.insert(
                package_name,
                roles
                    .into_iter()
                    .map(|role| {
                        if role.starts_with("role:") {
                            role
                        } else {
                            format!("role:{role}")
                        }
                    })
                    .collect(),
            );
        }
        self.transact(move |state| {
            let mut lost_admins = Vec::new();
            for (package_name, authorities) in &refreshed {
                // The Role query ran outside the DevicePolicy lock.  Recheck the exact AOSP
                // precondition before applying it so a concurrent policy removal or replacement
                // cannot refresh an enforcing admin that was not part of this callback.
                if !role_admin_had_authority(
                    state,
                    package_name,
                    user_id,
                    DEVICE_LOCK_CONTROLLER_ROLE,
                ) {
                    continue;
                }
                refresh_role_authority_in_state(state, package_name, user_id, authorities);
                if !authorities.contains(&format!("role:{DEVICE_LOCK_CONTROLLER_ROLE}")) {
                    lost_admins.push(EnforcingAdmin {
                        package_name: package_name.clone(),
                        component: None,
                        user_id,
                        authority: EnforcingAuthority::Role(BTreeSet::new()),
                    });
                }
            }
            let mut effects = Vec::new();
            for admin in lost_admins {
                effects.extend(remove_enforcing_admin_policies(state, &admin));
            }
            Ok(((), effects))
        })
    }

    /// `DevicePolicyManagementRoleObserver.handleDevicePolicyManagementRoleChange`.
    fn handle_device_policy_management_role_changed(
        &self,
        user_id: UserId,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        let new_holder = self
            .roles
            .role_holders(DEVICE_POLICY_MANAGEMENT_ROLE, user_id)?
            .into_iter()
            .next();
        let Some(new_holder) = new_holder else {
            return Ok(DevicePolicyTransaction::new((), Vec::new()));
        };
        if self
            .identity
            .is_default_device_policy_management_role_holder(&new_holder)?
        {
            return Ok(DevicePolicyTransaction::new((), Vec::new()));
        }
        let may_bypass = self
            .users
            .may_bypass_device_policy_management_role_qualification()?;
        self.transact(move |state| {
            let data = user_data_mut(state, USER_SYSTEM);
            let current_holder = current_device_policy_management_role_holder(data);
            if may_bypass {
                if current_holder.as_deref() == Some(new_holder.as_str()) {
                    return Ok(((), Vec::new()));
                }
                data.properties.insert(
                    "bypass-role-qualifications".to_owned(),
                    DevicePolicyPropertyValue::String(Some(new_holder)),
                );
                return Ok((
                    (),
                    vec![DevicePolicyEffect::InvalidateCaches {
                        user_id: USER_SYSTEM,
                    }],
                ));
            }
            if current_holder.as_deref() == Some(new_holder.as_str()) {
                return Ok(((), Vec::new()));
            }
            let state_changed = data
                .properties
                .remove("bypass-role-qualifications")
                .is_some();
            let mut effects = Vec::new();
            if state_changed {
                effects.push(DevicePolicyEffect::InvalidateCaches {
                    user_id: USER_SYSTEM,
                });
            }
            effects.push(DevicePolicyEffect::RemoveRoleHolder {
                role_name: DEVICE_POLICY_MANAGEMENT_ROLE.to_owned(),
                package_name: new_holder,
                user_id,
            });
            Ok(((), effects))
        })
    }

    /// `handleFinancedDeviceKioskRoleChange`: derive the exact ordered package/user fanout inside
    /// DPM; the injected delivery edge only resolves manifest receivers and enqueues broadcasts.
    fn handle_financed_device_kiosk_role_changed(
        &self,
    ) -> Result<DevicePolicyTransaction<()>, DevicePolicyError> {
        if !self.identity.policy_engine_for_finance_enabled()? {
            return Ok(DevicePolicyTransaction::new((), Vec::new()));
        }
        let user_ids = self.users.user_ids_for_financing_state_changed()?;
        let mut role_targets = BTreeMap::<UserId, (Option<String>, Option<String>)>::new();
        for user_id in &user_ids {
            let supervision = self
                .roles
                .role_holders(SYSTEM_SUPERVISION_ROLE, *user_id)?
                .into_iter()
                .next();
            let management = self
                .roles
                .role_holders(DEVICE_POLICY_MANAGEMENT_ROLE, *user_id)?
                .into_iter()
                .next();
            role_targets.insert(*user_id, (supervision, management));
        }
        let state = lock_state(self);
        let owners = owner_snapshot(&state.owners);
        drop(state);

        let mut effects = Vec::new();
        for user_id in user_ids {
            let (supervision, management) = role_targets.remove(&user_id).unwrap_or_default();
            if let Some(package_name) = supervision {
                effects.push(DevicePolicyEffect::FinancingStateChanged {
                    package_name,
                    user_id,
                });
            }
            if let Some(package_name) = management.as_ref() {
                effects.push(DevicePolicyEffect::FinancingStateChanged {
                    package_name: package_name.clone(),
                    user_id,
                });
            }
            let owner = owners
                .device_owner
                .as_ref()
                .filter(|owner| owner.user_id == user_id)
                .or_else(|| owners.profile_owners.get(&user_id));
            let Some(owner) = owner else { continue };
            let qualified = owners
                .device_owner
                .as_ref()
                .map(|device_owner| {
                    device_owner.user_id == user_id && device_owner.admin == owner.admin
                })
                .unwrap_or(false)
                || owner.organization_owned
                || (user_id == USER_SYSTEM && owners.profile_owners.contains_key(&USER_SYSTEM));
            if !qualified || management.as_deref() == Some(owner.admin.package_name()) {
                continue;
            }
            effects.push(DevicePolicyEffect::FinancingStateChanged {
                package_name: owner.admin.package_name().to_owned(),
                user_id: owner.user_id,
            });
        }
        Ok(DevicePolicyTransaction::new((), effects))
    }
}

/// Owner-local lifecycle payload received only from the native system-server host.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DevicePolicyLifecycle {
    pub kind: i32,
    pub user_id: UserId,
    pub package_name: Option<String>,
    pub admin: Option<ComponentName>,
    /// Present only for `LIFECYCLE_ROLE_CHANGED`; it is the raw RoleManager role name.
    pub role_name: Option<String>,
}

/// Owner-specific policy mutation.  This folds the Java overload/parent-instance shape into one
/// typed transaction without making a generic Binder request container.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserRestrictionRequest {
    pub admin: ComponentName,
    pub admin_user_id: UserId,
    pub target_user_id: UserId,
    pub restriction: String,
    pub enabled: bool,
    pub global: bool,
}

pub const LIFECYCLE_USER_STARTING: i32 = 1;
pub const LIFECYCLE_USER_UNLOCKING: i32 = 2;
pub const LIFECYCLE_USER_STOPPING: i32 = 3;
pub const LIFECYCLE_PACKAGE_CHANGED: i32 = 4;
pub const LIFECYCLE_PACKAGE_REMOVED: i32 = 5;
pub const LIFECYCLE_USER_REMOVED: i32 = 6;
pub const LIFECYCLE_ROLE_CHANGED: i32 = 7;
pub const LIFECYCLE_USER_UNLOCKED: i32 = 8;
pub const LIFECYCLE_PACKAGE_ADDED: i32 = 9;

const DEVICE_LOCK_CONTROLLER_ROLE: &str = "android.app.role.SYSTEM_FINANCED_DEVICE_CONTROLLER";
const DEVICE_POLICY_MANAGEMENT_ROLE: &str = "android.app.role.DEVICE_POLICY_MANAGEMENT";
const FINANCED_DEVICE_KIOSK_ROLE: &str = "android.app.role.FINANCED_DEVICE_KIOSK";
const SYSTEM_SUPERVISION_ROLE: &str = "android.app.role.SYSTEM_SUPERVISION";

impl PolicyState {
    fn upsert(&mut self, admin: EnforcingAdmin, value: EnginePolicyValue) {
        self.policies.retain(|policy| policy.admin != admin);
        self.policies.push(AdminPolicy { admin, value });
    }

    fn remove(&mut self, admin: &EnforcingAdmin) -> bool {
        let previous = self.policies.len();
        self.policies.retain(|policy| &policy.admin != admin);
        previous != self.policies.len()
    }
}

fn parent_admin_template(admin: &ActiveAdmin) -> ActiveAdmin {
    ActiveAdmin {
        component: admin.component.clone(),
        uid: admin.uid,
        uses_policies: admin.uses_policies.clone(),
        test_only: admin.test_only,
        supports_transfer_ownership: admin.supports_transfer_ownership,
        permission_based: admin.permission_based,
        parent: None,
        properties: BTreeMap::new(),
    }
}

fn apply_properties(
    target: &mut BTreeMap<String, DevicePolicyPropertyValue>,
    properties: &[DevicePolicyProperty],
) {
    for property in properties {
        match property.value.as_ref() {
            Some(value) => {
                target.insert(property.name.clone(), value.clone());
            }
            None => {
                target.remove(&property.name);
            }
        }
    }
}

/// Converts a validated, persisted field mutation into its concrete Android owner handoff.  A
/// separate effect is retained for every field in caller order: Java DevicePolicyManager exposes
/// these as distinct setters, and no recipient is permitted to infer or consume another owner's
/// field simply because the native Binder transaction batches the on-disk commit.
fn property_effects(
    admin: Option<ComponentName>,
    user_id: UserId,
    parent: bool,
    properties: &[DevicePolicyProperty],
    domain_for: fn(&str) -> policy::PropertyDomain,
) -> Vec<DevicePolicyEffect> {
    properties
        .iter()
        .cloned()
        .map(|property| {
            let change = DevicePolicyPropertyChange {
                admin: admin.clone(),
                user_id,
                parent,
                properties: vec![property.clone()],
            };
            match domain_for(&property.name) {
                policy::PropertyDomain::PasswordAndKeyguard => {
                    DevicePolicyEffect::PasswordAndKeyguard(change)
                }
                policy::PropertyDomain::CertificateState => {
                    DevicePolicyEffect::CertificateState(change)
                }
                policy::PropertyDomain::Permission => DevicePolicyEffect::PermissionState(change),
                policy::PropertyDomain::Logging => DevicePolicyEffect::Logging(change),
                policy::PropertyDomain::Networking => DevicePolicyEffect::Networking(change),
                policy::PropertyDomain::PackageAndUser => {
                    DevicePolicyEffect::PackageAndUser(change)
                }
                policy::PropertyDomain::Provisioning => DevicePolicyEffect::Provisioning(change),
                policy::PropertyDomain::StatusBar => DevicePolicyEffect::StatusBar(change),
                policy::PropertyDomain::Organization => DevicePolicyEffect::Organization(change),
                policy::PropertyDomain::OwnerRecords => DevicePolicyEffect::OwnerRecords(change),
            }
        })
        .collect()
}

fn property_snapshot(
    properties: Option<&BTreeMap<String, DevicePolicyPropertyValue>>,
) -> Vec<DevicePolicyProperty> {
    properties
        .into_iter()
        .flat_map(|properties| properties.iter())
        .map(|(name, value)| DevicePolicyProperty {
            name: name.clone(),
            value: Some(value.clone()),
        })
        .collect()
}

fn apply_data_properties(
    data: &mut DevicePolicyData,
    properties: &[DevicePolicyProperty],
) -> Result<(), DevicePolicyError> {
    for property in properties {
        match (&property.name[..], property.value.as_ref()) {
            ("setup-complete", Some(DevicePolicyPropertyValue::Boolean(value))) => {
                data.user_setup_complete = *value
            }
            ("setup-complete", None) => data.user_setup_complete = false,
            ("device-paired", Some(DevicePolicyPropertyValue::Boolean(value))) => {
                data.paired = *value
            }
            ("device-paired", None) => data.paired = false,
            (
                "device-provisioning-config-applied",
                Some(DevicePolicyPropertyValue::Boolean(value)),
            ) => {
                if *value {
                    data.properties.insert(
                        property.name.clone(),
                        DevicePolicyPropertyValue::Boolean(true),
                    );
                } else {
                    data.properties.remove(&property.name);
                }
            }
            ("device-provisioning-config-applied", None) => {
                data.properties.remove(&property.name);
            }
            ("provisioning-state", Some(DevicePolicyPropertyValue::Integer(value))) => {
                data.provisioning_state = *value
            }
            ("provisioning-state", None) => data.provisioning_state = 0,
            ("permission-policy", Some(DevicePolicyPropertyValue::Integer(value))) => {
                data.permission_policy = *value
            }
            ("permission-policy", None) => data.permission_policy = 0,
            ("permission-provider", Some(DevicePolicyPropertyValue::String(value))) => {
                data.restrictions_provider = match value.as_deref() {
                    Some(value) => Some(ComponentName::unflatten(value).ok_or_else(|| {
                        DevicePolicyError::IllegalArgument(
                            "permission-provider is not a flattened ComponentName".to_owned(),
                        )
                    })?),
                    None => None,
                };
            }
            ("permission-provider", None) => data.restrictions_provider = None,
            ("apps-suspended", Some(DevicePolicyPropertyValue::Boolean(value))) => {
                data.apps_suspended = *value
            }
            ("apps-suspended", None) => data.apps_suspended = false,
            ("affiliation-id", Some(DevicePolicyPropertyValue::Strings(Some(values)))) => {
                data.affiliation_ids = values.iter().cloned().collect()
            }
            ("affiliation-id", Some(DevicePolicyPropertyValue::Strings(None)))
            | ("affiliation-id", None) => data.affiliation_ids.clear(),
            (_, Some(value)) => {
                data.properties.insert(property.name.clone(), value.clone());
            }
            (_, None) => {
                data.properties.remove(&property.name);
            }
        }
    }
    Ok(())
}

fn data_property_snapshot(data: &DevicePolicyData) -> Vec<DevicePolicyProperty> {
    let mut properties = data.properties.clone();
    properties.insert(
        "setup-complete".to_owned(),
        DevicePolicyPropertyValue::Boolean(data.user_setup_complete),
    );
    properties.insert(
        "device-paired".to_owned(),
        DevicePolicyPropertyValue::Boolean(data.paired),
    );
    properties.insert(
        "provisioning-state".to_owned(),
        DevicePolicyPropertyValue::Integer(data.provisioning_state),
    );
    properties.insert(
        "permission-policy".to_owned(),
        DevicePolicyPropertyValue::Integer(data.permission_policy),
    );
    properties.insert(
        "permission-provider".to_owned(),
        DevicePolicyPropertyValue::String(
            data.restrictions_provider
                .as_ref()
                .map(ComponentName::flatten_to_string),
        ),
    );
    properties.insert(
        "apps-suspended".to_owned(),
        DevicePolicyPropertyValue::Boolean(data.apps_suspended),
    );
    properties.insert(
        "affiliation-id".to_owned(),
        DevicePolicyPropertyValue::Strings(Some(data.affiliation_ids.iter().cloned().collect())),
    );
    property_snapshot(Some(&properties))
}

fn set_engine_policy_state(
    state: &mut AuthorityState,
    key: &str,
    definition: policy::EngineDefinition,
    user_id: UserId,
    global: bool,
    admin: EnforcingAdmin,
    value: Option<DevicePolicyPropertyValue>,
) {
    {
        let policies = if global {
            &mut state.engine.global
        } else {
            state.engine.local.entry(user_id).or_default()
        };
        match value {
            Some(value) => {
                let policy = policies
                    .entry(key.to_owned())
                    .or_insert_with(|| PolicyState {
                        non_coexistable: definition.non_coexistable(),
                        ..PolicyState::default()
                    });
                policy.non_coexistable = definition.non_coexistable();
                policy.upsert(admin, EnginePolicyValue::Property(value));
            }
            None => {
                let empty = if let Some(policy) = policies.get_mut(key) {
                    policy.remove(&admin);
                    policy.policies.is_empty()
                } else {
                    false
                };
                if empty {
                    policies.remove(key);
                }
            }
        }
    }
    refresh_engine_resolved_states(state, key, definition);
}

fn resolved_policy_value(
    definition: policy::EngineDefinition,
    policies: impl IntoIterator<Item = AdminPolicy>,
) -> Option<EnginePolicyValue> {
    if definition.non_coexistable() {
        return None;
    }
    let values = policies
        .into_iter()
        .filter_map(|entry| match entry.value {
            EnginePolicyValue::Property(value) => Some((entry.admin, value)),
            EnginePolicyValue::None => None,
        })
        .collect::<Vec<_>>();
    resolve_engine_values(definition, values)
        .0
        .map(EnginePolicyValue::Property)
}

/// Updates the on-disk current resolved value for the changed key.  Global policy entries keep
/// their global-only resolution; every local entry with that key merges global values first, then
/// its local values so a local setter by the same admin overrides the global value.
fn refresh_engine_resolved_states(
    state: &mut AuthorityState,
    key: &str,
    definition: policy::EngineDefinition,
) {
    let global_entries = state
        .engine
        .global
        .get(key)
        .map(|policy| policy.policies.clone())
        .unwrap_or_default();
    if let Some(policy) = state.engine.global.get_mut(key) {
        policy.resolved = resolved_policy_value(definition, global_entries.clone());
    }
    for policies in state.engine.local.values_mut() {
        if let Some(policy) = policies.get_mut(key) {
            let entries = global_entries
                .iter()
                .cloned()
                .chain(policy.policies.clone())
                .collect::<Vec<_>>();
            policy.resolved = resolved_policy_value(definition, entries);
        }
    }
}


/// `DevicePolicyEngine.mEnforcingAdmins` is intentionally distinct from active-admin state: a
/// role/permission policy setter can need its DeviceAdminService even when it has no receiver
/// component.  Track it from the policy maps, never from a copied Package or Role cache.
fn engine_admin_has_policies(state: &AuthorityState, admin: &EnforcingAdmin) -> bool {
    state
        .engine
        .global
        .values()
        .chain(
            state
                .engine
                .local
                .values()
                .flat_map(|policies| policies.values()),
        )
        .any(|policy| policy.policies.iter().any(|entry| &entry.admin == admin))
}

fn register_engine_enforcing_admin(
    state: &mut AuthorityState,
    admin: &EnforcingAdmin,
) -> Option<DevicePolicyEffect> {
    let admins = state
        .engine
        .enforcing_admins
        .entry(admin.user_id)
        .or_default();
    if admins.contains(admin) {
        return None;
    }
    admins.push(admin.clone());
    (!matches!(&admin.authority, EnforcingAuthority::Enterprise)).then(|| {
        DevicePolicyEffect::AdminService {
            change: DeviceAdminServiceChange::Start,
            target: DevicePolicyAdminServiceTarget::enforcing_admin(admin),
            user_id: admin.user_id,
        }
    })
}

fn unregister_engine_enforcing_admin(
    state: &mut AuthorityState,
    admin: &EnforcingAdmin,
) -> Option<DevicePolicyEffect> {
    if engine_admin_has_policies(state, admin) {
        return None;
    }
    let remove_user_entry =
        if let Some(admins) = state.engine.enforcing_admins.get_mut(&admin.user_id) {
            admins.retain(|candidate| candidate != admin);
            admins.is_empty()
        } else {
            false
        };
    if remove_user_entry {
        state.engine.enforcing_admins.remove(&admin.user_id);
    }
    (!matches!(&admin.authority, EnforcingAuthority::Enterprise)).then(|| {
        DevicePolicyEffect::AdminService {
            change: DeviceAdminServiceChange::Stop,
            target: DevicePolicyAdminServiceTarget::enforcing_admin(admin),
            user_id: admin.user_id,
        }
    })
}


fn refresh_role_authority_in_state(
    state: &mut AuthorityState,
    package_name: &str,
    user_id: UserId,
    authorities: &BTreeSet<String>,
) {
    let refresh = |admin: &mut EnforcingAdmin| {
        if admin.package_name == package_name
            && admin.user_id == user_id
            && admin.is_role_authority()
        {
            admin.authority = EnforcingAuthority::Role(authorities.clone());
        }
    };
    for policy in state.engine.global.values_mut() {
        for entry in &mut policy.policies {
            refresh(&mut entry.admin);
        }
    }
    for policies in state.engine.local.values_mut() {
        for policy in policies.values_mut() {
            for entry in &mut policy.policies {
                refresh(&mut entry.admin);
            }
        }
    }
    if let Some(admins) = state.engine.enforcing_admins.get_mut(&user_id) {
        for admin in admins {
            refresh(admin);
        }
    }
}

fn role_admin_identities(state: &AuthorityState, user_id: UserId) -> BTreeSet<String> {
    let mut packages = BTreeSet::new();
    if let Some(admins) = state.engine.enforcing_admins.get(&user_id) {
        for admin in admins {
            if admin.is_role_authority() {
                packages.insert(admin.package_name.clone());
            }
        }
    }
    for policy in state.engine.global.values().chain(
        state
            .engine
            .local
            .values()
            .flat_map(|policies| policies.values()),
    ) {
        for entry in &policy.policies {
            if entry.admin.user_id == user_id && entry.admin.is_role_authority() {
                packages.insert(entry.admin.package_name.clone());
            }
        }
    }
    packages
}

fn engine_admins_for_package(
    state: &AuthorityState,
    user_id: UserId,
    package_name: &str,
) -> Vec<EnforcingAdmin> {
    let mut admins = state
        .engine
        .enforcing_admins
        .get(&user_id)
        .into_iter()
        .flatten()
        .filter(|admin| admin.package_name == package_name)
        .cloned()
        .collect::<Vec<_>>();
    for policy in state.engine.global.values().chain(
        state
            .engine
            .local
            .values()
            .flat_map(|policies| policies.values()),
    ) {
        for entry in &policy.policies {
            if entry.admin.user_id == user_id
                && entry.admin.package_name == package_name
                && !admins.contains(&entry.admin)
            {
                admins.push(entry.admin.clone());
            }
        }
    }
    admins
}

fn engine_admins_for_user(state: &AuthorityState, user_id: UserId) -> Vec<EnforcingAdmin> {
    let mut admins = state
        .engine
        .enforcing_admins
        .get(&user_id)
        .cloned()
        .unwrap_or_default();
    for policy in state.engine.global.values().chain(
        state
            .engine
            .local
            .values()
            .flat_map(|policies| policies.values()),
    ) {
        for entry in &policy.policies {
            if entry.admin.user_id == user_id && !admins.contains(&entry.admin) {
                admins.push(entry.admin.clone());
            }
        }
    }
    admins
}

fn role_admin_had_authority(
    state: &AuthorityState,
    package_name: &str,
    user_id: UserId,
    role_name: &str,
) -> bool {
    let authority = format!("role:{role_name}");
    let matches_admin = |admin: &EnforcingAdmin| {
        admin.package_name == package_name
            && admin.user_id == user_id
            && matches!(
                &admin.authority,
                EnforcingAuthority::Role(authorities) if authorities.contains(&authority)
            )
    };
    state
        .engine
        .enforcing_admins
        .get(&user_id)
        .into_iter()
        .flatten()
        .any(matches_admin)
        || state
            .engine
            .global
            .values()
            .chain(
                state
                    .engine
                    .local
                    .values()
                    .flat_map(|policies| policies.values()),
            )
            .flat_map(|policy| policy.policies.iter())
            .any(|entry| matches_admin(&entry.admin))
}

fn current_device_policy_management_role_holder(data: &DevicePolicyData) -> Option<String> {
    match data.properties.get("bypass-role-qualifications") {
        Some(DevicePolicyPropertyValue::String(Some(package_name))) => Some(package_name.clone()),
        _ => None,
    }
}

/// API-34 `sendPolicyChangedToAdminsLocked`. The calling admin receives its separate set-result
/// action, while every other current setter receives one package-targeted changed action.
fn policy_changed_effects(
    policy_state: Option<&PolicyState>,
    calling_admin: &EnforcingAdmin,
    policy_key: &str,
    target_user_id: UserId,
) -> Vec<DevicePolicyEffect> {
    let Some(policy_state) = policy_state else {
        return Vec::new();
    };
    policy_state
        .policies
        .iter()
        .filter(|entry| &entry.admin != calling_admin)
        .map(|entry| {
            let result = if Some(&entry.value) == policy_state.resolved.as_ref() {
                POLICY_UPDATE_RESULT_POLICY_SET
            } else {
                POLICY_UPDATE_RESULT_CONFLICTING_ADMIN_POLICY
            };
            DevicePolicyEffect::PolicyUpdate(DevicePolicyUpdate {
                kind: POLICY_UPDATE_CHANGED_RESULT,
                result,
                user_id: entry.admin.user_id,
                target_user_id,
                global: target_user_id == USER_NULL,
                policy_key: policy_key.to_owned(),
                admin_package_name: entry.admin.package_name.clone(),
                admin: entry.admin.component.clone(),
            })
        })
        .collect()
}

fn resolved_engine_policy(
    state: &AuthorityState,
    identifier: &str,
    key_argument: Option<&str>,
    user_id: UserId,
    global: bool,
) -> DevicePolicyResolvedPolicy {
    let definition = policy::engine_definition(identifier);
    let key = policy::engine_storage_key(identifier, key_argument);
    let mut values = Vec::<(EnforcingAdmin, DevicePolicyPropertyValue)>::new();
    let append = |policy: Option<&PolicyState>, values: &mut Vec<_>| {
        if let Some(policy) = policy {
            for entry in &policy.policies {
                if let EnginePolicyValue::Property(value) = &entry.value {
                    if let Some(position) =
                        values.iter().position(|(admin, _)| admin == &entry.admin)
                    {
                        values[position].1 = value.clone();
                    } else {
                        values.push((entry.admin.clone(), value.clone()));
                    }
                }
            }
        }
    };
    if global {
        append(state.engine.global.get(&key), &mut values);
    } else {
        append(state.engine.global.get(&key), &mut values);
        append(
            state
                .engine
                .local
                .get(&user_id)
                .and_then(|policies| policies.get(&key)),
            &mut values,
        );
    }
    let (value, enforcing_admin) = definition
        .map(|definition| resolve_engine_values(definition, values))
        .unwrap_or((None, None));
    DevicePolicyResolvedPolicy {
        identifier: identifier.to_owned(),
        key_argument: key_argument.map(str::to_owned),
        user_id,
        global,
        value,
        enforcing_admin,
    }
}

fn engine_value_matches_request(
    identifier: &str,
    resolved: Option<&DevicePolicyPropertyValue>,
    requested: &DevicePolicyPropertyValue,
) -> bool {
    if identifier == policy::USER_CONTROL_DISABLED_PACKAGES {
        if let (
            Some(DevicePolicyPropertyValue::Strings(Some(resolved))),
            DevicePolicyPropertyValue::Strings(Some(requested)),
        ) = (resolved, requested)
        {
            // API 34's explicit union-policy exception reports success when the resolved set
            // contains every package requested by this admin, even if another admin contributes
            // additional packages.
            return requested.iter().all(|package| resolved.contains(package));
        }
    }
    resolved == Some(requested)
}

fn engine_value_applied_on_user(
    state: &AuthorityState,
    identifier: &str,
    key_argument: Option<&str>,
    user_id: UserId,
    requested: &DevicePolicyPropertyValue,
) -> bool {
    let resolved = resolved_engine_policy(state, identifier, key_argument, user_id, false);
    engine_value_matches_request(identifier, resolved.value.as_ref(), requested)
}

fn global_engine_value_applied(
    state: &AuthorityState,
    identifier: &str,
    key_argument: Option<&str>,
    requested: &DevicePolicyPropertyValue,
) -> bool {
    let global = resolved_engine_policy(state, identifier, key_argument, USER_NULL, true);
    if !engine_value_matches_request(identifier, global.value.as_ref(), requested) {
        return false;
    }
    let key = policy::engine_storage_key(identifier, key_argument);
    state
        .engine
        .local
        .iter()
        .filter(|(_, policies)| policies.contains_key(&key))
        .all(|(user_id, _)| {
            engine_value_applied_on_user(state, identifier, key_argument, *user_id, requested)
        })
}

/// Replays Android 14 `DevicePolicyEngine.reapplyAllPoliciesLocked` after persistence recovery.
/// Global state is enforced once for USER_ALL and, where the definition permits local state,
/// recomputed per known user so local policy values retain their documented precedence.
// DevicePolicyEngine.load/reapplyAllPoliciesLocked uses the persisted resolved value;
// it neither resolves again nor fans a global record out to users without local records.
fn engine_reapply_effects(state: &AuthorityState) -> Vec<DevicePolicyEffect> {
    let mut effects = Vec::new();
    let mut replay = |key: &str, policy: &PolicyState, user_id, global| {
        let (identifier, key_argument) = policy::split_engine_storage_key(key);
        let value = match &policy.resolved {
            Some(EnginePolicyValue::Property(value)) => Some(value.clone()),
            None | Some(EnginePolicyValue::None) => None,
        };
        effects.push(DevicePolicyEffect::EnginePolicy(DevicePolicyResolvedPolicy {
            identifier,
            key_argument,
            user_id,
            global,
            value,
            // The stored resolved value has no source-admin record. AOSP's enforcer
            // receives value/context/user/key, not a newly selected authority.
            enforcing_admin: None,
        }));
    };
    for (key, policy) in &state.engine.global {
        replay(key, policy, USER_ALL, true);
    }
    for (user_id, policies) in &state.engine.local {
        for (key, policy) in policies {
            replay(key, policy, *user_id, false);
        }
    }
    effects
}

/// Produces only the enforcements affected by a DevicePolicyEngine mutation.  This mirrors the
/// local/global split in `onLocalPolicyChangedLocked` and `onGlobalPolicyChangedLocked` without
/// replaying unrelated policy definitions during an ownership transfer or role cleanup.
fn changed_engine_policy_effects(
    state: &AuthorityState,
    local: BTreeSet<(String, Option<String>, UserId)>,
    global: BTreeSet<(String, Option<String>)>,
) -> Vec<DevicePolicyEffect> {
    let mut effects = Vec::new();
    let mut restriction_users = BTreeSet::new();
    let mut applications = BTreeSet::new();
    for (identifier, key_argument, user_id) in local {
        effects.push(DevicePolicyEffect::EnginePolicy(resolved_engine_policy(
            state,
            &identifier,
            key_argument.as_deref(),
            user_id,
            false,
        )));
        if identifier.starts_with(policy::USER_RESTRICTION_PREFIX) {
            restriction_users.insert(user_id);
        }
        if identifier == policy::APPLICATION_RESTRICTIONS {
            if let Some(package_name) = key_argument {
                applications.insert((user_id, package_name));
            }
        }
    }
    for (identifier, key_argument) in global {
        effects.push(DevicePolicyEffect::EnginePolicy(resolved_engine_policy(
            state,
            &identifier,
            key_argument.as_deref(),
            USER_NULL,
            true,
        )));
        let Some(definition) = policy::engine_definition(&identifier) else {
            continue;
        };
        if identifier.starts_with(policy::USER_RESTRICTION_PREFIX) {
            restriction_users.extend(state.users.keys().copied());
        }
        if !definition.global_only() {
            let key = policy::engine_storage_key(&identifier, key_argument.as_deref());
            for (user_id, policies) in &state.engine.local {
                if policies.contains_key(&key) {
                    effects.push(DevicePolicyEffect::EnginePolicy(resolved_engine_policy(
                        state,
                        &identifier,
                        key_argument.as_deref(),
                        *user_id,
                        false,
                    )));
                }
            }
        }
    }
    effects.extend(applications.into_iter().map(|(user_id, package_name)| {
        DevicePolicyEffect::ApplicationRestrictions {
            restrictions: effective_application_restrictions(state, user_id, &package_name),
            user_id,
            package_name,
        }
    }));
    effects.extend(
        restriction_users
            .into_iter()
            .map(|user_id| user_restriction_effect(state, user_id)),
    );
    effects
}

/// `DevicePolicyEngine.transferPolicies`: set values on the target first, then remove the
/// source.  Reusing `PolicyState::upsert` keeps Android's LinkedHashMap insertion order, so a
/// target's transferred value has the same recency as a regular target setter.
fn transfer_enforcing_admin_policies(
    state: &mut AuthorityState,
    source: &EnforcingAdmin,
    target: &EnforcingAdmin,
) -> Vec<DevicePolicyEffect> {
    let mut local_changed = BTreeSet::new();
    let mut global_changed = BTreeSet::new();
    for (key, policy) in &mut state.engine.global {
        if let Some(value) = policy
            .policies
            .iter()
            .find(|entry| entry.admin == *source)
            .map(|entry| entry.value.clone())
        {
            policy.policies.retain(|entry| entry.admin != *target);
            policy.remove(source);
            policy.upsert(target.clone(), value);
            let (identifier, key_argument) = policy::split_engine_storage_key(key);
            global_changed.insert((identifier, key_argument));
        }
    }
    for (user_id, policies) in &mut state.engine.local {
        for (key, policy) in policies {
            if let Some(value) = policy
                .policies
                .iter()
                .find(|entry| entry.admin == *source)
                .map(|entry| entry.value.clone())
            {
                policy.policies.retain(|entry| entry.admin != *target);
                policy.remove(source);
                policy.upsert(target.clone(), value);
                let (identifier, key_argument) = policy::split_engine_storage_key(key);
                local_changed.insert((identifier, key_argument, *user_id));
            }
        }
    }
    if local_changed.is_empty() && global_changed.is_empty() {
        return Vec::new();
    }
    let changed_keys = global_changed
        .iter()
        .cloned()
        .chain(
            local_changed
                .iter()
                .map(|(identifier, key_argument, _)| (identifier.clone(), key_argument.clone())),
        )
        .collect::<BTreeSet<_>>();
    for (identifier, key_argument) in changed_keys {
        if let Some(definition) = policy::engine_definition(&identifier) {
            let key = policy::engine_storage_key(&identifier, key_argument.as_deref());
            refresh_engine_resolved_states(state, &key, definition);
        }
    }
    let mut effects = Vec::new();
    if let Some(effect) = unregister_engine_enforcing_admin(state, source) {
        effects.push(effect);
    }
    if let Some(effect) = register_engine_enforcing_admin(state, target) {
        effects.push(effect);
    }
    effects.extend(changed_engine_policy_effects(
        state,
        local_changed,
        global_changed,
    ));
    effects
}

fn resolve_engine_values(
    definition: policy::EngineDefinition,
    values: Vec<(EnforcingAdmin, DevicePolicyPropertyValue)>,
) -> (
    Option<DevicePolicyPropertyValue>,
    Option<DevicePolicyEnforcingAdmin>,
) {
    let last = || {
        values
            .last()
            .map(|(admin, value)| (Some(value.clone()), Some(admin.public_record())))
            .unwrap_or((None, None))
    };
    match definition.resolution {
        policy::Resolution::MostRecent => last(),
        policy::Resolution::TopPriority => values
            .iter()
            // `TopPriority` searches the definition's ordered authorities (Device Lock
            // Controller, then DPC) and otherwise returns the first LinkedHashMap entry.  Legacy
            // device-admin and unknown role records must not silently outrank that fallback.
            .find(|(admin, _)| has_device_lock_controller_authority(&admin.authority))
            .or_else(|| {
                values
                    .iter()
                    .find(|(admin, _)| matches!(&admin.authority, EnforcingAuthority::Enterprise))
            })
            .or_else(|| values.first())
            .map(|(admin, value)| (Some(value.clone()), Some(admin.public_record())))
            .unwrap_or((None, None)),
        policy::Resolution::TrueMoreRestrictive => {
            let selected = values
                .iter()
                .rev()
                .find(|(_, value)| matches!(value, DevicePolicyPropertyValue::Boolean(true)))
                .or_else(|| values.last());
            selected
                .map(|(admin, value)| (Some(value.clone()), Some(admin.public_record())))
                .unwrap_or((None, None))
        }
        policy::Resolution::PermissionGrantMostRestrictive => {
            // `MostRestrictive` in Android 14 orders the three concrete permission states as
            // DENIED (2), GRANTED (1), then DEFAULT (0); an unknown integer falls back to the
            // first LinkedHashMap entry rather than gaining a fabricated priority.
            let selected = [2, 1, 0]
                .into_iter()
                .find_map(|grant_state| {
                    values.iter().find(|(_, value)| {
                        matches!(value, DevicePolicyPropertyValue::Integer(value) if *value == grant_state)
                    })
                })
                .or_else(|| values.first());
            selected
                .map(|(admin, value)| (Some(value.clone()), Some(admin.public_record())))
                .unwrap_or((None, None))
        }
        policy::Resolution::FlagUnion => {
            let mut result = 0;
            let mut enforcing_admin = None;
            for (admin, value) in &values {
                if let DevicePolicyPropertyValue::Integer(value) = value {
                    result |= value;
                    enforcing_admin = Some(admin.public_record());
                }
            }
            if enforcing_admin.is_some() {
                (
                    Some(DevicePolicyPropertyValue::Integer(result)),
                    enforcing_admin,
                )
            } else {
                (None, None)
            }
        }
        policy::Resolution::StringSetUnion => {
            let mut result = BTreeSet::new();
            let mut enforcing_admin = None;
            for (admin, value) in &values {
                if let DevicePolicyPropertyValue::Strings(Some(strings)) = value {
                    result.extend(strings.iter().cloned());
                    enforcing_admin = Some(admin.public_record());
                }
            }
            if enforcing_admin.is_some() {
                (
                    Some(DevicePolicyPropertyValue::Strings(Some(
                        result.into_iter().collect(),
                    ))),
                    enforcing_admin,
                )
            } else {
                (None, None)
            }
        }
    }
}

/// Android 14's `TopPriority` definitions use the role authority spelling produced by
/// `EnforcingAdmin.getRoleAuthorityOf`.
fn has_device_lock_controller_authority(authority: &EnforcingAuthority) -> bool {
    matches!(
        authority,
        EnforcingAuthority::Role(roles)
            if roles.contains("role:android.app.role.SYSTEM_FINANCED_DEVICE_CONTROLLER")
                || roles.contains("android.app.role.SYSTEM_FINANCED_DEVICE_CONTROLLER")
    )
}

fn valid_admin_receiver(admin: &ResolvedDeviceAdmin) -> bool {
    admin.receiver_requires_bind_device_admin
        && admin.installed_in_internal_storage
        && !admin.instant_app
}

fn user_data_mut(state: &mut AuthorityState, user_id: UserId) -> &mut DevicePolicyData {
    state
        .users
        .entry(user_id)
        .or_insert_with(|| DevicePolicyData {
            user_id,
            ..DevicePolicyData::default()
        })
}

fn owner_snapshot(owners: &OwnersData) -> DevicePolicyOwnerState {
    DevicePolicyOwnerState {
        device_owner: owners.device_owner.clone(),
        profile_owners: owners.profile_owners.clone(),
    }
}

fn owner_component_for_user(state: &AuthorityState, user_id: UserId) -> Option<ComponentName> {
    state
        .owners
        .device_owner
        .as_ref()
        .filter(|owner| owner.user_id == user_id)
        .or_else(|| state.owners.profile_owners.get(&user_id))
        .map(|owner| owner.admin.clone())
}

fn is_device_owner_component(
    owners: &OwnersData,
    user_id: UserId,
    component: &ComponentName,
) -> bool {
    owners
        .device_owner
        .as_ref()
        .map(|owner| owner.user_id == user_id && owner.admin == *component)
        .unwrap_or(false)
}

fn is_owner_component(owners: &OwnersData, user_id: UserId, component: &ComponentName) -> bool {
    is_device_owner_component(owners, user_id, component)
        || owners
            .profile_owners
            .get(&user_id)
            .map(|owner| owner.admin == *component)
            .unwrap_or(false)
}

fn device_owner_type(owners: &OwnersData, package_name: &str) -> i32 {
    owners
        .device_owner_types
        .get(package_name)
        .copied()
        .unwrap_or(DEVICE_OWNER_TYPE_DEFAULT)
}

fn validate_device_admin_all_user_ids(
    user_ids: Vec<UserId>,
) -> Result<Vec<UserId>, DevicePolicyError> {
    if !user_ids.contains(&USER_SYSTEM) || user_ids.iter().any(|user_id| *user_id < 0) {
        return Err(DevicePolicyError::Environment(
            "User returned an invalid all-users package-removal scope".to_owned(),
        ));
    }
    Ok(user_ids)
}

fn package_has_persisted_admin_or_owner(
    state: &AuthorityState,
    package_name: &str,
    user_ids: &[UserId],
) -> bool {
    // API 34 checks the device owner independently of the requested user scope.  This protects
    // the owner record even if its ActiveAdmin XML is temporarily inconsistent during recovery.
    if state
        .owners
        .device_owner
        .as_ref()
        .map(|owner| owner.admin.package_name() == package_name)
        .unwrap_or(false)
    {
        return true;
    }

    user_ids.iter().any(|user_id| {
        // A coherent profile owner is also present in `admin_order`.  Keep the independently
        // persisted owner record fail-closed so a damaged/missing per-user admin record cannot
        // make the still-authoritative profile owner package uninstallable.
        if state
            .owners
            .profile_owners
            .get(user_id)
            .map(|owner| owner.admin.package_name() == package_name)
            .unwrap_or(false)
        {
            return true;
        }

        state.users.get(user_id).map_or(false, |data| {
            data.admin_order.iter().any(|component| {
                component.package_name() == package_name && data.admins.contains_key(component)
            })
        })
    })
}

fn is_uid_device_owner(state: &AuthorityState, uid: u32) -> bool {
    let Some(owner) = state.owners.device_owner.as_ref() else {
        return false;
    };
    state
        .users
        .get(&owner.user_id)
        .and_then(|data| data.admins.get(&owner.admin))
        .map(|admin| admin.uid == uid)
        .unwrap_or(false)
}

fn is_uid_profile_owner(state: &AuthorityState, uid: u32) -> bool {
    let user_id = (uid / PER_USER_RANGE) as UserId;
    state
        .owners
        .profile_owners
        .get(&user_id)
        .and_then(|owner| {
            state
                .users
                .get(&user_id)
                .and_then(|data| data.admins.get(&owner.admin))
        })
        .map(|admin| admin.uid == uid)
        .unwrap_or(false)
}

fn is_user_affiliated_with_device(state: &AuthorityState, user_id: UserId) -> bool {
    let Some(device_owner) = state.owners.device_owner.as_ref() else {
        return false;
    };
    if user_id == USER_SYSTEM || user_id == device_owner.user_id {
        return true;
    }
    if !state.owners.profile_owners.contains_key(&user_id) {
        return false;
    }
    let user_ids = state.users.get(&user_id).map(|data| &data.affiliation_ids);
    let system_ids = state
        .users
        .get(&USER_SYSTEM)
        .map(|data| &data.affiliation_ids);
    match (user_ids, system_ids) {
        (Some(user_ids), Some(system_ids)) => user_ids.iter().any(|id| system_ids.contains(id)),
        _ => false,
    }
}

fn require_owner_admin(
    state: &AuthorityState,
    user_id: UserId,
    component: &ComponentName,
) -> Result<(), DevicePolicyError> {
    let active = state
        .users
        .get(&user_id)
        .map(|data| data.admins.contains_key(component))
        .unwrap_or(false);
    if active && is_owner_component(&state.owners, user_id, component) {
        Ok(())
    } else {
        Err(DevicePolicyError::Security(
            "operation requires the active device or profile owner".to_owned(),
        ))
    }
}

fn enterprise_admin(component: ComponentName, user_id: UserId) -> EnforcingAdmin {
    EnforcingAdmin {
        package_name: component.package_name().to_owned(),
        component: Some(component),
        user_id,
        authority: EnforcingAuthority::Enterprise,
    }
}

fn application_policy_key(package_name: &str) -> String {
    policy::engine_storage_key(policy::APPLICATION_RESTRICTIONS, Some(package_name))
}

fn user_restriction_policy_key(restriction: &str) -> String {
    format!("{}{}", policy::USER_RESTRICTION_PREFIX, restriction)
}

fn effective_application_restrictions(
    state: &AuthorityState,
    user_id: UserId,
    package_name: &str,
) -> Option<DevicePolicyBundle> {
    let key = application_policy_key(package_name);
    state
        .engine
        .local
        .get(&user_id)
        .and_then(|policies| policies.get(&key))
        // `setBackwardsCompatibleAppRestrictions` takes `findAny()` from the insertion-ordered
        // per-admin map.  Its sequential Android implementation therefore selects the first
        // stored admin rather than the most recently appended one; per-admin callers still see
        // every independent Bundle below.
        .and_then(|policy| policy.policies.first())
        .and_then(|policy| match &policy.value {
            EnginePolicyValue::Property(DevicePolicyPropertyValue::Bundle(value)) => {
                Some(value.clone())
            }
            _ => None,
        })
}

fn per_admin_application_restrictions(
    state: &AuthorityState,
    user_id: UserId,
    package_name: &str,
) -> Vec<DevicePolicyBundle> {
    let key = application_policy_key(package_name);
    state
        .engine
        .local
        .get(&user_id)
        .and_then(|policies| policies.get(&key))
        .map(|policy| {
            policy
                .policies
                .iter()
                .filter_map(|policy| match &policy.value {
                    EnginePolicyValue::Property(DevicePolicyPropertyValue::Bundle(value)) => {
                        Some(value.clone())
                    }
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn effective_user_restrictions(state: &AuthorityState, user_id: UserId) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    keys.extend(
        state
            .engine
            .global
            .keys()
            .filter(|key| key.starts_with(policy::USER_RESTRICTION_PREFIX))
            .cloned(),
    );
    if let Some(local) = state.engine.local.get(&user_id) {
        keys.extend(
            local
                .keys()
                .filter(|key| key.starts_with(policy::USER_RESTRICTION_PREFIX))
                .cloned(),
        );
    }
    keys.into_iter()
        .filter_map(|key| {
            let mut values: Vec<(EnforcingAdmin, bool)> = Vec::new();
            for policy in state.engine.global.get(&key).into_iter().chain(
                state
                    .engine
                    .local
                    .get(&user_id)
                    .and_then(|local| local.get(&key)),
            ) {
                for entry in &policy.policies {
                    if let EnginePolicyValue::Property(DevicePolicyPropertyValue::Boolean(value)) =
                        &entry.value
                    {
                        if let Some(position) =
                            values.iter().position(|(admin, _)| admin == &entry.admin)
                        {
                            values[position] = (entry.admin.clone(), *value);
                        } else {
                            values.push((entry.admin.clone(), *value));
                        }
                    }
                }
            }
            values.iter().any(|(_, value)| *value).then(|| {
                key.trim_start_matches(policy::USER_RESTRICTION_PREFIX)
                    .to_owned()
            })
        })
        .collect()
}

fn user_restriction_effect(state: &AuthorityState, user_id: UserId) -> DevicePolicyEffect {
    DevicePolicyEffect::UserRestrictions {
        user_id,
        restrictions: effective_user_restrictions(state, user_id),
    }
}

fn remove_owner_policies(
    state: &mut AuthorityState,
    owner: &DevicePolicyOwner,
) -> Vec<DevicePolicyEffect> {
    remove_enforcing_admin_policies(state, &enterprise_admin(owner.admin.clone(), owner.user_id))
}

/// Mechanical API-34 owner-clear reset of fields held by the owner's ActiveAdmin.  Removing a
/// value, rather than persisting an explicit default, matches `ActiveAdmin.writeToXml` omission
/// rules while the post-commit effects tell each original owner to clear its live projection.
fn clear_owner_admin_fields(
    state: &mut AuthorityState,
    owner: &DevicePolicyOwner,
    device_owner: bool,
) -> Vec<DevicePolicyEffect> {
    let mut properties = vec![
        DevicePolicyProperty {
            name: "disable-camera".to_owned(),
            value: None,
        },
        DevicePolicyProperty {
            name: "user-restrictions".to_owned(),
            value: None,
        },
        DevicePolicyProperty {
            name: "default-enabled-user-restrictions".to_owned(),
            value: None,
        },
    ];
    if device_owner {
        properties.extend([
            DevicePolicyProperty {
                name: "force_ephemeral_users".to_owned(),
                value: None,
            },
            DevicePolicyProperty {
                name: "is_network_logging_enabled".to_owned(),
                value: None,
            },
            DevicePolicyProperty {
                name: "require_auto_time".to_owned(),
                value: None,
            },
        ]);
    }
    if let Some(admin) = state
        .users
        .get_mut(&owner.user_id)
        .and_then(|data| data.admins.get_mut(&owner.admin))
    {
        apply_properties(&mut admin.properties, &properties);
    }

    let mut data_properties = vec![DevicePolicyProperty {
        name: "current-ime-set".to_owned(),
        value: None,
    }];
    if device_owner {
        data_properties.push(DevicePolicyProperty {
            name: "password-token".to_owned(),
            value: None,
        });
    } else {
        data_properties.push(DevicePolicyProperty {
            name: "owner-installed-ca-cert".to_owned(),
            value: None,
        });
    }
    if let Some(data) = state.users.get_mut(&owner.user_id) {
        // Every name and shape above is a closed owner-local invariant.
        let _ = apply_data_properties(data, &data_properties);
    }
    let mut effects = property_effects(
        Some(owner.admin.clone()),
        owner.user_id,
        false,
        &properties,
        policy::admin_property_domain,
    );
    effects.extend(property_effects(
        Some(owner.admin.clone()),
        owner.user_id,
        false,
        &data_properties,
        policy::data_property_domain,
    ));

    if device_owner {
        let system_log_properties = [
            DevicePolicyProperty {
                name: "last-security-log-retrieval".to_owned(),
                value: None,
            },
            DevicePolicyProperty {
                name: "last-bug-report-request".to_owned(),
                value: None,
            },
            DevicePolicyProperty {
                name: "last-network-log-retrieval".to_owned(),
                value: None,
            },
        ];
        if let Some(system_data) = state.users.get_mut(&USER_SYSTEM) {
            let _ = apply_data_properties(system_data, &system_log_properties);
        }
        effects.extend(property_effects(
            Some(owner.admin.clone()),
            USER_SYSTEM,
            false,
            &system_log_properties,
            policy::data_property_domain,
        ));
    }
    effects
}

/// Exact state mutation and post-save handoff sequence of API-34 `clearUserPoliciesLocked`.
fn clear_user_policies(
    state: &mut AuthorityState,
    user_id: UserId,
    admin: Option<ComponentName>,
    finance_policy_engine: bool,
) -> Vec<DevicePolicyEffect> {
    let properties = [
        DevicePolicyProperty {
            name: "permission-policy".to_owned(),
            value: None,
        },
        DevicePolicyProperty {
            name: "statusbar".to_owned(),
            value: None,
        },
        DevicePolicyProperty {
            name: "secondary-lock-screen".to_owned(),
            value: None,
        },
        DevicePolicyProperty {
            name: "provisioning-state".to_owned(),
            value: None,
        },
        DevicePolicyProperty {
            name: "affiliation-id".to_owned(),
            value: None,
        },
        DevicePolicyProperty {
            name: "lock-task-component".to_owned(),
            value: None,
        },
        DevicePolicyProperty {
            name: "lock-task-features".to_owned(),
            value: None,
        },
    ];
    if let Some(data) = state.users.get_mut(&user_id) {
        data.delegations.clear();
        // The closed property table above cannot fail shape validation.
        let _ = apply_data_properties(data, &properties);
    }

    let mut effects = property_effects(
        admin,
        user_id,
        false,
        &properties[..5],
        policy::data_property_domain,
    );
    // With the finance engine enabled, the engine owns the lock-task projection; legacy
    // clearUserPolicies still clears its XML fields but deliberately skips the direct AM update.
    if !finance_policy_engine {
        effects.extend(property_effects(
            None,
            user_id,
            false,
            &properties[5..],
            policy::data_property_domain,
        ));
    }
    effects.push(DevicePolicyEffect::ClearPermissionPolicyFixedFlags { user_id });
    effects.push(user_restriction_effect(state, user_id));
    effects.push(DevicePolicyEffect::InvalidateCaches { user_id });
    effects
}

/// Mirrors `removeAdminArtifacts`: remove active state and every policy-engine record belonging
/// to the enforcing admin before cache/restriction effects leave the DevicePolicy lock.  The
/// separately persisted restrictions provider is not an ActiveAdmin-owned record in AOSP and is
/// changed only by `setRestrictionsProvider` (including its explicit null clear).
fn remove_admin_artifacts(
    state: &mut AuthorityState,
    user_id: UserId,
    component: &ComponentName,
) -> Vec<DevicePolicyEffect> {
    let mut effects = Vec::new();
    if let Some(data) = state.users.get_mut(&user_id) {
        data.admins.remove(component);
        data.admin_order.retain(|candidate| candidate != component);
        data.removing_admins.remove(component);
    }
    effects.extend(remove_enforcing_admin_policies(
        state,
        &enterprise_admin(component.clone(), user_id),
    ));
    effects.push(DevicePolicyEffect::InvalidateCaches { user_id });
    effects
}

fn remove_enforcing_admin_policies(
    state: &mut AuthorityState,
    admin: &EnforcingAdmin,
) -> Vec<DevicePolicyEffect> {
    let mut changed_restriction_users = BTreeSet::new();
    let mut changed_applications = BTreeSet::new();
    let mut changed_engine = BTreeSet::new();
    for (user_id, policies) in &mut state.engine.local {
        let keys = policies.keys().cloned().collect::<Vec<_>>();
        for key in keys {
            let mut removed = false;
            let mut empty = false;
            if let Some(policy) = policies.get_mut(&key) {
                removed = policy.remove(admin);
                empty = policy.policies.is_empty();
            }
            if removed {
                let (identifier, key_argument) = policy::split_engine_storage_key(&key);
                if identifier.starts_with(policy::USER_RESTRICTION_PREFIX) {
                    changed_restriction_users.insert(*user_id);
                }
                if identifier == policy::APPLICATION_RESTRICTIONS {
                    if let Some(package_name) = key_argument.as_ref() {
                        changed_applications.insert((*user_id, package_name.clone()));
                    }
                }
                changed_engine.insert((identifier, key_argument, *user_id, false));
            }
            if empty {
                policies.remove(&key);
            }
        }
    }
    let global_keys = state.engine.global.keys().cloned().collect::<Vec<_>>();
    let mut changed_global_restriction = false;
    let mut changed_global_engine = BTreeSet::new();
    for key in global_keys {
        let mut removed = false;
        let mut empty = false;
        if let Some(policy) = state.engine.global.get_mut(&key) {
            removed = policy.remove(admin);
            empty = policy.policies.is_empty();
        }
        if removed {
            let (identifier, key_argument) = policy::split_engine_storage_key(&key);
            if identifier.starts_with(policy::USER_RESTRICTION_PREFIX) {
                changed_global_restriction = true;
            }
            changed_global_engine.insert((identifier, key_argument));
        }
        if empty {
            state.engine.global.remove(&key);
        }
    }
    if changed_global_restriction {
        changed_restriction_users.extend(state.users.keys().copied());
    }
    let changed_keys = changed_global_engine
        .iter()
        .cloned()
        .chain(
            changed_engine
                .iter()
                .map(|(identifier, key_argument, _, _)| (identifier.clone(), key_argument.clone())),
        )
        .collect::<BTreeSet<_>>();
    for (identifier, key_argument) in changed_keys {
        if let Some(definition) = policy::engine_definition(&identifier) {
            let key = policy::engine_storage_key(&identifier, key_argument.as_deref());
            refresh_engine_resolved_states(state, &key, definition);
        }
    }
    let mut effects = changed_restriction_users
        .into_iter()
        .map(|user_id| user_restriction_effect(state, user_id))
        .collect::<Vec<_>>();
    effects.extend(
        changed_applications
            .into_iter()
            .map(
                |(user_id, package_name)| DevicePolicyEffect::ApplicationRestrictions {
                    restrictions: effective_application_restrictions(state, user_id, &package_name),
                    user_id,
                    package_name,
                },
            ),
    );
    for (identifier, key_argument, user_id, global) in changed_engine {
        effects.push(DevicePolicyEffect::EnginePolicy(resolved_engine_policy(
            state,
            &identifier,
            key_argument.as_deref(),
            user_id,
            global,
        )));
    }
    // A global policy has a separate global enforcement path and may also alter every user that
    // had a local policy of the same definition.  The injected User adapter owns the complete
    // topology, but all loaded users are replayed here after the persisted state is updated.
    for (identifier, key_argument) in changed_global_engine {
        effects.push(DevicePolicyEffect::EnginePolicy(resolved_engine_policy(
            state,
            &identifier,
            key_argument.as_deref(),
            USER_NULL,
            true,
        )));
        if policy::engine_definition(&identifier)
            .map(|definition| !definition.global_only())
            .unwrap_or(false)
        {
            for user_id in state.users.keys().copied() {
                effects.push(DevicePolicyEffect::EnginePolicy(resolved_engine_policy(
                    state,
                    &identifier,
                    key_argument.as_deref(),
                    user_id,
                    false,
                )));
            }
        }
    }
    if let Some(effect) = unregister_engine_enforcing_admin(state, admin) {
        effects.push(effect);
    }
    effects
}

fn revert_interrupted_transfer(state: &mut AuthorityState, transfer: &TransferMetadata) {
    let source = &transfer.source;
    let target = &transfer.target;
    if transfer.device_owner {
        if let Some(owner) = state.owners.device_owner.as_mut() {
            if owner.user_id == transfer.user_id && owner.admin == *target {
                owner.admin = source.clone();
            }
        }
    } else if let Some(owner) = state.owners.profile_owners.get_mut(&transfer.user_id) {
        if owner.admin == *target {
            owner.admin = source.clone();
        }
    }
    if let Some(data) = state.users.get_mut(&transfer.user_id) {
        if let Some(mut admin) = data.admins.remove(target) {
            admin.component = source.clone();
            data.admins.insert(source.clone(), admin);
        }
        for component in &mut data.admin_order {
            if *component == *target {
                *component = source.clone();
            }
        }
        data.removing_admins.remove(target);
    }
}
