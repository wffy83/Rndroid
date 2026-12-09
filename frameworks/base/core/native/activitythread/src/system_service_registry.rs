// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Current ContextImpl cache entries and original SystemServiceRegistry CachedServiceFetcher.
//! These are Context-owned instances, not a process-global service registry or authority.

#[cfg(native_framework_libcore)]
use crate::native_graphics_drawable::DrawableInstanceHandle;
#[cfg(not(native_framework_libcore))]
use native_drawable_factory_client::DrawableInstanceHandle;
#[cfg(native_framework_libcore)]
use crate::native_package_manager_reference;
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_core_libart::native_charset_utils;
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[cfg(native_framework_libcore)]
use crate::{native_process_uid, native_user_handle};
#[cfg(native_framework_libcore)]
use crate::native_property_invalidated_cache as property_cache;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(not(native_framework_libcore))]
use native_property_invalidated_cache_client as property_cache;
#[cfg(native_framework_libcore)]
use crate::native_appops_framework::permission_to_op_code;
#[cfg(not(native_framework_libcore))]
use native_appops_framework_client::permission_to_op_code;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[path="system_service_registry_user_demo.rs"] mod user_demo;
#[path = "system_service_registry_launcher_apps_dump.rs"] mod launcher_apps_dump;
#[path="context_package_home.rs"] mod package_home;
use super::{lock_unpoisoned, NativeApplicationContext, OuterContext};
use crate::native_biometric_manager::BiometricManager;
use crate::native_carrier_config_manager::CarrierConfigManager;
use crate::native_context_impl::ApplicationContext;
use crate::native_device_idle_manager::DeviceIdleManager;
use crate::native_power_exemption_manager::PowerExemptionManager;
use crate::native_power_whitelist_manager::PowerWhitelistManager;
use native_handler_runtime::CallbackFailure;
use crate::native_wifi_manager;
use native_media_communication_manager::MediaCommunicationManager;
#[path = "system_service_registry_factory.rs"]
mod module_factories;
#[path = "system_service_registry_launcher_apps.rs"]
pub(super) mod launcher_apps;

impl NativeApplicationContext {
    /// Original ContextImpl.createServiceCache registration prerequisite at actual Context
    /// materialization. Prebuilt Native argument carriers do not initialize the Registry.
    /// This same-owner Rust entry retains the original failure and creates no Manager or Binder.
    pub fn initialize_context_service_cache(&self)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        module_factories::initialize_for_context()
    }
    /// Same original ContextImpl AppPredictionManager fetcher. A non-null
    /// service is not represented by a guessed null or a successful predictor.
    pub fn app_prediction_manager(&self)
        -> Result<Option<native_application_abi::Reference>, CallbackFailure> {
        self.services.fetch_with_error(|state| &mut state.app_prediction, || {
            match native_framework_service_manager::get_service_original("app_prediction")? {
                None => Ok(None),
                Some(_) => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "Unpaired: non-null AppPredictionManager/session constructor"))),
            }
        }).map(|value| value.map(native_application_abi::SharedReference::into_reference))
    }
    /// Original optional ContentCaptureManager lookup in this Context's cache.
    pub fn content_capture_manager(&self)
        -> Result<Option<native_application_abi::Reference>, CallbackFailure> {
        self.services.content_capture(self)
    }
}

#[path = "context_wallpaper.rs"]
mod wallpaper;
pub use wallpaper::{NativeContextWallpaperManager, WallpaperConstructionError, WallpaperListenerError};
#[path = "context_package_xml.rs"]
mod package_xml;
pub use package_xml::PackageXmlError;
#[path = "context_package_text.rs"]
mod package_text;
#[path = "context_package_badging.rs"]
mod package_badging;
#[path = "context_package_icons.rs"]
mod package_icons;
#[path = "context_package_info.rs"]
pub(super) mod package_info;
#[path = "context_package_plugin_services.rs"]
mod package_plugin_services;
pub use package_text::application_package_manager_configuration_changed;
use crate::native_package_client::{KeyboardLayoutReceiver, NativePackageClient};
use crate::native_package_manager_context::PackageFields;
pub use crate::native_package_manager_context::NativeContextPackageInstaller;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeApplicationInfo::NativeApplicationInfo;
use crate::native_permission_framework_client::{LegacyPermissionManagerClient, PermissionManagerClient, PermissionCheckerClient};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use native_user_service_aidl::aidl::com::android::server::pm::nativeuser::{
    INativeUser::INativeUser, NativeUserRecord::NativeUserRecord,
};
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::INativeDevicePolicy::INativeDevicePolicy;

const UNINITIALIZED: u8 = 0;
const INITIALIZING: u8 = 1;
const READY: u8 = 2;
const NOT_FOUND: u8 = 3;
extern "C" fn appops_compat_change_enabled(change_id: i64) -> bool {
    native_compatibility_client::is_change_enabled(change_id)
}
struct Slot<T> { state: u8, value: Option<T> }
struct Construction<T> { value: Option<T>, state: u8 }
impl<T> Default for Slot<T> {
    fn default() -> Self { Self { state: UNINITIALIZED, value: None } }
}
#[derive(Default)]
struct State {
    // Private reached manager; the actual Context holds its root throughout the
    // synchronous query. No outward VDM object or alternate Context is produced.
    virtual_device: Slot<Arc<crate::native_virtual_device_manager_client::VirtualDeviceManager>>,
    layout_inflater: Slot<Arc<crate::native_layout_inflater::LayoutInflater>>,
    window_manager: Slot<Arc<crate::native_window_manager_impl::WindowManagerImpl>>,
    system_config: Slot<crate::native_system_config_manager::SystemConfigManager>,
    dns_resolver: Slot<native_dns_resolver_service_manager_client::DnsResolverServiceManager>,
    pac_proxy: Slot<native_pac_proxy_manager_client::PacProxyManager>,
    tethering: Slot<Arc<native_tethering_manager_client::TetheringManager>>,
    network_stats: Slot<native_network_stats_manager_client::NetworkStatsManager>,
    network_policy: Slot<native_network_policy_manager_client::NetworkPolicyManager>,
    dropbox: Slot<Arc<crate::native_dropbox_manager_client::DropBoxManager>>,
    keyguard: Slot<native_keyguard_manager_client::KeyguardManager>,
    lights: Slot<crate::native_lights_manager_client::SystemLightsManager>,
    sensor: Slot<crate::native_sensor_manager_reference::SensorManagerReference>,
    sensor_privacy: Slot<crate::native_sensor_privacy_manager_client::SensorPrivacyManager>,
    input: Slot<Arc<InputManagerFields>>,
    activity: Slot<crate::native_activity_manager_framework_client::ActivityManager>,
    slice: Slot<Arc<crate::native_slice_manager::SliceManager>>,
    search: Slot<Arc<crate::native_search_manager::SearchManager>>,
    app_prediction: Slot<native_application_abi::SharedReference>,
    content_capture: Slot<native_application_abi::SharedReference>,
    device_state: Slot<Arc<crate::native_device_state_framework::DeviceStateManagerGlobal>>,
    activity_task: Slot<NativeContextActivityTaskManager>,
    vibrator_manager: Slot<Arc<crate::native_vibrator_client::SystemVibratorManager>>,
    vibrator: Slot<Arc<crate::native_vibrator_client::SystemVibrator>>,
    dynamic_system: Slot<Arc<crate::native_dynamic_system_client::DynamicSystemManager>>,
    storage: Slot<Arc<StorageFields>>,
    storage_stats: Slot<crate::native_storage_stats_client::StorageStatsManager>,
    app_widget: Slot<crate::native_appwidget_manager_client::AppWidgetManager>,
    // Original AppSearchManagerFrameworkInitializer's Context-aware factory.
    app_search: Slot<crate::native_app_search_manager::AppSearchManager>,
    media_session: Slot<Arc<crate::native_media_session_manager::MediaSessionManager>>,
    media_communication: Slot<Arc<MediaCommunicationManager>>,
    battery: Slot<crate::native_battery_manager_client::BatteryManager>,
    permission_enforcer: Slot<Arc<PermissionEnforcerFields>>,
    appops: Slot<native_appops_framework_client::AppOpsManager>,
    account: Slot<Arc<crate::native_account_client::AccountManager>>,
    job_scheduler: Slot<crate::native_job_scheduler_client::JobScheduler>,
    accessibility: Slot<native_accessibility_manager_client::AccessibilityManager>,
    checker: Slot<Arc<CheckerFields>>,
    permission: Slot<Arc<PermissionFields>>,
    legacy: Slot<Arc<LegacyPermissionManagerClient>>,
    role: Slot<crate::native_role_client::NativeRoleClient>,
    launcher_apps: Slot<Arc<LauncherAppsFields>>,
    user: Slot<Arc<UserFields>>,
    shortcut: Slot<Arc<native_shortcut_client::NativeShortcutClient>>,
    device_policy: Slot<Arc<DevicePolicyFields>>,
    stats: Slot<Arc<crate::native_stats_manager::StatsManager>>,
    alarm: Slot<AlarmFields>,
    location: Slot<Arc<LocationManagerFields>>,
    power: Slot<crate::native_power_manager_client::PowerManager>,
    device_idle: Slot<Arc<DeviceIdleManager>>,
    power_exemption: Slot<Arc<PowerExemptionManager>>,
    power_whitelist: Slot<Arc<PowerWhitelistManager>>,
    connectivity: Slot<native_connectivity_manager_client::ConnectivityManager>,
    wifi: Slot<native_wifi_manager::WifiManager>,
    ui_mode: Slot<Arc<crate::native_ui_mode_manager_interface::NativeUiModeManager>>,
    audio: Slot<Arc<NativeContextAudioManager>>,
    display: Slot<crate::native_display_manager_client::DisplayManager>,
    telephony: Slot<Arc<TelephonyFields>>,
    telecom: Slot<Arc<TelecomFields>>,
    carrier_config: Slot<Arc<CarrierConfigManager>>,
    telephony_registry: Slot<Arc<TelephonyRegistryFields>>,
    subscription: Slot<Arc<SubscriptionFields>>,
    notification: Slot<crate::native_notification_manager_client::NotificationManager>,
    wallpaper: Slot<Arc<wallpaper::WallpaperFields>>,
    biometric: Slot<Arc<BiometricManager>>,
    fingerprint: Slot<crate::native_fingerprint_manager::FingerprintManager>,
    face: Slot<NativeContextFaceManager>,
    text_classification: Slot<Arc<TextClassificationFields>>,
    autofill: Slot<Arc<crate::native_autofill_manager::AutofillManager>>,
    text_services: Slot<Arc<crate::native_text_services_manager::TextServicesManager>>,
}

// The constructor-only portion reached by Assistant: mContext is retained by the outward
// manager, mCustomTextClassifier and mSettings remain null, and mSessionFactory is the default.
// No classification Binder is fetched until an actual getTextClassifier consumer exists.
struct TextClassificationFields {
    _default_session_factory: (),
    lock: parking_lot::ReentrantMutex<()>,
    settings: Mutex<Option<Arc<crate::native_text_classification_constants::TextClassificationConstants>>>,
}

// LocationManager's reached constructor stores only mContext and its actual mService.
// Keep the outward Context edge out of its own cache, as for the other Context managers.
struct LocationManagerFields { _service: binder::SpIBinder }
/// The original Context-cached LocationManager constructor, retaining its real Binder.
/// Location requests/listening remain with the unimplemented Location owner, not this cache.
#[derive(Clone)]
pub struct NativeContextLocationManager {
    _fields: Arc<LocationManagerFields>,
    _context: NativeApplicationContext,
}

#[derive(Clone)]
pub struct NativeContextTextClassificationManager {
    _context: NativeApplicationContext,
    _fields: Arc<TextClassificationFields>,
}
impl NativeContextTextClassificationManager {
    pub fn settings(&self) -> Arc<crate::native_text_classification_constants::TextClassificationConstants> {
        let _monitor = self._fields.lock.lock();
        let mut settings = self._fields.settings.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        settings.get_or_insert_with(crate::native_text_classification_constants::TextClassificationConstants::new).clone()
    }
}

#[repr(transparent)]
struct StorageFields {
    storage: std::mem::ManuallyDrop<StorageFieldsData>,
}

// Keep the original fields in one owner-local destructor. Arc consumers only
// retire this transparent holder; no extra allocation or lifetime edge is added.
#[doc(hidden)]
struct StorageFieldsData {
    manager: crate::native_storage_listener_client::NativeStorageManagerListenerClient,
    // StorageManager.mResolver is captured before getServiceOrThrow("mount") and AppOps.
    resolver: crate::native_content_runtime::NativeContentResolver,
    threshold_settings: Mutex<Option<Arc<crate::native_content_settings_client::NativeAppStorageThresholdSettingsClient>>>,
    _appops: Option<NativeContextAppOpsManager>,
}

impl std::ops::Deref for StorageFields {
    type Target = StorageFieldsData;
    #[inline(always)]
    fn deref(&self) -> &StorageFieldsData { &self.storage }
}
impl std::ops::DerefMut for StorageFields {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut StorageFieldsData { &mut self.storage }
}
impl Drop for StorageFields {
    #[inline(never)]
    fn drop(&mut self) {
        // Initialized once at construction and retired exactly once here.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage) }
    }
}

/// Original cached fields plus this actual outer Context lease; the cache never stores this outward edge.
#[derive(Clone)]
pub struct NativeContextMediaSessionManager {
    _context: NativeApplicationContext,
    _fields: Arc<crate::native_media_session_manager::MediaSessionManager>,
}

#[derive(Clone)]
pub struct NativeContextVibratorManager {
    _context: NativeApplicationContext,
    fields: Arc<crate::native_vibrator_client::SystemVibratorManager>,
}
impl NativeContextVibratorManager {
    /// Same Context-cached SystemVibratorManager and its original ID-array cache.
    pub fn vibrator_ids(&self) -> crate::native_vibrator_client::Result<Option<Arc<crate::native_vibrator_client::VibratorIds>>> {
        self.fields.vibrator_ids()
    }
}
#[derive(Clone)]
pub struct NativeContextKeyguardManager {
    _context: NativeApplicationContext,
    _manager: native_keyguard_manager_client::KeyguardManager,
}
#[cfg(target_os = "android")]
impl NativeContextKeyguardManager {
    pub(crate) fn is_device_locked(&self, user: i32) -> Result<bool, native_handler_runtime::CallbackFailure> {
        crate::native_keyguard_manager::is_device_locked(self._manager.as_reference(), user,
            self._context.associated_display_id()?)
    }
}
struct LauncherAppsFields {
    callbacks: Arc<launcher_apps::LauncherCallbacks>,
    installer_delegates: Arc<crate::native_package_installer_client::session_callback_delegate::SessionDelegates>,
    _client: Option<native_launcher_apps_client::NativeLauncherAppsClient>,
    _package_manager: Option<Arc<PackageFields>>,
    _user_manager: Option<Arc<UserFields>>,
}
/// The original Context-cached LauncherApps object, including a legal null mService.
#[derive(Clone)]
pub struct NativeContextLauncherApps {
    _context: NativeApplicationContext,
    _fields: Arc<LauncherAppsFields>,
}
#[derive(Clone)]
pub struct NativeContextVibrator {
    _context: NativeApplicationContext,
    _fields: Arc<crate::native_vibrator_client::SystemVibrator>,
}
impl NativeContextVibrator {
    /// Same SystemVibrator with its original Context attribution and manager token.
    pub fn vibrate(&self, uid: i32, package: Option<&str>, effect: crate::native_vibrator_client::VibrationEffect,
        reason: Option<&str>, attributes: &crate::native_vibrator_client::VibrationAttributes,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        self._fields.vibrate(uid, self._context.associated_display_id()?, package, effect, reason, attributes)
    }

    /// Original areAllPrimitivesSupported on the same SystemVibrator info.
    pub fn all_primitives_supported(&self, primitives: &[i32]) -> crate::native_vibrator_client::Result<bool> {
        self._fields.all_primitives_supported(primitives)
    }

    /// Delegates to the same Context-cached SystemVibrator, preserving its manager/token.
    pub fn cancel(&self, usage_filter: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        self._fields.cancel(usage_filter)
    }
    /// Escaping public API reference of the same cached vibrator, preserving its
    /// actual Context root without placing that outward edge in the cache.
    pub fn sdk_reference(&self) -> native_vibrator_reference::VibratorReference {
        self._fields.sdk_reference(self._context.shared_native_reference())
    }
    /// Same cached SystemVibrator info query; not a direct HAL query or a constant capability.
    pub fn has_frequency_control(&self) -> crate::native_vibrator_client::Result<bool> {
        self._fields.has_frequency_control()
    }
    /// Same Context-cached SystemVibrator and original per-instance resource configuration.
    pub fn default_vibration_intensity(&self, usage: i32)
        -> Result<i32, native_system_resources_client::ResourceReadError> {
        self._fields.default_vibration_intensity(usage)
    }
    /// Same inherited Vibrator configuration, not a direct HAL query.
    pub fn haptic_channel_maximum_amplitude(&self)
        -> Result<f32, native_system_resources_client::ResourceReadError> {
        self._fields.haptic_channel_maximum_amplitude()
    }
}
// Trust uses StaticServiceFetcher, not any Context's State/Slot. Its one process-wide
// manager and cache are in the shared Trust artifact, not copied into each Framework image.
pub type NativeContextTrustManager = crate::native_trust_manager_client::TrustManager;
pub(super) fn trust_manager() -> binder::Result<Option<NativeContextTrustManager>> {
    crate::native_trust_manager_client::get_service(|| missing("trust")).map_err(service_manager_failure)
}
// Original COUNTRY_DETECTOR StaticServiceFetcher.mCachedInstance, in the one shared
// Registry owner. A miss is not a Context-local NOT_FOUND or a cached null result.
struct CountryFetcher {
    monitor: native_monitor_client::Monitor,
    cached: Mutex<Option<Arc<crate::native_country_detector::CountryDetector>>>,
}
static COUNTRY_FETCHER: once_cell::sync::Lazy<CountryFetcher> = once_cell::sync::Lazy::new(||
    CountryFetcher { monitor: native_monitor_client::Monitor::new(), cached: Mutex::new(None) });
pub(super) fn country_detector()
    -> Result<Option<Arc<crate::native_country_detector::CountryDetector>>, CallbackFailure> {
    let _guard = COUNTRY_FETCHER.monitor.enter();
    if lock_unpoisoned(&COUNTRY_FETCHER.cached).is_none() {
        // This is the existing nonblocking original ServiceManager getService/checkService
        // path. No NDK waitForService, lazy-start/retry loop or negative cache is added.
        if let Some(service) = context_aware_service_binder("country_detector")? {
            *lock_unpoisoned(&COUNTRY_FETCHER.cached) =
                Some(crate::native_country_detector::CountryDetector::new(service));
        }
    }
    // onServiceNotFound can reenter the same monitor; read the actual field after it returns.
    Ok(lock_unpoisoned(&COUNTRY_FETCHER.cached).clone())
}
#[derive(Clone)]
pub struct NativeContextStorageManager {
    _context: NativeApplicationContext,
    fields: Arc<StorageFields>,
}

impl NativeContextStorageManager {
    /// Original Context-cached manager's getWritablePrivateVolumes, not a Package/Storage
    /// readiness snapshot. The returned VolumeInfo objects retain their original allocation.
    pub fn writable_private_volumes(&self)
        -> Result<Vec<Arc<dyn crate::native_storage_listener_client::StorageVolumeInfo>>,
            native_handler_runtime::CallbackFailure> {
        self.fields.manager.writable_private_volumes()
    }
    /// Original VolumeInfo.buildStorageVolume consumes this SAME cached manager:
    /// findPrivateForEmulated/getBestVolumeDescription perform their live queries.
    pub fn build_storage_volume(&self,
        facts: crate::native_storage_listener_client::FrameworkVolumeBuildFacts)
        -> Result<crate::native_storage_listener_client::FrameworkStorageVolumeValue,
            native_handler_runtime::CallbackFailure> {
        crate::native_storage_listener_client::build_framework_storage_volume(facts, &self.fields.manager)
    }

    /// The original cached StorageManager's findPrivateForEmulated lookup, using the live
    /// VolumeInfo references supplied under StorageManagerService.mLock.
    pub fn find_private_for_emulated_in_snapshot(&self, emulated_id: &str,
        volumes: &[Arc<dyn crate::native_storage_listener_client::StorageVolumeInfo>])
        -> Option<Arc<dyn crate::native_storage_listener_client::StorageVolumeInfo>> {
        self.fields.manager.find_private_for_emulated_in_snapshot(emulated_id, volumes)
    }

    /// Live user of this exact ContextImpl; the cached manager does not own a user snapshot.
    pub(crate) fn context_user_id(&self) -> i32 { self._context.user_id() as i32 }
    /// The first read initializes Settings' provider holder using mResolver, then this cached
    /// StorageManager keeps the same holder for subsequent `getStorageLowBytes` calls.
    pub(crate) fn threshold_settings(&self)
        -> Arc<crate::native_content_settings_client::NativeAppStorageThresholdSettingsClient> {
        let mut slot = self.fields.threshold_settings.lock().unwrap_or_else(|error| error.into_inner());
        slot.get_or_insert_with(|| Arc::new(
            crate::native_content_settings_client::attach_app_storage_threshold_settings(
                self.fields.resolver.clone()))).clone()
    }
}

/// One ContextImpl cached StorageStatsManager, retaining its original outer Context and Binder.
#[derive(Clone)]
pub struct NativeContextStorageStatsManager {
    _context: NativeApplicationContext,
    _client: crate::native_storage_stats_client::StorageStatsManager,
}

/// One original Context-cached AppWidgetManager; its non-null service constructor
/// posts the original provider-inheritance query task to BackgroundThread.
#[derive(Clone)]
pub struct NativeContextAppWidgetManager {
    _context: NativeApplicationContext,
    _client: crate::native_appwidget_manager_client::AppWidgetManager,
}
impl NativeContextAppWidgetManager {
    /// Same cached original manager. Its own service query and dimension
    /// update order remain in AppWidgetManager, not in this Context facade.
    pub fn installed_providers_for_profile(&self,profile:Option<i32>)
        ->Result<crate::native_appwidget_manager_client::provider_info::ProviderList,CallbackFailure>{
        self._client.installed_providers_for_profile(1,profile,None)
    }
    pub fn installed_providers_for_package(&self,package:Option<&[u16]>,profile:Option<i32>)
        ->Result<crate::native_appwidget_manager_client::provider_info::ProviderList,CallbackFailure>{
        self._client.installed_providers_for_package(package,profile)
    }
}

/// One original Context-cached BatteryManager retaining both constructor Binder proxies.
#[derive(Clone)]
pub struct NativeContextBatteryManager {
    _context: NativeApplicationContext,
    _client: crate::native_battery_manager_client::BatteryManager,
}

impl NativeContextBatteryManager {
    /// Original Context-cached BatteryManager.isCharging call on the retained client.
    pub fn is_charging(&self) -> binder::Result<bool> { self._client.is_charging() }
}

/// This ContextImpl's cached DropBoxManager. The retained client selects the original local
/// IDropBoxManagerService interface when the published Binder is in-process.
#[derive(Clone)]
pub struct NativeContextDropBoxManager {
    context: NativeApplicationContext,
    client: Arc<crate::native_dropbox_manager_client::DropBoxManager>,
}

/// Preserves the service exception, Context target-SDK read, or original Throwable-log failure.
#[derive(Debug)]
pub enum DropBoxAddError {
    /// String.getBytes(UTF_8) failed while creating addText's byte array.
    Encoding(native_charset_utils::Utf8EncodeError),
    /// Original unchecked local exception or remote error rethrown from system_server.
    Service(binder::Status),
    /// The retained Context's ApplicationInfo could not be queried at the legacy catch site.
    Context(String),
    /// Throwable printing failed before the pre-N TransactionTooLarge catch could return.
    Logging { original: binder::Status, failure: crate::native_log_wtf::LogPrintFailure },
}
impl std::fmt::Display for DropBoxAddError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Encoding(error) => error.fmt(out),
            Self::Service(error) => error.fmt(out),
            Self::Context(error) => out.write_str(error),
            Self::Logging { original, failure } => write!(out, "{failure}; original: {original}"),
        }
    }
}
impl std::error::Error for DropBoxAddError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Encoding(error) => Some(error),
            Self::Service(error) => Some(error),
            Self::Context(_) => None,
            Self::Logging { failure, .. } => Some(failure),
        }
    }
}
impl NativeContextDropBoxManager {
    /// DropBoxManager.addData: only a remote TransactionTooLargeException for a target below N
    /// is logged and ignored. Every other checked RemoteException is rethrown from system_server;
    /// local service/runtime failures retain their original distinct status.
    // Keep the original Throwable printer's owned primary/suppressed failure inline; boxing
    // would add an allocation to the already-failing exception path.
    #[allow(clippy::result_large_err)]
    pub fn add_data(&self, tag: &str, data: &[u8], flags: i32) -> Result<(), DropBoxAddError> {
        match self.client.add_data(tag, data, flags) {
            Ok(()) => Ok(()),
            Err(error) => {
                if native_binder_death::is_remote_aidl_exception_status(&error) {
                    let transaction_too_large = error.raw_transaction_error()
                        == binder::StatusCode::FAILED_TRANSACTION as i32
                        && matches!(error.transaction_request_size(), Some(size) if size > 200 * 1024);
                    if transaction_too_large {
                        let target_sdk = self.context.application_target_sdk()
                            .map_err(DropBoxAddError::Context)?;
                        if target_sdk < 24 {
                            let Some(original) = error.local_exception() else {
                                return Err(DropBoxAddError::Service(error));
                            };
                            let Some(operations) = (unsafe { original.readout()
                                .cast::<native_throwable_print_abi::LocalExceptionReadout>().as_ref() })
                                else { return Err(DropBoxAddError::Service(error)); };
                            let view = native_throwable_print_abi::BorrowedException {
                                context: original.object(), operations: *operations,
                            };
                            let tag: Vec<u16> = "DropBoxManager".to_utf16_vec();
                            let text: Vec<u16> = "App sent too much data, so it was ignored"
                                .to_utf16_vec();
                            unsafe { crate::native_log_output::write_exception_utf16(
                                crate::native_log_output::MAIN, 6, &tag, &text, view) }
                                .map_err(|failure| DropBoxAddError::Logging {
                                    original: error, failure: failure.into(),
                                })?;
                            return Ok(());
                        }
                    }
                    return Err(DropBoxAddError::Service(
                        native_binder_death::remote_exception::rethrow_from_system_server(error)));
                }
                Err(DropBoxAddError::Service(error))
            }
        }
    }

    /// DropBoxManager.addText delegates to addData with UTF-8 and the original IS_TEXT bit.
    #[allow(clippy::result_large_err)]
    pub fn add_text(&self, tag: &str, text: &str) -> Result<(), DropBoxAddError> {
        self.add_data(tag, text.as_bytes(), crate::native_dropbox_manager_client::IS_TEXT)
    }

    /// DropBoxManager.addText with the original Java String's UTF-16 code units, including
    /// isolated surrogates. CharsetUtils supplies the shared UTF-8 conversion and its OOME;
    /// the resulting bytes follow exactly the same addData/target-SDK error path as addText.
    #[allow(clippy::result_large_err)]
    pub fn add_text_utf16(&self, tag: &str, text: &[u16]) -> Result<(), DropBoxAddError> {
        let bytes = native_charset_utils::to_utf8_bytes(text)
            .map_err(DropBoxAddError::Encoding)?;
        self.add_data(tag, &bytes, crate::native_dropbox_manager_client::IS_TEXT)
    }
}

struct InputManagerFields {
    global: crate::native_input_manager_global_client::InputManagerGlobal,
    stylus_pointer_icon_enabled: Mutex<Option<bool>>,
}

/// One ContextImpl CachedServiceFetcher InputManager, distinct from the process singleton.
#[derive(Clone)]
pub struct NativeContextInputManager {
    _outer_context: native_application_abi::SharedReference,
    context: NativeApplicationContext,
    fields: Arc<InputManagerFields>,
}
impl NativeContextInputManager {
    /// Same cached InputManagerGlobal's per-device LightsManager.getLights query.
    pub fn input_device_lights(&self, device_id: i32)
        -> Result<Vec<Option<crate::native_lights_manager_client::Light>>,
            crate::native_input_manager_global_client::Error> {
        self.fields.global.lights(device_id)
    }
    /// InputManager.isStylusPointerIconEnabled caches the first resource-or-sysprop result in
    /// this Context-cached manager, not in the process-wide InputManagerGlobal singleton.
    pub fn is_stylus_pointer_icon_enabled(&self, resource_id: u32) -> Result<bool, String> {
        if let Some(enabled) = *self.fields.stylus_pointer_icon_enabled.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) {
            return Ok(enabled);
        }
        let resource_enabled = self.context.context_boolean_classified(resource_id)
            .map_err(|error| error.to_string())?;
        let enabled = resource_enabled ||
            crate::native_input_manager_global_client::force_enable_stylus_pointer_icon()
                .map_err(|error| error.to_string())?;
        *self.fields.stylus_pointer_icon_enabled.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(enabled);
        Ok(enabled)
    }
    /// Original InputManager.getVelocityTrackerStrategy through the shared Global constructor.
    pub fn velocity_tracker_strategy(&self) -> Option<String> {
        self.fields.global.velocity_tracker_strategy()
    }

    /// Original lazy InputManager.getInputDeviceIds path.
    pub fn input_device_ids(&self) -> Result<Vec<i32>, crate::native_input_manager_global_client::Error> {
        self.fields.global.input_device_ids()
    }

    /// Same Global enabled query; the owner lease covers the synchronous Binder/local call.
    pub fn is_input_device_enabled(&self, id: i32)
        -> Result<bool, crate::native_input_manager_global_client::Error> {
        unsafe { crate::native_input_manager_global::device_enabled_for_platform(
            self.fields.global.borrowed_owner_handle(), id) }
            .map_err(crate::native_input_manager_global_client::Error::Binder)
    }

    /// Retains the complete original InputDevice Parcelable in the shared owner.
    pub fn input_device(&self, id: i32)
        -> Result<Option<crate::native_input_manager_global_client::InputDevice>, crate::native_input_manager_global_client::Error> {
        self.fields.global.input_device(id)
    }

    /// Same original descriptor lookup/cache; retain the canonical Framework value.
    pub fn input_device_by_descriptor(&self, descriptor: Option<&[u16]>)
        -> Result<Option<Arc<crate::native_input_manager_global::InputDevice>>, native_handler_runtime::CallbackFailure> {
        unsafe { crate::native_input_manager_global::device_by_descriptor_for_platform(
            self.fields.global.borrowed_owner_handle(), descriptor) }
    }

    /// Original listener registration, retaining callback object identity in the shared Global.
    pub fn register_input_device_listener(&self,
        listener: Arc<dyn crate::native_input_manager_global_client::InputDeviceListener>,
        handler: Option<&native_handler_runtime::Handler>)
        -> Result<(), crate::native_input_manager_global_client::Error> {
        self.fields.global.register_input_device_listener(listener, handler)
    }

    /// Original unregister removes this delegate's queued messages before releasing it.
    pub fn unregister_input_device_listener(&self,
        listener: &Arc<dyn crate::native_input_manager_global_client::InputDeviceListener>) {
        self.fields.global.unregister_input_device_listener(listener);
    }
}
impl std::ops::Deref for NativeContextStorageManager {
    type Target = crate::native_storage_listener_client::NativeStorageManagerListenerClient;
    fn deref(&self) -> &Self::Target { &self.fields.manager }
}

// PermissionEnforcer owns only its Context. Cache the instance identity here, and retain the
// Context in returned references rather than introducing a Context -> manager -> Context cycle.
struct PermissionEnforcerFields;
#[derive(Clone)]
pub struct NativeContextPermissionEnforcer {
    _fields: Arc<PermissionEnforcerFields>,
    context: NativeApplicationContext,
}
impl NativeContextPermissionEnforcer {
    /// Original allOf non-AppOps path: scan the complete permission list before checking,
    /// then stop at the first denial with the whole list in the SecurityException message.
    pub fn enforce_permissions_all_of(&self, permissions: &[&str], pid: i32, uid: i32) -> binder::Result<()> {
        for permission in permissions {
            if permission_to_op_code(Some(permission))? != -1 {
                return Err(binder::Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
                    Some("PermissionEnforcer allOf attribution/data-delivery branch is unfinished")));
            }
        }
        for permission in permissions {
            if self.context.check_permission(Some(permission), pid, uid)? != 0 {
                return Err(binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                    Some(format!("Access denied, requires: allOf={{{}}}", permissions.join(", ")))));
            }
        }
        Ok(())
    }
    /// PermissionEnforcer.enforcePermission(permission, pid, uid), not Context.enforceCalling.
    pub fn enforce_permission(&self, permission: &str, pid: i32, uid: i32) -> binder::Result<()> {
        if permission_to_op_code(Some(permission))? != -1 {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some("PermissionEnforcer attribution/data-delivery branch is unfinished")));
        }
        if self.context.check_permission(Some(permission), pid, uid)? != 0 {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                Some(&format!("Access denied, requires: {permission}"))));
        }
        Ok(())
    }
}
#[derive(Default)]
#[repr(transparent)]
pub(super) struct ContextServiceCache {
    storage: std::mem::ManuallyDrop<ContextServiceCacheData>,
}

