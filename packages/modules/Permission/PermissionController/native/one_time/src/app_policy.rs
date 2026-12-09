// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PermissionController-app implementation of API-34 runtime-permission policy operations.
//!
//! Package and Permission remain the live authorities.  This owner keeps no package, UID, grant,
//! flag, or version registry: every operation queries Package and re-reads
//! Permission immediately before producing its mutation plan.  The only retained objects are the
//! Package/Permission Binder capabilities and the already-created process main `Handler`.

#[cfg(native_services_image)]
use native_framework::native_async_task_executor;
use super::binder_service::PermissionControllerPolicyAuthority;
use binder::Strong;
use native_async_task_executor::AsyncTaskExecutor;
use native_handler_runtime::{Handler, MessageOptions, TypedEventDispatcher, TypedHandler};
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::INativePackagePermissionController::INativePackagePermissionController;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RoleComponentKind::RoleComponentKind;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RoleComponentQuery::RoleComponentQuery;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionControllerBackend::INativePermissionControllerBackend;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionManager::INativePermissionManager;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

const INVALID_UID: i32 = -1;
const FIRST_APPLICATION_UID: i32 = 10_000;
const MAX_RETRY_ATTEMPTS: u8 = 3;
const RETRY_DELAY_MILLIS: u64 = 500;

const ACTION_MAIN: &str = "android.intent.action.MAIN";
const CATEGORY_LAUNCHER: &str = "android.intent.category.LAUNCHER";
const PERMISSION_CONTROLLER_PACKAGE: &str = "com.android.permissioncontroller";

const FLAG_PERMISSION_GRANTED_BY_DEFAULT: i32 = 1 << 5;
const FLAG_PERMISSION_USER_SET: i32 = 1 << 0;
const FLAG_PERMISSION_USER_FIXED: i32 = 1 << 1;
const FLAG_PERMISSION_POLICY_FIXED: i32 = 1 << 2;
const FLAG_PERMISSION_SYSTEM_FIXED: i32 = 1 << 4;
const PERMISSION_INFO_FLAG_HARD_RESTRICTED: i32 = 1 << 2;
const PERMISSION_INFO_FLAG_SOFT_RESTRICTED: i32 = 1 << 3;
const RESTRICTED_PERMISSION_FLAGS: i32 =
    PERMISSION_INFO_FLAG_HARD_RESTRICTED | PERMISSION_INFO_FLAG_SOFT_RESTRICTED;
const FLAG_PERMISSION_WHITELIST_UPGRADE: i32 = 1 << 2;
const FLAG_PERMISSION_USER_SENSITIVE_WHEN_GRANTED: i32 = 1 << 8;
const FLAG_PERMISSION_USER_SENSITIVE_WHEN_DENIED: i32 = 1 << 9;
const FLAGS_ALWAYS_USER_SENSITIVE: i32 =
    FLAG_PERMISSION_USER_SENSITIVE_WHEN_GRANTED | FLAG_PERMISSION_USER_SENSITIVE_WHEN_DENIED;

const LATEST_RUNTIME_PERMISSIONS_VERSION: i32 = 10;
const GROUP_SMS: &str = "android.permission-group.SMS";
const GROUP_CALL_LOG: &str = "android.permission-group.CALL_LOG";
const GROUP_LOCATION: &str = "android.permission-group.LOCATION";
const GROUP_STORAGE: &str = "android.permission-group.STORAGE";
const GROUP_READ_MEDIA_AURAL: &str = "android.permission-group.READ_MEDIA_AURAL";
const GROUP_READ_MEDIA_VISUAL: &str = "android.permission-group.READ_MEDIA_VISUAL";
const ACCESS_BACKGROUND_LOCATION: &str = "android.permission.ACCESS_BACKGROUND_LOCATION";
const ACCESS_MEDIA_LOCATION: &str = "android.permission.ACCESS_MEDIA_LOCATION";

