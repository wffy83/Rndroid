// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherAppsImpl.registerDumpCallback/unRegisterDumpCallback.
//! Binder death and membership live in the original shared RemoteCallbackList;
//! permission refusal is a warning, not a throw or a fake registration.

use super::LauncherAppsAuthority;
use crate::native_launcher_apps_owner::model::{CallerIdentity, LauncherAppsError};
use binder::Strong;
use native_idump_callback_aidl::aidl::android::window::IDumpCallback::IDumpCallback;
use native_framework::native_log_output;

impl LauncherAppsAuthority {
    pub(crate) fn register_dump_callback(&self, caller: CallerIdentity,
        callback: Option<&Strong<dyn IDumpCallback>>) -> Result<(), LauncherAppsError> {
        if self.dependencies.permission.dump_callback_preflight(&caller)? == 0 {
            let name = self.dependencies.permission.dump_callback_name_for_uid(caller.uid as i32)?;
            let callback = callback.ok_or_else(|| LauncherAppsError::Original(
                native_framework::native_throwable_sdk::null_pointer_failure()))?;
            let cookie = name.map(|name| std::sync::Arc::new(name) as std::sync::Arc<dyn std::any::Any + Send + Sync>);
            let _ = self.dump_callbacks.register_with_cookie(callback.as_binder(), cookie)
                .map_err(|original| LauncherAppsError::Original(
                    native_framework::native_binder_failure_sdk::status_to_callback_failure(original)))?;
        } else {
            native_log_output::warning(native_log_output::MAIN, "LauncherAppsService", "caller lacks permissions to registerDumpCallback");
        }
        Ok(())
    }
    pub(crate) fn unregister_dump_callback(&self, caller: CallerIdentity,
        callback: Option<&Strong<dyn IDumpCallback>>) -> Result<(), LauncherAppsError> {
        if self.dependencies.permission.dump_callback_preflight(&caller)? == 0 {
            let callback = callback.ok_or_else(|| LauncherAppsError::Original(
                native_framework::native_throwable_sdk::null_pointer_failure()))?;
            let _ = self.dump_callbacks.unregister(&callback.as_binder())
                .map_err(|original| LauncherAppsError::Original(
                    native_framework::native_binder_failure_sdk::status_to_callback_failure(original)))?;
        } else {
            native_log_output::warning(native_log_output::MAIN, "LauncherAppsService", "caller lacks permissions to unRegisterDumpCallback");
        }
        Ok(())
    }
}