// Keep the original fields in one owner-local destructor. Arc consumers only
// retire this transparent holder; no extra allocation or lifetime edge is added.
#[doc(hidden)]
#[derive(Default)]
pub(super) struct ContextServiceCacheData {
    state: Mutex<State>,
    changed: Condvar,
    // ContextImpl.mPackageManager uses its own unsynchronized lazy construction, not a fetcher gate.
    package: Mutex<Option<Arc<PackageFields>>>,
}

impl std::ops::Deref for ContextServiceCache {
    type Target = ContextServiceCacheData;
    #[inline(always)]
    fn deref(&self) -> &ContextServiceCacheData { &self.storage }
}
impl std::ops::DerefMut for ContextServiceCache {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut ContextServiceCacheData { &mut self.storage }
}
impl Drop for ContextServiceCache {
    #[inline(never)]
    fn drop(&mut self) {
        // Initialized once at construction and retired exactly once here.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage) }
    }
}

// Equivalent to the fetcher's finally publication, including an unwinding constructor. This
// guard owns no service and is disarmed only after publishing the result and notifying waiters.
struct Publication<'a, T> {
    cache: &'a ContextServiceCache,
    select: fn(&mut State) -> &mut Slot<T>,
    done: bool,
}
impl<T> Drop for Publication<'_, T> {
    fn drop(&mut self) {
        if !self.done {
            let mut state = lock_unpoisoned(&self.cache.state);
            let slot = (self.select)(&mut state);
            slot.value = None;
            slot.state = NOT_FOUND;
            self.cache.changed.notify_all();
        }
    }
}

struct PermissionFields {
    client: PermissionManagerClient,
    split_permissions: Mutex<Option<Arc<Vec<crate::native_permission_framework_client::NativeSplitPermission>>>>,
    // Original constructor-owned references, retained even though the current group query does
    // not call them. None remains possible; do not invent a replacement Package/Legacy service.
    _package_manager: Option<NativePackageClient>,
    _legacy: Option<Arc<LegacyPermissionManagerClient>>,
}

struct CheckerFields {
    client: PermissionCheckerClient,
    _package_manager: Option<Arc<PackageFields>>,
}

struct UserFields {
    service: binder::Strong<dyn INativeUser>,
    application_context: Option<super::ApplicationContext>,
    user_id: u32,
    profile_type_of_process_user: Mutex<Option<String>>,
    profile_type_cache: property_cache::PropertyInvalidatedCache,
    unlocked_cache: property_cache::PropertyInvalidatedCache,
    unlocking_or_unlocked_cache: property_cache::PropertyInvalidatedCache,
    user_properties_cache: property_cache::PropertyInvalidatedCache,
}

// DevicePolicyManager's non-parent constructor retains this Context and the original Binder.
// Its distinct ResourcesManager stores the same references, without querying Resources or
// DeviceConfig. Weak cache backedges replace collectible cycles; outward views retain Context.
struct DevicePolicyResourceFields {
    _context: std::sync::Weak<ContextServiceCache>,
    _service: binder::Strong<dyn INativeDevicePolicy>,
}
struct DevicePolicyFields {
    service: binder::Strong<dyn INativeDevicePolicy>,
    resources: DevicePolicyResourceFields,
    keyguard_features_cache: property_cache::PropertyInvalidatedCache,
}
/// The outward handle retains Context; the cached manager's base has a weak cache backedge.
/// No notification operation or reconstructed Context is exposed by this constructor view.
pub struct NativeContextNotificationManager {
    _context: NativeApplicationContext,
    _client: crate::native_notification_manager_client::NotificationManager,
}
impl NativeContextNotificationManager {
    pub fn zen_mode_config(&self) -> Result<Option<crate::native_notification_manager_client::ZenModeConfig>,
        native_handler_runtime::CallbackFailure> {
        self._client.zen_mode_config()
    }

    /// `NotificationManager.notifyAsUser` on this same Context-cached manager.  The Framework
    /// client resolves its static Binder before these Context package values are evaluated.
    pub fn notify_as_user(&self, tag: Option<&str>, id: i32,
        notification: &crate::native_notification::Notification, user_id: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self._client.notify_as_user(|| Ok((self._context.package_name(),
            self._context.op_package_name().map_err(
                native_binder_death::failure::status_to_callback_failure)?)),
            tag, id, notification, user_id)
    }

    /// `NotificationManager.cancelAsUser` retains getService→pkg→opPkg→user order.
    pub fn cancel_as_user(&self, tag: Option<&str>, id: i32, user_id: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self._client.cancel_as_user(|| Ok((self._context.package_name(),
            self._context.op_package_name().map_err(
                native_binder_death::failure::status_to_callback_failure)?)),
            tag, id, user_id)
    }

    /// The same manager's one-channel delete, used by SystemNotificationChannels.
    pub fn delete_notification_channel(&self, channel_id: &str)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self._client.delete_notification_channel(|| self._context.package_name(), channel_id)
    }

    /// The same manager's ordered, single-call channel-list registration.
    pub fn create_notification_channels(&self,
        channels: &mut [crate::native_notification_channel::NotificationChannel])
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self._client.create_notification_channels(|| self._context.package_name(), channels)
    }

    /// Same Context-cached NotificationManager and Framework-issued mutable
    /// Channel objects used by SystemUI NotificationChannels.createAll.
    pub fn create_notification_channel_references(&self,
        channels: &[native_notification_channel_sdk::ChannelReference])
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self._client.create_notification_channel_references(|| self._context.package_name(), channels)
    }
}

/// Context owns the cache; the original Manager and its Binder live in their shared owner.
#[derive(Clone)]
pub struct NativeContextBiometricManager {
    _context: NativeApplicationContext,
    _client: Arc<BiometricManager>,
}
impl NativeContextBiometricManager {
    /// Original method on this same Context-cached BiometricManager and AuthService.
    pub fn invalidate_authenticator_ids(&self, user: i32, from_sensor: i32,
        callback: Option<binder::Strong<dyn crate::native_biometric_interfaces::invalidation_callback::IInvalidationCallback>>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self._client.invalidate_authenticator_ids(user, from_sensor, callback)
    }
    /// Original nullable SIDs; only the actual null service produces a logged empty array.
    pub fn get_authenticator_ids(&self, user: i32)
        -> Result<Option<Vec<i64>>, native_handler_runtime::CallbackFailure> {
        self._client.get_authenticator_ids(user)
    }
}

/// Original Context cache view; only the outward handle holds the cache strongly.
pub struct NativeContextAppOpsManager {
    _context: NativeApplicationContext,
    client: native_appops_framework_client::AppOpsManager,
}
impl NativeContextAppOpsManager {
    /// Resolve this original system Context's cached manager, without an extra Context/cache.
    /// # Safety
    /// `services` is the unmodified ServiceContext issued by this ContextImpl owner.
    /// Its reference is retained throughout the call; foreign Reference layouts are forbidden.
    #[cfg(target_os = "android")]
    pub unsafe fn from_services(services: &native_service_context_client::ServiceContext)
        -> Result<Option<Self>, NativeAppOpsConstructionError> {
        (*services.reference.as_ptr().cast::<NativeApplicationContext>()).appops_manager()
    }
    /// Original noteOpNoThrow, not noteOp's additional MODE_ERRORED SecurityException policy.
    #[cfg(target_os = "android")]
    pub fn note_op_no_throw(&self, code: i32, uid: i32, package: Option<&str>, tag: Option<&str>,
        message: Option<&str>) -> binder::Result<i32> {
        unsafe { crate::native_appops_framework::note_op_no_throw(self.client.native_reference(),
            code, uid, package, tag, message) }
    }
    /// Proxy collection tests the SAME Context's UPDATE_APP_OPS_STATS permission only
    /// after an allowed SYNC note, at the original short-circuit expression.
    #[cfg(target_os = "android")]
    pub fn note_proxy_op_no_throw(&self, code: i32,
        source: &crate::native_attribution_source_client::StateObject, message: Option<&str>, skip_proxy: bool)
        -> binder::Result<i32> {
        unsafe { crate::native_appops_framework::note_proxy_op_no_throw(self.client.native_reference(),
            code, &source.to_wire(), message, skip_proxy, || {
                self._context.check_permission(Some("android.permission.UPDATE_APP_OPS_STATS"),
                    -1, native_process_uid::my_uid()).map(|result| result == 0)
            }) }
    }
    /// Full explicit-token start overload through this original cached Manager.
    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)]
    pub fn start_op_no_throw_with_token(&self, token: &binder::SpIBinder, code: i32,
        uid: i32, package: Option<&str>, start_if_default: bool, tag: Option<&str>,
        message: Option<&str>, flags: i32, chain_id: i32) -> binder::Result<i32> {
        unsafe { crate::native_appops_framework::start_op_no_throw(self.client.native_reference(),
            token, code, uid, package, start_if_default, tag, message, flags, chain_id) }
    }
    /// Original proxy start, including the SAME Context's post-success SYNC permission check.
    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)]
    pub fn start_proxy_op_no_throw(&self, token: &binder::SpIBinder, code: i32,
        source: &crate::native_attribution_source_client::StateObject, message: Option<&str>,
        skip_proxy: bool, proxy_flags: i32, proxied_flags: i32, chain_id: i32)
        -> binder::Result<i32> {
        unsafe { crate::native_appops_framework::start_proxy_op_no_throw(self.client.native_reference(),
            token, code, &source.to_wire(), message, skip_proxy, proxy_flags, proxied_flags,
            chain_id, || self._context.check_permission(
                Some("android.permission.UPDATE_APP_OPS_STATS"), -1, native_process_uid::my_uid())
                .map(|result| result == 0)) }
    }
    /// TelephonyPermissions' original OP_READ_CALL_LOG note through this cached manager.
    pub fn note_read_call_log(&self, uid: i32, package: &str, attribution: Option<&str>)
        -> Result<i32, native_appops_framework_client::QueryError> {
        self.client.note_op(6, uid, Some(package), attribution, None)
    }
    /// Original setRestriction through this Context's cached Framework manager.
    pub fn set_restriction(&self, code: i32, usage: i32, mode: i32,
        exceptions: Option<&[Option<String>]>)
        -> Result<(), native_appops_framework_client::QueryError> {
        self.client.set_restriction(code, usage, mode, exceptions)
    }
    /// Original Context attribution token is evaluated before entering Manager's catch.
    pub fn start_op_no_throw(&self, code: i32, uid: i32, package: &str)
        -> Result<i32, native_appops_framework_client::QueryError> {
        let token = self._context.attribution_source_token();
        self.client.start_op_no_throw(&token, code, uid, package)
    }
    /// Paired C view forwarding to this Context's existing shared AppOpsManager, without lookup.
    pub(super) unsafe fn get_historical_ops_raw(&self, request: *mut std::ffi::c_void,
        listener: *const native_appops_framework_client::HistoricalListener,
        complete: native_service_context_client::ModeResult, output: *mut std::ffi::c_void) {
        self.client.get_historical_ops_raw(request, listener, complete, output);
    }
    /// Original Context overload. Token lookup precedes the shared manager's try/catch.
    pub fn finish_op(&self, code: i32, uid: i32, package: Option<&str>, tag: Option<&str>)
        -> Result<(), native_appops_framework_client::QueryError> {
        let token = self._context.attribution_source_token();
        self.client.finish_op(&token, code, uid, package, tag)
    }
    pub fn check_package(&self, uid: i32, package: &str)
        -> Result<(), native_appops_framework_client::QueryError> {
        self.client.check_package(uid, package)
    }
    pub fn start_watching_started(&self, operations: &[i32], listener: &native_appops_framework_client::OperationListener)
        -> Result<(), native_appops_framework_client::QueryError> {
        self.client.start_watching_started(operations, listener)
    }
    /// Original Context-cached AppOpsManager startWatchingMode; the shared owner retains
    /// listener identity and consults the process Compatibility gate at call time.
    pub fn start_watching_mode(&self, op: i32, package: Option<&str>,
        listener: &native_appops_framework_client::ModeChangeListener)
        -> Result<(), native_appops_framework_client::QueryError> {
        self.client.start_watching_mode(op, package, listener)
    }
    /// Stop the same listener identity through this Context's cached manager.
    pub fn stop_watching_mode(&self,
        listener: &native_appops_framework_client::ModeChangeListener)
        -> Result<(), native_appops_framework_client::QueryError> {
        self.client.stop_watching_mode(listener)
    }
    pub fn stop_watching_started(&self, listener: &native_appops_framework_client::OperationListener)
        -> Result<(), native_appops_framework_client::QueryError> {
        self.client.stop_watching_started(listener)
    }
    pub fn start_watching_noted_on_handler(&self, operations: &[i32], handler: &native_handler_runtime::Handler,
        listener: &native_appops_framework_client::OperationListener)
        -> Result<(), native_appops_framework_client::QueryError> {
        self.client.start_watching_noted_on_handler(operations, handler, listener)
    }
    pub fn stop_watching_noted(&self, listener: &native_appops_framework_client::OperationListener)
        -> Result<(), native_appops_framework_client::QueryError> {
        self.client.stop_watching_noted(listener)
    }
    pub fn unsafe_check_op_raw_no_throw(&self, code: i32, uid: i32, package: &str)
        -> Result<i32, native_appops_framework_client::QueryError> {
        self.client.unsafe_check_op_raw_no_throw(code, uid, package)
    }
    pub fn unsafe_check_op(&self, code: i32, uid: i32, package: &str)
        -> Result<i32, native_appops_framework_client::QueryError> {
        self.client.unsafe_check_op(code, uid, package)
    }
    /// Original ordinary checkOpNoThrow; no raw mode or MODE_ERRORED throw adapter.
    pub fn unsafe_check_op_no_throw(&self, code: i32, uid: i32, package: &str)
        -> Result<i32, native_appops_framework_client::QueryError> {
        self.client.unsafe_check_op_no_throw(code, uid, package)
    }
}
#[derive(Debug)]
pub enum NativeAppOpsConstructionError {
    Framework(binder::Status),
    Pending(&'static str),
}
impl From<binder::Status> for NativeAppOpsConstructionError {
    fn from(error: binder::Status) -> Self { Self::Framework(error) }
}
impl std::fmt::Display for NativeAppOpsConstructionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Framework(error) => std::fmt::Display::fmt(error, f),
            Self::Pending(reason) => write!(f, "AppOpsManager construction incomplete: {}", reason),
        }
    }
}
impl std::error::Error for NativeAppOpsConstructionError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Framework(error) => Some(error), Self::Pending(_) => None }
    }
}
/// The cached FingerprintManager retains a weak cache backedge through the original Context
/// fields; only this outward handle retains the originating Context/service cache strongly.
#[derive(Clone)]
pub struct NativeContextFingerprintManager {
    _context: NativeApplicationContext,
    client: crate::native_fingerprint_manager::FingerprintManager,
}
impl std::ops::Deref for NativeContextFingerprintManager {
    type Target = crate::native_fingerprint_manager::FingerprintManager;
    fn deref(&self) -> &Self::Target { &self.client }
}
// FaceManager's selected constructor remains explicitly unpaired; this batch does not
// make a fake FaceManager available merely by completing FingerprintManager.
#[derive(Clone)]
pub enum NativeContextFaceManager {}

/// Context-cached reference to framework-connectivity's shared Manager owner.
#[derive(Clone)]
pub struct NativeContextConnectivityManager {
    _context: NativeApplicationContext,
    client: native_connectivity_manager_client::ConnectivityManager,
}
pub use native_connectivity_manager_client::NetworkInfo as NativeContextNetworkInfo;
pub use native_dns_resolver_service_manager_client::DnsResolverServiceManager;
pub use crate::native_system_config_manager::SystemConfigManager;
/// This Context's cached PacProxyManager. Outward references retain its original outer Context.
#[derive(Clone)]
pub struct NativeContextPacProxyManager {
    _context: NativeApplicationContext,
    client: native_pac_proxy_manager_client::PacProxyManager,
}
impl NativeContextPacProxyManager {
    pub fn add_pac_proxy_installed_listener(&self,
        listener: &native_pac_proxy_manager_client::PacProxyInstalledListener)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.client.add_pac_proxy_installed_listener(listener).map_err(pac_proxy_failure)
    }
    pub fn remove_pac_proxy_installed_listener(&self,
        listener: &native_pac_proxy_manager_client::PacProxyInstalledListener)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.client.remove_pac_proxy_installed_listener(listener).map_err(pac_proxy_failure)
    }
}
fn pac_proxy_failure(error: binder::Status) -> native_handler_runtime::CallbackFailure {
    // Original PacProxyManager catches RemoteException and rethrows from system_server.
    // Preserve the shared proxy's exception carrier, including local non-remote failures.
    match native_binder_death::proxy::into_uncaught_exception(error) {
        Ok(original) => unsafe { native_handler_runtime::CallbackFailure::from_uncaught(original) },
        Err(error) => native_handler_runtime::CallbackFailure::new(error),
    }
}
impl NativeContextConnectivityManager {
    /// Borrows this Context cache's same manager for platform Rust consumers. No new lookup.
    pub fn as_manager(&self) -> &native_connectivity_manager_client::ConnectivityManager {
        &self.client
    }
    pub(super) fn sdk_reference(&self) -> native_application_abi::Reference { self.client.reference() }
    /// NPMS's synchronous snapshot-list consumer. The current CS live-agent table is read;
    /// a nonempty table cannot be projected until its actual NetworkStateSnapshot owner exists.
    pub fn get_all_network_state_snapshots_count(&self) -> binder::Result<usize> {
        self.client.get_all_network_state_snapshots_count()
    }
    /// Registration belongs to this cached Manager's shared callback authority.
    pub fn register_network_callback(&self,
        request: &native_network_request_client::NetworkRequest,
        callback: &native_connectivity_manager_client::NetworkCallbackHandle)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.client.register_network_callback(request, callback)
    }
    /// Three-argument original overload for MultipathPolicyTracker's existing NPMS Handler.
    pub fn register_network_callback_on_handler(&self,
        request: &native_network_request_client::NetworkRequest,
        callback: &native_connectivity_manager_client::NetworkCallbackHandle,
        handler: &native_handler_runtime::Handler)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.client.register_network_callback_on_handler(request, callback, handler)
    }
    pub fn unregister_network_callback(&self,
        callback: &native_connectivity_manager_client::NetworkCallbackHandle)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.client.unregister_network_callback(callback)
    }

    /// Forward through this Context's original cached ConnectivityManager instance.
    pub fn update_metered_network_allow_list(&self, uid: i32, add: bool) -> binder::Result<()> {
        self.client.update_metered_network_allow_list(uid, add)
    }
    pub fn update_metered_network_deny_list(&self, uid: i32, add: bool) -> binder::Result<()> {
        self.client.update_metered_network_deny_list(uid, add)
    }
    pub fn set_uid_firewall_rule(&self, chain: i32, uid: i32, rule: i32) -> binder::Result<()> {
        self.client.set_uid_firewall_rule(chain, uid, rule)
    }
    pub fn replace_firewall_chain(&self, chain: i32, uids: &[i32]) -> binder::Result<()> {
        self.client.replace_firewall_chain(chain, uids)
    }
    pub fn set_firewall_chain_enabled(&self, chain: i32, enable: bool) -> binder::Result<()> {
        self.client.set_firewall_chain_enabled(chain, enable)
    }
    /// Original synchronous Manager query; null network and Binder failures remain distinct.
    pub fn get_active_network_info(&self)
        -> Result<Option<NativeContextNetworkInfo>, native_handler_runtime::CallbackFailure> {
        self.client.get_active_network_info().map_err(|error| {
            match native_binder_death::proxy::into_uncaught_exception(error) {
                Ok(original) => unsafe { native_handler_runtime::CallbackFailure::from_uncaught(original) },
                Err(error) => native_handler_runtime::CallbackFailure::new(error),
            }
        })
    }
}

/// Outward lease keeps the originating Context alive without a cache back-reference cycle.
#[derive(Clone)]
pub struct NativeContextWifiManager {
    _context: NativeApplicationContext,
    client: native_wifi_manager::WifiManager,
}
impl NativeContextWifiManager {
    pub fn is_enhanced_power_reporting_supported(&self) -> binder::Result<bool> {
        self.client.is_enhanced_power_reporting_supported()
    }
    pub fn get_wifi_activity_energy_info_async(&self,
        energy_calculator: Arc<native_wifi_manager::EnergyCalculatorCallback>,
        on_info: Arc<native_wifi_manager::ActivityInfoCallback>) -> binder::Result<()> {
        self.client.get_wifi_activity_energy_info_async(energy_calculator, on_info)
    }
}

/// Keep implementation boundaries separate from actual Android/Framework errors.
#[derive(Debug)]
pub enum NativeBiometricConstructionError {
    Framework(binder::Status),
    Original(CallbackFailure),
    Pending(&'static str),
}
impl From<binder::Status> for NativeBiometricConstructionError {
    fn from(error: binder::Status) -> Self { Self::Framework(error) }
}
impl From<CallbackFailure> for NativeBiometricConstructionError {
    fn from(error: CallbackFailure) -> Self { Self::Original(error) }
}

/// The original Context-cached, non-parent DevicePolicyManager view.
pub struct NativeContextDevicePolicyManager {
    _context: NativeApplicationContext,
    fields: Arc<DevicePolicyFields>,
}
impl NativeContextDevicePolicyManager {
    pub fn report_password_attempt(&self, user: i32, matched: bool) -> binder::Result<()> {
        if matched { self.fields.service.reportSuccessfulPasswordAttempt(user) }
        else { self.fields.service.reportFailedPasswordAttempt(user) }
    }
    pub fn report_keyguard_event(&self, user: i32, secured: bool) -> binder::Result<()> {
        if secured { self.fields.service.reportKeyguardSecured(user) }
        else { self.fields.service.reportKeyguardDismissed(user) }
    }
    pub fn is_secondary_lockscreen_enabled(&self, user: i32) -> binder::Result<bool> {
        self.fields.service.isSecondaryLockscreenEnabled(user)
    }

    /// Original maximum time for the aggregate non-parent policy and explicit user.
    pub fn maximum_time_to_lock(&self, user: i32) -> binder::Result<i64> {
        self.fields.service.getMaximumTimeToLock(user).map_err(|status| {
            if native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else {
                status
            }
        })
    }

    /// Original read on this manager's retained DPMS endpoint.
    pub fn device_owner_component_on_any_user(&self)->binder::Result<Option<
        native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyComponent::NativeDevicePolicyComponent>>{
        self.fields.service.getDeviceOwnerComponentOnAnyUser().map_err(|status|
            if native_binder_death::is_remote_aidl_exception_status(&status){
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            }else{status})
    }
    /// Original profile-owner read; nullable return remains nullable.
    pub fn profile_owner_component_as_user(&self,user:i32)->binder::Result<Option<
        native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeDevicePolicyComponent::NativeDevicePolicyComponent>>{
        self.fields.service.getProfileOwnerComponentAsUser(user).map_err(|status|
            if native_binder_death::is_remote_aidl_exception_status(&status){
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            }else{status})
    }
    /// Original DevicePolicyManager.disableLocalCaches(): disable only this
    /// process's DPM Config and its present/future named children. DPMS invokes
    /// this at its constructor's first statement, before manager construction.
    pub fn disable_local_caches() {
        super::device_policy_cache_config::disable_all_for_current_process();
    }

    /// Original aggregate/non-parent query, with this DPM's eight-entry IpcDataCache.
    pub fn keyguard_disabled_features(&self, user: i32) -> Result<i32, CallbackFailure> {
        use property_cache::QueryError;
        // The original Pair(null, user) has exactly this equality-significant user field.
        // Negative IDs do not bypass this cache; DPMS owns the nonnegative check on misses.
        let result = self.fields.keyguard_features_cache.query(&user.to_le_bytes(), false, || {
            self.fields.service.getKeyguardDisabledFeatures(user)
                .map(|value| Some(value.to_le_bytes().to_vec()))
        }).map_err(|error| match error {
            QueryError::Recompute(status) => native_binder_death::failure::status_to_callback_failure(
                if native_binder_death::is_remote_aidl_exception_status(&status) {
                    native_binder_death::remote_exception::rethrow_from_system_server(status)
                } else { status }),
            QueryError::Protocol(code) => CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, format!("DPM keyguard cache protocol {code}"))),
        })?;
        match result.as_deref() {
            Some([a, b, c, d]) => Ok(i32::from_le_bytes([*a, *b, *c, *d])),
            _ => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "DPM keyguard cache did not return its original integer"))),
        }
    }
    /// This manager's same ResourcesManager and Context, not a second DPM/service lookup.
    #[cfg(target_os = "android")]
    pub fn resources(&self) -> NativeContextDevicePolicyResources {
        NativeContextDevicePolicyResources { context: self._context.clone(), fields: self.fields.clone() }
    }
    /// Original isDeviceOwnerAppOnCallingUser: null package short-circuits before IPC,
    /// then compares against getDeviceOwnerComponent(true)'s package only.
    pub fn is_device_owner_app(&self, package: Option<&str>) -> binder::Result<bool> {
        let Some(package) = package else { return Ok(false); };
        let owner = self.fields.service.getDeviceOwnerComponentOnCallingUser()
            .map_err(|status| if native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status })?;
        Ok(owner.map_or(false, |component| component.packageName == package))
    }
    pub(super) fn managed_subscriptions_policy(&self) -> binder::Result<i32> {
        // Only the original non-parent Context constructor is exposed. Keep the selected
        // Binder: DPM has no death-triggered relookup, local policy default, or retry here.
        self.fields.service.getManagedSubscriptionsPolicy()
    }
}

/// Original DevicePolicyResourcesManager view, retaining its constructor's same Context/Binder.
#[cfg(target_os = "android")]
pub struct NativeContextDevicePolicyResources {
    context: NativeApplicationContext,
    fields: Arc<DevicePolicyFields>,
}
#[cfg(target_os = "android")]
impl NativeContextDevicePolicyResources {
    /// Original three-key getDrawable with a caller-supplied same-object default result.
    /// The cached DPM Binder, configured package Resources and Context Theme are each
    /// retained through their actual synchronous call; no Resources or provider state
    /// is copied into this view. The generic projection preserves the default
    /// Supplier's original nullable result without decoding a foreign Drawable.
    pub fn get_drawable<T>(&self, id: &str, style: &str, source: &str,
        disabled: impl FnOnce() -> Result<bool, native_handler_runtime::CallbackFailure>,
        loaded: impl FnOnce(Option<DrawableInstanceHandle>) -> T,
        default: impl FnOnce() -> Result<T,
            native_handler_runtime::CallbackFailure>)
        -> Result<T,
            native_handler_runtime::CallbackFailure> {
        if id == "UNDEFINED" || disabled()? {
            return default();
        }
        let resource = match self.fields.resources._service.getDrawable(id, style, source) {
            Ok(resource) => resource,
            Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
                let error = native_binder_death::failure::status_to_callback_failure(error);
                dpm_log_failure(crate::native_log_output::MAIN, "DevicePolicyResourcesManager",
                    "Error getting the updated drawable from DevicePolicyManagerService.", &error)?;
                return default();
            }
            Err(error) => return Err(native_binder_death::failure::status_to_callback_failure(error)),
        };
        let Some(resource) = resource else { return default(); };
        let drawable = (|| {
            let resources = self.configured_resource(&resource)?;
            // Original context.getTheme is evaluated after both the configured package
            // lookup and name verification. It need not belong to that package's assets.
            let theme = self.context.get_theme_classified()
                .map_err(DpmResourceFailure::Original)?;
            unsafe { crate::native_system_resources::reference_drawable_for_density(
                resources.borrowed_handle(), resource.resourceId as u32, 0,
                theme.borrowed_handle()) }
                .map_err(|error| DpmResourceFailure::Original(dpm_resource_error(error)))
        })();
        match drawable {
            Ok(drawable) => Ok(loaded(drawable)),
            Err(error) => {
                let (error, missing_package) = match error {
                    DpmResourceFailure::MissingPackage(error) => (error, true),
                    DpmResourceFailure::Original(error) => (error, false),
                };
                let caught = missing_package || error.uncaught().map(DpmExceptionLease)
                    .map_or(false, |lease| !lease.0.readout.context.is_null()
                        && lease.0.readout.operations.runtime_exception
                        && !lease.0.readout.operations.java_error);
                if !caught { return Err(error); }
                dpm_log_failure(crate::native_log_output::SYSTEM, "DevicePolicyManager",
                    &format!("Unable to load drawable resource {}", resource.resourceName), &error)?;
                default()
            }
        }
    }

    /// Original unformatted getString. The supplied DeviceConfig is the actual process API
    /// source; a default loader is evaluated once, only in the original fallback branches.
    pub fn get_string(&self, id: &str,
        disabled: impl FnOnce() -> Result<bool, native_handler_runtime::CallbackFailure>,
        default: impl FnOnce() -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure>)
        -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        if id == "UNDEFINED" || disabled()? {
            return default();
        }
        let resource = match self.fields.resources._service.getString(id) {
            Ok(resource) => resource,
            Err(error) if native_binder_death::is_remote_aidl_exception_status(&error) => {
                let error = native_binder_death::failure::status_to_callback_failure(error);
                dpm_log_failure(crate::native_log_output::MAIN, "DevicePolicyResourcesManager",
                    "Error getting the updated string from DevicePolicyManagerService.", &error)?;
                return default();
            }
            Err(error) => return Err(native_binder_death::failure::status_to_callback_failure(error)),
        };
        let Some(resource) = resource else { return default(); };
        match self.load_string(&resource) {
            Ok(string) => Ok(Some(string)),
            Err(error) => {
                let (error, missing_package) = match error {
                    DpmResourceFailure::MissingPackage(error) => (error, true),
                    DpmResourceFailure::Original(error) => (error, false),
                };
                let caught = missing_package || error.uncaught().map(DpmExceptionLease)
                    .map_or(false, |lease| !lease.0.readout.context.is_null()
                        && lease.0.readout.operations.runtime_exception && !lease.0.readout.operations.java_error);
                if !caught { return Err(error); }
                dpm_log_failure(crate::native_log_output::SYSTEM, "DevicePolicyManager",
                    &format!("Unable to load string resource {}", resource.resourceName), &error)?;
                default()
            }
        }
    }

    fn load_string(&self, resource: &native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeParcelableResource::NativeParcelableResource)
        -> Result<Vec<u16>, DpmResourceFailure> {
        let resources = self.configured_resource(resource)?;
        resources.text(resource.resourceId as u32)
            .map_err(|error| DpmResourceFailure::Original(dpm_resource_error(error)))
    }

    // ParcelableResource's original getAppResourcesWithCallersConfiguration followed
    // by verifyResourceName. String and Drawable use this same owner route, not another
    // Context/PM cache, and preserve identical lookup and failure prefixes.
    fn configured_resource(&self, resource: &native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeParcelableResource::NativeParcelableResource)
        -> Result<native_system_resources_client::Resources, DpmResourceFailure> {
        let pm = self.context.package_manager()
            .map_err(|error| DpmResourceFailure::Original(native_binder_death::failure::status_to_callback_failure(error)))?
            .ok_or_else(|| DpmResourceFailure::Original(super::context_failure::null_pointer()))?;
        // Same cached PM/ApplicationInfo and flags as ParcelableResource's real load helper.
        let info = pm.fields.client.application_info(&resource.packageName, 0x0000_2000 | 0x0000_0400,
            self.context.user_id() as i32)
            .map_err(|error| DpmResourceFailure::Original(native_binder_death::failure::status_to_callback_failure(
                if native_binder_death::is_remote_aidl_exception_status(&error) {
                    native_binder_death::remote_exception::rethrow_from_system_server(error)
                } else { error })))?
            .ok_or_else(|| DpmResourceFailure::MissingPackage(super::context_failure::package_name_not_found(&resource.packageName)))?;
        let info = info.resources.as_ref().ok_or_else(|| DpmResourceFailure::Original(
            super::context_failure::boundary("ApplicationInfo has no resource paths")))?;
        let caller_resources = self.context.context_resources().map_err(|error|
            DpmResourceFailure::Original(dpm_resource_error(error)))?
            .ok_or_else(|| DpmResourceFailure::Original(super::context_failure::null_pointer()))?;
        let configuration = unsafe { crate::native_system_resources::reference_configuration(caller_resources.borrowed_handle()) }
            .map_err(|error| DpmResourceFailure::Original(dpm_resource_error(error)))?;
        let resources = pm.resources_for_resolved_application_configured_optional(info, Some(&configuration))
            .map_err(DpmResourceFailure::Original)?
            .ok_or_else(|| DpmResourceFailure::MissingPackage(super::context_failure::package_name_not_found(&resource.packageName)))?;
        let resources_reference = native_system_resources_client::Resources::from_package(resources);
        let name = unsafe { crate::native_system_resources::reference_resource_name(
            resources_reference.borrowed_handle(), resource.resourceId as u32) }
            .map_err(|error| DpmResourceFailure::Original(dpm_resource_error(error)))?;
        if name != resource.resourceName {
            return Err(DpmResourceFailure::Original(native_throwable_sdk::illegal_state_message(Some(
                &format!("Current resource name {} for resource id {} has changed from the previously stored resource name {}.",
                    name, resource.resourceId, resource.resourceName).to_utf16_vec()))));
        }
        Ok(resources_reference)
    }
}
#[cfg(target_os = "android")]
enum DpmResourceFailure {
    MissingPackage(native_handler_runtime::CallbackFailure),
    Original(native_handler_runtime::CallbackFailure),
}
#[cfg(target_os = "android")]
struct DpmExceptionLease(native_thread_client::UncaughtFailure);
#[cfg(target_os = "android")]
impl Drop for DpmExceptionLease {
    fn drop(&mut self) { unsafe {
        (self.0.error.destroy.expect("same Throwable lease"))(self.0.error.payload);
    } }
}
#[cfg(target_os = "android")]
fn dpm_resource_error(mut error: native_system_resources_client::ResourceReadError)
    -> native_handler_runtime::CallbackFailure {
    match error.original.take() {
        Some(original) => native_binder_death::failure::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
        None => native_handler_runtime::CallbackFailure::new(error),
    }
}
#[cfg(target_os = "android")]
fn dpm_log_failure(buffer: i32, tag: &str, message: &str,
    error: &native_handler_runtime::CallbackFailure) -> Result<(), native_handler_runtime::CallbackFailure> {
    let Some(lease) = error.uncaught().map(DpmExceptionLease) else { return Err(error.clone()); };
    if lease.0.readout.context.is_null() { return Err(error.clone()); }
    unsafe { crate::native_log_output::write_exception_utf16(buffer, 6,
        &tag.to_utf16_vec(), &message.to_utf16_vec(), lease.0.readout) }
        .map(|_| ()).map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
}

