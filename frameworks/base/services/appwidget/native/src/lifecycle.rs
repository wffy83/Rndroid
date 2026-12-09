// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AppWidgetService SystemService. SSM retains this allocation before
//! onStart; the same final mImpl is constructed before any lifecycle callback.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::appwidget_service::service_impl::{AppWidgetServiceImpl, Result};
use native_framework::{native_appwidget_manager_client::binder::{BnAppWidgetService, IAppWidgetService, InstalledProviders},
    native_context_impl::NativeApplicationContext, native_handler_runtime::CallbackFailure,
    native_intent::Utf16ComponentName, native_local_services::LocalService};
use crate::native_system_service::{SystemService, SystemServicePhaseFailure, TargetUser};
use std::{io, sync::Arc};
/// Actual AppWidgetService and its final original implementation.
pub struct AppWidgetService {
    owner: Arc<AppWidgetServiceImpl>,
    config: native_device_config_system_server::SystemServerDeviceConfig,
    safe_mode: crate::native_system_service::SystemServiceSafeMode,
}
impl AppWidgetService {
    /// Original constructor does not start, load files or publish a service.
    pub fn new(context: NativeApplicationContext,
        config: native_device_config_system_server::SystemServerDeviceConfig,
        safe_mode: crate::native_system_service::SystemServiceSafeMode) -> Self {
        Self { owner: AppWidgetServiceImpl::new(context), config, safe_mode }
    }
    fn start(&self) -> Result<()> {
        self.owner.on_start(&self.config)?;
        let binder = BnAppWidgetService::new_binder(ServiceBinder(self.owner.clone()),
            binder::BinderFeatures::default());
        // Original publishBinderService uses the shared ServiceManager owner
        // with its RemoteException logging policy, not an NDK substitute.
        native_framework::native_framework_service_manager::add_service_original(
            &"appwidget".to_utf16_vec(), &binder.as_binder())?;
        native_framework::native_appwidget_backup_bridge::register(self.owner.clone());
        Ok(())
    }
    fn phase(&self, phase: i32) -> Result<()> {
        if phase == crate::native_system_service::PHASE_ACTIVITY_MANAGER_READY {
            self.owner.started.lock().safe_mode = self.safe_mode.is_safe_mode();
            // Original three nullable LocalServices assignments, in order.
            self.owner.started.lock().activity_manager_internal = ActivityManagerInternal::get();
            self.owner.started.lock().appops_internal =
                native_framework::native_appops_manager_internal_client::AppOpsManagerInternal::get();
            self.owner.started.lock().usage_internal = LocalService::get("android.app.usage.UsageStatsManagerInternal");
        }
        Ok(())
    }
}
struct ServiceBinder(Arc<AppWidgetServiceImpl>);
impl binder::Interface for ServiceBinder {}
impl IAppWidgetService for ServiceBinder {
    fn start_listening(&self,
        callbacks: Option<binder::Strong<dyn native_framework::native_appwidget_manager_client::host_binder::IAppWidgetHost>>,
        package: Option<&[u16]>, host_id: i32, ids: Option<&[i32]>)
        -> Result<native_framework::native_appwidget_manager_client::pending_host_update::PendingUpdates> {
        self.0.start_listening(callbacks, package, host_id, ids)
    }
    fn stop_listening(&self, package: Option<&[u16]>, host_id: i32) -> Result<()> {
        self.0.stop_listening(package, host_id)
    }
    fn set_app_widget_hidden(&self, package: Option<&[u16]>, host_id: i32) -> Result<()> {
        self.0.set_app_widget_hidden(package, host_id)
    }
    fn app_widget_ids_for_host(&self, package: Option<&[u16]>, host_id: i32) -> Result<Option<Vec<i32>>> {
        self.0.app_widget_ids_for_host(package, host_id)
    }
    fn delete_app_widget_id(&self, package: Option<&[u16]>, id: i32) -> Result<()> {
        self.0.delete_app_widget_id(package, id)
    }
    fn delete_host(&self, _: Option<&[u16]>, _: i32) -> Result<()> {
        Err(future("AppWidget deleteHost has no selected normal Home sender and is not paired"))
    }
    fn installed_providers(&self, category: i32, profile: i32, package: Option<&[u16]>) -> Result<InstalledProviders> {
        self.0.installed_providers(category, profile, package)
    }
    fn notify_inheritance(&self, components: Option<&[Option<Utf16ComponentName>]>) -> Result<()> {
        self.0.notify_provider_inheritance(components)
    }
}
fn future(message: &str) -> CallbackFailure {
    CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported, message))
}
impl SystemService for AppWidgetService {
    fn name(&self) -> &'static str { "com.android.server.appwidget.AppWidgetService" }
    fn on_start(&self) -> std::result::Result<(), String> { self.start().map_err(|error| error.to_string()) }
    fn on_start_typed(&self) -> std::result::Result<(), SystemServicePhaseFailure> {
        self.start().map_err(SystemServicePhaseFailure::Original)
    }
    fn on_boot_phase(&self, phase: i32) -> std::result::Result<(), String> {
        self.phase(phase).map_err(|error| error.to_string())
    }
    fn on_boot_phase_typed(&self, phase: i32) -> std::result::Result<(), SystemServicePhaseFailure> {
        self.phase(phase).map_err(SystemServicePhaseFailure::Original)
    }
    fn on_user_switching(&self, _: Option<&TargetUser>, to: &TargetUser) -> std::result::Result<(), String> {
        self.owner.reload_masked_group(to.user_id() as i32).map_err(|error| error.to_string())
    }
    fn on_user_switching_typed(&self, _: Option<&TargetUser>, to: &TargetUser)
        -> std::result::Result<(), SystemServicePhaseFailure> {
        self.owner.reload_masked_group(to.user_id() as i32).map_err(SystemServicePhaseFailure::Original)
    }
    fn on_user_stopping(&self, _: &TargetUser) -> std::result::Result<(), String> {
        Err("AppWidget future onUserStopped body is not paired".to_owned())
    }
}
impl native_framework::native_appwidget_backup_bridge::WidgetBackupProvider for AppWidgetServiceImpl {
    fn widget_participants(&self, _: i32) -> Result<Option<Vec<Option<Vec<u16>>>>> {
        Err(future("AppWidget future backup participants callback is not paired"))
    }
    fn widget_state(&self, _: Option<&[u16]>, _: i32) -> Result<Option<Vec<u8>>> {
        Err(future("AppWidget future backup state callback is not paired"))
    }
    fn system_restore_starting(&self, _: i32) -> Result<()> {
        Err(future("AppWidget future systemRestoreStarting callback is not paired"))
    }
    fn restore_widget_state(&self, _: Option<&[u16]>, _: Option<&[u8]>, _: i32) -> Result<()> {
        Err(future("AppWidget future restoreWidgetState callback is not paired"))
    }
    fn system_restore_finished(&self, _: i32) -> Result<()> {
        Err(future("AppWidget future systemRestoreFinished callback is not paired"))
    }
}
