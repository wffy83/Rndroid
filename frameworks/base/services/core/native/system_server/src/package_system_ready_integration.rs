// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Thin Settings/Content join for PackageManagerService's API-34 systemReady observers.

use native_framework::native_content_runtime::{
    allocate_content_observer_id, ContentObserverRegistration, ContentObserverServiceEndpoint,
    ContentObserverTransport, ContentUri, NativeContentObserverTransport, USER_ALL,
};
use native_framework::native_content_settings_client::NativeSystemServerSettingsClient;
use native_framework::native_handler_runtime::{Handler, HandlerExecutor};
use crate::native_package_service::{
    PackageSystemReadyAppsFilterObserver, PackageSystemReadyAppsFilterRegistration,
    PackageSystemReadyAppsFilterSource, PackageSystemReadyCarrierAppsSource,
    PackageSystemReadyCompatApplication, PackageSystemReadySettingsObserver,
    PackageSystemReadySettingsRegistration, PackageSystemReadySettingsSource,
    PackageSystemReadyDefaultPermissionAuthority,
};
use crate::native_permission_manager::LegacyPermissionServices;
use crate::native_platform_compat_runtime::{CompatApplication, CompatAuthority, CompatChangeListener};
use native_settings_client::{
    NativeDeviceConfigProperties,
};
use native_device_config_read::NativeDeviceConfigListenerRegistration;
use native_device_config_system_server::SystemServerDeviceConfig;
use crate::native_system_config::SystemConfig;
use std::sync::Arc;

use crate::system_server_resource_ids as ids;

/// Original PMS tail registration, with no initial read/replay and the Injector's BG executor.
pub(crate) fn register_read_timeout_invalidation(
    config: &SystemServerDeviceConfig,
    package: &crate::native_package_service::UnpublishedNativePackageOwner,
    settings: Arc<crate::native_package_service::NativePackageSystemReadySettingsOwner>,
) -> Result<NativeDeviceConfigListenerRegistration, String> {
    settings.clear_existing_packages()?;
    config.register_namespace_listener("package_manager_service", Arc::new(package.background_executor()),
        Arc::new(move |properties: NativeDeviceConfigProperties| {
            if properties.properties.contains_key("incfs_default_timeouts")
                || properties.properties.contains_key("known_digesters_list") {
                settings.invalidate_per_uid_read_timeouts()
                    .expect("PMS read-timeouts invalidation");
            }
        })).map_err(|error| format!("PMS read-timeouts DeviceConfig registration: {error}"))
}

/// Only a Context/ActivityThread reference join. ModuleInfo owns its PackageManager and state.
pub(crate) struct ModuleInfoContextBridge<'a> {
    pub thread: &'a native_framework::native_activity_thread_runtime::NativeSystemActivityThread,
    pub context: &'a native_framework::native_activity_thread_runtime::NativeApplicationContext,
}
impl crate::native_package_service::ModuleInfoContextSource for ModuleInfoContextBridge<'_> {
    fn configured_provider(&self) -> Result<String, String> {
        self.context.system_context_string(ids::CONFIG_DEFAULTMODULEMETADATAPROVIDER)
    }
    fn create_package_context(&self, name: &str)
        -> Result<Option<native_framework::native_activity_thread_runtime::NativeApplicationContext>,
            native_framework::native_handler_runtime::CallbackFailure> {
        self.thread.create_package_context_resource_only(self.context, name, self.context.user_id() as i32)
    }
}

/// Reads the original constructor resource through system Context, without a Package copy.
pub(crate) fn instant_app_resolver_packages(
    context: &native_framework::native_activity_thread_runtime::NativeApplicationContext,
) -> Result<Vec<Option<String>>, String> {
    context.system_context_string_array(ids::CONFIG_EPHEMERALRESOLVERPACKAGE)
}

struct PackageOverlayReceiver {
    package: Arc<crate::native_package_service::NativePackageSystemReadySettingsOwner>,
}

impl native_framework::native_activity_thread_runtime::NativeBroadcastReceiver for PackageOverlayReceiver {
    fn on_receive(&mut self, delivery: &native_framework::native_activity_thread_runtime::BroadcastDelivery,
        _pending: &mut native_framework::native_activity_thread_runtime::BroadcastPendingResult) -> std::result::Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        self.package.on_overlay_changed(delivery.intent.data.scheme_specific_part.as_deref()).map_err(Into::into)
    }
}