// SubscriptionManager's current constructor only stores Context. The cache backreference is
// weak to replace Java's collectible cycle; the outward Telephony view or rooted Application
// retains that exact Context. This constructor reference exposes no wider Subscription API.
struct SubscriptionFields { _context: std::sync::Weak<ContextServiceCache> }

/// View of the same Context-cached SubscriptionManager used by the application ABI.
#[derive(Clone)]
pub struct NativeContextSubscriptionManager {
    _context: NativeApplicationContext,
    _fields: Arc<SubscriptionFields>,
}
impl NativeContextSubscriptionManager {
    /// Original all-info query, preserving nullable list elements and this manager's Context.
    pub fn all_subscription_info_list(&self)
        -> binder::Result<Vec<Option<crate::native_subscription_manager_client::ActiveSubscriptionInfo>>> {
        crate::native_subscription_manager_client::all_subscription_info_list(
            || self._context.op_package_name(), self._context.attribution_tag())
    }
    /// Nullable original visible-list query, using this same manager's Context identity.
    pub fn active_subscription_info_list(&self)
        -> binder::Result<Option<Vec<crate::native_subscription_manager_client::ActiveSubscriptionInfo>>> {
        crate::native_subscription_manager_client::active_subscription_info_list(
            || self._context.op_package_name(), self._context.attribution_tag())
    }
    /// Reached explicit r -> r.run() executor; construction on BackgroundThread does not
    /// schedule incoming callbacks there. RegistryManager owns the per-instance listener map.
    pub fn add_on_subscriptions_changed_listener_direct(&self,
        listener: &crate::native_subscription_manager_client::OnSubscriptionsChangedListener) -> binder::Result<()> {
        let package = self._context.op_package_name()?;
        let registry = self._context.services.telephony_registry_fields(&self._context)?;
        if let Some(registry) = registry {
            registry.subscriptions.add_direct(listener, || self._context.op_package_name(),
                self._context.attribution_tag())
        } else {
            crate::native_log_output::error(1 /* RADIO */, "SubscriptionManager", &format!(
                "addOnSubscriptionsChangedListener: pkgname={package} failed to be added due to TELEPHONY_REGISTRY_SERVICE being unavailable."));
            listener.on_add_listener_failed();
            Ok(())
        }
    }
    /// Explicit r -> handler.post(r) executor supplied by NetworkStatsService.
    pub fn add_on_subscriptions_changed_listener_with_handler_post(&self,
        handler: &native_handler_runtime::Handler,
        listener: &crate::native_subscription_manager_client::OnSubscriptionsChangedListener)
        -> binder::Result<()> {
        let package = self._context.op_package_name()?;
        let registry = self._context.services.telephony_registry_fields(&self._context)?;
        if let Some(registry) = registry {
            registry.subscriptions.add_with_handler_post(listener, handler,
                || self._context.op_package_name(), self._context.attribution_tag())
        } else {
            crate::native_log_output::error(1 /* RADIO */, "SubscriptionManager", &format!(
                "addOnSubscriptionsChangedListener: pkgname={package} failed to be added due to TELEPHONY_REGISTRY_SERVICE being unavailable."));
            let listener = listener.clone();
            match native_handler_runtime::HandlerExecutor::new(handler)
                .execute(move || listener.on_add_listener_failed()) {
                Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
                Err(native_handler_runtime::HandlerError::CallbackFailed(error)) =>
                    Err(native_binder_death::failure::callback_failure_to_status(error)),
                Err(error) => Err(native_binder_death::failure::callback_failure_to_status(
                    native_handler_runtime::CallbackFailure::new(error))),
            }
        }
    }
    /// NetworkPolicy's explicit HandlerExecutor differs from NetworkStats' Handler.post lambda:
    /// a closed queue throws RejectedExecutionException instead of silently dropping the task.
    pub fn add_on_subscriptions_changed_listener_with_handler_executor(&self,
        handler: &native_handler_runtime::Handler,
        listener: &crate::native_subscription_manager_client::OnSubscriptionsChangedListener)
        -> binder::Result<()> {
        let package = self._context.op_package_name()?;
        let registry = self._context.services.telephony_registry_fields(&self._context)?;
        if let Some(registry) = registry {
            registry.subscriptions.add_with_handler_executor(listener, handler,
                || self._context.op_package_name(), self._context.attribution_tag())
        } else {
            crate::native_log_output::error(1 /* RADIO */, "SubscriptionManager", &format!(
                "addOnSubscriptionsChangedListener: pkgname={package} failed to be added due to TELEPHONY_REGISTRY_SERVICE being unavailable."));
            let listener = listener.clone();
            native_handler_runtime::HandlerExecutor::new(handler)
                .execute_fallible_classified("android.os.Handler", move || {
                    listener.on_add_listener_failed();
                    Ok(())
                })
                .map_err(|error| match error {
                    native_handler_runtime::HandlerError::CallbackFailed(original) =>
                        native_binder_death::failure::callback_failure_to_status(original),
                    error => native_binder_death::failure::callback_failure_to_status(
                        native_handler_runtime::CallbackFailure::new(error)),
                })
        }
    }
    /// Original null-listener return and remove-after-success manager behavior.
    pub fn remove_on_subscriptions_changed_listener(&self,
        listener: Option<&crate::native_subscription_manager_client::OnSubscriptionsChangedListener>) -> binder::Result<()> {
        let Some(listener) = listener else { return Ok(()); };
        let _package = self._context.op_package_name()?;
        if let Some(registry) = self._context.services.telephony_registry_fields(&self._context)? {
            registry.subscriptions.remove(listener, || self._context.op_package_name())?;
        }
        Ok(())
    }
    /// The same instance's getActiveSubscriptionInfo, before any field projection.
    pub fn active_subscription_info(&self, sub_id: i32)
        -> binder::Result<Option<crate::native_subscription_manager_client::ActiveSubscriptionInfo>> {
        crate::native_subscription_manager_client::active_subscription_info(sub_id,
            || self._context.op_package_name(), self._context.attribution_tag())
    }
    /// Subscription and logical slot IDs from the original complete active records.
    pub fn complete_active_subscription_slots(&self)
        -> binder::Result<Vec<Option<(i32, i32)>>> {
        crate::native_subscription_manager_client::complete_active_subscription_slots(
            || self._context.op_package_name(), self._context.attribution_tag())
    }
    /// Actual Context retained by this cached manager, including an attributed derived base.
    pub fn active_subscription_sim_slot(&self, sub_id: i32) -> binder::Result<Option<i32>> {
        crate::native_subscription_manager_client::active_subscription_sim_slot(sub_id,
            || self._context.op_package_name(), self._context.attribution_tag())
    }
    /// Original static SubscriptionManager entry, sharing the same query cache across Contexts.
    pub fn default_subscription_id() -> binder::Result<i32> {
        crate::native_subscription_manager_client::default_subscription_id()
    }
    /// Complete, not visible-only, IDs; missing service and checked remote errors remain empty.
    pub fn complete_active_subscription_id_list(&self) -> binder::Result<Vec<i32>> {
        crate::native_subscription_manager_client::complete_active_subscription_id_list()
    }
}
/// The original Context-cached TelecomManager. An outward view roots the caller only when
/// the constructor selected it; otherwise the manager itself retains the Application.
#[derive(Clone)]
pub struct NativeContextTelecomManager {
    pub(super) _fallback_context: Option<NativeApplicationContext>,
    // Borrowed constructor-selected identity. `_manager` retains the original Application
    // Reference; this projection does not allocate another Context or cache.
    pub(super) _application_context: Option<super::ApplicationContext>,
    pub(super) _manager: Arc<crate::native_telecom_manager_client::TelecomManager>,
}
struct TelecomFields {
    manager: Arc<crate::native_telecom_manager_client::TelecomManager>,
    application: Option<super::ApplicationContext>,
}

struct TelephonyFields {
    selected_context: TelephonyContext,
    attribution_tag: Option<String>,
    _subscription: Option<native_application_abi::SharedReference>,
    _sub_id: i32,
    registry: Mutex<Option<native_application_abi::SharedReference>>,
}
#[derive(Clone)]
enum TelephonyContext {
    Caller,
    Application(super::ApplicationContext),
    Attributed(Arc<native_application_abi::Context>),
}
impl TelephonyContext {
    fn view(&self, caller: &NativeApplicationContext) -> native_application_abi::Context {
        match self {
            Self::Caller => caller.for_application_attach(),
            Self::Application(application) => application.context_view(),
            Self::Attributed(context) => context.as_ref().clone(),
        }
    }
    fn registry(&self, caller: &NativeApplicationContext)
        -> binder::Result<Option<native_application_abi::Reference>> {
        match self {
            Self::Caller => caller.telephony_registry_manager_reference(),
            Self::Application(application) => application.telephony_registry_manager(),
            Self::Attributed(context) => {
                unsafe extern "C" fn receive(output: *mut std::ffi::c_void, value: native_application_abi::Reference) {
                    *output.cast::<Option<native_application_abi::Reference>>() = Some(value);
                }
                let mut value = None;
                let error = unsafe { (context.telephony_registry_manager)(context.object.as_ptr(),
                    (&mut value as *mut Option<native_application_abi::Reference>).cast(), receive) };
                callback_result(error)?;
                Ok(value)
            }
        }
    }
    fn op_package_name(&self, caller: &NativeApplicationContext) -> binder::Result<String> {
        match self {
            Self::Caller => caller.op_package_name(),
            Self::Application(application) => application.op_package_name(),
            Self::Attributed(context) => {
                let mut package = String::new();
                let error = unsafe { (context.op_package_name)(context.object.as_ptr(),
                    (&mut package as *mut String).cast(), receive_text) };
                callback_result(error)?;
                Ok(package)
            }
        }
    }
}
fn callback_result(error: *mut std::ffi::c_void) -> binder::Result<()> {
    if error.is_null() { Ok(()) } else {
        Err(native_binder_death::failure::callback_failure_to_status(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(error) }))
    }
}
pub(super) fn context_attribution_tag(context: &native_application_abi::Context) -> Option<String> {
    unsafe extern "C" fn receive(output: *mut std::ffi::c_void, text: *const u8, length: usize, present: bool) {
        *output.cast::<Option<String>>() = if present { Some(std::str::from_utf8_unchecked(
            if length == 0 { &[] } else { std::slice::from_raw_parts(text, length) }).to_owned()) }
            else { None };
    }
    let mut tag = None;
    unsafe { (context.attribution_tag)(context.object.as_ptr(),
        (&mut tag as *mut Option<String>).cast(), receive); }
    tag
}
fn attributed_context(context: &native_application_abi::Context, tag: Option<&str>)
    -> binder::Result<native_application_abi::Context> {
    unsafe extern "C" fn receive(output: *mut std::ffi::c_void, context: native_application_abi::Context) {
        *output.cast::<Option<native_application_abi::Context>>() = Some(context);
    }
    let mut result = None;
    let error = unsafe { (context.create_attribution_context)(context.object.as_ptr(),
        tag.map_or(std::ptr::null(), |tag| tag.as_ptr()), tag.map_or(0, str::len), tag.is_some(),
        (&mut result as *mut Option<native_application_abi::Context>).cast(), receive) };
    callback_result(error)?;
    Ok(result.expect("paired synchronous createAttributionContext result"))
}
struct TelephonyRegistryFields {
    _context: std::sync::Weak<ContextServiceCache>,
    subscriptions: crate::native_telephony_registry_manager::SubscriptionRegistrations,
}
#[derive(Clone)]
pub struct NativeContextTelephonyManager {
    context: NativeApplicationContext,
    fields: Arc<TelephonyFields>,
}
unsafe extern "C" fn receive_text(output: *mut std::ffi::c_void, data: *const u8, length: usize) {
    *output.cast::<String>() = std::str::from_utf8_unchecked(
        std::slice::from_raw_parts(data, length)).to_owned();
}
impl NativeContextTelephonyManager {
    /// Accesses the same original manager carried by the SDK's opaque handle.
    pub fn from_sdk(manager: &::native_context_sdk::TelephonyManager) -> &Self {
        // Both SDK constructors use the Framework's reference_result<TelephonyManager>.
        // The typed SDK wrapper retains that object while this view is borrowed.
        unsafe { &*manager.borrowed_instance_handle().cast::<Self>() }
    }

    /// Original system-UID user-activity notification through the shared phone cache.
    /// The same Context-cached manager delegates without changing Binder identity.
    pub fn notify_user_activity(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        crate::native_telephony_manager_notify::notify_user_activity()
    }

    /// SmsApplication's original isSmsCapable Resources read on the constructor-selected
    /// Context. Unlike the legacy string convenience API, this retains ResourceReadError's
    /// original LocalException in the shared CallbackFailure when the producer supplied one.
    pub fn sms_capable_checked(&self)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let context = self.fields.selected_context.view(&self.context);
        let mut value = false;
        let error = unsafe { (context.boolean_classified)(context.object.as_ptr(),
            super::resource_ids::CONFIG_SMS_CAPABLE, &mut value) };
        if error.is_null() { Ok(value) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(error) }) }
    }
    /// TelephonyManager.createForSubscriptionId always creates a fresh manager with the same
    /// constructor-selected Context and shared SubscriptionManager cache.
    pub fn create_for_subscription_id(&self, sub_id: i32) -> Self {
        Self { context: self.context.clone(), fields: Arc::new(TelephonyFields {
            selected_context: self.fields.selected_context.clone(),
            attribution_tag: self.fields.attribution_tag.clone(),
            _subscription: self.fields._subscription.clone(), _sub_id: sub_id,
            registry: Mutex::new(None),
        }) }
    }
    /// Original getSubscriberId() uses this derived manager's subId and selected Context.
    pub fn subscriber_id(&self) -> binder::Result<Option<String>> {
        crate::native_telephony_manager_current_path::subscriber_id_for_subscription(self.fields._sub_id,
            || self.op_package_name(), self.fields.attribution_tag.as_deref())
    }
    /// Original BatteryExternalStatsWorker supplies Runnable::run, not a new Handler.
    pub fn request_modem_activity_info_direct(&self,
        on_error: impl FnOnce(crate::native_telephony_manager_current_path::ModemActivityInfoException)
            -> Result<(), native_handler_runtime::CallbackFailure>)
        -> Result<(), crate::native_telephony_manager_current_path::ModemActivityRequestError> {
        crate::native_telephony_manager_current_path::request_modem_activity_info_direct(on_error)
    }

    /// Original TelephonyManager.isVoiceCapable on this cached manager's retained Context.
    pub fn is_voice_capable(&self) -> Result<bool, String> {
        self.capability(0).map_err(|error| error.to_string())
    }

    /// TelephonyManager.isDataCapable uses the constructor-selected Context's resources.
    pub fn is_data_capable(&self) -> Result<bool, String> {
        self.capability(3).map_err(|error| error.to_string())
    }

    /// Original slot query does not read Context or add a permission check in the client.
    pub fn carrier_service_package_for_logical_slot(&self, slot: i32)
        -> Result<Option<String>, crate::native_telephony_manager_current_path::PhoneQueryError> {
        crate::native_telephony_manager_current_path::carrier_service_package_for_logical_slot(slot)
    }

    /// Original any-phone carrier privilege query on this Context-cached TelephonyManager.
    pub fn check_carrier_privileges_for_package_any_phone(&self, package: Option<&str>)
        -> Result<i32, crate::native_telephony_manager_current_path::PhoneQueryError> {
        crate::native_telephony_manager_current_path::check_carrier_privileges_for_package_any_phone(package)
    }

    pub fn active_modem_count(&self) -> Result<i32, String> {
        let context = self.fields.selected_context.view(&self.context);
        crate::native_telephony_manager_current_path::active_modem_count_for_resources(|id| {
            let mut value = false;
            let mut error = String::new();
            let code = unsafe { (context.boolean)(context.object.as_ptr(), id, &mut value,
                (&mut error as *mut String).cast(), receive_text) };
            if code == 0 { Ok(value) } else { Err(error) }
        })
    }
    /// The original per-slot TelephonyManager query, backed by the process-shared phone service.
    pub fn sim_state_for_slot(&self, slot: i32) -> binder::Result<i32> {
        crate::native_telephony_manager_current_path::sim_state_for_slot(slot)
    }
    fn select_registry(&self, null_message: &str) -> binder::Result<()> {
        let manager = self.fields.selected_context.registry(&self.context)?;
        let manager = manager.map(|owner| unsafe { native_application_abi::SharedReference::from_owned(owner) });
        let missing = manager.is_none();
        let previous = std::mem::replace(&mut *lock_unpoisoned(&self.fields.registry), manager);
        drop(previous);
        if missing { return Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
            Some(null_message))); }
        Ok(())
    }
    fn op_package_name(&self) -> binder::Result<String> {
        self.fields.selected_context.op_package_name(&self.context)
    }
    /// TelephonyManager.listen(PhoneStateListener, LISTEN_CALL_STATE), used by ZenModeHelper.
    /// The original legacy listener is distinct from TelephonyCallback and is not initialized
    /// again here. The selected Context is non-null for every constructible cached manager.
    pub fn listen_call_state(&self,
        listener: &crate::native_telephony_callback::PhoneStateListener) -> binder::Result<()> {
        // Original listen reads phone presence before its nullable registry lookup. Do not
        // reuse registerTelephonyCallback's registry-first ordering or null-service error.
        let notify_now = crate::native_telephony_manager_current_path::phone_service()?.is_some();
        let manager = self.fields.selected_context.registry(&self.context)?;
        let manager = manager.map(|owner| unsafe { native_application_abi::SharedReference::from_owned(owner) });
        let missing = manager.is_none();
        let previous = std::mem::replace(&mut *lock_unpoisoned(&self.fields.registry), manager);
        drop(previous); // No owner release under the short Rust field lock.
        if missing {
            native_log_println::println_buffer(1, 5,
                &"TelephonyManager".to_utf16_vec(),
                &"telephony registry not ready.".to_utf16_vec());
            return Ok(());
        }
        let view = self.fields.selected_context.view(&self.context);
        // This view's payload is the same ContextImpl owner emitted by for_application_attach.
        // Read the original admitted ContextParams.EMPTY, not the caller Context's permissions.
        let selected = unsafe { &*view.object.as_ptr().cast::<NativeApplicationContext>() };
        let renounce_fine = selected.renounces_permission("android.permission.ACCESS_FINE_LOCATION");
        let renounce_coarse = selected.renounces_permission("android.permission.ACCESS_COARSE_LOCATION");
        let package = self.op_package_name()?;
        crate::native_telephony_registry_manager::listen_call_state(listener,
            self.fields._sub_id, renounce_fine, renounce_coarse, &package,
            self.fields.attribution_tag.as_deref(), notify_now)
    }
    /// Original default INCLUDE_LOCATION_DATA_FINE overload reached by SensorPrivacy.
    pub fn register_telephony_callback(&self, handler: native_handler_runtime::Handler,
        callback: &crate::native_telephony_callback::TelephonyCallback) -> binder::Result<()> {
        self.select_registry("telephony service is null.")?;
        let package = self.op_package_name()?;
        // Evaluate the real shared phone lookup BEFORE RegistryManager calls callback.init.
        let notify_now = crate::native_telephony_manager_current_path::phone_service()?.is_some();
        crate::native_telephony_registry_manager::register(callback, handler, self.fields._sub_id,
            &package, self.fields.attribution_tag.as_deref(), notify_now)
    }
    /// Same original RegistryManager and shared phone-cache path, with the explicit
    /// NetworkStatsService executor `(command) -> mHandler.post(command)`.
    pub fn register_telephony_callback_with_handler_post(&self,
        handler: native_handler_runtime::Handler,
        callback: &crate::native_telephony_callback::TelephonyCallback) -> binder::Result<()> {
        self.select_registry("telephony service is null.")?;
        let package = self.op_package_name()?;
        let notify_now = crate::native_telephony_manager_current_path::phone_service()?.is_some();
        crate::native_telephony_registry_manager::register_with_handler_post(callback, handler,
            self.fields._sub_id, &package, self.fields.attribution_tag.as_deref(), notify_now)
    }
    pub fn unregister_telephony_callback(&self,
        callback: &crate::native_telephony_callback::TelephonyCallback) -> binder::Result<()> {
        if callback.binder().is_none() { return Ok(()); }
        self.select_registry("telephony service is null.")?;
        let package = self.op_package_name()?;
        let notify_now = crate::native_telephony_manager_current_path::phone_service()?.is_some();
        crate::native_telephony_registry_manager::unregister(callback, self.fields._sub_id,
            &package, self.fields.attribution_tag.as_deref(), notify_now)
    }
    pub fn register_carrier_privileges_callback(&self, slot: i32, handler: native_handler_runtime::Handler,
        callback: &crate::native_telephony_registry_manager::CarrierCallback) -> binder::Result<()> {
        self.select_registry("Telephony registry service is null")?;
        // Carrier registration has no getITelephony/notifyNow check. Package evaluation belongs
        // inside RegistryManager's weak-map monitor, after the duplicate/put decision.
        crate::native_telephony_registry_manager::add_carrier(callback, handler, slot, || self.op_package_name())
    }
    pub fn unregister_carrier_privileges_callback(&self,
        callback: &crate::native_telephony_registry_manager::CarrierCallback) -> binder::Result<()> {
        self.select_registry("Telephony registry service is null")?;
        crate::native_telephony_registry_manager::remove_carrier(callback, || self.op_package_name())
    }
    pub(super) fn capability(&self, kind: u32)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        let context = self.fields.selected_context.view(&self.context);
        let mut failure = std::ptr::null_mut();
        if kind == 2 {
            let code = unsafe { (context.enforce_permission)(context.object.as_ptr(),
                b"android.permission.READ_PRIVILEGED_PHONE_STATE\0".as_ptr().cast(),
                b"isEmergencyAssistanceEnabled\0".as_ptr().cast(),
                &mut failure) };
            // Original TelephonyManager.EMERGENCY_ASSISTANCE_ENABLED, after enforcement.
            return if code == 0 { Ok(true) } else {
                Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) })
            };
        }
        let id = match kind {
            0 => super::resource_ids::CONFIG_VOICE_CAPABLE,
            1 => super::resource_ids::CONFIG_SMS_CAPABLE,
            3 => super::resource_ids::CONFIG_MOBILE_DATA_CAPABLE,
            _ => return Err(super::context_failure::boundary("Unknown TelephonyManager capability")),
        };
        let mut value = false;
        let failure = unsafe { (context.boolean_classified)(context.object.as_ptr(), id, &mut value) };
        if failure.is_null() { Ok(value) }
        else { Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) }) }
    }
}

/// UserManager's constructor-selected Context and original Context user identity.
pub struct NativeContextUserManager {
    // A rooted Application already retains its base Context. Only the original null fallback
    // needs an outward Context reference; neither edge creates a Context cache cycle.
    _fallback_context: Option<UserManagerContextRetention>,
    fields: Arc<UserFields>,
}

// Outward handles retain their actual Context; a manager cached inside another manager
// retains only that original manager-facing view, not a new strong service-cache cycle.
#[allow(dead_code)] // The variants' contents are retained roots, not operational fields.
enum UserManagerContextRetention {
    Context(NativeApplicationContext),
    Manager(super::ManagerContext),
}

/// Selected immutable view of this UserManager's original permission-filtered cache entry.
pub struct NativeContextUserProperties {
    media_shared_with_parent: bool,
    use_parents_contacts: Option<bool>,
    credential_shareable_with_parent: bool,
}
impl NativeContextUserProperties {
    /// Original unconditionally copied media property.
    pub fn is_media_shared_with_parent(&self) -> bool { self.media_shared_with_parent }
    /// Original copy constructor always includes the actual credential-sharing property.
    pub fn is_credential_shareable_with_parent(&self) -> bool {
        self.credential_shareable_with_parent
    }
    /// Original getter throws at use, not at getUserPropertiesCopy, for a stripped field.
    pub fn use_parents_contacts(&self) -> binder::Result<bool> {
        self.use_parents_contacts.ok_or_else(|| {
            let message = "You don't have permission to query useParentsContacts";
            let original = native_throwable_sdk::security_message(
                Some(&message.to_utf16_vec()));
            native_binder_death::failure::callback_failure_with_status(original,
                binder::Status::new_exception_str(binder::ExceptionCode::SECURITY, Some(message)))
        })
    }
}
impl NativeContextUserManager {
    /// Original UserManager.hasBadge first applies its getProfileType-based
    /// isProfile shortcut; only a profile reaches the SAME captured service.
    pub fn has_badge(&self,user:i32)->binder::Result<bool>{
        if !self.profile_type(user)?.as_deref().map_or(false,|kind|!kind.is_empty()){
            return Ok(false);
        }
        self.fields.service.hasBadge(user).map_err(|error|
            if native_binder_death::is_remote_aidl_exception_status(&error){
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            }else{error})
    }
    /// Original deprecated process user, independent of Context/caller selection.
    pub fn process_user_id(&self) -> i32 { super::process_user_id() as i32 }
    /// Original UserHandleAware isSystemUser, retaining its targetSdk/caller guard.
    pub fn is_system_user(&self) -> Result<bool, CallbackFailure> {
        Ok(self.context_user_if_appropriate()? == 0)
    }
    /// Original UserManager.getMainUser on this cached manager's service reference.
    /// Only USER_NULL maps to null; other signed IDs are retained without another query.
    pub fn main_user_id(&self) -> binder::Result<Option<i32>> {
        self.fields.service.getMainUserId().map(|user|
            (user != -10000).then_some(user)).map_err(|error| {
                if native_binder_death::is_remote_aidl_exception_status(&error) {
                    native_binder_death::remote_exception::rethrow_from_system_server(error)
                } else { error }
            })
    }

