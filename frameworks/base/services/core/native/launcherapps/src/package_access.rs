// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless same-product joins to the real PMS selected reads. Computer selection,
//! permissions, visibility and generated fields remain in Package, never this adapter.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_launcher_apps_owner::model::*;
use crate::native_package_service::launcher_apps_consumer::NativeLauncherAppsPackageAdapter;
use std::sync::Arc;

fn original(error: native_handler_runtime::CallbackFailure) -> LauncherAppsError {
    LauncherAppsError::Original(error)
}
fn failure(error: LauncherAppsError) -> native_handler_runtime::CallbackFailure {
    match error { LauncherAppsError::Original(error) => error,
        error => native_handler_runtime::CallbackFailure::new(error) }
}
fn unselected<T>(entry: &str) -> Result<T, LauncherAppsError> {
    Err(original(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::Unsupported, format!("LauncherApps {entry} path is not paired")))))
}
/// The same PMS authority and MetadataSources, not another Computer or Package database.
pub struct LauncherAppsPackageAdapter(NativeLauncherAppsPackageAdapter, Option<binder::SpIBinder>);
impl LauncherAppsPackageAdapter {
    pub fn new(package: NativeLauncherAppsPackageAdapter, captured_ipm: Option<binder::SpIBinder>) -> Self {
        Self(package, captured_ipm)
    }
}
impl LauncherAppsPackageAccess for LauncherAppsPackageAdapter {
    fn package_uid_utf16(&self, package: Option<&[u16]>, flags: i64, user: i32)
        -> Result<i32, LauncherAppsError> {
        let package = package.map(String::from_utf16).transpose().map_err(|_| LauncherAppsError::Dependency(
            "NativeBoundary: retained IPackageManager UID input has unpaired UTF-16".into()))?;
        let binder = self.1.clone().ok_or_else(|| original(native_framework::native_throwable_sdk::null_pointer_failure()))?;
        let client = native_framework::native_package_client::NativePackageClient::from_original_binder(binder)
            .map_err(|status| original(native_framework::native_binder_failure_sdk::status_to_callback_failure(status)))?;
        client.package_uid_nullable_with_flags(package.as_deref(), flags, user)
            .map_err(|status| original(native_framework::native_binder_failure_sdk::status_to_callback_failure(status)))
    }
    fn launcher_activity_infos(&self, caller: u32, action: &str, category: Option<&str>,
        package: Option<&[u16]>, component: Option<&LauncherComponentRead>, flags: u32, user: i32)
        -> Result<Vec<LauncherActivityRead>, LauncherAppsError> {
        self.0.query_activities(caller as i32, action, category, package, component, flags, user).map_err(original)
    }
    fn launcher_activity_info(&self, caller: u32, component: Option<&LauncherComponentRead>,
        flags: u32, user: i32) -> Result<Option<LauncherActivityRead>, LauncherAppsError> {
        self.0.activity_info(caller as i32, component, flags, user).map_err(original)
    }
    fn launcher_application_info(&self, caller: u32, package: Option<&[u16]>, flags: i64, user: i32)
        -> Result<Option<LauncherApplicationRead>, LauncherAppsError> {
        self.0.application_info(caller as i32, package, flags, user).map_err(original)
    }
    fn launcher_package_enabled(&self, caller: u32, package: Option<&[u16]>, flags: u32, user: i32)
        -> Result<Option<bool>, LauncherAppsError> {
        self.0.package_enabled(caller as i32, package, flags, user).map_err(original)
    }
    fn launcher_component_enabled_setting(&self, caller: u32, component: Option<&LauncherComponentRead>, user: i32)
        -> Result<i32, LauncherAppsError> {
        self.0.component_enabled_setting(caller as i32, component, user).map_err(original)
    }
    fn launcher_incremental_states_info(&self, package: &[u16], caller: u32, user: i32)
        -> Result<Option<LauncherIncrementalStates>, LauncherAppsError> {
        self.0.incremental_states_info(package, caller as i32, user).map(|state| state.map(|state|
            LauncherIncrementalStates { loading: state.loading, progress: state.progress })).map_err(original)
    }
    fn launcher_installed_applications(&self, caller: u32, flags: u32, user: i32)
        -> Result<Vec<LauncherApplicationRead>, LauncherAppsError> {
        self.0.installed_applications(caller as i32, flags, user).map_err(original)
    }
    fn launcher_package_requests_permissions(&self, package: &[u16]) -> Result<bool, LauncherAppsError> {
        self.0.package_requests_permissions(package).map_err(original)
    }
    fn launcher_can_query_package(&self, caller: u32, package: Option<&[u16]>) -> Result<bool, LauncherAppsError> {
        self.0.can_query_package(caller as i32, package).map_err(original)
    }
    fn is_package_visible(&self, caller: u32, package: &str, user: u32, filter_uninstalled: bool)
        -> Result<bool, LauncherAppsError> {
        self.0.is_package_visible(caller as i32, package, user as i32, filter_uninstalled).map_err(original)
    }
    fn package_uid(&self, package: &str, user: u32) -> Result<Option<u32>, LauncherAppsError> {
        self.0.package_uid(Some(&package.to_utf16_vec()), 0, user as i32)
            .map(|uid| (uid != -1).then_some(uid as u32)).map_err(original)
    }
    fn for_each_installed_package(&self, user: i32,
        action: &mut dyn FnMut(&[u16]) -> Result<(), LauncherAppsError>) -> Result<(), LauncherAppsError> {
        self.0.for_each_installed_package(user, &mut |name| action(name).map_err(failure)).map_err(original)
    }
    fn register_loading_progress_listener(&self, package: &str, user: u32,
        _listener: Arc<dyn LoadingProgressListener>) -> Result<(), LauncherAppsError> {
        if self.0.loading_progress_registration_rejected(package, user as i32).map_err(original)? {
            return Ok(()); // The original LauncherApps call ignores PMI's false result.
        }
        // No actual IncrementalManager adapter exists yet. Do not claim NoManager, false or
        // successful registration when this real PackageSetting selects the positive branch.
        unselected("positive installed Incremental loading-progress registration")
    }

