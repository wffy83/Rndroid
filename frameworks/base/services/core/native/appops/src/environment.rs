// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production Package, ActivityManager, Permission, User, and PlatformCompat inputs for AppOps.
//!
//! Package facts remain direct local-owner reads, matching `PackageManagerInternal`. Permission
//! checks use ActivityManager's process-local authority, while compatibility reporting keeps its
//! existing Binder owner. Permission metadata is queried from its owner at the exact AppOps use
//! site; it is never copied into AppOps. These adapters create no state, thread, Looper, or retry
//! policy.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use crate::native_user_manager_internal as native_user_manager_internal_client;
#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{AppOpsAttributionTrustEnvironment, PermissionAttributionTrustClient};
use crate::native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority;
use crate::native_activity_manager_runtime::uid_observer::UidStateAuthority;
use crate::native_activity_manager_runtime::user_controller::{
    ActivityManagerIncomingUserError, AppOpsResetAllModesIncomingUserProjection,
};
use crate::native_appops_runtime::{
    ActivityManagerAppOpsUidEnvironment, AppOpsBinderEnvironment, AppOpsBinderPermission,
    AppOpsIncomingUserError, AppOpsManagementEnvironment, AppOpsModeWatcherEnvironment,
    AppOpsOperationWatcherEnvironment, AppOpsPackageFacts, AppOpsResetChange, AppOpsResetEnvironment,
    AppOpsRuntimeSamplingEnvironment, AppOpsUidStateEnvironment,
};
use crate::native_appops_state::{AppOpCatalog, MODE_ALLOWED, MODE_FOREGROUND, PER_USER_RANGE};
use native_framework::native_binder_process::BinderCallingIdentity;
use crate::native_package_service::{
    appops_consumer::PackageAppOpsSignedUserId, PackageSnapshotAuthority,
};
use crate::native_permission_manager::PermissionAppOpsAdapter;
use crate::native_user_client::UserSnapshotAuthority;
use std::collections::BTreeSet;
use std::ffi::{c_char, CString};
use std::sync::{Arc, Mutex};

const INVALID_ATTRIBUTION_TAG_CHANGE_ID: i64 = 151_105_954;
const UPDATE_APP_OPS_STATS: &str = "android.permission.UPDATE_APP_OPS_STATS";
const MANAGE_APPOPS: &str = "android.permission.MANAGE_APPOPS";
const MANAGE_APP_OPS_MODES: &str = "android.permission.MANAGE_APP_OPS_MODES";
const GET_APP_OPS_STATS: &str = "android.permission.GET_APP_OPS_STATS";
const GET_HISTORICAL_APP_OPS_STATS: &str = "android.permission.GET_HISTORICAL_APP_OPS_STATS";
const WATCH_APPOPS: &str = "android.permission.WATCH_APPOPS";
const MANAGE_APP_OPS_RESTRICTIONS: &str = "android.permission.MANAGE_APP_OPS_RESTRICTIONS";
const INTERACT_ACROSS_USERS_FULL: &str = "android.permission.INTERACT_ACROSS_USERS_FULL";
const INTERACT_ACROSS_USERS: &str = "android.permission.INTERACT_ACROSS_USERS";
const EXEMPT_FROM_AUDIO_RECORD_RESTRICTIONS: &str =
    "android.permission.EXEMPT_FROM_AUDIO_RECORD_RESTRICTIONS";
const ANDROID_M_API_LEVEL: i32 = 23;
const FLAG_PERMISSION_REVOKED_COMPAT: u32 = 1 << 3;
const FLAG_PERMISSION_GRANTED_BY_ROLE: u32 = 1 << 15;

struct ContextPackageManager(native_framework::native_service_context_client::PackageManager);
impl crate::native_appops_runtime::AppOpsPackageManager for ContextPackageManager {
    fn permission_controller_package_name(&self) -> binder::Result<String> {
        self.0.permission_controller_package_name()
    }
    fn package_uid_for_user(&self, package: &str, user: i32) -> binder::Result<Option<i32>> {
        self.0.package_uid_for_user(Some(package), user)
    }
}

/// Original Context UserManager query used only for AppOps `USER_ALL` expansion.
trait AppOpsUserEnvironment: Send + Sync {
    /// Excludes partial/pre-created users but retains dying users, with original errors.
    fn all_user_ids(&self) -> binder::Result<Vec<i32>>;
}

/// Permission-owner definition projection consumed by AppOps management calls.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsPermissionDefinition {
    /// Whether the base protection is `PROTECTION_DANGEROUS`.
    pub runtime: bool,
    /// Foreground permission's linked background permission, when defined.
    pub background_permission: Option<String>,
}

/// Permission-owner facts read live by AppOps Binder and runtime-sampling paths.
///
/// The Permission owner retains both the definition registry and the indicator-exemption set.
/// AppOps deliberately retains neither a snapshot nor a derived cache.
pub trait AppOpsPermissionEnvironment: Send + Sync {
    /// Returns the current packages exempted from privacy-indicator chain proxy visibility.
    fn indicator_exempted_packages(&self) -> Result<BTreeSet<String>, String>;

    /// Whether the current definition is dangerous. Missing definitions return `false`.
    fn permission_is_dangerous(&self, permission_name: &str) -> Result<bool, String>;

    /// Whether the current definition is dangerous or carries `PROTECTION_FLAG_APPOP`.
    /// Missing definitions return `false`, matching NameNotFoundException.
    fn permission_collects_notes(&self, permission_name: &str) -> Result<bool, String>;
}

/// AMS's exact `handleIncomingUser` edge used by `resetAllModes`.
pub trait AppOpsManagementActivityManagerSource: Send + Sync {
    /// Must preserve the incoming Binder identity and call with `allowAll=true`,
    /// `requireFull=true`, operation `resetAllModes`, and no caller package. Permission/shell
    /// denials and unsupported special-user arguments must retain their Binder exception kind.
    ///
    /// This deliberately has no caller UID/PID parameters: the single production AMS projection
    /// captures the live Binder transaction at this synchronous boundary. Replaying an AppOps-side
    /// copy would make it possible for a local caller to substitute identity.
    fn handle_reset_all_modes_incoming_user(
        &self,
        requested_user_id: i32,
    ) -> Result<i32, AppOpsIncomingUserError>;
}

/// Zero-cache AppOps projection over AMS's one `resetAllModes` incoming-user endpoint.
///
/// The wrapped projection retains AMS's `UserControllerAuthority`; this adapter retains only that
/// clone. It does not clear identity, create a Binder hop, cache a user result, or interpret an
/// error message to choose its exception category.
#[derive(Clone)]
pub struct NativeAppOpsManagementActivityManagerSource {
    incoming_user: AppOpsResetAllModesIncomingUserProjection,
}

impl NativeAppOpsManagementActivityManagerSource {
    /// Wraps AMS's fixed API-34 AppOps projection without copying AMS or User state.
    pub fn new(incoming_user: AppOpsResetAllModesIncomingUserProjection) -> Self {
        Self { incoming_user }
    }
}

