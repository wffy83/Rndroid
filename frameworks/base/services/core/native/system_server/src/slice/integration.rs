// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SystemService lifecycle and existing owner connections for SliceManagerService.
#[cfg(target_os = "android")]
use native_framework::native_role_client;

use super::{callback, lock, HomePackages, Result, SliceDependencies, SliceManagerService};
use native_framework::{
    native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
        NativeBroadcastReceiver, NativeContextAppOpsManager, NativeContextPackageManager,
        NativeContextRoleManager, NativeRegisteredReceiver, NativeSystemActivityThread,
        ReceiverCallbackError, ReceiverRegistrationSpec},
    native_binder_failure_sdk::status_to_callback_failure,
    native_content_settings_client::NativeSettingsIntClient,
    native_content_resolver_sdk::ContentResolverClient,
    native_context_impl::NativeApplicationContext,
    native_context_sdk::Context,
    native_intent::{ComponentName, IntentFilter},
    native_throwable_sdk::null_pointer_failure,
    native_uri::{sdk_reference, Uri},
    native_uri_client,
};
use crate::native_package_service::UnpublishedNativePackageOwner;
use native_role_client::RoleHoldersChangedListener;
use crate::native_system_service::{SystemService, SystemServicePhaseFailure, TargetUser};
use crate::native_usage_stats_internal_client::UsageStatsInternal;
use std::sync::{Arc, Mutex, Weak};

const USER_ALL: i32 = -1;
const USER_NULL: i32 = -10000;
const ROLE_HOME: &str = "android.app.role.HOME";
const PACKAGE_REMOVED: &str = "android.intent.action.PACKAGE_REMOVED";
const DATA_CLEARED: &str = "android.intent.action.PACKAGE_DATA_CLEARED";

struct Dependencies {
    context: NativeApplicationContext,
    package: NativeContextPackageManager,
    app_ops: NativeContextAppOpsManager,
    package_internal: Arc<UnpublishedNativePackageOwner>,
    resolver: ContentResolverClient,
    settings: NativeSettingsIntClient,
}

impl SliceDependencies for Dependencies {
    fn verify_package(&self, uid: u32, package: &str) -> Result<()> {
        self.app_ops.check_package(uid as i32, package)
            .map_err(|error| status_to_callback_failure(error.into_status()))
    }

    fn packages_for_uid(&self, uid: i32) -> Result<Option<Vec<String>>> {
        self.package.packages_for_uid(uid).map_err(status_to_callback_failure)
    }

    fn resolve_provider_package(&self, authority: &str, user: i32) -> Result<Option<String>> {
        self.package.resolve_content_provider_as_user(Some(authority), 0, user)
            .map(|result| result.map(|provider| provider.packageName))
            .map_err(status_to_callback_failure)
    }

    fn check_permission(&self, permission: &str, pid: i32, uid: i32) -> Result<bool> {
        self.context.check_permission(Some(permission), pid, uid)
            .map(|result| result == 0).map_err(status_to_callback_failure)
    }

    fn assistant_package(&self, user: i32) -> Result<Option<String>> {
        let component = self.settings.secure_string_for_user("assistant", user)?;
        Ok(component.as_deref().and_then(ComponentName::unflatten)
            .map(|component| component.package_name().to_owned()))
    }

    fn home_packages(&self, user: i32) -> Result<HomePackages> {
        let (default, fallback) = self.package_internal.slice_home_packages(user)
            .map_err(status_to_callback_failure)?;
        Ok(HomePackages { default, fallback })
    }

    fn report_pin(&self, provider: &str, user: i32, privileged_host: bool) -> Result<()> {
        const SLICE_PINNED_PRIV: i32 = 13;
        const SLICE_PINNED: i32 = 14;
        let usage = UsageStatsInternal::get().ok_or_else(null_pointer_failure)?;
        usage.report_package_event(provider, user,
            if privileged_host { SLICE_PINNED_PRIV } else { SLICE_PINNED })
    }

    fn notify_permission_change(&self, uri: &Uri) -> Result<()> {
        let reference = sdk_reference(Arc::new(uri.clone()));
        self.resolver.notify_change(&native_uri_client::Uri::from_reference(&reference), true)
    }
}

struct PackageReceiver(Weak<SliceManagerService>);

impl NativeBroadcastReceiver for PackageReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _: &mut BroadcastPendingResult)
        -> std::result::Result<(), ReceiverCallbackError> {
        let intent = &delivery.intent;
        let Some(user) = intent.extra_user_handle.filter(|user| *user != USER_NULL) else {
            warn("Package broadcast does not contain user handle");
            return Ok(());
        };
        let Some(package) = intent.data.scheme_specific_part.as_ref() else {
            warn("Package broadcast does not contain package name");
            return Ok(());
        };
        let removed = intent.action.as_deref() == Some(PACKAGE_REMOVED)
            && !intent.extra_replacing.unwrap_or(false);
        if removed || intent.action.as_deref() == Some(DATA_CLEARED) {
            if let Some(service) = self.0.upgrade() {
                service.package_removed(package.clone(), user);
            }
        }
        Ok(())
    }
}

