// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The selected original LauncherApps reads. Binder identity is cleared only at the original
//! method's try/finally, not by a common transaction wrapper. PMS owns all Package values.

#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::LauncherAppsAuthority;
use crate::native_launcher_apps_owner::model::*;
use native_binder_process::{BinderCallingIdentity, BinderTransactionContext};

const DIRECT_BOOT: u32 = MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE;

impl LauncherAppsAuthority {
    pub(crate) fn read_shortcut_host_permission(&self, caller: CallerIdentity,
        package: Option<&[u16]>) -> Result<bool, LauncherAppsError> {
        let package = self.verify_calling_package_utf16(&caller, package)?;
        self.dependencies.shortcut.has_shortcut_host_permission(&caller, &package)
    }

    pub(crate) fn read_shortcuts(&self, caller: CallerIdentity, package: Option<&[u16]>,
        query: &native_launcher_apps_aidl::aidl::com::android::server::pm::nativelauncherapps::
            NativeShortcutQuery::NativeShortcutQuery, target: i32) -> Result<Vec<
        native_shortcut_service_aidl::aidl::com::android::server::pm::nativeshortcut::NativeShortcutInfo::NativeShortcutInfo>,
        LauncherAppsError> {
        let package = self.verify_calling_package_utf16(&caller, package)?;
        if !self.dependencies.shortcut.has_shortcut_host_permission(&caller, &package)? {
            return Err(LauncherAppsError::Original(native_framework::native_throwable_sdk::security_message(
                Some(&"Caller can't access shortcut information".to_utf16_vec()))));
        }
        if !self.can_access_profile(&caller, target as u32, "Cannot get shortcuts")? { return Ok(Vec::new()); }
        // Preserve original validation after profile access. Only the actual
        // default query selectors 2/6/11 are selected, not arbitrary mutations.
        if query.shortcutIds.is_some() && query.packageName.is_none() {
            return Err(LauncherAppsError::Original(native_framework::native_throwable_sdk::illegal_argument_message(
                Some(&"To query by shortcut ID, package name must also be set".to_utf16_vec()))));
        }
        if query.locusIds.is_some() && query.packageName.is_none() {
            return Err(LauncherAppsError::Original(native_framework::native_throwable_sdk::illegal_argument_message(
                Some(&"To query by locus ID, package name must also be set".to_utf16_vec()))));
        }
        if query.queryFlags as u32 & (1 << 11) != 0 {
            self.verify_calling_package_utf16(&caller, Some(&package.to_utf16_vec()))?;
            if !self.dependencies.permission.has_access_shortcuts(&caller)? {
                return Err(LauncherAppsError::Original(native_framework::native_throwable_sdk::security_message(
                    Some(&"Caller can't access shortcut information".to_utf16_vec()))));
            }
        }
        if query.changedSince != 0 || query.packageName.is_some() || query.shortcutIds.is_some()
            || query.locusIds.is_some() || query.activity.is_some() || !matches!(query.queryFlags, 2 | 6 | 11) {
            return Err(LauncherAppsError::Dependency("NativeBoundary: unselected Shortcut query constraints are not paired".into()));
        }
        self.dependencies.shortcut.get_shortcuts_original(&caller, &package, caller.user_id(), target as u32, None,
            query.queryFlags as u32)
    }

    pub(crate) fn register_package_installer_callback_original(self: &std::sync::Arc<Self>,
        caller: CallerIdentity, calling_package: Option<&[u16]>,
        callback: &binder::Strong<LauncherInstallerCallback>) -> Result<(), LauncherAppsError> {
        self.verify_calling_package_utf16(&caller, calling_package)?;
        let calling_user = caller.user_id();
        // The original lambda captures LauncherAppsImpl itself. Keep that exact outer
        // authority through predicate invocation and the callback cookie's release RETURN.
        let owner = self.clone();
        self.dependencies.installer.register_package_installer_callback_original(callback,
            std::sync::Arc::new(move |event_user| owner.is_enabled_profile_of_original(
                calling_user, event_user as u32, "shouldReceiveEvent")))
    }

    pub(crate) fn read_all_sessions(&self, caller: CallerIdentity,
        calling_package: Option<&[u16]>) -> Result<Vec<LauncherSessionRead>, LauncherAppsError> {
        self.verify_calling_package_utf16(&caller, calling_package)?;
        let users = self.dependencies.user.enabled_profile_ids(caller.user_id())?;
        let caller_uid = BinderTransactionContext::capture().calling_uid();
        let mut sessions = Vec::new();
        {
            let _identity = BinderCallingIdentity::clear();
            for user in users {
                sessions.extend(self.dependencies.installer.launcher_sessions(user as i32)?);
            }
        } // restore the app caller before the original removeIf/Computer.canQueryPackage calls.
        let mut filtered = Vec::with_capacity(sessions.len());
        for session in sessions {
            if caller_uid == session.installerUid as u32
                || self.dependencies.package.launcher_can_query_package(caller_uid,
                    session.appPackageName.as_ref().map(|name| name.to_utf16_vec())
                        .as_deref())? {
                filtered.push(session);
            }
        }
        Ok(filtered)
    }