impl AppOpsManagementActivityManagerSource for NativeAppOpsManagementActivityManagerSource {
    fn handle_reset_all_modes_incoming_user(
        &self,
        requested_user_id: i32,
    ) -> Result<i32, AppOpsIncomingUserError> {
        self.incoming_user
            .handle_incoming_user(requested_user_id)
            .map_err(map_activity_manager_incoming_user_error)
    }
}

fn map_activity_manager_incoming_user_error(
    error: ActivityManagerIncomingUserError,
) -> AppOpsIncomingUserError {
    match error {
        ActivityManagerIncomingUserError::Security(message) => {
            AppOpsIncomingUserError::Security(message)
        }
        ActivityManagerIncomingUserError::IllegalArgument(message) => {
            AppOpsIncomingUserError::IllegalArgument(message)
        }
        ActivityManagerIncomingUserError::Unavailable(message) => {
            AppOpsIncomingUserError::Unavailable(message)
        }
    }
}

/// Package facts needed only by AppOps management calls.
pub trait AppOpsManagementPackageSource: Send + Sync {
    /// PackageManager package order for a full UID, honoring the current Binder identity. AppOps
    /// deliberately invokes this under the incoming identity for REVOKED_COMPAT/reset callbacks
    /// and under a cleared identity for UID role-grant lookup. Package's nullable result follows
    /// AppOpsService's local helper and is represented here as an empty vector; query failures
    /// remain errors.
    fn packages_for_uid(&self, uid: u32) -> Result<Vec<String>, String>;

    /// `PackageManagerInternal.getPackageUid(name, 0, userId)`. `None` is Package's
    /// `Process.INVALID_UID`, not a query failure.
    fn package_uid(&self, user_id: u32, package_name: &str) -> Result<Option<u32>, String>;

    /// `getPackageUid(..., MATCH_UNINSTALLED_PACKAGES, userId)` under the incoming Binder
    /// identity; signed special-user values are passed through instead of normalized by AppOps.
    /// `None` is Package's `Process.INVALID_UID`, not a query failure.
    fn package_uid_including_uninstalled(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<Option<u32>, String>;

    /// `PackageManagerInternal.getUidTargetSdkVersion` for the full UID. Errors must not be
    /// replaced with a target-SDK default.
    fn uid_target_sdk_version(&self, uid: u32) -> Result<i32, String>;
}

/// Zero-cache AppOps projection over Package's management-query authority.
///
/// Package remains responsible for AppsFilter visibility, SDK-sandbox and shared-UID handling,
/// and all query error classification. This adapter retains only Package's live authority handle:
/// every method forwards synchronously under whichever Binder calling identity the AppOps call
/// site established. In particular, it never clears, restores, captures, or substitutes identity.
#[derive(Clone)]
pub struct NativeAppOpsManagementPackageSource {
    packages: PackageSnapshotAuthority,
}

impl NativeAppOpsManagementPackageSource {
    /// Wraps Package's four API-34 AppOps management projections without copying Package state.
    pub fn new(packages: PackageSnapshotAuthority) -> Self {
        Self { packages }
    }
}

impl AppOpsManagementPackageSource for NativeAppOpsManagementPackageSource {
    fn packages_for_uid(&self, uid: u32) -> Result<Vec<String>, String> {
        self.packages
            .appops_management_packages_for_uid(uid)
            // AppOpsService's local `getPackagesForUid` helper maps PackageManager's nullable
            // result to `EmptyArray.STRING`; this is not a fallback for a query failure.
            .map(|packages| packages.into_packages_or_empty())
            // The management trait predates Package's typed error. Preserve failure as failure
            // at this boundary without inspecting its text or substituting a package result.
            .map_err(|error| error.to_string())
    }

    fn package_uid(&self, user_id: u32, package_name: &str) -> Result<Option<u32>, String> {
        self.packages
            .appops_management_package_uid(user_id, package_name)
            // `None` remains Package's API-34 INVALID_UID result; errors are never converted to
            // that sentinel.
            .map_err(|error| error.to_string())
    }

    fn package_uid_including_uninstalled(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<Option<u32>, String> {
        self.packages
            .appops_management_package_uid_including_uninstalled(
                // `resetAllModes` passes the AMS-validated signed handle through to Package.
                // Do not normalize special values in AppOps.
                PackageAppOpsSignedUserId::new(user_id),
                package_name,
            )
            // `None` remains Package's API-34 INVALID_UID result; errors are never converted to
            // that sentinel.
            .map_err(|error| error.to_string())
    }

    fn uid_target_sdk_version(&self, uid: u32) -> Result<i32, String> {
        self.packages
            .appops_management_uid_target_sdk_version(uid)
            // Package applies its full-UID (including shared UID and SDK sandbox) semantics.
            // AppOps retains neither a target-SDK cache nor a default value.
            .map_err(|error| error.to_string())
    }
}

/// Permission facts and mutations needed only by AppOps management calls.
pub trait AppOpsManagementPermissionSource: Send + Sync {
    /// Returns the packages currently declaring one AppOps-backed permission, preserving
    /// PermissionManagerServiceInternal's owner-defined membership and order.  This is used only
    /// by AppOpsCheckingService's persisted-state migrations.
    fn app_op_permission_packages(&self, permission_name: &str) -> Result<Vec<String>, String>;

    /// Returns one current reconciled definition under the incoming identity; `None` matches
    /// `NameNotFoundException`.
    fn permission_definition(
        &self,
        permission_name: &str,
    ) -> Result<Option<AppOpsPermissionDefinition>, String>;

    /// Mirrors the system-context `PackageManager.checkPermission` under the incoming identity.
    /// AppOps' API-34 service context belongs to system user 0 even when `uid` belongs to another
    /// user; only the subsequent `updatePermissionFlags` call targets the UID's user.
    fn system_context_package_permission_granted(
        &self,
        permission_name: &str,
        package_name: &str,
    ) -> Result<bool, String>;

    /// Mirrors `PackageManager.getPermissionFlags`; AppOps invokes this only while identity is
    /// cleared for role-grant preservation.
    fn permission_flags(
        &self,
        permission_name: &str,
        package_name: &str,
        user_id: u32,
    ) -> Result<u32, String>;

    /// Mirrors `PackageManager.updatePermissionFlags` for REVOKED_COMPAT only; AppOps clears and
    /// restores identity around each individual call.
    fn update_permission_flags(
        &self,
        permission_name: &str,
        package_name: &str,
        user_id: u32,
        mask: u32,
        values: u32,
    ) -> Result<(), String>;
}

/// AppOps Framework permission queries retain the actual system Context. No Permission service
/// authority or Package snapshot is acquired while constructing these query references.
///
/// Permission service remains the definition authority; the Framework owns the indicator cache.
/// This wrapper performs no identity manipulation: callers retain their original identity scopes.
#[derive(Clone)]
pub struct NativeAppOpsPermissionSource {
    context_permissions: native_framework::native_context_abi::ContextPermissionInfo,
    context_strings: native_framework::native_context_abi::ContextStrings,
}

impl NativeAppOpsPermissionSource {
    /// Retains the real Context query reference without eagerly constructing its Managers.
    pub fn new(context_permissions: native_framework::native_context_abi::ContextPermissionInfo,
        context_strings: native_framework::native_context_abi::ContextStrings) -> Self {
        Self { context_permissions, context_strings }
    }
}

impl AppOpsPermissionEnvironment for NativeAppOpsPermissionSource {
    fn indicator_exempted_packages(&self) -> Result<BTreeSet<String>, String> {
        native_framework::native_permission_framework_client::indicator_exempted_packages(&self.context_strings)
            .map(|values| values.into_iter().collect())
            .map_err(|error| error.to_string())
    }

