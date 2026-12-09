// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Synchronous owner-specific Binder adapters for Native RoleController.
//!
//! Calls stay on the current RoleController execution thread and create no Handler, Looper,
//! executor, or thread. Private owner calls temporarily use the PermissionController process
//! identity; the incoming caller UID/PID used by RoleControllerService authorization is captured
//! separately before these adapters run.

use super::{
    AppOpsOwnerClient, PackageOwnerClient, PermissionOwnerClient, RoleAppOpSnapshot,
    RoleComponentQuery, RoleComponentSnapshot, RolePackageSnapshot, RolePermissionRelation,
    RolePermissionSnapshot, RoleSplitPermission,
};
use crate::authority::RoleManagerOwner;
use crate::service::{ManageRoleHoldersPermissionChecker, MANAGE_ROLE_HOLDERS_PERMISSION};
use binder::Strong;
use native_activity_manager_compat_aidl::aidl::android::app::IActivityManager::IActivityManager;
use native_appops_permission_controller_aidl::aidl::com::android::server::appop::nativeappops::INativeAppOpsPermissionController::INativeAppOpsPermissionController;
use native_binder_process::BinderCallingIdentity;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::INativePackagePermissionController::INativePackagePermissionController;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RoleComponentKind::RoleComponentKind as AidlRoleComponentKind;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::RoleComponentQuery::RoleComponentQuery as AidlRoleComponentQuery;
use native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionControllerBackend::INativePermissionControllerBackend;
use native_role_controller_model::{IntentFilterData, RequiredComponentKind};
use native_role_service_aidl::aidl::com::android::role::nativerole::INativeRole::INativeRole;
use std::collections::BTreeMap;

const PERMISSION_GRANTED: i32 = 0;
const ROLE_HOLDER_OPERATION_ADD: i32 = 0;
const ROLE_HOLDER_OPERATION_REMOVE: i32 = 1;

/// Permission-owner adapter for `RoleControllerService.enforceCallingPermission`.
///
/// The Binder facade captures the original PID and UID before this adapter calls the one AOSP
/// ActivityManager endpoint. AMS preserves its same-process shortcut and per-PID denied-permission
/// projection, then delegates the final isolated/full-UID decision to Permission.
pub struct NativeManageRoleHoldersPermissionChecker {
    service: Strong<dyn IActivityManager>,
}

impl NativeManageRoleHoldersPermissionChecker {
    pub fn new(service: Strong<dyn IActivityManager>) -> Self {
        Self { service }
    }
}

impl ManageRoleHoldersPermissionChecker for NativeManageRoleHoldersPermissionChecker {
    fn has_manage_role_holders(&self, calling_uid: u32, calling_pid: i32) -> Result<bool, String> {
        let calling_uid = binder_id(calling_uid, "calling Android UID")?;
        self.service
            .r#checkPermission(
                Some(MANAGE_ROLE_HOLDERS_PERMISSION),
                calling_pid,
                calling_uid,
            )
            .map(|result| result == PERMISSION_GRANTED)
            .map_err(|error| binder_error("RoleController caller authorization", error))
    }
}

/// Narrow Role-owner Binder client used by PermissionController's controller implementation.
///
/// Controller-only calls intentionally use the PermissionController process' Binder calling UID
/// so Role enforces `MANAGE_ROLES_FROM_CONTROLLER` itself. The one ordinary holder query retains
/// only this app process' validated Context user; no generic Framework RoleManager controller
/// recursion is constructed.
pub struct NativeRoleManagerOwnerClient {
    service: Strong<dyn INativeRole>,
    user_id: i32,
}

impl NativeRoleManagerOwnerClient {
    pub fn new(service: Strong<dyn INativeRole>, user_id: u32) -> Result<Self, String> {
        Ok(Self {
            service,
            user_id: binder_id(user_id, "Android user ID")?,
        })
    }
}

