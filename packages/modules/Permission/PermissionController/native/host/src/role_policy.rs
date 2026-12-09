// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RoleController's original role behavior hooks in the PermissionController image.
use native_application_client::Application;
use native_context_sdk::Context;
use native_intent_sdk::Intent;
use native_permission_controller_role::{
    authority::{RoleManagerOwner, RolePolicyEnvironment},
    binder_clients::{NativeRoleManagerOwnerClient, NativeRolePackageClient},
    PackageOwnerClient, RoleComponentQuery, RolePackageSnapshot, RolePrivilegeExecutor,
};
use native_role_controller_model::{RequiredComponentKind, RoleBehavior, RoleDefinition};
use native_shared_preferences_client::NativeSharedPreferences;
use std::collections::BTreeSet;
use std::sync::Arc;

const PER_USER_RANGE: u32 = 100_000;
const SHELL_APP_ID: u32 = 2_000;
const PERMISSION_FLAG_ROLE: u32 = 0x0400_0000;
const PERMISSION_SLIPPERY_TOUCHES: &str = "android.permission.ALLOW_SLIPPERY_TOUCHES";
const PERMISSION_SYSTEM_ALERT_WINDOW: &str = "android.permission.SYSTEM_ALERT_WINDOW";
const HOME_AUTOMOTIVE_PERMISSIONS: &[&str] = &[
    "android.permission.READ_CALL_LOG",
    "android.permission.WRITE_CALL_LOG",
    "android.permission.READ_CONTACTS",
];
const BROWSER_SYSTEM_PERMISSIONS: &[&str] = &[
    "android.permission.ACCESS_COARSE_LOCATION",
    "android.permission.ACCESS_FINE_LOCATION",
];

pub(super) struct RolePolicy {
    application: Application,
    privileges: Arc<RolePrivilegeExecutor>,
    packages: Arc<NativeRolePackageClient>,
    role_manager: Arc<NativeRoleManagerOwnerClient>,
}

impl RolePolicy {
    pub(super) fn new(
        application: Application,
        privileges: Arc<RolePrivilegeExecutor>,
        packages: Arc<NativeRolePackageClient>,
        role_manager: Arc<NativeRoleManagerOwnerClient>,
    ) -> Self {
        Self {
            application,
            privileges,
            packages,
            role_manager,
        }
    }

    fn user_context(&self, user: u32) -> Result<Context, String> {
        let application = self
            .application
            .application_context()?
            .ok_or_else(|| "RoleController Application Context is null".to_owned())?;
        let context = Context::from_borrowed(application.as_abi());
        if context.user_id() == user {
            return Ok(context);
        }
        let user = i32::try_from(user).map_err(|error| error.to_string())?;
        context.create_context_as_user(user, 0).map_err(|error| error.to_string())
    }

    fn protected_preferences(&self, user: u32) -> Result<NativeSharedPreferences, String> {
        // The DE Context uses ContextImpl's original package/file preference cache.
        self.user_context(user)?
            .create_device_protected_storage_context()
            .map_err(|error| error.to_string())?
            .shared_preferences(&"preferences".encode_utf16().collect::<Vec<_>>(), 0)
            .map_err(|error| error.to_string())
    }

    fn fallback_home(&self, role: &RoleDefinition, user: u32) -> Result<Option<String>, String> {
        let required = role.required_components.first()
            .ok_or_else(|| "HOME role has no required activity".to_owned())?;
        let candidates = self.packages.query_default_activities(user, &required.intent_filter)?;
        if candidates.is_empty() {
            return Ok(None);
        }
        let settings = self.resolve_settings_package(user)?;
        let mut package = None;
        let mut priority = i32::MIN;
        for candidate in candidates {
            // Settings' temporary HOME must leave the user eligible for a normal launcher.
            if settings.as_deref() == Some(candidate.package_name.as_str()) {
                continue;
            }
            if candidate.priority > priority {
                package = Some(candidate.package_name);
                priority = candidate.priority;
            } else if candidate.priority == priority {
                package = None;
            }
        }
        Ok(package)
    }

