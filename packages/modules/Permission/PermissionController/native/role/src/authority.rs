// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Mechanical Native translation of `RoleControllerServiceImpl`.
//!
//! This authority runs on `RoleControllerService`'s existing worker for mutations and on the
//! incoming Binder thread for visibility queries. Package, Permission, AppOps, RoleManager,
//! resources, behavior hooks, ActivityManager, and fallback persistence remain in their owners.

use super::{
    package_is_minimally_qualified, RolePackageSnapshot, RolePrivilegeError, RolePrivilegeExecutor,
    API_LEVEL,
};
use crate::service::RoleControllerOperations;
use native_role_controller_model::{RoleDefinition, RoleDefinitions};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

const ALLOWED_MANAGE_HOLDER_FLAGS: i32 = 1;

/// RoleManager operations called only from the PermissionController authority.
pub trait RoleManagerOwner: Send + Sync + 'static {
    fn is_role_available(&self, role_name: &str) -> Result<bool, String>;
    fn set_role_names_from_controller(&self, role_names: &[String]) -> Result<(), String>;
    fn role_holders(&self, role_name: &str) -> Result<Vec<String>, String>;
    fn add_role_holder_from_controller(
        &self,
        role_name: &str,
        package_name: &str,
    ) -> Result<bool, String>;
    fn remove_role_holder_from_controller(
        &self,
        role_name: &str,
        package_name: &str,
    ) -> Result<bool, String>;
    fn held_roles_from_controller(&self, package_name: &str) -> Result<Vec<String>, String>;
    fn is_bypassing_role_qualification(&self) -> Result<bool, String>;
}

/// RoleUiBehaviorUtils' field/default short circuit shared by Application and controller.
/// The concrete UI behavior still owns its resource queries and failures.
pub fn role_ui_is_visible<E>(role: &RoleDefinition,
    behavior: impl FnOnce() -> Result<bool, E>) -> Result<bool, E> {
    let Some(name) = role.ui_behavior_name.as_deref() else { return Ok(role.visible); };
    if !matches!(name,
        "AssistantRoleUiBehavior" | "BrowserRoleUiBehavior" | "DialerRoleUiBehavior"
        | "EmergencyRoleUiBehavior" | "HomeRoleUiBehavior" | "SmsRoleUiBehavior") {
        native_log_output::error(native_log_output::MAIN, "RoleUiBehaviorUtils", &format!(
            "Unable to instantiate UI behavior: com.android.permissioncontroller.role.ui.behavior.{name}"));
        return Ok(role.visible);
    }
    if !role.visible { return Ok(false); }
    behavior()
}

/// PermissionController-owned resource, behavior, UI, fallback, and process hooks.
///
/// Each implementation mechanically dispatches the concrete `RoleBehavior`; this interface does
/// not own or cache Package/Permission/AppOps/ActivityManager state.
pub trait RolePolicyEnvironment: Send + Sync + 'static {
    fn behavior_allows_bypassing_qualification(
        &self,
        role: &RoleDefinition,
        user_id: u32,
    ) -> Result<Option<bool>, String>;
    fn behavior_package_qualification(
        &self,
        role: &RoleDefinition,
        user_id: u32,
        package: &RolePackageSnapshot,
    ) -> Result<Option<bool>, String>;
    fn default_holders(&self, role: &RoleDefinition, user_id: u32) -> Result<Vec<String>, String>;
    fn fallback_holder(
        &self,
        role: &RoleDefinition,
        user_id: u32,
    ) -> Result<Option<String>, String>;
    fn set_fallback_enabled(
        &self,
        role: &RoleDefinition,
        user_id: u32,
        enabled: bool,
    ) -> Result<(), String>;
    fn configure_preferred_activities(
        &self,
        role: &RoleDefinition,
        user_id: u32,
        package_name: &str,
    ) -> Result<(), String>;
    fn grant_behavior(
        &self,
        role: &RoleDefinition,
        user_id: u32,
        package_name: &str,
    ) -> Result<(), String>;
    fn revoke_behavior(
        &self,
        role: &RoleDefinition,
        user_id: u32,
        package_name: &str,
    ) -> Result<(), String>;
    fn runtime_permissions_supported(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<bool, String>;
    fn kill_uid(&self, uid: u32, reason: &str) -> Result<(), String>;
    fn on_role_added(&self, role: &RoleDefinition, user_id: u32) -> Result<(), String>;
    fn on_holder_changed(&self, role: &RoleDefinition, user_id: u32) -> Result<(), String>;
    fn application_is_visible(
        &self,
        role: &RoleDefinition,
        user_id: u32,
        package: &RolePackageSnapshot,
    ) -> Result<bool, String>;
}