    /// Original getUserStartRealtime on this cached manager, including the
    /// Context-user guard before the service call and RemoteException-only catch.
    pub fn user_start_realtime(&self) -> Result<i64, native_handler_runtime::CallbackFailure> {
        if self.context_user_if_appropriate()?
            != native_user_handle::get_user_id(native_process_uid::my_uid())
        {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Calling from a context differing from the calling user is not currently supported."
                    .to_utf16_vec())));
        }
        self.fields.service.getUserStartRealtime().map_err(|error| {
            let error = if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error };
            native_binder_death::failure::status_to_callback_failure(error)
        })
    }
    /// Original getUserUnlockRealtime uses the same Context-user selection and
    /// actual service field; it does not cache or infer an unlocked timestamp.
    pub fn user_unlock_realtime(&self) -> Result<i64, native_handler_runtime::CallbackFailure> {
        if self.context_user_if_appropriate()?
            != native_user_handle::get_user_id(native_process_uid::my_uid())
        {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Calling from a context differing from the calling user is not currently supported."
                    .to_utf16_vec())));
        }
        self.fields.service.getUserUnlockRealtime().map_err(|error| {
            let error = if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error };
            native_binder_death::failure::status_to_callback_failure(error)
        })
    }
    /// Original getAliveUsers full named records from one service-side users-lock
    /// snapshot. No IDs/findUser composition or independent user cache is added.
    pub fn get_alive_users(&self) -> binder::Result<Vec<NativeUserRecord>> {
        self.fields.service.getAliveUsers().map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })
    }
    /// Original no-argument unlocked query, including the API-33 Context-user compat gate.
    pub fn is_context_user_unlocked(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.is_user_unlocked(self.context_user_if_appropriate()?)
            .map_err(native_binder_death::failure::status_to_callback_failure)
    }
    /// Original no-argument isManagedProfile uses the same @UserHandleAware selection
    /// and profile-type PIC/fast path; it does not silently choose the process user.
    pub fn is_context_managed_profile(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.is_managed_profile(self.context_user_if_appropriate()?)
            .map_err(native_binder_death::failure::status_to_callback_failure)
    }
    fn context_user_if_appropriate(&self) -> Result<i32, native_handler_runtime::CallbackFailure> {
        let user = if native_compatibility_client::is_change_enabled(183_155_436) {
            self.fields.user_id as i32
        } else {
            let calling_user = native_user_handle::get_user_id(native_process_uid::my_uid());
            if calling_user != self.fields.user_id as i32 {
                use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
                extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
                struct OriginalThrowable(*mut std::ffi::c_void);
                impl Drop for OriginalThrowable {
                    fn drop(&mut self) { unsafe { leaf::native_throwable_leaf_release(self.0); } }
                }
                // Original getContextUserIfAppropriate constructs this fresh Throwable only
                // in the mismatch warning branch; no field guard crosses construction/Log.w.
                let trace = OriginalThrowable(unsafe { leaf::native_throwable_leaf_create(
                    native_throwable_text_abi::Description::utf8("java.lang.Throwable", None),
                    native_stack_trace_capture()) });
                let readout = BorrowedException { context: trace.0, operations: LocalExceptionReadout { print_no_args: None,
                    describe: Some(leaf::native_throwable_leaf_describe_utf8),
                    print_stack: Some(leaf::native_throwable_leaf_print),
                    leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
                    unknown_host: false, dead_system: false, java_error: false, thread_death: false,
                    runtime_exception: false,
                } };
                let message = format!("Using the calling user {calling_user}, rather than the specified context user {}, because API is only UserHandleAware on higher targetSdkVersions.",
                    self.fields.user_id);
                unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5,
                    &"UserManager".to_utf16_vec(),
                    &message.to_utf16_vec(), readout) }
                    .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)?;
            }
            calling_user
        };
        Ok(user)
    }
    /// Same Context-cached UserManager's getUserInfo; no second snapshot or identity clear.
    pub fn get_user_info(&self, user_id: i32) -> binder::Result<Option<NativeUserRecord>> {
        self.fields.service.findUser(user_id).map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })
    }
    /// UserManager.isQuietModeEnabled on this Context's cached manager; no cached result.
    pub fn is_quiet_mode_enabled(&self, user_id: i32) -> binder::Result<bool> {
        self.fields.service.isQuietModeEnabled(user_id)
            .map_err(|error| if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error })
    }
    /// Transfers a reference to this original cached UserManager across the Context C boundary.
    /// Its fields/service/cache remain at this owner, not copied into CleanupManager.
    pub fn into_native_ref(self) -> native_context_abi::UserManagerRef {
        use native_context_abi::{StatusRef, UserManagerRef, UserSerialResult};
        use std::ffi::c_void;
        unsafe extern "C" fn release(data: *const c_void) {
            drop(Box::from_raw(data.cast_mut().cast::<NativeContextUserManager>()));
        }
        unsafe extern "C" fn serial_number(data: *const c_void, user: i32,
            callback: UserSerialResult, context: *mut c_void) {
            match (*data.cast::<NativeContextUserManager>()).serial_number_for_user(user) {
                Ok(serial) => callback(context, serial, StatusRef::OK),
                Err(status) => callback(context, 0, StatusRef::borrow(&status)),
            }
        }
        UserManagerRef { data: Box::into_raw(Box::new(self)).cast(),
            release: Some(release), serial_number: Some(serial_number) }
    }
    /// Original getSerialNumberForUser delegates through this Context's existing UserManager
    /// service reference. No permission/name lookup, new cache, or Binder identity change.
    pub fn serial_number_for_user(&self, user_id: i32) -> binder::Result<i64> {
        self.fields.service.getUserSerialNumber(user_id).map(i64::from)
            .map_err(|error| if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error })
    }
    /// Original long-to-int narrowing precedes getUserHandle; negative returned
    /// identifiers become null, not an invalid-serial exception or a profile query.
    pub fn user_for_serial_number(&self, serial: i64) -> binder::Result<Option<i32>> {
        self.fields.service.getUserHandle(serial as i32)
            .map(|user| (user >= 0).then_some(user))
            .map_err(|error| if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error })
    }
    /// Original explicit-user overload; no Context-user conversion, cache, or identity clear.
    pub fn is_restricted_profile(&self, user_id: i32) -> binder::Result<bool> {
        self.fields.service.isRestricted(user_id)
    }
    /// The original no-argument overload excludes partial/pre-created but retains dying users.
    pub fn users(&self) -> binder::Result<Vec<NativeUserRecord>> {
        self.fields.service.getUsers().map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })
    }
    /// Original getAliveUsers delegates to this cached UserManager's service reference. User
    /// keeps permission, partial/dying filtering, name completion and receiver order.
    pub fn alive_user_ids(&self) -> binder::Result<Vec<i32>> {
        self.fields.service.getAliveUserIds().map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })
    }
    /// Original per-UserManager PropertyInvalidatedCache: one 32-entry instance under the
    /// shared User-state property, negative IDs bypassing it. Only User owns invalidation.
    pub fn is_user_unlocking_or_unlocked(&self, user_id: i32) -> binder::Result<bool> {
        use property_cache::QueryError;
        let value = self.fields.unlocking_or_unlocked_cache.query(
            &user_id.to_le_bytes(), user_id < 0, || {
                self.fields.service.isUserUnlockingOrUnlocked(user_id)
                    .map(|value| Some(vec![u8::from(value)]))
            }).map_err(|error| match error {
                QueryError::Recompute(error) => {
                    if native_binder_death::is_remote_aidl_exception_status(&error) {
                        native_binder_death::remote_exception::rethrow_from_system_server(error)
                    } else { error }
                }
                QueryError::Protocol(_) => binder::Status::new_exception_str(
                    binder::ExceptionCode::ILLEGAL_STATE,
                    Some("UserManager unlocked-state cache protocol error")),
            })?;
        match value.as_deref() {
            Some([0]) => Ok(false),
            Some([1]) => Ok(true),
            _ => Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some("UserManager unlocked-state cache returned invalid Boolean"))),
        }
    }
    /// Original separate 32-entry `UserManager.mIsUserUnlockedCache`, invalidated by the same
    /// User-owned property. Negative IDs bypass this instance without changing Binder identity.
    pub fn is_user_unlocked(&self, user_id: i32) -> binder::Result<bool> {
        use property_cache::QueryError;
        let value = self.fields.unlocked_cache.query(&user_id.to_le_bytes(), user_id < 0, || {
            self.fields.service.isUserUnlocked(user_id)
                .map(|value| Some(vec![u8::from(value)]))
        }).map_err(|error| match error {
            QueryError::Recompute(error) => {
                if native_binder_death::is_remote_aidl_exception_status(&error) {
                    native_binder_death::remote_exception::rethrow_from_system_server(error)
                } else { error }
            }
            QueryError::Protocol(_) => binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE,
                Some("UserManager unlocked-state cache protocol error")),
        })?;
        match value.as_deref() {
            Some([0]) => Ok(false),
            Some([1]) => Ok(true),
            _ => Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some("UserManager unlocked-state cache returned invalid Boolean"))),
        }
    }
    /// Reads the same 16-entry UserProperties PIC, including negative-ID bypass and its
    /// original invalidation key. Absence/presence comes from the original User producer.
    pub fn get_user_properties(&self, user_id: i32) -> binder::Result<NativeContextUserProperties> {
        use property_cache::QueryError;
        let value = self.fields.user_properties_cache.query(
            &user_id.to_le_bytes(), user_id < 0, || {
                self.fields.service.getUserPropertiesCopy(user_id).map(|value| Some(vec![
                    u8::from(value.mediaSharedWithParent), u8::from(value.hasUseParentsContacts),
                    u8::from(value.useParentsContacts),
                    u8::from(value.credentialShareableWithParent)]))
            }).map_err(|error| match error {
                QueryError::Recompute(error) => {
                    if native_binder_death::is_remote_aidl_exception_status(&error) {
                        native_binder_death::remote_exception::rethrow_from_system_server(error)
                    } else { error }
                }
                QueryError::Protocol(_) => binder::Status::new_exception_str(
                    binder::ExceptionCode::ILLEGAL_STATE,
                    Some("UserManager user-properties cache protocol error")),
            })?;
        match value.as_deref() {
            Some([media, present, contacts, credential])
                if *media <= 1 && *present <= 1 && *contacts <= 1 && *credential <= 1 => {
                Ok(NativeContextUserProperties { media_shared_with_parent: *media != 0,
                    use_parents_contacts: if *present != 0 { Some(*contacts != 0) } else { None },
                    credential_shareable_with_parent: *credential != 0 })
            }
            _ => Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some("UserManager user-properties cache returned invalid selected fields"))),
        }
    }
    /// Original no-argument media getter, sharing the very same properties cache entry.
    pub fn is_media_shared_with_parent(&self) -> binder::Result<bool> {
        match self.get_user_properties(self.fields.user_id as i32) {
            Ok(properties) => Ok(properties.is_media_shared_with_parent()),
            Err(error) if native_binder_death::failure::parcel_catch_membership(&error)
                == Some(native_binder_death::failure::CatchMembership::IllegalArgument) => Ok(false),
            Err(error) => Err(error),
        }
    }
    /// Original UserManager.isCredentialSharableWithParent: only missing-user IAE is false.
    pub fn is_credential_sharable_with_parent(&self) -> binder::Result<bool> {
        match self.get_user_properties(self.fields.user_id as i32) {
            Ok(properties) => Ok(properties.is_credential_shareable_with_parent()),
            Err(error) if native_binder_death::failure::parcel_catch_membership(&error)
                == Some(native_binder_death::failure::CatchMembership::IllegalArgument) => Ok(false),
            Err(error) => Err(error),
        }
    }
    /// UserManager.hasUserRestriction(restrictionKey, explicitUserHandle) for Storage's
    /// H_VOLUME_MOUNT policy check. This cached manager forwards the Binder call with the
    /// original caller identity; restrictions and cross-user permission stay User-owned.
    pub fn has_user_restriction_for_user(&self, restriction_key: &str, user_id: i32)
        -> binder::Result<bool> {
        self.fields.service.hasUserRestriction(restriction_key, user_id).map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })
    }
    /// Original UserManager.getProfileType fast path for this process's user.
    pub fn process_profile_type(&self) -> binder::Result<Option<String>> {
        self.profile_type(super::process_user_id() as i32)
    }
    fn profile_type(&self, user: i32) -> binder::Result<Option<String>> {
        let rethrow = |error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        };
        if user == super::process_user_id() as i32 {
            if let Some(value) = lock_unpoisoned(&self.fields.profile_type_of_process_user).clone() {
                return Ok(Some(value));
            }
            if let Some(value) = self.fields.service.getProfileType(user).map_err(rethrow)? {
                *lock_unpoisoned(&self.fields.profile_type_of_process_user) = Some(value.clone());
                return Ok(Some(value));
            }
        }
        // Original null fast-path result falls through to the instance PropertyInvalidatedCache.
        // Its DSO owns all entries, nonce reads, locking and null non-caching; no Binder under locks.
        use property_cache::QueryError;
        let value = self.fields.profile_type_cache.query(&user.to_le_bytes(), false, || {
            self.fields.service.getProfileType(user).map(|value| value.map(String::into_bytes))
        }).map_err(|error| match error {
            QueryError::Recompute(error) => rethrow(error),
            QueryError::Protocol(_) => binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE, Some("UserManager profile cache protocol error")),
        })?;
        value.map(|value| String::from_utf8(value).map_err(|_| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE, Some("UserManager profile cache returned invalid UTF-8"))))
            .transpose()
    }
    /// The explicit-user API uses the same process fast path / instance PIC and User Binder.
    pub fn is_managed_profile(&self, user: i32) -> binder::Result<bool> {
        Ok(self.profile_type(user)?.as_deref() == Some("android.os.usertype.profile.MANAGED"))
    }
    pub fn get_profile_parent(&self, user: i32) -> binder::Result<Option<NativeUserRecord>> {
        self.fields.service.getProfileParent(user).map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })
    }
    pub fn user_id(&self) -> u32 { self.fields.user_id }
    pub fn application_context(&self) -> Option<super::ApplicationContext> {
        self.fields.application_context
    }
    pub fn user_info(&self, user_id: i32) -> binder::Result<Option<NativeUserRecord>> {
        self.fields.service.findUser(user_id).map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })
    }
    pub fn profiles(&self, user_id: i32) -> binder::Result<Vec<NativeUserRecord>> {
        self.fields.service.getProfiles(user_id, false).map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })
    }
    /// UserManager.getEnabledProfiles: one same-service query for full enabled UserInfo
    /// records, not the profile-ID projection or a previously refreshed profile cache.
    pub fn enabled_profiles(&self, user_id: i32) -> binder::Result<Vec<NativeUserRecord>> {
        self.fields.service.getProfiles(user_id, true).map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })
    }
    /// UserManager.getEnabledProfileIds: preserve the User owner's enabled-only filtering.
    pub fn enabled_profile_ids(&self, user_id: i32) -> binder::Result<Vec<i32>> {
        self.profile_ids(user_id, true)
    }
    /// UserManager.getProfileIds on the same retained public Binder service, distinct from
    /// UserManagerInternal's permission-free LocalService query or getProfiles records.
    pub fn profile_ids(&self, user_id: i32, enabled_only: bool) -> binder::Result<Vec<i32>> {
        self.fields.service.getProfileIds(user_id, enabled_only).map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })
    }
    /// UserManager.getUserProfiles keeps the API-33 Context-user CompatChanges decision at
    /// this call site, then asks the same retained User service for enabled profiles including
    /// the selected user. This is distinct from the explicit-user getEnabledProfileIds path.
    pub fn user_profiles(&self) -> binder::Result<Vec<i32>> {
        const ALWAYS_USE_CONTEXT_USER: i64 = 183_155_436;
        let user = if native_compatibility_client::is_change_enabled(ALWAYS_USE_CONTEXT_USER) {
            self.fields.user_id as i32
        } else {
            let calling_user = native_user_handle::get_user_id(native_process_uid::my_uid());
            if calling_user != self.fields.user_id as i32 {
                crate::native_log_output::warning(crate::native_log_output::MAIN, "UserManager", &format!(
                    "Using the calling user {calling_user}, rather than the specified context user {}, because API is only UserHandleAware on higher targetSdkVersions.",
                    self.fields.user_id));
            }
            calling_user
        };
        self.fields.service.getProfileIds(user, true).map_err(|error| {
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error }
        })
    }
    pub fn user_handles(&self, exclude_dying: bool) -> binder::Result<Vec<i32>> {
        self.fields.service.getUserHandles(exclude_dying)
    }
}

/// Context-local RoleManager data is shared by all views of this same Context. The outward
/// view retains Context; the cached client has no strong Context backreference or cycle.
pub struct NativeContextRoleManager {
    _context: NativeApplicationContext,
    client: crate::native_role_client::NativeRoleClient,
}

pub struct NativeContextAccountManager {
    client: Arc<crate::native_account_client::AccountManager>,
    // LAST: callback targets/receiver fields retire before this outward Context/code root.
    context: NativeApplicationContext,
}

/// JobSchedulerImpl retains the caller's Context; the Context cache itself retains only the
/// Binder-backed client so it cannot form a Context -> service -> Context ownership cycle.
#[derive(Clone)]
pub struct NativeContextJobScheduler {
    _context: NativeApplicationContext,
    client: crate::native_job_scheduler_client::JobScheduler,
}
impl NativeContextJobScheduler {
    /// The same cached default-namespace manager chosen by this ContextImpl's fetcher.
    pub fn client(&self) -> crate::native_job_scheduler_client::JobScheduler { self.client.clone() }
    /// JobSchedulerImpl.forNamespace constructs a new view over its existing Binder/Context.
    pub fn for_namespace(&self, namespace: Option<&str>)
        -> Result<Self, crate::native_job_scheduler_client::Error> {
        Ok(Self { _context: self._context.clone(),
            client: self.client.for_namespace(namespace)? })
    }
}
impl NativeContextAccountManager {
    /// Same original AccountManager object and listener identity, not a remote callback Binder.
    pub fn add_on_accounts_updated_listener(&self,
        listener: Option<Arc<dyn crate::native_account_client::AccountsUpdateListener>>,
        handler: Option<&native_handler_runtime::Handler>, immediate: bool,
        account_types: Option<&[Option<String>]>) -> Result<(), CallbackFailure> {
        let context = self.context.native_reference();
        self.client.add_on_accounts_updated_listener(listener, handler, immediate, account_types, &context)
    }
    pub fn remove_on_accounts_updated_listener(&self,
        listener: Option<&dyn crate::native_account_client::AccountsUpdateListener>) -> Result<(), CallbackFailure> {
        let context = self.context.native_reference();
        self.client.remove_on_accounts_updated_listener(listener, &context)
    }
    /// API Account objects preserve the one cached array's element identities.
    pub fn account_objects(&self)
        -> Result<Arc<Vec<Arc<crate::native_account_client::AccountObject>>>, CallbackFailure> {
        self.client.current_account_objects()
    }
    pub fn get_accounts(&self) -> binder::Result<Vec<crate::native_account_client::AccountValueRecord>> {
        self.client.get_accounts(self.context.user_id(), &self.context.op_package_name()?)
    }
    /// AccountManager.getAccountsAsUser uses this Context's same PropertyInvalidatedCache.
    pub fn get_accounts_as_user(&self, user: u32)
        -> binder::Result<Vec<crate::native_account_client::AccountValueRecord>> {
        self.client.get_accounts(user, &self.context.op_package_name()?)
    }
    pub fn get_accounts_by_type_as_user(&self, kind: Option<&str>, user: u32)
        -> binder::Result<Vec<crate::native_account_client::AccountValueRecord>> {
        self.client.get_accounts_by_type_as_user(kind, user, &self.context.op_package_name()?)
    }
    /// Uses this Context's retained AccountManager and the caller's explicit target user.
    pub fn has_account_access_as_user(&self, account: &crate::native_account_client::AccountValueRecord,
        package_name: Option<&str>, uid: u32, user: u32) -> binder::Result<bool> {
        self.client.has_account_access(account, package_name, uid, user)
    }
    pub fn update_app_permission(&self, account: &crate::native_account_client::AccountValueRecord,
        token_type: &str, uid: u32, value: bool) -> binder::Result<()> {
        self.client.update_app_permission(account, token_type, uid, value)
    }
}

/// Context owns one NetworkStatsManager; outward leases retain Context without a cache cycle.
#[derive(Clone)]
pub struct NativeContextNetworkStatsManager {
    // The outward lease keeps the real Context/cache alive. The cached manager itself holds
    // only the cycle-free outer reference, just like the other Context-aware managers.
    _context: NativeApplicationContext,
    client: native_network_stats_manager_client::NetworkStatsManager,
}
/// ContextImpl's cached TetheringManager exists even before the connector is published.
/// Its original polling Thread and callback queue belong to the shared TetheringLib owner.
#[derive(Clone)]
pub struct NativeContextTetheringManager {
    _context: NativeApplicationContext,
    client: Arc<native_tethering_manager_client::TetheringManager>,
}
impl NativeContextTetheringManager {
    pub(super) fn sdk_reference(&self) -> native_application_abi::Reference { self.client.reference() }
    pub fn client(&self) -> Arc<native_tethering_manager_client::TetheringManager> {
        Arc::clone(&self.client)
    }
}
impl NativeContextNetworkStatsManager {
    /// Original NPMS forwards through this Context's cached manager allocation.
    pub fn note_uid_foreground(&self, uid: i32, foreground: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.client.note_uid_foreground(uid, foreground)
    }
    pub fn set_poll_on_open(&self, enabled: bool) { self.client.set_poll_on_open(enabled); }
    /// The original API object's reference, not the private getBinder method.
    pub(super) fn sdk_reference(&self) -> native_application_abi::Reference { self.client.reference() }
    pub fn force_update(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.client.force_update()
    }
    /// Original cached NetworkStatsManager forwards NPMS's persistence threshold advice to
    /// its same-service LocalStatsService, without a second Context lookup or owner instance.
    pub fn set_default_global_alert(&self, alert_bytes: i64)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.client.set_default_global_alert(alert_bytes)
    }
    pub fn register_usage_callback(
        &self,
        template: &native_network_template_client::NetworkTemplate,
        threshold_bytes: i64,
        executor: native_network_stats_manager_client::UsageExecutor,
        callback: &Arc<native_network_stats_manager_client::UsageCallback>,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.client.register_usage_callback(template, threshold_bytes, executor, callback, || {
            self._context.op_package_name().map_err(|error| {
                match native_binder_death::proxy::into_uncaught_exception(error) {
                    Ok(original) => unsafe {
                        native_handler_runtime::CallbackFailure::from_uncaught(original)
                    },
                    Err(error) => native_handler_runtime::CallbackFailure::new(error),
                }
            })
        })
    }
    pub fn unregister_usage_callback(
        &self,
        callback: &Arc<native_network_stats_manager_client::UsageCallback>,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.client.unregister_usage_callback(callback)
    }
}

/// Lease of this Context's one NetworkPolicyManager, including its callback proxy map.
#[derive(Clone)]
pub struct NativeContextNetworkPolicyManager {
    _context: NativeApplicationContext,
    client: native_network_policy_manager_client::NetworkPolicyManager,
}
impl NativeContextNetworkPolicyManager {
    pub(super) fn sdk_reference(&self) -> native_application_abi::Reference { self.client.reference() }
    /// Weak lease of the already-selected manager owner, not of this temporary Context wrapper.
    /// Callback owners with an independent Context root can promote without another cache lookup.
    pub fn downgrade(&self) -> native_network_policy_manager_client::WeakNetworkPolicyManager {
        self.client.downgrade()
    }
    pub fn register_network_policy_callback(&self,
        callback: Arc<dyn native_network_policy_manager_client::NetworkPolicyCallback>)
        -> binder::Result<()> {
        self.client.register_network_policy_callback(callback)
    }
    pub fn unregister_network_policy_callback(&self,
        callback: &Arc<dyn native_network_policy_manager_client::NetworkPolicyCallback>)
        -> binder::Result<()> {
        self.client.unregister_network_policy_callback(callback)
    }
    pub fn register_listener(&self,
        listener: &native_network_policy_manager_client::NetworkPolicyListenerHandle)
        -> binder::Result<()> {
        self.client.register_listener(listener)
    }
    pub fn unregister_listener(&self,
        listener: &native_network_policy_manager_client::NetworkPolicyListenerHandle)
        -> binder::Result<()> {
        self.client.unregister_listener(listener)
    }
    pub fn get_restrict_background_status(&self, uid: i32) -> binder::Result<i32> {
        self.client.get_restrict_background_status(uid)
    }
    pub fn is_uid_networking_blocked(&self, uid: i32, metered: bool) -> binder::Result<bool> {
        self.client.is_uid_networking_blocked(uid, metered)
    }
    pub fn is_uid_restricted_on_metered_networks(&self, uid: i32) -> binder::Result<bool> {
        self.client.is_uid_restricted_on_metered_networks(uid)
    }
}

/// Retains the original Context and its cached CarrierConfigManager, not config data.
#[derive(Clone)]
pub struct NativeContextCarrierConfigManager {
    _context: NativeApplicationContext,
    _client: Arc<CarrierConfigManager>,
}

/// The Context-local DeviceIdleManager retains the original deviceidle service Binder.
#[derive(Clone)]
pub struct NativeContextDeviceIdleManager {
    _context: NativeApplicationContext,
    client: Arc<DeviceIdleManager>,
}

/// Lease of the same Context-cached PowerExemptionManager used by PowerWhitelistManager.
#[derive(Clone)]
pub struct NativeContextPowerExemptionManager {
    _context: NativeApplicationContext,
    client: Arc<PowerExemptionManager>,
}

/// Original wrapper retains its own service and the same PowerExemptionManager instance.
#[derive(Clone)]
pub struct NativeContextPowerWhitelistManager {
    _context: NativeApplicationContext,
    _client: Arc<PowerWhitelistManager>,
}

impl NativeContextPowerWhitelistManager {
    /// Query through this Context's original cached wrapper and PowerExemptionManager.
    /// The two including-idle choices are separate live service calls, not a cached snapshot.
    pub fn get_whitelisted_app_ids(&self, including_idle: bool) -> binder::Result<Vec<i32>> {
        self._client.get_whitelisted_app_ids(including_idle)
    }
}

/// Context owns one StatsManager instance; this outward view retains Context without a cycle.
pub struct NativeContextStatsManager {
    _context: NativeApplicationContext,
    client: Arc<crate::native_stats_manager::StatsManager>,
}

/// Context owns one AlarmManager and the exact service Binder selected by its constructor.
#[derive(Clone)]
struct AlarmFields {
    client: crate::native_alarm_manager_client::AlarmManager,
}

/// A Context view of its one cached AlarmManager constructor result.
#[derive(Clone)]
pub struct NativeContextAlarmManager {
    _context: NativeApplicationContext,
    client: crate::native_alarm_manager_client::AlarmManager,
}
impl NativeContextAlarmManager {
    /// The original Context-cached AlarmManager query for the supplied current user; a null
    /// AlarmClockInfo remains null rather than synthesizing a trigger time.
    pub fn next_alarm_clock_time(&self, user_id: i32) -> binder::Result<Option<i64>> {
        self.client.next_alarm_clock_time(user_id)
    }

    /// Original PendingIntent overload used by built-in condition providers on this same
    /// Context-cached manager, not the existing direct-listener overload.
    pub fn set_exact_rtc_wakeup(&self, trigger: i64,
        operation: &crate::native_pending_intent_client::NativePendingIntent) -> binder::Result<()> {
        self.client.set_exact_rtc_wakeup(trigger, operation)
    }

    /// SnoozeHelper's allow-while-idle exact RTC PendingIntent overload.
    pub fn set_exact_and_allow_while_idle_rtc_wakeup(&self, trigger: i64,
        operation: &crate::native_pending_intent_client::NativePendingIntent) -> binder::Result<()> {
        self.client.set_exact_and_allow_while_idle_rtc_wakeup(trigger, operation)
    }

    /// Exact PendingIntent alarm with the original explicitly chosen clock domain.
    pub fn set_exact_and_allow_while_idle(&self, alarm_type: i32, trigger: i64,
        operation: Option<&crate::native_pending_intent_client::NativePendingIntent>) -> binder::Result<()> {
        self.client.set_exact_and_allow_while_idle(alarm_type, trigger, operation)
    }

    /// `AlarmManager.cancel(PendingIntent)` retains the operation Binder as the removal key.
    pub fn cancel_pending_intent(&self,
        operation: &crate::native_pending_intent_client::NativePendingIntent) -> binder::Result<()> {
        self.cancel_pending_intent_nullable(Some(operation))
    }

    /// Original nullable PendingIntent call, including the cached manager's target-SDK
    /// null behavior; only a real RemoteException is rethrown from system_server.
    pub fn cancel_pending_intent_nullable(&self,
        operation: Option<&crate::native_pending_intent_client::NativePendingIntent>) -> binder::Result<()> {
        self.client.cancel_pending_intent_nullable(operation)
            .map_err(|error| if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error })
    }

    /// Original Context-cached AlarmManager.setInexactRepeating with the caller's exact
    /// PendingIntent identity; this wrapper does not create a replacement operation.
    pub fn set_inexact_repeating(&self, alarm_type: i32, trigger: i64, interval: i64,
        operation: Option<&crate::native_pending_intent_client::NativePendingIntent>)
        -> binder::Result<()> {
        self.client.set_inexact_repeating(alarm_type, trigger, interval, operation)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_listener(&self, alarm_type: i32, trigger: i64, window: i64, interval: i64,
        tag: Option<&str>, listener: &crate::native_alarm_manager_client::OnAlarmListener,
        handler: Option<&native_handler_runtime::Handler>,
        work_source: Option<&crate::native_alarm_manager_client::WorkSource>) -> binder::Result<()> {
        self.client.set_listener(alarm_type, trigger, window, interval, tag, listener,
            handler, work_source)
    }

    pub fn set_listener_legacy(&self, alarm_type: i32, trigger: i64, tag: Option<&str>,
        listener: &crate::native_alarm_manager_client::OnAlarmListener,
        handler: Option<&native_handler_runtime::Handler>) -> binder::Result<()> {
        self.client.set_listener_legacy(alarm_type, trigger, tag, listener, handler)
    }

    pub fn cancel_listener(&self, listener: &crate::native_alarm_manager_client::OnAlarmListener)
        -> binder::Result<()> {
        self.client.cancel_listener(listener)
    }

    /// AlarmManager.set(ELAPSED_REALTIME, listener): use the constructor-captured target SDK's
    /// legacyExactLength, distinct from both setExact and the explicit setWindow overload.
    pub fn set_elapsed_realtime(
        &self,
        listener: &crate::native_alarm_manager_client::AlarmListener,
        trigger: i64,
        listener_tag: &str,
    ) -> binder::Result<()> {
        self.client.set_elapsed_realtime(listener, trigger, listener_tag)
    }

    pub fn set_exact_elapsed_realtime(
        &self,
        listener: &crate::native_alarm_manager_client::AlarmListener,
        trigger: i64,
        listener_tag: &str,
    ) -> binder::Result<()> {
        self.client
            .set_exact_elapsed_realtime(listener, trigger, listener_tag)
    }

    /// BatteryStatsImpl's original non-wakeup RTC setWindow on this cached AlarmManager.
    pub fn set_window_rtc(
        &self,
        listener: &crate::native_alarm_manager_client::AlarmListener,
        trigger: i64,
        window: i64,
        listener_tag: &str,
    ) -> binder::Result<()> {
        self.client
            .set_window_rtc(listener, trigger, window, listener_tag)
    }

    /// AlarmQueue's original non-wakeup ELAPSED_REALTIME setWindow on this cached manager.
    pub fn set_window_elapsed_realtime(
        &self,
        listener: &crate::native_alarm_manager_client::AlarmListener,
        trigger: i64,
        window: i64,
        listener_tag: &str,
    ) -> binder::Result<()> {
        self.client
            .set_window_elapsed_realtime(listener, trigger, window, listener_tag)
    }

    /// Job's original `setWindow(ELAPSED_REALTIME_WAKEUP, ...)` on the same
    /// Context-cached manager and direct-listener Binder identity.
    pub fn set_window_elapsed_realtime_wakeup(
        &self,
        listener: &crate::native_alarm_manager_client::AlarmListener,
        trigger: i64,
        window: i64,
        listener_tag: &str,
    ) -> binder::Result<()> {
        self.client
            .set_window_elapsed_realtime_wakeup(listener, trigger, window, listener_tag)
    }

    pub fn cancel(
        &self,
        listener: &crate::native_alarm_manager_client::AlarmListener,
    ) -> binder::Result<()> {
        self.client.cancel(listener)
    }
}

/// One Context-cached Framework UiModeManager. The wrapper retains the original
/// outer Context while the shared Framework manager retains its Binder callbacks.
#[derive(Clone)]
pub struct NativeContextUiModeManager {
    _context: NativeApplicationContext,
    client: Arc<crate::native_ui_mode_manager_interface::NativeUiModeManager>,
}
impl NativeContextUiModeManager {
    /// Same cached manager's live query after the original projection-listener registration.
    pub fn get_active_projection_types(&self) -> Result<i32,
        crate::native_ui_mode_manager_interface::UiModeManagerError> {
        self.client.get_active_projection_types()
    }

    pub fn add_on_projection_state_changed_listener(
        &self, projection_type: i32,
        executor: native_handler_runtime::HandlerExecutor,
        listener: &crate::native_ui_mode_manager_interface::ProjectionListenerObject,
    ) -> Result<(), crate::native_ui_mode_manager_interface::UiModeManagerError> {
        self.client.add_on_projection_state_changed_listener(projection_type, executor, listener)
    }

    pub fn remove_on_projection_state_changed_listener(
        &self, listener: &crate::native_ui_mode_manager_interface::ProjectionListenerObject,
    ) -> Result<(), crate::native_ui_mode_manager_interface::UiModeManagerError> {
        self.client.remove_on_projection_state_changed_listener(listener)
    }
}

/// Original per-Context DisplayManager view. Cached fields retain Global/weak Display entries;
/// this outward reference retains Context without a Context-to-manager-to-Context cycle.
#[derive(Clone)]
pub struct NativeContextDisplayManager {
    context: NativeApplicationContext,
    client: crate::native_display_manager_client::DisplayManager,
}
impl NativeContextDisplayManager {
    pub fn retained_global(&self) -> Option<crate::native_display_manager_global::GlobalReference> {
        crate::native_display_manager_global::global_for_manager(&self.client)
    }
    /// Registers against the same process-wide Global using the caller's ATMS UiHandler Looper.
    pub fn register_display_listener(&self,
        listener: Arc<dyn crate::native_display_manager_client::DisplayListener>,
        handler: &native_handler_runtime::Handler)
        -> Result<(), native_display_client::QueryError> {
        self.client.register_display_listener(listener, handler)
    }
    /// Same original null-Handler overload; Global selects current Looper only
    /// at registration, never a new Context queue or assumed main Handler.
    pub fn register_display_listener_with_optional_handler(&self,
        listener: Arc<dyn crate::native_display_manager_client::DisplayListener>,
        handler: Option<&native_handler_runtime::Handler>)
        -> Result<(), native_display_client::QueryError> {
        self.client.register_display_listener_with_optional_handler(listener, handler)
    }
    /// Removes the same listener identity and invalidates its queued event generation.
    pub fn unregister_display_listener(&self,
        listener: &Arc<dyn crate::native_display_manager_client::DisplayListener>)
        -> Result<(), native_display_client::QueryError> {
        self.client.unregister_display_listener(listener)
    }
    /// SDK registration's original listener identity; no substitute listener
    /// object is allocated and the same Global entry/generation is removed.
    pub fn unregister_display_listener_identity(&self, identity: usize)
        -> Result<(), native_display_client::QueryError> {
        self.client.unregister_display_listener_identity(identity)
    }
    /// Original getDisplays(null): actual Global IDs followed by this Context's weak cache.
    pub fn get_displays(&self) -> Result<Vec<native_display_client::Display>,
        crate::native_display_manager_client::GetDisplaysError<String>> {
        self.client.get_displays(|id| {
            if self.context.get_display_id()? == id { self.context.display_resources() }
            else { Ok(None) }
        })
    }
    /// Original DisplayModeDirector category includes disabled displays, while
    /// preserving the same Context-dependent resource choice and Global cache.
    pub fn get_displays_including_disabled(&self) -> Result<Vec<native_display_client::Display>,
        crate::native_display_manager_client::GetDisplaysError<String>> {
        self.client.get_displays_including_disabled(|id| {
            if self.context.get_display_id()? == id { self.context.display_resources() }
            else { Ok(None) }
        })
    }
    pub fn get_display(&self, id: i32)
        -> Result<Option<native_display_client::Display>, crate::native_display_manager_client::GetDisplayError<String>> {
        self.client.get_display(id, || {
            if self.context.get_display_id()? == id { self.context.display_resources() }
            else { Ok(None) }
        })
    }
}

// ActivityManager(Context, Handler) retains only Context; it neither retains the Handler
// argument nor calls the process-wide IActivityManager Singleton. The outward view retains
// Context, while the cached identity avoids a Context -> manager -> Context strong cycle.
// Later listener registration uses this exact cached Framework manager and its original
// IActivityManager Binder edge, not a Context-owned copy of AMS state.
#[derive(Clone)]
pub struct NativeContextActivityManager {
    _context: NativeApplicationContext,
    _manager: crate::native_activity_manager_framework_client::ActivityManager,
}
/// Outward same-manager lease keeps the actual Context alive without a cached strong cycle.
#[derive(Clone)]
pub struct NativeContextSliceManager {
    _context: NativeApplicationContext,
    _manager: Arc<crate::native_slice_manager::SliceManager>,
}
impl NativeContextSliceManager {
    /// Same-platform field lease of the original cached manager, retaining this consumer's
    /// actual Context root without moving state or allocating a second manager facade.
    pub fn into_owner_lease(self) -> crate::native_slice_manager::ManagerLease {
        crate::native_slice_manager::ManagerLease { manager: self._manager,
            context: self._context.shared_native_reference() }
    }

    pub(super) fn caller_package(&self) -> Vec<u16> {
        self._context.package_name().encode_utf16().collect()
    }

    pub(super) fn manager(&self) -> &crate::native_slice_manager::SliceManager {
        &self._manager
    }

    pub(super) fn context(&self) -> &NativeApplicationContext {
        &self._context
    }
}
impl NativeContextActivityManager {
    /// Original getService -> Context operation package -> AMS process state -> target SDK order.
    pub fn get_package_importance(&self, package: &str) -> binder::Result<i32> {
        self._manager.get_package_importance(
            package,
            || self._context.op_package_name(),
            || self._context.application_target_sdk().map_err(|diagnostic| {
                native_binder_death::failure::callback_failure_to_status(
                    super::context_failure::boundary(diagnostic))
            }),
        )
    }