    fn resolve_settings_package(&self, user: u32) -> Result<Option<String>, String> {
        let context = self.user_context(user)?;
        let manager = context.package_manager().map_err(|error| error.to_string())?
            .ok_or_else(|| "RoleController PackageManager is null".to_owned())?;
        let action: Vec<_> = "android.settings.SETTINGS".encode_utf16().collect();
        let intent = Intent::new_action(Some(&action)).map_err(|error| error.to_string())?;
        let activity = manager.resolve_activity_info(Some(&intent),
            i64::from(NativeRolePackageClient::DEFAULT_ACTIVITY_QUERY_FLAGS))
            .map_err(|error| error.to_string())?;
        activity.map(|activity| {
            let package = activity.package_name().map_err(|error| error.to_string())?;
            String::from_utf16(&package).map_err(|error| error.to_string())
        }).transpose()
    }

    fn qualifying_browsers(
        &self,
        user: u32,
        package: Option<&str>,
        system_only: bool,
    ) -> Result<BTreeSet<String>, String> {
        const MATCH_ALL: u32 = 0x0002_0000;
        const MATCH_SYSTEM_ONLY: u32 = 0x0010_0000;
        let mut flags = NativeRolePackageClient::DEFAULT_ACTIVITY_QUERY_FLAGS | MATCH_ALL;
        if system_only {
            flags |= MATCH_SYSTEM_ONLY;
        }
        let activities = self.packages.query_role_components(&RoleComponentQuery {
            kind: RequiredComponentKind::Activity,
            action: "android.intent.action.VIEW".to_owned(),
            categories: vec!["android.intent.category.BROWSABLE".to_owned()],
            data_scheme: Some("http".to_owned()),
            data_type: None,
            package_name: package.map(str::to_owned),
            flags,
            user_id: user,
        })?;
        Ok(activities.into_iter()
            .filter(|activity| activity.exported && activity.handles_all_web_data)
            .map(|activity| activity.package_name)
            .collect())
    }

    fn fallback_browser(&self, role: &RoleDefinition, user: u32) -> Result<Option<String>, String> {
        let candidates = self.qualifying_browsers(user, None, false)?;
        if candidates.len() == 1 {
            return Ok(candidates.into_iter().next());
        }
        let system_candidates = self.qualifying_browsers(user, None, true)?;
        if system_candidates.len() == 1 {
            return Ok(system_candidates.into_iter().next());
        }
        let defaults = super::application_role_default_holders(&self.application, role)
            .map_err(|error| error.to_string())?;
        Ok(defaults.and_then(|defaults| defaults.into_iter().next()))
    }

    fn has_feature(&self, feature: &str) -> Result<bool, String> {
        self.application
            .has_system_feature(Some(feature), 0)
            .map_err(|error| error.to_string())
    }

    fn change_permissions(
        &self,
        user: u32,
        package: &str,
        names: &[&str],
        override_disabled_system_package: bool,
        grant: bool,
    ) -> Result<(), String> {
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        if grant {
            self.privileges.grant_permissions(
                user,
                package,
                &names,
                override_disabled_system_package,
                false,
            )
        } else {
            self.privileges
                .revoke_permissions(user, package, &names, false)
        }
        .map(|_| ())
        .map_err(|error| error.to_string())
    }

    fn change_home_privileges(&self, user: u32, package: &str, grant: bool) -> Result<(), String> {
        if self.has_feature("android.hardware.type.automotive")? {
            self.change_permissions(user, package, HOME_AUTOMOTIVE_PERMISSIONS, true, grant)?;
        }
        let permission = self
            .privileges
            .permission_snapshot(user, package, PERMISSION_SLIPPERY_TOUCHES)
            .map_err(|error| error.to_string())?;
        if permission
            .is_some_and(|permission| permission.protection_level & PERMISSION_FLAG_ROLE != 0)
        {
            self.change_permissions(user, package, &[PERMISSION_SLIPPERY_TOUCHES], true, grant)?;
        }
        Ok(())
    }

