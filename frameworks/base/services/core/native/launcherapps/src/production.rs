// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LauncherAppsImpl constructor and SystemService publication. The
//! captured LocalServices are the real original fields, not aggregate readiness.
#[cfg(native_services_image)]
use crate::native_activity_task_manager::ActivityTaskManagerLocalServiceLease;
#[cfg(not(native_services_image))]
type ActivityTaskManagerLocalServiceLease = Arc<LocalService>;
#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[cfg(native_services_image)]
use crate::native_user_manager_internal as native_user_manager_internal_client;
use crate::native_launcher_apps_owner::{*, authority::LauncherAppsAuthorityDependencies};
use native_framework::{native_context_impl::NativeApplicationContext,
    native_handler_runtime::CallbackFailure, native_local_services::LocalService};
use crate::native_system_service::{SystemService, SystemServicePhaseFailure};
use std::sync::Arc;

pub(crate) struct LauncherAppsConstructorRoots {
    // These exact original manager fields remain with the outer authority when
    // a registered non-static inner callback outlives a failed constructor.
    _package: Option<binder::SpIBinder>,
    _usage: Arc<LocalService>,
    _activity: ActivityManagerInternal,
    _activity_task: ActivityTaskManagerLocalServiceLease,
    _package_internal: native_framework::native_package_manager_internal_client::PackageManagerInternal,
}
fn original(error: LauncherAppsError) -> CallbackFailure {
    match error { LauncherAppsError::Original(original) => original,
        error => CallbackFailure::new(error) }
}
fn status(error: binder::Status) -> CallbackFailure {
    native_framework::native_binder_failure_sdk::status_to_callback_failure(error)
}
fn required(name: &str) -> Result<Arc<LocalService>, CallbackFailure> {
    LocalService::get(name).map(Arc::new)
        .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)
}

pub struct LauncherAppsLifecycle { service: NativeLauncherAppsSystemServer }
impl LauncherAppsLifecycle {
    pub fn new(context: NativeApplicationContext,
        installer: crate::native_package_installer::PackageInstallerCallbackTarget) -> Result<Self, CallbackFailure> {
        // Original Context -> AppGlobals mIPM -> cached mUm -> required UMI,
        // Usage/AMS/ATMS -> Shortcut -> PMI, in that exact order.
        let package_binder = native_framework::native_activity_thread_package_manager::get_package_manager();
        let user = context.user_manager().map_err(status)?;
        let user_internal = native_user_manager_internal_client::UserManagerInternal::get()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let usage = required("android.app.usage.UsageStatsManagerInternal")?;
        let activity = ActivityManagerInternal::get()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        #[cfg(native_services_image)]
        let activity_task = ActivityTaskManagerLocalServiceLease::get()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        #[cfg(not(native_services_image))]
        let activity_task = required("com.android.server.wm.ActivityTaskManagerInternal")?;
        let shortcut = LauncherAppsShortcutAdapter::capture().map_err(original)?;
        let package_internal = native_framework::native_package_manager_internal_client::PackageManagerInternal::get()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let package = crate::native_package_service::PackageManagerLocalServiceLease::from_internal(&package_internal)
            .launcher_apps_read_adapter()?;
        // Shortcut's preceding constructor already created the process-shared
        // BackgroundThread. This retains that same object, never a new thread.
        let background = native_framework::native_background_thread::BackgroundThread::process_shared()
            .map_err(native_framework::native_handler_runtime::callback_failure_from_io)?;
        let roots = Arc::new(LauncherAppsConstructorRoots { _package: package_binder.clone(),
            _usage: usage, _activity: activity, _activity_task: activity_task,
            _package_internal: package_internal });
        let service = NativeLauncherAppsSystemServer::compose(LauncherAppsAuthorityDependencies {
            package: Arc::new(LauncherAppsPackageAdapter::new(package, package_binder)),
            user: Arc::new(LauncherAppsUserAdapter::new(user, user_internal)),
            permission: Arc::new(LauncherAppsPermissionAdapter::new(context.clone())),
            device_policy: Arc::new(LauncherAppsDevicePolicyAdapter::new(context.clone())),
            settings: Arc::new(LauncherAppsSettingsAdapter::new(context.clone())),
            shortcut: Arc::new(shortcut), installer: Arc::new(LauncherAppsInstallerAdapter::new(installer)),
            // The actual UsageStats LocalService is captured above. Unselected
            // advanced operation dispatch is not a fake/default implementation.
            usage_stats: None,
            component_dispatcher: LauncherAppsComponentDispatcherBinding::unavailable_until_d04(),
            broadcast_dispatcher: Arc::new(LauncherAppsBroadcastAdapter::new(context, background.handler())),
            background_thread: background, constructor_roots: Some(roots),
        }).map_err(original)?;
        Ok(Self { service })
    }
}
impl SystemService for LauncherAppsLifecycle {
    fn name(&self) -> &'static str { "com.android.server.pm.LauncherAppsService" }
    fn on_start(&self) -> Result<(), String> { self.service.on_start().map_err(|error| error.to_string()) }
    fn on_start_typed(&self) -> Result<(), SystemServicePhaseFailure> {
        self.service.on_start().map_err(|error| SystemServicePhaseFailure::Original(original(error)))
    }
}