    fn permission_is_dangerous(&self, permission_name: &str) -> Result<bool, String> {
        self.context_permissions.protection_level(permission_name)
            .map(|level| level.map_or(false, |level| level & 0xf == 1))
            .map_err(|error| error.to_string())
    }

    fn permission_collects_notes(&self, permission_name: &str) -> Result<bool, String> {
        self.context_permissions.protection_level(permission_name)
            .map(|level| level.map_or(false, |level| level & 0xf == 1 || level & 0x40 != 0))
            .map_err(|error| error.to_string())
    }
}

/// Existing management adapter, retained at the later management attachment, not by the
/// constructor's Framework metadata/indicator queries. Its remaining direct calls need separate
/// original-API closure; this separation does not mark those calls complete.
pub struct NativeAppOpsManagementPermissionSource {
    permission: PermissionAppOpsAdapter,
}
impl NativeAppOpsManagementPermissionSource {
    /// Wraps the same live Permission authority without copying grant or definition state.
    pub fn new(permission: PermissionAppOpsAdapter) -> Self { Self { permission } }
}

impl AppOpsManagementPermissionSource for NativeAppOpsManagementPermissionSource {
    fn app_op_permission_packages(&self, permission_name: &str) -> Result<Vec<String>, String> {
        self.permission
            .app_op_permission_packages(permission_name)
            .map_err(|error| error.to_string())
    }

    fn permission_definition(
        &self,
        permission_name: &str,
    ) -> Result<Option<AppOpsPermissionDefinition>, String> {
        self.permission
            .permission_definition(permission_name)
            .map(|definition| {
                definition.map(|definition| AppOpsPermissionDefinition {
                    runtime: definition.runtime,
                    background_permission: definition.background_permission,
                })
            })
            .map_err(|error| error.to_string())
    }

    fn system_context_package_permission_granted(
        &self,
        permission_name: &str,
        package_name: &str,
    ) -> Result<bool, String> {
        self.permission
            .system_context_package_permission_granted(permission_name, package_name)
            .map_err(|error| error.to_string())
    }

    fn permission_flags(
        &self,
        permission_name: &str,
        package_name: &str,
        user_id: u32,
    ) -> Result<u32, String> {
        self.permission
            .permission_flags(permission_name, package_name, user_id)
            .map_err(|error| error.to_string())
    }

    fn update_permission_flags(
        &self,
        permission_name: &str,
        package_name: &str,
        user_id: u32,
        mask: u32,
        values: u32,
    ) -> Result<(), String> {
        self.permission
            .update_permission_flags(permission_name, package_name, user_id, mask, values)
            .map_err(|error| error.to_string())
    }
}

/// User owner's exact cached-ID projection used by AppOpsCheckingService XML upgrades.
///
/// This deliberately maps `UserManagerInternal.getUserIds()`, not `UserManager.getUsers()` or
/// AppOps' `USER_ALL` expansion.  In particular, User owns the distinction around a user that
/// has begun removal but still appears in its cached internal ID array.
pub trait AppOpsManagementUserSource: Send + Sync {
    /// Returns one live `UserManagerInternal.getUserIds()` snapshot in User-owner order.
    fn user_ids(&self) -> Result<Vec<u32>, String>;
}

/// Zero-cache adapter over User's existing `UserManagerInternal.getUserIds` projection.
#[derive(Clone)]
pub struct NativeAppOpsManagementUserSource {
    users: UserSnapshotAuthority,
}

impl NativeAppOpsManagementUserSource {
    /// Retains only User's snapshot authority; it does not copy the cached ID array.
    pub fn new(users: UserSnapshotAuthority) -> Self {
        Self { users }
    }
}

impl AppOpsManagementUserSource for NativeAppOpsManagementUserSource {
    fn user_ids(&self) -> Result<Vec<u32>, String> {
        self.users.get_user_ids()
    }
}

/// DevicePolicy's API-34 special reset ownership.
pub trait AppOpsManagementDevicePolicySource: Send + Sync {
    /// Mirrors `DevicePolicyManagerInternal.supportsResetOp`.
    fn supports_reset_op(&self, code: u32) -> Result<bool, String>;

    /// Mirrors `DevicePolicyManagerInternal.resetOp` under the original Binder identity.
    fn reset_op(
        &self,
        code: u32,
        requested_package_name: Option<&str>,
        requested_user_id: i32,
    ) -> Result<(), String>;
}

/// Storage's synchronous AppOps mode-change observer.
pub trait AppOpsManagementStorageSource: Send + Sync {
    /// Mirrors `StorageManagerInternal.onAppOpsChanged` synchronously under the incoming Binder
    /// identity, without a thread or identity hop.
    fn on_app_ops_changed(
        &self,
        code: u32,
        uid: u32,
        package_name: Option<&str>,
        mode: i32,
        previous_mode: i32,
    ) -> Result<(), String>;
}

/// Late process-local owner projections required by AppOps management APIs.
///
/// AMS constructs AppOps before its UserController exists, and DevicePolicy is started later by
/// SystemServer. The host attaches this complete required bundle once; AppOps calls fail closed
/// before that edge instead of installing no-op owner substitutes. Storage is deliberately not a
/// prerequisite because API 34 treats its independently published LocalService as nullable.
#[derive(Clone)]
pub struct NativeAppOpsManagementDependencies {
    /// AMS UserController projection.
    pub activity_manager: Arc<dyn AppOpsManagementActivityManagerSource>,
    /// Live PackageManager management-query projection.
    pub package: Arc<dyn AppOpsManagementPackageSource>,
    /// Live UserManagerInternal cached-ID projection for checking-service migration only.
    pub user: Arc<dyn AppOpsManagementUserSource>,
    /// Permission definition/grant-state projection.
    pub permission: Arc<dyn AppOpsManagementPermissionSource>,
    /// DevicePolicyManagerInternal reset projection.
    pub device_policy: Arc<dyn AppOpsManagementDevicePolicySource>,
}

impl NativeAppOpsManagementDependencies {
    /// Builds the production management dependency bundle from real owner projections.
    ///
    /// This is the sole AppOps-side construction edge for Package's management and User's cached
    /// ID projections. The resulting adapters perform each owner query live; callers must attach
    /// this bundle with `NativeAppOpsManagementAdapter::attach_dependencies`.
    pub fn new_production(
        activity_manager: Arc<dyn AppOpsManagementActivityManagerSource>,
        package_snapshot: PackageSnapshotAuthority,
        user_snapshot: UserSnapshotAuthority,
        permission: Arc<dyn AppOpsManagementPermissionSource>,
        device_policy: Arc<dyn AppOpsManagementDevicePolicySource>,
    ) -> Self {
        Self {
            activity_manager,
            package: Arc::new(NativeAppOpsManagementPackageSource::new(package_snapshot)),
            user: Arc::new(NativeAppOpsManagementUserSource::new(user_snapshot)),
            permission,
            device_policy,
        }
    }
}

#[cfg(native_services_image)]
type PackageManagerLocal = Arc<crate::native_package_service::manager_local::PackageManagerLocalImpl>;
#[cfg(not(native_services_image))]
use native_package_manager_local_client::PackageManagerLocal;

/// One-use Package/User read used by AppOps' API-34 boot UID-state initialization.
///
/// Retains Package's shared immutable Computer throughout the complete user/package loop,
/// releasing it on normal return or error, not while constructing a detached boot inventory.
#[derive(Clone)]
pub struct NativeAppOpsPackageBootInventory {
    packages: Arc<std::sync::Mutex<Option<PackageManagerLocal>>>,
    // AppOpsService.mUserManagerInternal: shared by copies of this original instance field,
    // populated at first use, not by the host during AppOps construction.
    users: Arc<std::sync::Mutex<Option<native_user_manager_internal_client::UserManagerInternal>>>,
}

impl NativeAppOpsPackageBootInventory {
    fn new() -> Self {
        Self {
            packages: Arc::new(std::sync::Mutex::new(None)),
            users: Arc::new(std::sync::Mutex::new(None)),
        }
    }