    /// Original instance `ActivityManager.isLowRamDevice()` delegates to the process-shared
    /// static Build/RoSystemProperties decision; it does not query this manager's AMS Binder.
    pub fn is_low_ram_device(&self) -> Result<bool, String> {
        crate::native_activity_manager_framework_client::is_low_ram_device_static()
    }

    pub fn add_on_uid_importance_listener(
        &self,
        listener: Arc<dyn crate::native_activity_manager_framework_client::UidImportanceListener>,
        cutpoint: i32,
    ) -> binder::Result<()> {
        let package_context = self._context.clone();
        let sdk_context = self._context.clone();
        self._manager.add_on_uid_importance_listener(listener, cutpoint,
            move || package_context.op_package_name(),
            Arc::new(move || sdk_context.application_target_sdk()))
    }
    pub fn remove_on_uid_importance_listener(
        &self,
        listener: &Arc<dyn crate::native_activity_manager_framework_client::UidImportanceListener>,
    ) -> binder::Result<()> {
        self._manager.remove_on_uid_importance_listener(listener)
    }
}

/// DeviceStateManager's Context-cached instance retains the one process-wide Global.
/// Its Java constructor takes no Context; callbacks still use the caller's executor.
#[derive(Clone)]
pub struct NativeContextDeviceStateManager {
    global: Arc<crate::native_device_state_framework::DeviceStateManagerGlobal>,
}
impl NativeContextDeviceStateManager {
    pub fn unregister_sdk_callback(&self, identity: usize) {
        self.global.unregister_sdk_callback(identity);
    }
    /// Original Global wrapper path with the supplied Executor, including Shell's inline branch.
    pub fn register_callback_with_executor(&self,
        callback: Arc<dyn crate::native_device_state_framework::DeviceStateCallback>,
        executor: Arc<dyn crate::native_device_state_framework::CallbackExecutor>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.global.register_callback_with_executor(callback, executor)
    }
    pub fn register_callback(
        &self,
        callback: Arc<dyn crate::native_device_state_framework::DeviceStateCallback>,
        executor: native_handler_runtime::HandlerExecutor,
    ) -> Result<(), String> {
        self.global.register_callback(callback, executor)
    }
}

/// Constructor-only view of the stateless ActivityTaskManager instance. The AOSP constructor
/// is empty and does NOT call getService; its static Binder/recent-task state belongs to later
/// shared Framework operations. No per-Context authority or Java singleton/class-init engine
/// is created just to represent this empty constructor. Operations are not exposed yet.
#[derive(Clone)]
pub struct NativeContextActivityTaskManager { _private: () }

// android.content.Context.DEVICE_ID_DEFAULT. All currently admitted SystemServer Contexts still
// carry ContextImpl.mDeviceId's field initializer; display/virtual-device derivation is gated.
const AUDIO_CONTEXT_DEVICE_ID_DEFAULT: i32 = 0;

/// One `new AudioManager(context)` stored by this Context's CachedServiceFetcher.
#[derive(Clone)]
pub struct NativeContextAudioManager {
    // setContext snapshots these at construction; an Application attached later must not be
    // substituted by re-reading the live outer Context for an already-created AudioManager.
    application: Option<super::ApplicationContext>,
    // The currently admitted system Context has ContextImpl.mDeviceId's original default 0.
    // Non-default createDisplayContext/VirtualDeviceManager construction remains gated.
    _original_context_device_id: i32,
    client: Arc<crate::native_audio_manager_client::AudioManager>,
}

impl crate::native_audio_manager_client::AudioManagerForView for NativeContextAudioManager {
    fn pre_dispatch_key_event(&self, key_code: i32, stream: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        crate::native_audio_manager_owner::pre_dispatch_key_event(key_code, stream)
    }
    fn navigation_repeat_sound_effects_enabled(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        crate::native_audio_manager_owner::navigation_repeat_sound_effects_enabled()
    }
    fn play_sound_effect(&self, effect: i32, user: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        crate::native_audio_manager_owner::play_sound_effect(effect, user, self._original_context_device_id)
    }
}
impl NativeContextAudioManager {
    /// Original same manager's process-static AudioManager.getService lookup.
    pub fn get_ringtone_player(&self)
        -> Result<Option<crate::native_audio_manager_owner::RingtonePlayer>, native_handler_runtime::CallbackFailure> {
        crate::native_audio_manager_owner::get_ringtone_player()
    }
    fn sdk_reference(self: &Arc<Self>) -> crate::native_audio_manager_client::AudioManagerReference {
        use std::ffi::c_void;
        // API: M:android.media.AudioManager#getRingerMode()
        unsafe extern "C" fn retain(data: *const c_void) {
            Arc::increment_strong_count(data.cast::<NativeContextAudioManager>());
        }
        // API: M:android.media.AudioManager#getRingerMode()
        unsafe extern "C" fn release(data: *const c_void) {
            drop(Arc::from_raw(data.cast::<NativeContextAudioManager>()));
        }
        // API: M:android.media.AudioManager#getRingerMode()
        unsafe extern "C" fn ringer_mode(_data: *const c_void, output: *mut i32) -> *mut c_void {
            // The receiver remains this cached manager; AudioManager.getService
            // is the original class-static owner, not a Context-specific service.
            match crate::native_audio_manager_owner::ringer_mode() {
                Ok(value) => { output.write(value); std::ptr::null_mut() },
                Err(error) => error.into_owned_handle(),
            }
        }
        // API: M:android.media.AudioManager#playSoundEffect(int,int)
        unsafe extern "C" fn play_sound_effect_for_user(data: *const c_void, effect: i32, user: i32) -> *mut c_void {
            let manager = &*data.cast::<NativeContextAudioManager>();
            crate::native_audio_manager_owner::play_sound_effect(effect, user, manager._original_context_device_id)
                .err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
        }
        crate::native_audio_manager_client::AudioManagerReference {
            object: unsafe { native_application_abi::SharedReference::from_owned(
                native_application_abi::Reference::from_raw_parts(
                Arc::into_raw(self.clone()).cast(), retain, release,
            )) }, ringer_mode, play_sound_effect_for_user,
        }
    }
    /// Original WAM consumer: construct AudioDeviceAttributes first, then lazily fetch the
    /// process-static IAudioService and pass the Application Context's op package name.
    pub fn set_wired_device_connection_state(&self, native_type: i32, state: i32,
        address: &str, name: &str) -> binder::Result<()> {
        let prepared = self.client.prepare_wired_device_connection_state(
            native_type, state, address, name)?;
        let application = self.application.ok_or_else(||
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("AudioManager.mApplicationContext is null")))?;
        let package = application.op_package_name()?;
        prepared.commit(&package)
    }
}

/// Context owns one PowerManager with both its original power and thermal Binder handles.
#[derive(Clone)]
pub struct NativeContextPowerManager {
    _context: NativeApplicationContext,
    client: crate::native_power_manager_client::PowerManager,
}
impl NativeContextPowerManager {
    pub fn shutdown(&self, confirm: bool, reason: Option<&str>, wait: bool) -> binder::Result<()> {
        self.client.shutdown(confirm, reason, wait)
    }
    /// Delegates to this Context's cached Framework manager and its original Binder.
    pub fn reboot(&self, reason: &str) -> binder::Result<()> {
        self.client.reboot(reason)
    }
    pub fn user_activity(&self, when: i64, no_change_lights: bool) -> binder::Result<()> {
        self.user_activity_with_event(when, 0, i32::from(no_change_lights))
    }
    /// Original System API overload; this same manager evaluates its Context display first.
    pub fn user_activity_with_event(&self, when: i64, event: i32, flags: i32) -> binder::Result<()> {
        let display_id = self._context.get_display_id().map_err(|error|
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(&error)))?;
        self.client.user_activity(display_id, when, event, flags)
    }
    pub fn wake_up(&self, when: i64, reason: i32, details: &str) -> binder::Result<()> {
        let package = self._context.op_package_name()?;
        self.client.wake_up(when, reason, details, &package)
    }
    pub fn go_to_sleep(&self, when: i64, reason: i32, flags: i32) -> binder::Result<()> {
        self.client.go_to_sleep(when, reason, flags)
    }
    pub fn new_wake_lock(&self, flags: i32, tag: &str)
        -> binder::Result<crate::native_power_manager_client::PowerWakeLock> {
        // Original validateWakeLockParameters precedes Context.getOpPackageName. Empty tags
        // are valid; null tags are not represented by this non-null Native consumer boundary.
        crate::native_power_manager_client::validate_wake_lock_parameters(flags as u32, Some(tag))?;
        let package = self._context.op_package_name()?;
        self.client.new_wake_lock(flags, tag, &package, -1).map_err(binder::Status::from)
    }
    /// Creates a wake lock tied to the requested display on this same Context-cached manager.
    pub fn new_wake_lock_for_display(&self, flags: i32, tag: &str, display_id: i32)
        -> binder::Result<crate::native_power_manager_client::PowerWakeLock> {
        // PowerManager.newWakeLock(levelAndFlags, tag, displayId) validates before obtaining
        // the Context op package name, then constructs a token for the supplied display.
        crate::native_power_manager_client::validate_wake_lock_parameters(flags as u32, Some(tag))?;
        let package = self._context.op_package_name()?;
        self.client.new_wake_lock(flags, tag, &package, display_id).map_err(binder::Status::from)
    }
    pub fn is_interactive(&self) -> binder::Result<bool> {
        self.client.is_interactive().map_err(binder::Status::from)
    }
    /// Original PowerManager idle queries use this Context's cached manager and selected
    /// IPowerManager; neither query has a client-side state cache.
    pub fn is_device_idle_mode(&self) -> binder::Result<bool> {
        self.client.is_device_idle_mode()
    }
    pub fn is_light_device_idle_mode(&self) -> binder::Result<bool> {
        self.client.is_light_device_idle_mode()
    }
    /// Same Context-cached PowerManager's PropertyInvalidatedCache-backed Binder query.
    pub fn is_power_save_mode(&self) -> binder::Result<bool> {
        self.client.is_power_save_mode()
    }
    /// Original setPowerSaveModeEnabled on the same Context-selected PowerManager.
    pub fn set_power_save_mode_enabled(&self, mode: bool) -> binder::Result<bool> {
        self.client.set_power_save_mode_enabled(mode)
    }
    /// Original service-specific state of the real Context-selected PowerManager.
    pub fn power_save_state(&self, service_type: i32)
        -> binder::Result<Option<crate::native_power_manager_client::PowerSaveState>> {
        self.client.power_save_state(service_type)
    }
    /// Reads the same Context-cached Framework PowerManager's ThermalService status.
    pub fn get_current_thermal_status(&self) -> binder::Result<i32> {
        self.client.get_current_thermal_status()
    }
    /// Original default overload uses this Context's main ActivityThread H executor.
    pub fn add_thermal_status_listener(&self,
        listener: Arc<dyn crate::native_power_manager_client::OnThermalStatusChangedListener>)
        -> Result<(), crate::native_power_manager_client::ThermalListenerError> {
        self.client.add_thermal_status_listener(listener)
    }
    /// Removes the same registered listener/Binder identity; a failed owner removal retains it.
    pub fn remove_thermal_status_listener(&self,
        listener: &Arc<dyn crate::native_power_manager_client::OnThermalStatusChangedListener>)
        -> Result<(), crate::native_power_manager_client::ThermalListenerError> {
        self.client.remove_thermal_status_listener(listener)
    }
    pub fn brightness_constraint(&self, constraint: i32) -> binder::Result<f32> {
        self.client.brightness_constraint(constraint)
    }

    pub fn new_partial_wake_lock(
        &self,
        tag: &str,
    ) -> Result<crate::native_power_manager_client::PowerWakeLock, i32> {
        self.client.new_partial_wake_lock(tag)
    }
}
impl NativeContextStatsManager {
    pub(super) fn sdk_reference(&self) -> native_application_abi::Reference { self.client.reference() }
    /// AppHibernationService's original Context-cached StatsManager plus its own scheduled
    /// executor. This forwards without constructing a second Manager or changing callback
    /// execution/registration order in the shared StatsManager owner.
    pub fn set_pull_atom_callback_queued(&self, atom: i32,
        metadata: Option<&crate::native_stats_manager::PullAtomMetadata>,
        executor: Arc<dyn crate::native_stats_manager::StatsPullExecutor>,
        callback: Arc<dyn crate::native_stats_manager::StatsPullAtomCallback>)
        -> crate::native_stats_manager::Result<()> {
        self.client.set_pull_atom_callback_queued(atom, metadata, executor, callback)
    }

    /// The actual DIRECT_EXECUTOR consumer; wrapper policy stays in the shared StatsManager.
    pub fn set_pull_atom_callback_direct(&self, atom: i32,
        metadata: Option<&crate::native_stats_manager::PullAtomMetadata>,
        callback: Arc<dyn crate::native_stats_manager::StatsPullAtomCallback>)
        -> crate::native_stats_manager::Result<()> {
        self.client.set_pull_atom_callback_direct(atom, metadata, callback)
    }
    pub fn clear_pull_atom_callback(&self, atom: i32) -> crate::native_stats_manager::Result<()> {
        self.client.clear_pull_atom_callback(atom)
    }
}
impl NativeContextRoleManager {
    /// Same Context CachedServiceFetcher RoleManager; SmsApplication's capability gate queries
    /// availability before collecting candidates, even when Telephony is not SMS-capable.
    pub fn is_role_available(&self, role: &str) -> binder::Result<bool> {
        self.client.is_role_available(role)
    }

    /// Original getSmsRoleHolder(user) on this Context's cached RoleManager.
    pub fn sms_role_holder(&self, user: i32) -> binder::Result<Option<String>> {
        self.client.sms_role_holder(user)
    }

    pub fn role_holders_as_user(&self, role: &str, user: i32) -> binder::Result<Vec<String>> {
        self.client.role_holders_as_user(role, user)
    }

    /// DefaultAppProvider's original addRoleHolderAsUser, using this Context's cached manager
    /// and the supplied original executor. Role keeps permission, persistence and callback ownership.
    pub fn add_role_holder_as_user(&self, role: &str, package: &str, flags: i32, user: i32,
        executor: Arc<dyn native_handler_runtime::Executor>,
        callback: Arc<dyn Fn(bool) + Send + Sync>) -> binder::Result<()> {
        self.client.mutate_role_holders(crate::native_role_client::RoleHolderMutation {
            operation: crate::native_role_client::RoleHolderMutationOperation::Add,
            role_name: role.to_owned(), package_name: Some(package.to_owned()), flags, user_id: user,
        }, executor, Arc::new(move |successful| callback(successful)))
    }

    pub fn add_holders_changed_listener(&self,
        executor: Arc<dyn native_handler_runtime::Executor>,
        listener: Arc<dyn crate::native_role_client::RoleHoldersChangedListener>, user: i32) -> binder::Result<()> {
        self.client.add_holders_changed_listener(executor, listener, user)
    }

    /// Context's original main HandlerExecutor, retaining fallible Runnable dispatch.
    pub fn add_holders_changed_listener_on_handler(&self,
        executor: native_handler_runtime::HandlerExecutor,
        listener: Arc<dyn crate::native_role_client::RoleHoldersChangedListener>, user: i32) -> binder::Result<()> {
        self.client.add_holders_changed_listener_on_handler(executor, listener, user)
    }

    /// Removes the same RoleManager listener and its registered Binder delegate.
    pub fn remove_holders_changed_listener(&self,
        listener: &Arc<dyn crate::native_role_client::RoleHoldersChangedListener>, user: i32) -> binder::Result<()> {
        self.client.remove_holders_changed_listener(listener, user)
    }
}

/// A PermissionManager view retaining its original Context without an Arc cache/backref cycle.
pub struct NativeContextPermissionManager {
    _context: NativeApplicationContext,
    fields: Arc<PermissionFields>,
}
impl NativeContextPermissionManager {
    /// Queries the original registered source authority through this manager's Binder.
    pub fn is_registered_attribution_source(&self,
        source: &framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState)
        -> binder::Result<bool> {
        self.fields.client.is_registered_attribution_source(source)
    }
    /// Flags-zero PermissionManager.getPermissionInfo; op package comes from this Context at
    /// the original call, not from the Binder caller or an AppOps-side fixed package string.
    pub fn permission_definition(&self, name: &str)
        -> binder::Result<Option<crate::native_permission_framework_client::NativePermissionDefinition>> {
        let package = self._context.op_package_name()?;
        self.fields.client.permission_definition(name, &package)
    }
    /// Original per-manager successful split-list cache. No instance lock spans Binder lookup
    /// or the query; concurrent misses may query and overwrite just as in the original method.
    pub fn split_permissions(&self)
        -> binder::Result<Arc<Vec<crate::native_permission_framework_client::NativeSplitPermission>>> {
        if let Some(value) = lock_unpoisoned(&self.fields.split_permissions).clone() {
            return Ok(value);
        }
        let service = PermissionManagerClient::activity_thread_service()?.ok_or_else(||
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("ActivityThread permission manager is null")))?;
        let value = match service.getSplitPermissions() {
            Ok(value) => Arc::new(value),
            Err(error) if error.exception_code() == binder::ExceptionCode::TRANSACTION_FAILED => {
                crate::native_log_output::error(crate::native_log_output::SYSTEM, "PermissionManager",
                    &format!("Error getting split permissions: {error:?}"));
                return Ok(Arc::new(Vec::new()));
            }
            Err(error) => return Err(error),
        };
        *lock_unpoisoned(&self.fields.split_permissions) = Some(value);
        Ok(lock_unpoisoned(&self.fields.split_permissions).as_ref().unwrap().clone())
    }

    /// Flags-zero group query. None is missing metadata, not a missing manager or Binder error.
    pub fn permission_group(&self, name: &str)
        -> binder::Result<Option<crate::native_permission_framework_client::NativePermissionGroup>> {
        self.fields.client.permission_group(name)
    }
}

/// External view of the Context's original ApplicationPackageManager instance fields.
#[derive(Clone)]
pub struct NativeContextPackageManager {
    context: NativeApplicationContext,
    fields: Arc<PackageFields>,
}

fn rethrow_pm_remote(status: binder::Status) -> CallbackFailure {
    let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
        native_binder_death::remote_exception::rethrow_from_system_server(status)
    } else { status };
    native_binder_death::failure::status_to_callback_failure(status)
}

impl NativeContextPackageManager {
    /// ApplicationPackageManager.getInstalledPackagesAsUser on this same retained mPM.
    pub fn installed_package_infos_as_user(&self, flags: i64, user: i32)
        -> Result<Vec<crate::native_package_client::PackageInfo>, CallbackFailure> {
        self.fields.client.installed_package_infos(flags, user).map_err(rethrow_pm_remote)
    }

    /// Same retained ApplicationPackageManager mPM; no service lookup, state
    /// copy or PackageManagerInternal shortcut is substituted for its Binder.
    pub fn shortcut_package_client(&self)->crate::native_package_client::NativePackageClient{
        self.fields.client.clone()
    }
    /// Original ApplicationPackageManager cache/check and retained IPackageManager.
    pub fn is_safe_mode(&self)->Result<bool,CallbackFailure>{self.fields.is_safe_mode()}
    pub(crate) fn generated_widget_receiver_label(manager:Option<&Self>,
        info:&crate::native_appwidget_manager_client::provider_info::ProviderActivityInfo)
        ->Result<Option<Arc<Vec<u16>>>,CallbackFailure>{
        package_text::generated_widget_receiver_label(manager,info)
    }
    /// Original notifyBatteryStats UID overload; RemoteException is rethrown before return.
    pub fn app_standby_battery_stats_uid(&self, package: Option<&str>, user: i32)
        -> Result<Option<i32>, CallbackFailure> {
        self.fields.client.app_standby_battery_stats_uid(package, user).map_err(|error|
            native_binder_death::failure::status_to_callback_failure(
                if native_binder_death::is_remote_aidl_exception_status(&error) {
                    native_binder_death::remote_exception::rethrow_from_system_server(error)
                } else { error }))
    }
    /// Original ApplicationPackageManager getter, catching only RemoteException for rethrow.
    pub fn wellbeing_package_name(&self) -> Result<Option<String>, CallbackFailure> {
        self.fields.client.wellbeing_package_name().map_err(|error| {
            let failure = native_binder_death::failure::status_to_callback_failure(error);
            if !native_binder_death::is_remote_callback_failure(&failure) { return failure; }
            let Some(cause) = native_throwable_sdk::retained_cause(&failure) else { return failure; };
            // Original APM rethrowAsRuntimeException: the actual DeadObject remains
            // the cause; this is NOT rethrowFromSystemServer's DeadSystem replacement.
            native_throwable_sdk::runtime_exception_cause(cause)
        })
    }
    /// Same Context manager's original ordered HEADLESS_APP_CHECK_FLAGS query.
    pub fn app_standby_headless_candidates(&self) -> Result<Vec<String>, CallbackFailure> {
        self.fields.client.app_standby_headless_candidates().map_err(|error|
            native_binder_death::failure::status_to_callback_failure(
                if native_binder_death::is_remote_aidl_exception_status(&error) {
                    native_binder_death::remote_exception::rethrow_from_system_server(error)
                } else { error }))
    }
    /// AppStandby's single-package getPackageInfoAsUser with HEADLESS_APP_CHECK_FLAGS.
    /// None is the original NameNotFound outcome. A package can exist without an
    /// eligible ApplicationInfo, in which case the headless cache is left alone.
    pub fn app_standby_headless_system_package(&self, package: Option<&str>, user: i32)
        -> Result<Option<bool>, CallbackFailure> {
        const HEADLESS_APP_CHECK_FLAGS: i64 = 0x001c_0200;
        const FLAG_SYSTEM_OR_UPDATED_SYSTEM_APP: i32 = 1 | (1 << 7);
        let result = crate::native_package_framework_cache::package_info_original(
            package, user, HEADLESS_APP_CHECK_FLAGS,
        ).map_err(native_binder_death::failure::status_to_callback_failure)?;
        Ok(result.map(|info| {
            #[cfg(target_os = "android")]
            let flags = info.application.as_ref().map(|app| app.flags());
            #[cfg(not(target_os = "android"))]
            let flags = info.applicationInfo.as_ref().map(|app| app.flags);
            flags.is_some_and(|flags| flags & FLAG_SYSTEM_OR_UPDATED_SYSTEM_APP != 0)
        }))
    }
    /// Separate, live MAIN/LAUNCHER query on the same manager and retained Binder.
    pub fn app_standby_system_launcher_packages(&self) -> Result<Vec<String>, CallbackFailure> {
        self.fields.client.app_standby_system_launcher_packages().map_err(|error|
            native_binder_death::failure::status_to_callback_failure(
                if native_binder_death::is_remote_aidl_exception_status(&error) {
                    native_binder_death::remote_exception::rethrow_from_system_server(error)
                } else { error }))
    }
    /// Original three-argument ApplicationPackageManager.queryContentProviders.
    /// Flags observe the input UID's user before Package derives its own target user;
    /// remote failures rethrow through the existing actual RemoteException producer.
    pub fn query_content_providers(&self, process_name: Option<&str>, uid: i32, flags: i64)
        -> Result<Vec<crate::native_package_client::ProviderComponent>, native_handler_runtime::CallbackFailure> {
        self.query_content_providers_with_metadata(process_name, uid, flags, None)
    }