    // These legacy generic Native requests are not any of the seven selected original reads.
    // Do not fabricate partial Info/Bundle values or expand advanced APIs from trait membership.
    fn verify_calling_package(&self, _: &CallerIdentity, _: &str) -> Result<(), LauncherAppsError> {
        unselected("legacy generic calling-package verification")
    }
    fn query_activities(&self, _: u32, _: &IntentSpec, _: u32, _: u32) -> Result<Vec<ActivityInfo>, LauncherAppsError> {
        unselected("legacy generic intent query")
    }
    fn activity_info(&self, _: u32, _: &ComponentName, _: u32, _: u32) -> Result<Option<ActivityInfo>, LauncherAppsError> {
        unselected("legacy generic ActivityInfo query")
    }
    fn application_info(&self, _: u32, _: &str, _: u32, _: u32) -> Result<Option<ApplicationInfo>, LauncherAppsError> {
        unselected("legacy generic ApplicationInfo query")
    }
    fn installed_applications(&self, _: u32, _: u32) -> Result<Vec<ApplicationInfo>, LauncherAppsError> {
        unselected("legacy generic installed-applications query")
    }
    fn component_enabled_setting(&self, _: u32, _: &ComponentName, _: u32) -> Result<i32, LauncherAppsError> {
        unselected("legacy generic component setting")
    }
    fn distracting_restrictions(&self, _: &str, _: u32) -> Result<u32, LauncherAppsError> {
        unselected("distracting-restrictions query")
    }
    fn suspended_launcher_extras(&self, _: &str, _: u32) -> Result<Option<LauncherExtras>, LauncherAppsError> {
        unselected("suspended launcher Bundle query")
    }
}
