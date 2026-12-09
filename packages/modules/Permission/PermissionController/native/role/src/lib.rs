// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 RoleController base-privilege orchestration.
//!
//! Package, Permission, and AppOps remain separate authorities. This crate performs the same
//! synchronous, deliberately non-atomic sequence as RoleController's `Role`, `Permissions`,
//! `AppOpPermissions`, and `AppOp` model classes. It owns no Handler, Looper, executor, thread, or
//! duplicated authority state.

#![allow(missing_docs)]

use native_role_controller_model::{
    AppOpDefinition, PermissionDefinition, RequiredComponent, RequiredComponentKind, RoleDefinition,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

pub mod authority;
#[cfg(target_os = "android")]
pub mod binder_clients;
#[cfg(target_os = "android")]
pub mod binder_service;
pub mod service;

const PER_USER_RANGE: u32 = 100_000;
const API_LEVEL: i32 = 34;

/// `PermissionInfo.PROTECTION_MASK_BASE`.
pub const PROTECTION_MASK_BASE: u32 = 0x0f;
/// `PermissionInfo.PROTECTION_DANGEROUS`.
pub const PROTECTION_DANGEROUS: u32 = 1;
/// `PermissionInfo.FLAG_HARD_RESTRICTED`.
pub const PERMISSION_INFO_FLAG_HARD_RESTRICTED: u32 = 1 << 2;
/// `PermissionInfo.FLAG_SOFT_RESTRICTED`.
pub const PERMISSION_INFO_FLAG_SOFT_RESTRICTED: u32 = 1 << 3;

/// `PackageManager.FLAG_PERMISSION_USER_SET`.
pub const FLAG_PERMISSION_USER_SET: u32 = 1 << 0;
/// `PackageManager.FLAG_PERMISSION_USER_FIXED`.
pub const FLAG_PERMISSION_USER_FIXED: u32 = 1 << 1;
/// `PackageManager.FLAG_PERMISSION_POLICY_FIXED`.
pub const FLAG_PERMISSION_POLICY_FIXED: u32 = 1 << 2;
/// `PackageManager.FLAG_PERMISSION_SYSTEM_FIXED`.
pub const FLAG_PERMISSION_SYSTEM_FIXED: u32 = 1 << 4;
/// `PackageManager.FLAG_PERMISSION_GRANTED_BY_DEFAULT`.
pub const FLAG_PERMISSION_GRANTED_BY_DEFAULT: u32 = 1 << 5;
/// `PackageManager.FLAG_PERMISSION_REVIEW_REQUIRED`.
pub const FLAG_PERMISSION_REVIEW_REQUIRED: u32 = 1 << 6;
/// Installer restricted-permission exemption.
pub const FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT: u32 = 1 << 11;
/// System restricted-permission exemption.
pub const FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT: u32 = 1 << 12;
/// Upgrade restricted-permission exemption.
pub const FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT: u32 = 1 << 13;
/// `PackageManager.FLAG_PERMISSION_GRANTED_BY_ROLE`.
pub const FLAG_PERMISSION_GRANTED_BY_ROLE: u32 = 1 << 15;

/// `AppOpsManager.MODE_ALLOWED`.
pub const APP_OP_MODE_ALLOWED: i32 = 0;
/// `AppOpsManager.MODE_FOREGROUND`.
pub const APP_OP_MODE_FOREGROUND: i32 = 4;

const FLAGS_PERMISSION_RESTRICTION_ANY_EXEMPT: u32 = FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT
    | FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT
    | FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT;

const PACKAGE_MODE_APP_OPS: &[&str] = &[
    "android:access_notifications",
    "android:system_alert_window",
    "android:write_settings",
    "android:request_install_packages",
    "android:start_foreground",
    "android:manage_ipsec_tunnels",
    "android:instant_app_start_foreground",
    "android:loader_usage_stats",
];
const INTERACT_ACROSS_PROFILES_APP_OP: &str = "android:interact_across_profiles";

const GET_META_DATA: u32 = 0x0000_0080;
const MATCH_DEFAULT_ONLY: u32 = 0x0001_0000;
const MATCH_DIRECT_BOOT_UNAWARE: u32 = 0x0004_0000;
const MATCH_DIRECT_BOOT_AWARE: u32 = 0x0008_0000;

/// Package/ApplicationInfo facts consumed by RoleController.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RolePackageSnapshot {
    pub package_name: String,
    pub uid: u32,
    pub target_sdk_version: i32,
    pub requested_permissions: Vec<String>,
    pub factory_requested_permissions: Option<Vec<String>>,
    pub system: bool,
    pub updated_system_app: bool,
    pub enabled: bool,
    pub instant_app: bool,
    pub declares_non_dynamic_shared_library: bool,
}

/// Permission definition, grant, and flag facts consumed by RoleController.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RolePermissionSnapshot {
    pub name: String,
    pub background_permission: Option<String>,
    pub protection_level: u32,
    pub definition_flags: u32,
    pub granted: bool,
    pub flags: u32,
}

/// One foreground permission and its existent background extension.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RolePermissionRelation {
    pub foreground_permission: String,
    pub background_permission: String,
}

/// One ordered split-permission compatibility rule from SystemConfig.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoleSplitPermission {
    pub split_permission: String,
    pub new_permissions: Vec<String>,
    pub target_sdk: i32,
}

/// Raw and default AppOps state for one operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoleAppOpSnapshot {
    pub op_name: String,
    pub raw_mode: i32,
    pub default_mode: i32,
}

/// One Role component query executed by Package's shared component resolver.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoleComponentQuery {
    pub kind: RequiredComponentKind,
    pub action: String,
    pub categories: Vec<String>,
    pub data_scheme: Option<String>,
    pub data_type: Option<String>,
    pub package_name: Option<String>,
    pub flags: u32,
    pub user_id: u32,
}

/// Package-owned component facts consumed by Role qualification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoleComponentSnapshot {
    pub package_name: String,
    pub class_name: String,
    pub uid: u32,
    pub target_sdk_version: i32,
    pub component_flags: u32,
    pub permission: Option<String>,
    /// `Some(bool)` is a boolean value, while `None` is a present non-boolean value.
    pub boolean_meta_data: BTreeMap<String, Option<bool>>,
    pub exported: bool,
    pub direct_boot_aware: bool,
    pub priority: i32,
    pub handles_all_web_data: bool,
}

/// Package owner client used synchronously on RoleController's Binder worker.
pub trait PackageOwnerClient: Send + Sync + 'static {
    fn role_package_snapshot(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<Option<RolePackageSnapshot>, String>;

    fn query_role_components(
        &self,
        query: &RoleComponentQuery,
    ) -> Result<Vec<RoleComponentSnapshot>, String>;
}

/// Permission owner client used synchronously on RoleController's Binder worker.
pub trait PermissionOwnerClient: Send + Sync + 'static {
    fn role_permission_snapshot(
        &self,
        user_id: u32,
        package_name: &str,
        permission_names: &[String],
    ) -> Result<Vec<RolePermissionSnapshot>, String>;

    fn role_permission_relations(&self) -> Result<Vec<RolePermissionRelation>, String>;

    fn role_split_permissions(&self) -> Result<Vec<RoleSplitPermission>, String>;

    fn grant_role_permission(
        &self,
        user_id: u32,
        package_name: &str,
        permission_name: &str,
    ) -> Result<bool, String>;

    fn revoke_role_permission(
        &self,
        user_id: u32,
        package_name: &str,
        permission_name: &str,
    ) -> Result<bool, String>;

    fn update_role_permission_flags(
        &self,
        user_id: u32,
        package_name: &str,
        permission_name: &str,
        flag_mask: u32,
        flag_values: u32,
    ) -> Result<bool, String>;

    fn set_role_system_restriction_exempt(
        &self,
        user_id: u32,
        package_name: &str,
        permission_name: &str,
        exempt: bool,
    ) -> Result<bool, String>;
}

/// AppOps owner client used synchronously on RoleController's Binder worker.
pub trait AppOpsOwnerClient: Send + Sync + 'static {
    fn role_app_op_for_permission(
        &self,
        uid: u32,
        package_name: &str,
        permission_name: &str,
    ) -> Result<Option<RoleAppOpSnapshot>, String>;

    fn role_app_op(
        &self,
        uid: u32,
        package_name: &str,
        op_name: &str,
    ) -> Result<Option<RoleAppOpSnapshot>, String>;

    fn set_role_uid_mode(
        &self,
        uid: u32,
        package_name: &str,
        op_name: &str,
        mode: i32,
    ) -> Result<bool, String>;

    fn set_role_package_mode(
        &self,
        uid: u32,
        package_name: &str,
        op_name: &str,
        mode: i32,
    ) -> Result<bool, String>;
}

