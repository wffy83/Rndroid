// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original AppWidgetServiceImpl instance and the constructor-task query.
//! Original monitor scopes contain foreign calls, but Rust fields borrows do
//! not. This is a working complete-component draft, not a ready service host.

#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::appwidget_service::service_state::{Host, Provider, State, Widget};
use native_framework::{native_appwidget_manager_client::provider_info::ProviderActivityInfo,
    native_binder_failure_sdk as failures,
    native_binder_process::{BinderCallingIdentity, calling_uid}, native_context_impl::{
        NativeApplicationContext, NativeContextUserManager, NativeContextAppOpsManager,
        NativeContextAlarmManager, NativeContextKeyguardManager}, native_handler_runtime::{CallbackFailure, Handler},
    native_intent::{ComponentName, Utf16ComponentName}, native_monitor_client::Monitor,
    native_package_client::NativePackageClient, native_package_manager_internal_client::PackageManagerInternal,
    native_throwable_sdk as throwable};
use parking_lot::Mutex;
use std::{collections::{BTreeMap, HashMap, HashSet}, io, sync::Arc};
pub(in crate::appwidget_service) type Result<T> = std::result::Result<T, CallbackFailure>;

pub(in crate::appwidget_service) fn atomic_failure(original: io::Error) -> CallbackFailure {
    match native_framework::native_atomic_file::into_uncaught(original) {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}
pub(in crate::appwidget_service) fn xml_failure(original: io::Error) -> CallbackFailure {
    match native_framework::native_xml::into_uncaught(original) {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}
pub(in crate::appwidget_service) fn utf8(units: &[u16]) -> Result<String> {
    String::from_utf16(units).map_err(|original| CallbackFailure::new(io::Error::new(
        io::ErrorKind::Unsupported, format!("Widget's existing String Binder boundary is not paired for UTF-16: {original}"))))
}

/// Original fields assigned by onStart in source order. None is the original
/// constructor's null field, not a fake available service or readiness sentinel.
#[derive(Default)]
pub(in crate::appwidget_service) struct StartedFields {
    pub package_manager: Option<NativePackageClient>,
    pub alarm: Option<Arc<NativeContextAlarmManager>>,
    pub users: Option<Arc<NativeContextUserManager>>,
    pub appops: Option<Arc<NativeContextAppOpsManager>>,
    pub keyguard: Option<Arc<NativeContextKeyguardManager>>,
    pub device_policy: Option<Arc<dyn crate::native_device_policy_internal_client::WidgetPolicyView>>,
    pub package_internal: Option<PackageManagerInternal>,
    pub save_handler: Option<Handler>,
    pub callback_handler: Option<Handler>,
    pub callback_thread: Option<Arc<crate::native_service_thread::ServiceThread>>,
    pub backup_restore_controller: Option<crate::appwidget_service::constructor_fields::BackupRestoreController>,
    pub security_policy: Option<crate::appwidget_service::constructor_fields::SecurityPolicy>,
    pub safe_mode: bool, pub persist_provider_info: bool,
    pub combined_broadcast_enabled: bool,
    pub maximum_bitmap_memory: i32,
    pub interactive_broadcast: Option<native_framework::native_broadcast_options::Snapshot>,
    pub activity_manager_internal: Option<ActivityManagerInternal>,
    pub appops_internal: Option<native_framework::native_appops_manager_internal_client::AppOpsManagerInternal>,
    pub usage_internal: Option<native_framework::native_local_services::LocalService>,
}
/// Original AppWidget service instance, retained by SystemServiceManager and
/// shared by its Binder, LocalService and BackupBridge registrations.
pub struct AppWidgetServiceImpl {
    pub(in crate::appwidget_service) broadcast_receiver: native_framework::native_context_sdk::NativeBroadcastReceiverObject,
    // Original constructor map; no RemoteViewsService bind is reached by the
    // selected startup/query/recovery/unlock sender path. Keep its actual state.
    #[allow(dead_code)]
    pub(in crate::appwidget_service) remote_views_services_widgets: Mutex<HashMap<(i32, native_framework::native_intent::IntentFilterKey), HashSet<i32>>>,
    pub(in crate::appwidget_service) context: NativeApplicationContext,
    pub(in crate::appwidget_service) lock: Monitor,
    pub(in crate::appwidget_service) state: Mutex<State>,
    pub(in crate::appwidget_service) started: Mutex<StartedFields>,
    // Separate original mWidgetPackagesLock; ArraySet entries retain captured
    // signed Java String hash order, not BTreeSet Unicode order.
    pub(in crate::appwidget_service) widget_packages: Mutex<BTreeMap<i32, Vec<(i32, Vec<u16>)>>>,
}
impl AppWidgetServiceImpl {
    /// The original constructor has no getService, I/O, task or publication.
    pub fn new(context: NativeApplicationContext) -> Arc<Self> {
        Arc::new_cyclic(|service| Self {
            broadcast_receiver: native_framework::native_context_sdk::NativeBroadcastReceiverObject::new(
                "com.android.server.appwidget.AppWidgetServiceImpl$1", Box::new(crate::appwidget_service::startup::AppWidgetBroadcastReceiver { service: service.clone() })),
            remote_views_services_widgets: Mutex::new(HashMap::new()),
            lock: Monitor::new(), state: Mutex::new(State::default()),
            widget_packages: Mutex::new(BTreeMap::new()),
            context, started: Mutex::new(StartedFields::default()) })
    }
    pub(in crate::appwidget_service) fn package_manager(&self) -> Result<NativePackageClient> {
        let value = self.started.lock().package_manager.clone();
        value.ok_or_else(throwable::null_pointer_failure)
    }
    pub(in crate::appwidget_service) fn users(&self) -> Result<Arc<NativeContextUserManager>> {
        let value = self.started.lock().users.clone();
        value.ok_or_else(throwable::null_pointer_failure)
    }
    pub(in crate::appwidget_service) fn safe_mode(&self) -> bool { self.started.lock().safe_mode }
    pub(in crate::appwidget_service) fn persist_provider_info(&self) -> bool { self.started.lock().persist_provider_info }
    pub(in crate::appwidget_service) fn fingerprint(&self) -> Result<Vec<u16>> {
        native_framework::native_build_time_owner::fingerprint()
    }
    pub(in crate::appwidget_service) fn log_units(&self, priority: i32, message: &[u16]) -> Result<()> {
        use native_framework::native_log_output as log;
        let tag = "AppWidgetServiceImpl".to_utf16_vec();
        let write = match priority {
            2 => log::verbose_nullable, 3 => log::debug_nullable, 4 => log::info_nullable,
            5 => log::warning_nullable, 6 => log::error_nullable,
            _ => unreachable!("original AppWidget Slog priority"),
        };
        write(log::SYSTEM, Some(&tag), Some(message)).map(|_| ())
    }
    pub(in crate::appwidget_service) fn log(&self, priority: i32, message: &str) -> Result<()> {
        self.log_units(priority, &message.to_utf16_vec())
    }
    pub(in crate::appwidget_service) fn log_concatenated(&self, priority: i32, prefix: &str, original: &CallbackFailure) -> Result<()> {
        let mut message = prefix.to_utf16_vec();
        message.extend(throwable::callback_failure_to_string(original)?);
        self.log_units(priority, &message)
    }
    pub(in crate::appwidget_service) fn log_exception_units(&self, priority: i32, message: &[u16], original: &CallbackFailure) -> Result<()> {
        let view = throwable::borrowed_readout(original).ok_or_else(|| original.clone())?;
        let tag = "AppWidgetServiceImpl".to_utf16_vec();
        unsafe { native_framework::native_log_output::write_exception_utf16(
            native_framework::native_log_output::SYSTEM, priority, &tag, message, view) }
            .map(|_| ()).map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)
    }
    pub(in crate::appwidget_service) fn provider_at(&self, index: usize) -> Result<Arc<Provider>> {
        let (value, size) = { let fields = self.state.lock(); (fields.providers.get(index).cloned(), fields.providers.len()) };
        value.ok_or_else(|| self.index_failure(index, size))
    }
    pub(in crate::appwidget_service) fn host_at(&self, index: usize) -> Result<Arc<Host>> {
        let (value, size) = { let fields = self.state.lock(); (fields.hosts.get(index).cloned(), fields.hosts.len()) };
        value.ok_or_else(|| self.index_failure(index, size))
    }
    pub(in crate::appwidget_service) fn widget_at(&self, index: usize) -> Result<crate::appwidget_service::service_state::WidgetLoan<'_>> {
        let (value, size) = { let fields = self.state.lock(); (fields.widgets.get(index).cloned(), fields.widgets.len()) };
        self.widget_loan(value.ok_or_else(|| self.index_failure(index, size))?)
    }
    pub(in crate::appwidget_service) fn widget_loan(&self, widget: Arc<Widget>) -> Result<crate::appwidget_service::service_state::WidgetLoan<'_>> {
        crate::appwidget_service::service_state::WidgetLoan::new(self, widget)
    }
    pub(in crate::appwidget_service) fn bind_permission_at(&self, index: usize) -> Result<(i32, Vec<u16>)> {
        let (value, size) = { let fields = self.state.lock();
            (fields.bind_permissions.get(index).map(|value| (value.user, value.package.clone())), fields.bind_permissions.len()) };
        value.ok_or_else(|| self.index_failure(index, size))
    }
    pub(in crate::appwidget_service) fn index_failure(&self, index: usize, size: usize) -> CallbackFailure {
        throwable::index_out_of_bounds_message(Some(&format!("Index {index} out of bounds for length {size}")
            .to_utf16_vec()))
    }

    pub(in crate::appwidget_service) fn profile_parent(&self, profile: i32) -> Result<i32> {
        let _identity = BinderCallingIdentity::clear();
        self.users()?.get_profile_parent(profile).map(|value| value.map_or(-10, |value| value.id))
            .map_err(failures::status_to_callback_failure)
    }
    pub(in crate::appwidget_service) fn enabled_group_profiles(&self, user: i32) -> Result<Vec<i32>> {
        let parent = self.profile_parent(user)?;
        let parent = if parent != -10 { parent } else { user };
        let _identity = BinderCallingIdentity::clear();
        self.users()?.enabled_profile_ids(parent).map_err(failures::status_to_callback_failure)
    }
    pub(in crate::appwidget_service) fn profile_with_locked_parent(&self, user: i32) -> Result<bool> {
        let _identity = BinderCallingIdentity::clear();
        let users = self.users()?;
        let profile = users.get_user_info(user).map_err(failures::status_to_callback_failure)?;
        if profile.map_or(false, |value| value.flags & 0x1000 != 0) {
            if let Some(parent) = users.get_profile_parent(user).map_err(failures::status_to_callback_failure)? {
                return users.is_user_unlocking_or_unlocked(parent.id).map(|value| !value)
                    .map_err(failures::status_to_callback_failure);
            }
        }
        Ok(false)
    }
    fn profile_with_unlocked_parent(&self, user: i32) -> Result<bool> {
        // Caller queryIntentReceivers already cleared identity; this original
        // helper does not introduce another clear/restore scope.
        let users = self.users()?;
        let profile = users.get_user_info(user).map_err(failures::status_to_callback_failure)?;
        if profile.map_or(false, |value| value.flags & 0x1000 != 0) {
            if let Some(parent) = users.get_profile_parent(user).map_err(failures::status_to_callback_failure)? {
                return users.is_user_unlocking_or_unlocked(parent.id).map_err(failures::status_to_callback_failure);
            }
        }
        Ok(false)
    }
    pub(in crate::appwidget_service) fn uid_for_package(&self, package: Option<&[u16]>, user: i32) -> Result<i32> {
        let _identity = BinderCallingIdentity::clear();
        let package = package.map(utf8).transpose()?;
        match self.package_manager()?.package_info_nullable(package.as_deref(), 0, user) {
            Ok(value) => Ok(value.and_then(|value| value.applicationInfo).map_or(-1, |value| value.uid)),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => Ok(-1),
            Err(original) => Err(failures::status_to_callback_failure(original)),
        }
    }
    pub(in crate::appwidget_service) fn canonical_package_name(&self, package: Option<&[u16]>, class: Option<&[u16]>,
        user: i32) -> Result<Option<Vec<u16>>> {
        let _identity = BinderCallingIdentity::clear();
        let package = package.ok_or_else(throwable::null_pointer_failure)?;
        let class = class.ok_or_else(throwable::null_pointer_failure)?;
        let component = ComponentName::new(utf8(package)?, utf8(class)?);
        match self.package_manager()?.widget_receiver_info(&component, user) {
            // A genuine null getReceiverInfo STILL returns packageName.
            Ok(_) => Ok(Some(package.to_vec())),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => {
                let manager = self.context.package_manager().map_err(failures::status_to_callback_failure)?
                    .ok_or_else(throwable::null_pointer_failure)?;
                let names = manager.current_to_canonical_package_names(&[utf8(package)?])?;
                Ok(names.into_iter().next().map(|value| value.to_utf16_vec()))
            },
            Err(original) => Err(failures::status_to_callback_failure(original)),
        }
    }
    pub(in crate::appwidget_service) fn query_receivers(&self, package: Option<&str>, component: Option<&Utf16ComponentName>, user: i32)
        -> Result<Vec<Arc<ProviderActivityInfo>>> {
        let _identity = BinderCallingIdentity::clear();
        let mut flags = 0x80 | 0x1000_0000;
        if self.profile_with_unlocked_parent(user)? { flags |= 0xc_0000; }
        flags |= 0x400;
        let component = component.map(|value| Ok(ComponentName::new(
            utf8(value.package_utf16())?, utf8(value.class_utf16())?))).transpose()?;
        // resolveTypeIfNeeded evaluates this original getter even though the
        // actual UPDATE intent has neither a MIME type nor data URI.
        self.context.content_resolver().map_err(|original| CallbackFailure::new(io::Error::new(
            io::ErrorKind::Other, original)))?;
        match self.package_manager()?.widget_receivers(package, component.as_ref(), flags, user) {
            Ok(rows) => rows.into_iter().map(|row| ProviderActivityInfo::from_package(row).map(Arc::new)).collect(),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => Ok(Vec::new()),
            Err(original) => Err(failures::status_to_callback_failure(original)),
        }
    }
    pub(in crate::appwidget_service) fn provider_receiver(&self, component: &Utf16ComponentName, user: i32)
        -> Result<Option<Arc<ProviderActivityInfo>>> {
        Ok(self.query_receivers(None, Some(component), user)?.into_iter().next())
    }
    pub(in crate::appwidget_service) fn ensure_group_loaded_locked(&self, user: i32, enforce_unlocked: bool) -> Result<()> {
        if enforce_unlocked && !self.users()?.is_user_unlocking_or_unlocked(user)
            .map_err(failures::status_to_callback_failure)? {
            return Err(throwable::illegal_state_message(Some(&format!(
                "User {user} must be unlocked for widgets to be available").to_utf16_vec())));
        }
        if enforce_unlocked && self.profile_with_locked_parent(user)? {
            return Err(throwable::illegal_state_message(Some(&format!(
                "Profile {user} must have unlocked parent").to_utf16_vec())));
        }
        let profiles = self.enabled_group_profiles(user)?;
        let mut new_profiles = Vec::new();
        for profile in profiles {
            if self.state.lock().loaded_users.insert(profile) { new_profiles.push(profile); }
        }
        if new_profiles.is_empty() { return Ok(()); }
        self.state.lock().clear_tags();
        self.load_group_providers_locked(&new_profiles)?;
        self.load_group_state_locked(&new_profiles)
    }
    pub(in crate::appwidget_service) fn load_group_providers_locked(&self, profiles: &[i32]) -> Result<()> {
        // Original queries ALL new profiles before the first provider mutation.
        // A later query failure must not leave earlier-profile providers added.
        let mut all_receivers = Vec::new();
        for &profile in profiles {
            all_receivers.extend(self.query_receivers(None, None, profile)?);
        }
        for receiver in all_receivers { self.add_provider_locked(receiver)?; }
        Ok(())
    }
    fn is_enabled_group_profile(&self, profile: i32) -> Result<bool> {
        let parent = calling_uid() as i32 / 100_000;
        if parent != profile && self.profile_parent(profile)? != parent { return Ok(false); }
        let _identity = BinderCallingIdentity::clear();
        self.users()?.get_user_info(profile).map(|value| value.map_or(false, |value| value.flags & 0x40 == 0))
            .map_err(failures::status_to_callback_failure)
    }
    fn caller_instant_app(&self) -> Result<bool> {
        let caller = calling_uid() as i32;
        let _identity = BinderCallingIdentity::clear();
        let manager = self.package_manager()?;
        let queried = NativePackageClient::package_names_for_uid_on_binder(manager.retained_binder(), caller)
            .and_then(|names| match names.and_then(|names| names.into_iter().next()) {
                None => Ok(false), Some(name) => manager.is_instant_package(&name, caller / 100_000),
            });
        match queried {
            Ok(value) => Ok(value),
            Err(error) if native_framework::native_binder_death::is_remote_aidl_exception_status(&error) => Ok(false),
            Err(original) => Err(failures::status_to_callback_failure(original)),
        }
    }
    pub(in crate::appwidget_service) fn installed_providers(&self, category: i32, profile: i32, package: Option<&[u16]>)
        -> Result<native_framework::native_appwidget_manager_client::binder::InstalledProviders> {
        let user = calling_uid() as i32 / 100_000;
        let caller = calling_uid() as i32;
        if !self.is_enabled_group_profile(profile)? { return Ok(None); }
        let _lock = self.lock.enter();
        if self.caller_instant_app()? {
            self.log(5, &format!("Instant uid {caller} cannot access widget providers"))?;
            return Ok(Some(Vec::new()));
        }
        self.ensure_group_loaded_locked(user, true)?;
        let mut result = Vec::new();
        let count = self.state.lock().providers.len();
        for index in 0..count {
            let provider = self.provider_at(index)?;
            let component = provider.fields.lock().id.component.clone();
            let in_package = package.map_or(true, |value| component.package_utf16() == value);
            if provider.fields.lock().zombie || !in_package { continue; }
            let info = self.provider_info_locked(&provider)?.ok_or_else(throwable::null_pointer_failure)?;
            if info.read(|info| info.widget_category) & category == 0 { continue; }
            let receiver = info.read(|info| info.provider_info.clone()).ok_or_else(throwable::null_pointer_failure)?;
            let provider_profile = receiver.application_resources.uid / 100_000;
            if provider_profile != profile || !self.provider_allowed(component.package_utf16(), provider_profile)? { continue; }
            let internal = self.started.lock().package_internal.clone();
            let internal = internal.ok_or_else(throwable::null_pointer_failure)?;
            if internal.filter_app_access(&utf8(component.package_utf16())?, caller, profile)
                .map_err(failures::status_to_callback_failure)? { continue; }
            // Original cloneIfLocalBinder is checked here, under mLock. A
            // remote slice keeps the SAME mutable class object until writing.
            let info = if native_framework::native_binder_process::calling_pid() == std::process::id() as i32 {
                info.clone_original()
            } else { info };
            result.push(info);
        }
        Ok(Some(result))
    }
}