/// PC UI utility bound to the real caller Context, not an external policy attachment.
pub type RoleVisibility = dyn Fn(&RoleDefinition) -> Result<bool, String> + Send + Sync;
/// Original concrete availability override bound to the caller's actual Context.
pub type RoleAvailability = dyn Fn(&RoleDefinition) -> Result<bool, String> + Send + Sync;
/// Original Role.getDefaultHolders with this service's actual Application Context.
pub type RoleDefaultHolders = dyn Fn(&RoleDefinition) -> Result<Vec<String>, String> + Send + Sync;
/// Role's reads from the one original Application Context, supplied by the image's owner.
pub struct RoleContextQueries {
    pub visibility: Arc<RoleVisibility>,
    pub availability: Arc<RoleAvailability>,
    pub default_holders: Arc<RoleDefaultHolders>,
}

/// Fail-closed diagnostic retained when an owner call prevents one controller operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoleControllerDiagnostic {
    pub operation: &'static str,
    pub message: String,
}

/// Native `RoleControllerServiceImpl` authority for one PermissionController user process.
pub struct RoleControllerAuthority {
    user_id: u32,
    definitions: Arc<RoleDefinitions>,
    role_manager: Arc<dyn RoleManagerOwner>,
    privileges: Arc<RolePrivilegeExecutor>,
    policy: Arc<dyn RolePolicyEnvironment>,
    context: RoleContextQueries,
    diagnostics: Mutex<Vec<RoleControllerDiagnostic>>,
}

impl RoleControllerAuthority {
    pub fn new(
        user_id: u32,
        definitions: Arc<RoleDefinitions>,
        role_manager: Arc<dyn RoleManagerOwner>,
        privileges: Arc<RolePrivilegeExecutor>,
        policy: Arc<dyn RolePolicyEnvironment>,
        context: RoleContextQueries,
    ) -> Self {
        Self {
            user_id,
            definitions,
            role_manager,
            privileges,
            policy,
            context,
            diagnostics: Mutex::new(Vec::new()),
        }
    }