/// The original PMS system Context receiver registration, on its default main Handler.
/// This is not a replay; future positive callbacks retain their original owner and error path.
pub(crate) fn register_ready_receivers(
    thread: &native_framework::native_activity_thread_runtime::NativeSystemActivityThread,
    package: &crate::native_package_service::UnpublishedNativePackageOwner,
    ready: Arc<crate::native_package_service::NativePackageSystemReadySettingsOwner>,
) -> Result<native_framework::native_activity_thread_runtime::NativeRegisteredReceiver, String> {
    use native_framework::native_activity_thread_runtime::ReceiverRegistrationSpec;
    package.check_system_ready_instant_app_receiver()?;
    let mut filter = native_framework::native_intent::IntentFilter::default();
    filter.add_action("android.intent.action.OVERLAY_CHANGED");
    filter.add_data_scheme("package");
    let (receiver, _sticky) = thread.register_receiver(
        Some(Box::new(PackageOverlayReceiver { package: ready })),
        ReceiverRegistrationSpec { filter, package_name: "android".to_owned(),
            feature_id: None, receiver_id: None, required_permission: None, user_id: 0, flags: 0 },
    ).map_err(|error| error.to_string())?;
    // PMS ignores registerReceiver's returned sticky Intent. AMS/LoadedApk retains any
    // scheduled initial delivery; the host must not replay it or manufacture another failure.
    receiver.ok_or_else(|| "PMS overlay receiver registration omitted its handle".to_owned())
}

const PACKAGE_MANAGER_SERVICE_NAMESPACE: &str = "package_manager_service";
const PACKAGE_QUERY_FILTERING_ENABLED: &str = "package_query_filtering_enabled";
const FILTER_APPLICATION_QUERY: i64 = 135_549_675;

/// The same LegacyPermission owner used by PMS's default-grant sequence.
/// User selection, upgrade checks, grant ordering, and writes remain in their original owners.
pub struct PackageSystemReadyDefaultPermissionBridge {
    permission: Arc<LegacyPermissionServices>,
}

impl PackageSystemReadyDefaultPermissionBridge {
    pub fn new(permission: Arc<LegacyPermissionServices>) -> Self {
        Self { permission }
    }
}

impl PackageSystemReadyDefaultPermissionAuthority for PackageSystemReadyDefaultPermissionBridge {
    fn grant_default_permissions(&self, user_id: u32) -> Result<(), String> {
        self.permission.grant_default_permissions(user_id)
    }

    fn schedule_read_default_permission_exceptions(&self) {
        self.permission.schedule_read_default_permission_exceptions();
    }
}

pub struct PackageSystemReadySettingsBridge {
    settings: Arc<NativeSystemServerSettingsClient>,
    content: Arc<dyn ContentObserverServiceEndpoint>,
    package_handler: Handler,
    target_sdk: i32,
}

impl PackageSystemReadySettingsBridge {
    pub fn new(
        settings: Arc<NativeSystemServerSettingsClient>,
        content: Arc<dyn ContentObserverServiceEndpoint>,
        package_handler: Handler,
        target_sdk: i32,
    ) -> Result<Self, String> {
        if target_sdk < 0 {
            return Err(format!(
                "Package systemReady observer has negative target SDK {target_sdk}"
            ));
        }
        Ok(Self {
            settings,
            content,
            package_handler,
            target_sdk,
        })
    }

    fn global_enabled(&self, name: &str) -> Result<bool, String> {
        self.settings.global_string(name).map(enabled_by_default)
    }

    fn register_observer(
        &self,
        encoded_uri: &str,
        observer: Arc<dyn ContentObserverTransport>,
    ) -> Result<ContentObserverRegistration, String> {
        let uri = ContentUri::parse(encoded_uri)
            .map_err(|error| format!("parsing Package systemReady Settings URI: {error}"))?;
        self.settings.resolver().register_content_observer(
            Arc::clone(&self.content), &uri, false, observer, USER_ALL, self.target_sdk,
        )
        .map_err(|error| {
            format!("registering Package systemReady observer for {encoded_uri}: {error}")
        })?
        .ok_or_else(|| {
            format!("ContentService ignored Package systemReady observer for {encoded_uri}")
        })
    }
}

fn enabled_by_default(value: Option<String>) -> bool {
    value.and_then(|value| value.parse::<i32>().ok()).unwrap_or(1) != 0
}

struct PackageSystemReadySettingsRegistrations {
    _ephemeral_feature: ContentObserverRegistration,
    _instant_apps: ContentObserverRegistration,
}

impl PackageSystemReadySettingsSource for PackageSystemReadySettingsBridge {
    fn ephemeral_feature_enabled(&self) -> Result<bool, String> {
        self.global_enabled("enable_ephemeral_feature")
    }

    fn instant_apps_enabled(&self, user_id: u32) -> Result<bool, String> {
        self.settings.secure_for_user("instant_apps_enabled", user_id).map(enabled_by_default)
    }

    fn compatibility_mode_enabled(&self) -> Result<bool, String> {
        self.global_enabled("compatibility_mode")
    }