    /// Original four-argument query; metadata predicates remain in Package's Computer,
    /// not a client-side filter over an already flag-cleared ProviderInfo.
    pub fn query_content_providers_with_metadata(&self, process_name: Option<&str>, uid: i32,
        flags: i64, metadata_key: Option<&str>)
        -> Result<Vec<crate::native_package_client::ProviderComponent>, native_handler_runtime::CallbackFailure> {
        let result = self.update_flags_for_component(flags, uid / 100_000)
            .and_then(|flags| self.fields.client.query_content_providers_with_metadata(
                process_name, uid, flags, metadata_key));
        result.map_err(|status| {
            let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status };
            native_binder_death::failure::status_to_callback_failure(status)
        })
    }

    /// Original startSetupActivity query on this Context's cached manager and retained Binder.
    /// The fixed Intent still evaluates its resolver before the flag/user query.
    pub fn upgrade_setup_activities(&self)
        -> Result<Vec<String>, native_handler_runtime::CallbackFailure> {
        let _resolver = self.context.content_resolver()
            .map_err(super::context_failure::boundary)?;
        let user = self.context.registration_user_id();
        let flags = self.update_flags_for_component(0x0010_0480, user)
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        self.fields.client.upgrade_setup_activities(flags, user).map_err(|status| {
            let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status };
            native_binder_death::failure::status_to_callback_failure(status)
        })
    }

    /// Same ContextImpl cached PackageFields; no Context or service reconstruction.
    pub fn reference(&self) -> native_package_manager_reference::PackageManagerReference {
        unsafe { native_package_manager_reference::PackageManagerReference::from_original_fields(
            self.fields.clone()) }
    }
    /// SmsApplication's public PackageManager component query through this same Context's
    /// cached ApplicationPackageManager/Binder. The Package owner enforces caller/user access.
    pub fn query_sms_application_components(&self, action: &str, kind: i32,
        data_uri: Option<&str>, mime_type: Option<&str>, flags: i64, user_id: i32)
        -> binder::Result<Vec<crate::native_package_client::SmsApplicationComponent>> {
        self.fields.client.query_sms_application_components(action, kind, data_uri,
            mime_type, flags, user_id)
    }
    /// ApplicationPackageManager.mInstaller is volatile: do not hold its slot across Binder,
    /// and permit racing constructors as Java does. Each caller returns the current cache.
    pub fn package_installer(&self) -> binder::Result<Arc<NativeContextPackageInstaller>> {
        if let Some(installer) = lock_unpoisoned(&self.fields.installer).clone() {
            return Ok(installer);
        }
        (|| {
            let binder = self.fields.client.get_package_installer()?;
            let package_name = self.context.package_name();
            let attribution_tag = self.context.attribution_tag().map(str::to_owned);
            let user_id = self.context.registration_user_id();
            // PackageInstaller's requireNonNull follows evaluation of all constructor args.
            let binder = binder.ok_or_else(|| binder::Status::new_exception_str(
                binder::ExceptionCode::NULL_POINTER, Some("installer cannot be null")))?;
            let client = crate::native_package_installer_client::NativePackageInstallerClient::from_binder(binder)?;
            *lock_unpoisoned(&self.fields.installer) = Some(Arc::new(NativeContextPackageInstaller {
                client, _installer_package_name: package_name,
                _attribution_tag: attribution_tag, _user_id: user_id,
                session_delegates: crate::native_package_installer_client::session_callback_delegate::SessionDelegates::new(),
            }));
            Ok(lock_unpoisoned(&self.fields.installer).as_ref().unwrap().clone())
        })().map_err(|error| if native_binder_death::is_remote_aidl_exception_status(&error) {
            native_binder_death::remote_exception::rethrow_from_system_server(error)
        } else { error })
    }
    /// Original Context-cached ApplicationPackageManager.getPropertyAsUser application query.
    /// The Context user and retained mPM determine authority; missing/filtered stays nullable.
    pub fn application_boolean_property(&self, property_name: &str, package_name: &str)
        -> binder::Result<Option<bool>> {
        self.fields.client.application_boolean_property(property_name, package_name,
            self.context.registration_user_id()).map_err(|error|
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error })
    }
    /// Original public getProperty on this Context's retained mPM and user. The immutable
    /// first selected Property remains in its Framework owner, including non-Boolean values.
    pub fn get_application_property(&self, property_name: Option<&[u16]>, package_name: Option<&[u16]>)
        -> Result<Arc<crate::native_package_manager_property::Property>, native_handler_runtime::CallbackFailure> {
        crate::native_package_manager_context::get_application_property_from_reference(
            &self.reference(), property_name, package_name, self.context.registration_user_id())
    }
    /// Original resolveActivity(explicit Intent, 0) evaluation on this cached manager.
    /// The returned ComponentName is observed only for nullness by PRE_BOOT; no caller-side
    /// package scan, cross-user substitution or exception conversion is inserted.
    pub fn resolve_explicit_activity(&self, package_name: &str, class_name: &str)
        -> binder::Result<Option<String>> {
        (|| {
            // Intent.resolveTypeIfNeeded evaluates getContentResolver even when neither a
            // data URI nor MIME type is present.  It then returns null without provider I/O.
            let _resolver = self.context.content_resolver().map_err(|error|
                binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                    Some(&error)))?;
            let user = self.context.registration_user_id();
            self.update_flags_for_component(0, user)?;
            self.fields.client.resolve_explicit_activity(package_name, class_name, 0, user)
        })().map_err(|error| if native_binder_death::is_remote_aidl_exception_status(&error) {
            native_binder_death::remote_exception::rethrow_from_system_server(error)
        } else { error })
    }

    /// This same Context's original ApplicationPackageManager.resolveActivity. The real
    /// CellBroadcast consumer supplies a no-data/no-component Intent and MATCH_SYSTEM_ONLY.
    /// Native Context diagnostics remain Unknown CF, never invented Android ISE status.
    pub fn resolve_activity(&self, intent: &crate::native_intent::Intent, flags: i64)
        -> Result<Option<crate::native_intent::ComponentName>, native_handler_runtime::CallbackFailure> {
        self.resolve_activity_query(intent,flags,|client,mime,flags,user|
            client.resolve_activity(intent,mime,flags,user))
    }

    /// Original Partner queryBroadcastReceivers. Retain the same Context manager
    /// and expose only the ordered ActivityInfo.packageName values it consumes.
    pub fn query_broadcast_receiver_package_names(&self, intent: &crate::native_intent::Intent,
        flags: i64) -> Result<Vec<String>, native_handler_runtime::CallbackFailure> {
        // resolveTypeIfNeeded evaluates the real resolver even for a no-data Intent.
        let _resolver = self.context.content_resolver().map_err(super::context_failure::boundary)?;
        if intent.data_uri.is_some() || intent.data.has_uri || intent.mime_type.is_some()
            || intent.package_name.is_some() || intent.component.is_some() || !intent.categories.is_empty() {
            return Err(super::context_failure::boundary(
                "queryBroadcastReceivers package projection requires its original implicit no-data Intent"));
        }
        let user = self.context.registration_user_id();
        let flags = if intent.flags & 0x0000_0100 != 0 { flags | 0x1000_0000 } else { flags };
        let flags = self.update_flags_for_component(flags, user)
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        self.fields.client.receiver_package_names(intent.action.as_deref(), intent.flags, flags, user)
            .map_err(|status| {
                let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
                    native_binder_death::remote_exception::rethrow_from_system_server(status)
                } else { status };
                native_binder_death::failure::status_to_callback_failure(status)
            })
    }

    /// Original queryIntentServices through this Context's cached PackageManager.
    /// IMMS supplies its real user-aware Context; this call captures no result cache.
    pub fn query_intent_services(&self, intent: &crate::native_intent::Intent, flags: i64)
        -> Result<Vec<crate::native_package_client::ServiceResolveInfo>,
            native_handler_runtime::CallbackFailure> {
        self.query_intent_services_as_user(intent, flags, self.context.registration_user_id())
    }

    /// Original explicit-user overload. Intent.resolveTypeIfNeeded evaluates this
    /// Context's resolver before flag adjustment, even for IMMS's no-data Intent.
    pub fn query_intent_services_as_user(&self, intent: &crate::native_intent::Intent,
        flags: i64, user: i32) -> Result<Vec<crate::native_package_client::ServiceResolveInfo>,
            native_handler_runtime::CallbackFailure> {
        let resolver = self.context.content_resolver()
            .map_err(super::context_failure::boundary)?;
        if intent.data_uri.is_none() && intent.data.has_uri {
            return Err(super::context_failure::boundary(
                "queryIntentServices requires the original Intent Uri identity, not decomposed data"));
        }
        let mut resolved_type = intent.mime_type.clone();
        if resolved_type.is_none() && intent.data_uri.as_deref().and_then(|uri|
            uri.split_once(':')).map_or(false, |(scheme, _)| scheme == "content") {
            extern "C" { fn getuid() -> u32; }
            if intent.component.is_some() && !matches!(unsafe { getuid() }, 0 | 1000) {
                return Err(super::context_failure::boundary(
                    "queryIntentServices explicit APP MIME shortcut needs current ActivityThread package"));
            }
            if intent.component.is_none() {
                let uri = crate::native_content_runtime::ContentUri::parse(
                    intent.data_uri.as_deref().expect("checked original content Uri"))
                    .map_err(crate::native_content_runtime::ContentError::into_callback_failure)?;
                resolved_type = resolver.get_type(&uri, self.context.registration_user_id())
                    .map_err(crate::native_content_runtime::ContentError::into_callback_failure)?;
            }
        }
        // Original nonnull Intent prefix, followed by the existing shared StrictMode/
        // implicit-direct-boot branch. AUTO and explicit classes do not warn; the
        // independent MATCH_DISABLED_COMPONENTS query retains the original warning path.
        let flags = if intent.flags & 0x0000_0100 != 0 {
            flags | 0x1000_0000
        } else { flags };
        let flags = self.update_flags_for_component(flags, user)
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        self.fields.client.query_intent_services(intent, resolved_type.as_deref(), flags, user)
            .map_err(|status| {
                let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
                    native_binder_death::remote_exception::rethrow_from_system_server(status)
                } else { status };
                native_binder_death::failure::status_to_callback_failure(status)
            })
    }

    /// PackageItemInfo.loadXmlMetaData on the same returned ServiceInfo. A missing/
    /// empty Bundle or zero key is genuinely null; wrong types execute BaseBundle's
    /// original warnings/default. XML uses its ApplicationInfo paths, not a live requery.
    pub fn load_service_xml_metadata(&self, service: &crate::native_package_client::ServiceResolveInfo,
        name: &str) -> Result<Option<native_system_resources_client::XmlResourceParser>,
            native_handler_runtime::CallbackFailure> {
        if !service.metadataPresent { return Ok(None); }
        use native_bundle_object_client::{ProjectedMetadataIntError, ProjectedMetadataScalar, Text};
        let scalar = match service.service.metadata.iter().find(|entry| entry.name == name) {
            None => ProjectedMetadataScalar { present: false, kind: 0, bits: 0,
                text: Text { data: std::ptr::null(), length: 0 } },
            Some(entry) => ProjectedMetadataScalar { present: true, kind: entry.kind,
                bits: entry.bits, text: Text { data: entry.text.as_ptr(), length: entry.text.len() } },
        };
        let id = native_bundle_object_client::projected_metadata_get_int(name, scalar)
            .map_err(|error| match error {
                ProjectedMetadataIntError::InvalidCarrier(status) =>
                    super::context_failure::boundary(format!(
                        "ServiceInfo metadata carrier is invalid: {status:?}")),
                ProjectedMetadataIntError::Log(original) => original,
            })? as u32;
        if id == 0 { return Ok(None); }
        self.xml_for_resolved_application(&service.service.packageName, id,
            &service.applicationResources).map_err(|error| error.into_callback_failure())
    }

    /// InputMethodInfo's separate getResourcesForApplication(si.applicationInfo).
    /// Reuse the same returned value; neither XML opening nor this call re-resolves Package.
    pub fn resolved_service_resources(&self, service: &crate::native_package_client::ServiceResolveInfo)
        -> Result<native_system_resources_client::PackageResources,
            native_handler_runtime::CallbackFailure> {
        self.resources_for_resolved_application(&service.applicationResources)
    }

    /// Original MATCH_SYSTEM_ONLY ApplicationInfo query through this cached manager.
    /// No component-detail flags are set, so updateFlagsForApplication adds no Direct Boot check.
    /// Only NameNotFound is represented by None; producer failures keep their original status.
    pub fn network_policy_system_application(&self, package: &str, user: i32)
        -> binder::Result<Option<(i32, bool)>> {
        self.fields.client.network_policy_system_application(package, user)
    }

    /// Original fixed resource Intent query through this Context's ApplicationPackageManager.
    pub fn connectivity_resource_activities(&self)
        -> binder::Result<Vec<crate::native_package_client::ResourceActivity>> {
        self.system_resource_activities("com.android.server.connectivity.intent.action.SERVICE_CONNECTIVITY_RESOURCES_APK")
    }

    /// Original action-only MATCH_SYSTEM_ONLY query for the resource APK of a platform service.
    pub fn system_resource_activities(&self, action: &str)
        -> binder::Result<Vec<crate::native_package_client::ResourceActivity>> {
        (|| {
            // resolveTypeIfNeeded evaluates getContentResolver even for a null-data Intent.
            let _resolver = self.context.content_resolver().map_err(|error|
                binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(error)))?;
            let user = self.context.registration_user_id();
            self.update_flags_for_component(0x0010_0000, user)?;
            self.fields.client.system_resource_activities(action, user)
        })().map_err(|error|
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error })
    }
    /// This Context's user and retained ApplicationPackageManager; None is exclusively the
    /// checked NameNotFound outcome, never a swallowed permission or remote failure.
    pub fn service_info(&self, component: &crate::native_intent::ComponentName, flags: i64)
        -> binder::Result<Option<crate::native_package_client::ServiceComponent>> {
        self.fields.client.service_info(component, flags, self.context.registration_user_id())
    }

    /// Original getServiceInfo(ComponentInfoFlags) on this Context's cached
    /// ApplicationPackageManager. The one ServiceInfo query supplies both its
    /// ApplicationInfo resource paths and metadata to the actual IMS reader.
    pub fn service_info_facts(&self, component: &crate::native_intent::ComponentName, flags: i64)
        -> Result<crate::native_package_client::ServiceResolveInfo,
            native_handler_runtime::CallbackFailure> {
        self.optional_service_info_facts(component, flags)?
            .ok_or_else(|| super::context_failure::package_name_not_found(&component.to_string()))
    }

    pub(crate) fn optional_service_info_facts(&self, component: &crate::native_intent::ComponentName, flags: i64)
        -> Result<Option<crate::native_package_client::ServiceResolveInfo>, CallbackFailure> {
        let user = self.context.registration_user_id();
        (|| {
            let flags = self.update_flags_for_component(flags, user)?;
            self.fields.client.service_info_facts(component, flags, user)
        })().map_err(|status| {
            let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status };
            native_binder_death::failure::status_to_callback_failure(status)
        })
    }

    /// Same Context-cached ApplicationPackageManager, with both direct-boot bits explicit.
    pub fn installed_package_permissions_as_user(&self, flags: i64, user_id: i32)
        -> binder::Result<Vec<crate::native_package_client::InstalledPackageInfo>> {
        self.fields.client.installed_package_permissions_as_user(flags, user_id)
    }

    /// This cached ApplicationPackageManager's one named GET_PERMISSIONS query.
    pub fn package_permissions_as_user(&self, package_name: &str, user_id: i32)
        -> binder::Result<Option<crate::native_package_client::InstalledPackageInfo>> {
        self.fields.client.package_permissions_as_user(package_name, user_id)
    }

    /// Original nullable, shared-cache PackageManager.getPackagesForUid result.
    pub fn packages_for_uid(&self, uid: i32) -> binder::Result<Option<Vec<String>>> {
        self.fields.client.packages_for_uid(uid)
    }

    /// Original uncached PackageManager.getNameForUid result.
    pub fn name_for_uid(&self, uid: i32) -> binder::Result<Option<String>> {
        self.fields.client.name_for_uid(uid)
    }

    /// AppStandby's ordered system-user package query through this Context's one cached
    /// ApplicationPackageManager and its retained Package Binder.
    pub fn app_standby_installed_packages_for_system_user(&self)
        -> binder::Result<Vec<crate::native_package_client::AppStandbyInstalledPackage>> {
        self.fields.client.app_standby_installed_packages_for_system_user()
    }

    /// AppStandby's ordered system-application query on the same cached manager instance.
    pub fn app_standby_installed_system_applications(&self)
        -> binder::Result<Vec<crate::native_package_client::AppStandbyInstalledApplication>> {
        self.fields.client.app_standby_installed_system_applications()
    }

    /// Original ApplicationPackageManager.getInstalledPackagesAsUser for UsageStats unlock.
    /// The Context-cached PM and its retained mPM are queried at the Handler call site.
    pub fn usage_stats_installed_packages_as_user(&self, user_id: i32)
        -> binder::Result<Vec<crate::native_package_client::UsageInstalledPackageInfo>> {
        self.fields.client.usage_stats_installed_packages_as_user(user_id)
    }

    /// The fixed USER_SYSTEM keyboard-layout broadcast query on this Context's cached
    /// ApplicationPackageManager. Package preserves ResolveInfo ordering and metadata.
    pub fn query_system_keyboard_layout_receivers(&self)
        -> binder::Result<Vec<KeyboardLayoutReceiver>> {
        self.fields.client.query_system_keyboard_layout_receivers()
    }

    /// Same APM receiver lookup. None denotes the NameNotFound outcome consumed
    /// by KeyboardLayoutManager's original ignored catch, not an empty query.
    pub fn receiver_info(&self, component: &crate::native_intent::ComponentName, flags: i64)
        -> binder::Result<Option<crate::native_package_client::ReceiverResolveInfo>> {
        self.fields.client.receiver_info(component, flags, self.context.user_id() as i32)
            .map_err(|error| if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error })
    }

    /// RegisteredServicesCache's fixed query on this Context's cached PackageManager. Both
    /// direct-boot bits are explicit, so no implicit-direct-boot policy callback is added.
    pub fn query_sync_adapter_services(&self, user_id: i32, allow_instant: bool)
        -> binder::Result<Vec<crate::native_package_client::SyncAdapterService>> {
        self.fields.client.query_sync_adapter_services(user_id, allow_instant)
            .map_err(|error| if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error })
    }

    /// getResourcesForApplication(serviceInfo.applicationInfo), using the same query's
    /// resource paths. The caller owns XML opening, parsing and its original finally close.
    pub fn sync_adapter_resources(&self, service: &crate::native_package_client::SyncAdapterService)
        -> Result<native_system_resources_client::PackageResources, native_handler_runtime::CallbackFailure> {
        self.resources_for_resolved_application(&service.applicationResources)
    }

    /// Original getResourcesForApplication(receiver.applicationInfo), evaluated only after
    /// that receiver's label has been loaded. The asset paths and generation come from the
    /// same ResolveInfo query snapshot, not a second package-name lookup.
    pub fn keyboard_receiver_resources(&self, receiver: &KeyboardLayoutReceiver)
        -> Result<native_system_resources_client::PackageResources, native_handler_runtime::CallbackFailure> {
        self.resources_for_resolved_application(&receiver.applicationResources)
    }

    pub fn resources_for_resolved_application(&self, info: &crate::native_package_client::ApplicationResources)
        -> Result<native_system_resources_client::PackageResources, native_handler_runtime::CallbackFailure> {
        self.resources_for_resolved_application_optional(info)?
            .ok_or_else(|| super::context_failure::package_name_not_found(&info.packageName))
    }

    /// APM's String overload first obtains the same cached ApplicationInfo with its original
    /// sDefaultFlags (GET_SHARED_LIBRARY_FILES), then consumes those paths. "android" is not
    /// the ApplicationInfo overload's special "system" package and must not use Resources.getSystem.
    pub fn resources_for_application(&self, package: &str)
        -> Result<native_system_resources_client::PackageResources, native_handler_runtime::CallbackFailure> {
        self.resources_for_application_with_flags(package, 0)
    }

    /// Same ApplicationInfo cache and Resources construction for callers that explicitly
    /// select additional getApplicationInfo flags before getResourcesForApplication(info).
    pub(crate) fn resources_for_application_with_flags(&self, package: &str, flags: i64)
        -> Result<native_system_resources_client::PackageResources, native_handler_runtime::CallbackFailure> {
        let info = self.fields.client.application_info(package, 0x400 | flags, self.context.user_id() as i32)
            .map_err(|status| if native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status }).map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(|| super::context_failure::package_name_not_found(package))?;
        if info.packageName == "system" {
            return Err(super::context_failure::OperationFailure::from(
                "APM system ApplicationInfo's actual SystemUiContext Resources projection is unfinished".to_owned())
                .into_callback_failure());
        }
        let resources = info.resources.as_ref().ok_or_else(||
            super::context_failure::OperationFailure::from(
                "Package ApplicationInfo resource paths are unfinished for this result".to_owned())
                .into_callback_failure())?;
        self.resources_for_resolved_application(resources)
    }

    fn resources_for_resolved_application_optional(&self,
        info: &crate::native_package_client::ApplicationResources)
        -> Result<Option<native_system_resources_client::PackageResources>, native_handler_runtime::CallbackFailure> {
        self.resources_for_resolved_application_configured_optional(info, None)
    }

    fn resources_for_resolved_application_configured_optional(&self,
        info: &crate::native_package_client::ApplicationResources,
        configuration: Option<&crate::native_configuration::Configuration>)
        -> Result<Option<native_system_resources_client::PackageResources>, native_handler_runtime::CallbackFailure> {
        (|| -> Result<_, super::context_failure::OperationFailure> {
        let generation = u64::try_from(info.packageGeneration)
            .map_err(|_| "Resolved ApplicationInfo Package generation is negative".to_owned())?;
        let user = u32::try_from(info.uid)
            .map_err(|_| "Resolved ApplicationInfo UID is negative".to_owned())? / 100_000;
        let facts = native_framework_resources::PackageResourcesAssetFacts::new(
            info.packageName.clone(), user, generation,
            Some(PathBuf::from(info.baseResourcePath.as_str())),
            info.splitResourcePaths.iter().map(|path| PathBuf::from(path.as_str())).collect(),
            info.sharedLibraryFiles.iter().map(|path| PathBuf::from(path.as_str())).collect(),
            info.overlayPaths.as_ref().into_iter().flatten().map(|path|
                path.as_ref().map(|path| PathBuf::from(path.as_str()))
                    .ok_or_else(|| "Resolved ApplicationInfo contains a null overlay path".to_owned()))
                .collect::<Result<Vec<_>, _>>()?,
        ).map_err(|error| error.to_string())?;
        // ApplicationPackageManager.getResourcesForApplication(ApplicationInfo) passes the
        // ApplicationInfo source/public source and *all* split paths to ActivityThread's
        // getTopLevelResources. LoadedApk.getSplitPaths(null)'s base-configuration filtering
        // belongs to a different caller and must not be applied to this receiver lookup.
        match configuration {
            Some(configuration) => crate::native_resources_manager::create_configured_package_resources(&facts, configuration),
            None => crate::native_resources_manager::get_package_resources(&facts),
        }.map_err(Into::into)
        })().map_err(super::context_failure::OperationFailure::into_callback_failure)
    }

    /// Current Context user's live ProviderInfo lookup on its retained Package Binder.
    pub fn resolve_content_provider(&self, authority: Option<&str>, flags: i64)
        -> binder::Result<Option<crate::native_package_client::ProviderComponent>> {
        self.resolve_content_provider_as_user(authority, flags, self.context.user_id() as i32)
    }

    /// ApplicationPackageManager.resolveContentProviderAsUser on this same Context's mPM.
    /// Preserve the explicit user and original Binder result, including absent ProviderInfo.
    pub fn resolve_content_provider_as_user(&self, authority: Option<&str>, flags: i64, user_id: i32)
        -> binder::Result<Option<crate::native_package_client::ProviderComponent>> {
        (|| {
            let flags = self.update_flags_for_component(flags, user_id)?;
            self.fields.client.resolve_content_provider(authority, flags, user_id)
        })().map_err(|error|
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error })
    }

    // resolveContentProviderAsUser passes a null Intent: no FLAG_DIRECT_BOOT_AUTO is
    // supplied, and updateFlagsForComponent returns the caller's flags unchanged.
    fn update_flags_for_component(&self, flags: i64, user_id: i32) -> binder::Result<i64> {
        const DIRECT_BOOT_MATCH: i64 = 0x0004_0000 | 0x0008_0000 | 0x1000_0000;
        if flags & DIRECT_BOOT_MATCH == 0 {
            self.on_implicit_direct_boot(user_id)?;
        }
        Ok(flags)
    }

    fn on_implicit_direct_boot(&self, user_id: i32) -> binder::Result<()> {
        let operations = self.context.strict_mode_vm_operations()?;
        // Root supplies the original resident Runtime's two operations; no policy snapshot
        // or readiness/default-false fallback participates in this live mask query.
        if !unsafe { (operations.vm_implicit_direct_boot_enabled)() } { return Ok(()); }
        let process_user = super::process_user_id() as i32;
        if user_id == process_user && self.fields.user_unlocked.load(Ordering::SeqCst) {
            return Ok(());
        }
        let manager = self.context.user_manager()?.ok_or_else(||
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("Context UserManager is null")))?;
        if manager.is_user_unlocking_or_unlocked(user_id)? {
            if user_id == process_user {
                self.fields.user_unlocked.store(true, Ordering::SeqCst);
            }
        } else {
            let failure = unsafe { (operations.on_implicit_direct_boot)() };
            if !failure.is_null() {
                // The shared owner transfers one handle. Adopt that exact reference once;
                // the existing Binder bridge retains its original cause/readout and release.
                return Err(native_binder_death::failure::callback_failure_to_status(unsafe {
                    native_handler_runtime::CallbackFailure::from_owned_handle(failure)
                }));
            }
        }
        Ok(())
    }

    pub fn provider_info(&self, package: &str, class_name: &str, flags: i64)
        -> binder::Result<Option<crate::native_package_client::ProviderComponent>> {
        let user = self.context.user_id() as i32;
        (|| {
            let flags = self.update_flags_for_component(flags, user)?;
            self.fields.client.provider_info(package, class_name, flags, user)
        })().map_err(|error|
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error })
    }

    pub fn component_enabled_setting(&self, package: &str, class_name: &str)
        -> binder::Result<i32> {
        self.fields.client.component_enabled_setting(package, class_name, self.context.user_id() as i32)
    }

    /// Flags-zero getPermissionInfo. None represents the NameNotFound outcome caught by
    /// AppOps; transport/security failures remain distinct errors.
    pub fn permission_definition(&self, name: &str)
        -> binder::Result<Option<crate::native_permission_framework_client::NativePermissionDefinition>> {
        self.context.permission_manager()?.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("PermissionManager is null")))?
            .permission_definition(name)
    }
    /// Name-only query through the original shared ApplicationPackageManager cache.
    pub fn package_names_for_uid(&self, uid: i32) -> binder::Result<Option<Vec<String>>> {
        self.fields.client.package_names_for_uid(uid)
    }

    /// RegisteredServicesCache.inSystemImage's separate flags=0 PackageInfo lookup. The
    /// Context user is intentional even when the preceding UID belongs to a different user.
    pub fn package_info(&self, package: &str)
        -> binder::Result<Option<Arc<crate::native_package_framework_cache::OriginalPackageInfo>>> {
        // Framework readers retain the same cache-issued object as the nullable public
        // path. Reading its system flag does not copy or replace the PackageInfo allocation.
        self.package_info_nullable(Some(package))
    }
    /// Same flags-zero query, including a nullable original package argument.
    pub fn package_info_nullable(&self, package: Option<&str>)
        -> binder::Result<Option<Arc<crate::native_package_framework_cache::OriginalPackageInfo>>> {
        crate::native_package_framework_cache::package_info_original(
            package, self.context.user_id() as i32, 0)
    }
    /// Original Wallpaper default-component check reads both direct-boot flags
    /// in the same flags-keyed PackageManager cache and this manager's Context user.
    pub fn package_info_flags(&self, package: Option<&str>, flags: i64)
        -> Result<Option<Arc<crate::native_package_framework_cache::OriginalPackageInfo>>, CallbackFailure> {
        crate::native_package_framework_cache::package_info_original(
            package, self.context.user_id() as i32, flags)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    /// Zen's original MATCH_ANY_USER read in PackageManager's same shared flags-keyed cache.
    pub fn package_info_match_any_user(&self, package: &str)
        -> binder::Result<Option<crate::native_package_client::PackageInfo>> {
        self.fields.client.framework_package_info_match_any_user(package,
            self.context.user_id() as i32)
    }
    /// Original uncached getInstalledPackagesAsUser on this Context manager's retained mPM.
    pub fn installed_packages_as_user(&self, flags: i64, user: i32)
        -> binder::Result<Vec<crate::native_package_client::InstalledPackageInfo>> {
        self.fields.client.installed_package_permissions_as_user(flags, user).map_err(|error|
            if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error })
    }

    /// ApplicationPackageManager.getPackageInfo(MATCH_APEX) uses the same Context user and
    /// PackageInfo cache. This flag requests no component details/implicit-DirectBoot check.
    /// None is the original NameNotFound outcome; other exceptions must not select a fallback.
    pub fn package_info_match_apex(&self, package: &str)
        -> binder::Result<Option<crate::native_package_client::PackageInfo>> {
        self.fields.client.framework_package_info_match_apex(package,
            self.context.user_id() as i32)
    }

    /// RegisteredServicesCache.updateServices reads the original low 32-bit versionCode
    /// through the same shared ApplicationInfo cache, once per retained service row.
    pub fn registered_service_application_version(&self, package: &str, user_id: i32)
        -> binder::Result<Option<i32>> {
        self.fields.client.application_info(package, 0, user_id)
            .map(|info| info.map(|info| info.versionCode))
    }
    pub fn attention_service_package_name(&self) -> binder::Result<Option<String>> {
        self.fields.client.attention_service_package_name()
    }
    pub fn system_captions_service_package_name(&self) -> binder::Result<Option<String>> {
        self.fields.client.system_captions_service_package_name()
    }

    pub fn has_sha256_signing_certificate(&self, package: &str, certificate: &[u8]) -> binder::Result<bool> {
        self.fields.client.has_sha256_signing_certificate(package, certificate)
    }
    pub fn application_info_system_app(&self, package: &str) -> binder::Result<Option<bool>> {
        self.fields.client.application_info_system_app(package, self.context.user_id() as i32)
    }
    /// ApplicationPackageManager.getApplicationInfo(MATCH_SYSTEM_ONLY), through the same
    /// Framework ApplicationInfo cache and Binder authority. None denotes NameNotFound.
    pub fn system_application_uid(&self, package: &str) -> binder::Result<Option<i32>> {
        self.fields.client.application_info(package, 0x0010_0000, self.context.user_id() as i32)
            .map(|info| info.map(|info| info.uid))
    }
    /// DeviceIdle's getApplicationInfo(package, flags) on this Context's cached PackageManager.
    /// Return the original ApplicationInfo packageName and UID from the same shared-cache query,
    /// not the query name or a second lookup. Only NameNotFound is None; errors stay unchanged.
    pub fn application_package_name_and_uid(&self, package: &str, flags: i64)
        -> binder::Result<Option<(String, i32)>> {
        self.fields.client.application_info(package, flags, self.context.user_id() as i32)
            .map(|info| info.map(|info| (info.packageName, info.uid)))
    }
    /// Original `getApplicationInfoAsUser(package, flags, user)` on this Context's cached
    /// ApplicationPackageManager. The caller reads UID and nullable volume UUID from the same
    /// ApplicationInfo returned by that one query; None is NameNotFound, not an empty record.
    pub fn application_info_as_user(&self, package: &str, flags: i64, user_id: i32)
        -> binder::Result<Option<(i32, Option<String>)>> {
        self.fields.client.application_info(package, flags, user_id)
            .map(|info| info.map(|info| (info.uid, info.volumeUuid)))
    }
    /// NMS fixNotification and GameManager's single getApplicationInfoAsUser query. Keep the whole current
    /// Framework ApplicationInfo projection, including its nullable fields, so its callers
    /// observe one PackageManager lookup with the requested flags and user. None is the
    /// original checked NameNotFound branch; a Binder failure is not converted to absence.
    pub fn full_application_info_as_user(&self, package: &str, flags: i64, user_id: i32)
        -> binder::Result<Option<NativeApplicationInfo>> {
        self.fields.client.application_info(package, flags, user_id)
            .map_err(|status| if native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status })
    }

    /// getApplicationInfo on this manager's real Context user, with the original checked
    /// NameNotFound constructor after the one shared ApplicationInfo cache lookup.
    pub fn application_info_classified(&self, package: &str, flags: i64)
        -> Result<NativeApplicationInfo, native_handler_runtime::CallbackFailure> {
        self.full_application_info_as_user(package, flags, self.context.user_id() as i32)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(|| super::context_failure::package_name_not_found(package))
    }
    /// Original checked getApplicationInfoAsUser branch, after that manager's
    /// actual flag/user query and RemoteException-only rethrow.
    pub fn application_info_as_user_classified(&self, package: &str, flags: i64, user_id: i32)
        -> Result<NativeApplicationInfo, native_handler_runtime::CallbackFailure> {
        self.full_application_info_as_user(package, flags, user_id)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(|| super::context_failure::package_name_not_found(package))
    }
    /// Original ApplicationPackageManager.currentToCanonicalPackageNames.
    /// Null receiver-info recovery uses this wrapper, not a local name table.
    pub fn current_to_canonical_package_names(&self, names: &[String])
        -> Result<Vec<String>, native_handler_runtime::CallbackFailure> {
        self.fields.client.canonical_package_names(names)
            .map_err(|status| if native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status }).map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    pub fn application_enabled_setting(&self, package: &str)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        self.fields.client.application_enabled_setting(package, self.context.user_id() as i32)
            .map_err(|status| if native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status }).map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    pub fn set_application_enabled_setting(&self, package: &str, state: i32, flags: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.fields.client.set_application_enabled_setting(package, state, flags,
            self.context.user_id() as i32, Some(&self.context.package_name()))
            .map_err(|status| if native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status }).map_err(native_binder_failure_sdk::status_to_callback_failure)
    }

    /// PreferencesHelper's `getApplicationInfoAsUser(pkg, 0, user).targetSdkVersion` while
    /// restoring and registering the original default notification channel.  Flags zero pass
    /// through ApplicationPackageManager.updateFlagsForApplication unchanged; absence is the
    /// checked NameNotFound branch, not a fabricated SDK/version default.
    pub fn application_target_sdk_as_user(&self, package: &str, user_id: i32)
        -> binder::Result<Option<i32>> {
        self.fields.client.application_info(package, 0, user_id)
            .map(|info| info.map(|info| info.targetSdkVersion))
            .map_err(|status| if native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status })
    }
    /// Original ApplicationPackageManager lookup used by CacheQuotaStrategy immediately before
    /// its fixed service resolve. Null stays null; this does not cache or invent a package.
    pub fn services_system_shared_library_package_name(&self) -> binder::Result<Option<String>> {
        self.fields.client.services_system_shared_library_package_name()
    }
    /// Fixed CacheQuotaService action/package, GET_SERVICES|GET_META_DATA, and first resolver
    /// result through the same Context-cached PackageManager and current Context user.
    pub fn resolve_cache_quota_service(&self, package: &str)
        -> binder::Result<Option<crate::native_intent::ComponentName>> {
        self.fields.client.resolve_cache_quota_service(package, self.context.user_id() as i32)
    }
    pub fn set_component_enabled_setting(&self, package: &str, class: &str,
        new_state: i32, flags: i32) -> binder::Result<()> {
        self.fields.client.set_component_enabled_setting(package, class, new_state, flags,
            self.context.user_id() as i32)
    }
    pub fn statsd_uid_map_packages(
        &self,
        user_ids: &[i32],
    ) -> binder::Result<Vec<crate::native_package_client::StatsdPackageInfo>> {
        self.fields.client.statsd_uid_map_packages(user_ids)
    }

    pub fn statsd_package_info(
        &self,
        package_name: &str,
        uid: i32,
    ) -> binder::Result<Option<crate::native_package_client::StatsdPackageInfo>> {
        self.fields.client.statsd_package_info(package_name, uid)
    }

    /// Uses this Context's user, independently of the user passed to bindServiceAsUser.
    pub fn service_application_identity(&self, package: &[u16])
        -> binder::Result<Option<(i32, i32)>> {
        self.fields.client.system_service_application_info(package, self.context.user_id() as i32)
            .map(|info| info.map(|info| (info.uid, info.targetSdkVersion)))
    }
    /// Original Context's PackageManager for system ManagedServices candidates.
    pub fn system_service_components(&self, action: &str, package: Option<&[u16]>, user: i32)
        -> binder::Result<Vec<crate::native_package_client::ServiceComponent>> {
        self.fields.client.system_service_components(action, package, user)
    }
    /// ManagedServices' explicit extraFlags query on this same PackageManager instance.
    /// In particular a locked user must not suppress explicitly requested unaware services.
    pub fn system_service_components_with_extra_flags(&self, action: &str,
        package: Option<&[u16]>, user: i32, extra_flags: i32)
        -> binder::Result<Vec<crate::native_package_client::ServiceComponent>> {
        self.fields.client.system_service_components_with_extra_flags(
            action, package, user, extra_flags).map_err(|error| {
                if native_binder_death::is_remote_aidl_exception_status(&error) {
                    native_binder_death::remote_exception::rethrow_from_system_server(error)
                } else { error }
            })
    }
    /// ExplicitHealthCheckServiceImpl's flags=0 action query on the APP's same cached manager.
    pub fn network_stack_services(&self)
        -> binder::Result<Vec<crate::native_package_client::NetworkStackServiceCandidate>> {
        self.fields.client.network_stack_services(self.context.user_id() as i32)
    }
    /// AppOpsPolicy's fixed system-user resolveServiceAsUser through this Context's retained
    /// ApplicationPackageManager Binder, not a Package snapshot borrowed by the consumer.
    pub fn resolve_appops_activity_recognizer_service(&self, package: &str)
        -> binder::Result<Option<crate::native_package_client::AppOpsActivityRecognizerService>> {
        self.fields.client.resolve_appops_activity_recognizer_service(package)
    }
    /// ApplicationPackageManager's per-instance successful-name cache. Do not hold its
    /// Native field lock over Binder: the original unsynchronized method permits races.
    pub fn permission_controller_package_name(&self) -> binder::Result<String> {
        if let Some(name) = lock_unpoisoned(&self.fields.permissions_controller_package_name).clone() {
            return Ok(name);
        }
        let name = self.fields.client.permission_controller_package_name()?;
        *lock_unpoisoned(&self.fields.permissions_controller_package_name) = Some(name.clone());
        Ok(name)
    }
    /// ApplicationPackageManager.getPackageUidAsUser(package, 0, user); only NameNotFound is None.
    pub fn package_uid_for_user(&self, package: Option<&str>, user: i32) -> binder::Result<Option<i32>> {
        self.fields.client.package_uid_for_user(package, user)
    }
    /// Original flags-zero getPackageUid on this Context's user. Only the
    /// producer's NameNotFound absence is caught by AppSearch PackageUtil.
    pub fn appsearch_package_uid(&self, package: &str) -> Result<Option<i32>, CallbackFailure> {
        self.fields.client.package_uid_for_user(Some(package), self.context.user_id() as i32)
            .map_err(|error| {
                let error = if native_binder_death::is_remote_aidl_exception_status(&error) {
                    native_binder_death::remote_exception::rethrow_from_system_server(error)
                } else { error };
                native_binder_failure_sdk::status_to_callback_failure(error)
            })
    }
    /// Original isInstantApp(String), with no new package-state snapshot/cache.
    pub fn is_instant_app(&self, package: &str) -> Result<bool, CallbackFailure> {
        self.fields.client.is_instant_package(package, self.context.user_id() as i32)
            .map_err(|error| {
                let error = if native_binder_death::is_remote_aidl_exception_status(&error) {
                    native_binder_death::remote_exception::rethrow_from_system_server(error)
                } else { error };
                native_binder_failure_sdk::status_to_callback_failure(error)
            })
    }
    /// Uncached original getter; unlike PermissionController this stores no name field.
    pub fn sdk_sandbox_package_name(&self) -> binder::Result<Option<String>> {
        self.fields.client.sdk_sandbox_package_name()
    }
    /// Uncached original policy Provider lookup with the explicit target user.
    pub fn default_permission_provider_package(&self, authority: &str, user_id: i32)
        -> binder::Result<Option<String>> {
        self.fields.client.default_permission_provider_package(authority, user_id)
    }

    /// Original policy Activity query, preserving the returned component and nullable result.
    pub fn default_permission_activity_component(&self, action: &str, categories: &[String],
        data_uri: Option<&str>, mime_type: Option<&str>, package_name: Option<&str>, user_id: i32)
        -> binder::Result<Option<String>> {
        self.fields.client.default_permission_activity_component(action, categories, data_uri, mime_type,
            package_name, user_id)
    }

    /// Internal DefaultPermissionGrantPolicy input, not the general APP service-query surface.
    pub fn default_permission_service_packages(&self, action: &str, default_category: bool,
        user_id: i32) -> binder::Result<Vec<String>> {
        self.fields.client.default_permission_service_packages(action, default_category, user_id)
    }

    pub fn has_system_feature(&self, name: Option<&str>, version: i32) -> binder::Result<bool> {
        self.fields.client.has_system_feature(name, version)
    }

    pub fn default_permission_package(&self, name: &str)
        -> binder::Result<Option<crate::native_package_client::DefaultPermissionPackage>> {
        self.fields.client.default_permission_package(name)
    }

    pub fn default_permission_packages(&self)
        -> binder::Result<Vec<crate::native_package_client::DefaultPermissionPackage>> {
        self.fields.client.default_permission_packages()
    }

    /// ApplicationPackageManager.checkPermission uses the shared PermissionManager cache
    /// and this Context's user, not the PackageClient's bound Binder or a raw owner read.
    pub fn check_permission(&self, permission: Option<&str>, package: Option<&str>)
        -> binder::Result<i32>
    {
        crate::native_permission_framework_client::check_package_name_permission(
            permission, package, self.context.user_id as i32)
    }

    /// Original getPermissionGroupInfo flags=0 path through this Context's PermissionManager.
    pub fn permission_group(&self, name: &str)
        -> binder::Result<Option<crate::native_permission_framework_client::NativePermissionGroup>> {
        self.context.permission_manager()?.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("PermissionManager is null")))?
            .permission_group(name)
    }
    /// GET_PERMISSIONS through the original shared PackageInfo cache and Context user.
    pub fn declared_permissions(&self, package: &str)
        -> binder::Result<Option<crate::native_package_client::PackageDeclaredPermissions>> {
        self.fields.client.get_declared_permissions(package, self.context.user_id as i32)
    }
}

