// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AccessibilityManagerService.Lifecycle, the original Settings observer and user receiver.
use super::{manager_service::{AccessibilityManagerService, ClientAppearance}, security_policy::AccessibilitySecurityPolicy};
use crate::{
    native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority,
    native_package_service::PackageManagerLocalServiceLease,
    native_system_service::{PHASE_SYSTEM_SERVICES_READY, SystemService, SystemServicePhaseFailure},
    native_user_service::NativeUserAuthority,
    system_server_resource_ids as ids,
    window_manager::window_manager_local_service::WindowManagerInternal,
};
use native_framework::{
    native_activity_thread_runtime as runtime,
    native_content_settings_client::NativeSettingsIntClient,
    native_binder_failure_sdk::status_to_callback_failure,
    native_content_runtime::{ContentError, ContentObserverRegistration, ContentObserverServiceEndpoint,
        ContentObserverTransport, ContentUri, NativeContentObserverTransport, NativeContentResolver,
        allocate_content_observer_id},
    native_context_impl::NativeApplicationContext,
    native_context_sdk::{BroadcastDelivery, BroadcastPendingResult, IntentFilter, NativeBroadcastReceiver,
        NativeBroadcastReceiverObject, ReceivedIntent, ReceiverCallbackError, ReceiverRegistrationSpec},
    native_handler_runtime::{CallbackFailure, Handler, HandlerExecutor},
    native_package_manager_internal_client::PackageManagerInternal,
    native_package_monitor::{PackageCallbacks, PackageEvents, PackageMonitorContext, PackageMonitorRegistration},
    native_user_handle::{USER_ALL, USER_SYSTEM},
};
use parking_lot::Mutex;
use std::sync::{Arc, Weak};

type Result<T> = std::result::Result<T, CallbackFailure>;
const USER_SWITCHED: &str = "android.intent.action.USER_SWITCHED";
const USER_UNLOCKED: &str = "android.intent.action.USER_UNLOCKED";
const USER_REMOVED: &str = "android.intent.action.USER_REMOVED";
const USER_HANDLE_EXTRA: &str = "android.intent.extra.user_handle";
const SETTING_RESTORED: &str = "android.os.action.SETTING_RESTORED";
const ENABLED_SERVICES: &str = "enabled_accessibility_services";
const TOUCH_EXPLORATION_GRANTED: &str = "touch_exploration_granted_accessibility_services";
const TOUCH_EXPLORATION: &str = "touch_exploration_enabled";
const HIGH_TEXT_CONTRAST: &str = "high_text_contrast_enabled";
const AUDIO_DESCRIPTION: &str = "enabled_accessibility_audio_description_by_default";
const NON_INTERACTIVE_TIMEOUT: &str = "accessibility_non_interactive_ui_timeout_ms";
const INTERACTIVE_TIMEOUT: &str = "accessibility_interactive_ui_timeout_ms";
const OBSERVED_SETTINGS: &[&str] = &[ENABLED_SERVICES, TOUCH_EXPLORATION, HIGH_TEXT_CONTRAST,
    AUDIO_DESCRIPTION, NON_INTERACTIVE_TIMEOUT, INTERACTIVE_TIMEOUT];

pub(crate) struct Dependencies {
    pub(crate) context: NativeApplicationContext,
    pub(crate) thread: Arc<runtime::NativeSystemActivityThread>,
    pub(crate) main: Handler,
    pub(crate) resolver: NativeContentResolver,
    pub(crate) content: Arc<dyn ContentObserverServiceEndpoint>,
    pub(crate) settings: NativeSettingsIntClient,
    pub(crate) users: Arc<NativeUserAuthority>,
    pub(crate) permissions: Arc<ActivityManagerPermissionAuthority>,
    pub(crate) target_sdk: i32,
}