    pub fn drain_diagnostics(&self) -> Vec<RoleControllerDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.diagnostics))
    }

    fn finish(&self, operation: &'static str, result: Result<bool, ControllerError>) -> bool {
        match result {
            Ok(successful) => successful,
            Err(error) => {
                let message = error.to_string();
                native_log_output::error(native_log_output::MAIN, "RoleControllerServiceImpl",
                    &format!("{operation}: {message}"));
                lock_unpoisoned(&self.diagnostics).push(RoleControllerDiagnostic {
                    operation,
                    message,
                });
                false
            }
        }
    }

    fn grant_default_roles_internal(&self) -> Result<bool, ControllerError> {
        let mut roles = Vec::new();
        let mut role_names = Vec::new();
        let mut added_role_names = Vec::new();
        for role in self.definitions.roles() {
            if !self.is_available(role)? {
                continue;
            }
            roles.push(role);
            role_names.push(role.name.clone());
            if !owner("Role", self.role_manager.is_role_available(&role.name))? {
                added_role_names.push(role.name.clone());
            }
        }
        owner(
            "Role",
            self.role_manager
                .set_role_names_from_controller(&role_names),
        )?;

        for role_name in &added_role_names {
            let role = self.definitions.role(role_name).ok_or_else(|| {
                ControllerError::InvalidState(format!(
                    "newly available role {role_name:?} disappeared"
                ))
            })?;
            if role.behavior.is_some() {
                policy("onRoleAdded", self.policy.on_role_added(role, self.user_id))?;
            }
        }

        for role in roles {
            let mut current_holders = self.holders(role)?;
            for package_name in current_holders.clone() {
                if self.is_package_qualified(role, &package_name)? {
                    let _ = self.add_holder_internal(role, &package_name, false, false, true)?;
                } else {
                    let _ = self.remove_holder_internal(role, &package_name, false)?;
                }
            }

            current_holders = self.holders(role)?;
            if current_holders.is_empty() || role.statik {
                let mut packages_to_add = if added_role_names.contains(&role.name) || role.statik {
                    self.default_holders(role)?
                } else {
                    Vec::new()
                };
                if packages_to_add.is_empty() {
                    if let Some(fallback) = policy(
                        "getFallbackHolder",
                        self.policy.fallback_holder(role, self.user_id),
                    )? {
                        packages_to_add.push(fallback);
                    }
                }
                for package_name in packages_to_add {
                    if current_holders.contains(&package_name) {
                        continue;
                    }
                    if !self.is_package_qualified(role, &package_name)? {
                        continue;
                    }
                    let _ = self.add_holder_internal(
                        role,
                        &package_name,
                        false,
                        role.override_user_when_granting,
                        false,
                    )?;
                }
            }

            current_holders = self.holders(role)?;
            if role.exclusive && current_holders.len() > 1 {
                for package_name in current_holders.into_iter().skip(1) {
                    let _ = self.remove_holder_internal(role, &package_name, false)?;
                }
            }
        }
        Ok(true)
    }

    fn add_role_holder_internal(
        &self,
        role_name: &str,
        package_name: &str,
        flags: i32,
    ) -> Result<bool, ControllerError> {
        if !flags_valid(flags) {
            return Ok(false);
        }
        let Some(role) = self.definitions.role(role_name) else {
            return Ok(false);
        };
        if !self.is_available(role)? || !self.is_package_qualified(role, package_name)? {
            return Ok(false);
        }

        let mut already_added = false;
        if role.exclusive {
            for current_package in self.holders(role)? {
                if current_package == package_name {
                    already_added = true;
                    continue;
                }
                if !self.remove_holder_internal(role, &current_package, false)? {
                    return Ok(false);
                }
            }
        }

        let dont_kill_app = flags & ALLOWED_MANAGE_HOLDER_FLAGS != 0;
        if !self.add_holder_internal(
            role,
            package_name,
            dont_kill_app,
            role.override_user_when_granting,
            already_added,
        )? {
            return Ok(false);
        }
        policy(
            "onHolderAdded",
            self.policy.set_fallback_enabled(role, self.user_id, true),
        )?;
        if role.behavior.is_some() {
            policy(
                "onHolderChanged",
                self.policy.on_holder_changed(role, self.user_id),
            )?;
        }
        Ok(true)
    }

    fn remove_role_holder_internal(
        &self,
        role_name: &str,
        package_name: &str,
        flags: i32,
    ) -> Result<bool, ControllerError> {
        if !flags_valid(flags) {
            return Ok(false);
        }
        let Some(role) = self.definitions.role(role_name) else {
            return Ok(false);
        };
        if !self.is_available(role)? {
            return Ok(false);
        }
        let dont_kill_app = flags & ALLOWED_MANAGE_HOLDER_FLAGS != 0;
        if !self.remove_holder_internal(role, package_name, dont_kill_app)? {
            return Ok(false);
        }
        if !self.add_fallback_holder_maybe(role)? {
            return Ok(false);
        }
        if role.behavior.is_some() {
            policy(
                "onHolderChanged",
                self.policy.on_holder_changed(role, self.user_id),
            )?;
        }
        Ok(true)
    }

    fn clear_role_holders_internal(
        &self,
        role_name: &str,
        flags: i32,
    ) -> Result<bool, ControllerError> {
        if !flags_valid(flags) {
            return Ok(false);
        }
        let Some(role) = self.definitions.role(role_name) else {
            return Ok(false);
        };
        if !self.is_available(role)? {
            return Ok(false);
        }
        let dont_kill_app = flags & ALLOWED_MANAGE_HOLDER_FLAGS != 0;
        let mut cleared = true;
        for package_name in self.holders(role)? {
            if !self.remove_holder_internal(role, &package_name, dont_kill_app)? {
                cleared = false;
            }
        }
        if !cleared || !self.add_fallback_holder_maybe(role)? {
            return Ok(false);
        }
        if role.behavior.is_some() {
            policy(
                "onHolderChanged",
                self.policy.on_holder_changed(role, self.user_id),
            )?;
        }
        Ok(true)
    }

    fn is_application_visible_internal(
        &self,
        role_name: &str,
        package_name: &str,
    ) -> Result<bool, ControllerError> {
        let Some(role) = self.definitions.role(role_name) else {
            return Ok(false);
        };
        if !self.is_available(role)? || !self.is_package_qualified(role, package_name)? {
            return Ok(false);
        }
        let Some(package) = self.package_snapshot(package_name)? else {
            return Ok(false);
        };
        policy(
            "isApplicationVisibleAsUser",
            self.policy
                .application_is_visible(role, self.user_id, &package),
        )
    }

    fn is_role_visible_internal(&self, role_name: &str) -> Result<bool, ControllerError> {
        let Some(role) = self.definitions.role(role_name) else {
            return Ok(false);
        };
        if !self.is_available(role)? {
            return Ok(false);
        }
        policy("isVisibleAsUser", (self.context.visibility)(role))
    }

    fn is_available(&self, role: &RoleDefinition) -> Result<bool, ControllerError> {
        role.is_available(API_LEVEL, true, |_| {
            policy(
                "isAvailableAsUser",
                (self.context.availability)(role),
            )
        })
    }

    fn is_package_qualified(
        &self,
        role: &RoleDefinition,
        package_name: &str,
    ) -> Result<bool, ControllerError> {
        let allow_bypass = if role.behavior.is_some() {
            policy(
                "shouldAllowBypassingQualification",
                self.policy
                    .behavior_allows_bypassing_qualification(role, self.user_id),
            )?
            .unwrap_or(role.allow_bypassing_qualification)
        } else {
            role.allow_bypassing_qualification
        };
        if allow_bypass && owner("Role", self.role_manager.is_bypassing_role_qualification())? {
            return Ok(true);
        }

        let Some(package) = self.package_snapshot(package_name)? else {
            return Ok(false);
        };
        if !package_is_minimally_qualified(role, &package) {
            return Ok(false);
        }
        if role.behavior.is_some() {
            if let Some(qualified) = policy(
                "isPackageQualified",
                self.policy
                    .behavior_package_qualification(role, self.user_id, &package),
            )? {
                return Ok(qualified);
            }
        }
        for required in &role.required_components {
            if package.target_sdk_version < required.min_target_sdk_version {
                continue;
            }
            if self
                .privileges
                .qualifying_component_for_package(self.user_id, package_name, required)?
                .is_none()
            {
                return Ok(false);
            }
        }
        if role.statik {
            return Ok(self
                .default_holders(role)?
                .iter()
                .any(|holder| holder == package_name));
        }
        Ok(true)
    }

    fn default_holders(&self, role: &RoleDefinition) -> Result<Vec<String>, ControllerError> {
        policy("getDefaultHolders", (self.context.default_holders)(role))
    }

    fn package_snapshot(
        &self,
        package_name: &str,
    ) -> Result<Option<RolePackageSnapshot>, ControllerError> {
        self.privileges
            .package_snapshot(self.user_id, package_name)
            .map_err(ControllerError::Privilege)
    }

    fn holders(&self, role: &RoleDefinition) -> Result<Vec<String>, ControllerError> {
        owner("Role", self.role_manager.role_holders(&role.name))
    }

    fn add_holder_internal(
        &self,
        role: &RoleDefinition,
        package_name: &str,
        dont_kill_app: bool,
        override_user: bool,
        mut added: bool,
    ) -> Result<bool, ControllerError> {
        self.grant(role, package_name, dont_kill_app, override_user)?;
        if !added {
            added = owner(
                "Role",
                self.role_manager
                    .add_role_holder_from_controller(&role.name, package_name),
            )?;
        }
        Ok(added)
    }

    fn remove_holder_internal(
        &self,
        role: &RoleDefinition,
        package_name: &str,
        dont_kill_app: bool,
    ) -> Result<bool, ControllerError> {
        if self.package_snapshot(package_name)?.is_some() {
            self.revoke(role, package_name, dont_kill_app, false)?;
        }
        owner(
            "Role",
            self.role_manager
                .remove_role_holder_from_controller(&role.name, package_name),
        )
    }

    fn grant(
        &self,
        role: &RoleDefinition,
        package_name: &str,
        dont_kill_app: bool,
        override_user: bool,
    ) -> Result<(), ControllerError> {
        let changed = self.privileges.grant_base_privileges(
            role,
            self.user_id,
            package_name,
            override_user,
        )?;
        if !role.preferred_activities.is_empty() {
            policy(
                "configure preferred activity",
                self.policy
                    .configure_preferred_activities(role, self.user_id, package_name),
            )?;
        }
        if role.behavior.is_some() {
            policy(
                "RoleBehavior.grant",
                self.policy.grant_behavior(role, self.user_id, package_name),
            )?;
        }
        if !dont_kill_app
            && changed.permission_or_associated_app_op_changed
            && !policy(
                "isRuntimePermissionsSupported",
                self.policy
                    .runtime_permissions_supported(self.user_id, package_name),
            )?
        {
            let package = self.package_snapshot(package_name)?.ok_or_else(|| {
                ControllerError::InvalidState(format!(
                    "package {package_name:?} disappeared before killUid"
                ))
            })?;
            policy(
                "killUid",
                self.policy
                    .kill_uid(package.uid, "Permission or app op changed"),
            )?;
        }
        Ok(())
    }

    fn revoke(
        &self,
        role: &RoleDefinition,
        package_name: &str,
        dont_kill_app: bool,
        override_system_fixed_permissions: bool,
    ) -> Result<(), ControllerError> {
        let mut other_roles = Vec::new();
        for role_name in owner(
            "Role",
            self.role_manager.held_roles_from_controller(package_name),
        )? {
            if role_name == role.name {
                continue;
            }
            other_roles.push(self.definitions.role(&role_name).ok_or_else(|| {
                ControllerError::InvalidState(format!(
                    "RoleManager returned unknown held role {role_name:?}"
                ))
            })?);
        }
        let changed = self.privileges.revoke_base_privileges(
            role,
            &other_roles,
            self.user_id,
            package_name,
            override_system_fixed_permissions,
        )?;
        if role.behavior.is_some() {
            policy(
                "RoleBehavior.revoke",
                self.policy
                    .revoke_behavior(role, self.user_id, package_name),
            )?;
        }
        if !dont_kill_app && changed.permission_or_associated_app_op_changed {
            let package = self.package_snapshot(package_name)?.ok_or_else(|| {
                ControllerError::InvalidState(format!(
                    "package {package_name:?} disappeared before killUid"
                ))
            })?;
            policy(
                "killUid",
                self.policy
                    .kill_uid(package.uid, "Permission or app op changed"),
            )?;
        }
        Ok(())
    }

    fn add_fallback_holder_maybe(&self, role: &RoleDefinition) -> Result<bool, ControllerError> {
        if !self.holders(role)?.is_empty() {
            return Ok(true);
        }
        let Some(package_name) = policy(
            "getFallbackHolder",
            self.policy.fallback_holder(role, self.user_id),
        )? else {
            return Ok(true);
        };
        if !self.is_package_qualified(role, &package_name)? {
            return Ok(false);
        }
        self.add_holder_internal(
            role,
            &package_name,
            false,
            role.override_user_when_granting,
            false,
        )
    }
}