// registerContextAwareService resolves the Binder before invoking its producer. Its original
// CachedServiceFetcher catches only ServiceNotFoundException, retaining the logging failure.
fn context_aware_service_binder(name: &str)
    -> Result<Option<binder::SpIBinder>, native_handler_runtime::CallbackFailure> {
    match native_framework_service_manager::get_service_or_throw(name) {
        Ok(service) => Ok(Some(service)),
        Err(native_framework_service_manager::GetServiceError::Lookup(error)) => {
            Err(native_handler_runtime::CallbackFailure::new(error))
        }
        Err(native_framework_service_manager::GetServiceError::NotFound(exception)) => {
            on_service_not_found(exception)?;
            Ok(None)
        }
    }
}

// Original SystemServiceRegistry.onServiceNotFound, shared by the existing constructor
// catches. The high-UID branch is Log.w(message), not the Throwable overload.
fn on_service_not_found(exception:
    native_framework_service_manager::ServiceNotFoundException)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    let message = exception.message().to_owned();
    extern "C" { fn getuid() -> u32; }
    if unsafe { getuid() } < 10_000 {
        unsafe { crate::native_log_wtf::wtf_exception(crate::native_log_output::MAIN,
            "SystemServiceRegistry", &message, exception.into_cause()) }
            .map_err(native_handler_runtime::CallbackFailure::new)?;
    } else {
        crate::native_log_output::warning_record(crate::native_log_output::MAIN,
            "SystemServiceRegistry", &message);
    }
    Ok(())
}

pub(super) fn netd_service()
    -> Result<Option<binder::SpIBinder>, native_handler_runtime::CallbackFailure> {
    crate::native_system_service_registry_static_client::netd(|| context_aware_service_binder("netd"))
}

fn missing(name: &str) {
    extern "C" { fn getuid() -> u32; }
    let message = format!("No service published for: {name}");
    // Log.wtf/Log.w use MAIN, and the test is raw process UID, not caller UID or appId.
    if unsafe { getuid() } < 10_000 {
        crate::native_log_wtf::wtf(crate::native_log_wtf::MAIN, "SystemServiceRegistry", &message,
            Some(&std::backtrace::Backtrace::force_capture().to_string()));
    } else {
        crate::native_log_output::warning(crate::native_log_output::MAIN, "SystemServiceRegistry", &message);
    }
}

fn service_manager_failure(error: native_binder_death::BinderFailure) -> binder::Status {
    binder::Status::from_ndk_fields(
        error.exception_code,
        error.transaction_error,
        error.service_specific_error,
        Some(&error.message),
        None,
    )
}

impl ContextServiceCache {
    pub(super) fn release_account_listener_graph(&self) {
        let manager = lock_unpoisoned(&self.state).account.value.clone();
        if let Some(manager) = manager { manager.release_inward_listener_graph(); }
    }
    pub(super) fn virtual_device(&self, context: &NativeApplicationContext)
        -> Result<Option<Arc<crate::native_virtual_device_manager_client::VirtualDeviceManager>>,
            native_handler_runtime::CallbackFailure> {
        self.fetch_with_publication(|state| &mut state.virtual_device, || {
            // Original Registry875 asks this same Context's PackageManager before
            // any ServiceManager lookup. A false feature result is a successful null
            // constructor (READY), not a guessed missing-service result (NOT_FOUND).
            let package = self.package(context)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if !package.has_system_feature(Some("android.software.companion_device_setup"), 0)
                .map_err(native_binder_failure_sdk::status_to_callback_failure)? {
                return Ok(Construction { value: None, state: READY });
            }
            let Some(service) = context_aware_service_binder("virtualdevice")? else {
                // Only the real ServiceNotFoundException was caught and logged. A
                // lookup, logging or PM failure propagates through the finally gate.
                return Ok(Construction { value: None, state: NOT_FOUND });
            };
            Ok(Construction { value: Some(Arc::new(
                crate::native_virtual_device_manager_client::VirtualDeviceManager::from_nullable(
                    Some(service)))), state: READY })
        })
    }

    /// Original TextServicesManager CachedServiceFetcher. createInstance evaluates Context
    /// user then the same display IMM before the constructor's getServiceOrThrow.
    pub(super) fn text_services(&self, context: &NativeApplicationContext)
        -> Result<Option<Arc<crate::native_text_services_manager::TextServicesManager>>,
            native_handler_runtime::CallbackFailure> {
        self.fetch_with_publication(|state| &mut state.text_services, || {
            let user = context.user_id as i32;
            let imm = context.input_method_manager()?;
            match crate::native_text_services_manager::TextServicesManager::new(user, imm) {
                Ok(manager) => Ok(Construction { value: Some(manager), state: READY }),
                Err(native_framework_service_manager::GetServiceError::NotFound(error)) => {
                    on_service_not_found(error)?;
                    Ok(Construction { value: None, state: NOT_FOUND })
                }
                Err(native_framework_service_manager::GetServiceError::Lookup(error)) => {
                    Err(native_handler_runtime::CallbackFailure::new(error))
                }
            }
        })
    }