/// Fail-closed rejection of inconsistent owner data or an owner call.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RolePrivilegeError {
    Owner {
        owner: &'static str,
        operation: &'static str,
        message: String,
    },
    InvalidPackageSnapshot(String),
    InvalidPermissionSnapshot(String),
    InvalidPermissionRelation(String),
    InvalidAppOpSnapshot(String),
}

impl fmt::Display for RolePrivilegeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Owner {
                owner,
                operation,
                message,
            } => write!(formatter, "{owner} {operation} failed: {message}"),
            Self::InvalidPackageSnapshot(message)
            | Self::InvalidPermissionSnapshot(message)
            | Self::InvalidPermissionRelation(message)
            | Self::InvalidAppOpSnapshot(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for RolePrivilegeError {}

/// Change summary for Role's base privilege sequence.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct BasePrivilegeChange {
    /// Result returned by `Permissions.grant/revoke`; Role uses only this bit for kill behavior.
    pub permission_or_associated_app_op_changed: bool,
    /// Whether an app-op permission changed its operation mode.
    pub app_op_permission_changed: bool,
    /// Whether an explicit role app-op changed its UID mode.
    pub explicit_app_op_changed: bool,
}

#[derive(Clone, Debug, Default)]
struct PermissionRelations {
    foreground_to_background: BTreeMap<String, String>,
    background_to_foregrounds: BTreeMap<String, Vec<String>>,
}

/// Synchronous RoleController executor for Package/Permission/AppOps-owned privileges.
pub struct RolePrivilegeExecutor {
    packages: Arc<dyn PackageOwnerClient>,
    permissions: Arc<dyn PermissionOwnerClient>,
    app_ops: Arc<dyn AppOpsOwnerClient>,
}

impl RolePrivilegeExecutor {
    pub fn new(
        packages: Arc<dyn PackageOwnerClient>,
        permissions: Arc<dyn PermissionOwnerClient>,
        app_ops: Arc<dyn AppOpsOwnerClient>,
    ) -> Self {
        Self {
            packages,
            permissions,
            app_ops,
        }
    }