/// A precise unresolved original-owner boundary.  These facts are deliberately not inferred from
/// the installed-package batch or retained in this application.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuntimePermissionsUpgradeGate {
    /// `PermissionControllerStatsLog.RUNTIME_PERMISSIONS_UPGRADE_RESULT` after each real grant.
    RuntimePermissionUpgradeStats,
}

impl std::fmt::Display for RuntimePermissionsUpgradeGate {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RuntimePermissionUpgradeStats => formatter.write_str(
                "D06 RUNTIME_PERMISSIONS_UPGRADE_RESULT stats attachment is unavailable",
            ),
        }
    }
}

/// The concrete application owner retained by `PermissionControllerServiceImpl`.
pub struct NativePermissionControllerAppPolicy {
    user_id: u32,
    packages: Strong<dyn INativePackagePermissionController>,
    permissions: Strong<dyn INativePermissionControllerBackend>,
    permission_manager: Strong<dyn INativePermissionManager>,
    async_task: Arc<AsyncTaskExecutor>,
    retry_handler: TypedHandler<UserSensitiveRetry>,
    additional_runtime_permissions: Arc<super::permission_mapping::PermissionMapping>,
}

impl NativePermissionControllerAppPolicy {
    /// Composes the policy on ActivityThread's already-prepared application main Looper.
    pub fn new(
        user_id: u32,
        packages: Strong<dyn INativePackagePermissionController>,
        permissions: Strong<dyn INativePermissionControllerBackend>,
        permission_manager: Strong<dyn INativePermissionManager>,
        main_handler: &Handler,
        additional_runtime_permissions: Arc<super::permission_mapping::PermissionMapping>,
    ) -> Self {
        Self {
            user_id,
            packages,
            permissions,
            permission_manager,
            async_task: AsyncTaskExecutor::process_shared(),
            retry_handler: main_handler.typed(Arc::new(UserSensitiveRetryDispatcher)),
            additional_runtime_permissions,
        }
    }
}

impl PermissionControllerPolicyAuthority for NativePermissionControllerAppPolicy {
    fn grant_or_upgrade_default_runtime_permissions(
        &self,
        callback: Box<dyn FnOnce(Result<(), String>) + Send>,
    ) -> Result<(), String> {
        // RuntimePermissionsUpgradeController.upgradeIfNeeded reads the version on the
        // calling thread, before GlobalScope.launch. Read failure must not submit a task or
        // invoke its completion; the Service's synchronous exception boundary handles it.
        let user_id = i32::try_from(self.user_id)
            .map_err(|_| "PermissionController user ID exceeds signed Binder range".to_owned())?;
        let stored_version = self.packages.r#getRuntimePermissionsVersion(user_id)
            .map_err(|error| format!("Package runtime-permission version query failed: {error:?}"))?;
        let operation = RuntimeUpgradeOperation {
            user_id: self.user_id,
            stored_version,
            packages: self.packages.clone(),
            permissions: self.permissions.clone(),
            permission_manager: self.permission_manager.clone(),
            additional_runtime_permissions: Arc::clone(&self.additional_runtime_permissions),
        };
        self.async_task
            .execute_serial(move || callback(run_runtime_permissions_upgrade(operation)))
            .map_err(|error| format!("AsyncTask rejected runtime-permission upgrade: {error}"))
    }

    fn update_user_sensitive_permission_flags(
        &self,
        uid: i32,
        callback: Box<dyn FnOnce(Result<(), String>) + Send>,
    ) -> Result<(), String> {
        if uid < INVALID_UID {
            return Err(format!("invalid user-sensitive UID sentinel {uid}"));
        }
        if uid != INVALID_UID && (uid as u32 / 100_000) != self.user_id {
            return Err(format!(
                "UID {uid} does not belong to PermissionController component user {}",
                self.user_id
            ));
        }
        let completion = Arc::new(PolicyCompletion::new(callback));
        self.retry_handler
            .send(
                UserSensitiveRetry {
                    user_id: self.user_id,
                    requested_uid: uid,
                    attempt: 0,
                    packages: self.packages.clone(),
                    permissions: self.permissions.clone(),
                    permission_manager: self.permission_manager.clone(),
                    additional_runtime_permissions: Arc::clone(
                        &self.additional_runtime_permissions,
                    ),
                    handler: self.retry_handler.clone(),
                    completion,
                },
                MessageOptions::default(),
            )
            .map_err(|error| format!("main Looper rejected user-sensitive update: {error}"))
    }
}