    /// Original CachedServiceFetcher, not a second Context/Inflater cache. The caller passes
    /// its actual outer Context facet; constructor assertion still executes outside cache lock.
    pub(super) unsafe fn layout_inflater(&self, outer: impl FnOnce()
        -> Result<Arc<dyn crate::native_view::ViewContext>, native_handler_runtime::CallbackFailure>)
        -> Result<Arc<crate::native_layout_inflater::LayoutInflater>, native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.layout_inflater, ||
            crate::native_layout_inflater::LayoutInflater::new(outer()?).map(Some))
            .map(|value| value.expect("PhoneLayoutInflater constructor has no null success"))
    }

    /// Original WindowManagerImpl(ctx), not getWindowContextToken or a WMS service lookup.
    pub(super) fn window_manager(&self, context: &Arc<dyn crate::native_window_manager_impl::WindowManagerContext>)
        -> Arc<crate::native_window_manager_impl::WindowManagerImpl> {
        self.fetch_with_error(|state| &mut state.window_manager, ||
            Ok::<_, std::convert::Infallible>(Some(crate::native_window_manager_impl::WindowManagerImpl::new(
                context, None))))
            .expect("WindowManagerImpl constructor has no error branch")
            .expect("WindowManagerImpl constructor has no null success")
    }

    pub(super) fn text_classification(&self, context: &NativeApplicationContext)
        -> Option<NativeContextTextClassificationManager> {
        self.fetch(|state| &mut state.text_classification, || {
            Ok::<_, binder::Status>(Some(Arc::new(TextClassificationFields {
                _default_session_factory: (),
                lock: parking_lot::ReentrantMutex::new(()),
                settings: Mutex::new(None),
            })))
        }).expect("TextClassificationManager constructor has no failure branch")
            .map(|fields| NativeContextTextClassificationManager {
                _context: context.clone(), _fields: fields,
            })
    }
    pub(super) fn autofill(&self, context: &NativeApplicationContext)
        -> Result<Option<Arc<crate::native_autofill_manager::AutofillManager>>, native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.autofill, || {
            let service = native_framework_service_manager::get_service_original("autofill")?;
            let clients = std::sync::Arc::downgrade(&context.autofill_client);
            let options = std::sync::Arc::downgrade(&context.options);
            crate::native_autofill_manager::AutofillManager::new(service,
                || Ok(context.autofill_options()),
                || Ok(Some(context.package_name().to_utf16_vec())),
                move || {
                    let slot = clients.upgrade().ok_or_else(|| CallbackFailure::new(
                        std::io::Error::new(std::io::ErrorKind::Other, "AutofillManager original Context client field retired")))?;
                    let client = lock_unpoisoned(&slot).clone();
                    Ok(client)
                },
                move || {
                    let slot = options.upgrade().ok_or_else(|| CallbackFailure::new(
                        std::io::Error::new(std::io::ErrorKind::Other, "AutofillManager original Context options field retired")))?;
                    let options = lock_unpoisoned(&slot).autofill.clone();
                    Ok(options)
                }).map(Some)
        })
    }
    pub(super) fn content_capture(&self, context: &NativeApplicationContext)
        -> Result<Option<native_application_abi::Reference>, CallbackFailure> {
        self.fetch_with_error(|state| &mut state.content_capture, || {
            // SystemServiceRegistry.java1188: evaluate the SAME mOuterContext's
            // live options only when the original cached fetcher constructs.
            let outer = lock_unpoisoned(&context.outer_context).clone();
            let activity = match &outer {
                Some(OuterContext::Activity(activity)) => Some(activity.upgrade().ok_or_else(||
                    super::context_failure::boundary("released ContentCapture outer Activity"))?),
                _ => None,
            };
            let options = match (&activity, &outer) {
                (Some(activity), _) => activity.content_capture_options()?,
                (_, Some(OuterContext::Application(application))) =>
                    application.actual_application()?.content_capture_options()?,
                _ => context.content_capture_options(),
            };
            let Some(options) = options else { return Ok(None); };
            if !options.lite && !options.is_package_whitelisted() {
                // Activity's final getContentCaptureClient returns this SAME
                // Activity. Its component read is after the null-list test.
                let activity = activity.as_ref().ok_or_else(|| super::context_failure::boundary(
                    "non-Activity ContentCaptureClient null/logging path is not paired"))?;
                let component = activity.content_capture_component()?;
                if !options.is_component_whitelisted(&component) { return Ok(None); }
            }
            // This optional service deliberately uses getService, not
            // getServiceOrThrow. Null is legal even for allowlisted options.
            match native_framework_service_manager::get_service_original("content_capture")? {
                None => Ok(None),
                Some(_) => Err(super::context_failure::boundary(
                    "non-null ContentCaptureManager constructor/session owner is not paired")),
            }
        }).map(|value| value.map(native_application_abi::SharedReference::into_reference))
    }
    pub(super) fn dropbox(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextDropBoxManager>, native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.dropbox, || {
            // SystemServiceRegistry's CachedServiceFetcher gets this exact binder before
            // constructing the manager. Only ServiceNotFoundException is caught/logged;
            // lookup and local-interface construction failures still escape.
            let service = match native_framework_service_manager::get_service_or_throw(
                "dropbox") {
                Ok(service) => service,
                Err(native_framework_service_manager::GetServiceError::Lookup(error)) => {
                    return Err(native_handler_runtime::CallbackFailure::new(error));
                }
                Err(native_framework_service_manager::GetServiceError::NotFound(exception)) => {
                    let message = exception.message().to_owned();
                    extern "C" { fn getuid() -> u32; }
                    if unsafe { getuid() } < 10_000 {
                        unsafe { crate::native_log_wtf::wtf_exception(crate::native_log_output::MAIN,
                            "SystemServiceRegistry", &message, exception.into_cause()) }
                            .map_err(native_handler_runtime::CallbackFailure::new)?;
                    } else {
                        crate::native_log_output::warning_record(crate::native_log_output::MAIN,
                            "SystemServiceRegistry", &message);
                    }
                    return Ok(None);
                }
            };
            let client = crate::native_dropbox_manager_client::DropBoxManager::from_binder(service)
                .map_err(native_handler_runtime::CallbackFailure::new)?;
            Ok(Some(Arc::new(client)))
        }).map(|client| client.map(|client| NativeContextDropBoxManager {
            context: context.clone(), client,
        }))
    }

    pub(super) fn wifi(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextWifiManager>, native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.wifi, || {
            // registerContextAwareService obtains the Binder before calling the Wifi factory.
            let Some(service) = context_aware_service_binder("wifi")? else { return Ok(None); };
            let package = context.package_manager()
                .map_err(native_handler_runtime::CallbackFailure::new)?
                .ok_or_else(|| native_handler_runtime::CallbackFailure::new(
                    binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                        Some("Context.getPackageManager() returned null"))))?;
            if !package.has_system_feature(Some("android.hardware.wifi"), 0)
                .map_err(native_handler_runtime::CallbackFailure::new)? {
                return Ok(None);
            }
            native_wifi_manager::WifiManager::new(
                context.manager_outer_context(), service, || {
                    // The owner first evaluates getInstanceLooper(), then enters its ctor.
                    context.application_target_sdk().map_err(|error|
                        native_handler_runtime::CallbackFailure::new(
                            std::io::Error::new(std::io::ErrorKind::Other, error)))
                }).map(Some)
        }).map(|client| client.map(|client| NativeContextWifiManager {
            _context: context.clone(), client,
        }))
    }

    pub(super) fn ui_mode(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextUiModeManager>, native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.ui_mode, || {
            match crate::native_ui_mode_manager_interface::NativeUiModeManager::new() {
                Ok(manager) => Ok(Some(Arc::new(manager))),
                Err(crate::native_ui_mode_manager_interface::UiModeManagerError::Lookup(
                    native_framework_service_manager::GetServiceError::NotFound(exception))) => {
                    let message = exception.message().to_owned();
                    extern "C" { fn getuid() -> u32; }
                    if unsafe { getuid() } < 10_000 {
                        unsafe { crate::native_log_wtf::wtf_exception(crate::native_log_output::MAIN,
                            "SystemServiceRegistry", &message, exception.into_cause()) }
                            .map_err(native_handler_runtime::CallbackFailure::new)?;
                    } else {
                        crate::native_log_output::warning_record(crate::native_log_output::MAIN,
                            "SystemServiceRegistry", &message);
                    }
                    Ok(None)
                }
                Err(error) => Err(native_handler_runtime::CallbackFailure::new(error)),
            }
        }).map(|manager| manager.map(|client| NativeContextUiModeManager {
            _context: context.clone(), client,
        }))
    }

    pub(super) fn dns_resolver(&self, context: &NativeApplicationContext)
        -> Result<Option<DnsResolverServiceManager>, native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.dns_resolver, || {
            module_factories::create(native_dns_resolver_service_manager_client::DNS_RESOLVER_SERVICE,
                context, std::ptr::null()).map(|reference|
                    reference.as_ref().map(DnsResolverServiceManager::from_reference))
        })
    }

    pub(super) fn system_config(&self)
        -> Result<SystemConfigManager, native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.system_config, ||
            SystemConfigManager::new().map(Some))
            .map(|manager| manager.expect("SystemConfigManager constructor is non-null"))
    }

    pub(super) fn pac_proxy(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextPacProxyManager>, native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.pac_proxy, || {
            let Some(service) = context_aware_service_binder("pac_proxy")? else { return Ok(None); };
            Ok(Some(native_pac_proxy_manager_client::PacProxyManager::new(
                native_pac_proxy_manager_client::ConstructorContext {
                    context: context.manager_outer_reference(),
                }, service)))
        }).map(|client| client.map(|client| NativeContextPacProxyManager {
            _context: context.clone(), client,
        }))
    }

    pub(super) fn network_stats(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextNetworkStatsManager>,
            native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.network_stats, || {
            module_factories::create("netstats", context, std::ptr::null()).map(|reference|
                reference.as_ref().map(native_network_stats_manager_client::NetworkStatsManager::from_reference))
        }).map(|client| client.map(|client| NativeContextNetworkStatsManager {
            _context: context.clone(), client,
        }))
    }

    pub(super) fn tethering(&self, context: &NativeApplicationContext)
        -> Result<NativeContextTetheringManager, native_handler_runtime::CallbackFailure> {
        let client = self.fetch_with_error(|state| &mut state.tethering, || {
            let manager = native_tethering_manager::TetheringManager::new(
                context.manager_outer_reference(),
                NativeApplicationContext::manager_outer_op_package_name)?;
            Ok(Some(native_tethering_manager_client::TetheringManager::from_reference(
                &manager.to_reference())))
        })?.expect("TetheringManager constructor never returns null");
        Ok(NativeContextTetheringManager { _context: context.clone(), client })
    }

    pub(super) fn device_idle(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextDeviceIdleManager>, native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.device_idle, || {
            let Some(service) = context_aware_service_binder("deviceidle")? else {
                return Ok(None);
            };
            Ok(Some(DeviceIdleManager::new(
                context.manager_outer_context(), service)))
        }).map(|client| client.map(|client| NativeContextDeviceIdleManager {
            _context: context.clone(), client,
        }))
    }

    pub(super) fn power_exemption(&self, context: &NativeApplicationContext)
        -> Result<NativeContextPowerExemptionManager, native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.power_exemption, || {
            // Original constructor: Context first, then this Context's DeviceIdleManager.
            let outer = context.manager_outer_context();
            let manager = self.device_idle(context)?.ok_or_else(||
                native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                        Some("DeviceIdleManager is null"))))?;
            let service = manager.client.service();
            Ok(Some(PowerExemptionManager::new(
                outer, service)))
        }).map(|client| NativeContextPowerExemptionManager {
            _context: context.clone(),
            client: client.expect("PowerExemptionManager constructor is non-null"),
        })
    }

    pub(super) fn power_whitelist(&self, context: &NativeApplicationContext)
        -> Result<NativeContextPowerWhitelistManager, native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.power_whitelist, || {
            let outer = context.manager_outer_context();
            let manager = self.device_idle(context)?.ok_or_else(||
                native_binder_death::failure::status_to_callback_failure(
                    binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                        Some("DeviceIdleManager is null"))))?;
            let service = manager.client.service();
            // This second lookup is later than getService and selects the same cached PEM.
            // Its constructor repeats the DeviceIdleManager lookup, not a direct service fetch.
            let exemption = self.power_exemption(context)?;
            Ok(Some(PowerWhitelistManager::new(
                outer, service, exemption.client)))
        }).map(|client| NativeContextPowerWhitelistManager {
            _context: context.clone(),
            _client: client.expect("PowerWhitelistManager constructor is non-null"),
        })
    }

    pub(super) fn carrier_config(&self, context: &NativeApplicationContext)
        -> Result<NativeContextCarrierConfigManager, native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.carrier_config, || {
            // TelephonyFrameworkInitializer's context-only producer: no Binder lookup.
            Ok(Some(CarrierConfigManager::new(
                context.manager_outer_context())))
        }).map(|client| NativeContextCarrierConfigManager {
            _context: context.clone(),
            _client: client.expect("CarrierConfigManager constructor is non-null"),
        })
    }

    pub(super) fn network_policy(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextNetworkPolicyManager>,
            native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.network_policy, || {
            let Some(service) = context_aware_service_binder("netpolicy")? else {
                return Ok(None);
            };
            Ok(Some(native_network_policy_manager_client::NetworkPolicyManager::new(
                native_network_policy_manager_client::ConstructorContext {
                    context: context.manager_outer_reference(),
                }, service)))
        }).map(|client| client.map(|client| NativeContextNetworkPolicyManager {
            _context: context.clone(), client,
        }))
    }

    pub(super) fn connectivity(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextConnectivityManager>, native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.connectivity, || {
            // registerContextAwareService uses getServiceOrThrow before invoking the
            // producer. Preserve the shared lookup's actual error, and catch only absence.
            unsafe extern "C" fn application_context(data: *const std::ffi::c_void)
                -> native_connectivity_manager_client::ConnectivityContextOps {
                let context = &*data.cast::<NativeApplicationContext>();
                // Constructor calls getApplicationContext only when its shared sInstance is
                // null. System/early-app null uses the exact supplied Context reference.
                match context.application_context() {
                    Some(application) => native_connectivity_manager_client::ConnectivityContextOps {
                        context: application.native_reference(),
                        op_package_name: application_op_package_name,
                        attribution_tag: application_attribution_tag,
                    },
                    None => outer_context(context),
                }
            }
            unsafe extern "C" fn application_op_package_name(data: *const std::ffi::c_void,
                output: *mut std::ffi::c_void, receive: native_application_abi::ErrorReceiver)
                -> *mut std::ffi::c_void {
                let application = super::context_application::ApplicationContext::from_pointer(
                    crate::native_activity_thread_package_manager::application_source_owner_handle(data))
                    .expect("retained Application Context");
                match application.op_package_name() {
                    Ok(package) => { receive(output, package.as_ptr(), package.len()); std::ptr::null_mut() }
                    Err(status) => native_binder_death::failure::status_to_callback_failure(status)
                        .into_owned_handle(),
                }
            }
            unsafe extern "C" fn application_attribution_tag(data: *const std::ffi::c_void,
                output: *mut std::ffi::c_void, receive: native_application_abi::NullableStringReceiver) {
                let application = super::context_application::ApplicationContext::from_pointer(
                    crate::native_activity_thread_package_manager::application_source_owner_handle(data))
                    .expect("retained Application Context");
                // Application's inherited ContextWrapper getter delegates to its actual base;
                // retain that view until its synchronous owner operation has returned.
                let view = application.context_view();
                (view.attribution_tag)(view.object.as_ptr(), output, receive);
            }
            fn outer_context(context: &NativeApplicationContext)
                -> native_connectivity_manager_client::ConnectivityContextOps {
                native_connectivity_manager_client::ConnectivityContextOps {
                    context: context.manager_outer_reference(),
                    op_package_name: NativeApplicationContext::manager_outer_op_package_name,
                    attribution_tag: NativeApplicationContext::manager_outer_attribution_tag,
                }
            }
            let constructor = native_connectivity_manager_client::ConstructorContext {
                context: outer_context(context),
                application_context_source: context.native_reference(), application_context,
            };
            module_factories::create("connectivity", context, &constructor).map(|reference|
                reference.as_ref().map(native_connectivity_manager_client::ConnectivityManager::from_reference))
        }).map(|client| client.map(|client| NativeContextConnectivityManager {
            _context: context.clone(), client,
        }))
    }

    fn audio_object(&self, context: &NativeApplicationContext) -> Arc<NativeContextAudioManager> {
        self.fetch(|state| &mut state.audio, || {
            // ContextImpl.getDeviceId reads the still-default field on every currently admitted
            // SystemServer Context; the non-default VDM/display constructor remains gated.
            let original_context_device_id = AUDIO_CONTEXT_DEVICE_ID_DEFAULT;
            let application = context.application_context();
            Ok(Some(Arc::new(NativeContextAudioManager {
                application,
                _original_context_device_id: original_context_device_id,
                client: Arc::new(crate::native_audio_manager_client::AudioManager::new()),
            })))
        })
            .expect("AudioManager constructor has no failure boundary")
            .expect("AudioManager constructor returns a nonnull instance")
    }
    pub(super) fn audio_for_view(&self, context: &NativeApplicationContext)
        -> Arc<dyn crate::native_audio_manager_client::AudioManagerForView> {
        self.audio_object(context)
    }
    pub(super) fn audio(&self, context: &NativeApplicationContext) -> NativeContextAudioManager {
        self.audio_object(context).as_ref().clone()
    }
    pub(super) fn audio_sdk_reference(&self, context: &NativeApplicationContext)
        -> crate::native_audio_manager_client::AudioManagerReference {
        self.audio_object(context).sdk_reference()
    }

    pub(super) fn keyguard(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextKeyguardManager>, native_keyguard_manager_client::Error> {
        let manager = self.fetch_with_error(|state| &mut state.keyguard, || {
            match native_keyguard_manager_client::KeyguardManager::new(&context.manager_outer_reference()) {
                Ok(manager) => Ok(Some(manager)),
                Err(native_keyguard_manager_client::Error::Missing(name)) => { missing(name); Ok(None) }
                Err(error) => Err(error),
            }
        })?;
        Ok(manager.map(|manager| NativeContextKeyguardManager { _context: context.clone(), _manager: manager }))
    }
    pub(super) fn launcher_apps(&self, context: &NativeApplicationContext)
        -> binder::Result<NativeContextLauncherApps> {
        let fields = self.fetch(|state| &mut state.launcher_apps, || {
            use native_launcher_apps_aidl::aidl::com::android::server::pm::nativelauncherapps::
                INativeLauncherApps::INativeLauncherApps;
            // Constructor delegation obtains nullable mService before Context's PM and UM.
            // No ServiceManager.getServiceOrThrow, death rebinding or lazy lookup is added.
            let service = native_framework_service_manager::get_service("launcherapps")
                .map_err(service_manager_failure)?;
            let service = service.map(|service| service.into_interface::<dyn INativeLauncherApps>()).transpose()?;
            let callbacks = launcher_apps::LauncherCallbacks::new();
            let package_manager = context.package_manager()?;
            let user_manager = context.user_manager()?;
            let client = service.map(|service| native_launcher_apps_client::NativeLauncherAppsClient::new(
                service, context.package_name()));
            Ok(Some(Arc::new(LauncherAppsFields { callbacks, _client: client,
                installer_delegates: crate::native_package_installer_client::session_callback_delegate::SessionDelegates::new(),
                _package_manager: package_manager.map(|manager| manager.fields),
                _user_manager: user_manager.map(|manager| manager.fields) })))
        })?.expect("LauncherApps constructor is nonnull");
        Ok(NativeContextLauncherApps { _context: context.clone(), _fields: fields })
    }
    pub(super) fn lights(&self) -> binder::Result<Option<crate::native_lights_manager_client::SystemLightsManager>> {
        self.fetch(|state| &mut state.lights, || {
            let Some(service) = native_framework_service_manager::get_service("lights")
                .map_err(service_manager_failure)? else { missing("lights"); return Ok(None); };
            crate::native_lights_manager_client::SystemLightsManager::new(&service).map(Some)
        })
    }
    // The Sensor owner supplies its original constructor, avoiding a Context <-> Sensor
    // module cycle. This is the one original SENSOR_SERVICE fetcher, not a second registry.
    pub(super) fn sensor(&self, create: impl FnOnce()
        -> binder::Result<crate::native_sensor_manager_reference::SensorManagerReference>)
        -> binder::Result<crate::native_sensor_manager_reference::SensorManagerReference> {
        self.fetch(|state| &mut state.sensor, || create().map(Some))
            .map(|value| value.expect("SystemSensorManager constructor is non-null"))
    }
    pub(super) fn sensor_classified(&self,create:impl FnOnce()
        ->Result<crate::native_sensor_manager_reference::SensorManagerReference,CallbackFailure>)
        ->Result<crate::native_sensor_manager_reference::SensorManagerReference,CallbackFailure>{
        self.fetch_with_error(|state|&mut state.sensor,||create().map(Some))
            .map(|value|value.expect("SystemSensorManager constructor is non-null"))
    }
    pub(super) fn sensor_privacy(&self, context: &NativeApplicationContext)
        -> Result<crate::native_sensor_privacy_manager_client::SensorPrivacyManager,
            crate::native_sensor_privacy_manager_client::Error> {
        self.fetch_with_error(|state| &mut state.sensor_privacy, || {
            crate::native_sensor_privacy_manager_client::SensorPrivacyManager::get_instance(
                &context.shared_native_reference()).map(Some)
        }).map(|value| value.expect("SensorPrivacyManager.getInstance is non-null"))
    }
    pub(super) fn input(&self, context: &NativeApplicationContext)
        -> Result<NativeContextInputManager, crate::native_input_manager_global_client::Error> {
        let fields = self.fetch_with_error(|state| &mut state.input, || {
            let global = crate::native_input_manager_global_client::InputManagerGlobal::get_instance()?
                .ok_or(crate::native_input_manager_global_client::Error::NullGlobal)?;
            Ok(Some(Arc::new(InputManagerFields { global,
                stylus_pointer_icon_enabled: Mutex::new(None) })))
        })?.expect("InputManager constructor requires a nonnull Global");
        Ok(NativeContextInputManager { _outer_context: unsafe {
            native_application_abi::SharedReference::from_owned(context.manager_outer_reference())
        },
            context: context.clone(), fields })
    }
    pub(super) fn activity(&self, context: &NativeApplicationContext)
        -> binder::Result<NativeContextActivityManager> {
        let manager = self.fetch(|state| &mut state.activity,
            || Ok(Some(crate::native_activity_manager_framework_client::ActivityManager::new(
                &context.manager_outer_reference()))))?
            .expect("ActivityManager constructor is non-null");
        Ok(NativeContextActivityManager { _context: context.clone(), _manager: manager })
    }
    pub(super) fn slice(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextSliceManager>, native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.slice, || {
            // SSR evaluates getOuterContext and ActivityThread.getHandler before entering
            // SliceManager. The manager does not retain or dispatch to that Handler.
            // The same ManagerOuterContext owns Arc data behind its synchronized slots.
            let outer = unsafe { native_application_abi::SharedReference::from_owned(
                context.manager_outer_reference()) };
            let _handler = context.main_thread_handler()
                .map_err(native_binder_death::failure::status_to_callback_failure)?;
            crate::native_slice_manager::SliceManager::new(outer, || context_aware_service_binder("slice"))
                .map(|manager| manager.map(Arc::new))
        }).map(|manager| manager.map(|manager| NativeContextSliceManager {
            _context: context.clone(), _manager: manager,
        }))
    }
    pub(super) fn search(&self, context: &NativeApplicationContext)
        -> Result<Option<crate::native_search_manager::ManagerLease>, CallbackFailure> {
        let manager = self.fetch_with_error(|state| &mut state.search, || {
            // Original CachedServiceFetcher passes the same outer Context and
            // ActivityThread main Handler before SearchManager's service lookup.
            let outer = context.manager_outer_reference();
            let handler = context.main_thread_handler()
                .map_err(native_binder_death::failure::status_to_callback_failure)?;
            let Some(service) = context_aware_service_binder("search")? else { return Ok(None); };
            crate::native_search_manager::SearchManager::new(outer, handler, service)
                .map(|manager| Some(Arc::new(manager)))
        })?;
        manager.map(|manager| Ok(crate::native_search_manager::ManagerLease {
            manager, context: context.outer_context_reference()?,
        })).transpose()
    }
    pub(super) fn device_state(&self) -> Result<NativeContextDeviceStateManager, native_handler_runtime::CallbackFailure> {
        let global = self.fetch_with_error(|state| &mut state.device_state, || {
            crate::native_device_state_framework::DeviceStateManagerGlobal::get_instance()?
                .map(Some).ok_or_else(||
                    native_throwable_sdk::illegal_state_message(Some(
                        &"Failed to get instance of global device state manager.".to_utf16_vec())))
        })?.expect("DeviceStateManager constructor rejects a null Global");
        Ok(NativeContextDeviceStateManager { global })
    }
    pub(super) fn activity_task(&self) -> binder::Result<NativeContextActivityTaskManager> {
        self.fetch(|state| &mut state.activity_task, || Ok(Some(NativeContextActivityTaskManager { _private: () })))
            .map(|value| value.expect("ActivityTaskManager.getInstance is non-null"))
    }
    pub(super) fn dynamic_system(&self)
        -> Result<Option<Arc<crate::native_dynamic_system_client::DynamicSystemManager>>, crate::native_dynamic_system_client::Error> {
        self.fetch_with_error(|state| &mut state.dynamic_system, || {
            let Some(service) = native_framework_service_manager::get_service("dynamic_system")? else {
                missing("dynamic_system");
                return Ok(None);
            };
            Ok(Some(Arc::new(crate::native_dynamic_system_client::DynamicSystemManager::new(service))))
        })
    }
    pub(super) fn vibrator_manager(&self, context: &NativeApplicationContext)
        -> crate::native_vibrator_client::Result<NativeContextVibratorManager> {
        let fields = self.fetch_with_error(|state| &mut state.vibrator_manager, || {
            crate::native_vibrator_client::SystemVibratorManager::new(context.op_package_name()?).map(Some)
        })?.expect("SystemVibratorManager has no null-constructor result");
        Ok(NativeContextVibratorManager { _context: context.clone(), fields })
    }
    pub(super) fn vibrator(&self, context: &NativeApplicationContext)
        -> crate::native_vibrator_client::Result<NativeContextVibrator> {
        let fields = self.fetch_with_error(|state| &mut state.vibrator, || {
            // Original Vibrator superclass reads these before SystemVibrator obtains its
            // nested manager from this SAME Context. fetch releases its gate across calls.
            let package = context.op_package_name()?;
            let resources = context.context_resources()?;
            let manager = self.vibrator_manager(context)?;
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(Some(
                crate::native_vibrator_client::SystemVibrator::new(package, resources, manager.fields)))
        })?.expect("SystemVibrator has no null-constructor result");
        Ok(NativeContextVibrator { _context: context.clone(), _fields: fields })
    }
    pub(super) fn storage(&self, context: &NativeApplicationContext,
        main_executor: native_handler_runtime::HandlerExecutor)
        -> Result<Option<NativeContextStorageManager>, String> {
        // Original constructor: Context/resolver/Looper, getServiceOrThrow(mount), then this
        // same Context's AppOpsManager. Keep the original fetcher gate and instance sharing.
        self.fetch_with_error(|state| &mut state.storage, || {
            let resolver = context.content_resolver()
                .map_err(|error| format!("StorageManager ContentResolver: {error}"))?;
            let Some(mount) = native_framework_service_manager::get_service("mount")
                .map_err(|error| format!("StorageManager getServiceOrThrow: {error:?}"))? else {
                missing("mount");
                return Ok(None);
            };
            let manager = crate::native_storage_listener_client::NativeStorageManagerListenerClient::new(mount, main_executor)?;
            let appops = self.appops(context).map_err(|error| format!("StorageManager AppOps: {error:?}"))?;
            Ok(Some(Arc::new(StorageFields { storage: std::mem::ManuallyDrop::new(StorageFieldsData {
                manager, resolver, threshold_settings: Mutex::new(None), _appops: appops,
            }), })))
        }).map(|fields| fields.map(|fields| NativeContextStorageManager {
            _context: context.clone(), fields,
        }))
    }
    pub(super) fn storage_stats(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextStorageStatsManager>, String> {
        self.fetch_with_error(|state| &mut state.storage_stats, || {
            let found = crate::native_storage_stats_client::StorageStatsManager::find()?;
            if found.is_none() { missing("storagestats"); }
            Ok(found)
        }).map(|client| client.map(|client| NativeContextStorageStatsManager {
            _context: context.clone(), _client: client,
        }))
    }
    pub(super) fn media_communication(&self, context: &NativeApplicationContext)
        -> Result<Arc<MediaCommunicationManager>, CallbackFailure> {
        self.fetch_with_error(|state| &mut state.media_communication, || {
            // API34 satisfies the original SdkLevel S guard. This ctor performs NO service lookup.
            Ok::<_, CallbackFailure>(Some(MediaCommunicationManager::new(
                context.manager_outer_reference())))
        })?.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(super) fn media_session(&self, context: &NativeApplicationContext)
        -> Result<NativeContextMediaSessionManager, CallbackFailure> {
        let fields = self.fetch_with_error(|state| &mut state.media_session, || {
            crate::native_media_session_manager::MediaSessionManager::new(context.manager_outer_reference(),
                || native_framework_service_manager::get_service("media_session").map_err(|error|
                    native_binder_death::failure::status_to_callback_failure(service_manager_failure(error))),
                || self.media_communication(context)).map(Some)
        })?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(NativeContextMediaSessionManager { _context: context.clone(), _fields: fields })
    }
    pub(super) fn app_widget(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<NativeContextAppWidgetManager>> {
        self.fetch(|state| &mut state.app_widget, || {
            // The original fetcher uses getService, not getServiceOrThrow: null is returned
            // without ServiceNotFound logging, and the cache retries on a later request.
            native_framework_service_manager::get_service("appwidget")
                .map_err(service_manager_failure)
                .and_then(|service| service.map(|service| {
                    let inward = unsafe { super::ManagerContext::from_reference(&context.manager_outer_reference()) }
                        .map_err(native_binder_death::failure::callback_failure_to_status)?;
                    let service = crate::native_appwidget_manager_client::binder::from_binder(service)
                        .map_err(native_binder_death::failure::callback_failure_to_status)?;
                    crate::native_appwidget_manager_client::AppWidgetManager::new(Arc::new(inward), Some(service))
                        .map_err(native_binder_death::failure::callback_failure_to_status)
                }).transpose())
        }).map(|client| client.map(|client| NativeContextAppWidgetManager {
            _context: context.clone(), _client: client,
        }))
    }
    pub(super) fn app_search(&self, context: &NativeApplicationContext)
        -> Result<Option<crate::native_app_search_manager::AppSearchManager>, CallbackFailure> {
        self.fetch_with_error(|state| &mut state.app_search, || {
            module_factories::create_app_search(context)
        }).map(|manager| manager.map(|manager| manager.with_context_root(context)))
    }
    pub(super) fn battery(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<NativeContextBatteryManager>> {
        self.fetch(|state| &mut state.battery, || {
            // SystemServiceRegistry resolves IBatteryStats first. A ServiceNotFoundException
            // from this lookup prevents the second lookup and yields cached NOT_FOUND/null.
            let Some(stats) = native_framework_service_manager::get_service("batterystats")
                .map_err(service_manager_failure)? else {
                missing("batterystats");
                return Ok(None);
            };
            let Some(properties) = native_framework_service_manager::get_service("batteryproperties")
                .map_err(service_manager_failure)? else {
                missing("batteryproperties");
                return Ok(None);
            };
            Ok(Some(crate::native_battery_manager_client::BatteryManager::new(stats, properties)))
        }).map(|client| client.map(|client| NativeContextBatteryManager {
            _context: context.clone(), _client: client,
        }))
    }
    pub(super) fn permission_enforcer(&self, context: &NativeApplicationContext)
        -> binder::Result<NativeContextPermissionEnforcer> {
        let fields = self.fetch(|state| &mut state.permission_enforcer,
            || Ok(Some(Arc::new(PermissionEnforcerFields))))?
            .expect("PermissionEnforcer constructor has no missing-service branch");
        Ok(NativeContextPermissionEnforcer { _fields: fields, context: context.clone() })
    }
    pub(super) fn account(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<NativeContextAccountManager>> {
        self.fetch(|state| &mut state.account, || {
            let Some(service) = context_aware_service_binder("account")
                .map_err(native_binder_death::failure::callback_failure_to_status)? else {
                return Ok(None);
            };
            let service = binder::FromIBinder::try_from(service).map_err(binder::Status::from)?;
            let source = context.manager_outer_reference();
            let fields = unsafe { super::ManagerContext::from_reference(&source) }
                .map_err(native_binder_death::failure::callback_failure_to_status)?;
            // AccountManager(Context,service) creates a distinct synchronous Handler
            // on this Context's actual main Looper; it does not reuse ActivityThread.mH.
            let handler = context.main_thread_handler()?.create_handler(false, false);
            let manager = Arc::new(crate::native_account_client::AccountManager::new(service,
                Arc::new(fields), handler));
            let registrar = context.receiver_registrar()
                .map_err(native_binder_death::failure::callback_failure_to_status)?;
            manager.set_accounts_changed_receiver(registrar.accounts_changed_receiver(Arc::downgrade(&manager)));
            // Also covers partial add prefixes before a LoadedApk registration,
            // and this same LoadedApk's derived Context/cache instances.
            context.account_manager_created(&manager);
            Ok(Some(manager))
        }).map(|client| client.map(|client| NativeContextAccountManager { context: context.clone(), client }))
    }
    pub(super) fn job_scheduler(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextJobScheduler>, native_handler_runtime::CallbackFailure> {
        self.fetch_with_error(|state| &mut state.job_scheduler, || {
            // JobSchedulerFrameworkInitializer.registerContextAwareService uses this exact
            // CachedServiceFetcher/getServiceOrThrow sequence. A missing service is caught;
            // other lookup and Log.wtf failures retain their actual producer error.
            let service = match native_framework_service_manager::get_service_or_throw(
                "jobscheduler") {
                Ok(service) => service,
                Err(native_framework_service_manager::GetServiceError::Lookup(error)) => {
                    return Err(native_handler_runtime::CallbackFailure::new(error));
                }
                Err(native_framework_service_manager::GetServiceError::NotFound(exception)) => {
                    let message = exception.message().to_owned();
                    extern "C" { fn getuid() -> u32; }
                    if unsafe { getuid() } < 10_000 {
                        unsafe { crate::native_log_wtf::wtf_exception(crate::native_log_output::MAIN,
                            "SystemServiceRegistry", &message, exception.into_cause()) }
                            .map_err(native_handler_runtime::CallbackFailure::new)?;
                    } else {
                        crate::native_log_output::warning_record(crate::native_log_output::MAIN,
                            "SystemServiceRegistry", &message);
                    }
                    return Ok(None);
                }
            };
            Ok(Some(crate::native_job_scheduler_client::JobScheduler::from_binder(service)))
        }).map(|client| client.map(|client| NativeContextJobScheduler {
            _context: context.clone(), client,
        }))
    }
    pub(super) fn subscription(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<native_application_abi::Reference>> {
        unsafe extern "C" fn retain(data: *const std::ffi::c_void) {
            Arc::increment_strong_count(data.cast::<SubscriptionFields>());
        }
        unsafe extern "C" fn release(data: *const std::ffi::c_void) {
            drop(Arc::from_raw(data.cast::<SubscriptionFields>()));
        }
        self.subscription_fields(context).map(|fields| fields.map(|fields| unsafe { native_application_abi::Reference::from_raw_parts(
            Arc::into_raw(fields).cast(), retain, release,
        ) }))
    }

    fn subscription_fields(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<Arc<SubscriptionFields>>> {
        self.fetch(|state| &mut state.subscription, || Ok(Some(Arc::new(SubscriptionFields {
            _context: Arc::downgrade(&context.services),
        }))))
    }
    pub(super) fn subscription_manager(&self, context: &NativeApplicationContext)
        -> binder::Result<NativeContextSubscriptionManager> {
        let fields = self.subscription_fields(context)?
            .expect("SubscriptionManager constructor has no missing-service branch");
        Ok(NativeContextSubscriptionManager { _context: context.clone(), _fields: fields })
    }

    pub(super) fn telecom(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<NativeContextTelecomManager>> {
        self.fetch(|state| &mut state.telecom, || {
            // Original CachedServiceFetcher constructs even if the telecom Binder has not
            // been published. The constructor does not call getService or link to death.
            let application = context.application_context();
            let application_reference = application.as_ref().map(|value| unsafe {
                native_application_abi::SharedReference::from_owned(value.native_reference())
            });
            let outer = unsafe {
                native_application_abi::SharedReference::from_owned(context.manager_outer_reference())
            };
            let manager = crate::native_telecom_manager_client::TelecomManager::new(
                outer, application_reference, || {
                    let application = application.as_ref()
                        .expect("attribution comparison only for a non-null Application");
                    context.attribution_tag()
                        == context_attribution_tag(&application.context_view()).as_deref()
                });
            let application = if manager.uses_application_context() { application } else { None };
            Ok(Some(Arc::new(TelecomFields { manager: Arc::new(manager), application })))
        }).map(|fields| fields.map(|fields| NativeContextTelecomManager {
            _fallback_context: fields.application.is_none().then(|| context.clone()),
            _application_context: fields.application,
            _manager: fields.manager.clone(),
        }))
    }

    pub(super) fn telephony(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<NativeContextTelephonyManager>> {
        self.fetch(|state| &mut state.telephony, || {
            // merge(Application, caller): an attributed Application gets a new original
            // Context, not the caller's service cache or a tag-only view of the Application.
            let application = context.application_context();
            let selected_context = match application {
                None => TelephonyContext::Caller,
                Some(application) => {
                    let base = application.context_view();
                    if context.attribution_tag() == context_attribution_tag(&base).as_deref() {
                        TelephonyContext::Application(application)
                    } else {
                        TelephonyContext::Attributed(Arc::new(attributed_context(&base,
                            context.attribution_tag())?))
                    }
                }
            };
            // Existing ContextParams have empty renounced permissions and no next source;
            // no nonempty or chained input is accepted and silently discarded by this path.
            let selected = selected_context.view(context);
            let attribution_tag = context_attribution_tag(&selected);
            unsafe extern "C" fn receive(output: *mut std::ffi::c_void, value: native_application_abi::Reference) {
                *output.cast::<Option<native_application_abi::Reference>>() = Some(value);
            }
            let mut subscription = None;
            let mut error = String::new();
            let code = unsafe { (selected.subscription_manager)(selected.object.as_ptr(),
                (&mut subscription as *mut Option<native_application_abi::Reference>).cast(), receive,
                (&mut error as *mut String).cast(), receive_text) };
            if code != 0 { return Err(binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE, Some(&error))); }
            let subscription = subscription.map(|owner| unsafe {
                native_application_abi::SharedReference::from_owned(owner)
            });
            Ok(Some(Arc::new(TelephonyFields { selected_context, attribution_tag, _subscription: subscription,
                _sub_id: i32::MAX, registry: Mutex::new(None) })))
        }).map(|fields| fields.map(|fields| NativeContextTelephonyManager { context: context.clone(), fields }))
    }

    pub(super) fn telephony_registry_manager(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<native_application_abi::Reference>> {
        unsafe extern "C" fn retain(pointer: *const std::ffi::c_void) {
            Arc::increment_strong_count(pointer.cast::<TelephonyRegistryFields>());
        }
        unsafe extern "C" fn release(pointer: *const std::ffi::c_void) {
            Arc::decrement_strong_count(pointer.cast::<TelephonyRegistryFields>());
        }
        self.telephony_registry_fields(context).map(|fields| fields.map(|fields| unsafe { native_application_abi::Reference::from_raw_parts(
            Arc::into_raw(fields).cast(), retain, release,
        ) }))
    }

    fn telephony_registry_fields(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<Arc<TelephonyRegistryFields>>> {
        self.fetch(|state| &mut state.telephony_registry, || {
            // Original instance-map field initializer precedes the sRegistry constructor lookup.
            let subscriptions = crate::native_telephony_registry_manager::SubscriptionRegistrations::new();
            crate::native_telephony_registry_manager::initialize()?;
            Ok(Some(Arc::new(TelephonyRegistryFields {
                _context: Arc::downgrade(&context.services), subscriptions,
            })))
        })
    }

    pub(super) fn alarm(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<NativeContextAlarmManager>> {
        self.fetch(|state| &mut state.alarm, || {
            let service = native_framework_service_manager::get_service("alarm")
                .map_err(service_manager_failure)?;
            let Some(service) = service else { missing("alarm"); return Ok(None); };
            let package_name = context.package_name();
            let target_sdk = context.application_target_sdk().map_err(|error|
                binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                    Some(&error)))?;
            // AlarmManager constructs new Handler(ctx.getMainLooper()), not ActivityThread.H.
            let main_thread_handler = context.main_thread_handler()?.create_handler(false, false);
            let client = crate::native_alarm_manager_client::AlarmManager::new(
                service, package_name, target_sdk, main_thread_handler);
            Ok(Some(AlarmFields { client }))
        }).map(|fields| fields.map(|fields| NativeContextAlarmManager {
            _context: context.clone(), client: fields.client,
        }))
    }

    pub(super) fn location(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextLocationManager>, CallbackFailure> {
        self.fetch_with_error(|state| &mut state.location, || {
            // Original SSR createService: getServiceOrThrow before LocationManager's
            // non-null Context/service constructor. A missing Binder is not a dummy manager.
            context_aware_service_binder("location").map(|service| service.map(|service|
                Arc::new(LocationManagerFields { _service: service })))
        }).map(|fields| fields.map(|fields| NativeContextLocationManager {
            _fields: fields, _context: context.clone(),
        }))
    }

    pub(super) fn display(&self, context: &NativeApplicationContext)
        -> Result<NativeContextDisplayManager, crate::native_display_manager_client::CreationError> {
        let client = self.fetch_with_error(|state| &mut state.display, ||
            crate::native_display_manager_client::DisplayManager::new().map(Some))?
            .expect("DisplayManager constructor returns an object even with null Global");
        Ok(NativeContextDisplayManager { context: context.clone(), client })
    }

    pub(super) fn power(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<NativeContextPowerManager>> {
        self.power_client(|| context.main_thread_handler()).map(|client|
            client.map(|client| NativeContextPowerManager { _context: context.clone(), client }))
    }

    // SAME original power slot/fetcher for an outward Context or its manager-held fields.
    // The delayed main-Handler getter still runs only at the original constructor point.
    pub(super) fn power_client(&self,
        main_handler: impl FnOnce() -> binder::Result<native_handler_runtime::Handler>)
        -> binder::Result<Option<crate::native_power_manager_client::PowerManager>> {
        self.fetch(|state| &mut state.power, || {
            match crate::native_power_manager_client::PowerManager::find(main_handler).map_err(|error| match error {
                crate::native_power_manager_client::PowerManagerFindError::ServiceManager(error) => {
                    service_manager_failure(error)
                }
                crate::native_power_manager_client::PowerManagerFindError::Bridge(status) => {
                    binder::Status::from(status)
                }
                crate::native_power_manager_client::PowerManagerFindError::Context(error) => error,
            })? {
                crate::native_power_manager_client::PowerManagerLookup::Found(client) => Ok(Some(client)),
                crate::native_power_manager_client::PowerManagerLookup::Missing(service) => {
                    missing(service);
                    Ok(None)
                }
            }
        })
    }

    pub(super) fn stats(&self, context: &NativeApplicationContext)
        -> binder::Result<NativeContextStatsManager> {
        let client = self.fetch(|state| &mut state.stats,
            || Ok(Some(crate::native_stats_manager::StatsManager::new())))?
            .expect("StatsManager constructor does not return null");
        Ok(NativeContextStatsManager { _context: context.clone(), client })
    }
    pub(super) fn device_policy(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<NativeContextDevicePolicyManager>> {
        let fields = self.fetch(|state| &mut state.device_policy, || {
            // The original CachedServiceFetcher calls getServiceOrThrow and catches only
            // ServiceNotFoundException, including its original Throwable when logging.
            let Some(service) = context_aware_service_binder("device_policy")
                .map_err(native_binder_death::failure::callback_failure_to_status)? else {
                return Ok(None);
            };
            let service: binder::Strong<dyn INativeDevicePolicy> =
                binder::FromIBinder::try_from(service).map_err(binder::Status::from)?;
            Ok(Some(Arc::new(DevicePolicyFields {
                keyguard_features_cache: super::device_policy_cache_config::child(
                    "getKeyguardDisabledFeatures"),
                resources: DevicePolicyResourceFields {
                    _context: Arc::downgrade(&context.services), _service: service.clone(),
                }, service,
            })))
        })?;
        Ok(fields.map(|fields| NativeContextDevicePolicyManager {
            _context: context.clone(), fields,
        }))
    }
    pub(super) fn managed_subscriptions_policy(&self, context: &NativeApplicationContext)
        -> binder::Result<i32> {
        self.device_policy(context)?.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER,
            Some("Context DevicePolicyManager is null")))?.managed_subscriptions_policy()
    }
    pub(super) fn user(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<NativeContextUserManager>> {
        self.user_fields(|| context.application_context(), context.user_id())
            .map(|fields| fields.map(|fields| NativeContextUserManager {
                _fallback_context: fields.application_context.is_none()
                    .then(|| UserManagerContextRetention::Context(context.clone())), fields,
            }))
    }

    pub(super) fn user_from_manager(&self, context: &super::ManagerContext,
        application: impl FnOnce() -> Option<ApplicationContext>, user_id: u32)
        -> binder::Result<Option<NativeContextUserManager>> {
        self.user_fields(application, user_id)
            .map(|fields| fields.map(|fields| NativeContextUserManager {
                _fallback_context: fields.application_context.is_none()
                    .then(|| UserManagerContextRetention::Manager(context.clone())), fields,
            }))
    }

    fn user_fields(&self, application: impl FnOnce() -> Option<ApplicationContext>, user_id: u32)
        -> binder::Result<Option<Arc<UserFields>>> {
        self.fetch(|state| &mut state.user, || {
            let Some(service) = native_framework_service_manager::get_service("user")
                .map_err(service_manager_failure)? else {
                missing("user");
                return Ok(None);
            };
            let service = binder::FromIBinder::try_from(service).map_err(binder::Status::from)?;
            Ok(Some(Arc::new(UserFields { service, application_context: application(),
                user_id, profile_type_of_process_user: Mutex::new(None),
                profile_type_cache: property_cache::PropertyInvalidatedCache::new(
                    "cache_key.static_user_props", "cache_key.static_user_props", 32)
                    .expect("UserManager constant property name"),
                unlocked_cache:
                    property_cache::PropertyInvalidatedCache::new(
                        "cache_key.is_user_unlocked", "cache_key.is_user_unlocked", 32)
                        .expect("UserManager constant property name"),
                unlocking_or_unlocked_cache:
                    property_cache::PropertyInvalidatedCache::new(
                        "cache_key.is_user_unlocked", "cache_key.is_user_unlocked", 32)
                        .expect("UserManager constant property name"),
                user_properties_cache:
                    property_cache::PropertyInvalidatedCache::new(
                        "cache_key.user_properties", "cache_key.user_properties", 16)
                        .expect("UserManager constant property name") })))
        })
    }
    pub(super) fn check_interact_across_profiles_preflight(&self,
        context: &NativeApplicationContext, uid: i32, package: Option<&str>) -> binder::Result<i32> {
        self.check_permission_preflight(context, "android.permission.INTERACT_ACROSS_PROFILES", uid, package)
    }
    fn checker_fields(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<Arc<CheckerFields>>> {
        self.fetch(|state| &mut state.checker, || {
            // Original required checker lookup precedes this Context's PM construction.
            let Some(client) = PermissionCheckerClient::find()? else {
                missing(crate::native_permission_framework_client::PERMISSION_CHECKER_SERVICE);
                return Ok(None);
            };
            let package = self.package(context)?.map(|manager| manager.fields);
            Ok(Some(Arc::new(CheckerFields { client, _package_manager: package })))
        })
    }
    pub(super) fn permission_checker_manager(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<PermissionCheckerClient>> {
        self.checker_fields(context).map(|fields| fields.map(|fields| fields.client.clone()))
    }
    pub(super) fn check_permission_preflight(&self,
        context: &NativeApplicationContext, permission: &str, uid: i32,
        package: Option<&str>) -> binder::Result<i32> {
        self.check_permission_for_delivery(context, permission, uid, package, None, false)
    }
    pub(super) fn check_permission_for_data_delivery(&self,
        context: &NativeApplicationContext, permission: &str, uid: i32,
        package: Option<&str>, message: Option<&str>) -> binder::Result<i32> {
        self.check_permission_for_delivery(context, permission, uid, package, message, true)
    }
    fn check_permission_for_delivery(&self,
        context: &NativeApplicationContext, permission: &str, uid: i32,
        package: Option<&str>, message: Option<&str>, delivery: bool) -> binder::Result<i32> {
        // PermissionChecker constructs AttributionSource before getSystemService. PID supplied
        // to the Java overload is deliberately ignored; this constructor uses PID_UNKNOWN.
        let source = crate::native_attribution_source_client::StateObject::from_wire(
            crate::native_attribution_source_client::from_uid(uid, package.map(str::to_owned), None));
        let fields = self.checker_fields(context)?.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("PermissionCheckerManager is null")))?;
        // The original manager is constructed even when its subsequent no-op fast path applies.
        if permission_to_op_code(Some(permission))? == -1 {
            return context.check_permission(Some(permission), source.pid, source.uid)
                .map(|result| if result == 0 { 0 } else { 2 });
        }
        fields.client.service().check_permission(permission,
            &source, message, delivery, false, false, -1)
    }

    // Same original PermissionCheckerManager cache and constructor. This non-op
    // data-source fast path checks the first downstream caller, not Context's UID.
    pub(super) fn provider_type_permission(&self, context: &NativeApplicationContext,
        pid: i32, uid: i32) -> binder::Result<i32> {
        const PERMISSION: &str = "android.permission.GET_ANY_PROVIDER_TYPE";
        let _fields = self.checker_fields(context)?.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("PermissionCheckerManager is null")))?;
        if permission_to_op_code(Some(PERMISSION))? != -1 {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some("ContentProvider GET_ANY_PROVIDER_TYPE op-backed path is not paired")));
        }
        context.check_permission(Some(PERMISSION), pid, uid)
            .map(|result| if result == 0 { 0 } else { 2 })
    }

    pub(super) fn role(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<NativeContextRoleManager>> {
        self.fetch(|state| &mut state.role, || {
            let client = crate::native_role_client::NativeRoleClient::find(crate::native_role_client::RoleClientContext {
                current_user_id: context.user_id as i32,
            })?;
            if client.is_none() { missing(crate::native_role_client::ROLE_SERVICE); }
            Ok(client)
        }).map(|client| client.map(|client| NativeContextRoleManager { _context: context.clone(), client }))
    }

    pub(super) fn accessibility(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<native_accessibility_manager_client::AccessibilityManager>> {
        // SystemServiceRegistry's CachedServiceFetcher retains getInstance's process singleton.
        self.fetch(|state| &mut state.accessibility,
            || native_accessibility_manager_client::AccessibilityManager::get_instance(context).map(Some))
    }

    pub(super) fn notification(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<NativeContextNotificationManager>> {
        self.fetch(|state| &mut state.notification, || {
            // ContextImpl and default Application ContextWrapper both return this LoadedApk's
            // ApplicationInfo. Capture the actual outer identity before wrapping it.
            let outer = context.manager_outer_reference();
            let sdk = context.application_target_sdk().map_err(|error|
                binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(&error)))?;
            let theme = native_system_resources_client::select_system_theme(0, sdk,
                super::resource_ids::THEME_DIALOG, super::resource_ids::THEME_HOLO_DIALOG,
                super::resource_ids::THEME_DEVICEDEFAULT_DIALOG,
                super::resource_ids::THEME_DEVICEDEFAULT_LIGHT_DIALOG);
            let themed = crate::native_context_theme_wrapper_client::ContextThemeWrapper::new(outer, theme);
            // mMainThread.getHandler() is a pure getter; the original constructor never reads
            // or stores that argument. No new Handler identity or thread is needed here.
            Ok(Some(crate::native_notification_manager_client::NotificationManager::new(&themed)))
        }).map(|client| client.map(|client| NativeContextNotificationManager {
            _context: context.clone(), _client: client,
        }))
    }

    pub(super) fn biometric(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<NativeContextBiometricManager>> {
        self.fetch(|state| &mut state.biometric, || {
            let Some(service) = native_framework_service_manager::get_service("auth")
                .map_err(service_manager_failure)? else {
                missing("auth");
                return Ok(None);
            };
            Ok(Some(BiometricManager::new(
                context.manager_outer_context(), Some(service))))
        }).map(|client| client.map(|client| NativeContextBiometricManager {
            _context: context.clone(), _client: client,
        }))
    }

    pub(super) fn appops(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextAppOpsManager>, NativeAppOpsConstructionError> {
        self.fetch_with_error(|state| &mut state.appops, || {
            let Some(service) = native_framework_service_manager::get_service("appops")
                .map_err(service_manager_failure)? else {
                missing("appops");
                return Ok(None);
            };
            Ok(Some(native_appops_framework_client::AppOpsManager::new(
                &context.manager_outer_reference(), &service, appops_compat_change_enabled, || {
                    // Original asInterface/field assignment precedes PM evaluation outside try.
                    // userdebug/user must neither check READ_DEVICE_CONFIG nor add a listener.
                    let package = self.package(context)?;
                    let build_type = rustutils::system_properties::read("ro.build.type")
                        .map_err(|_| NativeAppOpsConstructionError::Pending("Build.TYPE property read failed"))?;
                    if build_type.as_deref() == Some("eng") && package.is_some() {
                        return Err(NativeAppOpsConstructionError::Pending(
                            "eng AppOpsManager privacy DeviceConfig listener constructor"));
                    }
                    Ok::<(), NativeAppOpsConstructionError>(())
                })?))
        }).map(|client| client.map(|client| NativeContextAppOpsManager {
            _context: context.clone(), client,
        }))
    }

    pub(super) fn fingerprint(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextFingerprintManager>, NativeBiometricConstructionError> {
        self.fetch_with_error(|state| &mut state.fingerprint, || {
            let sdk = context.application_target_sdk().map_err(|error|
                binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(&error)))?;
            let service = native_framework_service_manager::get_service("fingerprint")
                .map_err(service_manager_failure)?;
            if sdk >= 26 && service.is_none() {
                missing("fingerprint");
                return Ok(None);
            }
            let service = service.map(crate::native_biometric_interfaces::fingerprint_service::from_binder)
                .transpose()?;
            // Issued/decoded by the same ContextImpl owner. The temporary Reference is
            // adopted by its retained field view, then released once; no blind ABI cast.
            let reference = context.manager_outer_reference();
            let fields = unsafe { super::ManagerContext::from_reference(&reference) }?;
            Ok(Some(crate::native_fingerprint_manager::FingerprintManager::new(Arc::new(fields), service)?))
        }).map(|client| client.map(|client| NativeContextFingerprintManager {
            _context: context.clone(), client,
        }))
    }

    pub(super) fn face(&self, context: &NativeApplicationContext)
        -> Result<Option<NativeContextFaceManager>, NativeBiometricConstructionError> {
        self.fetch_with_error(|state| &mut state.face, || {
            let sdk = context.application_target_sdk().map_err(|error|
                binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE, Some(&error)))?;
            let service = native_framework_service_manager::get_service("face")
                .map_err(service_manager_failure)?;
            if sdk >= 26 && service.is_none() {
                missing("face");
                return Ok(None);
            }
            Err(NativeBiometricConstructionError::Pending(
                "FaceManager constructor: Handler/permission/authenticators callback"))
        })
    }

    pub(super) fn shortcut(&self)
        -> binder::Result<Option<Arc<native_shortcut_client::NativeShortcutClient>>> {
        self.fetch(|state| &mut state.shortcut, || {
            let service = native_framework_service_manager::get_service("shortcut")
                .map_err(service_manager_failure)?;
            let service = service.map(|service| binder::FromIBinder::try_from(service)
                .map_err(binder::Status::from)).transpose()?;
            // CachedServiceFetcher always constructs ShortcutManager, even with null mService.
            Ok(Some(Arc::new(native_shortcut_client::NativeShortcutClient::from_nullable(service))))
        })
    }

    // Generic error transport preserves Pending without relabeling it as an Android exception.
    // The original gate, lock, finally publication, wakeups and null retry rules are unchanged.
    fn fetch<T: Clone>(&self, select: fn(&mut State) -> &mut Slot<T>,
        create: impl FnOnce() -> binder::Result<Option<T>>) -> binder::Result<Option<T>> {
        self.fetch_with_error(select, create)
    }
    fn fetch_with_error<T: Clone, E>(&self, select: fn(&mut State) -> &mut Slot<T>,
        create: impl FnOnce() -> Result<Option<T>, E>) -> Result<Option<T>, E> {
        self.fetch_with_publication(select, || create().map(|value| Construction {
            state: if value.is_some() { READY } else { NOT_FOUND }, value,
        }))
    }

    fn fetch_with_publication<T: Clone, E>(&self, select: fn(&mut State) -> &mut Slot<T>,
        create: impl FnOnce() -> Result<Construction<T>, E>) -> Result<Option<T>, E> {
        loop {
            let mut state = lock_unpoisoned(&self.state);
            let slot = select(&mut state);
            if let Some(value) = &slot.value { return Ok(Some(value.clone())); }
            if slot.state == READY || slot.state == NOT_FOUND { slot.state = UNINITIALIZED; }
            if slot.state == UNINITIALIZED {
                slot.state = INITIALIZING;
                drop(state);
                let mut publication = Publication { cache: self, select, done: false };
                // Construction may recursively fetch another slot, or perform Binder/WTF calls.
                // None here is a constructor's ServiceNotFound outcome. All other errors leave
                // NOT_FOUND in the gate but propagate to this caller, after notifying waiters.
                let result = create();
                let mut state = lock_unpoisoned(&self.state);
                let slot = select(&mut state);
                slot.value = result.as_ref().ok().and_then(|constructed| constructed.value.clone());
                slot.state = result.as_ref().map_or(NOT_FOUND, |constructed| constructed.state);
                self.changed.notify_all();
                publication.done = true;
                return result.map(|constructed| constructed.value);
            }
            while select(&mut state).state < READY {
                state = self.changed.wait(state).unwrap_or_else(|error| error.into_inner());
            }
        }
    }

    pub(super) fn legacy(&self) -> binder::Result<Option<Arc<LegacyPermissionManagerClient>>> {
        self.fetch(|state| &mut state.legacy, || {
            let result = LegacyPermissionManagerClient::find()?;
            if result.is_none() { missing(crate::native_permission_framework_client::LEGACY_PERMISSION_SERVICE); }
            Ok(result.map(Arc::new))
        })
    }

    pub(super) fn permission(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<NativeContextPermissionManager>> {
        self.fetch(|state| &mut state.permission, || {
            // PermissionManager(Context): AppGlobals PM, required permissionmgr, then the
            // same Context's LegacyPermissionManager. Do not reorder or demand a non-null PM.
            let package = NativePackageClient::connect()?;
            let Some(client) = PermissionManagerClient::find()? else {
                missing(crate::native_permission_framework_client::PERMISSION_MANAGER_SERVICE);
                return Ok(None);
            };
            let legacy = self.legacy()?;
            Ok(Some(Arc::new(PermissionFields { client, split_permissions: Mutex::new(None),
                _package_manager: package, _legacy: legacy })))
        }).map(|fields| fields.map(|fields| NativeContextPermissionManager {
            _context: context.clone(), fields,
        }))
    }

    pub(super) fn package(&self, context: &NativeApplicationContext)
        -> binder::Result<Option<NativeContextPackageManager>> {
        if let Some(fields) = lock_unpoisoned(&self.package).clone() {
            return Ok(Some(NativeContextPackageManager { context: context.clone(), fields }));
        }
        let Some(client) = NativePackageClient::connect()? else { return Ok(None); };
        let fields = Arc::new(PackageFields {
            client, permissions_controller_package_name: Mutex::new(None),
            cached_safe_mode:std::sync::atomic::AtomicI32::new(-1),
            user_manager: Mutex::new(None),
            installer: Mutex::new(None),
            user_unlocked: AtomicBool::new(false),
        });
        *lock_unpoisoned(&self.package) = Some(fields.clone());
        Ok(Some(NativeContextPackageManager { context: context.clone(), fields }))
    }
}


#[path="system_service_registry_graphics_stats.rs"] mod graphics_stats;