    fn change_system_ui_privileges(
        &self,
        user: u32,
        package: &str,
        grant: bool,
    ) -> Result<(), String> {
        if !self.has_feature("android.hardware.type.watch")? {
            return Ok(());
        }
        if grant {
            self.privileges.grant_app_op_permission(
                user,
                package,
                PERMISSION_SYSTEM_ALERT_WINDOW,
                true,
            )
        } else {
            self.privileges
                .revoke_app_op_permission(user, package, PERMISSION_SYSTEM_ALERT_WINDOW)
        }
        .map(|_| ())
        .map_err(|error| error.to_string())
    }

    fn change_behavior_privileges(
        &self,
        role: &RoleDefinition,
        user: u32,
        package: &str,
        grant: bool,
    ) -> Result<(), String> {
        match role.behavior {
            Some(RoleBehavior::Home) => self.change_home_privileges(user, package, grant),
            Some(RoleBehavior::SystemUi) => self.change_system_ui_privileges(user, package, grant),
            Some(RoleBehavior::Browser) => {
                if self
                    .application
                    .application_info_system_app(package)
                    .map_err(|error| error.to_string())?
                    .unwrap_or(false)
                {
                    self.change_permissions(
                        user,
                        package,
                        BROWSER_SYSTEM_PERMISSIONS,
                        false,
                        grant,
                    )?;
                }
                Ok(())
            }
            Some(
                RoleBehavior::Dialer
                | RoleBehavior::Sms
                | RoleBehavior::CompanionDeviceAppStreaming
                | RoleBehavior::CompanionDeviceComputer
                | RoleBehavior::CompanionDeviceGlasses
                | RoleBehavior::CompanionDeviceWatch,
            ) => Err(unpaired(role, if grant { "grant" } else { "revoke" })),
            // Assistant is explicitly empty. The remaining behaviors inherit the base hook.
            _ => Ok(()),
        }
    }
}

fn unpaired(role: &RoleDefinition, operation: &str) -> String {
    format!(
        "RoleController {} {operation} requires its original owner operation",
        role.name
    )
}

fn none_selected_key(role: &RoleDefinition) -> String {
    format!("is_none_role_holder_selected:{}", role.name)
}

impl RolePolicyEnvironment for RolePolicy {
    fn behavior_allows_bypassing_qualification(
        &self,
        role: &RoleDefinition,
        _user: u32,
    ) -> Result<Option<bool>, String> {
        match role.behavior {
            Some(RoleBehavior::DevicePolicyManagement) => Err(unpaired(
                role,
                "DevicePolicyManager.shouldAllowBypassingDevicePolicyManagementRoleQualification",
            )),
            _ => Ok(None),
        }
    }

    fn behavior_package_qualification(
        &self,
        role: &RoleDefinition,
        user: u32,
        package: &RolePackageSnapshot,
    ) -> Result<Option<bool>, String> {
        match role.behavior {
            Some(RoleBehavior::SystemShell) => {
                Ok(Some(package.uid % PER_USER_RANGE == SHELL_APP_ID))
            }
            Some(RoleBehavior::Browser) => self.qualifying_browsers(
                user, Some(&package.package_name), false).map(|packages| Some(!packages.is_empty())),
            Some(RoleBehavior::Assistant) => Err(unpaired(role, "isPackageQualified")),
            _ => Ok(None),
        }
    }

    fn default_holders(&self, role: &RoleDefinition, user: u32) -> Result<Vec<String>, String> {
        match role.behavior {
            Some(RoleBehavior::DocumentManager) => {
                let qualified = self.privileges.qualifying_packages_by_components(role, user)
                    .map_err(|error| error.to_string())?;
                if qualified.len() == 1 {
                    return Ok(qualified);
                }
                native_log_output::error(native_log_output::MAIN, "DocumentManagerRoleBehavior",
                    &format!("There should be exactly one documenter; found {}: matches={qualified:?}",
                        qualified.len()));
                Ok(Vec::new())
            }
            _ => Ok(Vec::new()),
        }
    }