struct RuntimeUpgradeOperation {
    user_id: u32,
    stored_version: i32,
    packages: Strong<dyn INativePackagePermissionController>,
    permissions: Strong<dyn INativePermissionControllerBackend>,
    permission_manager: Strong<dyn INativePermissionManager>,
    additional_runtime_permissions: Arc<super::permission_mapping::PermissionMapping>,
}

#[derive(Clone)]
struct RuntimeUpgradePackage {
    name: String,
    target_sdk: i32,
    system: bool,
    requested: Vec<String>,
    permissions: BTreeMap<String, RuntimeUpgradePermission>,
}

#[derive(Clone)]
struct RuntimeUpgradePermission {
    group: String,
    background: bool,
    granted_including_app_op: bool,
    flags: i32,
}

#[derive(Default)]
struct RuntimeUpgradePlan {
    exemptions: BTreeSet<(String, String)>,
    grants: BTreeSet<(String, String)>,
    new_version: i32,
}

fn commit_package_runtime_permissions_version(
    operation: &RuntimeUpgradeOperation,
    new_version: i32,
) -> Result<(), String> {
    let user_id = i32::try_from(operation.user_id)
        .map_err(|_| "PermissionController user ID exceeds signed Binder range".to_owned())?;
    operation
        .packages
        .r#setRuntimePermissionsVersion(new_version, user_id)
        .map_err(|error| {
            format!("Package runtime-permission version commit failed: {error:?}")
        })
}