impl RoleManagerOwner for NativeRoleManagerOwnerClient {
    fn is_role_available(&self, role_name: &str) -> Result<bool, String> {
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#isRoleAvailable(role_name)
            .map_err(|error| binder_error("Role availability", error))
    }

    fn set_role_names_from_controller(&self, role_names: &[String]) -> Result<(), String> {
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#setRoleNamesFromController(role_names)
            .map_err(|error| binder_error("Role name update", error))
    }

    fn role_holders(&self, role_name: &str) -> Result<Vec<String>, String> {
        // Java RoleManager.getRoleHolders uses the Context user of this app process.
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#getRoleHolders(role_name, self.user_id)
            .map_err(|error| binder_error("Role holder query", error))
    }

    fn add_role_holder_from_controller(
        &self,
        role_name: &str,
        package_name: &str,
    ) -> Result<bool, String> {
        self.mutate_role_holder(ROLE_HOLDER_OPERATION_ADD, role_name, package_name)
    }

    fn remove_role_holder_from_controller(
        &self,
        role_name: &str,
        package_name: &str,
    ) -> Result<bool, String> {
        self.mutate_role_holder(ROLE_HOLDER_OPERATION_REMOVE, role_name, package_name)
    }

    fn held_roles_from_controller(&self, package_name: &str) -> Result<Vec<String>, String> {
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#getHeldRolesFromController(package_name)
            .map_err(|error| binder_error("controller held Role query", error))
    }

    fn is_bypassing_role_qualification(&self) -> Result<bool, String> {
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#isBypassingRoleQualification()
            .map_err(|error| binder_error("Role qualification bypass query", error))
    }
}

impl NativeRoleManagerOwnerClient {
    fn mutate_role_holder(
        &self,
        operation: i32,
        role_name: &str,
        package_name: &str,
    ) -> Result<bool, String> {
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#mutateRoleHolderFromController(operation, role_name, package_name)
            .map_err(|error| binder_error("controller Role holder mutation", error))
    }
}

/// Package-owner Binder client for RoleController qualification and privilege operations.
pub struct NativeRolePackageClient {
    service: Strong<dyn INativePackagePermissionController>,
}

impl NativeRolePackageClient {
    pub const DEFAULT_ACTIVITY_QUERY_FLAGS: u32 = super::MATCH_DIRECT_BOOT_AWARE
        | super::MATCH_DIRECT_BOOT_UNAWARE | super::MATCH_DEFAULT_ONLY;

    pub fn new(service: Strong<dyn INativePackagePermissionController>) -> Self {
        Self { service }
    }

    /// Reads PackageManager's actual upgrade state for AssistantRoleBehavior.onRoleAdded.
    pub fn is_device_upgrading(&self) -> Result<bool, String> {
        self.service.r#isDeviceUpgrading()
            .map_err(|error| binder_error("Package isDeviceUpgrading", error))
    }

    /// Queries the original implicit intent before adding DEFAULT to its preferred filter.
    pub fn query_default_activities(
        &self,
        user: u32,
        intent_filter: &IntentFilterData,
    ) -> Result<Vec<RoleComponentSnapshot>, String> {
        self.query_role_components(&RoleComponentQuery {
            kind: RequiredComponentKind::Activity,
            action: intent_filter.action.clone(),
            categories: intent_filter.categories.clone(),
            data_scheme: intent_filter.data_scheme.clone(),
            data_type: intent_filter.data_type.clone(),
            package_name: None,
            flags: Self::DEFAULT_ACTIVITY_QUERY_FLAGS,
            user_id: user,
        })
    }