pub(crate) struct Lifecycle {
    owner: Arc<AccessibilityManagerService>,
    security: Arc<AccessibilitySecurityPolicy>,
    context: NativeApplicationContext,
    main: Handler,
    resolver: NativeContentResolver,
    content: Arc<dyn ContentObserverServiceEndpoint>,
    configuration: Arc<UserSettings>,
    target_sdk: i32,
    receiver: NativeBroadcastReceiverObject,
    package_monitor: PackageMonitorRegistration,
    registrations: Mutex<Vec<ContentObserverRegistration>>,
}

struct UserSettings {
    settings: NativeSettingsIntClient,
    owner: Weak<AccessibilityManagerService>,
}

struct UserReceiver(Arc<UserSettings>);

struct PackageReceiver {
    settings: Arc<UserSettings>,
    events: PackageEvents,
}

struct PackageChanges<'a>(&'a UserSettings);

impl runtime::NativeBroadcastReceiver for PackageReceiver {
    fn on_receive(&mut self, delivery: &runtime::BroadcastDelivery, pending: &mut runtime::BroadcastPendingResult)
        -> std::result::Result<(), runtime::ReceiverCallbackError> {
        if let Some(code) = self.events.receive(&delivery.intent, &PackageChanges(&self.settings))? {
            let mut result = pending.result();
            result.code = code;
            pending.set_result(result)?;
        }
        Ok(())
    }
}

impl PackageCallbacks for PackageChanges<'_> {
    fn some_changed(&self, state: &PackageEvents) -> Result<()> {
        self.0.refresh_configuration(state.changing_user())
    }

    fn removed(&self, state: &PackageEvents, package: &str, _: i32) -> Result<()> {
        if self.0.retire_packages(state.changing_user(), ENABLED_SERVICES, |name| name == package, true)? {
            self.0.retire_packages(state.changing_user(), TOUCH_EXPLORATION_GRANTED, |name| name == package, true)?;
        }
        Ok(())
    }

    fn force_stop(&self, state: &PackageEvents, _: &native_framework::native_intent::Intent, _: i32, doit: bool)
        -> Result<bool> {
        let user = state.changing_user();
        let removed = self.0.retire_packages(user, ENABLED_SERVICES, |name| state.disappearing(name) != 0, doit)?;
        if removed && doit { self.0.refresh(user)?; }
        Ok(removed && !doit)
    }
}

impl UserSettings {
    fn refresh_configuration(&self, user: i32) -> Result<()> {
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        if user != owner.current_user() { return Ok(()); }
        owner.refresh_installed_services(user)?;
        self.refresh(user)
    }

    fn retire_packages(&self, user: i32, key: &str, matches: impl Fn(&str) -> bool, write: bool)
        -> Result<bool> {
        use native_framework::native_intent::ComponentName;
        if self.owner.upgrade().is_none_or(|owner| owner.current_user() != user) { return Ok(false); }
        let Some(value) = self.settings.secure_string_for_user(key, user)? else { return Ok(false); };
        let components: Vec<_> = value.split(':').filter_map(ComponentName::unflatten).collect();
        let removed = components.iter().any(|component| matches(component.package_name()));
        if removed && write {
            let retained = components.into_iter().filter(|component| !matches(component.package_name()))
                .map(|component| component.flatten_to_short_string()).collect::<Vec<_>>().join(":");
            self.settings.secure_put_string_for_user(key, Some(&retained), user)?;
        }
        Ok(removed)
    }

    fn refresh(&self, user: i32) -> Result<()> {
        let Some(owner) = self.owner.upgrade() else { return Ok(()); };
        let integer = |key| self.settings.secure_for_user(key, 0, user);
        let service_names = self.settings.secure_string_for_user(ENABLED_SERVICES, user)?;
        owner.refresh_settings(user, service_names.as_deref(), integer(TOUCH_EXPLORATION)? == 1,
            integer(HIGH_TEXT_CONTRAST)? == 1, integer(AUDIO_DESCRIPTION)? == 1,
            integer(INTERACTIVE_TIMEOUT)?, integer(NON_INTERACTIVE_TIMEOUT)?)
    }