    fn register_observers(
        &self,
        observer: Arc<dyn PackageSystemReadySettingsObserver>,
    ) -> Result<Box<dyn PackageSystemReadySettingsRegistration>, String> {
        let callback = Arc::new(move |_| {
            if let Err(error) = observer.on_settings_changed() {
                log::error!("Package systemReady Settings observer failed: {error}");
            }
        });
        let transport = NativeContentObserverTransport::new(
            allocate_content_observer_id(),
            Some(Arc::new(HandlerExecutor::new(&self.package_handler))),
            callback,
        )
        .map_err(|error| format!("constructing Package systemReady observer: {error}"))?;
        let ephemeral_feature = self.register_observer(
            "content://settings/global/enable_ephemeral_feature",
            transport.clone(),
        )?;
        let instant_apps = self.register_observer(
            "content://settings/secure/instant_apps_enabled",
            transport,
        )?;
        Ok(Box::new(PackageSystemReadySettingsRegistrations {
            _ephemeral_feature: ephemeral_feature,
            _instant_apps: instant_apps,
        }))
    }
}

/// Process-local join of AppsFilter's real DeviceConfig and PlatformCompat owners.
pub struct PackageSystemReadyAppsFilterBridge {
    device_config: SystemServerDeviceConfig,
    foreground_executor: HandlerExecutor,
    platform_compat: Arc<CompatAuthority>,
}

impl PackageSystemReadyAppsFilterBridge {
    /// Retains existing process-shared owners and the exact `android.fg` Handler executor.
    pub fn new(
        device_config: SystemServerDeviceConfig,
        foreground_handler: Handler,
        platform_compat: Arc<CompatAuthority>,
    ) -> Self {
        Self {
            device_config,
            foreground_executor: HandlerExecutor::new(&foreground_handler),
            platform_compat,
        }
    }
}

struct PackageSystemReadyAppsFilterRegistrations {
    _device_config: NativeDeviceConfigListenerRegistration,
}

impl PackageSystemReadyAppsFilterSource for PackageSystemReadyAppsFilterBridge {
    fn initialize(
        &self,
        observer: Arc<dyn PackageSystemReadyAppsFilterObserver>,
    ) -> Result<Box<dyn PackageSystemReadyAppsFilterRegistration>, String> {
        // FeatureConfigImpl reads first, registers DeviceConfig second, then PlatformCompat.
        let initial = self
            .device_config
            .get_boolean_snapshot(
                PACKAGE_MANAGER_SERVICE_NAMESPACE,
                PACKAGE_QUERY_FILTERING_ENABLED,
                true,
            )
            .map_err(|error| format!("read AppsFilter DeviceConfig: {error}"))?;
        observer.on_global_filtering_changed(initial.value)?;

        let device_config_observer = Arc::clone(&observer);
        let registration = self
            .device_config
            .register_namespace_listener(
                PACKAGE_MANAGER_SERVICE_NAMESPACE,
                Arc::new(self.foreground_executor.clone()),
                Arc::new(move |properties: NativeDeviceConfigProperties| {
                    let Some(value) = properties.properties.get(PACKAGE_QUERY_FILTERING_ENABLED)
                    else {
                        return;
                    };
                    let enabled = value
                        .as_deref()
                        .map(|value| value.eq_ignore_ascii_case("true"))
                        .unwrap_or(true);
                    if let Err(error) = device_config_observer.on_global_filtering_changed(enabled)
                    {
                        panic!("Package AppsFilter DeviceConfig callback failed: {error}");
                    }
                }),
            )
            .map_err(|error| format!("register AppsFilter DeviceConfig listener: {error}"))?;

        let compat_observer = observer;
        self.platform_compat
            .register_listener(
                FILTER_APPLICATION_QUERY,
                Arc::new(move |package_name: &str| {
                    if let Err(error) = compat_observer.on_compat_changed(package_name) {
                        panic!("Package AppsFilter PlatformCompat callback failed: {error}");
                    }
                }) as Arc<dyn CompatChangeListener>,
            )
            .map_err(|error| format!("register AppsFilter PlatformCompat listener: {error}"))?;
        Ok(Box::new(PackageSystemReadyAppsFilterRegistrations {
            _device_config: registration,
        }))
    }

    fn package_filtering_enabled(
        &self,
        application: &PackageSystemReadyCompatApplication,
    ) -> Result<bool, String> {
        Ok(self.platform_compat.is_change_enabled_for_application(
            FILTER_APPLICATION_QUERY,
            &CompatApplication {
                uid: application.uid,
                package_name: application.package_name.clone(),
                target_sdk_version: application.target_sdk_version,
                version_code: application.version_code,
                debuggable: application.debuggable,
            },
        ))
    }
}

/// Thin call-through to Telephony's original CarrierAppUtils owner and shared SystemConfig.
pub struct PackageSystemReadyCarrierAppsBridge {
    system_config: Arc<SystemConfig>,
}

impl PackageSystemReadyCarrierAppsBridge {
    /// Retains the already-loaded process-shared SystemConfig generation.
    pub fn new(system_config: Arc<SystemConfig>) -> Self {
        Self { system_config }
    }
}

impl PackageSystemReadyCarrierAppsSource for PackageSystemReadyCarrierAppsBridge {
    fn disable_until_privileged_for_system_user(&self) -> Result<(), String> {
        native_framework::native_carrier_app_utils::disable_carrier_apps_until_privileged(
            self.system_config.disabled_until_used_preinstalled_carrier_apps(), 0)
    }
}