struct HomeListener(Weak<SliceManagerService>);

impl RoleHoldersChangedListener for HomeListener {
    fn on_role_holders_changed(&self, role: &str, _: i32) {
        if role == ROLE_HOME {
            if let Some(service) = self.0.upgrade() {
                service.invalidate_default_home();
            }
        }
    }
}

struct RoleRegistration {
    manager: NativeContextRoleManager,
    listener: Arc<dyn RoleHoldersChangedListener>,
}

impl Drop for RoleRegistration {
    fn drop(&mut self) {
        if let Err(error) = self.manager.remove_holders_changed_listener(&self.listener, USER_ALL) {
            warn(&format!("Unable to remove SliceManager Home role listener: {error}"));
        }
    }
}

struct Active {
    service: Arc<SliceManagerService>,
    _role: Option<RoleRegistration>,
    receiver: NativeRegisteredReceiver,
}

impl Drop for Active {
    fn drop(&mut self) {
        if let Err(error) = self.receiver.unregister() {
            warn(&format!("Unable to remove SliceManager package receiver: {error}"));
        }
    }
}

pub(crate) struct Lifecycle {
    activity_thread: Arc<NativeSystemActivityThread>,
    package_internal: Arc<UnpublishedNativePackageOwner>,
    settings: NativeSettingsIntClient,
    active: Mutex<Option<Active>>,
}

impl Lifecycle {
    pub fn new(activity_thread: Arc<NativeSystemActivityThread>,
        package_internal: Arc<UnpublishedNativePackageOwner>, settings: NativeSettingsIntClient)
        -> Self {
        Self { activity_thread, package_internal, settings, active: Mutex::new(None) }
    }

    fn start(&self) -> Result<()> {
        let context = self.activity_thread.application_context();
        let package = context.package_manager().map_err(status_to_callback_failure)?
            .ok_or_else(null_pointer_failure)?;
        let app_ops = context.appops_manager().map_err(callback)?.ok_or_else(null_pointer_failure)?;
        let reference = context.for_application_attach();
        let resolver = Context::from_borrowed(&reference).content_resolver()
            .map_err(|error| error.into_callback_failure())?.resolver_client();
        let dependencies = Arc::new(Dependencies { context: context.clone(), package, app_ops,
            package_internal: self.package_internal.clone(), resolver, settings: self.settings.clone() });
        let service = SliceManagerService::start(&context, dependencies)?;
        let role = match context.role_manager().map_err(status_to_callback_failure)? {
            Some(manager) => {
                let listener: Arc<dyn RoleHoldersChangedListener> =
                    Arc::new(HomeListener(Arc::downgrade(&service)));
                manager.add_holders_changed_listener_on_handler(
                    self.activity_thread.main_executor(), listener.clone(), USER_ALL)
                    .map_err(status_to_callback_failure)?;
                service.invalidate_default_home();
                Some(RoleRegistration { manager, listener })
            }
            None => None,
        };
        let mut filter = IntentFilter::default();
        filter.add_action(DATA_CLEARED);
        filter.add_action(PACKAGE_REMOVED);
        filter.add_data_scheme("package");
        let (receiver, _) = self.activity_thread.register_receiver_on_handler(
            Box::new(PackageReceiver(Arc::downgrade(&service))),
            ReceiverRegistrationSpec { filter, package_name: "android".to_owned(),
                feature_id: None, receiver_id: None, required_permission: None, user_id: USER_ALL,
                flags: 0 },
            service.handler()).map_err(|error| error.into_callback_failure())?;
        let active = Active { service, _role: role, receiver };
        let binder = active.service.binder(&context)?;
        native_framework::native_framework_service_manager::add_service_original(
            &"slice".encode_utf16().collect::<Vec<_>>(), &binder)?;
        *lock(&self.active) = Some(active);
        Ok(())
    }
}

impl SystemService for Lifecycle {
    fn name(&self) -> &'static str { "com.android.server.slice.SliceManagerService$Lifecycle" }

    fn on_start(&self) -> std::result::Result<(), String> { self.start().map_err(|error| error.to_string()) }

    fn on_start_typed(&self) -> std::result::Result<(), SystemServicePhaseFailure> {
        self.start().map_err(SystemServicePhaseFailure::Original)
    }

    fn on_user_stopping(&self, user: &TargetUser) -> std::result::Result<(), String> {
        let user = crate::user_id_i32(user, "SliceManager stopping")?;
        if let Some(active) = lock(&self.active).as_ref() {
            active.service.user_stopping(user);
        }
        Ok(())
    }
}

pub(crate) fn feature_enabled(context: &NativeApplicationContext) -> Result<bool> {
    let enabled = context.package_manager().map_err(status_to_callback_failure)?
        .ok_or_else(null_pointer_failure)?
        .has_system_feature(Some("android.software.slices_disabled"), 0)
        .map_err(status_to_callback_failure)?;
    Ok(!enabled)
}

fn warn(message: &str) {
    use native_framework::native_log_output as log;
    log::warning_record(log::SYSTEM, "SliceManagerService", message);
}