fn run_runtime_permissions_upgrade(operation: RuntimeUpgradeOperation) -> Result<(), String> {
    let stored_version = operation.stored_version;
    let current_version = stored_version.min(LATEST_RUNTIME_PERMISSIONS_VERSION);
    // onUpgradeLocked queries this after dispatch, independently of the earlier version read.
    let device_upgrading = operation.packages.r#isDeviceUpgrading()
        .map_err(|error| format!("Package device-upgrade query failed: {error:?}"))?;
    // API 34: needBackgroundAppPermGroups and needAccessMediaAppPermGroups imply
    // version <= 9; needGrantedExternalStorage is version <= 9 on Android T+.
    // Version 10 still loads package/permission metadata and applies preinstalled exemptions,
    // but its original LightAppPermGroup provider list is empty.
    let needs_permission_groups = current_version <= 9;
    let packages = load_runtime_upgrade_packages(&operation, needs_permission_groups)?;
    let restricted_permissions = operation
        .permission_manager
        .r#queryPermissionDefinitions(None)
        .map_err(|error| format!("Permission definition query failed: {error:?}"))?
        .into_iter()
        .filter(|definition| {
            (definition.r#flags & RESTRICTED_PERMISSION_FLAGS) != 0
                && (is_api34_runtime_platform_permission(&definition.r#name)
                    || operation
                        .additional_runtime_permissions
                        .contains(&definition.r#name))
        })
        .map(|definition| definition.r#name)
        .collect::<BTreeSet<_>>();
    let plan = plan_runtime_permissions_upgrade(
        current_version,
        device_upgrading,
        &packages,
        &restricted_permissions,
    )?;
    if plan.new_version != LATEST_RUNTIME_PERMISSIONS_VERSION {
        return Err(format!(
            "runtime-permission upgrade ended at {}, expected {}",
            plan.new_version, LATEST_RUNTIME_PERMISSIONS_VERSION
        ));
    }

    // AOSP emits one D06 atom after every real grant. Reject before the first exemption/grant so
    // an absent stats authority cannot turn a partial mutation into apparent success.
    if !plan.grants.is_empty() {
        return Err(RuntimePermissionsUpgradeGate::RuntimePermissionUpgradeStats.to_string());
    }
    let user_id = i32::try_from(operation.user_id)
        .map_err(|_| "PermissionController user ID exceeds signed Binder range".to_owned())?;
    for (package_name, permission_name) in plan.exemptions {
        operation
            .permission_manager
            .r#setAllowlistedRestrictedPermission(
                &package_name,
                &permission_name,
                FLAG_PERMISSION_WHITELIST_UPGRADE,
                user_id,
                true,
            )
            .map_err(|error| {
                format!(
                    "restricted-permission upgrade exemption failed for {package_name}/{permission_name}: {error:?}"
                )
            })?;
    }
    if stored_version != plan.new_version {
        commit_package_runtime_permissions_version(
            &operation,
            plan.new_version,
        )?;
    }
    Ok(())
}

fn load_runtime_upgrade_packages(
    operation: &RuntimeUpgradeOperation,
    needs_permission_groups: bool,
) -> Result<Vec<RuntimeUpgradePackage>, String> {
    let user_id = i32::try_from(operation.user_id)
        .map_err(|_| "PermissionController user ID exceeds signed Binder range".to_owned())?;
    let snapshot = operation
        .packages
        .r#getRuntimePermissionBackupInstalledPackages(user_id)
        .map_err(|error| format!("Package runtime-upgrade snapshot failed: {error:?}"))?;
    if snapshot.r#userId != user_id {
        return Err("Package returned runtime-upgrade data for another user".to_owned());
    }
    let mut result = Vec::new();
    let mut names = BTreeSet::new();
    for package in snapshot.r#packages {
        if package.r#packageName.is_empty()
            || package.r#uid < 0
            || package.r#uid / 100_000 != user_id
            || !names.insert(package.r#packageName.clone())
        {
            return Err("Package returned malformed runtime-upgrade package facts".to_owned());
        }
        let all_requested = package.r#requestedPermissions;
        let requested = all_requested
            .iter()
            .filter(|permission| {
                is_api34_runtime_platform_permission(permission)
                    || operation
                        .additional_runtime_permissions
                        .contains(permission)
            })
            .cloned()
            .collect::<Vec<_>>();
        let mut permissions = BTreeMap::new();
        if needs_permission_groups {
            let permission_states = operation
                .permissions
                .r#getRuntimePermissionBackupPermissionSnapshot(
                    user_id,
                    package.r#uid,
                    &package.r#packageName,
                    &requested,
                )
                .map_err(|error| {
                    format!(
                        "Permission runtime-upgrade snapshot failed for {}: {error:?}",
                        package.r#packageName
                    )
                })?;
            for state in permission_states {
                if permissions.contains_key(&state.r#permissionName) {
                    return Err(format!(
                        "Permission returned duplicate runtime-upgrade state for {}/{}",
                        package.r#packageName, state.r#permissionName
                    ));
                }
                permissions.insert(
                    state.r#permissionName,
                    RuntimeUpgradePermission {
                        group: state.r#groupName,
                        background: state.background,
                        // PermStateLiveData derives this from the grant and REVOKED_COMPAT;
                        // LightPermission does not query AppOpsManager for the upgrade model.
                        granted_including_app_op: state.granted
                            && (state.r#flags as u32 & super::FLAG_PERMISSION_REVOKED_COMPAT) == 0,
                        flags: state.r#flags,
                    },
                );
            }
        }
        result.push(RuntimeUpgradePackage {
            name: package.r#packageName,
            target_sdk: package.r#targetSdkVersion,
            system: package.system,
            requested,
            permissions,
        });
    }
    // The original upgrade data provider loads once, without an extra Package-generation
    // transaction or a final requery. Actual later mutations keep their own owner checks.
    Ok(result)
}

fn plan_runtime_permissions_upgrade(
    initial_version: i32,
    device_upgrading: bool,
    packages: &[RuntimeUpgradePackage],
    restricted_permissions: &BTreeSet<String>,
) -> Result<RuntimeUpgradePlan, String> {
    let mut plan = RuntimeUpgradePlan::default();
    let sdk_upgraded_from_p = initial_version <= -1;
    let is_new_user = initial_version == 0;
    let mut version = if sdk_upgraded_from_p {
        0
    } else {
        initial_version
    };

    // Updated system apps are included by Package's authoritative `system` projection; this is
    // the API-34 preinstalled exemption pass performed before version-specific migrations.
    for package in packages.iter().filter(|package| package.system) {
        add_requested_exemptions(&mut plan, package, restricted_permissions.iter());
    }
    if version == 0 {
        // PermissionMapping supplies these groups independently of installed apps and grants.
        // A package's LightAppPermGroup providers may legitimately be empty here.
        let sms_call_log = restricted_permissions.iter().filter(|permission| {
            matches!(super::platform_group(permission), Some(GROUP_SMS | GROUP_CALL_LOG))
        });
        for package in packages {
            add_requested_exemptions(&mut plan, package, sms_call_log.clone());
        }
        version = 1;
    }
    if version == 1 {
        version = 2;
    }
    if version == 2 {
        version = 3;
    }
    if version == 3 {
        for package in packages {
            if package
                .requested
                .iter()
                .any(|permission| permission == ACCESS_BACKGROUND_LOCATION)
            {
                plan.exemptions
                    .insert((package.name.clone(), ACCESS_BACKGROUND_LOCATION.to_owned()));
            }
        }
        version = 4;
    }
    if version == 4 {
        version = 5;
    }
    if version == 5 {
        let storage_restricted = restricted_permissions.iter().filter(|permission| {
            super::platform_group(permission) == Some(GROUP_STORAGE)
        });
        for package in packages {
            add_requested_exemptions(&mut plan, package, storage_restricted.clone());
        }
        version = 6;
    }
    if version == 6 {
        if sdk_upgraded_from_p {
            for package in packages {
                let foreground_granted = package.permissions.values().any(|state| {
                    state.group == GROUP_LOCATION
                        && !state.background
                        && state.granted_including_app_op
                });
                if let Some(background) = package.permissions.get(ACCESS_BACKGROUND_LOCATION) {
                    if foreground_granted
                        && background.flags
                            & (FLAG_PERMISSION_USER_SET
                                | FLAG_PERMISSION_USER_FIXED
                                | FLAG_PERMISSION_SYSTEM_FIXED
                                | FLAG_PERMISSION_POLICY_FIXED)
                            == 0
                    {
                        plan.grants
                            .insert((package.name.clone(), ACCESS_BACKGROUND_LOCATION.to_owned()));
                    }
                }
            }
        }
        version = 7;
    }
    if version == 7 {
        if !is_new_user {
            for package in packages {
                if let Some(permission) = package.permissions.get(ACCESS_MEDIA_LOCATION) {
                    if permission.flags
                        & (FLAG_PERMISSION_USER_SET
                            | FLAG_PERMISSION_SYSTEM_FIXED
                            | FLAG_PERMISSION_POLICY_FIXED)
                        == 0
                        && !permission.granted_including_app_op
                    {
                        plan.grants
                            .insert((package.name.clone(), ACCESS_MEDIA_LOCATION.to_owned()));
                    }
                }
            }
        }
        version = 8;
    }
    if version == 8 {
        version = 9;
    }
    if version == 9 {
        if !is_new_user && device_upgrading {
            for package in packages.iter().filter(|package| package.target_sdk >= 33) {
                let storage_granted_and_user_set = package.permissions.values().any(|state| {
                    state.group == GROUP_STORAGE
                        && state.granted_including_app_op
                        && state.flags & FLAG_PERMISSION_USER_SET != 0
                });
                if !storage_granted_and_user_set {
                    continue;
                }
                add_media_group_grants(&mut plan, package, GROUP_READ_MEDIA_AURAL, false);
                add_media_group_grants(&mut plan, package, GROUP_READ_MEDIA_VISUAL, true);
            }
        }
        version = 10;
    }
    plan.new_version = version;
    Ok(plan)
}

fn add_requested_exemptions<'a>(
    plan: &mut RuntimeUpgradePlan,
    package: &RuntimeUpgradePackage,
    permissions: impl Iterator<Item = &'a String>,
) {
    for permission in permissions {
        if package.requested.contains(permission) {
            plan.exemptions
                .insert((package.name.clone(), permission.clone()));
        }
    }
}

fn add_media_group_grants(
    plan: &mut RuntimeUpgradePlan,
    package: &RuntimeUpgradePackage,
    group: &str,
    exclude_access_media_location_from_fixed_check: bool,
) {
    let group_permissions = package
        .permissions
        .iter()
        .filter(|(_, state)| state.group == group)
        .collect::<Vec<_>>();
    if group_permissions.is_empty()
        || group_permissions.iter().any(|(name, state)| {
            (!exclude_access_media_location_from_fixed_check
                || name.as_str() != ACCESS_MEDIA_LOCATION)
                && state.flags & (FLAG_PERMISSION_USER_SET | FLAG_PERMISSION_USER_FIXED) != 0
        })
    {
        return;
    }
    for (permission_name, state) in group_permissions {
        if !state.background {
            plan.grants
                .insert((package.name.clone(), permission_name.clone()));
        }
    }
}

struct PolicyCompletion {
    callback: Mutex<Option<Box<dyn FnOnce(Result<(), String>) + Send>>>,
}

impl PolicyCompletion {
    fn new(callback: Box<dyn FnOnce(Result<(), String>) + Send>) -> Self {
        Self {
            callback: Mutex::new(Some(callback)),
        }
    }

    fn complete(&self, result: Result<(), String>) {
        if let Some(callback) = lock_unpoisoned(&self.callback).take() {
            callback(result);
        }
    }
}

struct UserSensitiveRetry {
    user_id: u32,
    requested_uid: i32,
    attempt: u8,
    packages: Strong<dyn INativePackagePermissionController>,
    permissions: Strong<dyn INativePermissionControllerBackend>,
    permission_manager: Strong<dyn INativePermissionManager>,
    additional_runtime_permissions: Arc<super::permission_mapping::PermissionMapping>,
    handler: TypedHandler<UserSensitiveRetry>,
    completion: Arc<PolicyCompletion>,
}

struct UserSensitiveRetryDispatcher;

impl TypedEventDispatcher<UserSensitiveRetry> for UserSensitiveRetryDispatcher {
    fn dispatch(&self, mut operation: UserSensitiveRetry) {
        match prepare_user_sensitive_plan(&operation) {
            Ok(plan) => operation.completion.complete(apply_user_sensitive_plan(
                operation.user_id,
                &operation.permission_manager,
                plan,
            )),
            Err(error) if operation.attempt < MAX_RETRY_ATTEMPTS => {
                operation.attempt += 1;
                let completion = Arc::clone(&operation.completion);
                let handler = operation.handler.clone();
                if let Err(handler_error) =
                    handler.send_delayed(operation, RETRY_DELAY_MILLIS, MessageOptions::default())
                {
                    completion.complete(Err(format!(
                        "main Looper rejected user-sensitive retry: {handler_error}; prior error: {error}"
                    )));
                }
            }
            Err(error) => operation.completion.complete(Err(format!(
                "user-sensitive facts remained unavailable after {} retries: {error}",
                MAX_RETRY_ATTEMPTS
            ))),
        }
    }
}

#[derive(Clone)]
struct SensitivePackage {
    name: String,
    uid: i32,
    system: bool,
    all_requested_permissions: Vec<String>,
    requested_permissions: Vec<String>,
}

#[derive(Clone, Debug)]
struct SensitiveMutation {
    package_name: String,
    permission_name: String,
    old_flags: i32,
    new_flags: i32,
}

fn prepare_user_sensitive_plan(
    operation: &UserSensitiveRetry,
) -> Result<Vec<SensitiveMutation>, String> {
    let user_id = i32::try_from(operation.user_id)
        .map_err(|_| "PermissionController user ID exceeds signed Binder range".to_owned())?;
    let snapshot = operation
        .packages
        .r#getRuntimePermissionBackupInstalledPackages(user_id)
        .map_err(|error| format!("Package installed-package snapshot failed: {error:?}"))?;
    if snapshot.r#userId != user_id || snapshot.r#packageGeneration < 0 {
        return Err("Package returned a malformed user-sensitive generation".to_owned());
    }
    let package_generation = snapshot.r#packageGeneration;

    let mut package_names = BTreeSet::new();
    let mut packages = Vec::new();
    for package in snapshot.r#packages {
        if package.r#packageName.is_empty()
            || package.r#uid < 0
            || package.r#uid / 100_000 != user_id
            || !package_names.insert(package.r#packageName.clone())
        {
            return Err("Package returned malformed/duplicate user-sensitive package facts".into());
        }
        if operation.requested_uid != INVALID_UID && package.r#uid != operation.requested_uid {
            continue;
        }
        let all_requested_permissions = package.r#requestedPermissions;
        let requested_permissions = all_requested_permissions
            .iter()
            .cloned()
            .filter(|permission| {
                is_api34_runtime_platform_permission(permission)
                    || operation
                        .additional_runtime_permissions
                        .contains(permission)
            })
            .collect::<Vec<_>>();
        packages.push(SensitivePackage {
            name: package.r#packageName,
            uid: package.r#uid,
            system: package.system,
            all_requested_permissions,
            requested_permissions,
        });
    }

    if operation.requested_uid != INVALID_UID && packages.is_empty() {
        // API-34's single-UID LiveData reports null and completes without mutating when Package
        // has no packages for the UID.
        return Ok(Vec::new());
    }

    let launcher_packages = launcher_packages(operation, user_id)?;
    let mut desired_by_uid_permission: BTreeMap<(i32, String), i32> = BTreeMap::new();
    let mut old_by_package_permission: BTreeMap<(String, String), i32> = BTreeMap::new();

    for package in &packages {
        if package.requested_permissions.is_empty() {
            continue;
        }
        let states = operation
            .permissions
            .r#getRuntimePermissionBackupPermissionSnapshot(
                user_id,
                package.uid,
                &package.name,
                &package.requested_permissions,
            )
            .map_err(|error| {
                format!(
                    "Permission user-sensitive snapshot failed for {}: {error:?}",
                    package.name
                )
            })?;
        let mut returned = BTreeSet::new();
        for state in states {
            if !returned.insert(state.r#permissionName.clone())
                || !package
                    .requested_permissions
                    .contains(&state.r#permissionName)
            {
                return Err(format!(
                    "Permission returned malformed user-sensitive state for {}",
                    package.name
                ));
            }
            let old_flags = state.r#flags & FLAGS_ALWAYS_USER_SENSITIVE;
            old_by_package_permission.insert(
                (package.name.clone(), state.r#permissionName.clone()),
                old_flags,
            );
            let package_flags = if package.system && !launcher_packages.contains(&package.name) {
                if state.r#flags & FLAG_PERMISSION_GRANTED_BY_DEFAULT != 0 {
                    0
                } else {
                    FLAG_PERMISSION_USER_SENSITIVE_WHEN_GRANTED
                }
            } else {
                FLAGS_ALWAYS_USER_SENSITIVE
            };
            let key = (package.uid, state.r#permissionName);
            desired_by_uid_permission
                .entry(key)
                .and_modify(|flags| {
                    if package.uid < FIRST_APPLICATION_UID {
                        *flags &= package_flags;
                    } else {
                        *flags |= package_flags;
                    }
                })
                .or_insert(package_flags);
        }
    }

    let mut plan = Vec::new();
    for package in &packages {
        for permission_name in &package.requested_permissions {
            let Some(old_flags) = old_by_package_permission
                .get(&(package.name.clone(), permission_name.clone()))
                .copied()
            else {
                continue;
            };
            let new_flags = desired_by_uid_permission
                .get(&(package.uid, permission_name.clone()))
                .copied()
                .ok_or_else(|| "lost shared-UID user-sensitive state".to_owned())?;
            if old_flags != new_flags {
                plan.push(SensitiveMutation {
                    package_name: package.name.clone(),
                    permission_name: permission_name.clone(),
                    old_flags,
                    new_flags,
                });
            }
        }
    }
    // The installed-package batch is the sole Package generation consumed by this attempt.  A
    // package add/remove/replace or shared-UID membership change while Permission facts were read
    // invalidates the whole plan and enters the same main-Looper retry path; it is never patched
    // together from a later Package generation.
    for package in &packages {
        let requery = operation
            .packages
            .r#getRuntimePermissionBackupPackage(user_id, &package.name)
            .map_err(|error| {
                format!(
                    "Package final user-sensitive revalidation failed for {}: {error:?}",
                    package.name
                )
            })?;
        let current = requery.r#packageInfo.ok_or_else(|| {
            format!(
                "Package {} disappeared during user-sensitive planning",
                package.name
            )
        })?;
        if requery.r#userId != user_id
            || requery.r#packageGeneration != package_generation
            || current.r#packageName != package.name
            || current.r#uid != package.uid
            || current.system != package.system
            || current.r#requestedPermissions != package.all_requested_permissions
        {
            return Err(format!(
                "Package generation changed during user-sensitive planning for {}",
                package.name
            ));
        }
    }
    Ok(plan)
}