    /// Applies Role's general package gates and required-component qualification.
    ///
    /// Behavior-specific overrides and static default-holder resource/signature policy are kept
    /// outside this method because they belong to their concrete Role behavior and Package
    /// resource authorities. `bypassing_role_qualification` is RoleManager's current owner state.
    pub fn is_package_qualified_by_components(
        &self,
        role: &RoleDefinition,
        user_id: u32,
        package_name: &str,
        allow_bypassing_qualification: bool,
        bypassing_role_qualification: bool,
    ) -> Result<bool, RolePrivilegeError> {
        if allow_bypassing_qualification && bypassing_role_qualification {
            return Ok(true);
        }
        let Some(package) = self.package_snapshot(user_id, package_name)? else {
            return Ok(false);
        };
        if !package_is_minimally_qualified(role, &package) {
            return Ok(false);
        }
        for required_component in &role.required_components {
            if !required_component_is_required(required_component, package.target_sdk_version) {
                continue;
            }
            if self
                .qualifying_component_for_package(user_id, package_name, required_component)?
                .is_none()
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Returns the first Package-resolver result satisfying one RequiredComponent, like AOSP's
    /// `getQualifyingComponentForPackage()`.
    pub fn qualifying_component_for_package(
        &self,
        user_id: u32,
        package_name: &str,
        required: &RequiredComponent,
    ) -> Result<Option<RoleComponentSnapshot>, RolePrivilegeError> {
        Ok(self.qualifying_components(user_id, Some(package_name), required)?
            .into_iter().next())
    }

    /// Applies Role.getQualifyingPackagesAsUser's required-component intersection.
    /// Concrete behavior overrides stay in the Role policy owner.
    pub fn qualifying_packages_by_components(
        &self,
        role: &RoleDefinition,
        user_id: u32,
    ) -> Result<Vec<String>, RolePrivilegeError> {
        let mut matched: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
        for (index, required) in role.required_components.iter().enumerate() {
            if !permission_available(required.min_target_sdk_version) {
                continue;
            }
            for component in self.qualifying_components(user_id, None, required)? {
                matched.entry(component.package_name).or_default().insert(index);
            }
        }

        let mut qualified = Vec::new();
        for (package_name, indices) in matched {
            let Some(package) = self.package_snapshot(user_id, &package_name)? else {
                native_log_output::warning(native_log_output::MAIN, "Role",
                    &format!("Cannot get ApplicationInfo for package: {package_name}, user: {user_id}"));
                continue;
            };
            if !package_is_minimally_qualified(role, &package) {
                continue;
            }
            if role.required_components.iter().enumerate().all(|(index, required)| {
                !required_component_is_required(required, package.target_sdk_version)
                    || indices.contains(&index)
            }) {
                qualified.push(package_name);
            }
        }
        Ok(qualified)
    }

    fn qualifying_components(
        &self,
        user_id: u32,
        package: Option<&str>,
        required: &RequiredComponent,
    ) -> Result<Vec<RoleComponentSnapshot>, RolePrivilegeError> {
        let intent = &required.intent_filter;
        let mut flags = u32::from_ne_bytes(required.query_flags.to_ne_bytes())
            | MATCH_DIRECT_BOOT_AWARE
            | MATCH_DIRECT_BOOT_UNAWARE;
        if required.kind == RequiredComponentKind::Activity {
            flags |= MATCH_DEFAULT_ONLY;
        }
        if !required.meta_data.is_empty() {
            flags |= GET_META_DATA;
        }
        let query = RoleComponentQuery {
            kind: required.kind,
            action: intent.action.clone(),
            categories: intent.categories.clone(),
            data_scheme: intent.data_scheme.clone(),
            data_type: intent.data_type.clone(),
            package_name: package.map(str::to_owned),
            flags,
            user_id,
        };
        let components = owner_call(
            "Package",
            "Role component query",
            self.packages.query_role_components(&query),
        )?;
        let mut seen_packages = BTreeSet::new();
        let mut qualified = Vec::new();
        for component in components {
            validate_component_snapshot(user_id, &component)?;
            if let Some(package_name) = package.filter(|&name| name != component.package_name) {
                return Err(RolePrivilegeError::InvalidPackageSnapshot(format!(
                    "Package component query for {package_name:?} returned {:?}",
                    component.package_name
                )));
            }
            let required_flags = u32::from_ne_bytes(required.flags.to_ne_bytes());
            if required_flags != 0 && component.component_flags & required_flags != required_flags {
                continue;
            }
            if let Some(permission) = &required.permission {
                if required.kind == RequiredComponentKind::ContentProvider {
                    return Err(RolePrivilegeError::InvalidPackageSnapshot(
                        "Android 14 RequiredContentProvider does not support a required permission"
                            .to_owned(),
                    ));
                }
                if component.permission.as_deref() != Some(permission.as_str()) {
                    continue;
                }
            }
            if required.meta_data.iter().any(|required_meta_data| {
                !required_meta_data_qualified(required_meta_data, &component.boolean_meta_data)
            }) {
                continue;
            }
            if seen_packages.insert(component.package_name.clone()) {
                qualified.push(component);
                if package.is_some() {
                    break;
                }
            }
        }
        Ok(qualified)
    }

    /// Applies Role's Permission, app-op-permission, and explicit-app-op grant sequence.
    /// Preferred activities and RoleBehavior remain later owner-specific steps.
    pub fn grant_base_privileges(
        &self,
        role: &RoleDefinition,
        user_id: u32,
        package_name: &str,
        override_user: bool,
    ) -> Result<BasePrivilegeChange, RolePrivilegeError> {
        let permission_names = available_permission_names(&role.permissions);
        let permission_or_associated_app_op_changed = self.grant_permissions(
            user_id,
            package_name,
            &permission_names,
            !role.system_only,
            override_user,
        )?;

        let mut app_op_permission_changed = false;
        for permission_name in available_permission_names(&role.app_op_permissions) {
            app_op_permission_changed |= self.grant_app_op_permission(
                user_id,
                package_name,
                &permission_name,
                override_user,
            )?;
        }

        let mut explicit_app_op_changed = false;
        for app_op in &role.app_ops {
            explicit_app_op_changed |= self.grant_explicit_app_op(user_id, package_name, app_op)?;
        }
        Ok(BasePrivilegeChange {
            permission_or_associated_app_op_changed,
            app_op_permission_changed,
            explicit_app_op_changed,
        })
    }

    /// Applies Role's shared-privilege subtraction and base revoke sequence.
    /// Preferred activities are intentionally not revoked by Android 14 RoleController.
    pub fn revoke_base_privileges(
        &self,
        role: &RoleDefinition,
        other_held_roles: &[&RoleDefinition],
        user_id: u32,
        package_name: &str,
        override_system_fixed_permissions: bool,
    ) -> Result<BasePrivilegeChange, RolePrivilegeError> {
        let mut permission_names = available_permission_names(&role.permissions);
        for other_role in other_held_roles {
            let retained = available_permission_names(&other_role.permissions)
                .into_iter()
                .collect::<BTreeSet<_>>();
            permission_names.retain(|name| !retained.contains(name));
        }
        let permission_or_associated_app_op_changed = self.revoke_permissions(
            user_id,
            package_name,
            &permission_names,
            override_system_fixed_permissions,
        )?;

        let mut app_op_permission_names = available_permission_names(&role.app_op_permissions);
        for other_role in other_held_roles {
            let retained = available_permission_names(&other_role.app_op_permissions)
                .into_iter()
                .collect::<BTreeSet<_>>();
            app_op_permission_names.retain(|name| !retained.contains(name));
        }
        let mut app_op_permission_changed = false;
        for permission_name in app_op_permission_names {
            app_op_permission_changed |=
                self.revoke_app_op_permission(user_id, package_name, &permission_name)?;
        }

        let mut explicit_app_ops = role.app_ops.clone();
        for other_role in other_held_roles {
            explicit_app_ops.retain(|app_op| !other_role.app_ops.contains(app_op));
        }
        let mut explicit_app_op_changed = false;
        for app_op in &explicit_app_ops {
            explicit_app_op_changed |=
                self.revoke_explicit_app_op(user_id, package_name, app_op)?;
        }
        Ok(BasePrivilegeChange {
            permission_or_associated_app_op_changed,
            app_op_permission_changed,
            explicit_app_op_changed,
        })
    }

    /// Looks up a package in its current user's original Package authority.
    pub fn package_snapshot(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<Option<RolePackageSnapshot>, RolePrivilegeError> {
        let snapshot = owner_call(
            "Package",
            "Role package snapshot",
            self.packages.role_package_snapshot(user_id, package_name),
        )?;
        let Some(snapshot) = snapshot else {
            return Ok(None);
        };
        if snapshot.package_name != package_name {
            return Err(RolePrivilegeError::InvalidPackageSnapshot(format!(
                "Package owner returned {:?} for requested package {package_name:?}",
                snapshot.package_name
            )));
        }
        if snapshot.uid / PER_USER_RANGE != user_id {
            return Err(RolePrivilegeError::InvalidPackageSnapshot(format!(
                "Package owner returned UID {} outside requested user {user_id}",
                snapshot.uid
            )));
        }
        Ok(Some(snapshot))
    }

    fn permission_relations(&self) -> Result<PermissionRelations, RolePrivilegeError> {
        let relations = owner_call(
            "Permission",
            "foreground/background relation snapshot",
            self.permissions.role_permission_relations(),
        )?;
        let mut result = PermissionRelations::default();
        for relation in relations {
            if relation.foreground_permission.is_empty()
                || relation.background_permission.is_empty()
                || relation.foreground_permission == relation.background_permission
            {
                return Err(RolePrivilegeError::InvalidPermissionRelation(format!(
                    "invalid foreground/background permission relation {:?}->{:?}",
                    relation.foreground_permission, relation.background_permission
                )));
            }
            if let Some(existing) = result
                .foreground_to_background
                .get(&relation.foreground_permission)
            {
                if existing != &relation.background_permission {
                    return Err(RolePrivilegeError::InvalidPermissionRelation(format!(
                        "foreground permission {:?} maps to both {:?} and {:?}",
                        relation.foreground_permission, existing, relation.background_permission
                    )));
                }
                continue;
            }
            result.foreground_to_background.insert(
                relation.foreground_permission.clone(),
                relation.background_permission.clone(),
            );
            result
                .background_to_foregrounds
                .entry(relation.background_permission)
                .or_default()
                .push(relation.foreground_permission);
        }
        Ok(result)
    }

    fn permission_snapshots(
        &self,
        user_id: u32,
        package_name: &str,
        permission_names: &[String],
    ) -> Result<BTreeMap<String, RolePermissionSnapshot>, RolePrivilegeError> {
        let requested = permission_names.iter().cloned().collect::<BTreeSet<_>>();
        let snapshots = owner_call(
            "Permission",
            "Role permission snapshot",
            self.permissions
                .role_permission_snapshot(user_id, package_name, permission_names),
        )?;
        let mut result = BTreeMap::new();
        for snapshot in snapshots {
            if !requested.contains(&snapshot.name) {
                return Err(RolePrivilegeError::InvalidPermissionSnapshot(format!(
                    "Permission owner returned unrequested definition {:?}",
                    snapshot.name
                )));
            }
            let name = snapshot.name.clone();
            if result.insert(name.clone(), snapshot).is_some() {
                return Err(RolePrivilegeError::InvalidPermissionSnapshot(format!(
                    "Permission owner returned duplicate definition {name:?}"
                )));
            }
        }
        Ok(result)
    }

    /// Reads the original Permission owner's definition and current grant state.
    pub fn permission_snapshot(
        &self,
        user_id: u32,
        package_name: &str,
        permission_name: &str,
    ) -> Result<Option<RolePermissionSnapshot>, RolePrivilegeError> {
        let name = permission_name.to_owned();
        Ok(self
            .permission_snapshots(user_id, package_name, std::slice::from_ref(&name))?
            .remove(permission_name))
    }

    fn app_op_for_permission(
        &self,
        uid: u32,
        package_name: &str,
        permission_name: &str,
    ) -> Result<Option<RoleAppOpSnapshot>, RolePrivilegeError> {
        let snapshot = owner_call(
            "AppOps",
            "permission operation snapshot",
            self.app_ops
                .role_app_op_for_permission(uid, package_name, permission_name),
        )?;
        validate_app_op_snapshot(snapshot)
    }

    fn app_op(
        &self,
        uid: u32,
        package_name: &str,
        op_name: &str,
    ) -> Result<Option<RoleAppOpSnapshot>, RolePrivilegeError> {
        let snapshot = owner_call(
            "AppOps",
            "operation snapshot",
            self.app_ops.role_app_op(uid, package_name, op_name),
        )?;
        let snapshot = validate_app_op_snapshot(snapshot)?;
        if snapshot
            .as_ref()
            .map_or(false, |snapshot| snapshot.op_name != op_name)
        {
            return Err(RolePrivilegeError::InvalidAppOpSnapshot(format!(
                "AppOps owner returned a different operation for {op_name:?}"
            )));
        }
        Ok(snapshot)
    }

    /// Shared Permissions.grant used by the base role and its concrete behaviors.
    pub fn grant_permissions(
        &self,
        user_id: u32,
        package_name: &str,
        permission_names: &[String],
        override_disabled_system_package: bool,
        override_user_set_and_fixed: bool,
    ) -> Result<bool, RolePrivilegeError> {
        let Some(package) = self.package_snapshot(user_id, package_name)? else {
            return Ok(false);
        };
        if package.requested_permissions.is_empty() {
            return Ok(false);
        }

        let permissions_without_splits = AndroidPermissionSet::from_names(permission_names);
        let mut permissions_to_grant = permissions_without_splits.clone();
        let split_permissions = owner_call(
            "Permission",
            "split permission snapshot",
            self.permissions.role_split_permissions(),
        )?;
        for split in split_permissions {
            if package.target_sdk_version < split.target_sdk
                && permissions_without_splits.contains(&split.split_permission)
            {
                permissions_to_grant.add_all(&split.new_permissions);
            }
        }
        permissions_to_grant.retain_all(&package.requested_permissions);
        if permissions_to_grant.is_empty() {
            return Ok(false);
        }
        if !override_disabled_system_package && package.updated_system_app {
            if let Some(factory_permissions) = &package.factory_requested_permissions {
                if factory_permissions.is_empty() {
                    return Ok(false);
                }
                permissions_to_grant.retain_all(factory_permissions);
                if permissions_to_grant.is_empty() {
                    return Ok(false);
                }
            }
        }

        let relations = self.permission_relations()?;
        let snapshots =
            self.permission_snapshots(user_id, package_name, permissions_to_grant.as_slice())?;
        ensure_complete_permission_snapshots(permissions_to_grant.as_slice(), &snapshots)?;
        let sorted = sort_for_grant(permissions_to_grant.as_slice(), &relations);
        let mut system_exempt = snapshots
            .values()
            .filter(|snapshot| snapshot.flags & FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT != 0)
            .map(|snapshot| snapshot.name.clone())
            .collect::<BTreeSet<_>>();

        let mut changed = false;
        for permission_name in sorted {
            let definition = snapshots.get(&permission_name).ok_or_else(|| {
                RolePrivilegeError::InvalidPermissionSnapshot(format!(
                    "missing permission definition {permission_name:?}"
                ))
            })?;
            if is_restricted(definition) && system_exempt.insert(permission_name.clone()) {
                owner_call(
                    "Permission",
                    "add system restricted-permission exemption",
                    self.permissions.set_role_system_restriction_exempt(
                        user_id,
                        package_name,
                        &permission_name,
                        true,
                    ),
                )?;
            }
            changed |= self.grant_single_permission(
                user_id,
                &package,
                &permission_name,
                override_user_set_and_fixed,
                &relations,
            )?;
        }
        Ok(changed)
    }

    fn grant_single_permission(
        &self,
        user_id: u32,
        package: &RolePackageSnapshot,
        permission_name: &str,
        override_user_set_and_fixed: bool,
        relations: &PermissionRelations,
    ) -> Result<bool, RolePrivilegeError> {
        let was_granted =
            self.is_permission_and_app_op_granted(user_id, package, permission_name, relations)?;
        let Some(snapshot) = self.permission_snapshot(
            user_id,
            &package.package_name,
            permission_name,
        )? else {
            return Err(RolePrivilegeError::InvalidPermissionSnapshot(format!(
                "missing permission definition {permission_name:?}"
            )));
        };
        let mut fixed_flags = FLAG_PERMISSION_POLICY_FIXED | FLAG_PERMISSION_SYSTEM_FIXED;
        if !override_user_set_and_fixed {
            fixed_flags |= FLAG_PERMISSION_USER_FIXED | FLAG_PERMISSION_USER_SET;
        }
        if snapshot.flags & fixed_flags != 0 && !was_granted {
            return Ok(false);
        }

        if let Some(foreground_permissions) =
            relations.background_to_foregrounds.get(permission_name)
        {
            let mut any_foreground_granted = false;
            for foreground_permission in foreground_permissions {
                if self.is_permission_and_app_op_granted(
                    user_id,
                    package,
                    foreground_permission,
                    relations,
                )? {
                    any_foreground_granted = true;
                    break;
                }
            }
            if !any_foreground_granted {
                return Ok(false);
            }
        }

        let changed =
            self.grant_permission_and_app_op(user_id, package, permission_name, relations)?;

        let new_flags = if was_granted {
            0
        } else {
            FLAG_PERMISSION_GRANTED_BY_ROLE
        };
        let mut new_mask = new_flags | FLAG_PERMISSION_REVIEW_REQUIRED;
        if !was_granted {
            new_mask |= FLAG_PERMISSION_USER_FIXED | FLAG_PERMISSION_USER_SET;
        }
        owner_call(
            "Permission",
            "update Role grant flags",
            self.permissions.update_role_permission_flags(
                user_id,
                &package.package_name,
                permission_name,
                new_mask,
                new_flags,
            ),
        )?;
        Ok(changed)
    }

    fn grant_permission_and_app_op(
        &self,
        user_id: u32,
        package: &RolePackageSnapshot,
        permission_name: &str,
        relations: &PermissionRelations,
    ) -> Result<bool, RolePrivilegeError> {
        let mut changed = owner_call(
            "Permission",
            "grant Role permission",
            self.permissions
                .grant_role_permission(user_id, &package.package_name, permission_name),
        )?;
        if let Some(foreground_permissions) =
            relations.background_to_foregrounds.get(permission_name)
        {
            for foreground_permission in foreground_permissions {
                let Some(app_op) = self.app_op_for_permission(
                    package.uid,
                    &package.package_name,
                    foreground_permission,
                )? else {
                    continue;
                };
                changed |= owner_call(
                    "AppOps",
                    "grant background-associated UID mode",
                    self.app_ops.set_role_uid_mode(
                        package.uid,
                        &package.package_name,
                        &app_op.op_name,
                        APP_OP_MODE_ALLOWED,
                    ),
                )?;
            }
        } else if let Some(app_op) =
            self.app_op_for_permission(package.uid, &package.package_name, permission_name)?
        {
            let mode = if let Some(background_permission) =
                relations.foreground_to_background.get(permission_name)
            {
                if self.is_permission_and_app_op_granted(
                    user_id,
                    package,
                    background_permission,
                    relations,
                )? {
                    APP_OP_MODE_ALLOWED
                } else {
                    APP_OP_MODE_FOREGROUND
                }
            } else {
                APP_OP_MODE_ALLOWED
            };
            changed |= owner_call(
                "AppOps",
                "grant permission-associated UID mode",
                self.app_ops.set_role_uid_mode(
                    package.uid,
                    &package.package_name,
                    &app_op.op_name,
                    mode,
                ),
            )?;
        }
        Ok(changed)
    }

    /// Shared Permissions.revoke used by the base role and its concrete behaviors.
    pub fn revoke_permissions(
        &self,
        user_id: u32,
        package_name: &str,
        permission_names: &[String],
        override_system_fixed: bool,
    ) -> Result<bool, RolePrivilegeError> {
        let Some(package) = self.package_snapshot(user_id, package_name)? else {
            return Ok(false);
        };
        if package.requested_permissions.is_empty() {
            return Ok(false);
        }
        let mut permissions_to_revoke = AndroidPermissionSet::from_names(permission_names);
        permissions_to_revoke.retain_all(&package.requested_permissions);
        if permissions_to_revoke.is_empty() {
            return Ok(false);
        }
        let relations = self.permission_relations()?;
        let snapshots =
            self.permission_snapshots(user_id, package_name, permissions_to_revoke.as_slice())?;
        ensure_complete_permission_snapshots(permissions_to_revoke.as_slice(), &snapshots)?;
        let sorted = sort_for_revoke(permissions_to_revoke.as_slice(), &relations);
        let mut restricted_exempt = snapshots
            .values()
            .filter(|snapshot| snapshot.flags & FLAGS_PERMISSION_RESTRICTION_ANY_EXEMPT != 0)
            .map(|snapshot| snapshot.name.clone())
            .collect::<BTreeSet<_>>();

        let mut changed = false;
        for permission_name in sorted {
            changed |= self.revoke_single_permission(
                user_id,
                &package,
                &permission_name,
                override_system_fixed,
                &relations,
            )?;
            let Some(snapshot) =
                self.permission_snapshot(user_id, package_name, &permission_name)?
            else {
                return Err(RolePrivilegeError::InvalidPermissionSnapshot(format!(
                    "missing permission definition {permission_name:?} after revoke"
                )));
            };
            if snapshot.flags & FLAG_PERMISSION_GRANTED_BY_DEFAULT == 0
                && restricted_exempt.remove(&permission_name)
            {
                owner_call(
                    "Permission",
                    "remove system restricted-permission exemption",
                    self.permissions.set_role_system_restriction_exempt(
                        user_id,
                        package_name,
                        &permission_name,
                        false,
                    ),
                )?;
            }
        }
        Ok(changed)
    }

    fn revoke_single_permission(
        &self,
        user_id: u32,
        package: &RolePackageSnapshot,
        permission_name: &str,
        override_system_fixed: bool,
        relations: &PermissionRelations,
    ) -> Result<bool, RolePrivilegeError> {
        let Some(snapshot) = self.permission_snapshot(
            user_id,
            &package.package_name,
            permission_name,
        )? else {
            return Err(RolePrivilegeError::InvalidPermissionSnapshot(format!(
                "missing permission definition {permission_name:?}"
            )));
        };
        if snapshot.flags & FLAG_PERMISSION_GRANTED_BY_ROLE == 0 {
            return Ok(false);
        }
        owner_call(
            "Permission",
            "clear granted-by-role flag",
            self.permissions.update_role_permission_flags(
                user_id,
                &package.package_name,
                permission_name,
                FLAG_PERMISSION_GRANTED_BY_ROLE,
                0,
            ),
        )?;

        let Some(snapshot) = self.permission_snapshot(
            user_id,
            &package.package_name,
            permission_name,
        )? else {
            return Err(RolePrivilegeError::InvalidPermissionSnapshot(format!(
                "missing permission definition {permission_name:?} after flag update"
            )));
        };
        let mut fixed_flags = FLAG_PERMISSION_POLICY_FIXED;
        if !override_system_fixed {
            fixed_flags |= FLAG_PERMISSION_SYSTEM_FIXED;
        }
        if snapshot.flags & fixed_flags != 0
            && self.is_permission_and_app_op_granted(
                user_id,
                package,
                permission_name,
                relations,
            )?
        {
            return Ok(false);
        }

        if let Some(background_permission) = relations.foreground_to_background.get(permission_name)
        {
            if self.is_permission_and_app_op_granted(
                user_id,
                package,
                background_permission,
                relations,
            )? {
                return Ok(false);
            }
        }
        self.revoke_permission_and_app_op(user_id, package, permission_name, relations)
    }

    fn revoke_permission_and_app_op(
        &self,
        user_id: u32,
        package: &RolePackageSnapshot,
        permission_name: &str,
        relations: &PermissionRelations,
    ) -> Result<bool, RolePrivilegeError> {
        let runtime_permissions_supported = package.target_sdk_version >= 23;
        let mut changed = false;
        if runtime_permissions_supported {
            changed |= owner_call(
                "Permission",
                "revoke Role permission",
                self.permissions.revoke_role_permission(
                    user_id,
                    &package.package_name,
                    permission_name,
                ),
            )?;
        }
        if let Some(foreground_permissions) =
            relations.background_to_foregrounds.get(permission_name)
        {
            for foreground_permission in foreground_permissions {
                if !self.is_permission_and_app_op_granted(
                    user_id,
                    package,
                    foreground_permission,
                    relations,
                )? {
                    continue;
                }
                let Some(app_op) = self.app_op_for_permission(
                    package.uid,
                    &package.package_name,
                    foreground_permission,
                )? else {
                    continue;
                };
                changed |= owner_call(
                    "AppOps",
                    "downgrade foreground UID mode",
                    self.app_ops.set_role_uid_mode(
                        package.uid,
                        &package.package_name,
                        &app_op.op_name,
                        APP_OP_MODE_FOREGROUND,
                    ),
                )?;
            }
        } else if let Some(app_op) =
            self.app_op_for_permission(package.uid, &package.package_name, permission_name)?
        {
            let app_op_changed = owner_call(
                "AppOps",
                "reset permission-associated UID mode",
                self.app_ops.set_role_uid_mode(
                    package.uid,
                    &package.package_name,
                    &app_op.op_name,
                    app_op.default_mode,
                ),
            )?;
            changed |= app_op_changed;
            if app_op_changed
                && !runtime_permissions_supported
                && (app_op.default_mode == APP_OP_MODE_FOREGROUND
                    || app_op.default_mode == APP_OP_MODE_ALLOWED)
            {
                owner_call(
                    "Permission",
                    "mark legacy permission review required",
                    self.permissions.update_role_permission_flags(
                        user_id,
                        &package.package_name,
                        permission_name,
                        FLAG_PERMISSION_REVIEW_REQUIRED,
                        FLAG_PERMISSION_REVIEW_REQUIRED,
                    ),
                )?;
            }
        }
        Ok(changed)
    }

    fn is_permission_and_app_op_granted(
        &self,
        user_id: u32,
        package: &RolePackageSnapshot,
        permission_name: &str,
        relations: &PermissionRelations,
    ) -> Result<bool, RolePrivilegeError> {
        let Some(permission) = self.permission_snapshot(
            user_id,
            &package.package_name,
            permission_name,
        )? else {
            return Ok(false);
        };
        if !permission.granted || permission.flags & FLAG_PERMISSION_REVIEW_REQUIRED != 0 {
            return Ok(false);
        }
        if let Some(foreground_permissions) =
            relations.background_to_foregrounds.get(permission_name)
        {
            for foreground_permission in foreground_permissions {
                if self
                    .app_op_for_permission(
                        package.uid,
                        &package.package_name,
                        foreground_permission,
                    )?
                    .map_or(false, |app_op| app_op.raw_mode == APP_OP_MODE_ALLOWED)
                {
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        let Some(app_op) = self.app_op_for_permission(
            package.uid,
            &package.package_name,
            permission_name,
        )? else {
            return Ok(true);
        };
        if relations
            .foreground_to_background
            .contains_key(permission_name)
        {
            Ok(app_op.raw_mode == APP_OP_MODE_FOREGROUND || app_op.raw_mode == APP_OP_MODE_ALLOWED)
        } else {
            Ok(app_op.raw_mode == APP_OP_MODE_ALLOWED)
        }
    }

    /// Shared AppOpPermissions.grant on the original UID/package operation.
    pub fn grant_app_op_permission(
        &self,
        user_id: u32,
        package_name: &str,
        permission_name: &str,
        override_non_default_mode: bool,
    ) -> Result<bool, RolePrivilegeError> {
        let Some(package) = self.package_snapshot(user_id, package_name)? else {
            return Ok(false);
        };
        if !package
            .requested_permissions
            .iter()
            .any(|requested| requested == permission_name)
        {
            return Ok(false);
        }
        let Some(app_op) =
            self.app_op_for_permission(package.uid, package_name, permission_name)?
        else {
            return Err(RolePrivilegeError::InvalidAppOpSnapshot(format!(
                "app-op permission {permission_name:?} has no AppOps mapping"
            )));
        };
        if !override_non_default_mode && app_op.raw_mode != app_op.default_mode {
            return Ok(false);
        }
        let changed = self.set_app_op_permission_mode(
            package.uid,
            package_name,
            &app_op.op_name,
            APP_OP_MODE_ALLOWED,
            app_op.default_mode,
        )?;
        if changed {
            owner_call(
                "Permission",
                "mark app-op permission granted by role",
                self.permissions.update_role_permission_flags(
                    user_id,
                    package_name,
                    permission_name,
                    FLAG_PERMISSION_GRANTED_BY_ROLE,
                    FLAG_PERMISSION_GRANTED_BY_ROLE,
                ),
            )?;
        }
        Ok(changed)
    }

    /// Shared AppOpPermissions.revoke on the original UID/package operation.
    pub fn revoke_app_op_permission(
        &self,
        user_id: u32,
        package_name: &str,
        permission_name: &str,
    ) -> Result<bool, RolePrivilegeError> {
        let Some(package) = self.package_snapshot(user_id, package_name)? else {
            return Ok(false);
        };
        let Some(permission) =
            self.permission_snapshot(user_id, package_name, permission_name)?
        else {
            return Ok(false);
        };
        if permission.flags & FLAG_PERMISSION_GRANTED_BY_ROLE == 0 {
            return Ok(false);
        }
        let Some(app_op) =
            self.app_op_for_permission(package.uid, package_name, permission_name)?
        else {
            return Err(RolePrivilegeError::InvalidAppOpSnapshot(format!(
                "app-op permission {permission_name:?} has no AppOps mapping"
            )));
        };
        let changed = self.set_app_op_permission_mode(
            package.uid,
            package_name,
            &app_op.op_name,
            app_op.default_mode,
            app_op.default_mode,
        )?;
        owner_call(
            "Permission",
            "clear app-op permission granted-by-role flag",
            self.permissions.update_role_permission_flags(
                user_id,
                package_name,
                permission_name,
                FLAG_PERMISSION_GRANTED_BY_ROLE,
                0,
            ),
        )?;
        Ok(changed)
    }

    fn set_app_op_permission_mode(
        &self,
        uid: u32,
        package_name: &str,
        op_name: &str,
        mode: i32,
        default_mode: i32,
    ) -> Result<bool, RolePrivilegeError> {
        if PACKAGE_MODE_APP_OPS.contains(&op_name) {
            owner_call(
                "AppOps",
                "set package app-op permission mode",
                self.app_ops
                    .set_role_package_mode(uid, package_name, op_name, mode),
            )
        } else if op_name == INTERACT_ACROSS_PROFILES_APP_OP {
            let uid_changed = owner_call(
                "AppOps",
                "set interact-across-profiles UID mode",
                self.app_ops
                    .set_role_uid_mode(uid, package_name, op_name, mode),
            )?;
            let package_changed = owner_call(
                "AppOps",
                "reset interact-across-profiles package mode",
                self.app_ops
                    .set_role_package_mode(uid, package_name, op_name, default_mode),
            )?;
            Ok(uid_changed | package_changed)
        } else {
            owner_call(
                "AppOps",
                "set UID app-op permission mode",
                self.app_ops
                    .set_role_uid_mode(uid, package_name, op_name, mode),
            )
        }
    }

    fn grant_explicit_app_op(
        &self,
        user_id: u32,
        package_name: &str,
        app_op: &AppOpDefinition,
    ) -> Result<bool, RolePrivilegeError> {
        let Some(package) = self.package_snapshot(user_id, package_name)? else {
            return Ok(false);
        };
        if app_op
            .max_target_sdk_version
            .map_or(false, |maximum| package.target_sdk_version > maximum)
        {
            return Ok(false);
        }
        if self
            .app_op(package.uid, package_name, &app_op.name)?
            .is_none()
        {
            return Ok(false);
        }
        owner_call(
            "AppOps",
            "grant explicit Role app-op",
            self.app_ops.set_role_uid_mode(
                package.uid,
                package_name,
                &app_op.name,
                app_op.mode as i32,
            ),
        )
    }

    fn revoke_explicit_app_op(
        &self,
        user_id: u32,
        package_name: &str,
        app_op: &AppOpDefinition,
    ) -> Result<bool, RolePrivilegeError> {
        let Some(package) = self.package_snapshot(user_id, package_name)? else {
            return Ok(false);
        };
        if app_op
            .max_target_sdk_version
            .map_or(false, |maximum| package.target_sdk_version > maximum)
        {
            return Ok(false);
        }
        let Some(snapshot) = self.app_op(package.uid, package_name, &app_op.name)? else {
            return Ok(false);
        };
        owner_call(
            "AppOps",
            "revoke explicit Role app-op",
            self.app_ops.set_role_uid_mode(
                package.uid,
                package_name,
                &app_op.name,
                snapshot.default_mode,
            ),
        )
    }
}

fn available_permission_names(definitions: &[PermissionDefinition]) -> Vec<String> {
    definitions
        .iter()
        .filter(|permission| permission_available(permission.min_sdk_version))
        .map(|permission| permission.name.clone())
        .collect()
}

fn package_is_minimally_qualified(role: &RoleDefinition, package: &RolePackageSnapshot) -> bool {
    package.package_name != "android"
        && (!role.system_only || package.system)
        && package.enabled
        && !package.instant_app
        && !package.declares_non_dynamic_shared_library
}

fn required_component_is_required(component: &RequiredComponent, package_target_sdk: i32) -> bool {
    permission_available(component.min_target_sdk_version)
        && package_target_sdk >= component.min_target_sdk_version
}

fn required_meta_data_qualified(
    required: &native_role_controller_model::RequiredMetaData,
    actual: &BTreeMap<String, Option<bool>>,
) -> bool {
    match actual.get(&required.name) {
        Some(value) => (value == &Some(required.value)) != required.prohibited,
        None => required.prohibited,
    }
}

fn validate_component_snapshot(
    user_id: u32,
    component: &RoleComponentSnapshot,
) -> Result<(), RolePrivilegeError> {
    if component.package_name.is_empty() || component.class_name.is_empty() {
        return Err(RolePrivilegeError::InvalidPackageSnapshot(
            "Package owner returned an unnamed Role component".to_owned(),
        ));
    }
    if component.uid / PER_USER_RANGE != user_id {
        return Err(RolePrivilegeError::InvalidPackageSnapshot(format!(
            "Role component {:?}/{:?} has UID {} outside requested user {user_id}",
            component.package_name, component.class_name, component.uid
        )));
    }
    Ok(())
}

fn permission_available(min_sdk_version: i32) -> bool {
    if min_sdk_version >= 34 {
        true
    } else {
        API_LEVEL >= min_sdk_version
    }
}

fn owner_call<T>(
    owner: &'static str,
    operation: &'static str,
    result: Result<T, String>,
) -> Result<T, RolePrivilegeError> {
    result.map_err(|message| RolePrivilegeError::Owner {
        owner,
        operation,
        message,
    })
}

fn validate_app_op_snapshot(
    snapshot: Option<RoleAppOpSnapshot>,
) -> Result<Option<RoleAppOpSnapshot>, RolePrivilegeError> {
    if snapshot
        .as_ref()
        .map_or(false, |snapshot| snapshot.op_name.is_empty())
    {
        Err(RolePrivilegeError::InvalidAppOpSnapshot(
            "AppOps owner returned an empty operation name".to_owned(),
        ))
    } else {
        Ok(snapshot)
    }
}

fn ensure_complete_permission_snapshots(
    names: &[String],
    snapshots: &BTreeMap<String, RolePermissionSnapshot>,
) -> Result<(), RolePrivilegeError> {
    if let Some(name) = names.iter().find(|name| !snapshots.contains_key(*name)) {
        Err(RolePrivilegeError::InvalidPermissionSnapshot(format!(
            "Permission owner has no installed definition for {name:?}"
        )))
    } else {
        Ok(())
    }
}

fn is_restricted(permission: &RolePermissionSnapshot) -> bool {
    permission.definition_flags
        & (PERMISSION_INFO_FLAG_HARD_RESTRICTED | PERMISSION_INFO_FLAG_SOFT_RESTRICTED)
        != 0
}

fn sort_for_grant(names: &[String], relations: &PermissionRelations) -> Vec<String> {
    let mut sorted = vec![String::new(); names.len()];
    let mut foreground_count = 0;
    let mut non_foreground_count = 0;
    for name in names {
        if relations.foreground_to_background.contains_key(name) {
            sorted[foreground_count] = name.clone();
            foreground_count += 1;
        } else {
            let index = names.len() - 1 - non_foreground_count;
            sorted[index] = name.clone();
            non_foreground_count += 1;
        }
    }
    sorted
}

fn sort_for_revoke(names: &[String], relations: &PermissionRelations) -> Vec<String> {
    let mut sorted = vec![String::new(); names.len()];
    let mut background_count = 0;
    let mut non_background_count = 0;
    for name in names {
        if relations.background_to_foregrounds.contains_key(name) {
            sorted[background_count] = name.clone();
            background_count += 1;
        } else {
            let index = names.len() - 1 - non_background_count;
            sorted[index] = name.clone();
            non_background_count += 1;
        }
    }
    sorted
}

/// Compact representation of the Android 14 `ArraySet<String>` order that is observable through
/// sequential PackageManager/AppOps calls. We retain the resulting signed Java-string-hash order,
/// not the Java collection API.
#[derive(Clone, Debug, Default)]
struct AndroidPermissionSet {
    names: Vec<String>,
}

impl AndroidPermissionSet {
    fn from_names(names: &[String]) -> Self {
        let mut result = Self::default();
        result.add_all(names);
        result
    }

    fn add_all(&mut self, names: &[String]) {
        for name in names {
            self.add(name.clone());
        }
    }

    fn add(&mut self, name: String) {
        if self.names.iter().any(|existing| existing == &name) {
            return;
        }
        let hash = java_string_hash(&name);
        let index = self
            .names
            .iter()
            .rposition(|existing| java_string_hash(existing) <= hash)
            .map_or(0, |index| index + 1);
        self.names.insert(index, name);
    }

    fn retain_all(&mut self, retained: &[String]) {
        let retained = retained.iter().collect::<BTreeSet<_>>();
        self.names.retain(|name| retained.contains(name));
    }

    fn contains(&self, name: &str) -> bool {
        self.names.iter().any(|candidate| candidate == name)
    }

    fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    fn as_slice(&self) -> &[String] {
        &self.names
    }
}

fn java_string_hash(value: &str) -> i32 {
    value.encode_utf16().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(unit))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Mutex, MutexGuard};

    const PACKAGE: &str = "com.example.role";
    const UID: u32 = 10_123;
    const OLD: &str = "android.permission.OLD_SENSOR";
    const FOREGROUND: &str = "android.permission.SENSOR";
    const BACKGROUND: &str = "android.permission.SENSOR_BACKGROUND";
    const ALERT: &str = "android.permission.SYSTEM_ALERT_WINDOW";
    const CROSS_PROFILE: &str = "android.permission.INTERACT_ACROSS_PROFILES";
    const SENSOR_OP: &str = "android:sensor";
    const ALERT_OP: &str = "android:system_alert_window";
    const CROSS_PROFILE_OP: &str = "android:interact_across_profiles";

    #[derive(Clone, Debug)]
    struct FakeOp {
        default_mode: i32,
        uid_mode: Option<i32>,
        package_mode: Option<i32>,
    }

    impl FakeOp {
        fn raw_mode(&self) -> i32 {
            self.uid_mode
                .or(self.package_mode)
                .unwrap_or(self.default_mode)
        }
    }

    struct FakeState {
        package: RolePackageSnapshot,
        components: Vec<RoleComponentSnapshot>,
        permissions: BTreeMap<String, RolePermissionSnapshot>,
        relations: Vec<RolePermissionRelation>,
        splits: Vec<RoleSplitPermission>,
        permission_ops: BTreeMap<String, String>,
        ops: BTreeMap<String, FakeOp>,
        calls: Vec<String>,
    }

    struct FakeOwners {
        state: Mutex<FakeState>,
    }

    impl FakeOwners {
        fn fixture() -> Arc<Self> {
            let mut permissions = BTreeMap::new();
            permissions.insert(OLD.to_owned(), permission(OLD, None, 0));
            permissions.insert(
                FOREGROUND.to_owned(),
                permission(FOREGROUND, Some(BACKGROUND), 0),
            );
            permissions.insert(
                BACKGROUND.to_owned(),
                permission(BACKGROUND, None, PERMISSION_INFO_FLAG_HARD_RESTRICTED),
            );
            permissions.insert(ALERT.to_owned(), permission(ALERT, None, 0));
            permissions.insert(CROSS_PROFILE.to_owned(), permission(CROSS_PROFILE, None, 0));
            Arc::new(Self {
                state: Mutex::new(FakeState {
                    package: RolePackageSnapshot {
                        package_name: PACKAGE.to_owned(),
                        uid: UID,
                        target_sdk_version: 34,
                        requested_permissions: vec![
                            OLD.to_owned(),
                            FOREGROUND.to_owned(),
                            BACKGROUND.to_owned(),
                            ALERT.to_owned(),
                            CROSS_PROFILE.to_owned(),
                        ],
                        factory_requested_permissions: Some(vec![
                            OLD.to_owned(),
                            FOREGROUND.to_owned(),
                            BACKGROUND.to_owned(),
                        ]),
                        system: true,
                        updated_system_app: true,
                        enabled: true,
                        instant_app: false,
                        declares_non_dynamic_shared_library: false,
                    },
                    components: vec![RoleComponentSnapshot {
                        package_name: PACKAGE.to_owned(),
                        class_name: "com.example.role.SensorActivity".to_owned(),
                        uid: UID,
                        target_sdk_version: 34,
                        component_flags: 0x20,
                        permission: Some("android.permission.BIND_SENSOR".to_owned()),
                        boolean_meta_data: BTreeMap::from([
                            ("required".to_owned(), Some(true)),
                            ("wrong_type".to_owned(), None),
                        ]),
                        exported: true,
                        direct_boot_aware: false,
                        priority: 0,
                        handles_all_web_data: false,
                    }],
                    permissions,
                    relations: vec![RolePermissionRelation {
                        foreground_permission: FOREGROUND.to_owned(),
                        background_permission: BACKGROUND.to_owned(),
                    }],
                    splits: vec![RoleSplitPermission {
                        split_permission: OLD.to_owned(),
                        new_permissions: vec![FOREGROUND.to_owned(), BACKGROUND.to_owned()],
                        target_sdk: 35,
                    }],
                    permission_ops: BTreeMap::from([
                        (FOREGROUND.to_owned(), SENSOR_OP.to_owned()),
                        (ALERT.to_owned(), ALERT_OP.to_owned()),
                        (CROSS_PROFILE.to_owned(), CROSS_PROFILE_OP.to_owned()),
                    ]),
                    ops: BTreeMap::from([
                        (
                            SENSOR_OP.to_owned(),
                            FakeOp {
                                default_mode: 3,
                                uid_mode: None,
                                package_mode: None,
                            },
                        ),
                        (
                            ALERT_OP.to_owned(),
                            FakeOp {
                                default_mode: 3,
                                uid_mode: None,
                                package_mode: None,
                            },
                        ),
                        (
                            CROSS_PROFILE_OP.to_owned(),
                            FakeOp {
                                default_mode: 3,
                                uid_mode: None,
                                package_mode: None,
                            },
                        ),
                    ]),
                    calls: Vec::new(),
                }),
            })
        }

        fn lock(&self) -> MutexGuard<'_, FakeState> {
            self.state.lock().unwrap()
        }

        fn executor(self: &Arc<Self>) -> RolePrivilegeExecutor {
            RolePrivilegeExecutor::new(
                Arc::clone(self) as Arc<dyn PackageOwnerClient>,
                Arc::clone(self) as Arc<dyn PermissionOwnerClient>,
                Arc::clone(self) as Arc<dyn AppOpsOwnerClient>,
            )
        }
    }

    impl PackageOwnerClient for FakeOwners {
        fn role_package_snapshot(
            &self,
            user_id: u32,
            package_name: &str,
        ) -> Result<Option<RolePackageSnapshot>, String> {
            let state = self.lock();
            Ok((user_id == 0 && package_name == PACKAGE).then(|| state.package.clone()))
        }

        fn query_role_components(
            &self,
            query: &RoleComponentQuery,
        ) -> Result<Vec<RoleComponentSnapshot>, String> {
            let mut state = self.lock();
            state.calls.push(format!(
                "component_query:{:?}:{:#x}",
                query.kind, query.flags
            ));
            Ok(state
                .components
                .iter()
                .filter(|component| {
                    query
                        .package_name
                        .as_ref()
                        .map_or(true, |package| package == &component.package_name)
                })
                .cloned()
                .collect())
        }
    }

    impl PermissionOwnerClient for FakeOwners {
        fn role_permission_snapshot(
            &self,
            user_id: u32,
            package_name: &str,
            permission_names: &[String],
        ) -> Result<Vec<RolePermissionSnapshot>, String> {
            if user_id != 0 || package_name != PACKAGE {
                return Ok(Vec::new());
            }
            let state = self.lock();
            Ok(permission_names
                .iter()
                .filter_map(|name| state.permissions.get(name).cloned())
                .collect())
        }

        fn role_permission_relations(&self) -> Result<Vec<RolePermissionRelation>, String> {
            Ok(self.lock().relations.clone())
        }

        fn role_split_permissions(&self) -> Result<Vec<RoleSplitPermission>, String> {
            Ok(self.lock().splits.clone())
        }

        fn grant_role_permission(
            &self,
            _user_id: u32,
            _package_name: &str,
            permission_name: &str,
        ) -> Result<bool, String> {
            let mut state = self.lock();
            state.calls.push(format!("grant:{permission_name}"));
            let permission = state.permissions.get_mut(permission_name).unwrap();
            let changed = !permission.granted;
            permission.granted = true;
            Ok(changed)
        }

        fn revoke_role_permission(
            &self,
            _user_id: u32,
            _package_name: &str,
            permission_name: &str,
        ) -> Result<bool, String> {
            let mut state = self.lock();
            state.calls.push(format!("revoke:{permission_name}"));
            let permission = state.permissions.get_mut(permission_name).unwrap();
            let changed = permission.granted;
            permission.granted = false;
            Ok(changed)
        }

        fn update_role_permission_flags(
            &self,
            _user_id: u32,
            _package_name: &str,
            permission_name: &str,
            flag_mask: u32,
            flag_values: u32,
        ) -> Result<bool, String> {
            let mut state = self.lock();
            state.calls.push(format!(
                "flags:{permission_name}:{flag_mask:#x}:{flag_values:#x}"
            ));
            let permission = state.permissions.get_mut(permission_name).unwrap();
            let old_flags = permission.flags;
            permission.flags = (permission.flags & !flag_mask) | (flag_values & flag_mask);
            Ok(permission.flags != old_flags)
        }

        fn set_role_system_restriction_exempt(
            &self,
            _user_id: u32,
            _package_name: &str,
            permission_name: &str,
            exempt: bool,
        ) -> Result<bool, String> {
            let mut state = self.lock();
            state
                .calls
                .push(format!("system_exempt:{permission_name}:{exempt}"));
            let permission = state.permissions.get_mut(permission_name).unwrap();
            let old_flags = permission.flags;
            if exempt {
                permission.flags |= FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT;
            } else {
                permission.flags &= !FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT;
            }
            Ok(permission.flags != old_flags)
        }
    }

    impl AppOpsOwnerClient for FakeOwners {
        fn role_app_op_for_permission(
            &self,
            _uid: u32,
            _package_name: &str,
            permission_name: &str,
        ) -> Result<Option<RoleAppOpSnapshot>, String> {
            let state = self.lock();
            let Some(op_name) = state.permission_ops.get(permission_name) else {
                return Ok(None);
            };
            Ok(state.ops.get(op_name).map(|op| RoleAppOpSnapshot {
                op_name: op_name.clone(),
                raw_mode: op.raw_mode(),
                default_mode: op.default_mode,
            }))
        }

        fn role_app_op(
            &self,
            _uid: u32,
            _package_name: &str,
            op_name: &str,
        ) -> Result<Option<RoleAppOpSnapshot>, String> {
            let state = self.lock();
            Ok(state.ops.get(op_name).map(|op| RoleAppOpSnapshot {
                op_name: op_name.to_owned(),
                raw_mode: op.raw_mode(),
                default_mode: op.default_mode,
            }))
        }

        fn set_role_uid_mode(
            &self,
            _uid: u32,
            _package_name: &str,
            op_name: &str,
            mode: i32,
        ) -> Result<bool, String> {
            let mut state = self.lock();
            state.calls.push(format!("uid_mode:{op_name}:{mode}"));
            let op = state.ops.get_mut(op_name).unwrap();
            let changed = op.raw_mode() != mode;
            op.uid_mode = (mode != op.default_mode).then_some(mode);
            Ok(changed)
        }

        fn set_role_package_mode(
            &self,
            _uid: u32,
            _package_name: &str,
            op_name: &str,
            mode: i32,
        ) -> Result<bool, String> {
            let mut state = self.lock();
            state.calls.push(format!("package_mode:{op_name}:{mode}"));
            let op = state.ops.get_mut(op_name).unwrap();
            if op.raw_mode() == mode {
                return Ok(false);
            }
            op.package_mode = (mode != op.default_mode).then_some(mode);
            // The owner facade intentionally reports the pre-call raw-mode difference even when a
            // UID override masks an already-default package layer.
            Ok(true)
        }
    }

    fn permission(
        name: &str,
        background_permission: Option<&str>,
        definition_flags: u32,
    ) -> RolePermissionSnapshot {
        RolePermissionSnapshot {
            name: name.to_owned(),
            background_permission: background_permission.map(str::to_owned),
            protection_level: PROTECTION_DANGEROUS,
            definition_flags,
            granted: false,
            flags: 0,
        }
    }

    fn call_index(calls: &[String], expected: &str) -> usize {
        calls.iter().position(|call| call == expected).unwrap()
    }

    fn role_with_required_component(required: RequiredComponent) -> RoleDefinition {
        RoleDefinition {
            name: "android.app.role.TEST".to_owned(),
            allow_bypassing_qualification: false,
            behavior: None,
            default_holders_resource_name: None,
            description_resource: None,
            exclusive: true,
            fall_back_to_default_holder: false,
            label_resource: None,
            max_sdk_version: 10_000,
            min_sdk_version: 1,
            override_user_when_granting: false,
            request_description_resource: None,
            request_title_resource: None,
            requestable: true,
            search_keywords_resource: None,
            short_label_resource: None,
            show_none: false,
            statik: false,
            system_only: false,
            visible: true,
            required_components: vec![required],
            permissions: Vec::new(),
            app_op_permissions: Vec::new(),
            app_ops: Vec::new(),
            preferred_activities: Vec::new(),
            ui_behavior_name: None,
        }
    }

    #[test]
    fn qualification_uses_package_resolver_flags_permission_and_boolean_metadata() {
        let owners = FakeOwners::fixture();
        let required = RequiredComponent {
            kind: RequiredComponentKind::Activity,
            intent_filter: native_role_controller_model::IntentFilterData {
                action: "android.intent.action.TEST".to_owned(),
                categories: vec!["android.intent.category.TEST".to_owned()],
                data_scheme: Some("test".to_owned()),
                data_type: None,
            },
            min_target_sdk_version: 1,
            flags: 0x20,
            permission: Some("android.permission.BIND_SENSOR".to_owned()),
            query_flags: 0x2,
            meta_data: vec![
                native_role_controller_model::RequiredMetaData {
                    name: "required".to_owned(),
                    value: true,
                    prohibited: false,
                },
                native_role_controller_model::RequiredMetaData {
                    name: "wrong_type".to_owned(),
                    value: true,
                    prohibited: true,
                },
            ],
        };
        let role = role_with_required_component(required);
        assert!(owners
            .executor()
            .is_package_qualified_by_components(&role, 0, PACKAGE, false, false)
            .unwrap());
        {
            let state = owners.lock();
            let query = state
                .calls
                .iter()
                .find(|call| call.starts_with("component_query:"))
                .unwrap();
            let expected_flags = 0x2
                | GET_META_DATA
                | MATCH_DEFAULT_ONLY
                | MATCH_DIRECT_BOOT_AWARE
                | MATCH_DIRECT_BOOT_UNAWARE;
            assert!(query.ends_with(&format!("{expected_flags:#x}")));
        }

        owners
            .lock()
            .components
            .first_mut()
            .unwrap()
            .boolean_meta_data
            .insert("required".to_owned(), Some(false));
        assert!(!owners
            .executor()
            .is_package_qualified_by_components(&role, 0, PACKAGE, false, false)
            .unwrap());
    }

    #[test]
    fn split_grant_orders_foreground_before_background_and_whitelists_first() {
        let owners = FakeOwners::fixture();
        let changed = owners
            .executor()
            .grant_permissions(0, PACKAGE, &[OLD.to_owned()], false, false)
            .unwrap();
        assert!(changed);

        let state = owners.lock();
        for name in [OLD, FOREGROUND, BACKGROUND] {
            let permission = state.permissions.get(name).unwrap();
            assert!(permission.granted, "{name}");
            assert_ne!(permission.flags & FLAG_PERMISSION_GRANTED_BY_ROLE, 0);
        }
        assert_ne!(
            state.permissions[BACKGROUND].flags & FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT,
            0
        );
        assert_eq!(state.ops[SENSOR_OP].raw_mode(), APP_OP_MODE_ALLOWED);
        assert!(
            call_index(&state.calls, &format!("grant:{FOREGROUND}"))
                < call_index(&state.calls, &format!("grant:{BACKGROUND}"))
        );
        assert!(
            call_index(&state.calls, &format!("system_exempt:{BACKGROUND}:true"))
                < call_index(&state.calls, &format!("grant:{BACKGROUND}"))
        );
        assert!(
            call_index(
                &state.calls,
                &format!("uid_mode:{SENSOR_OP}:{APP_OP_MODE_FOREGROUND}")
            ) < call_index(
                &state.calls,
                &format!("uid_mode:{SENSOR_OP}:{APP_OP_MODE_ALLOWED}")
            )
        );
    }

    #[test]
    fn revoke_orders_background_first_downgrades_then_resets_foreground_app_op() {
        let owners = FakeOwners::fixture();
        owners
            .executor()
            .grant_permissions(0, PACKAGE, &[OLD.to_owned()], false, false)
            .unwrap();
        owners.lock().calls.clear();

        let changed = owners
            .executor()
            .revoke_permissions(
                0,
                PACKAGE,
                &[FOREGROUND.to_owned(), BACKGROUND.to_owned()],
                false,
            )
            .unwrap();
        assert!(changed);

        let state = owners.lock();
        assert!(!state.permissions[BACKGROUND].granted);
        assert!(!state.permissions[FOREGROUND].granted);
        assert_eq!(state.ops[SENSOR_OP].raw_mode(), 3);
        assert_eq!(
            state.permissions[BACKGROUND].flags & FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT,
            0
        );
        assert!(
            call_index(&state.calls, &format!("revoke:{BACKGROUND}"))
                < call_index(&state.calls, &format!("revoke:{FOREGROUND}"))
        );
        assert!(
            call_index(
                &state.calls,
                &format!("uid_mode:{SENSOR_OP}:{APP_OP_MODE_FOREGROUND}")
            ) < call_index(&state.calls, &format!("revoke:{FOREGROUND}"))
        );
        assert!(state
            .calls
            .contains(&format!("system_exempt:{BACKGROUND}:false")));
    }

    #[test]
    fn app_op_permissions_use_exact_package_and_cross_profile_topology() {
        let owners = FakeOwners::fixture();
        let executor = owners.executor();
        assert!(executor
            .grant_app_op_permission(0, PACKAGE, ALERT, false)
            .unwrap());
        {
            let state = owners.lock();
            assert_eq!(state.ops[ALERT_OP].package_mode, Some(APP_OP_MODE_ALLOWED));
            assert_eq!(state.ops[ALERT_OP].uid_mode, None);
            assert_ne!(
                state.permissions[ALERT].flags & FLAG_PERMISSION_GRANTED_BY_ROLE,
                0
            );
        }
        assert!(executor
            .revoke_app_op_permission(0, PACKAGE, ALERT)
            .unwrap());

        assert!(executor
            .grant_app_op_permission(0, PACKAGE, CROSS_PROFILE, false)
            .unwrap());
        let state = owners.lock();
        assert_eq!(
            state.ops[CROSS_PROFILE_OP].uid_mode,
            Some(APP_OP_MODE_ALLOWED)
        );
        assert_eq!(state.ops[CROSS_PROFILE_OP].package_mode, None);
        assert!(state
            .calls
            .contains(&format!("uid_mode:{CROSS_PROFILE_OP}:0")));
        assert!(state
            .calls
            .contains(&format!("package_mode:{CROSS_PROFILE_OP}:3")));
    }

    #[test]
    fn fixed_revoked_permission_is_not_granted_or_marked_role_owned() {
        let owners = FakeOwners::fixture();
        owners.lock().permissions.get_mut(FOREGROUND).unwrap().flags = FLAG_PERMISSION_USER_SET;
        let changed = owners
            .executor()
            .grant_permissions(0, PACKAGE, &[FOREGROUND.to_owned()], true, false)
            .unwrap();
        assert!(!changed);
        let state = owners.lock();
        assert!(!state.permissions[FOREGROUND].granted);
        assert_eq!(
            state.permissions[FOREGROUND].flags,
            FLAG_PERMISSION_USER_SET
        );
        assert!(!state
            .calls
            .iter()
            .any(|call| call == &format!("grant:{FOREGROUND}")));
    }

    #[test]
    fn android_permission_set_uses_signed_java_hash_and_stable_collision_order() {
        // "Aa" and "BB" have the same Java String hash.
        let names = vec![
            "z".to_owned(),
            "Aa".to_owned(),
            "BB".to_owned(),
            "a".to_owned(),
        ];
        let set = AndroidPermissionSet::from_names(&names);
        assert_eq!(set.as_slice(), ["a", "z", "Aa", "BB"]);
    }
}
