// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original Context's explicit PID/UID Permission checks and selected Settings read.
//! No permission/setting state or alternate resolver is stored by LauncherApps.

use crate::native_launcher_apps_owner::model::*;
use native_framework::native_context_impl::NativeApplicationContext;

/// Same mContext; the caller cookie supplies the original captured PID and complete UID.
pub struct LauncherAppsPermissionAdapter { context: NativeApplicationContext }
impl LauncherAppsPermissionAdapter {
    pub fn new(context: NativeApplicationContext) -> Self { Self { context } }
    fn check(&self, caller: &CallerIdentity, permission: &str) -> Result<bool, LauncherAppsError> {
        self.context.check_permission(Some(permission), caller.pid as i32, caller.uid as i32)
            .map(|result| result == 0).map_err(|original| LauncherAppsError::Original(
                native_framework::native_binder_failure_sdk::status_to_callback_failure(original)))
    }
}
impl LauncherAppsPermissionAccess for LauncherAppsPermissionAdapter {
    fn dump_callback_preflight(&self, caller: &CallerIdentity) -> Result<i32, LauncherAppsError> {
        let package = if caller.pid == std::process::id() { Some(self.context.package_name()) } else { None };
        self.context.check_permission_preflight("android.permission.READ_FRAME_BUFFER", caller.pid as i32,
            caller.uid as i32, package.as_deref()).map_err(|original| LauncherAppsError::Original(
                native_framework::native_binder_failure_sdk::status_to_callback_failure(original)))
    }
    fn dump_callback_name_for_uid(&self, uid: i32) -> Result<Option<String>, LauncherAppsError> {
        let manager = self.context.package_manager().map_err(|original| LauncherAppsError::Original(
            native_framework::native_binder_failure_sdk::status_to_callback_failure(original)))?
            .ok_or_else(|| LauncherAppsError::Original(native_framework::native_throwable_sdk::null_pointer_failure()))?;
        manager.name_for_uid(uid).map_err(|original| LauncherAppsError::Original(
            native_framework::native_binder_failure_sdk::status_to_callback_failure(original)))
    }
    fn has_interact_across_users_full(&self, caller: &CallerIdentity) -> Result<bool, LauncherAppsError> {
        self.check(caller, "android.permission.INTERACT_ACROSS_USERS_FULL")
    }
    fn has_access_shortcuts(&self, caller: &CallerIdentity) -> Result<bool, LauncherAppsError> {
        self.check(caller, "android.permission.ACCESS_SHORTCUTS")
    }
    fn has_start_tasks_from_recents(&self, caller: &CallerIdentity) -> Result<bool, LauncherAppsError> {
        self.check(caller, "android.permission.START_TASKS_FROM_RECENTS")
    }
}

/// The original mContext.getContentResolver evaluation remains at each selected API call.
pub struct LauncherAppsSettingsAdapter { context: NativeApplicationContext }
impl LauncherAppsSettingsAdapter {
    pub fn new(context: NativeApplicationContext) -> Self { Self { context } }
}
impl LauncherAppsSettingsAccess for LauncherAppsSettingsAdapter {
    fn show_hidden_launcher_icon_apps_enabled(&self) -> Result<bool, LauncherAppsError> {
        let resolver = self.context.content_resolver().map_err(|message|
            LauncherAppsError::Original(native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported, message))))?;
        let settings = native_framework::native_content_settings_client::NativeAppContextSettingsClient::new(
            resolver, self.context.user_id() as i32).map_err(|error|
                LauncherAppsError::Original(error.into_callback_failure()))?;
        settings.global_int("show_hidden_launcher_icon_apps_enabled", 1)
            .map(|value| value != 0).map_err(|error| LauncherAppsError::Original(error.into_callback_failure()))
    }
}