    /// Original getter evaluated before entering the AppOps monitor for initializeUidStates.
    pub fn user_manager_internal(&self)
        -> Result<native_user_manager_internal_client::UserManagerInternal, String> {
        if self.users.lock().expect("AppOps UMI field").is_none() {
            let users = native_user_manager_internal_client::UserManagerInternal::get();
            *self.users.lock().expect("AppOps UMI field") = users;
        }
        let users = self.users.lock().expect("AppOps UMI field").clone();
        users.ok_or_else(|| "UserManagerInternal not loaded".to_owned())
    }

    /// Called under the original AppOps monitor, using the UMI selected before that monitor.
    pub fn initialize_uid_packages(&self,
        users: &native_user_manager_internal_client::UserManagerInternal,
        initialize: &mut dyn FnMut(u32, &str)) -> Result<(), String> {
        let user_ids = users.user_ids().map_err(|error| error.to_string())?;
        self.initialize_users_packages(&user_ids, initialize)
    }

    /// Original initializeUserUidStates obtains a fresh Package snapshot, not all User IDs.
    pub fn initialize_user_packages(&self, user_id: i32,
        initialize: &mut dyn FnMut(u32, &str)) -> Result<(), String> {
        self.initialize_users_packages(&[user_id as u32], initialize)
    }

    fn initialize_users_packages(&self, user_ids: &[u32],
        initialize: &mut dyn FnMut(u32, &str)) -> Result<(), String> {
        let manager = {
            let mut cached = self.packages.lock().expect("AppOps PackageManagerLocal field");
            if cached.is_none() {
                #[cfg(native_services_image)]
                let manager = crate::native_package_service::manager_local::PackageManagerLocalImpl::get();
                #[cfg(not(native_services_image))]
                let manager = PackageManagerLocal::get();
                *cached = manager;
            }
            cached.clone()
        }.ok_or_else(|| "PackageManagerLocal not loaded".to_owned())?;
        let snapshot = manager.unfiltered_snapshot().map_err(|error| error.to_string())?;
        for &user_id in user_ids {
            let mut visit = |app_id: u32, package_name: &str| {
                let uid = native_framework::native_user_handle::get_uid(user_id as i32, app_id as i32) as u32;
                initialize(uid, package_name);
            };
            #[cfg(native_services_image)]
            for state in snapshot.package_states() {
                visit(state.app_id(), state.package_name());
            }
            #[cfg(not(native_services_image))]
            snapshot.for_each_package(&mut visit);
        }
        Ok(())
    }
}

impl AppOpsUserEnvironment for native_framework::native_context_abi::ContextUsers {
    fn all_user_ids(&self) -> binder::Result<Vec<i32>> {
        self.user_ids()
    }
}

/// AppOps' narrow production view of Package, ActivityManager, Permission, User, and
/// PlatformCompat.
#[derive(Clone)]
struct NativeAppOpsEnvironment {
    system_services: Option<native_framework::native_service_context_client::ServiceContext>,
    activity_manager_permissions: Arc<ActivityManagerPermissionAuthority>,
    users: Arc<dyn AppOpsUserEnvironment>,
    permission: Arc<dyn AppOpsPermissionEnvironment>,
}

impl NativeAppOpsEnvironment {
    /// Attaches AppOps to the exact Package, AMS, User, and Permission owner projections.
    ///
    /// Every input is mandatory for production composition. In particular, Permission's dynamic
    /// metadata is kept as a live owner query rather than a boot-time AppOps copy.
    fn new(
        activity_manager_permissions: Arc<ActivityManagerPermissionAuthority>,
        users: Arc<dyn AppOpsUserEnvironment>,
        permission: Arc<dyn AppOpsPermissionEnvironment>,
        system_services: Option<native_framework::native_service_context_client::ServiceContext>,
    ) -> Self {
        Self {
            system_services,
            activity_manager_permissions,
            users,
            permission,
        }
    }

    fn check_permission(&self, permission: &str, pid: i32, uid: u32) -> Result<bool, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed Binder range"))?;
        self.activity_manager_permissions
            .check_permission(Some(permission), pid, uid)
    }

    fn change_enabled_by_package(&self, package_name: &str, user_id: u32) -> Result<bool, String> {
        let package_name = CString::new(package_name)
            .map_err(|_| "Android package name contains an embedded NUL".to_owned())?;
        let user_id = i32::try_from(user_id)
            .map_err(|_| format!("Android user ID {user_id} exceeds the signed range"))?;
        let mut enabled = 0;
        // SAFETY: the C string and output pointer remain valid for the synchronous Binder call.
        let status = unsafe {
            native_appops_is_change_enabled_by_package(
                INVALID_ATTRIBUTION_TAG_CHANGE_ID,
                package_name.as_ptr(),
                user_id,
                &mut enabled,
            )
        };
        if status != 0 {
            return Err(format!(
                "PlatformCompat package query for invalid attribution tags failed: {status}"
            ));
        }
        Ok(enabled != 0)
    }

    fn change_enabled_by_uid(&self, uid: u32) -> Result<bool, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed Binder range"))?;
        let mut enabled = 0;
        // SAFETY: the output pointer remains valid for the synchronous Binder call.
        let status = unsafe {
            native_appops_is_change_enabled_by_uid(
                INVALID_ATTRIBUTION_TAG_CHANGE_ID,
                uid,
                &mut enabled,
            )
        };
        if status != 0 {
            return Err(format!(
                "PlatformCompat UID query for invalid attribution tags failed: {status}"
            ));
        }
        Ok(enabled != 0)
    }
}

impl AppOpsBinderEnvironment for NativeAppOpsEnvironment {
    fn package_exists(&self, package_name: &str) -> Result<bool, String> {
        native_package_manager_internal_client::PackageManagerInternal::get()
            .ok_or("PackageManagerInternal is null")?.package_state(package_name, 0)
            .map(|state| state.is_some()).map_err(|error| error.to_string())
    }

