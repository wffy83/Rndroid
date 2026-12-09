// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherApps constructor fields, retaining the Context's actual cached managers.
//! No User or DevicePolicy state is copied into the service adapters.

#[cfg(native_services_image)]
use crate::native_user_manager_internal as native_user_manager_internal_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_launcher_apps_owner::model::*;
use native_framework::native_context_impl::{NativeApplicationContext,
    NativeContextUserManager, NativeContextDevicePolicyManager};
use native_user_manager_internal_client::UserManagerInternal;
use std::sync::{Arc, Mutex};

fn original(status: binder::Status) -> LauncherAppsError {
    LauncherAppsError::Original(
        native_framework::native_binder_failure_sdk::status_to_callback_failure(status))
}
fn null() -> LauncherAppsError {
    LauncherAppsError::Original(native_framework::native_throwable_sdk::null_pointer_message(None))
}

/// Same mUm and required mUserManagerInternal, captured at the original constructor slots.
pub struct LauncherAppsUserAdapter {
    manager: Option<Arc<NativeContextUserManager>>,
    internal: UserManagerInternal,
}
impl LauncherAppsUserAdapter {
    pub fn new(manager: Option<NativeContextUserManager>, internal: UserManagerInternal) -> Self {
        Self { manager: manager.map(Arc::new), internal }
    }
    fn manager(&self) -> Result<&NativeContextUserManager, LauncherAppsError> {
        self.manager.as_deref().ok_or_else(null)
    }
}
impl LauncherAppsUserAccess for LauncherAppsUserAdapter {
    fn user_info_managed_profile(&self, user: i32) -> Result<Option<bool>, LauncherAppsError> {
        Ok(self.manager()?.get_user_info(user).map_err(original)?.map(|record| {
            let kind = record.userType.to_utf16_vec();
            unsafe { native_framework::native_user_info::native_user_info_is_managed_profile(
                kind.as_ptr(), kind.len()) }
        }))
    }
    fn is_profile_accessible_signed(&self, calling: i32, target: i32, message: &str,
        throw_security_exception: bool) -> Result<bool, LauncherAppsError> {
        self.internal.is_profile_accessible(calling, target, message, throw_security_exception)
            .map_err(LauncherAppsError::Original)
    }
    fn is_calling_user_a_profile(&self, user: u32) -> Result<bool, LauncherAppsError> {
        Ok(self.manager()?.get_user_info(user as i32).map_err(original)?
            .map_or(false, |record| native_framework::native_user_info::is_profile_flags(record.flags)))
    }
    fn is_profile_accessible(&self, calling: u32, target: u32, message: &str,
        throw_security_exception: bool) -> Result<bool, LauncherAppsError> {
        self.is_profile_accessible_signed(calling as i32, target as i32, message,
            throw_security_exception)
    }
    fn system_user_profiles(&self) -> Result<Vec<u32>, LauncherAppsError> {
        self.manager()?.user_profiles().map(|users| users.into_iter().map(|user| user as u32).collect())
            .map_err(original)
    }
    fn enabled_profile_ids(&self, user: u32) -> Result<Vec<u32>, LauncherAppsError> {
        self.manager()?.enabled_profile_ids(user as i32)
            .map(|users| users.into_iter().map(|user| user as u32).collect()).map_err(original)
    }
    fn profiles(&self, user: u32) -> Result<Vec<ProfileInfo>, LauncherAppsError> {
        Ok(self.manager()?.profiles(user as i32).map_err(original)?.into_iter().map(|record| {
            let kind = record.userType.to_utf16_vec();
            ProfileInfo { user_id: record.id as u32,
                managed_profile: unsafe { native_framework::native_user_info::
                    native_user_info_is_managed_profile(kind.as_ptr(), kind.len()) },
                enabled: native_framework::native_user_info::is_enabled_flags(record.flags) }
        }).collect())
    }
}

/// Original nullable final mDpm. The lock protects constructor publication only; it is never
/// held across a Context fetch, Binder query or Throwable release.
pub struct LauncherAppsDevicePolicyAdapter {
    context: NativeApplicationContext,
    manager: Mutex<Option<Arc<NativeContextDevicePolicyManager>>>,
}
impl LauncherAppsDevicePolicyAdapter {
    /// Does not perform getSystemService ahead of the original constructor statement.
    pub fn new(context: NativeApplicationContext) -> Self {
        Self { context, manager: Mutex::new(None) }
    }
    fn manager(&self) -> Result<Arc<NativeContextDevicePolicyManager>, LauncherAppsError> {
        self.manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(null)
    }
}
impl LauncherAppsDevicePolicyAccess for LauncherAppsDevicePolicyAdapter {
    fn finish_constructor_context_lookup(&self) -> Result<(), LauncherAppsError> {
        let manager = self.context.device_policy_manager().map_err(original)?.map(Arc::new);
        *self.manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = manager;
        Ok(())
    }
    fn device_owner_exists(&self) -> Result<bool, LauncherAppsError> {
        Ok(self.manager()?.device_owner_component_on_any_user().map_err(original)?.is_some())
    }
    fn profile_owner_package(&self, user: u32) -> Result<Option<String>, LauncherAppsError> {
        Ok(self.manager()?.profile_owner_component_as_user(user as i32).map_err(original)?
            .map(|component| component.packageName))
    }
    fn launcher_shortcut_overrides(&self) -> Result<std::collections::BTreeMap<String, String>, LauncherAppsError> {
        // Separate unselected getLauncherShortcutOverrides API, not either selected owner read.
        Err(LauncherAppsError::Original(native_framework::native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "LauncherApps getLauncherShortcutOverrides DevicePolicy path is not paired"))))
    }
}