impl RoleControllerOperations for RoleControllerAuthority {
    fn grant_default_roles(&self) -> bool {
        self.finish("grantDefaultRoles", self.grant_default_roles_internal())
    }

    fn add_role_holder(&self, role_name: &str, package_name: &str, flags: i32) -> bool {
        self.finish(
            "onAddRoleHolder",
            self.add_role_holder_internal(role_name, package_name, flags),
        )
    }

    fn remove_role_holder(&self, role_name: &str, package_name: &str, flags: i32) -> bool {
        self.finish(
            "onRemoveRoleHolder",
            self.remove_role_holder_internal(role_name, package_name, flags),
        )
    }

    fn clear_role_holders(&self, role_name: &str, flags: i32) -> bool {
        self.finish(
            "onClearRoleHolders",
            self.clear_role_holders_internal(role_name, flags),
        )
    }

    fn is_application_qualified_for_role(&self, _role_name: &str, _package_name: &str) -> bool {
        // Android 14's implementation deliberately keeps this deprecated query disabled.
        false
    }

    fn is_application_visible_for_role(&self, role_name: &str, package_name: &str) -> bool {
        self.finish(
            "isApplicationVisibleForRole",
            self.is_application_visible_internal(role_name, package_name),
        )
    }

    fn is_role_visible(&self, role_name: &str) -> bool {
        self.finish("isRoleVisible", self.is_role_visible_internal(role_name))
    }
}