    fn filter_app_access(
        &self,
        package_name: &str,
        calling_uid: u32,
        user_id: u32,
    ) -> Result<bool, String> {
        native_package_manager_internal_client::PackageManagerInternal::get()
            .ok_or("PackageManagerInternal is null")?
            .filter_app_access(package_name, calling_uid as i32, user_id as i32)
            .map_err(|error| error.to_string())
    }

    fn package_facts(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<AppOpsPackageFacts>, String> {
        let manager = native_package_manager_internal_client::PackageManagerInternal::get()
            .ok_or("PackageManagerInternal is null")?;
        let Some(facts) = manager.package_state(package_name, user_id as i32)
            .map_err(|error| error.to_string())? else { return Ok(None); };
        let Some(tags) = facts.attribution_tags else { return Ok(None); };
        // Original getBypassforPackage passes getAppId(), not a UID composed for userId.
        let record_audio_restriction_exempt = self.system_services.as_ref()
            .ok_or("AppOps Context is not bound")?
            .check_permission(EXEMPT_FROM_AUDIO_RECORD_RESTRICTIONS, -1, facts.app_id as i32)
            .map_err(|error| error.to_string())? == 0;
        Ok(Some(AppOpsPackageFacts { app_id: facts.app_id, attribution_tags: tags.into_iter().collect(),
            privileged: facts.privileged, record_audio_restriction_exempt, suspended: facts.suspended }))
    }

    fn package_attribution_tags(&self, package_name: &str)
        -> Result<Option<BTreeSet<String>>, String> {
        let manager = native_package_manager_internal_client::PackageManagerInternal::get()
            .ok_or("PackageManagerInternal is null")?;
        manager.package_attributions(&package_name.to_utf16_vec())
            .map(|package| package.map(|tags| tags.into_iter().map(|value| value.tag).collect()))
            .map_err(|error| error.to_string())
    }

    fn sdk_sandbox_package_name(&self) -> Result<Option<String>, String> {
        self.system_services.as_ref().ok_or("AppOps Context is not bound")?
            .package_manager().map_err(|error| error.to_string())?
            .ok_or("Context PackageManager is null")?
            .sdk_sandbox_package_name().map_err(|error| error.to_string())
    }

    fn enforce_valid_attribution_tag(
        &self,
        package_name: &str,
        user_id: u32,
        calling_uid: u32,
    ) -> Result<bool, String> {
        // Preserve Java's short-circuit order because each PlatformCompat query also reports the
        // change. The UID query must not run when the package query disables enforcement.
        if !self.change_enabled_by_package(package_name, user_id)? {
            return Ok(false);
        }
        self.change_enabled_by_uid(calling_uid)
    }

    fn has_permission(
        &self,
        permission: AppOpsBinderPermission,
        pid: i32,
        uid: u32,
    ) -> Result<bool, String> {
        self.check_permission(
            match permission {
                AppOpsBinderPermission::UpdateAppOpsStats => UPDATE_APP_OPS_STATS,
                AppOpsBinderPermission::ManageAppOps => MANAGE_APPOPS,
                AppOpsBinderPermission::ManageAppOpsModes => MANAGE_APP_OPS_MODES,
                AppOpsBinderPermission::GetAppOpsStats => GET_APP_OPS_STATS,
                AppOpsBinderPermission::GetHistoricalAppOpsStats => GET_HISTORICAL_APP_OPS_STATS,
                AppOpsBinderPermission::WatchAppOps => WATCH_APPOPS,
                AppOpsBinderPermission::ManageAppOpsRestrictions => MANAGE_APP_OPS_RESTRICTIONS,
                AppOpsBinderPermission::InteractAcrossUsersFull => INTERACT_ACROSS_USERS_FULL,
                AppOpsBinderPermission::InteractAcrossUsers => INTERACT_ACROSS_USERS,
            },
            pid,
            uid,
        )
    }

    fn activity_manager_internal(&self) -> Option<crate::native_appops_runtime::AppOpsInstrumentationQuery> {
        let ami = ActivityManagerInternal::get()?;
        Some(Arc::new(move |uid| ami.instrumentation_source_uid(uid)))
    }

    fn package_manager(&self) -> binder::Result<Option<Arc<dyn crate::native_appops_runtime::AppOpsPackageManager>>> {
        let context = self.system_services.as_ref().ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("AppOps Context is null")))?;
        Ok(context.package_manager()?.map(|manager|
            Arc::new(ContextPackageManager(manager)) as Arc<dyn crate::native_appops_runtime::AppOpsPackageManager>))
    }

    fn context_check_permission(&self, permission: &str, pid: i32, uid: i32) -> binder::Result<i32> {
        self.system_services.as_ref().ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("AppOps Context is null")))?
            .check_permission(permission, pid, uid)
    }

    fn context_enforce_permission(&self, permission: &str, pid: i32, uid: i32, message: &str) -> binder::Result<()> {
        self.system_services.as_ref().ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("AppOps Context is null")))?
            .enforce_permission(permission, pid, uid, message)
    }

    fn indicator_exempted_packages(&self) -> Result<BTreeSet<String>, String> {
        self.permission.indicator_exempted_packages()
    }

    fn all_user_ids(&self) -> binder::Result<Vec<i32>> {
        self.users.all_user_ids()
    }

    fn permission_collects_notes(&self, permission_name: &str) -> Result<bool, String> {
        self.permission.permission_collects_notes(permission_name)
    }
}

/// AppOps-owned production implementation of runtime access-message sampling inputs.
///
/// Package retains installed-state, manifest and ArrayMap order. Permission definitions are read
/// live for every five-minute initialization/resample event on AMS's MainHandler. No unavailable
/// query is converted into an empty package list or a non-collecting operation.
pub(crate) struct NativeAppOpsRuntimeSamplingEnvironment {
    catalog: AppOpCatalog,
    context: native_framework::native_context_abi::ContextUsers,
    permission: Arc<dyn AppOpsPermissionEnvironment>,
}

impl NativeAppOpsRuntimeSamplingEnvironment {
    /// Shared getPackageInfo/isSamplingTarget body; observer keeps its notification name.
    pub(crate) fn sampling_target(&self,
        manager: &native_package_manager_internal_client::PackageManagerInternal,
        name: &str) -> Result<Option<String>, String> {
        let Some(package) = manager.package_permissions(name, native_framework::native_process_uid::my_uid(),
            self.context.user_id()).map_err(|error| error.to_string())? else { return Ok(None); };
        let Some(requested) = package.requested_permissions else { return Ok(None); };
        for permission in requested {
            if self.permission.permission_is_dangerous(&permission)? {
                return Ok(Some(package.package_name));
            }
        }
        Ok(None)
    }
    pub(crate) fn new(
        catalog: AppOpCatalog,
        context: native_framework::native_context_abi::ContextUsers,
        permission: Arc<dyn AppOpsPermissionEnvironment>,
    ) -> Self {
        Self {
            catalog,
            context,
            permission,
        }
    }
}