    pub fn replace_preferred_activity(
        &self,
        user: u32,
        filter: &IntentFilterData,
        candidates: &[RoleComponentSnapshot],
        component: &RoleComponentSnapshot,
    ) -> Result<(), String> {
        const CATEGORY_DEFAULT: &str = "android.intent.category.DEFAULT";
        const MATCH_CATEGORY_EMPTY: i32 = 0x010_0000;
        const MATCH_CATEGORY_SCHEME: i32 = 0x020_0000;
        if filter.data_type.is_some() {
            return Err("replacePreferredActivity expects a filter without MIME types".to_owned());
        }
        let mut categories = filter.categories.clone();
        if !categories.iter().any(|category| category == CATEGORY_DEFAULT) {
            categories.push(CATEGORY_DEFAULT.to_owned());
        }
        let match_category = if filter.data_scheme.is_some() {
            MATCH_CATEGORY_SCHEME
        } else {
            MATCH_CATEGORY_EMPTY
        };
        let flatten = |entry: &RoleComponentSnapshot| {
            format!("{}/{}", entry.package_name, entry.class_name)
        };
        let candidates: Vec<_> = candidates.iter().map(flatten).collect();
        let _identity = BinderCallingIdentity::clear();
        self.service.r#replaceRolePreferredActivity(
            binder_id(user, "Android user ID")?, &filter.action, &categories,
            filter.data_scheme.as_deref(), match_category, &candidates, &flatten(component),
        ).map_err(|error| binder_error("Package replacePreferredActivity", error))
    }
}

impl PackageOwnerClient for NativeRolePackageClient {
    fn role_package_snapshot(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<Option<RolePackageSnapshot>, String> {
        let user_id = binder_id(user_id, "Android user ID")?;
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#getRolePackageSnapshot(user_id, package_name)
            .map_err(|error| binder_error("Package Role snapshot", error))?
            .map(|snapshot| {
                let uid = u32::try_from(snapshot.r#uid).map_err(|_| {
                    format!(
                        "Package Role snapshot returned negative Android UID {}",
                        snapshot.r#uid
                    )
                })?;
                Ok(RolePackageSnapshot {
                    package_name: snapshot.r#packageName,
                    uid,
                    target_sdk_version: snapshot.r#targetSdkVersion,
                    requested_permissions: snapshot.r#requestedPermissions,
                    factory_requested_permissions: snapshot
                        .r#hasFactoryPackage
                        .then_some(snapshot.r#factoryRequestedPermissions),
                    system: snapshot.r#system,
                    updated_system_app: snapshot.r#updatedSystemApp,
                    enabled: snapshot.r#enabled,
                    instant_app: snapshot.r#instantApp,
                    declares_non_dynamic_shared_library: snapshot.r#declaresNonDynamicSharedLibrary,
                })
            })
            .transpose()
    }

    fn query_role_components(
        &self,
        query: &RoleComponentQuery,
    ) -> Result<Vec<RoleComponentSnapshot>, String> {
        let kind = match query.kind {
            RequiredComponentKind::Activity => AidlRoleComponentKind::ACTIVITY,
            RequiredComponentKind::BroadcastReceiver => AidlRoleComponentKind::BROADCAST_RECEIVER,
            RequiredComponentKind::Service => AidlRoleComponentKind::SERVICE,
            RequiredComponentKind::ContentProvider => AidlRoleComponentKind::CONTENT_PROVIDER,
        };
        let query = AidlRoleComponentQuery {
            kind,
            r#action: query.action.clone(),
            r#categories: query.categories.clone(),
            r#dataScheme: query.data_scheme.clone(),
            r#dataType: query.data_type.clone(),
            r#packageName: query.package_name.clone(),
            r#flags: i32::from_ne_bytes(query.flags.to_ne_bytes()),
            r#userId: binder_id(query.user_id, "Android user ID")?,
        };
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#queryRoleComponents(&query)
            .map_err(|error| binder_error("Package Role component query", error))?
            .into_iter()
            .map(|component| {
                let uid = u32::try_from(component.r#uid).map_err(|_| {
                    format!(
                        "Package Role component returned negative Android UID {}",
                        component.r#uid
                    )
                })?;
                let mut boolean_meta_data = BTreeMap::new();
                for item in component.r#booleanMetaData {
                    let value = item.r#hasBooleanValue.then_some(item.r#value);
                    if boolean_meta_data
                        .insert(item.r#name.clone(), value)
                        .is_some()
                    {
                        return Err(format!(
                            "Package Role component returned duplicate metadata {:?}",
                            item.r#name
                        ));
                    }
                }
                Ok(RoleComponentSnapshot {
                    package_name: component.r#packageName,
                    class_name: component.r#className,
                    uid,
                    target_sdk_version: component.r#targetSdkVersion,
                    component_flags: u32::from_ne_bytes(component.r#componentFlags.to_ne_bytes()),
                    permission: component.r#permission,
                    boolean_meta_data,
                    exported: component.r#exported,
                    direct_boot_aware: component.r#directBootAware,
                    priority: component.r#priority,
                    handles_all_web_data: component.r#handlesAllWebData,
                })
            })
            .collect()
    }
}

/// Permission-owner Binder client for RoleController privilege operations.
pub struct NativeRolePermissionClient {
    service: Strong<dyn INativePermissionControllerBackend>,
}

impl NativeRolePermissionClient {
    pub fn new(service: Strong<dyn INativePermissionControllerBackend>) -> Self {
        Self { service }
    }
}

impl PermissionOwnerClient for NativeRolePermissionClient {
    fn role_permission_snapshot(
        &self,
        user_id: u32,
        package_name: &str,
        permission_names: &[String],
    ) -> Result<Vec<RolePermissionSnapshot>, String> {
        let user_id = binder_id(user_id, "Android user ID")?;
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#getRolePermissionSnapshot(user_id, package_name, permission_names)
            .map_err(|error| binder_error("Permission Role snapshot", error))
            .map(|snapshots| {
                snapshots
                    .into_iter()
                    .map(|snapshot| RolePermissionSnapshot {
                        name: snapshot.r#name,
                        background_permission: snapshot.r#backgroundPermission,
                        protection_level: snapshot.r#protectionLevel as u32,
                        definition_flags: snapshot.r#definitionFlags as u32,
                        granted: snapshot.r#granted,
                        flags: snapshot.r#flags as u32,
                    })
                    .collect()
            })
    }