    fn fallback_holder(&self, role: &RoleDefinition, user: u32) -> Result<Option<String>, String> {
        let prefs = self.protected_preferences(user)?;
        if prefs
            .get_boolean(&none_selected_key(role), false)
            .map_err(|error| error.to_string())?
        {
            return Ok(None);
        }
        if role.fall_back_to_default_holder {
            let holders = super::application_role_default_holders(&self.application, role)
                .map_err(|error| error.to_string())?;
            let holders = match holders {
                Some(holders) => holders,
                None => self.default_holders(role, user)?,
            };
            return Ok(holders.into_iter().next());
        }
        match role.behavior {
            Some(RoleBehavior::Home) => self.fallback_home(role, user),
            Some(RoleBehavior::Browser) => self.fallback_browser(role, user),
            Some(RoleBehavior::Emergency | RoleBehavior::Sms) => {
                Err(unpaired(role, "getFallbackHolder"))
            }
            _ => Ok(None),
        }
    }

    fn set_fallback_enabled(
        &self,
        role: &RoleDefinition,
        user: u32,
        enabled: bool,
    ) -> Result<(), String> {
        let prefs = self.protected_preferences(user)?;
        let editor = prefs.edit().map_err(|error| error.to_string())?;
        let key = none_selected_key(role);
        if enabled {
            editor.remove(&key)
        } else {
            editor.put_boolean(&key, true)
        }
        .and_then(|editor| editor.apply())
        .map_err(|error| error.to_string())
    }

    fn configure_preferred_activities(
        &self,
        role: &RoleDefinition,
        user: u32,
        package: &str,
    ) -> Result<(), String> {
        for preferred in &role.preferred_activities {
            let activity = self.privileges.qualifying_component_for_package(
                user, package, &preferred.activity).map_err(|error| error.to_string())?;
            let Some(activity) = activity else {
                // A package change may remove the activity before RoleController configures it.
                continue;
            };
            for filter in &preferred.intent_filters {
                let candidates = self.packages.query_default_activities(user, filter)?;
                self.packages.replace_preferred_activity(user, filter, &candidates, &activity)?;
            }
        }
        Ok(())
    }

    fn grant_behavior(
        &self,
        role: &RoleDefinition,
        user: u32,
        package: &str,
    ) -> Result<(), String> {
        self.change_behavior_privileges(role, user, package, true)
    }

    fn revoke_behavior(
        &self,
        role: &RoleDefinition,
        user: u32,
        package: &str,
    ) -> Result<(), String> {
        self.change_behavior_privileges(role, user, package, false)
    }

    fn runtime_permissions_supported(&self, user: u32, package: &str) -> Result<bool, String> {
        let snapshot = self
            .privileges
            .package_snapshot(user, package)
            .map_err(|error| error.to_string())?;
        Ok(snapshot.is_some_and(|package| package.target_sdk_version >= 23))
    }

    fn kill_uid(&self, _uid: u32, _reason: &str) -> Result<(), String> {
        Err(
            "RoleController ActivityManager.killUid requires its original Binder operation"
                .to_owned(),
        )
    }

    fn on_role_added(&self, role: &RoleDefinition, user: u32) -> Result<(), String> {
        if role.behavior == Some(RoleBehavior::Assistant)
            && self.packages.is_device_upgrading()?
            && self.role_manager.role_holders(&role.name)?.is_empty()
        {
            self.set_fallback_enabled(role, user, false)?;
        }
        Ok(())
    }

    fn on_holder_changed(&self, _role: &RoleDefinition, _user: u32) -> Result<(), String> {
        // No API-34 concrete RoleBehavior overrides this base hook.
        Ok(())
    }

    fn application_is_visible(
        &self,
        role: &RoleDefinition,
        user: u32,
        package: &RolePackageSnapshot,
    ) -> Result<bool, String> {
        if role.ui_behavior_name.as_deref() == Some("HomeRoleUiBehavior") {
            return Ok(self.resolve_settings_package(user)?.as_deref()
                != Some(package.package_name.as_str()));
        }
        Ok(true)
    }
}