impl AppOpsRuntimeSamplingEnvironment for NativeAppOpsRuntimeSamplingEnvironment {
    fn sampling_target_package_names(&self) -> Result<Vec<String>, String> {
        let manager = native_package_manager_internal_client::PackageManagerInternal::get()
            .ok_or("PackageManagerInternal is null")?;
        let names = manager.package_names().map_err(|error| error.to_string())?;
        let mut targets = Vec::new();
        for name in names {
            if let Some(target) = self.sampling_target(&manager, &name)? { targets.push(target); }
        }
        Ok(targets)
    }

    fn should_collect_notes(&self, code: u32) -> Result<bool, String> {
        if self
            .catalog
            .force_collect_notes(code)
            .map_err(|error| error.to_string())?
        {
            return Ok(true);
        }
        let Some(permission_name) = self.catalog.permission_for_code(code) else {
            return Ok(false);
        };
        self.permission.permission_collects_notes(permission_name)
    }
}

/// AppOps-owned production implementation of management/reset cross-owner sequencing.
pub(crate) struct NativeAppOpsManagementEnvironment {
    catalog: AppOpCatalog,
    dependencies: Mutex<Option<NativeAppOpsManagementDependencies>>,
    storage: Mutex<Option<Arc<dyn AppOpsManagementStorageSource>>>,
}

impl NativeAppOpsManagementEnvironment {
    pub(crate) fn new(catalog: AppOpCatalog) -> Self {
        Self {
            catalog,
            dependencies: Mutex::new(None),
            storage: Mutex::new(None),
        }
    }

    pub(crate) fn attach_dependencies(
        &self,
        dependencies: NativeAppOpsManagementDependencies,
    ) -> Result<(), String> {
        let mut slot = self
            .dependencies
            .lock()
            .map_err(|_| "AppOps management dependency slot is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("AppOps management dependencies were attached more than once".to_owned());
        }
        *slot = Some(dependencies);
        Ok(())
    }

    pub(crate) fn ensure_dependencies_attached(&self) -> Result<(), String> {
        self.dependencies().map(|_| ())
    }

    pub(crate) fn attach_storage(
        &self,
        storage: Arc<dyn AppOpsManagementStorageSource>,
    ) -> Result<(), String> {
        let mut slot = self
            .storage
            .lock()
            .map_err(|_| "AppOps Storage dependency slot is poisoned".to_owned())?;
        if slot.is_some() {
            return Err("AppOps Storage dependency was attached more than once".to_owned());
        }
        *slot = Some(storage);
        Ok(())
    }

    fn notify_storage(
        &self,
        code: u32,
        uid: u32,
        package_name: Option<&str>,
        mode: i32,
        previous_mode: i32,
    ) -> Result<(), String> {
        let storage = self
            .storage
            .lock()
            .map_err(|_| "AppOps Storage dependency slot is poisoned".to_owned())?
            .clone();
        let Some(storage) = storage else {
            return Ok(());
        };
        storage.on_app_ops_changed(code, uid, package_name, mode, previous_mode)
    }

    fn dependencies(&self) -> Result<NativeAppOpsManagementDependencies, String> {
        self.dependencies
            .lock()
            .map_err(|_| "AppOps management dependency slot is poisoned".to_owned())?
            .clone()
            .ok_or_else(|| "AppOps management owner projections are not attached".to_owned())
    }

    fn permission_for_role_op(&self, code: u32) -> Result<&'static str, String> {
        self.catalog.permission_for_code(code).ok_or_else(|| {
            format!("API-34 app-op permission classification has no permission for op {code}")
        })
    }

    fn update_revoked_compat_flag(
        &self,
        permission: &dyn AppOpsManagementPermissionSource,
        permission_name: &str,
        package_name: &str,
        user_id: u32,
        revoked: bool,
    ) -> Result<(), String> {
        // API 34 clears identity for each individual updatePermissionFlags call, after all facts
        // deciding that update were queried under the incoming identity.
        let _identity = BinderCallingIdentity::clear();
        permission.update_permission_flags(
            permission_name,
            package_name,
            user_id,
            FLAG_PERMISSION_REVOKED_COMPAT,
            if revoked {
                FLAG_PERMISSION_REVOKED_COMPAT
            } else {
                0
            },
        )
    }
}

impl AppOpsResetEnvironment for NativeAppOpsManagementEnvironment {
    fn packages_for_uid(&self, uid: u32) -> Result<Vec<String>, String> {
        self.dependencies()?.package.packages_for_uid(uid)
    }

    fn package_uid(&self, user_id: u32, package_name: &str) -> Result<Option<u32>, String> {
        self.dependencies()?
            .package
            .package_uid(user_id, package_name)
    }

    fn is_uid_op_granted_by_role(&self, uid: u32, code: u32) -> Result<bool, String> {
        if !self
            .catalog
            .is_uid_app_op_permission(code)
            .map_err(|error| error.to_string())?
        {
            return Ok(false);
        }
        let permission_name = self.permission_for_role_op(code)?;
        let dependencies = self.dependencies()?;
        // API 34 clears before both getPackagesForUid and getPermissionFlags.
        let _identity = BinderCallingIdentity::clear();
        let Some(package_name) = dependencies.package.packages_for_uid(uid)?.into_iter().next()
        else {
            return Ok(false);
        };
        Ok(dependencies.permission.permission_flags(
            permission_name,
            &package_name,
            uid / PER_USER_RANGE,
        )? & FLAG_PERMISSION_GRANTED_BY_ROLE
            != 0)
    }

    fn is_package_op_granted_by_role(
        &self,
        package_name: &str,
        uid: u32,
        code: u32,
    ) -> Result<bool, String> {
        if !self
            .catalog
            .is_package_app_op_permission(code)
            .map_err(|error| error.to_string())?
        {
            return Ok(false);
        }
        let permission_name = self.permission_for_role_op(code)?;
        // API 34 clears only around getPermissionFlags for the package-scoped case.
        let _identity = BinderCallingIdentity::clear();
        let dependencies = self.dependencies()?;
        Ok(dependencies.permission.permission_flags(
            permission_name,
            package_name,
            uid / PER_USER_RANGE,
        )? & FLAG_PERMISSION_GRANTED_BY_ROLE
            != 0)
    }

    fn should_defer_reset_to_device_policy(&self, code: u32) -> Result<bool, String> {
        self.dependencies()?.device_policy.supports_reset_op(code)
    }

    fn defer_reset_to_device_policy(
        &self,
        code: u32,
        requested_package_name: Option<&str>,
        requested_user_id: i32,
    ) -> Result<(), String> {
        self.dependencies()?
            .device_policy
            .reset_op(code, requested_package_name, requested_user_id)
    }

    fn notify_mode_changed_sync(&self, change: &AppOpsResetChange) -> Result<(), String> {
        // API 34 explicitly permits a null StorageManagerInternal before that LocalService is
        // published. Once attached, delivery is synchronous and owner failures are propagated.
        self.notify_storage(
            change.code,
            change.uid,
            Some(&change.package_name),
            change.reported_mode,
            change.previous_mode,
        )
    }
}

impl AppOpsManagementEnvironment for NativeAppOpsManagementEnvironment {
    fn ensure_ready(&self) -> Result<(), String> {
        self.ensure_dependencies_attached()
    }