    fn role_permission_relations(&self) -> Result<Vec<RolePermissionRelation>, String> {
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#getRolePermissionRelations()
            .map_err(|error| binder_error("Permission relation snapshot", error))
            .map(|relations| {
                relations
                    .into_iter()
                    .map(|relation| RolePermissionRelation {
                        foreground_permission: relation.r#foregroundPermission,
                        background_permission: relation.r#backgroundPermission,
                    })
                    .collect()
            })
    }

    fn role_split_permissions(&self) -> Result<Vec<RoleSplitPermission>, String> {
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#getRoleSplitPermissions()
            .map_err(|error| binder_error("Permission split snapshot", error))
            .map(|splits| {
                splits
                    .into_iter()
                    .map(|split| RoleSplitPermission {
                        split_permission: split.r#splitPermission,
                        new_permissions: split.r#newPermissions,
                        target_sdk: split.r#targetSdk,
                    })
                    .collect()
            })
    }

    fn grant_role_permission(
        &self,
        user_id: u32,
        package_name: &str,
        permission_name: &str,
    ) -> Result<bool, String> {
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#grantRolePermission(
                binder_id(user_id, "Android user ID")?,
                package_name,
                permission_name,
            )
            .map_err(|error| binder_error("Role permission grant", error))
    }

    fn revoke_role_permission(
        &self,
        user_id: u32,
        package_name: &str,
        permission_name: &str,
    ) -> Result<bool, String> {
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#revokeRolePermission(
                binder_id(user_id, "Android user ID")?,
                package_name,
                permission_name,
            )
            .map_err(|error| binder_error("Role permission revoke", error))
    }

    fn update_role_permission_flags(
        &self,
        user_id: u32,
        package_name: &str,
        permission_name: &str,
        flag_mask: u32,
        flag_values: u32,
    ) -> Result<bool, String> {
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#updateRolePermissionFlags(
                binder_id(user_id, "Android user ID")?,
                package_name,
                permission_name,
                flag_mask as i32,
                flag_values as i32,
            )
            .map_err(|error| binder_error("Role permission flag update", error))
    }

    fn set_role_system_restriction_exempt(
        &self,
        user_id: u32,
        package_name: &str,
        permission_name: &str,
        exempt: bool,
    ) -> Result<bool, String> {
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#setRoleSystemRestrictionExempt(
                binder_id(user_id, "Android user ID")?,
                package_name,
                permission_name,
                exempt,
            )
            .map_err(|error| binder_error("Role restriction exemption", error))
    }
}