    pub(crate) fn read_launcher_activities(&self, caller: CallerIdentity,
        package: Option<&[u16]>, user: i32) -> Result<Option<Vec<LauncherActivityRead>>, LauncherAppsError> {
        let activities = self.read_query_for_user(&caller, "android.intent.action.MAIN",
            Some("android.intent.category.LAUNCHER"), package, user, "Cannot retrieve activities")?;
        // Settings.Global.getInt is evaluated even when profile access returned null.
        if !self.dependencies.settings.show_hidden_launcher_icon_apps_enabled()? {
            return Ok(activities);
        }
        let Some(mut result) = activities else { return Ok(None); };
        let caller_uid = BinderTransactionContext::capture().calling_uid();
        let _identity = BinderCallingIdentity::clear();
        let managed = self.dependencies.user.user_info_managed_profile(user)?
            .ok_or_else(|| LauncherAppsError::Original(
                native_framework::native_throwable_sdk::null_pointer_message(None)))?;
        if managed
            || self.dependencies.device_policy.device_owner_exists()? {
            return Ok(Some(result));
        }
        if let Some(package) = package {
            if !result.is_empty() { return Ok(Some(result)); }
            let app = self.dependencies.package.launcher_application_info(caller_uid,
                Some(package), 0, user)?;
            if self.read_should_show_synthetic(user, app.as_ref())? {
                if let Some(info) = self.read_hidden_activity(package, caller_uid, user)? {
                    result.push(info);
                }
            }
            return Ok(Some(result));
        }
        let visible = result.iter().map(|activity| activity.component.packageName.clone())
            .collect::<std::collections::HashSet<_>>();
        for app in self.dependencies.package.launcher_installed_applications(caller_uid, 0, user)? {
            if visible.contains(&app.packageName) || !self.read_should_show_synthetic(user, Some(&app))? {
                continue;
            }
            if let Some(info) = self.read_hidden_activity(&app.packageName, caller_uid, user)? {
                result.push(info);
            }
        }
        Ok(Some(result))
    }

    fn read_should_show_synthetic(&self, user: i32, app: Option<&LauncherApplicationRead>)
        -> Result<bool, LauncherAppsError> {
        let Some(app) = app else { return Ok(false); };
        if app.systemApp || app.updatedSystemApp { return Ok(false); }
        for profile in self.dependencies.user.profiles(user as u32)? {
            if profile.managed_profile && self.dependencies.device_policy.profile_owner_package(profile.user_id)?
                .map(|package| package.to_utf16_vec()).as_ref()
                == Some(&app.packageName) { return Ok(false); }
        }
        if !self.dependencies.package.launcher_package_requests_permissions(&app.packageName)? {
            return Ok(false);
        }
        // These two Binder identity reads occur INSIDE getLauncherActivities' cleared identity
        // region in the original hasDefaultEnableLauncherActivity; they are not app caller IDs.
        let transaction = BinderTransactionContext::capture();
        let rows = self.dependencies.package.launcher_activity_infos(transaction.calling_uid(),
            "android.intent.action.MAIN", Some("android.intent.category.LAUNCHER"),
            Some(&app.packageName), None, MATCH_DISABLED_COMPONENTS,
            (transaction.calling_uid() / PER_USER_RANGE) as i32)?;
        Ok(rows.iter().any(|activity| activity.enabled))
    }

    fn read_hidden_activity(&self, package: &[u16], caller_uid: u32, user: i32)
        -> Result<Option<LauncherActivityRead>, LauncherAppsError> {
        let component = LauncherComponentRead { packageName: package.to_vec(),
            className: "android.app.AppDetailsActivity".to_utf16_vec() };
        self.read_query_intent(caller_uid, "", None, None, Some(&component), user)
            .map(|rows| rows.into_iter().next())
    }

    fn read_query_for_user(&self, caller: &CallerIdentity, action: &str, category: Option<&str>,
        package: Option<&[u16]>, user: i32, message: &str)
        -> Result<Option<Vec<LauncherActivityRead>>, LauncherAppsError> {
        if !self.can_access_profile(caller, user as u32, message)? { return Ok(None); }
        let caller_uid = BinderTransactionContext::capture().calling_uid();
        let _identity = BinderCallingIdentity::clear();
        self.read_query_intent(caller_uid, action, category, package, None, user).map(Some)
    }