    fn checking_upgrade_app_op_permission_packages(
        &self,
        permission_name: &str,
    ) -> Result<Vec<String>, String> {
        self.dependencies()?
            .permission
            .app_op_permission_packages(permission_name)
    }

    fn checking_upgrade_user_ids(&self) -> Result<Vec<u32>, String> {
        self.dependencies()?.user.user_ids()
    }

    fn checking_upgrade_permission_flags(
        &self,
        permission_name: &str,
        package_name: &str,
        user_id: u32,
    ) -> Result<u32, String> {
        self.dependencies()?
            .permission
            .permission_flags(permission_name, package_name, user_id)
    }

    fn handle_reset_all_modes_incoming_user(
        &self,
        requested_user_id: i32,
    ) -> Result<i32, AppOpsIncomingUserError> {
        self.dependencies()
            .map_err(AppOpsIncomingUserError::Unavailable)?
            .activity_manager
            .handle_reset_all_modes_incoming_user(requested_user_id)
    }

    fn package_uid_including_uninstalled(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<Option<u32>, String> {
        self.dependencies()?
            .package
            .package_uid_including_uninstalled(user_id, package_name)
    }

    fn update_permission_revoked_compat(
        &self,
        uid: u32,
        switch_code: u32,
        mode: i32,
    ) -> Result<(), String> {
        let dependencies = self.dependencies()?;
        let Some(package_name) = dependencies.package.packages_for_uid(uid)?.into_iter().next()
        else {
            return Ok(());
        };
        let user_id = uid / PER_USER_RANGE;
        for code in self
            .catalog
            .switched_codes(switch_code)
            .map_err(|error| error.to_string())?
        {
            let Some(permission_name) = self.catalog.permission_for_code(code) else {
                continue;
            };
            if !dependencies
                .permission
                .system_context_package_permission_granted(permission_name, &package_name)?
            {
                continue;
            }
            let Some(definition) = dependencies
                .permission
                .permission_definition(permission_name)?
            else {
                continue;
            };
            if !definition.runtime {
                continue;
            }

            // AOSP intentionally re-queries this inside the switched-op loop.
            let _supports_runtime_permissions =
                dependencies.package.uid_target_sdk_version(uid)? >= ANDROID_M_API_LEVEL;
            if let Some(background_permission) = definition.background_permission {
                if dependencies
                    .permission
                    .system_context_package_permission_granted(
                        &background_permission,
                        &package_name,
                    )?
                {
                    self.update_revoked_compat_flag(
                        dependencies.permission.as_ref(),
                        &background_permission,
                        &package_name,
                        user_id,
                        mode != MODE_ALLOWED,
                    )?;
                }
                self.update_revoked_compat_flag(
                    dependencies.permission.as_ref(),
                    permission_name,
                    &package_name,
                    user_id,
                    mode != MODE_ALLOWED && mode != MODE_FOREGROUND,
                )?;
            } else {
                self.update_revoked_compat_flag(
                    dependencies.permission.as_ref(),
                    permission_name,
                    &package_name,
                    user_id,
                    mode != MODE_ALLOWED,
                )?;
            }
        }
        Ok(())
    }

    fn notify_mode_changed(
        &self,
        code: u32,
        uid: u32,
        package_name: Option<&str>,
        mode: i32,
        previous_mode: i32,
    ) -> Result<(), String> {
        // `notifyOpChangedSync` reads a nullable StorageManagerInternal LocalService on every
        // invocation; this slot is the AppOps-local equivalent of that late binding.
        self.notify_storage(code, uid, package_name, mode, previous_mode)
    }
}

/// AppOps' active/started/noted watcher permission projection.
///
/// API 34 checks `MANAGE_APPOPS` at callback dispatch time. The actual AMS permission authority
/// remains the source of truth; an unavailable authority denies the restricted callback.
impl AppOpsOperationWatcherEnvironment for NativeAppOpsEnvironment {
    fn may_read_restricted_op(&self, calling_pid: i32, calling_uid: u32) -> bool {
        self.check_permission(MANAGE_APPOPS, calling_pid, calling_uid)
            .unwrap_or(false)
    }
}

/// AppOps mode-watchers query Package for each dispatch instead of retaining a UID/package map.
impl AppOpsModeWatcherEnvironment for NativeAppOpsEnvironment {
    fn packages_for_uid(&self, uid: u32) -> Result<Vec<String>, String> {
        appops_packages_for_uid(uid)
    }

    fn may_read_restricted_op(&self, calling_pid: i32, calling_uid: u32) -> bool {
        self.check_permission(MANAGE_APPOPS, calling_pid, calling_uid)
            .unwrap_or(false)
    }
}

/// Shared original AppOps getPackagesForUid behavior for mode callbacks and boot recovery.
pub(crate) fn appops_packages_for_uid(uid: u32) -> Result<Vec<String>, String> {
        // AppOpsCheckingServiceImpl.getPackagesForUid, not ApplicationPackageManager.
        // The original performs two AppGlobals lookups and catches only RemoteException.
        use native_framework::native_package_client::NativePackageClient;
        if NativePackageClient::process_package_manager().is_none() { return Ok(Vec::new()); }
        let service = NativePackageClient::process_package_manager().ok_or_else(||
            "AppGlobals PackageManager is null".to_owned())?;
        match NativePackageClient::package_names_for_uid_on_binder(service, uid as i32) {
            Ok(packages) => Ok(packages.unwrap_or_default()),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => Ok(Vec::new()),
            Err(error) => Err(error.to_string()),
        }
}

/// Concrete Package, User, Permission-attribution, Permission and AMS inputs retained by the one
/// Native AppOps production composition.
pub struct NativeAppOpsProductionEnvironment {
    system_services: native_framework::native_service_context_client::ServiceContext,
    users_context: native_framework::native_context_abi::ContextUsers,
    permission: Arc<dyn AppOpsPermissionEnvironment>,
    binder: Arc<NativeAppOpsEnvironment>,
    uid_state: Arc<ActivityManagerAppOpsUidEnvironment>,
    package_boot_inventory: NativeAppOpsPackageBootInventory,
    attribution_trust: Arc<dyn AppOpsAttributionTrustEnvironment>,
}

impl NativeAppOpsProductionEnvironment {
    /// Retains constructor Context/AMS references without acquiring a Package snapshot.
    /// Package lookup occurs through the original Context/LocalServices at the consumer call.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        activity_manager_permissions: Arc<ActivityManagerPermissionAuthority>,
        activity_manager_uid_state: Arc<UidStateAuthority>,
        permission: Arc<dyn AppOpsPermissionEnvironment>,
        attribution_context: native_framework::native_context_abi::ContextAttributionTrust,
        users_context: native_framework::native_context_abi::ContextUsers,
        system_services: native_framework::native_service_context_client::ServiceContext,
    ) -> Self {
        let package_boot_inventory = NativeAppOpsPackageBootInventory::new();
        let users: Arc<dyn AppOpsUserEnvironment> = Arc::new(users_context.clone());
        let binder = Arc::new(NativeAppOpsEnvironment::new(
            activity_manager_permissions,
            users,
            permission,
            Some(system_services.clone()),
        ));
        let uid_state = Arc::new(ActivityManagerAppOpsUidEnvironment::new(
            activity_manager_uid_state,
        ));
        let attribution_trust: Arc<dyn AppOpsAttributionTrustEnvironment> = Arc::new(
            PermissionAttributionTrustClient::new(attribution_context),
        );

        Self {
            system_services,
            users_context,
            permission: binder.permission.clone(),
            binder,
            uid_state,
            package_boot_inventory,
            attribution_trust,
        }
    }