/// AppOps-owner Binder client for RoleController privilege operations.
pub struct NativeRoleAppOpsClient {
    service: Strong<dyn INativeAppOpsPermissionController>,
}

impl NativeRoleAppOpsClient {
    pub fn new(service: Strong<dyn INativeAppOpsPermissionController>) -> Self {
        Self { service }
    }
}

impl AppOpsOwnerClient for NativeRoleAppOpsClient {
    fn role_app_op_for_permission(
        &self,
        uid: u32,
        package_name: &str,
        permission_name: &str,
    ) -> Result<Option<RoleAppOpSnapshot>, String> {
        let _identity = BinderCallingIdentity::clear();
        // Role's Permissions/AppOpPermissions call the local Framework before querying modes.
        // Health membership therefore uses this Application Context, never AppOpsService's.
        let Some(op_name) = native_appops_framework_client::permission_to_op(permission_name)
            .map_err(|error| binder_error("Framework permission-to-AppOp mapping", error))? else {
            return Ok(None);
        };
        self.service
            .r#getRoleAppOp(
                binder_id(uid, "Android UID")?,
                package_name,
                &op_name,
            )
            .map_err(|error| binder_error("permission AppOps snapshot", error))
            .map(|snapshot| snapshot.map(map_app_op))
    }

    fn role_app_op(
        &self,
        uid: u32,
        package_name: &str,
        op_name: &str,
    ) -> Result<Option<RoleAppOpSnapshot>, String> {
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#getRoleAppOp(binder_id(uid, "Android UID")?, package_name, op_name)
            .map_err(|error| binder_error("AppOps snapshot", error))
            .map(|snapshot| snapshot.map(map_app_op))
    }

    fn set_role_uid_mode(
        &self,
        uid: u32,
        package_name: &str,
        op_name: &str,
        mode: i32,
    ) -> Result<bool, String> {
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#setRoleUidMode(binder_id(uid, "Android UID")?, package_name, op_name, mode)
            .map_err(|error| binder_error("Role UID app-op mutation", error))
    }

    fn set_role_package_mode(
        &self,
        uid: u32,
        package_name: &str,
        op_name: &str,
        mode: i32,
    ) -> Result<bool, String> {
        let _identity = BinderCallingIdentity::clear();
        self.service
            .r#setRolePackageMode(binder_id(uid, "Android UID")?, package_name, op_name, mode)
            .map_err(|error| binder_error("Role package app-op mutation", error))
    }
}

fn map_app_op(
    snapshot: native_appops_permission_controller_aidl::aidl::com::android::server::appop::nativeappops::RoleAppOpState::RoleAppOpState,
) -> RoleAppOpSnapshot {
    RoleAppOpSnapshot {
        op_name: snapshot.r#opName,
        raw_mode: snapshot.r#rawMode,
        default_mode: snapshot.r#defaultMode,
    }
}

fn binder_id(value: u32, label: &str) -> Result<i32, String> {
    i32::try_from(value).map_err(|_| format!("{label} {value} does not fit the AIDL int range"))
}

fn binder_error(operation: &str, error: binder::Status) -> String {
    format!("{operation} Binder call failed: {error:?}")
}