    fn restore_services(&self, intent: &ReceivedIntent) -> Result<()> {
        use native_framework::native_intent::ComponentName;
        let Some(setting) = intent.string_extra("setting_name")? else { return Ok(()); };
        if !setting.iter().copied().eq(ENABLED_SERVICES.encode_utf16()) { return Ok(()); }
        let mut entries = Vec::new();
        for key in ["previous_value", "new_value"] {
            if let Some(value) = intent.string_extra(key)? {
                for flattened in String::from_utf16_lossy(&value).split(':') {
                    if let Some(component) = ComponentName::unflatten(flattened) {
                        if !entries.contains(&component) { entries.push(component); }
                    }
                }
            }
        }
        let flattened = entries.iter().map(ComponentName::flatten_to_short_string).collect::<Vec<_>>().join(":");
        // Android 14 restores this setting for the owner user, even if a different
        // user is in the foreground when the protected restore broadcast arrives.
        self.settings.secure_put_string_for_user(ENABLED_SERVICES, Some(&flattened), USER_SYSTEM)?;
        self.refresh(USER_SYSTEM)
    }
}

impl NativeBroadcastReceiver for UserReceiver {
    fn on_receive(&self, _: &NativeBroadcastReceiverObject, delivery: &BroadcastDelivery,
        _: &mut BroadcastPendingResult, _: &native_framework::native_application_abi::Reference)
        -> std::result::Result<(), ReceiverCallbackError> {
        self.receive(delivery).map_err(ReceiverCallbackError::Original)
    }
}

impl UserReceiver {
    fn receive(&self, delivery: &BroadcastDelivery) -> Result<()> {
        let Some(owner) = self.0.owner.upgrade() else { return Ok(()); };
        let intent = ReceivedIntent::from_delivery(&delivery.intent);
        let user = intent.as_ref().map(|intent| intent.int_extra(USER_HANDLE_EXTRA, 0)).transpose()?.unwrap_or(0);
        match delivery.intent.action.as_deref() {
            Some(USER_SWITCHED) => { owner.switch_user(user)?; self.0.refresh_configuration(user) }
            Some(USER_UNLOCKED) if owner.profile_parent(user) == owner.current_user() =>
                self.0.refresh_configuration(owner.current_user()),
            Some(USER_REMOVED) => owner.remove_user(user),
            Some(SETTING_RESTORED) => match intent {
                Some(intent) => self.0.restore_services(&intent),
                None => Ok(()),
            },
            _ => Ok(()),
        }
    }
}

impl Lifecycle {
    pub(crate) fn new(inputs: Dependencies) -> Result<Arc<Self>> {
        let packages = PackageManagerInternal::get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let wm = WindowManagerInternal::get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let focus = ClientAppearance {
            focus_width: inputs.context.context_dimension_pixel_size(ids::ACCESSIBILITY_FOCUS_HIGHLIGHT_STROKE_WIDTH)
                .map_err(resource_failure)?,
            focus_color: inputs.context.context_color(ids::ACCESSIBILITY_FOCUS_HIGHLIGHT_COLOR)
                .map_err(resource_failure)? as i32,
        };
        let security = Arc::new(AccessibilitySecurityPolicy::new(inputs.users,
            PackageManagerLocalServiceLease::from_internal(&packages), inputs.permissions));
        let owner = AccessibilityManagerService::new(wm, inputs.context.clone(), inputs.thread,
            inputs.settings.clone(), &inputs.main, security.clone(), focus);
        let configuration = Arc::new(UserSettings { settings: inputs.settings, owner: Arc::downgrade(&owner) });
        let receiver = NativeBroadcastReceiverObject::new(
            "com.android.server.accessibility.AccessibilityManagerService$2",
            Box::new(UserReceiver(configuration.clone())));
        Ok(Arc::new(Self { owner, security, configuration, receiver,
            context: inputs.context, main: inputs.main, resolver: inputs.resolver, content: inputs.content,
            target_sdk: inputs.target_sdk, registrations: Mutex::new(Vec::new()),
            package_monitor: PackageMonitorRegistration::new(native_framework::native_process_uid::my_uid() as u32),
        }))
    }