    fn read_query_intent(&self, caller_uid: u32, action: &str, category: Option<&str>,
        package: Option<&[u16]>, component: Option<&LauncherComponentRead>, user: i32)
        -> Result<Vec<LauncherActivityRead>, LauncherAppsError> {
        let rows = self.dependencies.package.launcher_activity_infos(caller_uid, action, category,
            package, component, DIRECT_BOOT, user)?;
        let mut result = Vec::with_capacity(rows.len());
        for mut row in rows {
            // Original getIncrementalStatesInfo is a separate live PMI read for each result.
            // It may legitimately lose the package after the ActivityInfo snapshot.
            let Some(incremental) = self.dependencies.package.launcher_incremental_states_info(
                &row.component.packageName, caller_uid, user)? else { continue; };
            row.incrementalLoading = incremental.loading;
            row.incrementalLoadingProgress = incremental.progress;
            result.push(row);
        }
        Ok(result)
    }

    pub(crate) fn read_resolve_activity(&self, caller: CallerIdentity,
        component: Option<&LauncherComponentRead>, user: i32)
        -> Result<Option<LauncherActivityRead>, LauncherAppsError> {
        if !self.can_access_profile(&caller, user as u32, "Cannot resolve activity")? { return Ok(None); }
        let caller_uid = BinderTransactionContext::capture().calling_uid();
        let _identity = BinderCallingIdentity::clear();
        let Some(mut info) = self.dependencies.package.launcher_activity_info(caller_uid,
            component, DIRECT_BOOT, user)? else { return Ok(None); };
        // Original checks component after PMI.getActivityInfo; nullable input is not rejected
        // by the Binder transport before the User/permission/Computer preamble.
        let Some(component) = component else { return Ok(None); };
        let Some(incremental) = self.dependencies.package.launcher_incremental_states_info(
            &component.packageName, caller_uid, user)? else { return Ok(None); };
        info.incrementalLoading = incremental.loading;
        info.incrementalLoadingProgress = incremental.progress;
        Ok(Some(info))
    }

    pub(crate) fn read_package_enabled(&self, caller: CallerIdentity, package: Option<&[u16]>, user: i32)
        -> Result<bool, LauncherAppsError> {
        if !self.can_access_profile(&caller, user as u32, "Cannot check package")? { return Ok(false); }
        let caller_uid = BinderTransactionContext::capture().calling_uid();
        let _identity = BinderCallingIdentity::clear();
        Ok(self.dependencies.package.launcher_package_enabled(caller_uid, package, DIRECT_BOOT, user)?
            .unwrap_or(false))
    }

    pub(crate) fn read_activity_enabled(&self, caller: CallerIdentity,
        component: Option<&LauncherComponentRead>, user: i32) -> Result<bool, LauncherAppsError> {
        if !self.can_access_profile(&caller, user as u32, "Cannot check component")? { return Ok(false); }
        let caller_uid = BinderTransactionContext::capture().calling_uid();
        match self.dependencies.package.launcher_component_enabled_setting(caller_uid, component, user)? {
            COMPONENT_ENABLED_STATE_ENABLED => return Ok(true),
            COMPONENT_ENABLED_STATE_DISABLED | COMPONENT_ENABLED_STATE_DISABLED_USER
                | COMPONENT_ENABLED_STATE_DISABLED_UNTIL_USED => return Ok(false),
            _ => {},
        }
        let _identity = BinderCallingIdentity::clear();
        Ok(self.dependencies.package.launcher_activity_info(caller_uid, component, DIRECT_BOOT, user)?
            .map_or(false, |info| info.enabled && info.applicationInfo.enabled))
    }

    pub(crate) fn read_application_info(&self, caller: CallerIdentity, package: Option<&[u16]>,
        flags: i32, user: i32) -> Result<Option<LauncherApplicationRead>, LauncherAppsError> {
        if !self.can_access_profile(&caller, user as u32, "Cannot check package")? { return Ok(None); }
        let caller_uid = BinderTransactionContext::capture().calling_uid();
        let _identity = BinderCallingIdentity::clear();
        self.dependencies.package.launcher_application_info(caller_uid, package, i64::from(flags), user)
    }

    pub(crate) fn read_shortcut_config_activities(&self, caller: CallerIdentity,
        package: Option<&[u16]>, user: i32) -> Result<Option<Vec<LauncherActivityRead>>, LauncherAppsError> {
        self.read_query_for_user(&caller, "android.intent.action.CREATE_SHORTCUT", None, package,
            user, "Cannot retrieve activities")
    }
}