    pub(crate) fn users_context(&self) -> native_framework::native_context_abi::ContextUsers {
        self.users_context.clone()
    }
    pub(crate) fn system_services(&self) -> native_framework::native_service_context_client::ServiceContext {
        self.system_services.clone()
    }

    /// Binder policy, package verification, and operation-watcher restriction permission source.
    pub fn binder_environment(&self) -> Arc<dyn AppOpsBinderEnvironment> {
        self.binder.clone()
    }

    /// Active/started/noted watcher permission source.
    pub fn operation_watcher_environment(&self) -> Arc<dyn AppOpsOperationWatcherEnvironment> {
        self.binder.clone()
    }

    /// Mode watcher Package fan-out and restricted-read permission source.
    pub fn mode_watcher_environment(&self) -> Arc<dyn AppOpsModeWatcherEnvironment> {
        self.binder.clone()
    }

    /// UID foreground facts sourced from AMS's one UID-state authority.
    pub fn uid_state_environment(&self) -> Arc<dyn AppOpsUidStateEnvironment> {
        self.uid_state.clone()
    }

    /// Exact Package/User boot inventory source for AppOps' one `initializeUidStates` pass.
    pub fn package_boot_inventory(&self) -> NativeAppOpsPackageBootInventory {
        self.package_boot_inventory.clone()
    }

    /// Permission's registered AttributionSource authority.
    pub fn attribution_trust(&self) -> Arc<dyn AppOpsAttributionTrustEnvironment> {
        self.attribution_trust.clone()
    }


    pub(crate) fn permission_environment(&self) -> Arc<dyn AppOpsPermissionEnvironment> {
        self.permission.clone()
    }
}

extern "C" {
    fn native_appops_is_change_enabled_by_package(
        change_id: i64,
        package_name: *const c_char,
        user_id: i32,
        enabled: *mut i32,
    ) -> i32;
    fn native_appops_is_change_enabled_by_uid(change_id: i64, uid: i32, enabled: *mut i32) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestUsers;

    impl AppOpsUserEnvironment for TestUsers {
        fn all_user_ids(&self) -> binder::Result<Vec<i32>> {
            Ok(vec![0, 10])
        }
    }

    struct TestPermission;

    #[derive(Default)]
    struct TestStorage {
        calls: Mutex<Vec<(u32, u32, Option<String>, i32, i32)>>,
    }

    impl AppOpsManagementStorageSource for TestStorage {
        fn on_app_ops_changed(
            &self,
            code: u32,
            uid: u32,
            package_name: Option<&str>,
            mode: i32,
            previous_mode: i32,
        ) -> Result<(), String> {
            self.calls.lock().unwrap().push((
                code,
                uid,
                package_name.map(str::to_owned),
                mode,
                previous_mode,
            ));
            Ok(())
        }
    }

    struct FailingStorage;

    impl AppOpsManagementStorageSource for FailingStorage {
        fn on_app_ops_changed(
            &self,
            _code: u32,
            _uid: u32,
            _package_name: Option<&str>,
            _mode: i32,
            _previous_mode: i32,
        ) -> Result<(), String> {
            Err("storage failed".to_owned())
        }
    }

    impl AppOpsPermissionEnvironment for TestPermission {
        fn indicator_exempted_packages(&self) -> Result<BTreeSet<String>, String> {
            Ok(BTreeSet::new())
        }

        fn permission_is_dangerous(&self, _permission_name: &str) -> Result<bool, String> {
            Ok(false)
        }

        fn permission_collects_notes(&self, _permission_name: &str) -> Result<bool, String> {
            Ok(false)
        }
    }

    #[test]
    fn reset_all_modes_incoming_user_error_mapping_keeps_typed_categories() {
        assert_eq!(
            map_activity_manager_incoming_user_error(ActivityManagerIncomingUserError::Security(
                "cross-user denied".to_owned(),
            )),
            AppOpsIncomingUserError::Security("cross-user denied".to_owned())
        );
        assert_eq!(
            map_activity_manager_incoming_user_error(
                ActivityManagerIncomingUserError::IllegalArgument("bad special user".to_owned()),
            ),
            AppOpsIncomingUserError::IllegalArgument("bad special user".to_owned())
        );
        assert_eq!(
            map_activity_manager_incoming_user_error(
                ActivityManagerIncomingUserError::Unavailable("User owner not attached".to_owned(),)
            ),
            AppOpsIncomingUserError::Unavailable("User owner not attached".to_owned())
        );
    }

    fn environment() -> NativeAppOpsEnvironment {
        NativeAppOpsEnvironment::new(
            Arc::new(ActivityManagerPermissionAuthority::new(42)),
            Arc::new(TestUsers),
            Arc::new(TestPermission),
            None,
        )
    }

    #[test]
    fn owner_connectors_supply_permission_user_and_compat_facts() {
        let environment = environment();
        // Package requires its actual published PMI and Context now. The old privately
        // injected snapshot fixture cannot stand in for that production call boundary.
        assert!(environment
            .has_permission(AppOpsBinderPermission::UpdateAppOpsStats, -1, 0)
            .unwrap());
        assert_eq!(environment.all_user_ids().unwrap(), vec![0, 10]);
        environment
            .enforce_valid_attribution_tag("android", 0, 0)
            .unwrap();
    }

    #[test]
    fn storage_notification_is_null_until_the_late_owner_binding() {
        let environment = NativeAppOpsManagementEnvironment::new(
            AppOpCatalog::api34(crate::native_appops_state::MODE_DEFAULT).unwrap(),
        );
        let change = AppOpsResetChange {
            code: 27,
            uid: 10_001,
            package_name: "pkg".to_owned(),
            previous_mode: crate::native_appops_state::MODE_IGNORED,
            reported_mode: MODE_ALLOWED,
        };
        AppOpsResetEnvironment::notify_mode_changed_sync(&environment, &change).unwrap();

        let storage = Arc::new(TestStorage::default());
        environment.attach_storage(storage.clone()).unwrap();
        AppOpsResetEnvironment::notify_mode_changed_sync(&environment, &change).unwrap();
        assert_eq!(
            *storage.calls.lock().unwrap(),
            vec![(
                27,
                10_001,
                Some("pkg".to_owned()),
                MODE_ALLOWED,
                crate::native_appops_state::MODE_IGNORED,
            )]
        );
        assert!(environment.attach_storage(storage).is_err());

        let failing = NativeAppOpsManagementEnvironment::new(
            AppOpCatalog::api34(crate::native_appops_state::MODE_DEFAULT).unwrap(),
        );
        failing.attach_storage(Arc::new(FailingStorage)).unwrap();
        assert_eq!(
            AppOpsResetEnvironment::notify_mode_changed_sync(&failing, &change).unwrap_err(),
            "storage failed"
        );
    }
}