    fn start(&self) -> Result<()> {
        let mut filter = IntentFilter::default();
        for action in [USER_SWITCHED, USER_UNLOCKED, USER_REMOVED, SETTING_RESTORED] { filter.add_action(action); }
        unsafe { self.context.register_receiver_for_all_users_sdk(self.receiver.as_reference(),
            ReceiverRegistrationSpec { filter, required_permission: None, flags: 0 }, None) }?;
        let package_context = PackageMonitorContext {
            application_context: self.context.clone(), package_name: self.context.package_name(),
            feature_id: self.context.attribution_tag().map(str::to_owned), user_id: self.context.registration_user_id(),
        };
        self.package_monitor.register_in_context(&package_context,
            "com.android.server.accessibility.AccessibilityManagerService$1",
            Box::new(PackageReceiver { settings: self.configuration.clone(), events: PackageEvents::new() }),
            &self.main, Some(USER_ALL), true)?;

        let configuration = self.configuration.clone();
        let observer: Arc<dyn ContentObserverTransport> = NativeContentObserverTransport::new_fallible_handler(
            allocate_content_observer_id(), HandlerExecutor::new(&self.main),
            Arc::new(move |change| {
                let Some(owner) = configuration.owner.upgrade() else { return Ok(()); };
                let current = owner.current_user();
                if change.user_id == USER_ALL || change.user_id == current { configuration.refresh(current)?; }
                Ok(())
            })).map_err(ContentError::into_callback_failure)?;
        for key in OBSERVED_SETTINGS {
            let uri = ContentUri::parse(format!("content://settings/secure/{key}"))
                .map_err(ContentError::into_callback_failure)?;
            if let Some(registration) = self.resolver.register_content_observer(
                self.content.clone(), &uri, false, observer.clone(), USER_ALL, self.target_sdk)
                .map_err(ContentError::into_callback_failure)? {
                self.registrations.lock().push(registration);
            }
        }
        self.configuration.refresh_configuration(self.owner.current_user())?;
        self.owner.publish_local_service()?;
        native_framework::native_framework_service_manager::add_service_original(
            &"accessibility".encode_utf16().collect::<Vec<_>>(), &self.owner.create_binder())
    }
}

impl SystemService for Lifecycle {
    fn name(&self) -> &'static str { "com.android.server.accessibility.AccessibilityManagerService$Lifecycle" }

    fn on_start(&self) -> std::result::Result<(), String> { self.start().map_err(|error| error.to_string()) }

    fn on_start_typed(&self) -> std::result::Result<(), SystemServicePhaseFailure> {
        self.start().map_err(SystemServicePhaseFailure::Original)
    }

    fn on_boot_phase_typed(&self, phase: i32) -> std::result::Result<(), SystemServicePhaseFailure> {
        if phase == PHASE_SYSTEM_SERVICES_READY {
            let has_widgets = self.context.package_manager().map_err(status_to_callback_failure)
                .and_then(|manager| manager.ok_or_else(native_throwable_sdk::null_pointer_failure))
                .and_then(|manager| manager.has_system_feature(Some("android.software.app_widgets"), 0)
                    .map_err(status_to_callback_failure)).map_err(SystemServicePhaseFailure::Original)?;
            if has_widgets { self.security.on_system_ready(); }
            self.owner.start_service_binding().map_err(SystemServicePhaseFailure::Original)?;
        }
        Ok(())
    }
}

pub(super) fn resource_failure(mut error: native_framework::native_system_resources_client::ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => status_to_callback_failure(binder::Status::from(binder::StatusCode::UNKNOWN_ERROR)
            .with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}