#[derive(Debug)]
enum ControllerError {
    Owner {
        owner: &'static str,
        message: String,
    },
    Policy {
        operation: &'static str,
        message: String,
    },
    Privilege(RolePrivilegeError),
    InvalidState(String),
}

impl fmt::Display for ControllerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Owner { owner, message } => write!(formatter, "{owner} owner failed: {message}"),
            Self::Policy { operation, message } => {
                write!(formatter, "Role policy {operation} failed: {message}")
            }
            Self::Privilege(error) => error.fmt(formatter),
            Self::InvalidState(message) => formatter.write_str(message),
        }
    }
}

impl From<RolePrivilegeError> for ControllerError {
    fn from(error: RolePrivilegeError) -> Self {
        Self::Privilege(error)
    }
}

fn owner<T>(owner: &'static str, result: Result<T, String>) -> Result<T, ControllerError> {
    result.map_err(|message| ControllerError::Owner { owner, message })
}

fn policy<T>(operation: &'static str, result: Result<T, String>) -> Result<T, ControllerError> {
    result.map_err(|message| ControllerError::Policy { operation, message })
}

fn flags_valid(flags: i32) -> bool {
    flags & ALLOWED_MANAGE_HOLDER_FLAGS == flags
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AppOpsOwnerClient, PackageOwnerClient, PermissionOwnerClient, RoleAppOpSnapshot,
        RoleComponentQuery, RoleComponentSnapshot, RolePermissionRelation, RolePermissionSnapshot,
        RoleSplitPermission,
    };

    struct Packages;

    impl PackageOwnerClient for Packages {
        fn role_package_snapshot(
            &self,
            user_id: u32,
            package_name: &str,
        ) -> Result<Option<RolePackageSnapshot>, String> {
            Ok(Some(RolePackageSnapshot {
                package_name: package_name.to_owned(),
                uid: user_id * 100_000 + 10_042,
                target_sdk_version: 34,
                requested_permissions: Vec::new(),
                factory_requested_permissions: None,
                system: true,
                updated_system_app: false,
                enabled: true,
                instant_app: false,
                declares_non_dynamic_shared_library: false,
            }))
        }

        fn query_role_components(
            &self,
            _query: &RoleComponentQuery,
        ) -> Result<Vec<RoleComponentSnapshot>, String> {
            Ok(Vec::new())
        }
    }

    struct Permissions;

    impl PermissionOwnerClient for Permissions {
        fn role_permission_snapshot(
            &self,
            _user_id: u32,
            _package_name: &str,
            _permission_names: &[String],
        ) -> Result<Vec<RolePermissionSnapshot>, String> {
            Ok(Vec::new())
        }

        fn role_permission_relations(&self) -> Result<Vec<RolePermissionRelation>, String> {
            Ok(Vec::new())
        }

        fn role_split_permissions(&self) -> Result<Vec<RoleSplitPermission>, String> {
            Ok(Vec::new())
        }

        fn grant_role_permission(
            &self,
            _user_id: u32,
            _package_name: &str,
            _permission_name: &str,
        ) -> Result<bool, String> {
            Ok(false)
        }

        fn revoke_role_permission(
            &self,
            _user_id: u32,
            _package_name: &str,
            _permission_name: &str,
        ) -> Result<bool, String> {
            Ok(false)
        }

        fn update_role_permission_flags(
            &self,
            _user_id: u32,
            _package_name: &str,
            _permission_name: &str,
            _flag_mask: u32,
            _flag_values: u32,
        ) -> Result<bool, String> {
            Ok(false)
        }

        fn set_role_system_restriction_exempt(
            &self,
            _user_id: u32,
            _package_name: &str,
            _permission_name: &str,
            _exempt: bool,
        ) -> Result<bool, String> {
            Ok(false)
        }
    }

    struct AppOps;

    impl AppOpsOwnerClient for AppOps {
        fn role_app_op_for_permission(
            &self,
            _uid: u32,
            _package_name: &str,
            _permission_name: &str,
        ) -> Result<Option<RoleAppOpSnapshot>, String> {
            Ok(None)
        }

        fn role_app_op(
            &self,
            _uid: u32,
            _package_name: &str,
            _op_name: &str,
        ) -> Result<Option<RoleAppOpSnapshot>, String> {
            Ok(None)
        }

        fn set_role_uid_mode(
            &self,
            _uid: u32,
            _package_name: &str,
            _op_name: &str,
            _mode: i32,
        ) -> Result<bool, String> {
            Ok(false)
        }

        fn set_role_package_mode(
            &self,
            _uid: u32,
            _package_name: &str,
            _op_name: &str,
            _mode: i32,
        ) -> Result<bool, String> {
            Ok(false)
        }
    }

    struct Manager {
        holders: Mutex<Vec<String>>,
        events: Arc<Mutex<Vec<String>>>,
    }

    impl RoleManagerOwner for Manager {
        fn is_role_available(&self, _role_name: &str) -> Result<bool, String> {
            Ok(false)
        }

        fn set_role_names_from_controller(&self, role_names: &[String]) -> Result<(), String> {
            lock_unpoisoned(&self.events).push(format!("roles:{}", role_names.join(",")));
            Ok(())
        }

        fn role_holders(&self, _role_name: &str) -> Result<Vec<String>, String> {
            Ok(lock_unpoisoned(&self.holders).clone())
        }

        fn add_role_holder_from_controller(
            &self,
            _role_name: &str,
            package_name: &str,
        ) -> Result<bool, String> {
            lock_unpoisoned(&self.events).push(format!("add:{package_name}"));
            let mut holders = lock_unpoisoned(&self.holders);
            if !holders.iter().any(|holder| holder == package_name) {
                holders.push(package_name.to_owned());
            }
            Ok(true)
        }

        fn remove_role_holder_from_controller(
            &self,
            _role_name: &str,
            package_name: &str,
        ) -> Result<bool, String> {
            lock_unpoisoned(&self.events).push(format!("remove:{package_name}"));
            lock_unpoisoned(&self.holders).retain(|holder| holder != package_name);
            Ok(true)
        }

        fn held_roles_from_controller(&self, package_name: &str) -> Result<Vec<String>, String> {
            Ok(lock_unpoisoned(&self.holders)
                .iter()
                .any(|holder| holder == package_name)
                .then(|| vec!["test.role".to_owned()])
                .unwrap_or_default())
        }

        fn is_bypassing_role_qualification(&self) -> Result<bool, String> {
            Ok(false)
        }
    }

    struct Policy {
        default_holder: Option<String>,
        events: Arc<Mutex<Vec<String>>>,
    }

    impl RolePolicyEnvironment for Policy {
        fn behavior_allows_bypassing_qualification(
            &self,
            _role: &RoleDefinition,
            _user_id: u32,
        ) -> Result<Option<bool>, String> {
            Ok(None)
        }

        fn behavior_package_qualification(
            &self,
            _role: &RoleDefinition,
            _user_id: u32,
            _package: &RolePackageSnapshot,
        ) -> Result<Option<bool>, String> {
            Ok(None)
        }

        fn default_holders(
            &self,
            _role: &RoleDefinition,
            _user_id: u32,
        ) -> Result<Vec<String>, String> {
            Ok(self.default_holder.iter().cloned().collect())
        }

        fn fallback_holder(
            &self,
            _role: &RoleDefinition,
            _user_id: u32,
        ) -> Result<Option<String>, String> {
            Ok(None)
        }

        fn set_fallback_enabled(
            &self,
            _role: &RoleDefinition,
            _user_id: u32,
            enabled: bool,
        ) -> Result<(), String> {
            lock_unpoisoned(&self.events).push(format!("fallback:{enabled}"));
            Ok(())
        }

        fn configure_preferred_activities(
            &self,
            _role: &RoleDefinition,
            _user_id: u32,
            package_name: &str,
        ) -> Result<(), String> {
            lock_unpoisoned(&self.events).push(format!("preferred:{package_name}"));
            Ok(())
        }

        fn grant_behavior(
            &self,
            _role: &RoleDefinition,
            _user_id: u32,
            package_name: &str,
        ) -> Result<(), String> {
            lock_unpoisoned(&self.events).push(format!("grant:{package_name}"));
            Ok(())
        }

        fn revoke_behavior(
            &self,
            _role: &RoleDefinition,
            _user_id: u32,
            package_name: &str,
        ) -> Result<(), String> {
            lock_unpoisoned(&self.events).push(format!("revoke:{package_name}"));
            Ok(())
        }

        fn runtime_permissions_supported(
            &self,
            _user_id: u32,
            _package_name: &str,
        ) -> Result<bool, String> {
            Ok(true)
        }

        fn kill_uid(&self, _uid: u32, _reason: &str) -> Result<(), String> {
            lock_unpoisoned(&self.events).push("kill".to_owned());
            Ok(())
        }

        fn on_role_added(&self, _role: &RoleDefinition, _user_id: u32) -> Result<(), String> {
            lock_unpoisoned(&self.events).push("role-added".to_owned());
            Ok(())
        }

        fn on_holder_changed(&self, _role: &RoleDefinition, _user_id: u32) -> Result<(), String> {
            lock_unpoisoned(&self.events).push("changed".to_owned());
            Ok(())
        }

        fn application_is_visible(
            &self,
            _role: &RoleDefinition,
            _user_id: u32,
            _package: &RolePackageSnapshot,
        ) -> Result<bool, String> {
            Ok(true)
        }

    }

    fn authority(
        holders: Vec<&str>,
        default_holder: Option<&str>,
    ) -> (
        RoleControllerAuthority,
        Arc<Manager>,
        Arc<Mutex<Vec<String>>>,
    ) {
        let definitions = RoleDefinitions::parse(
            br#"<roles><role name="test.role" visible="false" requestable="false"
                exclusive="true" behavior="BrowserRoleBehavior">
                <preferred-activities>
                    <preferred-activity>
                        <activity>
                            <intent-filter>
                                <action name="android.intent.action.TEST" />
                            </intent-filter>
                        </activity>
                        <intent-filter>
                            <action name="android.intent.action.TEST" />
                        </intent-filter>
                    </preferred-activity>
                </preferred-activities>
            </role></roles>"#
                .as_slice(),
            true,
        )
        .unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let manager = Arc::new(Manager {
            holders: Mutex::new(holders.into_iter().map(str::to_owned).collect()),
            events: Arc::clone(&events),
        });
        let policy = Arc::new(Policy {
            default_holder: default_holder.map(str::to_owned),
            events: Arc::clone(&events),
        });
        let privileges = Arc::new(RolePrivilegeExecutor::new(
            Arc::new(Packages),
            Arc::new(Permissions),
            Arc::new(AppOps),
        ));
        let authority = RoleControllerAuthority::new(
            10,
            Arc::new(definitions),
            manager.clone(),
            privileges,
            policy.clone(),
            RoleContextQueries {
                visibility: Arc::new(|role| role_ui_is_visible(role, || Ok(true))),
                availability: Arc::new(|_| Ok(true)),
                default_holders: Arc::new(move |role| policy.default_holders(role, 10)),
            },
        );
        (authority, manager, events)
    }

    #[test]
    fn exclusive_add_revokes_old_then_grants_and_records_new_holder() {
        let (authority, manager, events) = authority(vec!["old.package"], None);
        assert!(authority.add_role_holder("test.role", "new.package", 0));
        assert_eq!(
            *lock_unpoisoned(&manager.holders),
            vec!["new.package".to_owned()]
        );
        assert_eq!(
            *lock_unpoisoned(&events),
            vec![
                "revoke:old.package",
                "remove:old.package",
                "preferred:new.package",
                "grant:new.package",
                "add:new.package",
                "fallback:true",
                "changed",
            ]
        );
        assert!(authority.drain_diagnostics().is_empty());
    }

    #[test]
    fn first_default_grant_sets_names_runs_added_hook_and_adds_default() {
        let (authority, manager, events) = authority(Vec::new(), Some("default.package"));
        assert!(authority.grant_default_roles());
        assert_eq!(
            *lock_unpoisoned(&manager.holders),
            vec!["default.package".to_owned()]
        );
        assert_eq!(
            *lock_unpoisoned(&events),
            vec![
                "roles:test.role",
                "role-added",
                "preferred:default.package",
                "grant:default.package",
                "add:default.package",
            ]
        );
    }

    #[test]
    fn invalid_flags_and_deprecated_qualification_fail_without_owner_calls() {
        let (mut authority, _manager, events) = authority(Vec::new(), None);
        assert!(!authority.add_role_holder("test.role", "new.package", 2));
        assert!(!authority.is_application_qualified_for_role("test.role", "new.package"));
        assert!(lock_unpoisoned(&events).is_empty());

        authority.definitions = Arc::new(RoleDefinitions::parse(
            br#"<roles><role name="test.role" visible="false" requestable="false" exclusive="true"
                behavior="AssistantRoleBehavior" /></roles>"#.as_slice(), true).unwrap());
        authority.context.availability = Arc::new(|_| Err("User profile query failed".to_owned()));
        assert!(!authority.is_role_visible("test.role"));
        assert!(authority.drain_diagnostics().iter()
            .any(|entry| entry.message.contains("User profile query failed")));

        let mut role = authority.definitions.role("test.role").unwrap().clone();
        role.visible = true;
        assert_eq!(role_ui_is_visible(&role, || Err("unexpected query")), Ok(true));
        role.ui_behavior_name = Some("BrowserRoleUiBehavior".to_owned());
        assert_eq!(role_ui_is_visible(&role, || Err("resource error")), Err("resource error"));
        role.visible = false;
        assert_eq!(role_ui_is_visible(&role, || Err("unexpected query")), Ok(false));
        role.visible = true;
        role.ui_behavior_name = Some("UnknownRoleUiBehavior".to_owned());
        assert_eq!(role_ui_is_visible(&role, || Err("unexpected query")), Ok(true));
    }
}
