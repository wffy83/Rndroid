// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LauncherApps' lazy same-PIS reference. Bulk reads do not decode saved icons or invent
//! SessionInfo values; they transport the original generateInfoForCaller(false) records.

#[cfg(target_os = "android")]
use native_framework::native_package_installer_client;

use crate::native_launcher_apps_owner::model::*;
use native_package_installer_client::NativePackageInstallerClient;
use crate::native_package_installer::PackageInstallerCallbackTarget;
use std::sync::{Arc, Mutex};

fn original(status: binder::Status) -> LauncherAppsError {
    LauncherAppsError::Original(native_framework::native_binder_failure_sdk::status_to_callback_failure(status))
}
fn unselected<T>(entry: &str) -> Result<T, LauncherAppsError> {
    Err(LauncherAppsError::Original(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported, format!("LauncherApps {entry} path is not paired")))))
}

pub struct LauncherAppsInstallerAdapter {
    callback_target: PackageInstallerCallbackTarget,
    installer: Mutex<Option<InstallerService>>,
}
#[derive(Clone)]
struct InstallerService { client: NativePackageInstallerClient, callback_target: PackageInstallerCallbackTarget }
impl LauncherAppsInstallerAdapter {
    pub fn new(callback_target: PackageInstallerCallbackTarget) -> Self {
        Self { callback_target, installer: Mutex::new(None) }
    }
    fn service(&self) -> Result<Option<InstallerService>, LauncherAppsError> {
        if let Some(service) = self.installer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            return Ok(Some(service));
        }
        let candidate = (|| {
            let package = native_framework::native_framework_service_manager::get_service_original("package")
                .map_err(LauncherAppsError::Original)?.ok_or_else(|| LauncherAppsError::Original(
                    native_framework::native_throwable_sdk::null_pointer_message(None)))?;
            let package = native_framework::native_package_client::NativePackageClient::from_original_binder(package)
                .map_err(original)?;
            package.get_package_installer().map_err(original)?.map(|binder| {
                let callback_target = self.callback_target.cast_original(&binder)
                    .map_err(LauncherAppsError::Original)?;
                let client = NativePackageInstallerClient::from_binder(binder).map_err(original)?;
                Ok(InstallerService { client, callback_target })
            }).transpose()
        })();
        let candidate = match candidate {
            Ok(Some(candidate)) => candidate,
            Ok(None) => return Ok(None),
            Err(LauncherAppsError::Original(failure)) if native_framework::native_binder_failure_sdk::
                is_remote_callback_failure(&failure) => {
                let cause = native_framework::native_throwable_sdk::retained_cause(&failure)
                    .ok_or_else(|| LauncherAppsError::Original(failure.clone()))?;
                unsafe { native_framework::native_log_wtf::wtf_exception(
                    native_framework::native_log_output::SYSTEM, "LauncherAppsService",
                    "Error gettig IPackageInstaller", cause) }.map_err(|error|
                        LauncherAppsError::Original(error.into_callback_failure()))?;
                return Ok(None);
            },
            Err(error) => return Err(error),
        };
        let service = self.installer.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert_with(|| candidate.clone()).clone();
        // Any competing candidate retires outside storage lock, after the same original owner
        // reference is published. There is no failed-call reconnect or Binder replacement.
        drop(candidate);
        Ok(Some(service))
    }
}
impl LauncherAppsInstallerAccess for LauncherAppsInstallerAdapter {
    fn launcher_sessions(&self, user: i32) -> Result<Vec<LauncherSessionRead>, LauncherAppsError> {
        self.service()?.ok_or_else(|| LauncherAppsError::Original(
            native_framework::native_throwable_sdk::null_pointer_message(None)))?
            .client.all_sessions(user).map_err(original)
    }
    fn register_package_installer_callback_original(&self,
        callback: &binder::Strong<LauncherInstallerCallback>,
        user_check: Arc<dyn Fn(i32) -> Result<bool, LauncherAppsError> + Send + Sync>)
        -> Result<(), LauncherAppsError> {
        let installer = self.service()?.ok_or_else(|| LauncherAppsError::Original(
            native_framework::native_throwable_sdk::null_pointer_message(None)))?;
        installer.callback_target.register_callback(callback, Arc::new(move |user| {
            user_check(user).map_err(|error| match error {
                LauncherAppsError::Original(original) => original,
                error => native_handler_runtime::CallbackFailure::new(error),
            })
        })).map_err(LauncherAppsError::Original)
    }
    fn all_sessions_as_system(&self, _: u32) -> Result<Vec<SessionInfo>, LauncherAppsError> {
        unselected("legacy generic installer-list projection")
    }
    fn register_launcher_callback(&self, _: CallerIdentity, _: Arc<dyn Fn(u32) -> bool + Send + Sync>,
        _: Arc<dyn InstallerSessionListener>) -> Result<Arc<dyn InstallerSessionSubscription>, LauncherAppsError> {
        unselected("installer session callback")
    }
}