fn launcher_packages(
    operation: &UserSensitiveRetry,
    user_id: i32,
) -> Result<BTreeSet<String>, String> {
    let query = RoleComponentQuery {
        r#kind: RoleComponentKind::ACTIVITY,
        action: ACTION_MAIN.to_owned(),
        categories: vec![CATEGORY_LAUNCHER.to_owned()],
        r#dataScheme: None,
        r#dataType: None,
        r#packageName: None,
        flags: 0,
        r#userId: user_id,
    };
    operation
        .packages
        .r#queryRoleComponents(&query)
        .map_err(|error| format!("Package launcher-component query failed: {error:?}"))
        .map(|components| {
            components
                .into_iter()
                .map(|component| component.r#packageName)
                .collect()
        })
}

fn apply_user_sensitive_plan(
    user_id: u32,
    permission_manager: &Strong<dyn INativePermissionManager>,
    plan: Vec<SensitiveMutation>,
) -> Result<(), String> {
    let user_id = i32::try_from(user_id)
        .map_err(|_| "PermissionController user ID exceeds signed Binder range".to_owned())?;
    for mutation in plan {
        if let Err(error) = permission_manager.r#updatePermissionFlags(
            &mutation.package_name,
            &mutation.permission_name,
            user_id,
            FLAGS_ALWAYS_USER_SENSITIVE,
            mutation.new_flags,
            true,
        ) {
            // API 34 ignores only the exact "Unknown permission" race. Re-query Permission's
            // authority rather than parsing a Binder exception string; every other mutation or
            // re-query failure remains terminal and is never retried as a facts-load failure.
            if matches!(
                permission_manager.r#getPermissionDefinition(
                    &mutation.permission_name,
                    PERMISSION_CONTROLLER_PACKAGE,
                ),
                Ok(None)
            ) {
                continue;
            }
            return Err(format!(
                "Permission user-sensitive mutation failed for {}/{} (old={:#x}, new={:#x}): {error:?}",
                mutation.package_name,
                mutation.permission_name,
                mutation.old_flags,
                mutation.new_flags
            ));
        }
    }
    Ok(())
}

fn is_api34_runtime_platform_permission(permission: &str) -> bool {
    super::platform_group(permission).is_some()
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
