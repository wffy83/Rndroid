// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Native `LoadedApk`/non-UI `ContextImpl` application-data projection.

// Internal Framework surface retains ActivityThread's documentation policy on extraction.
#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_graphics_drawable::DrawableInstanceHandle;
#[cfg(not(native_framework_libcore))]
use native_drawable_factory_client::DrawableInstanceHandle;
#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::native_package_manager_reference;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::sync::atomic::{AtomicI32, Ordering as AtomicOrdering};

// Context.sLastAutofillId is one process-class field, independent from each
// Activity's AutofillClientController.mLastAutofillId. No SDK facade owns it.
static LAST_CONTEXT_AUTOFILL_ID: AtomicI32 = AtomicI32::new(-1);

fn next_context_autofill_id() -> i32 {
    let mut value = LAST_CONTEXT_AUTOFILL_ID.load(AtomicOrdering::Relaxed);
    if value == i32::MAX / 2 - 1 { value = -1; }
    value = value.wrapping_add(1);
    LAST_CONTEXT_AUTOFILL_ID.store(value, AtomicOrdering::Relaxed);
    value
}
use native_application_abi::Reference;
use native_framework_resources::{PackageResourcesAssetFacts, ResourceAssets};
use crate::native_configuration::Configuration;
pub use native_shared_preferences_client::{NativeSharedPreferences, MODE_PRIVATE};
pub use crate::native_strictmode_vm_abi::StrictModeVmOperations;
/// ContextImpl's transient themed TypedArray view on the shared Resources owner.
pub type ContextTypedArray = native_system_resources_client::ThemedTypedArray;
/// Same Framework manager produced by this Context's original virtual-device service cache.
pub type NativeContextVirtualDeviceManager = crate::native_virtual_device_manager_client::VirtualDeviceManager;

mod resource_ids { include!(concat!(env!("OUT_DIR"), "/context_resource_ids.rs")); }

#[path = "system_service_registry.rs"]
mod system_service_registry;
mod device_policy_cache_config;
mod service_context;
mod context_service_bindings;
mod context_receivers;
pub mod context_broadcasts;
pub use context_receivers::{LoadedApkReceiverDispatcher, ReceiverIdentity};
pub use context_broadcasts::ContextReceiverRegistrar;
pub use context_service_bindings::{LoadedApkServiceDispatcher, NativeServiceConnection,
    NativeServiceConnectionCallbacks, ServiceDispatcherTarget};
mod context_metadata;
mod context_sms_application;
mod context_telecom;
mod context_notification_builder;
mod context_application;
mod context_initialize_sdk;
mod context_sdk;
mod context_sdk_user_realtime;
mod context_failure;
use native_handler_runtime::CallbackFailure;
pub use context_application::{ApplicationContext, ApplicationUserManager};
pub use system_service_registry::{NativeContextPackageInstaller, NativeContextAlarmManager,
    NativeContextLocationManager, NativeContextAppWidgetManager,
    NativeContextMediaSessionManager,
    NativeContextBatteryManager, NativeContextDropBoxManager, DropBoxAddError,
    NativeContextDevicePolicyManager,
    NativeContextPackageManager,
    NativeContextKeyguardManager,
    NativeContextLauncherApps,
    NativeContextConnectivityManager, NativeContextNetworkInfo, NativeContextNetworkStatsManager,
    NativeContextTetheringManager,
    NativeContextWifiManager,
    NativeContextNetworkPolicyManager,
    NativeContextCarrierConfigManager,
    NativeContextDeviceIdleManager, NativeContextPowerExemptionManager,
    NativeContextPowerWhitelistManager,
    NativeContextPacProxyManager,
    DnsResolverServiceManager,
    SystemConfigManager,
    NativeContextActivityManager, NativeContextActivityTaskManager,
    NativeContextInputManager,
    NativeContextDeviceStateManager,
    NativeContextVibrator, NativeContextVibratorManager,
    NativeContextTrustManager,
    NativeContextStorageManager,
    NativeContextPermissionEnforcer,
    NativeContextAppOpsManager, NativeAppOpsConstructionError,
    NativeContextBiometricManager, NativeContextFingerprintManager, NativeContextFaceManager,
    NativeBiometricConstructionError,
    NativeContextNotificationManager,
    NativeContextAccountManager,
    NativeContextUiModeManager,
    NativeContextJobScheduler,
    NativeContextSubscriptionManager,
    NativeContextTelephonyManager,
    NativeContextTelecomManager,
    NativeContextPermissionManager, NativeContextPowerManager, NativeContextAudioManager,
    NativeContextDisplayManager, NativeContextRoleManager,
    NativeContextStatsManager, NativeContextStorageStatsManager, NativeContextUserManager};
use system_service_registry::ContextServiceCache;
pub use system_service_registry::{NativeContextWallpaperManager, WallpaperConstructionError, WallpaperListenerError};
pub use system_service_registry::PackageXmlError;
pub use system_service_registry::NativeContextSliceManager;
pub use system_service_registry::application_package_manager_configuration_changed;
pub use context_failure::package_name_not_found;
pub use context_failure::boundary as context_boundary;
pub use context_notification_builder::{base_notification_builder_context,
    create_notification_builder_context, create_notification_builder_context_from_builder};

/// ApplicationInfo-only LoadedApk inputs. No image, VM path or application is created.
#[derive(Clone)]
pub struct ResourcePackageInputs {
    pub paths: ApplicationDataPaths,
    pub target_sdk: i32,
    pub debuggable: bool,
    /// Public flags of the same ApplicationInfo that provided the resource paths.
    pub public_flags: Option<u32>,
    /// Original ApplicationInfo.isOnBackInvokedCallbackEnabled from that same ApplicationInfo.
    pub on_back_enabled: Option<bool>,
    pub assets: PackageResourcesAssetFacts,
    pub embedded_application_info: Option<EmbeddedResourceApplicationInfo>,
    // LoadedApk's original immutable constructor compatibility. None is the
    // DEFAULT reference, not an unbound resource field or package-policy guess.
    pub compatibility: Option<crate::native_default_compatibility_info_client::CompatibilityInfo>,
}

/// The exact ApplicationInfo snapshot carried by Notification extras, not a later PM lookup.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EmbeddedResourceApplicationInfo {
    pub package_name: String,
    pub uid: i32,
    pub target_sdk: i32,
    pub debuggable: bool,
    pub create_timestamp: i64,
    pub package_generation: i64,
    pub data_dir: Option<String>,
    pub credential_protected_data_dir: Option<String>,
    pub device_protected_data_dir: Option<String>,
    pub default_to_device_protected_storage: bool,
    pub base_resource_path: String,
    /// Selected non-null bind ApplicationInfo.sourceDir, distinct from resDir.
    /// None means this older resource-only projection has not supplied the field,
    /// not evidence that the original ApplicationInfo held a null String.
    pub source_directory: Option<String>,
    pub split_resource_paths: Vec<String>,
    pub shared_library_files: Vec<String>,
    pub overlay_paths: Option<Vec<Option<String>>>,
    pub base_configuration_splits: Option<Vec<i32>>,
}

impl EmbeddedResourceApplicationInfo {
    /// Borrows this exact retained ApplicationInfo for LoadedApk's single path reader.
    /// No path/split selection rule or second ApplicationInfo allocation lives here.
    pub fn resource_paths(&self) -> crate::native_loaded_apk_resource_assets::ApplicationResourcePaths<'_> {
        crate::native_loaded_apk_resource_assets::ApplicationResourcePaths {
            package_name: &self.package_name, package_generation: self.package_generation,
            base_resource_path: &self.base_resource_path,
            split_resource_paths: &self.split_resource_paths,
            shared_library_files: &self.shared_library_files,
            overlay_paths: self.overlay_paths.as_deref(),
            base_configuration_splits: self.base_configuration_splits.as_deref(),
        }
    }

    #[cfg(target_os = "android")]
    fn update_resource_paths(&mut self, incoming: &crate::native_package_client::ApplicationResources) {
        self.package_generation = incoming.packageGeneration;
        self.base_resource_path.clone_from(&incoming.baseResourcePath);
        self.split_resource_paths.clone_from(&incoming.splitResourcePaths);
        self.shared_library_files.clone_from(&incoming.sharedLibraryFiles);
        self.overlay_paths.clone_from(&incoming.overlayPaths);
        self.base_configuration_splits.clone_from(&incoming.baseConfigurationSplits);
    }
}

/// ActivityThread owns mResourcePackages; Context retains only a weak route back to it.
pub trait ResourceApplicationContextAuthority: Send + Sync {
    /// Original ContextImpl.createPackageContext(flags=0), routed to this same mResourcePackages.
    fn create_for_package(&self, parent: &NativeApplicationContext, package: &str,
        user_id: i32) -> Result<Option<NativeApplicationContext>, CallbackFailure>;
    /// Same getPackageInfo(flags|REGISTER_PACKAGE) and createResources route,
    /// with the container's actual compatibility read
    /// before the PackageManager call as in ContextImpl.createContextAsUser.
    fn create_for_package_as_user(&self, parent: &NativeApplicationContext, package: &str,
        user_id: i32, flags: u32,
        compatibility: Option<crate::native_default_compatibility_info_client::CompatibilityInfo>)
        -> Result<Option<NativeApplicationContext>, CallbackFailure>;
    fn create_from_embedded(&self, parent: &NativeApplicationContext,
        info: EmbeddedResourceApplicationInfo) -> Result<Option<NativeApplicationContext>, CallbackFailure>;
}

/// A native construction diagnostic is not evidence of an Android Resources Throwable.
/// Cross-crate owner plumbing uses the same owned error, never a guessed checked catch class.
pub fn resource_context_boundary(message: impl Into<String>) -> CallbackFailure {
    context_failure::boundary(message)
}

#[derive(Clone)]
pub struct WeakResourcePackage(std::sync::Weak<NativeApplicationContextInner>);

// Original resource-only LoadedApk handle, kept separate from the ContextImpl
// constructor. The registry monitor retains/creates this owner; the caller
// constructs its new Context only after leaving that monitor.
pub struct ResourceOnlyLoadedApk(Arc<NativeApplicationContextInner>);
impl ResourceOnlyLoadedApk {
    pub fn context(&self, parent: &NativeApplicationContext, requested_user: i32, flags: u32) -> NativeApplicationContext {
        NativeApplicationContext::resource_context(Arc::clone(&self.0), requested_user, parent, flags)
    }
    pub fn downgrade(&self) -> WeakResourcePackage {
        WeakResourcePackage(Arc::downgrade(&self.0))
    }
}

impl WeakResourcePackage {
    pub fn loaded_apk(&self, inputs: &ResourcePackageInputs, from_application_info: bool)
        -> Result<Option<ResourceOnlyLoadedApk>, String> {
        let Some(inner) = self.0.upgrade() else { return Ok(None); };
        let package = lock_unpoisoned(&inner.resource_package);
        let retained = package.as_ref()
            .ok_or_else(|| "resource-only LoadedApk omitted its ApplicationInfo".to_owned())?;
        // A global Package generation change alone is not a change to LoadedApk resource dirs.
        // The original updateApplicationInfo/resource-update branch is separate from a hit.
        let (old, new) = (&retained.assets, &inputs.assets);
        if old.base_apk() != new.base_apk() || old.split_apks() != new.split_apks()
            || old.shared_library_apks() != new.shared_library_apks()
            || old.overlay_paths() != new.overlay_paths() {
            if from_application_info {
                let cached = retained.embedded_application_info.as_ref()
                    .ok_or("resource-only cached LoadedApk ApplicationInfo timestamp is unavailable")?;
                let incoming = inputs.embedded_application_info.as_ref()
                    .ok_or("resource-only incoming ApplicationInfo timestamp is unavailable")?;
                if cached.create_timestamp > incoming.create_timestamp {
                    crate::native_log_output::record_utf16(crate::native_log_output::SYSTEM, 5,
                        &"ActivityThread".to_utf16_vec(),
                        &format!("getPackageInfo() called with an older ApplicationInfo than the cached version for package {}",
                            inputs.paths.package_name).to_utf16_vec());
                    drop(package);
                    return Ok(Some(ResourceOnlyLoadedApk(inner)));
                }
                crate::native_log_output::record_utf16(crate::native_log_output::SYSTEM, 2,
                    &"ActivityThread".to_utf16_vec(),
                    &format!("getPackageInfo() caused update to cached ApplicationInfo for package {}",
                        inputs.paths.package_name).to_utf16_vec());
            }
            return Err("resource-only LoadedApk updateApplicationInfo/resource redirection is unfinished".to_owned());
        }
        drop(package);
        Ok(Some(ResourceOnlyLoadedApk(inner)))
    }

    /// Refreshes this live resource-only LoadedApk if it belongs to the reported user.
    #[cfg(target_os = "android")]
    pub fn update_resource_paths(&self, incoming: &crate::native_package_client::ApplicationResources,
        facts: &PackageResourcesAssetFacts, old_sources: &mut Vec<String>) -> Result<bool, CallbackFailure> {
        let Some(inner) = self.0.upgrade() else { return Ok(false); };
        let mut package = lock_unpoisoned(&inner.resource_package);
        let Some(inputs) = package.as_mut().filter(|inputs| inputs.paths.user_id == facts.user_id())
            else { return Ok(false); };
        if let Some(base) = inputs.assets.base_apk().and_then(std::path::Path::to_str) {
            old_sources.push(base.to_owned());
        }
        let indices = incoming.baseConfigurationSplits.as_ref().map(|indices| indices.iter()
            .map(|&index| usize::try_from(index).map_err(|_| resource_context_boundary("invalid base split index")))
            .collect::<Result<Vec<_>, _>>()).transpose()?;
        inputs.assets = crate::native_loaded_apk_resource_assets::default_resource_assets(facts, indices.as_deref())
            .map_err(resource_context_boundary)?;
        if let Some(info) = inputs.embedded_application_info.as_mut() { info.update_resource_paths(incoming); }
        Ok(true)
    }
}

fn process_user_id() -> u32 {
    extern "C" { fn getuid() -> u32; }
    unsafe { getuid() / 100_000 }
}

impl native_accessibility_manager_client::ConstructorContext for NativeApplicationContext {
    fn check_cross_user_permission(&self, full: bool) -> binder::Result<i32> {
        self.check_calling_or_self_permission(if full { "android.permission.INTERACT_ACROSS_USERS_FULL" }
            else { "android.permission.INTERACT_ACROSS_USERS" })
    }
    fn user(&self) -> i32 { self.user_id() as i32 }
    fn new_main_handler(&self) -> Option<native_handler_runtime::Handler> {
        // All currently constructible Contexts belong to this process's one ActivityThread
        // main Looper. main_handler constructs one distinct synchronous Handler identity on
        // that queue; transfer it to the manager rather than allocating a second identity.
        native_handler_runtime::Looper::main_handler()
    }
    fn dimension(&self, id: u32) -> Result<i32, native_system_resources_client::ResourceReadError> {
        self.context_dimension_pixel_size(id)
    }
    fn color(&self, id: u32) -> Result<u32, native_system_resources_client::ResourceReadError> {
        self.context_color(id)
    }
    fn density(&self) -> Result<f32, native_system_resources_client::ResourceReadError> {
        self.context_density()
    }
}

// ToastPresenter's explicit-user AccessibilityManager is a distinct original
// allocation, not the Registry/process singleton. Reuse this same Context's
// already-existing Resources and main Looper readers without moving any policy.
impl crate::native_accessibility_manager::DirectConstructorContext for NativeApplicationContext {
    fn new_main_handler(&self) -> Option<native_handler_runtime::Handler> {
        native_accessibility_manager_client::ConstructorContext::new_main_handler(self)
    }
    fn dimension(&self, id: u32) -> Result<i32, native_system_resources_client::ResourceReadError> {
        native_accessibility_manager_client::ConstructorContext::dimension(self, id)
    }
    fn color(&self, id: u32) -> Result<u32, native_system_resources_client::ResourceReadError> {
        native_accessibility_manager_client::ConstructorContext::color(self, id)
    }
    fn density(&self) -> Result<f32, native_system_resources_client::ResourceReadError> {
        native_accessibility_manager_client::ConstructorContext::density(self)
    }
}

// Context retains a Resources reference, not an implementation allocated in its own image.
#[derive(Clone)]
enum ContextResources {
    System(ResourceAssets),
    Package(native_system_resources_client::PackageResources),
}

fn package_display_configuration(resources: native_system_resources_client::PackageResources)
    -> Result<Configuration, String> {
    let display = crate::native_system_resources::DisplayResources::retain(
        &native_system_resources_client::Resources::from_package(resources));
    crate::native_display_adjustments::resources_configuration(&display)
}

impl ContextResources {
    fn string_with_argument(&self, id: u32, argument: &str) -> Result<String, String> {
        match self {
            Self::System(_) => native_system_resources_client::system_string_with_argument(id, argument),
            Self::Package(value) => value.string_with_argument(id, argument),
        }
    }
    fn xml(&self, id: u32) -> Result<native_system_resources_client::XmlResourceParser, String> {
        match self {
            Self::System(_) => native_system_resources_client::XmlResourceParser::system(id),
            Self::Package(value) => value.xml(id),
        }
    }
    fn animation(&self, id: u32) -> Result<native_system_resources_client::XmlResourceParser, String> {
        match self {
            Self::System(_) => native_system_resources_client::XmlResourceParser::system_animation(id),
            Self::Package(value) => value.animation(id),
        }
    }
    fn string(&self, id: u32) -> Result<String, String> {
        match self {
            Self::System(value) => value.string(id).map_err(|e| e.to_string()),
            Self::Package(value) => value.string(id),
        }
    }
    fn string_array(&self, id: u32) -> Result<Vec<Option<String>>, String> {
        match self {
            Self::System(value) => value.string_array(id).map_err(|e| e.to_string()),
            Self::Package(value) => value.string_array(id),
        }
    }
    fn integer(&self, id: u32) -> Result<i32, String> {
        match self {
            Self::System(value) => value.integer(id).map_err(|e| e.to_string()),
            Self::Package(value) => value.integer(id),
        }
    }
    fn boolean(&self, id: u32) -> Result<bool, String> {
        match self {
            Self::System(value) => value.boolean(id).map_err(|e| e.to_string()),
            Self::Package(value) => value.boolean(id),
        }
    }
    fn fraction(&self, id: u32, base: i32, parent_base: i32) -> Result<f32, String> {
        match self {
            Self::System(value) => value.fraction(id, base, parent_base).map_err(|e| e.to_string()),
            Self::Package(value) => value.fraction(id, base, parent_base),
        }
    }
}

pub const PRIVATE_FILES_DIRECTORY_MODE: u32 = 0o771;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn canonical_absolute(path: &Path) -> bool {
    let mut components = path.components();
    matches!(components.next(), Some(Component::RootDir))
        && components.all(|component| matches!(component, Component::Normal(_)))
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ContextStorageKind {
    Default,
    CredentialProtected,
    DeviceProtected,
}

// ContextImpl constructor's original flags/data-dir comparison. Null paths
// compare equal just as Objects.equals; this does not touch storage or users.
fn context_storage_flags(paths: Option<&ApplicationDataPaths>, mut flags: u32)
    -> (ContextStorageKind, u32) {
    let storage = if flags & 0x18 != 0 {
        if flags & 0x10 != 0 { ContextStorageKind::CredentialProtected }
        else { ContextStorageKind::DeviceProtected }
    } else {
        let data = paths.and_then(|paths| paths.data_dir.as_ref());
        if data == paths.and_then(|paths| paths.credential_protected_data_dir.as_ref()) {
            ContextStorageKind::CredentialProtected
        } else if data == paths.and_then(|paths| paths.device_protected_data_dir.as_ref()) {
            ContextStorageKind::DeviceProtected
        } else { ContextStorageKind::Default }
    };
    if flags & 0x18 == 0 {
        flags |= match storage {
            ContextStorageKind::CredentialProtected => 0x10,
            ContextStorageKind::DeviceProtected => 0x08,
            ContextStorageKind::Default => 0,
        };
    }
    (storage, flags)
}

/// LoadedApk data-directory fields copied from Package ApplicationInfo. A missing path is null,
/// not an unprepared directory. No filesystem or user-key query participates in this value.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationDataPaths {
    pub package_name: String,
    pub uid: u32,
    pub user_id: u32,
    pub package_generation: u64,
    pub data_dir: Option<PathBuf>,
    pub credential_protected_data_dir: Option<PathBuf>,
    pub device_protected_data_dir: Option<PathBuf>,
    pub default_to_device_protected_storage: bool,
}

impl ApplicationDataPaths {
    pub fn from_storage(storage: &ApplicationStorageData) -> Self {
        let path = |value: &PathBuf| storage.app_data_allowed.then(|| value.clone());
        Self {
            package_name: storage.package_name.clone(),
            uid: storage.uid,
            user_id: storage.user_id,
            package_generation: storage.package_generation,
            data_dir: path(&storage.data_dir),
            credential_protected_data_dir: path(&storage.credential_protected_data_dir),
            device_protected_data_dir: path(&storage.device_protected_data_dir),
            default_to_device_protected_storage: storage.default_to_device_protected_storage,
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.package_name.is_empty() || self.uid / 100_000 != self.user_id
            || self.package_generation == 0
            || [&self.data_dir, &self.credential_protected_data_dir, &self.device_protected_data_dir]
                .into_iter().flatten().any(|path| !canonical_absolute(path)) {
            return Err("invalid LoadedApk ApplicationInfo data paths/identity".to_owned());
        }
        Ok(())
    }

    fn selected_data_dir(&self, kind: ContextStorageKind) -> Result<&Path, String> {
        let path = match kind {
            ContextStorageKind::Default => &self.data_dir,
            ContextStorageKind::CredentialProtected => &self.credential_protected_data_dir,
            ContextStorageKind::DeviceProtected => &self.device_protected_data_dir,
        };
        path.as_deref().ok_or_else(|| format!("No data directory found for package {}", self.package_name))
    }
}

/// Optional diagnostic receipt retained independently of the directory path itself.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContextStorageReceipt {
    pub generation: u64,
    pub credential_encrypted_storage_unlocked: bool,
    pub app_data_prepared: bool,
}

/// Package ApplicationInfo paths and StorageManager key fact installed at bindApplication.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationStorageData {
    pub package_name: String,
    pub uid: u32,
    pub user_id: u32,
    pub package_generation: u64,
    pub storage_generation: u64,
    pub data_dir: PathBuf,
    pub credential_protected_data_dir: PathBuf,
    pub device_protected_data_dir: PathBuf,
    pub default_to_device_protected_storage: bool,
    pub app_data_allowed: bool,
    /// Optional AppData path receipt; its absence does not prevent AOSP LoadedApk construction.
    pub app_data_paths_verified: bool,
    pub credential_encrypted_storage_unlocked: bool,
    pub credential_protected_data_prepared: bool,
    pub device_protected_data_prepared: bool,
}

impl ApplicationStorageData {
    pub fn validate(&self) -> Result<(), String> {
        if self.package_name.is_empty()
            || self.uid / 100_000 != self.user_id
            || self.package_generation == 0
            || self.storage_generation == 0
        {
            return Err("invalid LoadedApk storage identity/generation".to_owned());
        }
        if !self.app_data_allowed {
            if !self.data_dir.as_os_str().is_empty()
                || !self.credential_protected_data_dir.as_os_str().is_empty()
                || !self.device_protected_data_dir.as_os_str().is_empty()
                || self.app_data_paths_verified
                || self.credential_protected_data_prepared
                || self.device_protected_data_prepared
            {
                return Err(
                    "package without app-data storage supplied paths or readiness facts".to_owned(),
                );
            }
            return Ok(());
        }
        if !canonical_absolute(&self.data_dir)
            || !canonical_absolute(&self.credential_protected_data_dir)
            || !canonical_absolute(&self.device_protected_data_dir)
            || self.credential_protected_data_dir == self.device_protected_data_dir
        {
            return Err(
                "LoadedApk storage paths are not distinct canonical absolute paths".to_owned(),
            );
        }
        let expected_default = if self.default_to_device_protected_storage {
            &self.device_protected_data_dir
        } else {
            &self.credential_protected_data_dir
        };
        if &self.data_dir != expected_default {
            return Err("LoadedApk dataDir does not match its default storage context".to_owned());
        }
        // LoadedApk stores ApplicationInfo paths; construction does not require installd
        // preparation or a user-key snapshot. The actual filesystem operation decides whether
        // a directory can be accessed. Keep receipt/identity validation separate from readiness.
        Ok(())
    }

}

/// One lazy `ContextImpl.ensurePrivateDirExists(filesDir)` request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnsurePrivateDirectoryRequest {
    pub package_name: String,
    pub uid: u32,
    pub user_id: u32,
    pub package_generation: u64,
    pub storage_kind: ContextStorageKind,
    pub data_directory: PathBuf,
    pub directory: PathBuf,
    pub mode: u32,
}

/// The path returned by the app-process `ContextImpl.ensurePrivateDirExists` effect.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EnsurePrivateDirectoryReceipt {
    pub directory: PathBuf,
}

/// App-process implementation of `ContextImpl.ensurePrivateDirExists`.
///
/// LoadedApk supplies the ApplicationInfo data root and Package identity. This effect performs
/// the API-34 local filesystem operation as the application UID; it is not an installd or Package
/// Binder client.
pub trait NativeContextAppDataEffects: Send + Sync + 'static {
    fn ensure_private_directory(
        &self,
        request: &EnsurePrivateDirectoryRequest,
    ) -> Result<EnsurePrivateDirectoryReceipt, CallbackFailure>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContextFilesDirectoryFacts {
    pub package_name: String,
    pub uid: u32,
    pub user_id: u32,
    pub package_generation: u64,
    pub storage_kind: ContextStorageKind,
    pub storage_receipt: Option<ContextStorageReceipt>,
    pub path: PathBuf,
}

#[derive(Clone)]
struct LoadedApplicationContextState {
    paths: ApplicationDataPaths,
    storage: Option<ApplicationStorageData>,
}

#[derive(Clone)]
struct ContextDirectory {
    data_directory: PathBuf,
    directory: PathBuf,
    storage_kind: ContextStorageKind,
}

#[derive(Default)]
struct ContextDirectories {
    files: Option<ContextDirectory>,
    files_file: Option<native_file_path_client::FilePath>,
    cache: Option<PathBuf>,
    cache_file: Option<native_file_path_client::FilePath>,
    code_cache: Option<PathBuf>,
    code_cache_file: Option<native_file_path_client::FilePath>,
    databases: Option<PathBuf>,
    preferences: Option<PathBuf>,
    // Theme state uses this SAME original ContextImpl.mSync as the directory caches.
    theme_resource: u32,
    theme: Option<native_system_resources_client::Theme>,
}

#[cfg(native_framework_libcore)]
use crate::native_block_guard::path_operation;
#[cfg(not(native_framework_libcore))]
use native_block_guard_abi::path_operation;
mod context_app_data_effects;
mod context_visual;
#[cfg(target_os = "android")]
pub(crate) use context_visual::display_access_failure;
/// Same Context.createTokenContext IBinder argument and original Native class lease.
pub use context_visual::TokenContextBinder;
mod context_activity;
#[path = "context_device.rs"]
mod context_device;
pub use context_app_data_effects::LocalContextAppDataEffects;
#[path = "context_database.rs"]
mod database;

#[derive(Clone)]
enum LoadedApkResourceApplicationInfo {
    Bound(Box<EmbeddedResourceApplicationInfo>),
    Component {
        assets: PackageResourcesAssetFacts,
        base_configuration_splits: Option<Vec<usize>>,
    },
    // LoadedApk(ActivityThread) starts with new ApplicationInfo and null library files.
    // installSystemApplicationInfo changes only this ApplicationInfo, not the null
    // LoadedApk resDir/split/overlay fields. Zero is the original pre-Package generation.
    System { package_generation: u64, shared_library_files: Vec<String>,
        updated_assets: Option<PackageResourcesAssetFacts> },
}

impl LoadedApkResourceApplicationInfo {
    fn assets(&self, user_id: u32, all_splits: bool) -> Result<PackageResourcesAssetFacts, CallbackFailure> {
        match self {
            Self::Bound(info) if all_splits => crate::native_loaded_apk_resource_assets::all_application_resource_assets(
                info.resource_paths(), user_id, resource_context_boundary),
            Self::Bound(info) => crate::native_loaded_apk_resource_assets::application_resource_assets(
                info.resource_paths(), user_id, resource_context_boundary),
            Self::Component { assets, .. } if all_splits => Ok(assets.clone()),
            Self::Component { assets, base_configuration_splits } =>
                crate::native_loaded_apk_resource_assets::default_resource_assets(assets, base_configuration_splits.as_deref())
                    .map_err(resource_context_boundary),
            Self::System { updated_assets: Some(assets), .. } if assets.user_id() == user_id => Ok(assets.clone()),
            Self::System { package_generation, shared_library_files, .. } =>
                crate::native_loaded_apk_resource_assets::system_resource_assets(user_id, *package_generation, shared_library_files),
        }
    }
}

struct LoadedApkApplicationInfoFields {
    target_sdk: i32,
    debuggable: bool,
    on_back_enabled: Option<bool>,
    flags: Option<u32>,
    // Outer None is an unpaired projection, not a legal ApplicationInfo null field.
    // The inner option is exactly the bind snapshot's nullable processName.
    process_name: Option<Option<Vec<u16>>>,
}
impl LoadedApkApplicationInfoFields {
    fn partial(target_sdk: i32, debuggable: bool) -> Self {
        Self { target_sdk, debuggable, on_back_enabled: None, flags: None, process_name: None }
    }
}

/// The original ContextImpl.mMainThread final-field facet, issued by that SAME
/// ActivityThread alongside its existing Any owner. No full AT crate cycle.
pub trait ActivityThreadContext:Send+Sync{
    /// Same original H-backed mExecutor field, not a new HandlerExecutor.
    fn main_executor(&self)->Result<Arc<native_handler_runtime::HandlerExecutor>,CallbackFailure>;
    /// Same original mAppThread binder after its real construction.
    fn application_thread(&self)->Result<binder::SpIBinder,CallbackFailure>;
}
#[repr(transparent)]
struct NativeApplicationContextInner {
    storage: std::mem::ManuallyDrop<NativeApplicationContextInnerData>,
}

// Keep the original fields in one owner-local destructor. Arc consumers only
// retire this transparent holder; no extra allocation or lifetime edge is added.
#[doc(hidden)]
struct NativeApplicationContextInnerData {
    // Projection of LoadedApk.mActivityThread.getHandler(), retained by all its Contexts.
    // ActivityThread completes the early Native construction envelope when its real H exists,
    // before attach/Application callbacks. This is not a new Handler or a service-ready flag.
    main_thread_handler: Arc<Mutex<Option<native_handler_runtime::Handler>>>,
    // Same allocating ActivityThread behind mMainThread. Inward weak edge;
    // WindowTokenClient's accepted work upgrades and roots that exact owner.
    main_thread_owner: Arc<Mutex<Option<std::sync::Weak<dyn std::any::Any + Send + Sync>>>>,
    main_thread_context:Arc<Mutex<Option<std::sync::Weak<dyn ActivityThreadContext>>>>,
    ordered_broadcast_sender: Arc<Mutex<Option<native_context_abi::ContextOrderedBroadcastSender>>>,
    registered_receiver_registrar: Arc<Mutex<Option<Arc<dyn ContextReceiverRegistrar>>>>,
    resource_context_authority: Arc<Mutex<Option<std::sync::Weak<dyn ResourceApplicationContextAuthority>>>>,
    resource_package: Mutex<Option<ResourcePackageInputs>>,
    resource_application_info: Mutex<Option<LoadedApkResourceApplicationInfo>>,
    // Finite constructors of this same LoadedApk/image, shared by its visual and
    // configuration Contexts. This owns image code, never the Application root.
    declared_view_constructors: Mutex<Option<Arc<dyn crate::native_view::DeclaredViewConstructors>>>,
    application: context_application::LoadedApkApplication,
    // LoadedApk.mApplicationInfo, shared by distinct ContextImpl instances. None denotes
    // an unattached Native input, not a guessed platform target SDK.
    // Target SDK/debuggable, the named onBackEnabled projection, and public
    // flags all belong to the same original bind ApplicationInfo snapshot.
    // No partial privateFlagsExt mask is represented as that complete raw value.
    application_info: Mutex<Option<LoadedApkApplicationInfoFields>>,
    // ApplicationInfo.isInstantApp from the same LoadedApk/bind input, never a PM requery.
    application_instant_app: Mutex<Option<bool>>,
    // Same LoadedApk bind ApplicationInfo guard and original DisplayAdjustments field.
    activity_resource_policy: Mutex<Option<(bool,
        crate::native_default_compatibility_info_client::CompatibilityInfo)>>,
    service_bindings: context_service_bindings::LoadedApkServices,
    receivers: context_receivers::LoadedApkReceivers,
    state: Mutex<Option<LoadedApplicationContextState>>,
    app_data: Mutex<Option<Arc<dyn NativeContextAppDataEffects>>>,
}

impl std::ops::Deref for NativeApplicationContextInner {
    type Target = NativeApplicationContextInnerData;
    #[inline(always)]
    fn deref(&self) -> &NativeApplicationContextInnerData { &self.storage }
}
impl std::ops::DerefMut for NativeApplicationContextInner {
    #[inline(always)]
    fn deref_mut(&mut self) -> &mut NativeApplicationContextInnerData { &mut self.storage }
}
impl Drop for NativeApplicationContextInner {
    #[inline(never)]
    fn drop(&mut self) {
        // Initialized once at construction and retired exactly once here.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.storage) }
    }
}

// ContextImpl's two original option references. Handles to one Context share this slot;
// a new derived Context copies the references, not the slot or the option objects.
#[derive(Clone, Default)]
struct ContextOptions {
    autofill: Option<Arc<crate::native_autofill_options::AutofillOptions>>,
    content_capture: Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>,
}

/// The actual outer Service allocation supplied by ActivityThread's constructor.
/// ContextImpl keeps its inward edge; callbacks retain the same allocating object.
pub trait ServiceOuterContext: Send + Sync {
    fn context_reference(self: Arc<Self>) -> native_application_abi::Reference;
}

/// Actual android.window.WindowContext outer object. This is a constructor
/// projection, never a classification of an arbitrary ContextImpl or Service.
pub trait WindowOuterContext: crate::native_window_token_client::WindowTokenContext {
    /// Escaping/queued uses retain this complete original WindowContext.
    fn context_reference(self: Arc<Self>) -> native_application_abi::Reference;
    /// Original WindowContext.attachToDisplayArea at construction step five.
    fn attach_to_display_area(&self) -> Result<(), CallbackFailure>;
    /// WindowContext's WINDOW_SERVICE override, not its base ContextImpl cache.
    fn window_manager_reference(&self)
        -> Result<crate::native_window_manager_impl::WindowManagerReference, CallbackFailure>;
}

/// Original ContextImpl.mOuterContext; member Activity/Service edges are inward.
#[derive(Clone)]
enum OuterContext {
    Application(ApplicationContext),
    Activity(std::sync::Weak<dyn crate::native_context_theme_wrapper::ActivityOuterContext>),
    Service(std::sync::Weak<dyn ServiceOuterContext>),
    Window(std::sync::Weak<dyn WindowOuterContext>),
}

/// A reference to the same ContextImpl members in the process.
#[repr(transparent)]
pub struct NativeApplicationContext {
    fields: std::mem::ManuallyDrop<Arc<NativeApplicationContextFields>>,
}

/// ContextImpl members. Handles to one Context share this record. A derived
/// Context still builds its own member slots and retains the original LoadedApk.
#[doc(hidden)]
#[derive(Clone)]
pub struct NativeApplicationContextFields {
    // Original final mBasePackageName. Early construction envelopes assign it at
    // their actual LoadedApk bind, before Context materialization/publication.
    base_package_name: Arc<Mutex<Option<Arc<[u16]>>>>,
    // Cloned handles to one SystemUiContext keep its exact ContextImpl control block alive.
    // The control block itself stores None, so ContextImpl -> WindowTokenClient -> weak Context
    // never forms a strong cycle. Newly derived ContextImpls do not inherit this anchor.
    system_ui_anchor: Option<Arc<NativeApplicationContext>>,
    // Borrowed from this process's resident Root image. Derived Contexts retain the same
    // StrictMode owner operations, never a copied VM policy or a Context-local Runtime.
    strict_mode_vm_operations: Option<StrictModeVmOperations>,
    // Token projection of ContextImpl.mAttributionSource. Currently constructible Contexts
    // have no next attribution chain: their original constructor selects sDefaultToken.
    // Retain it with this Context, rather than creating a token in each AppOps consumer.
    attribution_token: binder::SpIBinder,
    // Immutable ContextParams/AttributionSource tag. Handles to one Context share it;
    // createAttributionContext constructs a new Context and substitutes only this value.
    attribution_tag: Option<String>,
    // Release an owned token before the remaining Context references. Clones share this slot;
    // derived Contexts inherit mDisplay/type but have their own token and ownership fields.
    visual: Arc<Mutex<context_visual::VisualState>>,
    options: Arc<Mutex<ContextOptions>>,
    // ContextImpl.mAutofillClient starts null in each constructor. Cloned handles share
    // this field; derived Contexts do not inherit an Activity's inward controller edge.
    autofill_client: Arc<Mutex<Option<Arc<dyn crate::native_autofill_manager_reference::AutofillClient>>>>,
    inner: Arc<NativeApplicationContextInner>,
    storage_kind: ContextStorageKind,
    // ContextImpl's immutable mFlags, separate from LoadedApk/ApplicationInfo flags.
    // Derived constructors preserve or replace these exact bits at their original point.
    context_flags: u32,
    user_id: u32,
    // ContextImpl.mUser is a signed UserHandle, including UserHandle.ALL = -1.
    // The concrete user_id above is retained only for paths/resources requiring a user.
    user_handle_id: i32,
    services: Arc<ContextServiceCache>,
    // ContextImpl.mOuterContext starts as this Context. The Application entry replaces it;
    // clones share the slot, while derived Contexts start with their own self reference.
    outer_context: Arc<Mutex<Option<OuterContext>>>,
    // ContextImpl.mResources retains Resources, whose separate ResourcesImpl reference belongs
    // to the shared Resources owner. Clones retain this Context; derived Contexts get a new slot.
    system_resources: Arc<Mutex<Option<ContextResources>>>,
    // Original ContextImpl.mContentResolver reference. Clones refer to the same Context;
    // newly created Contexts have their own constructor field, never a TARE-local resolver.
    content_resolver: Arc<Mutex<Option<crate::native_content_runtime::NativeContentResolver>>>,
    // ContextImpl.mSync/mFilesDir belong to one Context, not its shared LoadedApk. Cloning a
    // handle retains that Context; constructing a derived Context creates a fresh cache.
    directories: Arc<parking_lot::ReentrantMutex<std::cell::RefCell<ContextDirectories>>>,
    // Original mSharedPrefsPaths belongs to this Context instance, not the process SP cache.
    // The shared ContextImpl.class monitor protects logical access; Mutex only borrows data.
    shared_preferences_paths: Arc<Mutex<std::collections::HashMap<String, PathBuf>>>,
    // Outward WindowContext API view only. Allocating base/derived Contexts
    // store None, so WindowContext -> base -> weak outer never forms a ring.
    // Last field: retire after every Context member/foreign release.
    escaped_window_root: Option<native_application_abi::SharedReference>,
}

impl NativeApplicationContext {
    fn from_fields(fields: NativeApplicationContextFields) -> Self {
        Self { fields: std::mem::ManuallyDrop::new(Arc::new(fields)) }
    }
}

impl std::ops::Deref for NativeApplicationContext {
    type Target = NativeApplicationContextFields;

    #[inline(always)]
    fn deref(&self) -> &Self::Target { &self.fields }
}

impl std::ops::DerefMut for NativeApplicationContext {
    #[inline(never)]
    fn deref_mut(&mut self) -> &mut Self::Target {
        // Construction and the two outward-root views may substitute fields
        // on their own copy. Shared member slots keep their original roots.
        Arc::make_mut(&mut self.fields)
    }
}

impl Clone for NativeApplicationContext {
    #[inline(never)]
    fn clone(&self) -> Self {
        Self { fields: std::mem::ManuallyDrop::new(Arc::clone(&self.fields)) }
    }
}

impl Drop for NativeApplicationContext {
    #[inline(never)]
    fn drop(&mut self) {
        // The last handle releases the record in Framework, including the
        // outward WindowContext root after the other members.
        unsafe { std::mem::ManuallyDrop::drop(&mut self.fields) }
    }
}


// A Manager retains the original Context fields, not its own service-cache backedge.
// Operations on this view must use these shared fields rather than a reconstructed Context.
pub(crate) struct ManagerOuterContext {
    base_package_name: Arc<Mutex<Option<Arc<[u16]>>>>,
    strict_mode_vm_operations: Option<StrictModeVmOperations>,
    options: Arc<Mutex<ContextOptions>>,
    _attribution_token: binder::SpIBinder,
    _visual: Arc<Mutex<context_visual::VisualState>>,
    _application: Option<ApplicationContext>,
    inner: Arc<NativeApplicationContextInner>,
    _services: std::sync::Weak<ContextServiceCache>,
    _resources: Arc<Mutex<Option<ContextResources>>>,
    _directories: Arc<parking_lot::ReentrantMutex<std::cell::RefCell<ContextDirectories>>>,
    _user_id: u32,
    user_handle_id: i32,
    _storage_kind: ContextStorageKind,
    content_resolver: Arc<Mutex<Option<crate::native_content_runtime::NativeContentResolver>>>,
    attribution_tag: Option<String>,
}

// API: M:android.content.ContextWrapper#attachBaseContext(android.content.Context)
unsafe extern "C" fn retain_context_reference(data: *const std::ffi::c_void) {
    Arc::increment_strong_count(data.cast::<NativeApplicationContext>());
}
// API: M:android.content.ContextWrapper#attachBaseContext(android.content.Context)
unsafe extern "C" fn release_context_reference(data: *const std::ffi::c_void) {
    drop(Arc::from_raw(data.cast::<NativeApplicationContext>()));
}
// API: M:android.content.Context#getSystemService(String)
unsafe extern "C" fn retain_manager_context_reference(data: *const std::ffi::c_void) {
    Arc::increment_strong_count(data.cast::<ManagerOuterContext>());
}
// API: M:android.content.Context#getSystemService(String)
unsafe extern "C" fn release_manager_context_reference(data: *const std::ffi::c_void) {
    drop(Arc::from_raw(data.cast::<ManagerOuterContext>()));
}

#[derive(Clone)]
enum ManagerContextSource {
    Context(Arc<NativeApplicationContext>),
    Cached(Arc<ManagerOuterContext>),
}

/// Retained original Context fields for a Framework manager. Only ContextImpl decodes its
/// references; a cached manager keeps the existing weak service-cache backedge, whereas an
/// outward constructor argument retains the actual Context. This is not a new Context/cache.
#[derive(Clone)]
pub struct ManagerContext { source: ManagerContextSource }
impl crate::native_account_client::AccountListenerContext for ManagerContext {
    fn user_id(&self) -> u32 { self.user_id() as u32 }
    fn op_package_name(&self) -> Result<String, CallbackFailure> {
        match &self.source {
            ManagerContextSource::Context(context) => context.op_package_name(),
            ManagerContextSource::Cached(context) => NativeApplicationContext::op_package_name_from_fields(
                &context.inner, &context.content_resolver),
        }.map_err(native_binder_death::failure::status_to_callback_failure)
    }
    fn queue_root(&self) -> Result<Arc<dyn Send + Sync>, CallbackFailure> {
        // Same constructor Context/cache, upgraded only at an actual queue escape.
        crate::native_fingerprint_manager::FingerprintContext::callback_root(self)
    }
}
impl ManagerContext {
    /// # Safety
    /// `reference` is live and was issued by this ContextImpl's original reference methods.
    /// The allocator callbacks are checked before any interpretation of their payload.
    pub unsafe fn from_reference(reference: &native_application_abi::Reference)
        -> Result<Self, CallbackFailure> {
        let source = if reference.as_ptr().is_null() {
            return Err(context_failure::null_pointer());
        } else if reference.has_class(CONTEXT_REFERENCE_REFERENCE_CLASS.identity()) {
            retain_context_reference(reference.as_ptr());
            ManagerContextSource::Context(Arc::from_raw(reference.as_ptr().cast()))
        } else if reference.has_class(MANAGER_CONTEXT_REFERENCE_REFERENCE_CLASS.identity()) {
            retain_manager_context_reference(reference.as_ptr());
            ManagerContextSource::Cached(Arc::from_raw(reference.as_ptr().cast()))
        } else {
            return Err(context_failure::boundary(
                "LockPatternUtils constructor received a foreign Native Context reference"));
        };
        Ok(Self { source })
    }

    /// Original Context.getContentResolver field read at the manager's constructor point.
    pub fn content_resolver(&self) -> Result<crate::native_content_runtime::NativeContentResolver, CallbackFailure> {
        match &self.source {
            ManagerContextSource::Context(context) => context.content_resolver()
                .map_err(context_failure::boundary),
            ManagerContextSource::Cached(context) => lock_unpoisoned(&context.content_resolver)
                .clone().ok_or_else(|| context_failure::boundary(
                    "Native ContextImpl ContentResolver constructor is unfinished for this Context")),
        }
    }

    /// Same Context Resources instance and original nullable receiver failure.
    pub fn boolean_resource(&self, id: u32)
        -> Result<bool, native_system_resources_client::ResourceReadError> {
        let resources = match &self.source {
            ManagerContextSource::Context(context) => &context.system_resources,
            ManagerContextSource::Cached(context) => &context._resources,
        };
        NativeApplicationContext::boolean_from_resources(resources, id)
    }

    /// Same Context user, without looking up another Application/base Context.
    pub fn user_id(&self) -> i32 {
        match &self.source {
            ManagerContextSource::Context(context) => context.user_handle_id,
            ManagerContextSource::Cached(context) => context.user_handle_id,
        }
    }

    /// Original getAttributionSource on this same retained Context. The cached
    /// inward facet reads shared resolver/token/tag fields rather than another
    /// Context or an eager manager-constructor snapshot.
    pub fn attribution_source(&self)
        -> Result<framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState,
            CallbackFailure> {
        match &self.source {
            ManagerContextSource::Context(context) => context.attribution_source(),
            ManagerContextSource::Cached(context) => {
                let resolver = lock_unpoisoned(&context.content_resolver).clone().ok_or_else(||
                    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                        "ContextImpl attribution constructor fields are not attached")))?;
                let attribution = resolver.attribution();
                #[cfg(target_os = "android")]
                if let Some(source) = &attribution.attribution_source {
                    return Ok(source.to_wire());
                }
                Ok(framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState {
                    r#pid: attribution.calling_pid, uid: attribution.calling_uid as i32,
                    r#packageName: Some(attribution.calling_package.clone()),
                    r#attributionTag: context.attribution_tag.clone(),
                    token: Some(context._attribution_token.clone()),
                    r#renouncedPermissions: None, r#next: Vec::new(),
                })
            }
        }
    }

    /// The original CachedServiceFetcher and constructor-selected UserManager fields.
    pub fn user_manager(&self) -> Result<Option<NativeContextUserManager>, CallbackFailure> {
        match &self.source {
            ManagerContextSource::Context(context) => context.user_manager()
                .map_err(native_binder_death::failure::status_to_callback_failure),
            ManagerContextSource::Cached(context) => {
                let services = context._services.upgrade().ok_or_else(||
                    context_failure::boundary("Native manager's outward Context root is absent"))?;
                services.user_from_manager(self, || context.inner.application.get(), context._user_id)
                    .map_err(native_binder_death::failure::status_to_callback_failure)
            }
        }
    }

    /// Original system-package createPackageContextAsUser. The returned Context has its own
    /// service cache/resolver; the parent remains the same retained fields, never rebuilt.
    pub fn create_system_package_context_as_user(&self, user: i32)
        -> Result<NativeApplicationContext, CallbackFailure> {
        match &self.source {
            ManagerContextSource::Context(context) => context.create_package_context_as_user(
                "system", 0, user)?.ok_or_else(context_failure::null_pointer),
            ManagerContextSource::Cached(context) => {
                let user = u32::try_from(user).map_err(|_| context_failure::boundary(
                    "ContextImpl.createPackageContextAsUser non-concrete UserHandle branch is unfinished"))?;
                Ok(NativeApplicationContext::context_for_loaded_apk_from_fields(
                    ContextConstructorFields { base_package_name: &context.base_package_name,
                        strict_mode_vm_operations: context.strict_mode_vm_operations,
                        inner: &context.inner, resources: &context._resources,
                        visual: &context._visual, options: &context.options,
                        content_resolver: &context.content_resolver },
                    user, user as i32, context.attribution_tag.as_deref(), None, 0))
            }
        }
    }
}

impl crate::native_appwidget_manager_client::AppWidgetContext for ManagerContext {
    fn op_package_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        crate::native_fingerprint_manager::FingerprintContext::op_package_name(self)
    }
    fn display_metrics(&self) -> Result<Arc<dyn crate::native_appwidget_manager_client::provider_info::DisplayMetrics>, CallbackFailure> {
        use native_system_resources_client::Resources;
        let resources = match &self.source {
            ManagerContextSource::Context(context) => context.resources_field(),
            ManagerContextSource::Cached(context) => lock_unpoisoned(&context._resources).as_ref()
                .map(|resources| match resources {
                    ContextResources::System(_) => Resources::system(),
                    ContextResources::Package(resources) => Resources::from_package(resources.clone()),
                }),
        }.ok_or_else(context_failure::null_pointer)?;
        let metrics = crate::native_system_resources::display_metrics_for_resources(&resources)
            .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?;
        Ok(Arc::new(crate::native_appwidget_manager_client::display_metrics::AppWidgetDisplayMetrics::new(metrics)))
    }
    fn user(&self) -> Result<i32, CallbackFailure> { Ok(self.user_id()) }
}

impl crate::native_fingerprint_manager::FingerprintContext for ManagerContext {
    fn main_thread_handler(&self) -> Result<native_handler_runtime::Handler, CallbackFailure> {
        let inner = match &self.source {
            ManagerContextSource::Context(context) => &context.inner,
            ManagerContextSource::Cached(context) => &context.inner,
        };
        lock_unpoisoned(&inner.main_thread_handler).clone().ok_or_else(||
            context_failure::boundary("Native Context construction has not attached its ActivityThread H"))
    }

    fn check_calling_or_self_permission(&self, permission: &str) -> Result<i32, CallbackFailure> {
        // Both retained representations refer to this same ContextImpl's original EMPTY
        // ContextParams. As in its existing method, capture Binder identity at invocation.
        let caller = native_binder_process::BinderTransactionContext::capture();
        crate::native_permission_framework_client::check_permission(Some(permission),
            caller.calling_pid(), caller.calling_uid() as i32)
            .map_err(native_binder_death::failure::status_to_callback_failure)
    }

    fn op_package_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        let value = match &self.source {
            ManagerContextSource::Context(context) => context.op_package_name(),
            ManagerContextSource::Cached(context) => NativeApplicationContext::op_package_name_from_fields(
                &context.inner, &context.content_resolver),
        }.map_err(native_binder_death::failure::status_to_callback_failure)?;
        Ok(value.to_utf16_vec())
    }
    fn power_manager(&self) -> Result<Option<Arc<dyn crate::native_fingerprint_manager::FingerprintPowerManager>>,
        CallbackFailure> {
        let services = match &self.source {
            ManagerContextSource::Context(context) => Arc::clone(&context.services),
            ManagerContextSource::Cached(context) => context._services.upgrade().ok_or_else(||
                context_failure::boundary("Native manager's outward Context root is absent"))?,
        };
        let client = services.power_client(|| self.main_thread_handler()
            .map_err(native_binder_death::failure::callback_failure_to_status))
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        Ok(client.map(|client| Arc::new(FingerprintPowerManagerView {
            context: self.clone(), client,
        }) as Arc<dyn crate::native_fingerprint_manager::FingerprintPowerManager>))
    }
    fn callback_root(&self) -> Result<Arc<dyn Send + Sync>, CallbackFailure> {
        match &self.source {
            ManagerContextSource::Context(context) => Ok(Arc::clone(context) as Arc<dyn Send + Sync>),
            // ManagerOuterContext already holds the SAME Context fields. Its cache backedge
            // stays weak inside the cached manager; only this outward callback lease upgrades it.
            ManagerContextSource::Cached(context) => context._services.upgrade()
                .map(|services| services as Arc<dyn Send + Sync>).ok_or_else(||
                    context_failure::boundary("Native manager's outward Context root is absent")),
        }
    }
}

// Original PowerManager's retained Context fields, after the same cached fetch.
// This view owns no manager state/cache and never reconstructs a ContextImpl.
struct FingerprintPowerManagerView {
    context: ManagerContext,
    client: crate::native_power_manager_client::PowerManager,
}
impl crate::native_fingerprint_manager::FingerprintPowerManager for FingerprintPowerManagerView {
    fn new_partial_wake_lock(&self, tag: &str)
        -> Result<Arc<crate::native_power_manager_client::PowerWakeLock>, CallbackFailure> {
        crate::native_power_manager_client::validate_wake_lock_parameters(1, Some(tag))
            .map_err(native_binder_death::failure::status_to_callback_failure)?;
        let package = crate::native_fingerprint_manager::FingerprintContext::op_package_name(&self.context)?;
        // This ContextImpl getter projects an existing Rust String, not arbitrary wire UTF-16.
        let package = String::from_utf16(&package).map_err(CallbackFailure::new)?;
        self.client.new_wake_lock(1, tag, &package, -1).map(Arc::new)
            .map_err(|status| native_binder_death::failure::status_to_callback_failure(binder::Status::from(status)))
    }
}

// Borrowed inputs to the ONE existing ContextImpl derived constructor. Cached manager
// views and direct Context handles point at the same original fields, not a copied parent.
struct ContextConstructorFields<'a> {
    base_package_name: &'a Arc<Mutex<Option<Arc<[u16]>>>>,
    strict_mode_vm_operations: Option<StrictModeVmOperations>,
    inner: &'a Arc<NativeApplicationContextInner>,
    resources: &'a Arc<Mutex<Option<ContextResources>>>,
    visual: &'a Arc<Mutex<context_visual::VisualState>>,
    options: &'a Arc<Mutex<ContextOptions>>,
    content_resolver: &'a Arc<Mutex<Option<crate::native_content_runtime::NativeContentResolver>>>,
}

impl NativeApplicationContext {
    pub fn autofill_client(&self) -> Option<Arc<dyn crate::native_autofill_manager_reference::AutofillClient>> {
        lock_unpoisoned(&self.autofill_client).clone()
    }

    pub fn set_autofill_client(&self,
        client: Option<Arc<dyn crate::native_autofill_manager_reference::AutofillClient>>) {
        let previous = std::mem::replace(&mut *lock_unpoisoned(&self.autofill_client), client);
        drop(previous);
    }
    /// ContextImpl.getAutofillOptions retains the same original nullable object.
    pub fn autofill_options(&self) -> Option<Arc<crate::native_autofill_options::AutofillOptions>> {
        lock_unpoisoned(&self.options).autofill.clone()
    }

    /// Original field replacement; no AutofillManager lookup or options synthesis occurs.
    pub fn set_autofill_options(&self, options: Option<Arc<crate::native_autofill_options::AutofillOptions>>) {
        let previous = std::mem::replace(&mut lock_unpoisoned(&self.options).autofill, options);
        drop(previous);
    }

    /// ContextImpl.getContentCaptureOptions returns this Context's same nullable reference.
    pub fn content_capture_options(&self)
        -> Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>> {
        lock_unpoisoned(&self.options).content_capture.clone()
    }

    /// Original field replacement, independent of the Context's Autofill options slot.
    pub fn set_content_capture_options(&self,
        options: Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>) {
        let previous = std::mem::replace(&mut lock_unpoisoned(&self.options).content_capture, options);
        drop(previous);
    }

    /// Internal ActivityThread/Context boundary to the same process Root Runtime owner.
    /// Returning its C operation table does not construct or copy StrictMode policy state.
    pub fn strict_mode_vm_operations(&self) -> binder::Result<StrictModeVmOperations> {
        self.strict_mode_vm_operations.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_STATE,
            Some("Native Context construction omitted its Root StrictMode operations")))
    }
    /// Completes the early Context's ApplicationContentResolver constructor wiring with
    /// ActivityThread's original provider authorities. No provider is acquired here.
    pub fn bind_content_resolver(&self, resolver: crate::native_content_runtime::NativeContentResolver)
        -> Result<(), String> {
        let mut field = lock_unpoisoned(&self.content_resolver);
        if field.is_some() { return Err("ContextImpl ContentResolver was already constructed".into()); }
        *field = Some(resolver);
        Ok(())
    }
    /// Original getContentResolver: returns this Context's existing reference, without
    /// constructing another resolver or looking up a provider. An early Native construction
    /// envelope is not a completed ContextImpl and cannot manufacture a resolver on access.
    pub fn content_resolver(&self) -> Result<crate::native_content_runtime::NativeContentResolver, String> {
        lock_unpoisoned(&self.content_resolver).clone()
            .ok_or_else(|| "Native ContextImpl ContentResolver constructor is unfinished for this Context".into())
    }
    /// Original getAttributionSource().getToken for this Context's admitted unchained forms.
    /// Derived Contexts select the same shared default identity; clones retain this field.
    pub fn attribution_source_token(&self) -> binder::SpIBinder {
        self.attribution_token.clone()
    }
    /// Readout of this ContextImpl's actual immutable mAttributionSource, including
    /// the canonical token/renounced/next fields when attached by its real constructor.
    /// The admitted legacy unchained constructor remains separate; this getter does
    /// no lookup, registration, identity change or new default-token acquisition.
    pub fn attribution_source(&self)
        -> Result<framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState, CallbackFailure> {
        self.attribution_source_object().map(|source| source.to_wire())
    }
    /// Same original State object for an in-platform consumer. Local aliases and
    /// next links keep their identity; only an actual wire/Parcelable projection copies fields.
    pub fn attribution_source_object(&self)
        -> Result<Arc<crate::native_attribution_source_client::StateObject>, CallbackFailure> {
        let resolver = lock_unpoisoned(&self.content_resolver).clone().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "ContextImpl attribution constructor fields are not attached")))?;
        let attribution = resolver.attribution();
        #[cfg(target_os = "android")]
        if let Some(source) = &attribution.attribution_source {
            return Ok(source.clone());
        }
        Ok(crate::native_attribution_source_client::StateObject::new(
            attribution.calling_pid, attribution.calling_uid as i32,
            Some(attribution.calling_package.clone()), self.attribution_tag.clone(),
            Some(self.attribution_token.clone()), None, Vec::new()))
    }
    /// ContextImpl.getAttributionTag, preserving null separately from an empty tag.
    pub fn attribution_tag(&self) -> Option<&str> { self.attribution_tag.as_deref() }

    // ApplicationContentResolver is the last ContextImpl constructor field. Reuse the
    // original ActivityThread authorities, not the parent Context's resolver/cache identity.
    // None is retained only for early envelopes before the paired ActivityThread constructor.
    fn new_content_resolver_field(&self, tag: Option<&str>, op_package: Option<String>,
        context_user_id: i32, context_target_sdk: Option<i32>)
        -> Arc<Mutex<Option<crate::native_content_runtime::NativeContentResolver>>> {
        Self::content_resolver_field_from_parent(&self.content_resolver, tag, op_package,
            context_user_id, context_target_sdk, self.content_package_name_reader())
    }

    fn content_resolver_field_from_parent(
        parent: &Arc<Mutex<Option<crate::native_content_runtime::NativeContentResolver>>>,
        tag: Option<&str>, op_package: Option<String>,
        context_user_id: i32, context_target_sdk: Option<i32>,
        context_package_name: Arc<dyn Fn() -> String + Send + Sync>)
        -> Arc<Mutex<Option<crate::native_content_runtime::NativeContentResolver>>> {
        // An early Native LoadedApk envelope has no ApplicationInfo yet and is not
        // a completed ContextImpl. Never substitute its container's target SDK.
        let resolver = context_target_sdk.and_then(|target| lock_unpoisoned(parent).as_ref().map(|original| {
            let mut attribution = original.attribution().clone();
            attribution.attribution_tag = tag.map(str::to_owned);
            if let Some(package) = op_package { attribution.calling_package = package; }
            original.for_attribution(attribution, context_user_id, target, context_package_name)
        }));
        Arc::new(Mutex::new(resolver))
    }

    /// Context.createAttributionContext -> createContext(ContextParams.Builder(mParams)).
    /// Current ContextParams have no next source/renounced permissions; the default token
    /// remains the shared AttributionSource owner's token, not a Context-local Binder.
    pub fn create_attribution_context(&self, tag: Option<&str>)
        -> Result<Self, native_handler_runtime::CallbackFailure> {
        let context = Self::from_fields(NativeApplicationContextFields {
            system_ui_anchor: None,
            escaped_window_root: None,
            base_package_name: Arc::new(Mutex::new(lock_unpoisoned(&self.base_package_name).clone())),
            strict_mode_vm_operations: self.strict_mode_vm_operations,
            attribution_tag: tag.map(str::to_owned),
            attribution_token: crate::native_attribution_source_client::default_token(),
            visual: Arc::new(Mutex::new(lock_unpoisoned(&self.visual).attribution_derived())),
            options: Arc::new(Mutex::new(lock_unpoisoned(&self.options).clone())),
            autofill_client: Arc::new(Mutex::new(None)),
            inner: Arc::clone(&self.inner),
            storage_kind: self.storage_kind,
            context_flags: self.context_flags,
            user_id: self.user_id,
            user_handle_id: self.user_handle_id,
            services: Arc::new(ContextServiceCache::default()),
            outer_context: Arc::new(Mutex::new(None)),
            system_resources: Arc::new(Mutex::new(lock_unpoisoned(&self.system_resources).clone())),
            content_resolver: Arc::new(Mutex::new(None)),
            shared_preferences_paths: Arc::new(Mutex::new(std::collections::HashMap::new())),
            directories: Arc::new(parking_lot::ReentrantMutex::new(std::cell::RefCell::new(ContextDirectories::default()))),
        });
        // ApplicationContentResolver is the final constructor field. It gets new resolver
        // state, but reuses this ActivityThread's provider/death/scheduler authorities.
        let original = lock_unpoisoned(&self.content_resolver).clone().ok_or_else(||
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "ContextImpl ApplicationContentResolver constructor authorities are not attached")))?;
        let mut attribution = original.attribution().clone();
        attribution.attribution_tag = tag.map(str::to_owned);
        let resolver = original.for_attribution(attribution, context.user_handle_id,
            context.application_target_sdk().map_err(context_failure::boundary)?,
            context.content_package_name_reader());
        *lock_unpoisoned(&context.content_resolver) = Some(resolver);
        Ok(context)
    }
    /// Completes this process's early Context envelope with ActivityThread's original H.
    /// Called only by the paired ActivityThread constructor before publishing/attaching it.
    pub fn attach_main_thread_handler(&self, handler: &native_handler_runtime::Handler) {
        let mut slot = lock_unpoisoned(&self.inner.main_thread_handler);
        if let Some(existing) = slot.as_ref() {
            assert!(existing.is_same_handler(handler), "Context cannot move to another ActivityThread H");
        } else { *slot = Some(handler.clone()); }
    }

    /// Original mMainThread's allocating object identity, paired with its H by
    /// the two real ActivityThread constructors before Context publication.
    pub fn attach_activity_thread_owner(&self, owner: &Arc<dyn std::any::Any + Send + Sync>) {
        let mut slot = lock_unpoisoned(&self.inner.main_thread_owner);
        if let Some(existing) = slot.as_ref().and_then(std::sync::Weak::upgrade) {
            assert!(std::ptr::eq(Arc::as_ptr(&existing) as *const (), Arc::as_ptr(owner) as *const ()),
                "Context cannot change its original ActivityThread");
        } else { *slot = Some(Arc::downgrade(owner)); }
    }
    /// Paired with the same original H/owner before Context publication.
    pub fn attach_activity_thread_context(&self,owner:std::sync::Weak<dyn ActivityThreadContext>){
        let mut slot=lock_unpoisoned(&self.inner.main_thread_context);
        if let Some(prior)=slot.as_ref(){assert!(std::sync::Weak::ptr_eq(prior,&owner),
            "Context cannot change its original ActivityThread typed fields");}
        else{*slot=Some(owner);}
    }
    fn activity_thread_context(&self)->Result<Arc<dyn ActivityThreadContext>,CallbackFailure>{
        lock_unpoisoned(&self.inner.main_thread_context).as_ref().and_then(std::sync::Weak::upgrade)
            .ok_or_else(||context_failure::boundary("same ContextImpl.mMainThread typed fields are not attached"))
    }

    /// The actual ActivityThread owns the resource-only LoadedApk cache for this process.
    /// Its strong dispatcher remains resident; Context's reverse edge is weak.
    pub fn attach_resource_context_authority(
        &self, authority: &Arc<dyn ResourceApplicationContextAuthority>) {
        let mut slot = lock_unpoisoned(&self.inner.resource_context_authority);
        assert!(slot.is_none(), "Context cannot attach two ActivityThread resource owners");
        *slot = Some(Arc::downgrade(authority));
    }

    /// The original selected ActivityThread.getHandler, not a global/current-thread lookup.
    pub fn main_thread_handler(&self) -> binder::Result<native_handler_runtime::Handler> {
        lock_unpoisoned(&self.inner.main_thread_handler).clone().ok_or_else(||
            binder::Status::new_exception_str(binder::ExceptionCode::ILLEGAL_STATE,
                Some("Native Context construction has not attached its ActivityThread H")))
    }

    /// ContextImpl.getDisplay checks its original visual Context kind before
    /// evaluating the same getDisplayNoVerify getter.
    pub fn get_display(&self) -> Result<Option<native_display_client::Display>, CallbackFailure> {
        if !matches!(lock_unpoisoned(&self.visual).kind, 1..=4) {
            return Err(native_throwable_sdk::unsupported_operation_message(Some(
                &concat!("Tried to obtain display from a Context not associated with one. ",
                    "Only visual Contexts (such as Activity or one created with ",
                    "Context#createWindowContext) or ones created with ",
                    "Context#createDisplayContext are associated with displays. Other types of ",
                    "Contexts are typically related to background entities and may return an ",
                    "arbitrary display.").to_utf16_vec())));
        }
        self.get_display_no_verify().map_err(context_failure::boundary)
    }

    /// ContextImpl.getDisplayNoVerify returns an assigned Display without re-querying Global.
    /// The original fallback is queried on every call; a null result is not cached as display 0.
    pub fn get_display_no_verify(&self) -> Result<Option<native_display_client::Display>, String> {
        let display = lock_unpoisoned(&self.visual).display.clone();
        if display.is_some() { return Ok(display); }
        crate::native_resources_manager::get_adjusted_display_diagnostic(0, self.display_resources()?)
    }

    // Retain the same Resources parent; do not snapshot its current ResourcesImpl/configuration.
    pub(crate) fn display_resources(&self)
        -> Result<Option<crate::native_system_resources::DisplayResources>, String> {
        Ok(self.resources_field().as_ref().map(crate::native_system_resources::DisplayResources::retain))
    }

    fn set_display(&self, display: Option<native_display_client::Display>) -> Result<(), CallbackFailure> {
        let previous = std::mem::replace(&mut lock_unpoisoned(&self.visual).display, display.clone());
        drop(previous);
        if let Some(display) = display {
            self.update_device_id_if_changed(display.id())?;
        }
        Ok(())
    }

    /// Original typed getSystemService(VirtualDeviceManager), using this Context's same
    /// CachedServiceFetcher. The caller may retain the returned same manager allocation.
    pub fn virtual_device_manager(&self)
        -> Result<Option<Arc<NativeContextVirtualDeviceManager>>, CallbackFailure> {
        self.services.virtual_device(self)
    }

    fn update_device_id_if_changed(&self, display_id: i32) -> Result<(), CallbackFailure> {
        if lock_unpoisoned(&self.visual).device.explicit { return Ok(()); }
        let Some(manager) = self.services.virtual_device(self)? else { return Ok(()); };
        let device_id = manager.get_device_id_for_display_id(display_id)?;
        let notification = {
            let mut visual = lock_unpoisoned(&self.visual);
            if visual.device.id == device_id { return Ok(()); }
            visual.device.id = device_id;
            visual.device.notifications()
        };
        notification(device_id)
    }

    /// Original default-id fallback only after a successful, actually null display query.
    pub fn get_display_id(&self) -> Result<i32, String> {
        Ok(self.get_display_no_verify()?.map_or(0, |display| display.id()))
    }

    /// Original ContextImpl.getAssociatedDisplayId preserves INVALID_DISPLAY on NON_UI.
    pub(crate) fn associated_display_id(&self) -> Result<i32, CallbackFailure> {
        let associated = matches!(lock_unpoisoned(&self.visual).kind, 1..=4);
        if associated { self.get_display_id().map_err(context_failure::boundary) }
        else { Ok(-1) }
    }

    /// ContextImpl.updateDisplay obtains the adjusted Display before committing mDisplay;
    /// an actually null result stays null. Only a NON_UI context changes to DISPLAY_CONTEXT.
    /// Existing UI/activity/window kinds are not inferred or replaced by this operation.
    pub fn update_display(&self, display_id: i32) -> Result<(), CallbackFailure> {
        let display = crate::native_resources_manager::get_adjusted_display_diagnostic(
            display_id, self.display_resources().map_err(context_failure::boundary)?)
            .map_err(context_failure::boundary)?;
        self.set_display(display)?;
        let mut visual = lock_unpoisoned(&self.visual);
        if visual.kind == 0 { visual.kind = 1; }
        Ok(())
    }

    /// ContextImpl.setTheme: commit the ID under mSync before creating/applying the Theme.
    /// A failed initialization leaves the ID (and any already-created Theme) committed.
    pub fn set_theme(&self, resource_id: u32) -> Result<(), CallbackFailure> {
        let monitor = self.directories.lock();
        {
            let mut state = monitor.borrow_mut();
            if state.theme_resource == resource_id { return Ok(()); }
            state.theme_resource = resource_id;
        }
        if monitor.borrow().theme.is_none() {
            // initializeTheme dereferences the actual mResources only after the ID write.
            // A true null throws at this point; it is not a request for system Resources.
            let resources = self.resources_field().ok_or_else(context_failure::null_pointer)?;
            let theme = resources.new_theme()?;
            monitor.borrow_mut().theme = Some(theme);
        }
        let (theme, id) = {
            let state = monitor.borrow();
            (state.theme.as_ref().unwrap().clone(), state.theme_resource)
        };
        theme.apply_style(id, true)
    }

    /// Reads this ContextImpl's same Theme identity before ConfigurationController enters the
    /// ResourcesManager monitor. SystemServer has already selected both system themes here.
    pub fn initialized_theme(&self) -> Option<native_system_resources_client::Theme> {
        self.directories.lock().borrow().theme.clone()
    }

    /// Original ContextImpl.getThemeResId reads mThemeResource under mSync.
    /// It does not initialize/select a theme when called on its own.
    pub fn theme_resource_id(&self) -> u32 {
        self.directories.lock().borrow().theme_resource
    }

    /// Original inflater fetcher over this exact Context's service cache. `outer` is the
    /// allocating Activity's same constructor-issued facet at setOuterContext/attach, not a
    /// newly constructed Activity. The fetcher retains no foreign APP component.
    /// # Safety
    /// Invoke on the actual outer Context/component's serialized owner. Keep that same
    /// component/image and its factory roots live through the service-cache call.
    pub unsafe fn layout_inflater_for_outer(&self,
        outer: Arc<dyn crate::native_view::ViewContext>)
        -> Result<Arc<crate::native_layout_inflater::LayoutInflater>, CallbackFailure> {
        self.services.layout_inflater(|| Ok(outer))
    }

    /// ContextWrapper.getSystemService delegates to this same Context cache;
    /// its PhoneLayoutInflater constructor receives the actual mOuterContext.
    /// Application's inherited Context operations use this attached base, while
    /// the inflater's outward context identity remains the published Application.
    /// # Safety
    /// Invoke on this original Application's constructor/inflation owner.
    pub unsafe fn application_layout_inflater(self: &Arc<Self>)
        -> Result<Arc<crate::native_layout_inflater::LayoutInflater>, CallbackFailure> {
        let outer = lock_unpoisoned(&self.outer_context).clone();
        let outer_application = match outer {
            Some(OuterContext::Application(application)) => Some(application),
            None => None,
            _ => return Err(context_failure::boundary(
                "Context cached inflater's non-Application outer facet is not paired by this getter")),
        };
        self.services.layout_inflater(|| {
            let context = match outer_application {
                Some(application) => {
                    // SDK Context handles can share this cache while using a different Arc.
                    // The published Application owns the allocation the cache borrows.
                    let base = application.inherited_base_context()?.context_reference();
                    let original = Self::retain_api_reference(base.as_reference())?;
                    if !Arc::ptr_eq(&self.services, &original.services) {
                        return Err(context_failure::boundary("Application inflater cache has another Context owner"));
                    }
                    original
                }
                None => self.clone(),
            };
            Ok(Arc::new(ContextInflationProjection {
                context: Arc::downgrade(&context), outer_application, _constructor_anchor: None,
            }))
        })
    }

    /// Original WindowManager CachedServiceFetcher. Context and outward parent leases stay
    /// in their actual owners; construction performs no Binder service or display lookup.
    pub fn window_manager(self: &Arc<Self>)
        -> Result<crate::native_window_manager_impl::WindowManagerReference, CallbackFailure> {
        if self.escaped_window_root.is_some() {
            let outer = lock_unpoisoned(&self.outer_context).clone();
            if let Some(OuterContext::Window(window)) = outer {
                return window.upgrade().ok_or_else(||
                    context_failure::boundary("retained WindowContext lost its allocating facet"))?
                    .window_manager_reference();
            }
        }
        // SystemUiContext handles share one cache. Its manager keeps a weak
        // reference to the original Context across successive Dialog lifetimes.
        let context: Arc<dyn crate::native_window_manager_impl::WindowManagerContext> =
            self.system_ui_anchor.as_ref().unwrap_or(self).clone();
        self.services.window_manager(&context).reference_from_context_service(context)
    }

    /// ContextImpl.getTheme on its original mSync and same Resources.Theme. Theme creation
    /// is committed before applyStyle; a failed apply is not rolled back or silently retried.
    pub fn get_theme(&self) -> Result<native_system_resources_client::Theme, String> {
        self.get_theme_impl().map_err(|failure| match failure {
            context_failure::OperationFailure::Original(failure) => failure.to_string(),
            context_failure::OperationFailure::Boundary(message) => message,
        })
    }

    /// Same original implementation for typed Context/Activity consumers. The legacy
    /// String reader above remains a lossy boundary; this is not another Theme factory.
    pub fn get_theme_classified(&self)
        -> Result<native_system_resources_client::Theme, CallbackFailure> {
        self.get_theme_impl().map_err(context_failure::OperationFailure::into_callback_failure)
    }

    fn get_theme_impl(&self)
        -> Result<native_system_resources_client::Theme, context_failure::OperationFailure> {
        let monitor = self.directories.lock();
        if let Some(theme) = monitor.borrow().theme.as_ref() { return Ok(theme.clone()); }
        let target = self.application_target_sdk()?;
        let selected = native_system_resources_client::select_system_theme(
            monitor.borrow().theme_resource, target, resource_ids::THEME,
            resource_ids::THEME_HOLO, resource_ids::THEME_DEVICEDEFAULT,
            resource_ids::THEME_DEVICEDEFAULT_LIGHT_DARKACTIONBAR);
        monitor.borrow_mut().theme_resource = selected;
        // initializeTheme's first Resources dereference is after default theme selection
        // and its field write, while the same original mSync remains held.
        let resources = self.resources_field().ok_or_else(context_failure::null_pointer)?;
        let theme = resources.new_theme()?;
        monitor.borrow_mut().theme = Some(theme.clone());
        theme.apply_style(selected, true)?;
        Ok(theme)
    }

    /// ContextImpl.getTheme followed by Context.obtainStyledAttributes(resId, attrs). The
    /// package's same Resources/Theme is retained in its ContextImpl, not a parallel cache.
    pub fn obtain_styled_attributes_style(&self, style: u32,
        attributes: &[u32]) -> Result<ContextTypedArray, CallbackFailure> {
        (|| -> Result<_, context_failure::OperationFailure> {
        let monitor = self.directories.lock();
        if monitor.borrow().theme.is_none() {
            let target = self.application_target_sdk()?;
            let selected = match target {
                ..=10 => resource_ids::THEME,
                11..=13 => resource_ids::THEME_HOLO,
                14..=23 => resource_ids::THEME_DEVICEDEFAULT,
                _ => resource_ids::THEME_DEVICEDEFAULT_LIGHT_DARKACTIONBAR,
            };
            let theme = match self.system_resource_source()? {
                ContextResources::System(_) => native_system_resources_client::Theme::for_system()?,
                ContextResources::Package(resources) => resources.new_theme()?,
            };
            let selected = if monitor.borrow().theme_resource == 0 {
                selected
            } else { monitor.borrow().theme_resource };
            monitor.borrow_mut().theme_resource = selected;
            monitor.borrow_mut().theme = Some(theme.clone());
            theme.apply_style(selected, true)?;
        }
        let theme = monitor.borrow().theme.as_ref().expect("Theme initialized").clone();
        drop(monitor);
        Ok(theme.obtain_styled_attributes_null(attributes, 0, style)?)
        })().map_err(context_failure::OperationFailure::into_callback_failure)
    }

    /// Context.obtainStyledAttributes(null, attrs, defStyleAttr, defStyleRes) on this Context's
    /// already-initialized Theme. The SystemServer Context has applied its explicit system
    /// theme before WMS is constructed; an uninitialized other Context remains an explicit
    /// getTheme default-selection dependency rather than substituting an unthemed resource.
    pub fn obtain_styled_attributes_null(&self, attributes: &[u32], def_style_attribute: u32,
        def_style_resource: u32) -> Result<ContextTypedArray, String> {
        let theme = self.directories.lock().borrow().theme.clone()
            .ok_or_else(|| "ContextImpl.getTheme default selection is not initialized".to_owned())?;
        theme.obtain_styled_attributes_null(attributes, def_style_attribute, def_style_resource)
    }

    /// Original Context.obtainStyledAttributes(attrs,array): SAME getTheme then XML parser.
    pub fn obtain_styled_attributes_xml_original(&self,
        parser:&mut native_system_resources_client::XmlResourceParser,attributes:&[u32])
        ->Result<ContextTypedArray,CallbackFailure>{
        self.get_theme_classified()?.obtain_styled_attributes_xml_classified(parser,attributes,0,0)
    }

    /// Context Theme.obtainStyledAttributes on this Context's same live System XML parser.
    pub fn obtain_styled_attributes_xml(&self,
        parser: &mut native_system_resources_client::XmlResourceParser, attributes: &[u32],
        def_style_attribute: u32, def_style_resource: u32) -> Result<ContextTypedArray, String> {
        let theme = self.directories.lock().borrow().theme.clone()
            .ok_or_else(|| "ContextImpl.getTheme default selection is not initialized".to_owned())?;
        theme.obtain_styled_attributes_xml(parser, attributes, def_style_attribute,
            def_style_resource)
    }

    /// An owned C reference to this same ContextImpl. Only this allocating module interprets
    /// the payload; Framework owners can retain it without importing Context implementation.
    pub fn native_reference(&self) -> native_application_abi::Reference {
        self.shared_native_reference().into_reference()
    }

    pub(crate) fn shared_native_reference(&self) -> native_application_abi::SharedReference {
        Arc::new(self.clone()).shared_context_reference()
    }

    fn shared_context_reference(self: Arc<Self>) -> native_application_abi::SharedReference {
        unsafe { native_application_abi::SharedReference::from_owned(
            native_application_abi::Reference::from_class_parts(
                Arc::into_raw(self).cast(),
                retain_context_reference, release_context_reference, CONTEXT_REFERENCE_REFERENCE_CLASS.identity()),
        ) }
    }

    /// Same-platform constructor consumer retains this exact allocating Context
    /// reference, rather than creating a temporary clone for a cached weak facade.
    /// # Safety
    /// reference is a live original Context SDK result through the synchronous call.
    pub unsafe fn retain_api_reference(reference: &native_application_abi::Reference)
        -> Result<Arc<Self>, CallbackFailure> {
        if reference.as_ptr().is_null() { return Err(context_failure::null_pointer()); }
        if !reference.has_class(CONTEXT_REFERENCE_REFERENCE_CLASS.identity()) {
            return Err(context_failure::boundary("Context constructor reference has another allocating issuer"));
        }
        retain_context_reference(reference.as_ptr());
        Ok(Arc::from_raw(reference.as_ptr().cast()))
    }

    /// Same allocating ContextImpl callbacks, with the actual WindowContext
    /// root alongside them for an escaping WindowContext value. No opaque
    /// payload is reinterpreted and no class/manager state is copied.
    pub fn for_window_context_attach(&self, outer: native_application_abi::SharedReference)
        -> native_application_abi::Context {
        let mut view = self.clone();
        view.escaped_window_root = Some(outer);
        view.for_application_attach()
    }

    /// A resident manager's inward reference to this same ContextImpl. All
    /// Context fields, caches, Resources and the weak mOuterContext slot remain
    /// shared with this handle. Only the outward WindowContext source lease is
    /// omitted: the SDK facade/accepted work retains that lease separately,
    /// before installing this view in an inward manager member.
    pub fn inward_manager_context(&self) -> Self {
        if self.escaped_window_root.is_none() {
            return self.clone();
        }
        let mut view = self.clone();
        let outward = view.escaped_window_root.take();
        drop(outward);
        view
    }

    /// Application.attach retains this ContextImpl and its existing shared LoadedApk data/
    /// Application-reference view. Code-image retention stays in ProcessLoadedPackage and the
    /// Framework adapter; no second metadata/cache state or foreign Rust layout is introduced.
    pub fn for_application_attach(&self) -> native_application_abi::Context {
        use native_application_abi::{Context, ContextParts};
        use std::ffi::c_void;
        // These original public framework calls catch only RemoteException and use
        // rethrowFromSystemServer. Local Throwables keep their original object/readout.
        fn application_framework_failure(status: binder::Status) -> CallbackFailure {
            let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
                native_binder_death::remote_exception::rethrow_from_system_server(status)
            } else { status };
            native_binder_death::failure::status_to_callback_failure(status)
        }
        unsafe fn emit_provider_info(output: *mut c_void,
            emit: native_application_abi::ProviderInfoReceiver,
            info: Option<crate::native_package_client::ProviderComponent>) {
            if let Some(info) = info {
                let metadata: Vec<native_application_abi::ProviderMetaData> = info.metadata.iter()
                    .map(|entry| native_application_abi::ProviderMetaData {
                        name: entry.name.as_ptr(), name_len: entry.name.len(), kind: entry.kind,
                        text: entry.text.as_ptr(), text_len: entry.text.len(), bits: entry.bits,
                    }).collect();
                let view = native_application_abi::ProviderInfo {
                    package: info.packageName.as_ptr(), package_len: info.packageName.len(),
                    class: info.className.as_ptr(), class_len: info.className.len(),
                    enabled: info.enabled,
                    metadata: metadata.as_ptr(), metadata_len: metadata.len(),
                };
                emit(output, &view);
            }
        }
        unsafe extern "C" fn retain_loaded(data: *const c_void) {
            Arc::increment_strong_count(data.cast::<NativeApplicationContextInner>());
        }
        unsafe extern "C" fn release_loaded(data: *const c_void) {
            drop(Arc::from_raw(data.cast::<NativeApplicationContextInner>()));
        }
        unsafe extern "C" fn loaded_apk(data: *const c_void) -> Reference {
            let context = &*data.cast::<NativeApplicationContext>();
            unsafe { Reference::from_raw_parts( Arc::into_raw(context.inner.clone()).cast(),
                retain_loaded, release_loaded ) }
        }
        unsafe extern "C" fn xml(data: *const c_void, id: u32, error: *mut c_void,
            receive: native_application_abi::ErrorReceiver) -> *mut c_void {
            match (*data.cast::<NativeApplicationContext>()).context_xml(id) {
                Ok(parser) => parser.into_raw(),
                Err(message) => {
                    receive(error, message.as_ptr(), message.len());
                    std::ptr::null_mut()
                }
            }
        }
        unsafe extern "C" fn boolean(data: *const c_void, id: u32, output: *mut bool,
            error: *mut c_void, receive: native_application_abi::ErrorReceiver) -> i32 {
            use native_system_resources_client::ResourceReadError;
            let result = (*data.cast::<NativeApplicationContext>()).system_resource_source()
                .map_err(|message| ResourceReadError { original: None, not_found: false, message })
                .and_then(|source| match source {
                    ContextResources::System(_) => native_system_resources_client::system_boolean_classified(id),
                    ContextResources::Package(value) => value.boolean_classified(id),
                });
            match result {
                Ok(value) => { *output = value; 0 }
                Err(cause) => { receive(error, cause.message.as_ptr(), cause.message.len());
                    if cause.not_found { 1 } else { 2 } }
            }
        }
        unsafe extern "C" fn named_identifier(data: *const c_void, name: *const std::ffi::c_char,
            kind: *const std::ffi::c_char, package: *const std::ffi::c_char, output: *mut u32,
            error: *mut c_void, receive: native_application_abi::ErrorReceiver) -> i32 {
            let result = (|| {
                let text = |value| std::ffi::CStr::from_ptr(value).to_str().map_err(|e| e.to_string());
                let (name, kind, package) = (text(name)?, text(kind)?, text(package)?);
                match (*data.cast::<NativeApplicationContext>()).system_resource_source()? {
                    ContextResources::System(_) => native_system_resources_client::system_named_identifier(name, kind, package),
                    ContextResources::Package(value) => value.named_identifier(name, kind, package),
                }
            })();
            match result {
                Ok(value) => { *output = value; 0 }
                Err(cause) => { receive(error, cause.as_ptr(), cause.len()); 2 }
            }
        }
        unsafe extern "C" fn process_profile_type(data: *const c_void, output: *mut c_void,
            emit: native_application_abi::ErrorReceiver, error: *mut *mut c_void) -> i32 {
            let result = (|| {
                let manager = (*data.cast::<NativeApplicationContext>()).user_manager()
                    .map_err(native_binder_death::failure::status_to_callback_failure)?
                    .ok_or_else(context_failure::null_pointer)?;
                manager.process_profile_type().map_err(native_binder_death::failure::status_to_callback_failure)
            })();
            match result {
                Ok(value) => { if let Some(value) = value { emit(output, value.as_ptr(), value.len()); } 0 }
                Err(cause) => { error.write(cause.into_owned_handle()); 2 }
            }
        }
        unsafe extern "C" fn has_system_feature(data: *const c_void, name: *const std::ffi::c_char,
            version: i32, output: *mut bool, error: *mut *mut c_void) -> i32 {
            let result = (|| {
                let name = if name.is_null() { None } else {
                    Some(std::ffi::CStr::from_ptr(name).to_str().map_err(CallbackFailure::new)?)
                };
                let manager = (*data.cast::<NativeApplicationContext>()).package_manager()
                    .map_err(native_binder_death::failure::status_to_callback_failure)?
                    .ok_or_else(context_failure::null_pointer)?;
                manager.has_system_feature(name, version).map_err(native_binder_death::failure::status_to_callback_failure)
            })();
            match result {
                Ok(value) => { *output = value; 0 }
                Err(cause) => { error.write(cause.into_owned_handle()); 2 }
            }
        }
        unsafe extern "C" fn enforce_permission(data: *const c_void, permission: *const std::ffi::c_char,
            message: *const std::ffi::c_char, error: *mut *mut c_void) -> i32 {
            let result = (|| {
                let text = |value| std::ffi::CStr::from_ptr(value).to_str().map_err(CallbackFailure::new);
                (*data.cast::<NativeApplicationContext>()).enforce_calling_or_self_permission(
                    text(permission)?, if message.is_null() { None } else { Some(text(message)?) })
                    .map_err(native_binder_death::failure::status_to_callback_failure)
            })();
            match result { Ok(()) => 0, Err(cause) => { error.write(cause.into_owned_handle()); 2 } }
        }
        unsafe extern "C" fn subscription_manager(data: *const c_void, output: *mut c_void,
            emit: native_application_abi::ReferenceReceiver, error: *mut c_void,
            receive: native_application_abi::ErrorReceiver) -> i32 {
            let context = &*data.cast::<NativeApplicationContext>();
            match context.services.subscription(context) {
                Ok(value) => { if let Some(value) = value { emit(output, value); } 0 }
                Err(cause) => { let cause = cause.to_string(); receive(error, cause.as_ptr(), cause.len()); 2 }
            }
        }
        unsafe extern "C" fn accessibility_manager(data: *const c_void, output: *mut c_void,
            emit: native_application_abi::ReferenceReceiver, error: *mut *mut c_void) -> i32 {
            match (*data.cast::<NativeApplicationContext>()).accessibility_manager() {
                Ok(value) => { if let Some(value) = value { emit(output, value.into_reference()); } 0 }
                Err(cause) => { error.write(native_binder_death::failure::status_to_callback_failure(cause).into_owned_handle()); 2 }
            }
        }
        unsafe extern "C" fn telephony_capability(data: *const c_void, kind: u32, output: *mut bool,
            error: *mut *mut c_void) -> i32 {
            let context = &*data.cast::<NativeApplicationContext>();
            let result = context.services.telephony(context).map_err(native_binder_death::failure::status_to_callback_failure)
                .and_then(|manager| manager.ok_or_else(context_failure::null_pointer))
                .and_then(|manager| manager.capability(kind));
            match result {
                Ok(value) => { *output = value; 0 }
                Err(cause) => { error.write(cause.into_owned_handle()); 2 }
            }
        }
        unsafe extern "C" fn is_restricted_profile(data: *const c_void, user: i32, output: *mut bool,
            error: *mut *mut c_void) -> i32 {
            let result = (*data.cast::<NativeApplicationContext>()).user_manager()
                .map_err(native_binder_death::failure::status_to_callback_failure)
                .and_then(|manager| manager.ok_or_else(context_failure::null_pointer))
                .and_then(|manager| manager.is_restricted_profile(user).map_err(application_framework_failure));
            match result {
                Ok(value) => { *output = value; 0 }
                Err(cause) => { error.write(cause.into_owned_handle()); 2 }
            }
        }
        unsafe extern "C" fn managed_subscriptions_policy(data: *const c_void, output: *mut i32,
            error: *mut *mut c_void) -> i32 {
            let context = &*data.cast::<NativeApplicationContext>();
            match context.services.managed_subscriptions_policy(context) {
                Ok(value) => { *output = value; 0 }
                Err(cause) => { error.write(application_framework_failure(cause).into_owned_handle()); 2 }
            }
        }
        unsafe extern "C" fn string(data: *const c_void, id: u32, output: *mut c_void,
            emit: native_application_abi::ErrorReceiver, error: *mut c_void,
            receive: native_application_abi::ErrorReceiver) -> i32 {
            use native_system_resources_client::ResourceReadError;
            let result = (*data.cast::<NativeApplicationContext>()).system_resource_source()
                .map_err(|message| ResourceReadError { original: None, not_found: false, message })
                .and_then(|source| match source {
                    ContextResources::System(_) => native_system_resources_client::system_string_classified(id),
                    ContextResources::Package(value) => value.string_classified(id),
                });
            match result {
                Ok(value) => { emit(output, value.as_ptr(), value.len()); 0 }
                Err(cause) => { receive(error, cause.message.as_ptr(), cause.message.len());
                    if cause.not_found { 1 } else { 2 } }
            }
        }
        unsafe extern "C" fn application_info_system_app(data: *const c_void,
            package: *const u8, length: usize, output: *mut i32, error: *mut *mut c_void) -> i32 {
            let result = (|| {
                let package = std::str::from_utf8_unchecked(std::slice::from_raw_parts(package, length));
                let manager = (*data.cast::<NativeApplicationContext>()).package_manager()
                    .map_err(native_binder_death::failure::status_to_callback_failure)?.ok_or_else(context_failure::null_pointer)?;
                manager.application_info_system_app(package).map_err(native_binder_death::failure::status_to_callback_failure)
            })();
            match result {
                Ok(value) => { *output = value.map_or(-1, i32::from); 0 }
                Err(cause) => { error.write(cause.into_owned_handle()); 2 }
            }
        }
        unsafe extern "C" fn signing_certificate(data: *const c_void, package: *const u8, package_len: usize,
            text: *const u8, text_len: usize, output: *mut bool, error: *mut *mut c_void) -> i32 {
            let text = std::str::from_utf8_unchecked(std::slice::from_raw_parts(text, text_len));
            let signature = match crate::native_package_client::NativePackageClient::parse_signature(text) {
                Ok(value) => value,
                Err(cause) => {
                    let invalid = cause.exception_code() == binder::ExceptionCode::ILLEGAL_ARGUMENT;
                    error.write(native_binder_death::failure::status_to_callback_failure(cause).into_owned_handle());
                    return if invalid { 3 } else { 2 };
                }
            };
            let result = (|| {
                let package = std::str::from_utf8_unchecked(std::slice::from_raw_parts(package, package_len));
                let manager = (*data.cast::<NativeApplicationContext>()).package_manager()
                    .map_err(native_binder_death::failure::status_to_callback_failure)?.ok_or_else(context_failure::null_pointer)?;
                manager.has_sha256_signing_certificate(package, &signature).map_err(application_framework_failure)
            })();
            match result {
                Ok(value) => { *output = value; 0 }
                Err(cause) => { error.write(cause.into_owned_handle()); 2 }
            }
        }
        unsafe extern "C" fn set_component_enabled_setting(data: *const c_void,
            package: *const u8, package_len: usize, class: *const u8, class_len: usize,
            new_state: i32, flags: i32, error: *mut *mut c_void) -> i32 {
            let result = (|| {
                let package = std::str::from_utf8_unchecked(std::slice::from_raw_parts(package, package_len));
                let class = std::str::from_utf8_unchecked(std::slice::from_raw_parts(class, class_len));
                let manager = (*data.cast::<NativeApplicationContext>()).package_manager()
                    .map_err(native_binder_death::failure::status_to_callback_failure)?.ok_or_else(context_failure::null_pointer)?;
                manager.set_component_enabled_setting(package, class, new_state, flags)
                    .map_err(application_framework_failure)
            })();
            match result {
                Ok(()) => 0,
                Err(cause) => { error.write(cause.into_owned_handle()); 2 }
            }
        }
        unsafe extern "C" fn health_permissions(data: *const c_void, output: *mut c_void,
            emit: native_application_abi::ErrorReceiver, error: *mut *mut c_void) -> i32 {
            unsafe extern "C" fn package_manager(data: *const c_void,
                callback: native_context_abi::PackageManagerResult, output: *mut c_void) {
                use crate::native_activity_thread_package_manager::native_activity_thread_application_package_manager;
                match (*data.cast::<NativeApplicationContext>()).application_context() {
                    Some(application) => native_activity_thread_application_package_manager(
                        application.as_owner_handle(), callback, output),
                    None => {
                        let status = binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                            Some("Application Context is null"));
                        callback(output, native_context_abi::PackageManagerRef::NULL,
                            native_context_abi::StatusRef::borrow(&status));
                    }
                }
            }
            match crate::native_health_connect::permissions(data, package_manager) {
                Ok(values) => { for value in values.iter() { emit(output, value.as_ptr(), value.len()); } 0 }
                Err(cause) => { error.write(native_binder_death::failure::status_to_callback_failure(cause).into_owned_handle()); 2 }
            }
        }
        unsafe extern "C" fn resolve_content_provider(data: *const c_void,
            authority: *const u8, authority_len: usize, flags: i64, output: *mut c_void,
            emit: native_application_abi::ProviderInfoReceiver, error: *mut c_void,
            receive: native_application_abi::ErrorReceiver) -> i32 {
            let result = (|| {
                let authority = std::str::from_utf8(std::slice::from_raw_parts(authority, authority_len))
                    .map_err(|e| e.to_string())?;
                let manager = (*data.cast::<NativeApplicationContext>()).package_manager()
                    .map_err(|e| e.to_string())?.ok_or_else(|| "Context PackageManager is null".to_owned())?;
                manager.resolve_content_provider(Some(authority), flags).map_err(|e| e.to_string())
            })();
            match result {
                Ok(info) => { emit_provider_info(output, emit, info); 0 }
                Err(cause) => { receive(error, cause.as_ptr(), cause.len()); 2 }
            }
        }
        unsafe extern "C" fn provider_info(data: *const c_void,
            package: *const u8, package_len: usize, class: *const u8, class_len: usize,
            flags: i64, output: *mut c_void, emit: native_application_abi::ProviderInfoReceiver,
            error: *mut c_void, receive: native_application_abi::ErrorReceiver) -> i32 {
            let result = (|| {
                let package = std::str::from_utf8(std::slice::from_raw_parts(package, package_len))
                    .map_err(|e| e.to_string())?;
                let class = std::str::from_utf8(std::slice::from_raw_parts(class, class_len))
                    .map_err(|e| e.to_string())?;
                let manager = (*data.cast::<NativeApplicationContext>()).package_manager()
                    .map_err(|e| e.to_string())?.ok_or_else(|| "Context PackageManager is null".to_owned())?;
                manager.provider_info(package, class, flags).map_err(|e| e.to_string())
            })();
            match result {
                Ok(info) => { emit_provider_info(output, emit, info); 0 }
                Err(cause) => { receive(error, cause.as_ptr(), cause.len()); 2 }
            }
        }
        unsafe extern "C" fn component_enabled_setting(data: *const c_void,
            package: *const u8, package_len: usize, class: *const u8, class_len: usize,
            output: *mut i32, error: *mut c_void,
            receive: native_application_abi::ErrorReceiver) -> i32 {
            let result = (|| {
                let package = std::str::from_utf8(std::slice::from_raw_parts(package, package_len))
                    .map_err(|e| e.to_string())?;
                let class = std::str::from_utf8(std::slice::from_raw_parts(class, class_len))
                    .map_err(|e| e.to_string())?;
                let manager = (*data.cast::<NativeApplicationContext>()).package_manager()
                    .map_err(|e| e.to_string())?.ok_or_else(|| "Context PackageManager is null".to_owned())?;
                manager.component_enabled_setting(package, class).map_err(|e| e.to_string())
            })();
            match result {
                Ok(value) => { *output = value; 0 }
                Err(cause) => { receive(error, cause.as_ptr(), cause.len()); 2 }
            }
        }
        unsafe extern "C" fn content_resolver(data: *const c_void, output: *mut c_void,
            emit: native_application_abi::ContentResolverReceiver, error: *mut *mut c_void) -> i32 {
            *error = std::ptr::null_mut();
            match (*data.cast::<NativeApplicationContext>()).content_resolver() {
                Ok(resolver) => {
                    emit(output, resolver.into_c_reference());
                    0
                }
                // This getter's existing unconstructed-resolver diagnostic is a Native
                // boundary, not an inferred AOSP business exception. Allocate its CF once
                // here; all SDK readers transport this same object without reclassification.
                Err(cause) => { *error = context_failure::boundary(cause).into_owned_handle(); 2 }
            }
        }
        unsafe extern "C" fn attribution_tag(data: *const c_void, output: *mut c_void,
            receive: native_application_abi::NullableStringReceiver) {
            let tag = (*data.cast::<NativeApplicationContext>()).attribution_tag();
            receive(output, tag.map_or(std::ptr::null(), |tag| tag.as_ptr()),
                tag.map_or(0, str::len), tag.is_some());
        }
        unsafe extern "C" fn create_attribution_context(data: *const c_void, tag: *const u8,
            length: usize, present: bool, output: *mut c_void,
            receive: native_application_abi::ContextReceiver) -> *mut c_void {
            let tag = if present { Some(std::str::from_utf8_unchecked(
                if length == 0 { &[] } else { std::slice::from_raw_parts(tag, length) })) }
                else { None };
            match (*data.cast::<NativeApplicationContext>()).create_attribution_context(tag) {
                Ok(context) => { receive(output, context.for_application_attach()); std::ptr::null_mut() }
                Err(failure) => failure.into_owned_handle(),
            }
        }
        unsafe extern "C" fn telephony_registry_manager(data: *const c_void, output: *mut c_void,
            receive: native_application_abi::ReferenceReceiver) -> *mut c_void {
            match (*data.cast::<NativeApplicationContext>()).telephony_registry_manager_reference() {
                Ok(manager) => { if let Some(manager) = manager { receive(output, manager); } std::ptr::null_mut() }
                Err(status) => native_binder_death::failure::status_to_callback_failure(status).into_owned_handle(),
            }
        }
        unsafe extern "C" fn op_package_name(data: *const c_void, output: *mut c_void,
            receive: native_application_abi::ErrorReceiver) -> *mut c_void {
            match (*data.cast::<NativeApplicationContext>()).op_package_name() {
                Ok(package) => { receive(output, package.as_ptr(), package.len()); std::ptr::null_mut() }
                Err(status) => native_binder_death::failure::status_to_callback_failure(status).into_owned_handle(),
            }
        }
        unsafe extern "C" fn package_name(data: *const c_void, output: *mut c_void,
            receive: native_application_abi::ErrorReceiver) {
            let package = (*data.cast::<NativeApplicationContext>()).package_name();
            receive(output, package.as_ptr(), package.len());
        }
        unsafe extern "C" fn user_id(data: *const c_void) -> i32 {
            (*data.cast::<NativeApplicationContext>()).registration_user_id()
        }
        unsafe extern "C" fn new_action_receiver(data: *const c_void,
            receiver_class_name: *const u8,
            class_len: usize, callback: native_application_abi::ReceiverCallback,
            receive: native_application_abi::RegisteredReceiverResult,
            output: *mut c_void) -> *mut c_void {
            let class = std::str::from_utf8_unchecked(if class_len == 0 { &[] } else {
                std::slice::from_raw_parts(receiver_class_name, class_len)
            });
            // The Application Context ABI owns `output` for the synchronous `receive`
            // callback; neither pointer is retained by the registrar.
            unsafe { (*data.cast::<NativeApplicationContext>()).new_action_receiver(
                class, callback, receive, output) }
        }
        unsafe extern "C" fn application_context(data: *const c_void, output: *mut c_void,
            receive: native_application_abi::ApplicationContextReceiver) {
            let result = (*data.cast::<NativeApplicationContext>()).application_context()
                .map(ApplicationContext::sdk_result);
            receive(output, result.as_ref().map_or(std::ptr::null(), std::ptr::from_ref));
        }
        unsafe extern "C" fn shared_preferences_named(data: *const c_void,
            name: *const u8, length: usize, failure: *mut *mut c_void) -> *mut c_void {
            failure.write(std::ptr::null_mut());
            let name = std::str::from_utf8_unchecked(if length == 0 { &[] } else {
                std::slice::from_raw_parts(name, length)
            });
            match (*data.cast::<NativeApplicationContext>()).get_shared_preferences_named(name) {
                Ok(preferences) => preferences.into_raw(),
                Err(error) => {
                    failure.write(error.into_owned_handle());
                    std::ptr::null_mut()
                }
            }
        }
        // The Application SDK table delegates to its attached ContextImpl, but
        // its View-constructor receiver remains the actual published Application.
        // Ordinary ContextImpl tables retain the same ContextImpl instead.
        // API: C:android.view.View#<init>(android.content.Context,android.util.AttributeSet)
        unsafe extern "C" fn constructor_context(data:*const c_void,output:*mut c_void)->*mut c_void{
            let result=(||{
                // This callback was issued only by this same Context allocator.
                retain_context_reference(data);
                let context=Arc::from_raw(data.cast::<NativeApplicationContext>());
                let outer_application=match lock_unpoisoned(&context.outer_context).clone(){
                    Some(OuterContext::Application(application))=>Some(application),_=>None,
                };
                let facet:Arc<dyn crate::native_view::ViewContext>=Arc::new(ContextInflationProjection{
                    context:Arc::downgrade(&context),outer_application,_constructor_anchor:Some(context.clone()),
                });
                let original=facet.retained_context()?;
                output.cast::<crate::native_view::object_abi::ConstructorContext>()
                    .write(crate::native_view::constructor_context::for_inflation(facet,original));
                Ok::<_,CallbackFailure>(())
            })();
            result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
        }
        let parts = ContextParts { object: self.shared_native_reference(), application_context, shared_preferences_named,
            loaded_apk, xml, boolean, named_identifier,
            process_profile_type, has_system_feature, enforce_permission, subscription_manager, accessibility_manager,
            telephony_capability, is_restricted_profile, managed_subscriptions_policy,
            string, application_info_system_app, signing_certificate, set_component_enabled_setting,
            health_permissions, resolve_content_provider, provider_info, component_enabled_setting,
            content_resolver, attribution_tag, create_attribution_context,
            telephony_registry_manager, op_package_name, package_name, user_id,
            new_action_receiver,
            sms_package_manager: context_sms_application::sms_package_manager,
            sms_role_manager: context_sms_application::sms_role_manager,
            sms_appops_manager: context_sms_application::sms_appops_manager,
            sms_telephony_manager: context_sms_application::sms_telephony_manager,
            boolean_classified: context_sms_application::boolean_classified,constructor_context };
        // Every operation above is implemented by this ContextImpl owner.
        unsafe { Context::from_owner_parts(parts) }
    }

    /// All current construction forms have a LoadedApk, including createSystemContext.
    /// A package with no Application returns null; it must not borrow the initial Application.
    pub fn application_context(&self) -> Option<ApplicationContext> { self.inner.application.get() }
    /// Projects this LoadedApk's actual Application to its same inherited Application base.
    /// The publication lease covers the allocating-owner projection; the returned SDK handle
    /// owns one additional reference to that base, not the derived APP's opaque payload.
    #[cfg(target_os = "android")]
    pub fn framework_application_base(&self)
        -> Result<Option<native_application_context_sdk::ApplicationReference>, CallbackFailure> {
        self.application_context().map(|application| {
            let actual = application.actual_application()?;
            Ok(actual.application_reference())
        }).transpose()
    }
    /// Narrow retained SystemServiceRegistry view over this exact Context instance.
    pub fn system_services_view(&self) -> native_service_context_client::ServiceContext {
        service_context::view(self)
    }

    pub fn text_classification_manager(&self)
        -> Option<system_service_registry::NativeContextTextClassificationManager> {
        self.services.text_classification(self)
    }
    pub fn text_classification_settings(&self)
        -> Result<Arc<crate::native_text_classification_constants::TextClassificationConstants>, CallbackFailure> {
        Ok(match self.text_classification_manager() {
            Some(manager) => manager.settings(),
            None => crate::native_text_classification_constants::TextClassificationConstants::default_settings(),
        })
    }
    pub fn autofill_manager(&self)
        -> Result<Option<crate::native_autofill_manager_reference::AutofillManagerReference>, CallbackFailure> {
        let context = self.outer_context_reference()?;
        self.services.autofill(self).map(|fields| fields.map(|fields| unsafe {
            crate::native_autofill_manager_reference::AutofillManagerReference::from_original(fields, context.clone())
        }))
    }

    /// Original Context-local TelecomManager fetcher, without eager Telecom service lookup.
    pub fn telecom_manager(&self) -> binder::Result<Option<NativeContextTelecomManager>> {
        self.services.telecom(self)
    }

    pub fn telephony_manager(&self) -> binder::Result<Option<NativeContextTelephonyManager>> {
        self.services.telephony(self)
    }
    /// Original ContextImpl CachedServiceFetcher for `DROPBOX_SERVICE`; each successful view
    /// retains the same cached manager and may outlive the query that obtained it.
    pub fn dropbox_manager(&self)
        -> Result<Option<NativeContextDropBoxManager>, native_handler_runtime::CallbackFailure> {
        self.services.dropbox(self)
    }
    /// Original CachedServiceFetcher instance reference, with a weak cache backedge.
    pub fn telephony_registry_manager_reference(&self)
        -> binder::Result<Option<native_application_abi::Reference>> {
        self.services.telephony_registry_manager(self)
    }

    /// Internal LoadedApk.makeApplicationInner reuse, distinct from getApplicationContext.
    pub fn cached_application(&self, package: &str) -> Option<ApplicationContext> {
        self.inner.application.cached(package)
    }

    /// # Safety
    /// Application has just attached and been registered in ActivityThread.mAllApplications.
    /// Only the process main-thread makeApplication path may publish it here.
    pub unsafe fn publish_loaded_application(&self, package: &str, application: *const std::ffi::c_void) {
        self.inner.application.set(package, application);
    }
    /// # Safety
    /// Original makeApplicationInner point after successful attach. The live Application
    /// reference is retained by the caller until mAllApplications publishes its process root.
    pub unsafe fn set_outer_application(&self, application: *const std::ffi::c_void) {
        let previous = std::mem::replace(&mut *lock_unpoisoned(&self.outer_context),
            ApplicationContext::from_pointer(application).map(OuterContext::Application));
        drop(previous);
    }

    /// Original Activity mOuterContext's inward same-object interface.
    pub fn outer_activity(&self)
        -> Option<std::sync::Weak<dyn crate::native_context_theme_wrapper::ActivityOuterContext>> {
        match &*lock_unpoisoned(&self.outer_context) {
            Some(OuterContext::Activity(activity)) => Some(activity.clone()),
            _ => None,
        }
    }

    /// Roots precisely mOuterContext for a registered, queued or escaped consumer.
    /// The field stores an inward component edge; no guard spans retain/final release.
    pub fn outer_context_reference(&self)
        -> Result<native_application_abi::Reference, CallbackFailure> {
        let outer = lock_unpoisoned(&self.outer_context).clone();
        self.reference_for_outer(outer)
    }
    fn reference_for_outer(&self, outer: Option<OuterContext>)
        -> Result<native_application_abi::Reference, CallbackFailure> {
        match outer {
            Some(OuterContext::Application(application)) => Ok(application.native_reference()),
            Some(OuterContext::Activity(activity)) => activity.upgrade()
                .ok_or_else(|| context_failure::boundary("released actual outer Activity"))?
                .retained_context(),
            Some(OuterContext::Service(service)) => service.upgrade()
                .ok_or_else(|| context_failure::boundary("released actual outer Service"))
                .map(|service| service.context_reference()),
            Some(OuterContext::Window(window)) => window.upgrade()
                .ok_or_else(|| context_failure::boundary("released actual outer WindowContext"))
                .map(|window| window.context_reference()),
            None => Ok(self.native_reference()),
        }
    }
    /// Original ContextImpl.setOuterContext(Activity) assignment. This is an inward
    /// weak component edge; registered/active consumers separately retain the real
    /// outer reference at their original call sites.
    pub fn set_outer_activity(&self,
        context: std::sync::Weak<dyn crate::native_context_theme_wrapper::ActivityOuterContext>) {
        let previous = std::mem::replace(&mut *lock_unpoisoned(&self.outer_context),
            Some(OuterContext::Activity(context)));
        drop(previous);
    }
    // Original ContextImpl.setOuterContext(Service). An inward weak member folds
    // the base -> Service -> base cycle; registrations/messages separately retain
    // the actual ServiceRecord, its component and its code image at original uses.
    pub fn set_outer_service(&self, service: std::sync::Weak<dyn ServiceOuterContext>) {
        let previous = std::mem::replace(&mut *lock_unpoisoned(&self.outer_context),
            Some(OuterContext::Service(service)));
        drop(previous);
    }

    /// Inward same-object WindowContext mOuterContext assignment.
    pub fn set_outer_window(&self, window: std::sync::Weak<dyn WindowOuterContext>) {
        let previous = std::mem::replace(&mut *lock_unpoisoned(&self.outer_context),
            Some(OuterContext::Window(window)));
        drop(previous);
    }
    /// LoadedApk getServiceDispatcher. A failed subsequent bind does not remove this entry.
    pub fn service_dispatcher<F>(&self, connection: &NativeServiceConnection,
        target: ServiceDispatcherTarget, flags: u64, create: F)
        -> Result<Arc<dyn LoadedApkServiceDispatcher>, String>
    where F: FnOnce() -> Arc<dyn LoadedApkServiceDispatcher> {
        self.inner.service_bindings.get(self, connection, target, flags, create)
    }

    /// LoadedApk lookupServiceDispatcher; no allocation or Binder work on a cache miss.
    pub fn lookup_service_dispatcher(&self, connection: &NativeServiceConnection)
        -> Option<Arc<dyn LoadedApkServiceDispatcher>> {
        self.inner.service_bindings.lookup(self, connection)
    }

    /// Forgets local dispatch/death state before the caller enters ActivityManager.unbindService.
    pub fn forget_service_dispatcher(&self, connection: &NativeServiceConnection)
        -> Result<binder::SpIBinder, String> {
        self.inner.service_bindings.forget(self, connection)
    }
    /// ContextImpl user identity exists before LoadedApk/AppData storage is attached.
    pub fn user_id(&self) -> u32 {
        assert!(self.user_handle_id >= 0,
            "UserHandle.ALL Context has no concrete user ID; use registration_user_id");
        self.user_id
    }

    /// ContextImpl.mUser.getIdentifier for receiver registration, including ALL = -1.
    pub fn registration_user_id(&self) -> i32 { self.user_handle_id }

    /// All fields come from the same original bindApplication or
    /// installSystemApplicationInfo ApplicationInfo. No
    /// target ActivityInfo, process default or second PM lookup supplies this
    /// named semantic projection. Complete privateFlagsExt remains unpaired.
    pub fn set_application_info_with_back_callback(&self, target_sdk: i32, debuggable: bool,
        on_back_invoked_callback_enabled: bool, public_flags: u32,
        application_process_name: Option<&str>) {
        *lock_unpoisoned(&self.inner.application_info) = Some(LoadedApkApplicationInfoFields {
            target_sdk, debuggable, on_back_enabled: Some(on_back_invoked_callback_enabled),
            flags: Some(public_flags),
            process_name: Some(application_process_name.map(|value| value.to_utf16_vec())),
        });
    }

    /// ContextImpl.getApplicationInfo().processName from this exact LoadedApk's
    /// ApplicationInfo. This is the Package's default process, not AppBindData.processName
    /// or Process.myProcessName. No Package requery or default package name is substituted.
    pub fn application_info_process_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        lock_unpoisoned(&self.inner.application_info).as_ref()
            .and_then(|info| info.process_name.clone())
            .ok_or_else(|| context_failure::boundary("LoadedApk ApplicationInfo.processName is not bound"))
    }

    /// ContextImpl.getApplicationInfo().flags from this actual LoadedApk input.
    pub fn application_flags(&self) -> Result<u32, CallbackFailure> {
        lock_unpoisoned(&self.inner.application_info).as_ref()
            .and_then(|info| info.flags)
            .ok_or_else(|| context_failure::boundary(
                "LoadedApk ApplicationInfo.flags is not bound".to_owned()))
    }

    /// ApplicationInfo.sourceDir from this same LoadedApk, not a resDir/native ELF alias.
    pub fn application_source_directory(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        match lock_unpoisoned(&self.inner.resource_application_info).as_ref() {
            Some(LoadedApkResourceApplicationInfo::Bound(info)) => info.source_directory
                .as_ref().map(|path| Some(path.to_utf16_vec()))
                .ok_or_else(|| context_failure::boundary("ApplicationInfo.sourceDir projection is not paired")),
            Some(LoadedApkResourceApplicationInfo::System { .. }) => Err(context_failure::boundary(
                "system ApplicationInfo.sourceDir projection is not paired")),
            Some(LoadedApkResourceApplicationInfo::Component { .. }) => Err(context_failure::boundary(
                "component ApplicationInfo.sourceDir projection is not paired")),
            None => Err(context_failure::boundary("LoadedApk ApplicationInfo.sourceDir is not bound")),
        }
    }

    /// Original ApplicationInfo.isOnBackInvokedCallbackEnabled from the exact
    /// LoadedApk snapshot supplied by bindApplication, without a live PM requery.
    pub fn application_on_back_invoked_callback_enabled(&self) -> Result<bool, CallbackFailure> {
        let enabled = lock_unpoisoned(&self.inner.application_info).as_ref()
            .and_then(|info| info.on_back_enabled);
        enabled.ok_or_else(|| context_failure::boundary(
                "LoadedApk ApplicationInfo onBackEnabled is not bound".to_owned()))
    }

    /// ContextImpl.getApplicationInfo().flags & FLAG_DEBUGGABLE from its existing
    /// LoadedApk input. Missing bind data remains an owned Native boundary, not false.
    pub fn application_debuggable(&self) -> Result<bool, CallbackFailure> {
        lock_unpoisoned(&self.inner.application_info).as_ref()
            .map(|info| info.debuggable)
            .ok_or_else(|| context_failure::boundary(
                "LoadedApk ApplicationInfo is not bound".to_owned()))
    }

    /// Supplies the actual bound ApplicationInfo instant-app bit to this LoadedApk.
    pub fn set_application_instant_app(&self, instant_app: bool) {
        *lock_unpoisoned(&self.inner.application_instant_app) = Some(instant_app);
    }

    /// ContextImpl.getApplicationInfo().isInstantApp, without a second Package lookup.
    pub fn application_is_instant_app(&self) -> Result<bool, String> {
        (*lock_unpoisoned(&self.inner.application_instant_app))
            .ok_or_else(|| "LoadedApk ApplicationInfo instant-app bit is not bound".to_owned())
    }

    /// Retains the exact bindApplication ApplicationInfo object projection for later
    /// ContextImpl.getApplicationInfo on this process's Service/Application Contexts.
    pub fn set_bound_application_info(&self, info: EmbeddedResourceApplicationInfo) {
        assert!(lock_unpoisoned(&self.inner.resource_package).is_none(),
            "bound ApplicationInfo cannot replace a resource-only LoadedApk");
        let mut slot = lock_unpoisoned(&self.inner.resource_application_info);
        assert!(slot.is_none(), "bindApplication cannot replace its ApplicationInfo object");
        *slot = Some(LoadedApkResourceApplicationInfo::Bound(Box::new(info)));
    }

    /// The service/provider caller has already selected this same package's ApplicationInfo
    /// resource paths. Keep those facts on the code-bearing LoadedApk for later updates.
    pub fn bind_component_application_resource_info(&self, assets: &PackageResourcesAssetFacts,
        base_configuration_splits: Option<&[usize]>) {
        let mut slot = lock_unpoisoned(&self.inner.resource_application_info);
        if slot.is_none() {
            *slot = Some(LoadedApkResourceApplicationInfo::Component {
                assets: assets.clone(),
                base_configuration_splits: base_configuration_splits.map(<[usize]>::to_vec),
            });
        }
    }

    /// installSystemApplicationInfo updates the already-created system LoadedApk's
    /// ApplicationInfo resource projection. Its constructor's null asset paths stay null.
    pub fn set_system_application_resource_info(&self, package_generation: u64,
        shared_library_files: Vec<String>) {
        *lock_unpoisoned(&self.inner.resource_application_info) = Some(
            LoadedApkResourceApplicationInfo::System { package_generation, shared_library_files, updated_assets: None });
    }

    /// Updates the resource fields of the same bound LoadedApk after Package's overlay commit.
    #[cfg(target_os = "android")]
    pub fn update_loaded_resource_paths(&self, incoming: &crate::native_package_client::ApplicationResources,
        facts: &PackageResourcesAssetFacts, old_sources: &mut Vec<String>) -> Result<(), CallbackFailure> {
        let mut slot = lock_unpoisoned(&self.inner.resource_application_info);
        match slot.as_mut().ok_or_else(|| resource_context_boundary("LoadedApk ApplicationInfo is not bound"))? {
            LoadedApkResourceApplicationInfo::Bound(info) => {
                old_sources.push(info.base_resource_path.clone());
                info.update_resource_paths(incoming);
            }
            LoadedApkResourceApplicationInfo::Component { assets, base_configuration_splits } => {
                let new_indices = incoming.baseConfigurationSplits.as_ref().map(|indices| {
                    indices.iter().map(|&index| {
                        usize::try_from(index).map_err(|_| resource_context_boundary(
                            "negative ApplicationInfo split index"))
                    }).collect::<Result<Vec<_>, _>>()
                }).transpose()?;
                if let Some(base) = assets.base_apk() {
                    old_sources.push(base.to_str().ok_or_else(|| resource_context_boundary(
                        "old ApplicationInfo resource path is not UTF-8"))?.to_owned());
                }
                *assets = facts.clone();
                *base_configuration_splits = new_indices;
            }
            LoadedApkResourceApplicationInfo::System { updated_assets, .. } => {
                *updated_assets = Some(facts.clone());
            }
        }
        Ok(())
    }

    /// createResources' retained LoadedApk paths, including its original base split
    /// selection. Neither Application/Decor Context creation nor a derived configuration
    /// Context re-queries PM or turns the process's full split list into a new asset policy.
    fn configuration_resource_assets(&self)
        -> Result<PackageResourcesAssetFacts, CallbackFailure> {
        if let Some(inputs) = lock_unpoisoned(&self.inner.resource_package).as_ref() { return Ok(inputs.assets.clone()); }
        let info = lock_unpoisoned(&self.inner.resource_application_info).clone()
            .ok_or_else(|| resource_context_boundary(
                "createResources requires this LoadedApk's actual ApplicationInfo paths"))?;
        info.assets(self.user_id, false)
    }

    /// ContextImpl.getApplicationInfo().targetSdkVersion; never queries PackageManager or
    /// substitutes the process/platform SDK for this LoadedApk's ApplicationInfo.
    pub fn application_target_sdk(&self) -> Result<i32, String> {
        self.application_info().map(|(target_sdk, _)| target_sdk)
    }

    /// Same LoadedApk ApplicationInfo field projection for nullable Java consumers.
    /// ContextImpl's actual installed ApplicationInfo is non-null; an unpaired
    /// producer remains its existing diagnostic rather than a fabricated null.
    pub fn application_info_target_sdk(&self) -> Result<Option<i32>, CallbackFailure> {
        self.application_info().map(|(target, _)| Some(target))
            .map_err(context_failure::boundary)
    }

    /// Both constructor facts come from the same LoadedApk ApplicationInfo, never build type.
    pub fn application_info(&self) -> Result<(i32, bool), String> {
        lock_unpoisoned(&self.inner.application_info).as_ref()
            .map(|info| (info.target_sdk, info.debuggable))
            .ok_or_else(|| "LoadedApk ApplicationInfo is not bound".to_owned())
    }

    pub fn account_manager(&self) -> binder::Result<Option<NativeContextAccountManager>> {
        self.services.account(self)
    }

    /// Original PermissionCheckerManager CachedServiceFetcher over this SAME
    /// Context. This projection introduces no second service/cache or Binder.
    pub fn permission_checker_manager(&self)
        -> binder::Result<Option<crate::native_permission_framework_client::PermissionCheckerClient>> {
        self.services.permission_checker_manager(self)
    }

    /// Original ContextImpl CachedServiceFetcher for JobSchedulerImpl.
    pub fn job_scheduler(&self)
        -> Result<Option<NativeContextJobScheduler>, native_handler_runtime::CallbackFailure> {
        self.services.job_scheduler(self)
    }

    /// Un-overridden ContextImpl operation package. The system-component-in-other-process
    /// branch still needs ActivityThread.currentPackageName; do not guess from process name.
    pub fn op_package_name(&self) -> binder::Result<String> {
        Self::op_package_name_from_fields(&self.inner, &self.content_resolver)
    }

    fn op_package_name_from_fields(inner: &NativeApplicationContextInner,
        content_resolver: &Mutex<Option<crate::native_content_runtime::NativeContentResolver>>)
        -> binder::Result<String> {
        // ContentResolver captures the same constructor-selected mOpPackageName, including
        // a container's operation identity when its LoadedApk belongs to another package.
        if let Some(resolver) = lock_unpoisoned(content_resolver).as_ref() {
            return Ok(resolver.attribution().calling_package.clone());
        }
        extern "C" { fn getuid() -> u32; }
        let state = lock_unpoisoned(&inner.state);
        let uid = state.as_ref().map_or(1000, |state| state.paths.uid);
        if uid == 1000 && unsafe { getuid() } != uid {
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
                Some("system component operation package requires ActivityThread.currentPackageName")));
        }
        Ok(state.as_ref().map(|state| state.paths.package_name.clone()).unwrap_or_else(|| "android".to_owned()))
    }

    pub fn accessibility_manager(&self)
        -> binder::Result<Option<native_accessibility_manager_client::AccessibilityManager>> {
        self.services.accessibility(self)
    }

    /// ContextImpl.getPackageName: the attached LoadedApk's name, or the original system
    /// Context name when no package is attached. This is not getOpPackageName/calling UID.
    pub fn package_name(&self) -> String {
        Self::package_name_from_fields(&self.inner)
    }
    fn package_name_from_fields(inner: &NativeApplicationContextInner) -> String {
        lock_unpoisoned(&inner.state).as_ref()
            .map(|state| state.paths.package_name.clone()).unwrap_or_else(|| "android".to_owned())
    }
    /// Original resolver mContext package-name read. Only the same constructor
    /// fields are retained, never an op-package snapshot or a whole Context/cache cycle.
    pub fn content_package_name_reader(&self) -> Arc<dyn Fn() -> String + Send + Sync> {
        Self::content_package_name_reader_from_fields(&self.inner)
    }
    fn content_package_name_reader_from_fields(inner: &Arc<NativeApplicationContextInner>)
        -> Arc<dyn Fn() -> String + Send + Sync> {
        let inner = inner.clone();
        Arc::new(move || Self::package_name_from_fields(&inner))
    }

    /// Original ContextImpl.getBasePackageName fallback, not an op-package requery.
    pub fn base_package_name(&self) -> Option<Vec<u16>> {
        let package = lock_unpoisoned(&self.base_package_name).clone();
        Some(package.map_or_else(|| self.package_name().to_utf16_vec(), |package| package.to_vec()))
    }

    /// Original ContextImpl.getMainLooper reads this same ActivityThread's Looper.
    pub fn main_looper_queue(&self) -> Result<Option<native_handler_runtime::MessageQueue>, CallbackFailure> {
        Ok(Some(self.main_thread_handler()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?.queue()))
    }

    /// Original Context-cached TextServicesManager, including the Registry's checked
    /// ServiceNotFound catch. This getter does not start the deferred TSMS authority.
    pub fn text_services_manager(&self)
        -> Result<Option<Arc<crate::native_text_services_manager::TextServicesManager>>, CallbackFailure> {
        self.services.text_services(self)
    }

    /// SystemServiceRegistry's ordinary IMM ServiceFetcher. The only cache is the
    /// original IMM display map; the Context never creates a CachedServiceFetcher slot.
    /// Uses the outer Activity's live resource-only virtual projection, including
    /// on Binder's instantaneous caller; it never borrows a main-local component.
    pub fn input_method_manager(&self)
        -> Result<Option<crate::native_input_method_manager_reference::InputMethodManagerReference>, CallbackFailure> {
        let outer = lock_unpoisoned(&self.outer_context).clone();
        let _outer_root = self.reference_for_outer(outer.clone())?;
        crate::native_input_method_manager::InputMethodManager::for_context_reference(|| {
            let activity = match &outer {
                Some(OuterContext::Activity(activity)) => Some(activity.upgrade()
                    .ok_or_else(|| context_failure::boundary("released actual outer Activity"))?),
                _ => None,
            };
            let application_base = match &outer {
                Some(OuterContext::Application(application)) => Some(application.inherited_base_context()?),
                _ => None,
            };
            let display_id = if let Some(activity) = &activity { activity.display_id()? }
                else if let Some(base) = &application_base { base.display_id()? }
                else { self.get_display_id().map_err(context_failure::boundary)? };
            let queue = if display_id == 0 { native_handler_runtime::Looper::main_queue() }
                else if let Some(activity) = &activity { activity.main_looper_queue()? }
                else if let Some(base) = &application_base { base.main_looper_queue()? }
                else { self.main_looper_queue()? };
            let resources = if let Some(activity) = &activity { activity.resources()? }
                else if let Some(OuterContext::Application(application)) = &outer {
                    application.actual_application()?.application_resources()?
                } else { self.resources_field() };
            let prevent_startup = resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .boolean(resource_ids::CONFIG_PREVENTIMESTARTUPUNLESSTEXTEDITOR)
                .map_err(|mut error| match error.original.take() {
                    Some(original) => native_binder_failure_sdk::status_to_callback_failure(
                        binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
                    None => CallbackFailure::new(error),
                })?;
            Ok((display_id, queue, prevent_startup))
        }).map(Some)
    }
    /// Same original Context IMM through its allocating owner's SDK projection.
    pub fn input_method_manager_sdk(&self) -> Result<Option<native_input_method_manager_client::InputMethodManager>, CallbackFailure>{
        Ok(self.input_method_manager()?.as_ref().map(crate::native_input_method_manager::InputMethodManager::sdk_reference))
    }


    /// ContextImpl's package-scoped static SharedPreferences cache for an explicit file.
    pub fn get_shared_preferences_file(
        &self,
        file: &Path,
        mode: u32,
    ) -> Result<NativeSharedPreferences, CallbackFailure> {
        let package_name = lock_unpoisoned(&self.inner.state)
            .as_ref()
            .map(|state| state.paths.package_name.clone())
            .unwrap_or_else(|| "android".to_owned());
        let (preferences, cached) = crate::native_shared_preferences_cache_owner::get_with_constructor_check(
            &package_name, file, mode, || {
                if self.application_target_sdk().map_err(context_failure::boundary)? >= 24 {
                    if mode & 1 != 0 {
                        return Err(native_throwable_sdk::security_message(Some(&
                            "MODE_WORLD_READABLE no longer supported".to_utf16_vec())));
                    }
                    if mode & 2 != 0 {
                        return Err(native_throwable_sdk::security_message(Some(&
                            "MODE_WORLD_WRITEABLE no longer supported".to_utf16_vec())));
                    }
                }
                if self.application_target_sdk().map_err(context_failure::boundary)? >= 26
                    && self.is_credential_protected_storage() {
                    let manager = self.user_manager()
                        .map_err(native_binder_death::failure::status_to_callback_failure)?;
                    // Original UserHandle.myUserId uses this process UID, not the
                    // Context user or an incoming Binder identity. Evaluate the
                    // argument before a nullable UserManager receiver is invoked.
                    let user_id = process_user_id() as i32;
                    let unlocked = manager.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .is_user_unlocking_or_unlocked(user_id)
                        .map_err(native_binder_death::failure::status_to_callback_failure)?;
                    if !unlocked {
                        return Err(native_throwable_sdk::illegal_state_message(Some(&format!(
                            "SharedPreferences in credential encrypted storage are not available until after user (id {}) is unlocked",
                            process_user_id()).to_utf16_vec())));
                    }
                }
                Ok(())
            })?;
        // Original early return on a miss, then || short circuit on a hit.
        // No targetSdk query occurs here when MODE_MULTI_PROCESS is set.
        if cached && (mode & 4 != 0 || self.application_target_sdk()
            .map_err(context_failure::boundary)? < 11) {
            preferences.start_reload_if_changed_unexpectedly()?;
        }
        let handle = crate::native_shared_preferences_impl::into_owned_handle(preferences);
        Ok(unsafe { NativeSharedPreferences::from_raw(handle) })
    }

    /// ContextImpl.getSharedPreferences(name, MODE_PRIVATE) for a bound app Context. The
    /// per-Context preference directory is selected from this LoadedApk's dataDir, created by
    /// the original ContextImpl private-directory effect, and then handed to the existing
    /// process-shared SharedPreferencesImpl cache. No Settings-specific file cache is created.
    pub fn get_shared_preferences_named(&self, name: &str)
        -> Result<NativeSharedPreferences, CallbackFailure> {
        self.get_shared_preferences_named_mode(name, MODE_PRIVATE)
    }

    /// Same original name/path and package/file caches with the actual caller's
    /// mode; DictPackSettings uses MODE_MULTI_PROCESS, not default preferences.
    pub fn get_shared_preferences_named_mode(&self, name: &str, mode: u32)
        -> Result<NativeSharedPreferences, CallbackFailure> {
        let file = {
            let _class = crate::native_context_shared_preferences_class_monitor::enter();
            let cached = lock_unpoisoned(&self.shared_preferences_paths).get(name).cloned();
            if let Some(file) = cached { file } else {
                let directory = {
                    let directories = self.directories.lock();
                    if directories.borrow().preferences.is_none() {
                        let state = lock_unpoisoned(&self.inner.state).as_ref().cloned()
                            .ok_or_else(|| context_failure::boundary("Context.getSharedPreferences before bindApplication"))?;
                        let data_directory = self.checked_data_directory(&state)?;
                        directories.borrow_mut().preferences = Some(data_directory.join("shared_prefs"));
                    }
                    let directory = directories.borrow().preferences.as_ref()
                        .expect("preference directory assigned").clone();
                    context_app_data_effects::ensure_private_dir_exists(
                        &directory, PRIVATE_FILES_DIRECTORY_MODE)?;
                    directory
                };
                if name.contains('/') {
                    return Err(context_failure::argument(&format!("File {name}.xml contains a path separator")));
                }
                let file = directory.join(format!("{name}.xml"));
                // Original makeFilename constructs the File and reports its path
                // before mSharedPrefsPaths publication, while ContextImpl.class
                // remains held. A throwing policy must leave this name uncached.
                let original_file = native_file_path_client::FilePath::from_native_path(&file)
                    .map_err(context_failure::file_io)?;
                let path = original_file.as_utf16();
                context_app_data_effects::policy_result(path_operation(Some(path)))?;
                lock_unpoisoned(&self.shared_preferences_paths).insert(name.to_owned(), file.clone());
                file
            }
        };
        self.get_shared_preferences_file(&file, mode)
    }

    pub fn user_manager(&self) -> binder::Result<Option<NativeContextUserManager>> {
        self.services.user(self)
    }

    /// Original Context-local NotificationManager fetcher; no notification service lookup.
    pub fn notification_manager(&self) -> binder::Result<Option<NativeContextNotificationManager>> {
        self.services.notification(self)
    }

    /// Original Context-local WallpaperManager fetcher and constructor.
    /// # Safety
    /// Any original outer Activity Resources override runs on its synchronous owner.
    pub unsafe fn wallpaper_manager(&self)
        -> Result<Option<NativeContextWallpaperManager>, WallpaperConstructionError> {
        self.services.wallpaper(self)
    }

    /// Original Context-local BiometricManager fetcher, not a direct AuthService alias.
    pub fn biometric_manager(&self) -> binder::Result<Option<NativeContextBiometricManager>> {
        self.services.biometric(self)
    }

    /// Original CachedServiceFetcher and AppOpsManager constructor using this outer Context.
    pub fn appops_manager(&self) -> Result<Option<NativeContextAppOpsManager>, NativeAppOpsConstructionError> {
        self.services.appops(self)
    }

    /// The executor is ActivityThread's actual mH, not a newly created main-Looper Handler.
    pub fn storage_manager(&self, main_executor: native_handler_runtime::HandlerExecutor)
        -> Result<Option<NativeContextStorageManager>, String> {
        self.services.storage(self, main_executor)
    }
    /// Original Context CachedServiceFetcher: missing `storagestats` is a logged null result,
    /// while a published service is cached and shared by all callers of this Context.
    pub fn storage_stats_manager(&self)
        -> Result<Option<NativeContextStorageStatsManager>, String> {
        self.services.storage_stats(self)
    }
    /// Original nullable AppWidgetManager CachedServiceFetcher on this exact Context.
    pub fn app_widget_manager(&self) -> binder::Result<Option<NativeContextAppWidgetManager>> {
        self.services.app_widget(self)
    }
    /// Original AppSearchManagerFrameworkInitializer Context-aware cache.
    pub fn app_search_manager(&self) -> Result<Option<crate::native_app_search_manager::AppSearchManager>, CallbackFailure> {
        self.services.app_search(self)
    }
    /// Original MediaSessionManager Context-aware CachedServiceFetcher on this exact Context.
    pub fn media_session_manager(&self) -> Result<NativeContextMediaSessionManager, CallbackFailure> {
        self.services.media_session(self)
    }
    /// Original nullable BatteryManager CachedServiceFetcher on this exact Context.
    pub fn battery_manager(&self) -> binder::Result<Option<NativeContextBatteryManager>> {
        self.services.battery(self)
    }
    pub fn fingerprint_manager(&self)
        -> Result<Option<NativeContextFingerprintManager>, NativeBiometricConstructionError> {
        self.services.fingerprint(self)
    }
    pub fn face_manager(&self)
        -> Result<Option<NativeContextFaceManager>, NativeBiometricConstructionError> {
        self.services.face(self)
    }

    /// Preserve the manager's actual outer Context, weakening only its cache backedge
    /// to replace Java's collectible cycle. Every outward manager view holds this Context
    /// strongly. LoadedApk/Resources/directory state stays shared, never rebuilt on access.
    pub fn manager_outer_reference(&self) -> native_application_abi::Reference {
        self.manager_outer_reference_for(lock_unpoisoned(&self.outer_context).clone())
    }
    fn manager_outer_reference_for(&self, outer: Option<OuterContext>) -> native_application_abi::Reference {
        unsafe {
            native_application_abi::Reference::from_class_parts(
                Arc::into_raw(self.manager_outer_context_for(outer)).cast(),
                retain_manager_context_reference,
                release_manager_context_reference, MANAGER_CONTEXT_REFERENCE_REFERENCE_CLASS.identity())
        }
    }

    pub(crate) fn manager_outer_context(&self) -> Arc<ManagerOuterContext> {
        self.manager_outer_context_for(lock_unpoisoned(&self.outer_context).clone())
    }

    pub(crate) fn cached_manager_context(&self) -> ManagerContext {
        ManagerContext { source: ManagerContextSource::Cached(self.manager_outer_context()) }
    }

    fn manager_outer_context_for(&self, outer: Option<OuterContext>) -> Arc<ManagerOuterContext> {
        Arc::new(ManagerOuterContext {
            base_package_name: self.base_package_name.clone(),
            strict_mode_vm_operations: self.strict_mode_vm_operations,
            options: self.options.clone(),
            _attribution_token: self.attribution_token.clone(),
            _visual: self.visual.clone(),
            _application: match outer {
                Some(OuterContext::Application(application)) => Some(application),
                _ => None,
            },
            inner: self.inner.clone(),
            _services: Arc::downgrade(&self.services),
            _resources: self.system_resources.clone(),
            _directories: self.directories.clone(),
            _user_id: self.user_id,
            _storage_kind: self.storage_kind,
            user_handle_id: self.user_handle_id,
            content_resolver: self.content_resolver.clone(),
            attribution_tag: self.attribution_tag.clone(),
        })
    }

    pub(crate) unsafe extern "C" fn manager_outer_op_package_name(data: *const std::ffi::c_void,
        output: *mut std::ffi::c_void, receive: native_application_abi::ErrorReceiver)
        -> *mut std::ffi::c_void {
        let context = &*data.cast::<ManagerOuterContext>();
        match Self::op_package_name_from_fields(&context.inner, &context.content_resolver) {
            Ok(package) => { receive(output, package.as_ptr(), package.len()); std::ptr::null_mut() }
            Err(status) => native_binder_death::failure::status_to_callback_failure(status)
                .into_owned_handle(),
        }
    }

    pub(crate) unsafe extern "C" fn manager_outer_attribution_tag(data: *const std::ffi::c_void,
        output: *mut std::ffi::c_void, receive: native_application_abi::NullableStringReceiver) {
        let tag = (*data.cast::<ManagerOuterContext>()).attribution_tag.as_deref();
        receive(output, tag.map_or(std::ptr::null(), str::as_ptr),
            tag.map_or(0, str::len), tag.is_some());
    }

    /// SystemServiceRegistry's Context-local AlarmManager CachedServiceFetcher.
    pub fn alarm_manager(&self) -> binder::Result<Option<NativeContextAlarmManager>> {
        self.services.alarm(self)
    }

    /// Original Context-local LocationManager CachedServiceFetcher and ServiceNotFound catch.
    pub fn location_manager(&self) -> Result<Option<NativeContextLocationManager>, CallbackFailure> {
        self.services.location(self)
    }

    /// Original Context-local DisplayManager fetcher, retaining even an initially null Global.
    pub fn display_manager(&self) -> Result<NativeContextDisplayManager, crate::native_display_manager_client::CreationError> {
        self.services.display(self)
    }

    /// SystemServiceRegistry's Context-local PowerManager CachedServiceFetcher.
    pub fn power_manager(&self) -> binder::Result<Option<NativeContextPowerManager>> {
        self.services.power(self)
    }
    /// Original Context-local Connectivity fetcher; only an actual missing service is None.
    pub fn connectivity_manager(&self)
        -> Result<Option<NativeContextConnectivityManager>, native_handler_runtime::CallbackFailure> {
        self.services.connectivity(self)
    }

    /// WifiFrameworkInitializer's Context-local cache; no service or feature is fabricated.
    pub fn wifi_manager(&self)
        -> Result<Option<NativeContextWifiManager>, native_handler_runtime::CallbackFailure> {
        self.services.wifi(self)
    }

    /// Connectivity's Context-aware DNS wrapper. Its final Binder is selected once per Context.
    pub fn dns_resolver_service_manager(&self)
        -> Result<Option<DnsResolverServiceManager>, native_handler_runtime::CallbackFailure> {
        self.services.dns_resolver(self)
    }

    /// Original NETD_SERVICE StaticServiceFetcher; not a Context-local Binder cache.
    pub fn netd_service(&self)
        -> Result<Option<binder::SpIBinder>, native_handler_runtime::CallbackFailure> {
        system_service_registry::netd_service()
    }

    /// Original SystemConfigManager fetcher caches the manager even if its interface is null.
    pub fn system_config_manager(&self)
        -> Result<SystemConfigManager, native_handler_runtime::CallbackFailure> {
        self.services.system_config()
    }

    /// Original PAC_PROXY_SERVICE cached manager using this Context's outer reference.
    pub fn pac_proxy_manager(&self)
        -> Result<Option<NativeContextPacProxyManager>, native_handler_runtime::CallbackFailure> {
        self.services.pac_proxy(self)
    }

    /// ConnectivityFrameworkInitializerTiramisu's original Context-aware cached manager.
    pub fn network_stats_manager(&self)
        -> Result<Option<NativeContextNetworkStatsManager>,
            native_handler_runtime::CallbackFailure> {
        self.services.network_stats(self)
    }

    /// Original cached TETHERING_SERVICE manager, including a not-yet-published connector.
    pub fn tethering_manager(&self)
        -> Result<NativeContextTetheringManager, native_handler_runtime::CallbackFailure> {
        self.services.tethering(self)
    }

    /// Original nullable Context-cached non-parent DevicePolicyManager fetcher.
    pub fn device_policy_manager(&self)
        -> binder::Result<Option<NativeContextDevicePolicyManager>> {
        self.services.device_policy(self)
    }

    /// Original NETWORK_POLICY_SERVICE cached fetcher; registration stays with the manager.
    pub fn network_policy_manager(&self)
        -> Result<Option<NativeContextNetworkPolicyManager>,
            native_handler_runtime::CallbackFailure> {
        self.services.network_policy(self)
    }

    /// Original context-only CarrierConfigManager constructor and Context-local cache.
    pub fn carrier_config_manager(&self)
        -> Result<NativeContextCarrierConfigManager, native_handler_runtime::CallbackFailure> {
        self.services.carrier_config(self)
    }

    /// Original DeviceIdleManager cached fetcher resolves the deviceidle Binder once.
    pub fn device_idle_manager(&self)
        -> Result<Option<NativeContextDeviceIdleManager>, native_handler_runtime::CallbackFailure> {
        self.services.device_idle(self)
    }

    /// Retains this Context's original manager and its selected DeviceIdleController.
    pub fn power_exemption_manager(&self)
        -> Result<NativeContextPowerExemptionManager, native_handler_runtime::CallbackFailure> {
        self.services.power_exemption(self)
    }

    /// Original nested DeviceIdleManager then PowerExemptionManager construction order.
    pub fn power_whitelist_manager(&self)
        -> Result<NativeContextPowerWhitelistManager, native_handler_runtime::CallbackFailure> {
        self.services.power_whitelist(self)
    }

    /// Original ContextImpl CachedServiceFetcher for UiModeManager. Construction performs
    /// the `uimode` Binder lookup, addCallback and getContrast before this cache publishes.
    pub fn ui_mode_manager(&self)
        -> Result<Option<NativeContextUiModeManager>, native_handler_runtime::CallbackFailure> {
        self.services.ui_mode(self)
    }
    /// Original AUDIO_SERVICE CachedServiceFetcher; Binder lookup remains lazy in AudioManager.
    pub fn audio_manager(&self) -> NativeContextAudioManager {
        self.services.audio(self)
    }
    /// Public API view of this Context's same completed CachedServiceFetcher object.
    pub fn audio_manager_sdk_reference(&self) -> crate::native_audio_manager_client::AudioManagerReference {
        self.services.audio_sdk_reference(self)
    }
    /// Original Context-local ActivityManager construction; not ActivityManager.getService().
    pub fn activity_manager(&self) -> binder::Result<NativeContextActivityManager> {
        self.services.activity(self)
    }
    /// Original cached SliceManager getter; ServiceNotFound follows SSR's real nullable retry.
    pub fn slice_manager(&self) -> Result<Option<NativeContextSliceManager>, CallbackFailure> {
        self.services.slice(self)
    }
    /// Same Context-cached SearchManager. Its outward reference alone roots the
    /// actual selecting Context, keeping the cache's original backedge inward.
    pub fn search_manager(&self) -> Result<Option<crate::native_search_manager::ManagerLease>, CallbackFailure> {
        self.services.search(self)
    }
    /// Original Context-local CachedServiceFetcher for DeviceStateManager.
    pub fn device_state_manager(&self) -> Result<NativeContextDeviceStateManager, CallbackFailure> {
        self.services.device_state()
    }
    /// Context CachedServiceFetcher for the process-shared SensorPrivacyManager singleton.
    pub fn sensor_privacy_manager(&self) -> Result<crate::native_sensor_privacy_manager_client::SensorPrivacyManager,
        crate::native_sensor_privacy_manager_client::Error> {
        self.services.sensor_privacy(self)
    }
    /// Original Context-local InputManager fetcher over the process-wide InputManagerGlobal.
    pub fn input_manager(&self) -> Result<NativeContextInputManager,
        crate::native_input_manager_global_client::Error> {
        self.services.input(self)
    }
    /// Original ContextImpl (not outer Context) passed to the cached Keyguard constructor.
    pub fn keyguard_manager(&self)
        -> Result<Option<NativeContextKeyguardManager>, native_keyguard_manager_client::Error> {
        self.services.keyguard(self)
    }
    /// Original LauncherApps CachedServiceFetcher over this same ContextImpl.
    pub fn launcher_apps(&self) -> binder::Result<NativeContextLauncherApps> {
        self.services.launcher_apps(self)
    }
    pub fn activity_task_manager(&self) -> binder::Result<NativeContextActivityTaskManager> {
        self.services.activity_task()
    }

    /// Original SENSOR_SERVICE fetcher. Only the Sensor owner supplies this constructor;
    /// outward SensorManager views retain this Context, while its cached backedge is weak.
    pub fn cached_sensor_manager(&self, create: impl FnOnce()
        -> binder::Result<crate::native_sensor_manager_reference::SensorManagerReference>)
        -> binder::Result<crate::native_sensor_manager_reference::SensorManagerReference> {
        self.services.sensor(create)
    }
    /// The same original CachedServiceFetcher. Captured outer metadata belongs
    /// to the manager's successful constructor, never to a later cache-hit caller.
    pub fn sensor_manager_from_factory(&self,create:&crate::native_sensor_manager_reference::SensorManagerFactory)
        ->Result<Option<crate::native_sensor_manager_reference::SensorManagerReference>,CallbackFailure>{
        self.services.sensor_classified(||{
            // Original constructor argument evaluation selects mOuterContext
            // before evaluating ActivityThread's Handler/Looper argument.
            let outer=lock_unpoisoned(&self.outer_context).clone();
            let source=match &outer{
                Some(OuterContext::Activity(activity))=>Some(activity.upgrade()
                    .ok_or_else(||context_failure::boundary("original selected Sensor Activity retired"))?.sensor_outer_source()?),
                Some(OuterContext::Application(application))=>Some(crate::native_sensor_manager_reference::OuterContextSource::application(
                    unsafe{crate::native_activity_thread_package_manager::application_source_binding(application.as_owner_handle())})),
                Some(OuterContext::Service(_))|Some(OuterContext::Window(_))=>return Err(context_failure::boundary(
                    "SensorManager constructor-selected non-Activity outer source is unpaired")),
                _=>None,
            };
            let queue=self.main_looper_queue()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let argument=self.native_reference();
            let retained=self.manager_outer_reference_for(outer);
            create(&argument,queue,retained,source)
        }).map(Some)
    }

    /// Original Context-cached SystemLightsManager; missing service follows fetcher handling.
    pub fn lights_manager(&self) -> binder::Result<Option<crate::native_lights_manager_client::SystemLightsManager>> {
        self.services.lights()
    }

    pub fn vibrator_manager(&self) -> crate::native_vibrator_client::Result<NativeContextVibratorManager> {
        self.services.vibrator_manager(self)
    }
    /// Original DYNAMIC_SYSTEM_SERVICE CachedServiceFetcher. The manager retains only its
    /// Binder, as in AOSP; no Context backreference or second per-client property cache.
    pub fn dynamic_system_manager(&self)
        -> Result<Option<Arc<crate::native_dynamic_system_client::DynamicSystemManager>>, crate::native_dynamic_system_client::Error> {
        self.services.dynamic_system()
    }
    pub fn vibrator(&self) -> crate::native_vibrator_client::Result<NativeContextVibrator> {
        self.services.vibrator(self)
    }
    pub fn trust_manager(&self) -> binder::Result<Option<NativeContextTrustManager>> {
        system_service_registry::trust_manager()
    }

    /// Original process-shared CountryDetector StaticServiceFetcher, not this Context's cache.
    pub fn country_detector(&self)
        -> Result<Option<Arc<crate::native_country_detector::CountryDetector>>, CallbackFailure> {
        system_service_registry::country_detector()
    }

    /// Original Context-local Permission service fetcher, independent of storage readiness.
    pub fn permission_manager(&self) -> binder::Result<Option<NativeContextPermissionManager>> {
        self.services.permission(self)
    }

    /// Original PermissionChecker preflight for the Package/CrossProfileApps profile gate.
    /// Uses this Context's cached manager and the shared AttributionSource default token.
    pub fn check_interact_across_profiles_preflight(&self, uid: i32, package: Option<&str>)
        -> binder::Result<i32> {
        self.services.check_interact_across_profiles_preflight(self, uid, package)
    }

    /// PermissionChecker's preflight overload builds AttributionSource with PID_UNKNOWN,
    /// not the supplied PID. Reuses this Context's original cached PermissionCheckerManager.
    pub fn check_permission_preflight(&self, permission: &str, _pid: i32, uid: i32,
        package: Option<&str>) -> binder::Result<i32> {
        self.services.check_permission_preflight(self, permission, uid, package)
    }

    /// PermissionChecker's attribution overload ignores the supplied PID and keeps the
    /// original AttributionSource PID_UNKNOWN. Delivery uses the same cached manager.
    /// ContentProvider's GET_ANY_PROVIDER_TYPE data-source check. The original Context
    /// attribution constructor is evaluated before obtaining the same cached checker;
    /// the non-op fast path checks the first actual downstream caller's PID/UID.
    pub fn check_provider_type_permission(&self, pid: i32, uid: i32)
        -> Result<i32, CallbackFailure> {
        let _source = self.attribution_source()?;
        self.services.provider_type_permission(self, pid, uid)
            .map_err(native_binder_death::failure::status_to_callback_failure)
    }

    pub fn check_permission_for_data_delivery(&self, permission: &str, _pid: i32, uid: i32,
        package: Option<&str>, message: Option<&str>) -> binder::Result<i32> {
        self.services.check_permission_for_data_delivery(self, permission, uid, package, message)
    }

    /// RoleFrameworkInitializer's Context-aware CachedServiceFetcher.
    pub fn role_manager(&self) -> binder::Result<Option<NativeContextRoleManager>> {
        self.services.role(self)
    }

    /// StatsFrameworkInitializer's Context-aware fetcher constructs without looking up Binder.
    pub fn stats_manager(&self) -> binder::Result<NativeContextStatsManager> {
        self.services.stats(self)
    }

    /// ContextImpl's lazy ApplicationPackageManager view, including null when no PM exists.
    pub fn package_manager(&self) -> binder::Result<Option<NativeContextPackageManager>> {
        self.services.package(self)
    }

    /// Uses the same Context cache as the PermissionManager constructor's Legacy dependency.
    pub fn legacy_permission_manager(&self)
        -> binder::Result<Option<Arc<crate::native_permission_framework_client::LegacyPermissionManagerClient>>> {
        self.services.legacy()
    }

    /// Original Context-aware SubscriptionManager fetcher, sharing the application ABI cache.
    pub fn subscription_manager(&self) -> binder::Result<NativeContextSubscriptionManager> {
        self.services.subscription_manager(self)
    }

    /// SubscriptionManager.getResourcesForSubId on this exact resource Context. The reached
    /// invalid-ID branch has no subscription resource-cache key, but still derives a Context.
    pub fn subscription_resources_for_sub_id(&self, sub_id: i32, use_root_locale: bool)
        -> Result<Option<native_system_resources_client::Resources>, native_handler_runtime::CallbackFailure> {
        if sub_id >= 0 && !use_root_locale {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "SubscriptionManager valid-ID shared Resources cache is unfinished")));
        }
        let info = self.subscription_manager().map_err(CallbackFailure::new)?
            .active_subscription_info(sub_id).map_err(CallbackFailure::new)?;
        let mut override_configuration = Configuration::default();
        if let Some(info) = info {
            override_configuration.mcc = info.mcc;
            override_configuration.mnc = if info.mnc == 0 { 0xffff } else { info.mnc };
        }
        if use_root_locale {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "SubscriptionManager root-locale Resources configuration is unfinished")));
        }
        let context = self.create_configuration_context(&override_configuration)?;
        context.context_resources().map_err(CallbackFailure::new)
    }
    /// ContextImpl.checkPermission for the ContextParams.EMPTY construction paths represented
    /// by this owner (including createSystemContext). Parameterized createContext is not exposed
    /// here; do not use this type to stand in for a Context with renounced permissions.
    pub(crate) fn renounces_permission(&self, _permission: &str) -> bool {
        // Every admitted ContextImpl constructor in this owner supplies ContextParams.EMPTY;
        // createAttributionContext changes only the attribution tag, retaining those params.
        // No parameterized createContext/renounced-permission input is accepted by this owner.
        // This is that actual empty params field's contains result, not a service fallback.
        false
    }

    /// Original non-null checkSelfPermission on this ContextParams.EMPTY Context.
    pub fn check_self_permission(&self, permission: &str) -> binder::Result<i32> {
        if self.renounces_permission(permission) { return Ok(-1); }
        extern "C" { fn getpid() -> i32; fn getuid() -> u32; }
        self.check_permission(Some(permission), unsafe { getpid() }, unsafe { getuid() } as i32)
    }

    /// ContextImpl.checkPermission on this original ContextParams.EMPTY construction.
    /// Original ContextImpl.checkUriPermission: resolve the nullable service
    /// receiver first, then both URI arguments, then dereference/call it. Only
    /// RemoteException is rethrown from system-server at the original catch.
    pub fn check_uri_permission(&self, uri: &native_uri_abi::UriReference,
        pid: i32, uid: i32, mode: i32) -> Result<i32, CallbackFailure> {
        let failure = |error| {
            let error = if native_binder_death::is_remote_aidl_exception_status(&error) {
                native_binder_death::remote_exception::rethrow_from_system_server(error)
            } else { error };
            native_binder_death::failure::status_to_callback_failure(error)
        };
        let service = crate::native_activity_manager_framework_client::find_component_service()
            .map_err(failure)?;
        let stripped = crate::native_content_provider::uri_without_user(uri)?;
        let user = crate::native_content_provider::user_id_from_uri(uri, self.user_id() as i32)?;
        let service = service.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        crate::native_activity_manager_framework_client::check_uri_permission(
            &service, &stripped, pid, uid, mode, user, None).map_err(failure)
    }

    pub fn check_permission(&self, permission: Option<&str>, pid: i32, uid: i32)
        -> binder::Result<i32>
    {
        let permission = permission.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("permission is null")))?;
        crate::native_permission_framework_client::check_permission(Some(permission), pid, uid)
    }

    pub fn permission_enforcer(&self) -> binder::Result<NativeContextPermissionEnforcer> {
        self.services.permission_enforcer(self)
    }

    /// ContextImpl.enforcePermission uses the explicit caller and selfToo=false denial text.
    pub fn enforce_permission(&self, permission: &str, pid: i32, uid: i32, message: Option<&str>)
        -> binder::Result<()> {
        if self.check_permission(Some(permission), pid, uid)? == 0 { return Ok(()); }
        let prefix = message.map_or_else(String::new, |message| format!("{message}: "));
        Err(binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
            Some(&format!("{prefix}uid {uid} does not have {permission}."))))
    }

    /// Uses the current Binder identity, not the Context's package UID or target user.
    pub fn check_calling_or_self_permission(&self, permission: &str) -> binder::Result<i32> {
        let caller = native_binder_process::BinderTransactionContext::capture();
        self.check_permission(Some(permission), caller.calling_pid(), caller.calling_uid() as i32)
    }

    /// `ContextImpl.checkCallingPermission` rejects a direct in-process call,
    /// even when this process itself holds the permission. Only an incoming
    /// Binder caller is checked against PackageManager's permission authority.
    pub fn check_calling_permission(&self, permission: &str) -> binder::Result<i32> {
        let caller = native_binder_process::BinderTransactionContext::capture();
        if caller.calling_pid() == std::process::id() as i32 {
            return Ok(-1);
        }
        self.check_permission(Some(permission), caller.calling_pid(), caller.calling_uid() as i32)
    }

    /// `ContextImpl.enforceCallingPermission` preserves the calling-only test
    /// and its distinct denial text; it must not fall back to this process UID.
    pub fn enforce_calling_permission(&self, permission: &str, message: Option<&str>)
        -> binder::Result<()> {
        let result = self.check_calling_permission(permission)?;
        let uid = native_binder_process::BinderTransactionContext::capture().calling_uid() as i32;
        if result != 0 {
            let prefix = message.map_or_else(String::new, |value| format!("{value}: "));
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                Some(&format!("{prefix}uid {uid} does not have {permission}."))));
        }
        Ok(())
    }

    /// ContextImpl.enforceCallingOrSelfPermission: retain the actual permission check, then
    /// capture the UID for the original denial text. A failed check is not a granted default.
    pub fn enforce_calling_or_self_permission(&self, permission: &str, message: Option<&str>)
        -> binder::Result<()> {
        let result = self.check_calling_or_self_permission(permission)?;
        let uid = native_binder_process::BinderTransactionContext::capture().calling_uid() as i32;
        if result != 0 {
            let prefix = message.map_or_else(String::new, |value| format!("{value}: "));
            return Err(binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                Some(&format!("{prefix}Neither user {uid} nor current process has {permission}."))));
        }
        Ok(())
    }

    pub fn new(app_data: Arc<dyn NativeContextAppDataEffects>) -> Self {
        Self::from_fields(NativeApplicationContextFields {
            system_ui_anchor: None,
            escaped_window_root: None,
            base_package_name: Arc::new(Mutex::new(None)),
            strict_mode_vm_operations: None,
            attribution_tag: None,
            content_resolver: Arc::new(Mutex::new(None)),
            attribution_token: crate::native_attribution_source_client::default_token(),
            system_resources: Arc::new(Mutex::new(None)),
            visual: Arc::new(Mutex::new(context_visual::VisualState::default())),
            options: Arc::new(Mutex::new(ContextOptions::default())),
            autofill_client: Arc::new(Mutex::new(None)),
            shared_preferences_paths: Arc::new(Mutex::new(std::collections::HashMap::new())),
            directories: Arc::new(parking_lot::ReentrantMutex::new(std::cell::RefCell::new(ContextDirectories::default()))),
            user_id: process_user_id(),
            user_handle_id: process_user_id() as i32,
            services: Arc::new(ContextServiceCache::default()),
            outer_context: Arc::new(Mutex::new(None)),
            inner: Arc::new(NativeApplicationContextInner { storage: std::mem::ManuallyDrop::new(NativeApplicationContextInnerData {
                main_thread_handler: Default::default(),
                main_thread_context:Default::default(),
                main_thread_owner: Default::default(),
                ordered_broadcast_sender: Default::default(),
                registered_receiver_registrar: Default::default(),
                resource_context_authority: Default::default(),
                resource_package: Mutex::new(None),
                resource_application_info: Mutex::new(None),
                declared_view_constructors: Mutex::new(None),
                application: Default::default(),
                application_info: Mutex::new(None),
                application_instant_app: Mutex::new(None),
                activity_resource_policy: Mutex::new(None),
                service_bindings: Default::default(),
                receivers: Default::default(),
                state: Mutex::new(None),
                app_data: Mutex::new(Some(app_data)),
            }), }),
            storage_kind: ContextStorageKind::Default,
            context_flags: 0,
        })
    }

    /// Constructs the process Root Context with its original resident StrictMode owner.
    /// The Root image stays loaded for the process lifetime; all derived Contexts reuse
    /// these operations. The table is supplied before the Context is published.
    pub fn new_with_strict_mode(app_data: Arc<dyn NativeContextAppDataEffects>,
        operations: StrictModeVmOperations) -> Self {
        let mut context = Self::new(app_data);
        context.strict_mode_vm_operations = Some(operations);
        context
    }

    /// Builds a generation-bound LoadedApk context for a provider package loaded into this
    /// process (for example a shared-UID multiprocess provider). The caller supplies Package and
    /// AppData authority facts; this owner validates them and exposes no later arbitrary bind.
    pub fn new_loaded(
        app_data: Arc<dyn NativeContextAppDataEffects>,
        storage: ApplicationStorageData,
    ) -> Result<Self, String> {
        storage.validate()?;
        Ok(Self::from_fields(NativeApplicationContextFields {
            system_ui_anchor: None,
            escaped_window_root: None,
            base_package_name: Arc::new(Mutex::new(Some(storage.package_name.to_utf16_vec().into()))),
            strict_mode_vm_operations: None,
            attribution_tag: None,
            content_resolver: Arc::new(Mutex::new(None)),
            attribution_token: crate::native_attribution_source_client::default_token(),
            system_resources: Arc::new(Mutex::new(None)),
            visual: Arc::new(Mutex::new(context_visual::VisualState::default())),
            options: Arc::new(Mutex::new(ContextOptions::default())),
            autofill_client: Arc::new(Mutex::new(None)),
            shared_preferences_paths: Arc::new(Mutex::new(std::collections::HashMap::new())),
            directories: Arc::new(parking_lot::ReentrantMutex::new(std::cell::RefCell::new(ContextDirectories::default()))),
            user_id: storage.user_id,
            user_handle_id: storage.user_id as i32,
            services: Arc::new(ContextServiceCache::default()),
            outer_context: Arc::new(Mutex::new(None)),
            inner: Arc::new(NativeApplicationContextInner { storage: std::mem::ManuallyDrop::new(NativeApplicationContextInnerData {
                main_thread_handler: Default::default(),
                main_thread_context:Default::default(),
                main_thread_owner: Default::default(),
                ordered_broadcast_sender: Default::default(),
                registered_receiver_registrar: Default::default(),
                resource_context_authority: Default::default(),
                resource_package: Mutex::new(None),
                resource_application_info: Mutex::new(None),
                declared_view_constructors: Mutex::new(None),
                application: Default::default(),
                application_info: Mutex::new(None),
                application_instant_app: Mutex::new(None),
                activity_resource_policy: Mutex::new(None),
                service_bindings: Default::default(),
                receivers: Default::default(),
                state: Mutex::new(Some(LoadedApplicationContextState {
                    paths: ApplicationDataPaths::from_storage(&storage),
                    storage: Some(storage),
                })),
                app_data: Mutex::new(Some(app_data)),
            }), }),
            storage_kind: ContextStorageKind::Default,
            context_flags: 0,
        }))
    }

    /// Creates a process-local package Context from the original LoadedApk directory fields.
    /// A Storage receipt is not manufactured or queried when only ApplicationInfo is supplied.
    pub fn create_package_context_from_paths(&self, paths: ApplicationDataPaths,
        target_sdk: i32, debuggable: bool) -> Result<Self, String> {
        self.create_package_context_with_resources(paths, None, target_sdk, debuggable)
    }

    fn create_package_context_with_resources(&self, paths: ApplicationDataPaths,
        resource_package: Option<ResourcePackageInputs>, target_sdk: i32,
        debuggable: bool) -> Result<Self, String> {
        paths.validate()?;
        let resource_application = resource_package.is_some();
        let app_data = lock_unpoisoned(&self.inner.app_data).clone()
            .ok_or_else(|| "package Context requires the process local filesystem effect".to_owned())?;
        let user_id = paths.user_id;
        let (storage_kind, context_flags) = context_storage_flags(Some(&paths), 0);
        // Construct the actual returned Context's LoadedApk fields before
        // issuing its resolver reader. The parent may have a different package.
        let inner = Arc::new(NativeApplicationContextInner { storage: std::mem::ManuallyDrop::new(NativeApplicationContextInnerData {
            main_thread_handler: self.inner.main_thread_handler.clone(),
            main_thread_context:self.inner.main_thread_context.clone(),
            main_thread_owner: self.inner.main_thread_owner.clone(),
            ordered_broadcast_sender: self.inner.ordered_broadcast_sender.clone(),
            registered_receiver_registrar: self.inner.registered_receiver_registrar.clone(),
            resource_context_authority: self.inner.resource_context_authority.clone(),
            resource_package: Mutex::new(resource_package),
            resource_application_info: Mutex::new(None),
                declared_view_constructors: Mutex::new(None),
            application: Default::default(),
            application_info: Mutex::new(Some(LoadedApkApplicationInfoFields::partial(target_sdk, debuggable))),
            application_instant_app: Mutex::new(None),
            activity_resource_policy: Mutex::new(None),
            service_bindings: Default::default(),
            receivers: Default::default(),
            state: Mutex::new(Some(LoadedApplicationContextState { paths, storage: None })),
            app_data: Mutex::new(Some(app_data)),
        }), });
        Ok(Self::from_fields(NativeApplicationContextFields {
            system_ui_anchor: None,
            escaped_window_root: None,
            strict_mode_vm_operations: self.strict_mode_vm_operations,
            base_package_name: Arc::new(Mutex::new(lock_unpoisoned(&self.base_package_name).clone())),
            attribution_tag: self.attribution_tag.clone(),
            content_resolver: Self::content_resolver_field_from_parent(&self.content_resolver,
                self.attribution_tag(), None, user_id as i32, Some(target_sdk),
                Self::content_package_name_reader_from_fields(&inner)),
            attribution_token: crate::native_attribution_source_client::default_token(),
            system_resources: Arc::new(Mutex::new(None)),
            visual: Arc::new(Mutex::new(if resource_application {
                lock_unpoisoned(&self.visual).resource_application_derived()
            } else { lock_unpoisoned(&self.visual).inherited() })),
            options: Arc::new(Mutex::new(lock_unpoisoned(&self.options).clone())),
            autofill_client: Arc::new(Mutex::new(None)),
            shared_preferences_paths: Arc::new(Mutex::new(std::collections::HashMap::new())),
            directories: Arc::new(parking_lot::ReentrantMutex::new(std::cell::RefCell::new(ContextDirectories::default()))),
            user_id,
            user_handle_id: user_id as i32,
            services: Arc::new(ContextServiceCache::default()),
            outer_context: Arc::new(Mutex::new(None)),
            inner,
            storage_kind,
            context_flags,
        }))
    }

    pub fn data_paths_snapshot(&self) -> Result<ApplicationDataPaths, String> {
        lock_unpoisoned(&self.inner.state).as_ref().map(|state| state.paths.clone())
            .ok_or_else(|| "LoadedApk data paths are not bound".to_owned())
    }

    pub fn new_resource_loaded_apk(&self, inputs: ResourcePackageInputs)
        -> Result<ResourceOnlyLoadedApk, String> {
        let target_sdk = inputs.target_sdk;
        let debuggable = inputs.debuggable;
        let mut application_info = LoadedApkApplicationInfoFields::partial(target_sdk, debuggable);
        application_info.flags = inputs.public_flags;
        application_info.on_back_enabled = inputs.on_back_enabled;
        inputs.paths.validate()?;
        let app_data = lock_unpoisoned(&self.inner.app_data).clone()
            .ok_or_else(|| "package Context requires the process local filesystem effect".to_owned())?;
        let paths = inputs.paths.clone();
        Ok(ResourceOnlyLoadedApk(Arc::new(NativeApplicationContextInner { storage: std::mem::ManuallyDrop::new(NativeApplicationContextInnerData {
            main_thread_handler: self.inner.main_thread_handler.clone(),
            main_thread_context:self.inner.main_thread_context.clone(),
            main_thread_owner: self.inner.main_thread_owner.clone(),
            ordered_broadcast_sender: self.inner.ordered_broadcast_sender.clone(),
            registered_receiver_registrar: self.inner.registered_receiver_registrar.clone(),
            resource_context_authority: self.inner.resource_context_authority.clone(),
            resource_package: Mutex::new(Some(inputs)), resource_application_info: Mutex::new(None),
                declared_view_constructors: Mutex::new(None),
            application: Default::default(),
            application_info: Mutex::new(Some(application_info)),
            application_instant_app: Mutex::new(None), activity_resource_policy: Mutex::new(None),
            service_bindings: Default::default(), receivers: Default::default(),
            state: Mutex::new(Some(LoadedApplicationContextState { paths, storage: None })),
            app_data: Mutex::new(Some(app_data)),
        }), })))
    }

    fn resource_context(inner: Arc<NativeApplicationContextInner>, user_id: i32,
        parent: &Self, flags: u32) -> Self {
        let target_sdk = lock_unpoisoned(&inner.application_info).as_ref().map(|info| info.target_sdk);
        let (storage_kind, context_flags) = context_storage_flags(
            lock_unpoisoned(&inner.state).as_ref().map(|state| &state.paths), flags);
        let context_package_name = Self::content_package_name_reader_from_fields(&inner);
        Self::from_fields(NativeApplicationContextFields { system_ui_anchor: None, escaped_window_root: None,
            inner, user_id: user_id as u32, user_handle_id: user_id,
            base_package_name: Arc::new(Mutex::new(lock_unpoisoned(&parent.base_package_name).clone())),
            strict_mode_vm_operations: parent.strict_mode_vm_operations,
            attribution_tag: parent.attribution_tag.clone(),
            storage_kind, context_flags,
            content_resolver: Self::content_resolver_field_from_parent(&parent.content_resolver,
                parent.attribution_tag(), None, user_id, target_sdk, context_package_name),
            attribution_token: crate::native_attribution_source_client::default_token(),
            services: Arc::new(ContextServiceCache::default()), outer_context: Arc::new(Mutex::new(None)),
            system_resources: Arc::new(Mutex::new(lock_unpoisoned(&parent.system_resources).clone())),
            visual: Arc::new(Mutex::new(lock_unpoisoned(&parent.visual)
                .resource_application_derived())),
            options: Arc::new(Mutex::new(lock_unpoisoned(&parent.options).clone())),
            autofill_client: Arc::new(Mutex::new(None)),
            shared_preferences_paths: Arc::new(Mutex::new(std::collections::HashMap::new())),
            directories: Arc::new(parking_lot::ReentrantMutex::new(std::cell::RefCell::new(ContextDirectories::default()))) })
    }

    pub fn bind_resource_package(&self) -> Result<(), CallbackFailure> {
        let assets = lock_unpoisoned(&self.inner.resource_package).as_ref().map(|inputs| inputs.assets.clone())
            .ok_or_else(|| context_failure::boundary("resource-only Context has no LoadedApk ApplicationInfo"))?;
        self.bind_package_resources(&assets)
    }

    pub fn derive_system_package_context(&self, user_id: i32) -> Self {
        let context = Self::resource_context(Arc::clone(&self.inner), user_id, self, 0);
        *lock_unpoisoned(&context.system_resources) = lock_unpoisoned(&self.system_resources).clone();
        *lock_unpoisoned(&context.visual) = lock_unpoisoned(&self.visual).inherited();
        context
    }

    /// SystemServer construction form: getFilesDir remains fail-closed until AppData attaches.
    pub fn new_unattached() -> Self {
        Self::from_fields(NativeApplicationContextFields {
            system_ui_anchor: None,
            escaped_window_root: None,
            base_package_name: Arc::new(Mutex::new(None)),
            strict_mode_vm_operations: None,
            attribution_tag: None,
            content_resolver: Arc::new(Mutex::new(None)),
            attribution_token: crate::native_attribution_source_client::default_token(),
            system_resources: Arc::new(Mutex::new(None)),
            visual: Arc::new(Mutex::new(context_visual::VisualState::default())),
            options: Arc::new(Mutex::new(ContextOptions::default())),
            autofill_client: Arc::new(Mutex::new(None)),
            shared_preferences_paths: Arc::new(Mutex::new(std::collections::HashMap::new())),
            directories: Arc::new(parking_lot::ReentrantMutex::new(std::cell::RefCell::new(ContextDirectories::default()))),
            user_id: process_user_id(),
            user_handle_id: process_user_id() as i32,
            services: Arc::new(ContextServiceCache::default()),
            outer_context: Arc::new(Mutex::new(None)),
            inner: Arc::new(NativeApplicationContextInner { storage: std::mem::ManuallyDrop::new(NativeApplicationContextInnerData {
                main_thread_handler: Default::default(),
                main_thread_context:Default::default(),
                main_thread_owner: Default::default(),
                ordered_broadcast_sender: Default::default(),
                registered_receiver_registrar: Default::default(),
                resource_context_authority: Default::default(),
                resource_package: Mutex::new(None),
                resource_application_info: Mutex::new(None),
                declared_view_constructors: Mutex::new(None),
                application: Default::default(),
                application_info: Mutex::new(None),
                application_instant_app: Mutex::new(None),
                activity_resource_policy: Mutex::new(None),
                service_bindings: Default::default(),
                receivers: Default::default(),
                state: Mutex::new(None),
                app_data: Mutex::new(None),
            }), }),
            storage_kind: ContextStorageKind::Default,
            context_flags: 0,
        })
    }

    /// ContextImpl.createSystemContext on this same ActivityThread, independent of
    /// the bind application's Context/LoadedApk. LoadedApk(ActivityThread) creates
    /// ApplicationInfo(packageName="android"), with target/uid zero and null paths.
    /// Java class loading is not an Android dependency of this resource constructor.
    pub fn create_system_context_for_activity_thread(&self,
        construct_resolver: impl FnOnce(&Self) -> Result<(), CallbackFailure>)
        -> Result<Self, CallbackFailure> {
        let mut context = Self::new_unattached();
        context.strict_mode_vm_operations = self.strict_mode_vm_operations;
        *lock_unpoisoned(&context.base_package_name) = Some("android".to_utf16_vec().into());
        *lock_unpoisoned(&context.inner.state) = Some(LoadedApplicationContextState {
            paths: ApplicationDataPaths {
                package_name: "android".to_owned(), uid: 0, user_id: process_user_id(),
                package_generation: 0, data_dir: None, credential_protected_data_dir: None,
                device_protected_data_dir: None, default_to_device_protected_storage: false,
            },
            storage: None,
        });
        // Original new ApplicationInfo has target/flags/privateFlagsExt zero
        // and a null processName before the later Package installation.
        context.set_application_info_with_back_callback(0, false, false, 0, None);
        context.set_application_instant_app(false);
        if let Some(handler) = lock_unpoisoned(&self.inner.main_thread_handler).clone() {
            context.attach_main_thread_handler(&handler);
        } else {
            return Err(context_failure::boundary("ActivityThread H is not attached"));
        }
        *lock_unpoisoned(&context.inner.main_thread_owner) =
            lock_unpoisoned(&self.inner.main_thread_owner).clone();
        *lock_unpoisoned(&context.inner.main_thread_context)=
            lock_unpoisoned(&self.inner.main_thread_context).clone();
        // Both Contexts refer inward to the same allocating AT resource authority.
        *lock_unpoisoned(&context.inner.resource_context_authority) =
            lock_unpoisoned(&self.inner.resource_context_authority).clone();
        // This is an independent ContextImpl: its own ApplicationInfo has target 0,
        // while the bind application's Context/resolver need not exist yet. The
        // caller supplies the same AT routes at this constructor point, not a
        // resolver borrowed from the unfinished application Context.
        // Original constructor order: service cache/resolver before the explicit
        // setResources/updateConfiguration/type writes in createSystemContext.
        context.initialize_context_service_cache()?;
        construct_resolver(&context)?;
        context.bind_system_resources()?;
        Ok(context)
    }

    /// Attaches the one real AppData client after its AOSP owner reaches readiness.
    pub fn attach_app_data_effects(
        &self,
        app_data: Arc<dyn NativeContextAppDataEffects>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.app_data);
        if slot.is_some() {
            return Err("Context AppData effects were attached more than once".to_owned());
        }
        *slot = Some(app_data);
        Ok(())
    }

    /// ContextImpl.setResources for LoadedApk(ActivityThread)'s Resources.getSystem binding.
    /// Retains the real owner, then performs createSystemContext's original configuration update.
    pub fn bind_system_resources(&self) -> Result<(), CallbackFailure> {
        // This is the actual LoadedApk(ActivityThread) constructor path, before its
        // Resources.getSystem call. It is not inferred from a resource handle or package UID.
        self.set_system_application_resource_info(0, Vec::new());
        #[cfg(target_os = "android")]
        let resources = crate::native_system_resources::system_source()?;
        #[cfg(not(target_os = "android"))]
        let resources = native_system_resources_client::system_source()?;
        *lock_unpoisoned(&self.system_resources) = Some(ContextResources::System(resources.into()));
        let (configuration, metrics) = crate::native_resources_manager::system_context_inputs()
            .map_err(context_failure::boundary)?;
        crate::native_system_resources::update_system_configuration(&configuration, &metrics)?;
        lock_unpoisoned(&self.visual).kind = 4;
        Ok(())
    }

    /// ContextImpl.setResources retains the nullable Resources selected for this Context.
    /// Never substitutes Resources.getSystem when a package resource is unavailable.
    pub fn bind_package_resources(&self, facts: &PackageResourcesAssetFacts) -> Result<(), CallbackFailure> {
        let paths = self.data_paths_snapshot().map_err(context_failure::boundary)?;
        if facts.package_name() != paths.package_name || facts.user_id() != paths.user_id
            || facts.package_generation() != paths.package_generation {
            return Err(context_failure::boundary("Context and package Resources identities do not match"));
        }
        let resources = crate::native_resources_manager::get_package_resources(facts)?;
        *lock_unpoisoned(&self.system_resources) = resources.map(ContextResources::Package);
        Ok(())
    }

    /// LoadedApk.getResources returns its retained binding after the first construction.
    pub fn resources_are_bound(&self) -> bool {
        lock_unpoisoned(&self.system_resources).is_some()
    }
    /// Original LoadedApk's finite native View constructor metadata. Publication
    /// changes no Android readiness or component state; failed Application startup
    /// still has the same loaded class declarations on its next real attempt.
    pub fn install_declared_view_constructors(&self,
        constructors: Arc<dyn crate::native_view::DeclaredViewConstructors>) {
        let old = lock_unpoisoned(&self.inner.declared_view_constructors).replace(constructors);
        drop(old);
    }
    /// The retained constructors of this same loaded application image.
    pub fn declared_view_constructors(&self) -> Option<Arc<dyn crate::native_view::DeclaredViewConstructors>> {
        lock_unpoisoned(&self.inner.declared_view_constructors).clone()
    }
    /// Attaches this LoadedApk's declared Drawable constructor metadata to its
    /// same package Resources, retaining the original constructor/code source.
    /// A legally null Resources field is left unchanged.
    pub fn install_declared_drawable_constructor(&self,
        loader:Arc<dyn crate::native_graphics_drawable::DeclaredDrawableConstructor>)
        ->Result<(),CallbackFailure>{
        let resources=lock_unpoisoned(&self.system_resources).clone();
        if let Some(ContextResources::Package(resources))=resources{
            let view = resources.sdk_view();
            // The public projection pairs this same original read handle with its lease.
            unsafe{crate::native_system_resources::install_declared_drawable_constructor(view.as_handle(),loader)?;}
        }
        // A legal null Resources field is not dereferenced early by language
        // metadata setup. Original callers retain their own later NPE point.
        Ok(())
    }
    fn inherit_declared_drawable_constructor(&self,parent:&Self)->Result<(),CallbackFailure>{
        let original=lock_unpoisoned(&parent.system_resources).clone();
        let derived=lock_unpoisoned(&self.system_resources).clone();
        if let(Some(ContextResources::Package(original)),Some(ContextResources::Package(derived)))=(original,derived){
            let original_view = original.sdk_view();
            let derived_view = derived.sdk_view();
            // Both original Resources and their complete public SDK leases cover this call.
            unsafe{crate::native_system_resources::inherit_declared_drawable_constructor(original_view.as_handle(),derived_view.as_handle())?;}
        }
        Ok(())
    }

    fn system_resource_source(&self) -> Result<ContextResources, String> {
        lock_unpoisoned(&self.system_resources).clone()
            .ok_or_else(|| "Context Resources are not bound".to_owned())
    }

    // Typed Context convenience members dereference mResources at this point. The
    // getter above remains nullable; a missing receiver here is the original NPE,
    // not a not-bound diagnostic or a substituted System Resources instance.
    fn resource_source_for_member(&self)
        -> Result<ContextResources, native_system_resources_client::ResourceReadError> {
        Self::resource_member_from_field(&self.system_resources)
    }

    fn resource_member_from_field(field: &Arc<Mutex<Option<ContextResources>>>)
        -> Result<ContextResources, native_system_resources_client::ResourceReadError> {
        let resources = lock_unpoisoned(field).clone();
        resources.ok_or_else(|| {
            let failure = context_failure::null_pointer();
            native_system_resources_client::ResourceReadError { not_found: false,
                message: failure.to_string(),
                original: Some(native_binder_death::failure::callback_failure_local_exception(failure)) }
        })
    }

    /// Resources.getStringArray on this Context's actual retained ResourcesImpl.
    pub fn system_context_string_array(&self, resource_id: u32) -> Result<Vec<Option<String>>, String> {
        self.system_resource_source()?.string_array(resource_id)
    }

    /// Reads the Context's retained ResourcesImpl; its configuration is read live by the owner.
    pub fn system_context_string(&self, resource_id: u32) -> Result<String, String> {
        self.system_resource_source()?.string(resource_id)
    }

    pub fn context_string_with_argument(&self, id: u32, argument: &str) -> Result<String, String> {
        self.system_resource_source()?.string_with_argument(id, argument)
    }

    pub fn system_context_boolean(&self, resource_id: u32) -> Result<bool, String> {
        self.system_resource_source()?.boolean(resource_id)
    }

    /// Resources.getConfiguration().uiMode from this Context's retained ResourcesImpl.
    pub fn context_ui_mode(&self) -> Result<i32, String> {
        match self.system_resource_source()? {
            ContextResources::System(_) => Ok(crate::native_system_resources::configuration()?.ui_mode),
            ContextResources::Package(resources) => Ok(package_display_configuration(resources)?.ui_mode),
        }
    }

    /// WallpaperManager's first constructor resource read, from this retained ResourcesImpl.
    pub fn context_is_screen_wide_color_gamut(&self) -> Result<bool, String> {
        match self.system_resource_source()? {
            ContextResources::System(_) => Ok(crate::native_system_resources::configuration()?
                .is_screen_wide_color_gamut()),
            ContextResources::Package(resources) => Ok(package_display_configuration(resources)?
                .is_screen_wide_color_gamut()),
        }
    }

    pub fn context_integer(&self, resource_id: u32) -> Result<i32, String> {
        self.system_resource_source()?.integer(resource_id)
    }

    /// Resources.getFloat on this Context's actual binding, never a system-resource substitute.
    pub fn context_float(&self, id: u32) -> Result<f32, native_system_resources_client::ResourceReadError> {
        self.with_context_resources(|value| value.float(id), |value| value.float(id))
    }

    /// The caller's Resources.getValue/TYPE_FLOAT projection on this same binding.
    pub fn context_typed_float_or_nan(&self, id: u32) -> Result<f32, native_system_resources_client::ResourceReadError> {
        self.with_context_resources(|value| value.typed_float_or_nan(id), |value| value.typed_float_or_nan(id))
    }
    /// Resources.getInteger without erasing NotFoundException into a generic string failure.
    pub fn context_integer_classified(&self, id: u32) -> Result<i32, native_system_resources_client::ResourceReadError> {
        self.with_context_resources(|value| value.integer(id), |value| value.integer_classified(id))
    }

    /// Original one-call AssetManager int-array read on this Context's binding.
    pub fn context_int_array(&self, id: u32) -> Result<Vec<i32>, native_system_resources_client::ResourceReadError> {
        self.with_context_resources(|value| value.int_array(id), |value| value.int_array(id))
    }

    /// Retains NotFound classification for original callers which must not catch other failures.
    pub fn context_boolean_classified(&self, id: u32) -> Result<bool, native_system_resources_client::ResourceReadError> {
        Self::boolean_from_resources(&self.system_resources, id)
    }

    fn boolean_from_resources(field: &Arc<Mutex<Option<ContextResources>>>, id: u32)
        -> Result<bool, native_system_resources_client::ResourceReadError> {
        match Self::resource_member_from_field(field)? {
            ContextResources::System(_) => native_system_resources_client::system_boolean_classified(id),
            ContextResources::Package(value) => value.boolean_classified(id),
        }
    }

    /// Context-selected string, with the original NotFound distinction.
    pub fn context_string_classified(&self, id: u32) -> Result<String, native_system_resources_client::ResourceReadError> {
        match self.resource_source_for_member()? {
            ContextResources::System(_) => native_system_resources_client::system_string_classified(id),
            ContextResources::Package(value) => value.string_classified(id),
        }
    }

    fn with_context_resources<T>(&self,
        system: impl FnOnce(ResourceAssets) -> Result<T, native_framework_resources::PackageResourcesError>,
        package: impl FnOnce(native_system_resources_client::PackageResources) -> Result<T, native_system_resources_client::ResourceReadError>)
        -> Result<T, native_system_resources_client::ResourceReadError> {
        use native_system_resources_client::ResourceReadError;
        match self.resource_source_for_member()? {
            ContextResources::System(value) => system(value).map_err(|error| match error {
                native_framework_resources::PackageResourcesError::Original {
                    failure, not_found, ..
                } => ResourceReadError { not_found, message: failure.to_string(),
                    original: Some(native_binder_death::failure::callback_failure_local_exception(failure)) },
                error => ResourceReadError { original: None,
                    not_found: matches!(&error, native_framework_resources::PackageResourcesError::NotFound(_)),
                    message: error.to_string() },
            }),
            ContextResources::Package(value) => package(value),
        }
    }

    /// Original createPackageContext(flags=0) through the already-attached ActivityThread owner.
    pub fn create_package_context_resource_only(&self, package: &str, user_id: i32)
        -> Result<Option<Self>, CallbackFailure> {
        let authority = lock_unpoisoned(&self.inner.resource_context_authority)
            .as_ref().and_then(std::sync::Weak::upgrade)
            .ok_or_else(|| context_failure::boundary("Context ActivityThread resource route is unavailable"))?;
        authority.create_for_package(self, package, user_id)
    }

    /// Context.getResources as a retained reference for another original Framework owner.
    pub fn context_resources(&self)
        -> Result<Option<native_system_resources_client::Resources>, native_system_resources_client::ResourceReadError> {
        Ok(self.resources_field())
    }

    // ContextImpl.getResources returns the field itself, including a real null after
    // createResources failed with its original nullable result. The typed callers which
    // dereference it must perform their own NPE at that original call point; this read
    // must not substitute the parent/System Resources or raise the legacy binding error.
    fn resources_field(&self) -> Option<native_system_resources_client::Resources> {
        use native_system_resources_client::Resources;
        lock_unpoisoned(&self.system_resources).as_ref().map(|resources| match resources {
            ContextResources::System(_) => Resources::system(),
            ContextResources::Package(resources) => Resources::from_package(resources.clone()),
        })
    }

    /// Numeric/default TypedArray.getFloat projection without an owner-local resource cache.
    pub fn context_numeric_float_array(&self, id: u32, fallback: f32)
        -> Result<Vec<f32>, native_system_resources_client::ResourceReadError> {
        match self.resource_source_for_member()? {
            ContextResources::System(_) => native_system_resources_client::system_numeric_float_array(id, fallback),
            ContextResources::Package(value) => value.numeric_float_array(id, fallback),
        }
    }

    /// Resources.getDimensionPixelSize for this Context, retaining the exact NotFound category.
    pub fn context_dimension_pixel_size(&self, id: u32)
        -> Result<i32, native_system_resources_client::ResourceReadError> {
        match self.resource_source_for_member()? {
            ContextResources::System(_) => native_system_resources_client::system_dimension_pixel_size(id),
            ContextResources::Package(value) => value.dimension_pixel_size(id),
        }
    }

    /// Resources.getColor(id, null), without replacing the package's resource/overlay selection.
    pub fn context_color(&self, id: u32) -> Result<u32, native_system_resources_client::ResourceReadError> {
        match self.resource_source_for_member()? {
            ContextResources::System(_) => native_system_resources_client::system_color(id),
            ContextResources::Package(value) => value.color(id),
        }
    }

    /// Context.getDrawable: evaluate this Context's Resources before its actual Theme,
    /// then execute the original density-zero ResourcesImpl load. A resource-only clone
    /// or null-theme system loader cannot stand in for the ATMS UI Context's supplier.
    #[cfg(target_os = "android")]
    pub fn context_drawable(&self, id: u32)
        -> Result<Option<DrawableInstanceHandle>, CallbackFailure> {
        let resources = self.context_resources().map_err(|mut error| {
            match error.original.take() {
                Some(original) => native_binder_death::failure::status_to_callback_failure(
                    binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
                None => CallbackFailure::new(error),
            }
        })?;
        let theme = self.get_theme_classified()?;
        // Java evaluates the receiver first, then getTheme's argument, and only then
        // checks that receiver before invoking Resources.getDrawable.
        let resources = resources.ok_or_else(context_failure::null_pointer)?;
        unsafe { crate::native_system_resources::reference_drawable_for_density(
            resources.borrowed_handle(), id, 0, theme.borrowed_handle()) }
            .map_err(|mut error| match error.original.take() {
                Some(original) => native_binder_death::failure::status_to_callback_failure(
                    binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
                None => CallbackFailure::new(error),
            })
    }

    /// Resources.getDisplayMetrics().density; Accessibility applies its own fallback arithmetic.
    pub fn context_density(&self) -> Result<f32, native_system_resources_client::ResourceReadError> {
        match self.resource_source_for_member()? {
            ContextResources::System(_) => native_system_resources_client::system_density(),
            ContextResources::Package(value) => value.density(),
        }
    }

    /// Resources.getXml on the actual retained Context; no new AssetManager or private APK read.
    pub fn context_xml(&self, resource_id: u32)
        -> Result<native_system_resources_client::XmlResourceParser, String> {
        self.system_resource_source()?.xml(resource_id)
    }

    /// Same retained Resources.getXml, preserving the producer's original failure and cause.
    pub fn context_xml_classified(&self, resource_id: u32)
        -> Result<native_system_resources_client::XmlResourceParser, native_system_resources_client::ResourceReadError> {
        use native_system_resources_client::XmlResourceParser;
        match self.resource_source_for_member()? {
            ContextResources::System(_) => XmlResourceParser::system_classified(resource_id),
            ContextResources::Package(value) => value.xml_classified(resource_id),
        }
    }

    /// Resources.getAnimation through this same Context Resources, preserving the `anim` type.
    pub fn context_animation(&self, resource_id: u32)
        -> Result<native_system_resources_client::XmlResourceParser, String> {
        self.system_resource_source()?.animation(resource_id)
    }

    pub fn context_fraction(&self, resource_id: u32, base: i32, parent_base: i32)
        -> Result<f32, String> {
        self.system_resource_source()?.fraction(resource_id, base, parent_base)
    }

    /// Resources.getFraction preserving the original missing/type exception classification.
    pub fn context_fraction_classified(&self, id: u32, base: i32, parent_base: i32)
        -> Result<f32, native_system_resources_client::ResourceReadError> {
        self.with_context_resources(|value| value.fraction(id, base, parent_base),
            |value| value.fraction_classified(id, base, parent_base))
    }

    /// ContextImpl.createContextAsUser(user, 0) for the original android/system Context.
    /// This internal system-context form keeps the same LoadedApk/Resources and process
    /// identity. It creates fresh Context-local service and directory caches, without a
    /// Package reload, User existence query, or Storage readiness requirement. Non-system
    /// package Context creation still uses the distinct Package/LoadedApk construction path.
    pub fn create_system_context_as_user(&self, user_id: u32) -> Self {
        self.create_context_for_loaded_apk_with_attribution(user_id, self.attribution_tag(), None, 0)
    }

    /// ContextImpl.createPackageContextAsUser for the `android`/`system` special branch used
    /// by EventConditionProvider's per-profile CalendarTracker. The original constructor
    /// keeps this Context's LoadedApk and Resources, but allocates a distinct ContextImpl,
    /// ContentResolver, service cache and registration state for the selected UserHandle.
    /// No PackageManager lookup or NameNotFoundException occurs on this branch.
    pub fn create_package_context_as_user(&self, package: &str, flags: i32, user_id: i32)
        -> Result<Option<Self>, native_handler_runtime::CallbackFailure> {
        let unsupported = |message: String| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, message));
        if !matches!(package, "android" | "system") {
            // getPackageInfo(package, mResources.getCompatibilityInfo(), flags |
            // CONTEXT_REGISTER_PACKAGE, user), then the new ContextImpl's createResources.
            // CONTEXT_INCLUDE_CODE/IGNORE_SECURITY need the code-loading LoadedApk path.
            if flags & !0x04 != 0 {
                return Err(unsupported(format!(
                    "ContextImpl.createPackageContextAsUser package flags {flags:#x} require the include-code path")));
            }
            let user_id = u32::try_from(user_id).map_err(|_| unsupported(
                "ContextImpl.createPackageContextAsUser non-concrete UserHandle branch is unfinished".to_owned()))?;
            let resources = self.resources_field().ok_or_else(context_failure::null_pointer)?;
            let compatibility = unsafe {
                crate::native_system_resources::reference_compatibility(resources.borrowed_handle())
            }?;
            let authority = lock_unpoisoned(&self.inner.resource_context_authority)
                .as_ref().and_then(std::sync::Weak::upgrade).ok_or_else(||
                    context_failure::boundary("same ActivityThread resource package authority was released"))?;
            return authority.create_for_package_as_user(self, package, user_id as i32, flags as u32, compatibility);
        }
        if flags != 0 {
            return Err(unsupported(format!(
                "ContextImpl.createPackageContextAsUser system-package flags {flags:#x} are unfinished"
            )));
        }
        let user_id = u32::try_from(user_id).map_err(|_| unsupported(
            "ContextImpl.createPackageContextAsUser non-concrete UserHandle branch is unfinished".to_owned()))?;
        Ok(Some(self.create_context_for_loaded_apk_with_attribution(user_id,
            self.attribution_tag(), None, flags as u32)))
    }

    /// ContextImpl.createContextAsUser on this Context's OWN package. The
    /// selected UserTracker constructor passes flags=0 and a concrete current
    /// user; it uses the same ActivityThread mResourcePackages/LoadedApk route,
    /// not an android-package Context or this process's bound user ID.
    pub fn create_context_as_user(&self, user: i32, flags: i32)
        -> Result<Self, CallbackFailure> {
        let package = self.package_name();
        let restricted_resource_context = matches!(flags, 0x04 | 0x05);
        if matches!(package.as_str(), "android" | "system") {
            if user == -1 && flags == 0 {
                return Ok(self.create_system_context_for_all_users());
            }
            if restricted_resource_context && user >= 0 {
                return Ok(self.create_context_for_loaded_apk_with_attribution(
                    user as u32, self.attribution_tag(), None, flags as u32));
            }
            return self.create_package_context_as_user(&package, flags, user)?
                .ok_or_else(|| context_failure::illegal_state(&format!(
                    "Own package not found for user {user}: package={package}")));
        }
        if flags != 0 && !restricted_resource_context {
            return Err(context_failure::boundary(format!(
                "ContextImpl.createContextAsUser package flags {flags:#x} require the original include-code/flag construction path")));
        }
        let user_id = u32::try_from(user).map_err(|_| context_failure::boundary(
            "ContextImpl.createContextAsUser non-concrete package user is not implemented"))?;
        // Original mResources.getCompatibilityInfo is evaluated before the
        // ActivityThread getPackageInfo/PackageManager call. A later Resources
        // replacement does not retroactively change this LoadedApk argument.
        let resources = self.resources_field().ok_or_else(context_failure::null_pointer)?;
        let compatibility = unsafe {
            crate::native_system_resources::reference_compatibility(resources.borrowed_handle())
        }?;
        let authority = lock_unpoisoned(&self.inner.resource_context_authority)
            .as_ref().and_then(std::sync::Weak::upgrade).ok_or_else(||
                context_failure::boundary("same ActivityThread resource package authority was released"))?;
        authority.create_for_package_as_user(self, &package, user_id as i32, flags as u32, compatibility)?
            .ok_or_else(|| context_failure::illegal_state(&format!(
                "Own package not found for user {user}: package={package}")))
    }

    /// ContextImpl.createResources after the new ContextImpl constructor and
    /// getDisplayId. The container Resources compatibility is read again at
    /// this original argument point, independently from LoadedApk's argument.
    pub fn bind_resource_package_from_container(&self, parent: &Self)
        -> Result<(), CallbackFailure> {
        let display_id = parent.get_display_id().map_err(context_failure::boundary)?;
        let (token, override_display_id) = {
            let visual = lock_unpoisoned(&parent.visual);
            (visual.resource_token(), visual.force_display_override.then_some(display_id))
        };
        let resources = parent.resources_field().ok_or_else(context_failure::null_pointer)?;
        let compatibility = unsafe {
            crate::native_system_resources::reference_compatibility(resources.borrowed_handle())
        }?;
        // getSplitPaths(null) belongs to this returned LoadedApk. Its selected
        // facts were produced by the same Package authority; no bound-process
        // package or parent resource paths are substituted.
        let assets = lock_unpoisoned(&self.inner.resource_package).as_ref().map(|inputs| inputs.assets.clone()).ok_or_else(||
            context_failure::boundary("resource-only Context omitted its LoadedApk inputs"))?;
        let resources = crate::native_resources_manager::create_package_context_resources(
            &assets, token.as_ref(), override_display_id, compatibility)?;
        *lock_unpoisoned(&self.system_resources) = resources.map(ContextResources::Package);
        Ok(())
    }

    /// ContextImpl.createContextAsUser(UserHandle.ALL, 0) for the system package: one new
    /// Context and receiver dispatcher cache, same LoadedApk and Resources, signed mUser=-1.
    /// It is not a concrete-user Context for Package/Storage queries.
    pub fn create_system_context_for_all_users(&self) -> Self {
        self.create_context_for_loaded_apk_with_user(self.user_id, -1,
            self.attribution_tag(), None, 0)
    }

    /// ContextImpl.createConfigurationContext on this same LoadedApk/user. A display
    /// override adjusts only bounds before updateFrom; the derived Context has fresh
    /// services/receiver caches and retains the original token and class-loader inputs.
    pub fn create_configuration_context(&self, override_configuration: &Configuration)
        -> Result<Self, CallbackFailure> {
        let force_display = lock_unpoisoned(&self.visual).force_display_override;
        let adjusted = if force_display {
            let display = lock_unpoisoned(&self.visual).display.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut adjusted = Configuration::default();
            adjusted.window.bounds = crate::native_display_manager_global::display_adjustments(&display)
                .configuration().window.bounds;
            adjusted.update_from_owned(override_configuration,
                crate::native_activity_thread_package_manager::is_system())?;
            Some(adjusted)
        } else { None };
        let override_configuration = adjusted.as_ref().unwrap_or(override_configuration);
        let context = self.create_context_for_loaded_apk_with_user(self.user_id,
            self.user_handle_id, self.attribution_tag(), None, self.context_flags);
        {
            let original = lock_unpoisoned(&self.visual);
            let mut visual = lock_unpoisoned(&context.visual);
            *visual = original.attribution_derived();
            visual.is_configuration_based_context = true;
        }
        // Original field assignment precedes getDisplayId, even without a forced override.
        let display_id = self.get_display_id().map_err(context_failure::boundary)?;
        let override_display_id = force_display.then_some(display_id);
        let token = lock_unpoisoned(&self.visual).resource_token();
        let source = self.resources_field().ok_or_else(context_failure::null_pointer)?;
        let resources = unsafe {
            crate::native_resources_manager::create_configuration_resources(
                source.borrowed_handle(), token.as_ref(), override_display_id,
                override_configuration, || self.configuration_resource_assets())
        }?;
        // Original setResources accepts a nullable result; getResources fails only later.
        *lock_unpoisoned(&context.system_resources) = resources.map(ContextResources::Package);
        context.inherit_declared_drawable_constructor(self)?;
        Ok(context)
    }

    /// The original ContextImpl flag, retained on this same derived Context identity.
    pub fn is_configuration_based_context(&self) -> bool {
        lock_unpoisoned(&self.visual).is_configuration_based_context
    }

    /// SDK's same-object Configuration argument. Its source locale reconciliation
    /// occurs at updateFrom in the forced-display branch, or at ResourcesKey's
    /// original Configuration copy after compatibility/loaders/assets otherwise.
    pub fn create_configuration_context_object(&self,
        override_configuration: &crate::native_configuration::ConfigurationReference)
        -> Result<Self, CallbackFailure> {
        let force_display = lock_unpoisoned(&self.visual).force_display_override;
        let adjusted = if force_display {
            let display = lock_unpoisoned(&self.visual).display.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let mut adjusted = Configuration::default();
            adjusted.window.bounds = crate::native_display_manager_global::display_adjustments(&display)
                .configuration().window.bounds;
            let delta = override_configuration.copy_for_set_to()?;
            adjusted.update_from_owned(&delta,
                crate::native_activity_thread_package_manager::is_system())?;
            Some(adjusted)
        } else { None };
        let context = self.create_context_for_loaded_apk_with_user(self.user_id,
            self.user_handle_id, self.attribution_tag(), None, self.context_flags);
        {
            let original = lock_unpoisoned(&self.visual);
            *lock_unpoisoned(&context.visual) = original.attribution_derived();
            lock_unpoisoned(&context.visual).is_configuration_based_context = true;
        }
        let display_id = self.get_display_id().map_err(context_failure::boundary)?;
        let token = lock_unpoisoned(&self.visual).resource_token();
        let source = self.resources_field().ok_or_else(context_failure::null_pointer)?;
        let resources = unsafe {
            crate::native_resources_manager::create_configuration_resources_with(
                source.borrowed_handle(), token.as_ref(), force_display.then_some(display_id),
                || match adjusted { Some(value) => Ok(value),
                    None => override_configuration.copy_for_set_to() },
                || self.configuration_resource_assets())
        }?;
        *lock_unpoisoned(&context.system_resources) = resources.map(ContextResources::Package);
        context.inherit_declared_drawable_constructor(self)?;
        Ok(context)
    }

    /// ContextImpl.createAppContext: the same LoadedApk and Resources, but a fresh Context's
    /// service/directory caches. This must not clone the system Context's cache identities.
    /// Used by LoadedApk.makeApplicationInner and the default Service.createServiceBaseContext;
    /// their callers preserve their respective constructor/attach/publication order.
    pub fn create_application_context(&self) -> Result<Self, CallbackFailure> {
        // createAppContext has no container and ContextParams.EMPTY; unlike package/user/
        // configuration Context constructors it selects this LoadedApk's operation package
        // and clears the tag. The system-package-in-an-app case keeps the process package.
        extern "C" { fn getuid() -> u32; }
        let loaded_uid = lock_unpoisoned(&self.inner.state).as_ref()
            .map_or(1000, |state| state.paths.uid);
        let op_package = if loaded_uid == 1000 && unsafe { getuid() } != loaded_uid {
            lock_unpoisoned(&self.content_resolver).as_ref()
                .map(|resolver| resolver.attribution().calling_package.clone())
        } else { Some(self.package_name()) };
        let mut context = self.create_context_for_loaded_apk_with_attribution(process_user_id(),
            None, op_package, 0);
        // createAppContext uses container=null; it selects this LoadedApk's package
        // rather than carrying an earlier container's base package.
        *lock_unpoisoned(&context.base_package_name) = Some(self.package_name().to_utf16_vec().into());
        // createAppContext passes container=null; its initial display/token/override
        // fields are those of the fresh Context constructor, not its container's.
        context.visual = Arc::new(Mutex::new(context_visual::VisualState::default()));
        // Options are likewise constructor-null before AT's later bind assignment.
        context.options = Arc::new(Mutex::new(ContextOptions::default()));
        // ContextImpl.isSystemOrSystemUI is an original runtime/permission guard. It
        // must not be replaced with the package name, a system flag or process UID.
        // The AT getter reads the same published instance's mSystemThread field; a
        // null current ActivityThread returns the original false, not a new failure.
        let system_or_system_ui = if crate::native_activity_thread_package_manager::is_system() {
            true
        } else {
            let transaction = native_binder_process::BinderTransactionContext::capture();
            context.check_permission(Some("android.permission.STATUS_BAR_SERVICE"),
                transaction.calling_pid(), transaction.calling_uid() as i32)
                .map_err(native_binder_death::failure::status_to_callback_failure)? == 0
        };
        lock_unpoisoned(&context.visual).kind = if system_or_system_ui { 4 } else { 0 };
        Ok(context)
    }

    fn create_context_for_loaded_apk(&self, user_id: u32) -> Self {
        self.create_context_for_loaded_apk_with_attribution(user_id, self.attribution_tag(),
            None, self.context_flags)
    }

    fn create_context_for_loaded_apk_with_attribution(&self, user_id: u32,
        tag: Option<&str>, op_package: Option<String>, flags: u32) -> Self {
        self.create_context_for_loaded_apk_with_user(user_id, user_id as i32, tag, op_package, flags)
    }

    fn create_context_for_loaded_apk_with_user(&self, user_id: u32, user_handle_id: i32,
        tag: Option<&str>, op_package: Option<String>, flags: u32) -> Self {
        Self::context_for_loaded_apk_from_fields(ContextConstructorFields {
            base_package_name: &self.base_package_name,
            strict_mode_vm_operations: self.strict_mode_vm_operations,
            inner: &self.inner, resources: &self.system_resources,
            visual: &self.visual, options: &self.options,
            content_resolver: &self.content_resolver,
        }, user_id, user_handle_id, tag, op_package, flags)
    }

    /// installProvider's createPackageContext(CONTEXT_INCLUDE_CODE): independent ContextImpl
    /// fields around the SAME selected LoadedApk. Container attribution/options/display and
    /// operation package remain those of the original calling Context, not the target package.
    pub fn create_provider_package_context(&self, loaded: &Self) -> Self {
        Self::context_for_loaded_apk_from_fields(ContextConstructorFields {
            base_package_name: &self.base_package_name,
            strict_mode_vm_operations: self.strict_mode_vm_operations,
            inner: &loaded.inner,
            resources: &loaded.system_resources,
            visual: &self.visual,
            options: &self.options,
            content_resolver: &self.content_resolver,
        }, loaded.user_id, loaded.user_handle_id, self.attribution_tag(), None, 0x1)
    }

    fn context_for_loaded_apk_from_fields(parent: ContextConstructorFields<'_>,
        user_id: u32, user_handle_id: i32,
        tag: Option<&str>, op_package: Option<String>, flags: u32) -> Self {
        let (storage_kind, flags) = {
            let state = lock_unpoisoned(&parent.inner.state);
            context_storage_flags(state.as_ref().map(|state| &state.paths), flags)
        };
        Self::from_fields(NativeApplicationContextFields {
            user_id,
            system_ui_anchor: None,
            escaped_window_root: None,
            base_package_name: Arc::new(Mutex::new(lock_unpoisoned(parent.base_package_name).clone())),
            user_handle_id,
            strict_mode_vm_operations: parent.strict_mode_vm_operations,
            attribution_tag: tag.map(str::to_owned),
            content_resolver: Self::content_resolver_field_from_parent(parent.content_resolver,
                tag, op_package, user_handle_id,
                lock_unpoisoned(&parent.inner.application_info).as_ref().map(|info| info.target_sdk),
                Self::content_package_name_reader_from_fields(parent.inner)),
            attribution_token: crate::native_attribution_source_client::default_token(),
            system_resources: Arc::new(Mutex::new(lock_unpoisoned(parent.resources).clone())),
            visual: Arc::new(Mutex::new(lock_unpoisoned(parent.visual).inherited())),
            options: Arc::new(Mutex::new(lock_unpoisoned(parent.options).clone())),
            autofill_client: Arc::new(Mutex::new(None)),
            services: Arc::new(ContextServiceCache::default()),
            outer_context: Arc::new(Mutex::new(None)),
            shared_preferences_paths: Arc::new(Mutex::new(std::collections::HashMap::new())),
            directories: Arc::new(parking_lot::ReentrantMutex::new(std::cell::RefCell::new(ContextDirectories::default()))),
            inner: Arc::clone(parent.inner),
            storage_kind,
            context_flags: flags,
        })
    }

    pub fn create_credential_protected_storage_context(&self) -> Self {
        Self::from_fields(NativeApplicationContextFields {
            system_ui_anchor: None,
            escaped_window_root: None,
            base_package_name: Arc::new(Mutex::new(lock_unpoisoned(&self.base_package_name).clone())),
            strict_mode_vm_operations: self.strict_mode_vm_operations,
            attribution_tag: self.attribution_tag.clone(),
            content_resolver: self.new_content_resolver_field(self.attribution_tag(), None,
                self.user_handle_id, lock_unpoisoned(&self.inner.application_info).as_ref().map(|info| info.target_sdk)),
            attribution_token: crate::native_attribution_source_client::default_token(),
            system_resources: Arc::new(Mutex::new(lock_unpoisoned(&self.system_resources).clone())),
            visual: Arc::new(Mutex::new(lock_unpoisoned(&self.visual).inherited())),
            options: Arc::new(Mutex::new(lock_unpoisoned(&self.options).clone())),
            autofill_client: Arc::new(Mutex::new(None)),
            shared_preferences_paths: Arc::new(Mutex::new(std::collections::HashMap::new())),
            directories: Arc::new(parking_lot::ReentrantMutex::new(std::cell::RefCell::new(ContextDirectories::default()))),
            user_id: self.user_id,
            user_handle_id: self.user_handle_id,
            services: Arc::new(ContextServiceCache::default()),
            outer_context: Arc::new(Mutex::new(None)),
            inner: Arc::clone(&self.inner),
            storage_kind: ContextStorageKind::CredentialProtected,
            context_flags: (self.context_flags & !0x08) | 0x10,
        })
    }

    pub fn create_device_protected_storage_context(&self) -> Self {
        Self::from_fields(NativeApplicationContextFields {
            system_ui_anchor: None,
            escaped_window_root: None,
            base_package_name: Arc::new(Mutex::new(lock_unpoisoned(&self.base_package_name).clone())),
            strict_mode_vm_operations: self.strict_mode_vm_operations,
            attribution_tag: self.attribution_tag.clone(),
            content_resolver: self.new_content_resolver_field(self.attribution_tag(), None,
                self.user_handle_id, lock_unpoisoned(&self.inner.application_info).as_ref().map(|info| info.target_sdk)),
            attribution_token: crate::native_attribution_source_client::default_token(),
            system_resources: Arc::new(Mutex::new(lock_unpoisoned(&self.system_resources).clone())),
            visual: Arc::new(Mutex::new(lock_unpoisoned(&self.visual).inherited())),
            options: Arc::new(Mutex::new(lock_unpoisoned(&self.options).clone())),
            autofill_client: Arc::new(Mutex::new(None)),
            shared_preferences_paths: Arc::new(Mutex::new(std::collections::HashMap::new())),
            directories: Arc::new(parking_lot::ReentrantMutex::new(std::cell::RefCell::new(ContextDirectories::default()))),
            user_id: self.user_id,
            user_handle_id: self.user_handle_id,
            services: Arc::new(ContextServiceCache::default()),
            outer_context: Arc::new(Mutex::new(None)),
            inner: Arc::clone(&self.inner),
            storage_kind: ContextStorageKind::DeviceProtected,
            context_flags: (self.context_flags & !0x10) | 0x08,
        })
    }

    pub fn is_credential_protected_storage(&self) -> bool {
        self.storage_kind == ContextStorageKind::CredentialProtected
    }

    pub fn is_device_protected_storage(&self) -> bool {
        self.storage_kind == ContextStorageKind::DeviceProtected
    }

    /// ContextImpl.isRestricted reads this Context's constructor mFlags, not package security.
    pub fn is_restricted(&self) -> bool { self.context_flags & 0x04 != 0 }

    /// Original package comparison precedes CONTEXT_IGNORE_SECURITY. The operation package
    /// is this Context's immutable resolver attribution, not Binder calling identity.
    pub fn can_load_unsafe_resources(&self) -> Result<bool, CallbackFailure> {
        let package = self.package_name();
        let operation = self.op_package_name()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        Ok(package == operation || self.context_flags & 0x02 != 0)
    }

    pub fn bind(&self, storage: ApplicationStorageData) -> Result<(), String> {
        storage.validate()?;
        let mut state = lock_unpoisoned(&self.inner.state);
        if state.is_some() {
            return Err("LoadedApk storage data was bound more than once".to_owned());
        }
        *lock_unpoisoned(&self.base_package_name) = Some(storage.package_name.to_utf16_vec().into());
        *state = Some(LoadedApplicationContextState {
            paths: ApplicationDataPaths::from_storage(&storage),
            storage: Some(storage),
        });
        Ok(())
    }

    pub fn update(&self, storage: ApplicationStorageData) -> Result<(), String> {
        storage.validate()?;
        let mut state = lock_unpoisoned(&self.inner.state);
        let current = state
            .as_ref()
            .ok_or_else(|| "LoadedApk storage update arrived before bindApplication".to_owned())?;
        if current.paths.package_name != storage.package_name
            || current.paths.uid != storage.uid
            || current.paths.user_id != storage.user_id
            || storage.package_generation < current.paths.package_generation
            || current.storage.as_ref().map_or(false, |previous| {
                storage.storage_generation < previous.storage_generation
                    || (storage.package_generation == previous.package_generation
                        && storage.storage_generation == previous.storage_generation)
            })
        {
            return Err("stale or mismatched LoadedApk storage update".to_owned());
        }
        // LoadedApk replaces ApplicationInfo; it does not reset each ContextImpl.mFilesDir.
        // Existing Contexts retain their cached path. A newly constructed Context resolves the
        // new LoadedApk paths when first used; process restart creates fresh Contexts as well.
        *state = Some(LoadedApplicationContextState {
            paths: ApplicationDataPaths::from_storage(&storage),
            storage: Some(storage),
        });
        Ok(())
    }

    pub fn storage_snapshot(&self) -> Result<ApplicationStorageData, String> {
        lock_unpoisoned(&self.inner.state)
            .as_ref()
            .and_then(|state| state.storage.clone())
            .ok_or_else(|| "LoadedApk has no Storage receipt".to_owned())
    }

    pub fn optional_storage_snapshot(&self) -> Option<ApplicationStorageData> {
        lock_unpoisoned(&self.inner.state).as_ref().and_then(|state| state.storage.clone())
    }

    /// Original ContextImpl.getCacheDir, with the same mSync and lazily selected data path.
    pub fn get_cache_dir(&self) -> Result<PathBuf, CallbackFailure> {
        self.private_cache_directory(false)
    }

    /// Original ContextImpl.getCodeCacheDir, including its distinct inode xattr.
    pub fn get_code_cache_dir(&self) -> Result<PathBuf, CallbackFailure> {
        self.private_cache_directory(true)
    }

    fn private_cache_directory(&self, code_cache: bool) -> Result<PathBuf, CallbackFailure> {
        let directories = self.directories.lock();
        let missing = if code_cache { directories.borrow().code_cache.is_none() }
            else { directories.borrow().cache.is_none() };
        if missing {
            let state = lock_unpoisoned(&self.inner.state).as_ref().cloned()
                .ok_or_else(|| context_failure::boundary("Context.getCacheDir called before bindApplication"))?;
            let path = self.checked_data_directory(&state)?.join(if code_cache { "code_cache" } else { "cache" });
            let file = native_file_path_client::FilePath::from_native_path(&path)
                .map_err(context_failure::file_io)?;
            let mut fields = directories.borrow_mut();
            if code_cache { fields.code_cache_file = Some(file); fields.code_cache = Some(path); }
            else { fields.cache_file = Some(file); fields.cache = Some(path); }
        }
        let fields = directories.borrow();
        let path = (if code_cache { &fields.code_cache } else { &fields.cache }).as_ref()
            .expect("Context cache directory initialized above").clone();
        drop(fields);
        context_app_data_effects::ensure_private_cache_dir_exists(&path, code_cache)?;
        Ok(path)
    }

    /// Original getCacheDir File object, not a new File spelling per SDK consumer.
    pub fn get_cache_dir_file(&self) -> Result<native_file_path_client::FilePath, CallbackFailure> {
        self.get_cache_dir()?;
        let directories = self.directories.lock();
        let file = directories.borrow().cache_file.as_ref()
            .expect("same Context mCacheDir initialized above").clone();
        Ok(file)
    }

    /// Immutable getFilesDir path consumed by the original File(parent, child) constructor.
    pub fn files_directory_path(&self) -> Result<Vec<u16>, CallbackFailure> {
        let file = self.get_files_dir_file()?;
        Ok(file.as_utf16().to_vec())
    }

    /// SAME ContextImpl.mFilesDir File object. Its construction remains inside
    /// mSync and before ensurePrivateDirExists; every successful getter clones
    /// that original API retention, rather than allocating a new pathname File.
    pub fn get_files_dir_file(&self)->Result<native_file_path_client::FilePath,CallbackFailure>{
        self.get_files_dir()?;
        let directories=self.directories.lock();
        let file=directories.borrow().files_file.as_ref()
            .expect("same Context mFilesDir initialized above").clone();
        Ok(file)
    }

    pub fn get_files_dir(&self) -> Result<ContextFilesDirectoryFacts, CallbackFailure> {
        // ContextImpl holds mSync while selecting, caching, and ensuring mFilesDir. The effect is
        // local to this app process. A missing SYSTEM_UID directory also reports WTF while this
        // lock is held, which is why AMS must enqueue the report before touching other owners.
        let directories = self.directories.lock();
        // LoadedApk supplies the paths, but its lock is not ContextImpl.mSync. Do not hold
        // it across WTF or local filesystem effects and serialize unrelated Contexts.
        let state = lock_unpoisoned(&self.inner.state)
            .as_ref()
            .cloned()
            .ok_or_else(|| context_failure::boundary("Context.getFilesDir called before bindApplication"))?;
        // ContextImpl.getFilesDir has no UserManager/Storage readiness guard. In particular,
        // the CE guard of getSharedPreferences must not be applied to this operation.
        if directories.borrow().files.is_none() {
            let data_directory = self.checked_data_directory(&state)?;
            let storage_kind = match self.storage_kind {
                ContextStorageKind::Default if state.paths.default_to_device_protected_storage => {
                    ContextStorageKind::DeviceProtected
                }
                ContextStorageKind::Default => ContextStorageKind::CredentialProtected,
                kind => kind,
            };
            let directory=data_directory.join("files");
            let file=native_file_path_client::FilePath::from_native_path(&directory)
                .map_err(context_failure::file_io)?;
            // Original new File returns before mFilesDir publishes. Keep both
            // the existing internal facts and that same public File retention.
            let mut fields=directories.borrow_mut();
            fields.files_file=Some(file);
            fields.files=Some(ContextDirectory{directory,data_directory,storage_kind});
        }
        let cached = directories.borrow().files.as_ref()
            .expect("Context files directory initialized above").clone();
        let data_directory = cached.data_directory.clone();
        let directory = cached.directory.clone();
        let resolved_kind = cached.storage_kind;
        let paths = &state.paths;
        let app_data = lock_unpoisoned(&self.inner.app_data)
            .clone()
            .ok_or_else(|| context_failure::boundary("Context app-data effects are not attached"))?;
        let request = EnsurePrivateDirectoryRequest {
            package_name: paths.package_name.clone(),
            uid: paths.uid,
            user_id: paths.user_id,
            package_generation: paths.package_generation,
            storage_kind: resolved_kind,
            data_directory,
            directory: directory.clone(),
            mode: PRIVATE_FILES_DIRECTORY_MODE,
        };
        let receipt = app_data.ensure_private_directory(&request)?;
        if receipt.directory != directory {
            return Err(context_failure::boundary("Context app-data effect returned a different directory"));
        }
        Ok(ContextFilesDirectoryFacts {
            package_name: paths.package_name.clone(),
            uid: paths.uid,
            user_id: paths.user_id,
            package_generation: paths.package_generation,
            storage_kind: resolved_kind,
            storage_receipt: state.storage.as_ref().map(|storage| ContextStorageReceipt {
                generation: storage.storage_generation,
                credential_encrypted_storage_unlocked: storage.credential_encrypted_storage_unlocked,
                app_data_prepared: match resolved_kind {
                    ContextStorageKind::CredentialProtected => storage.credential_protected_data_prepared,
                    ContextStorageKind::DeviceProtected => storage.device_protected_data_prepared,
                    ContextStorageKind::Default => unreachable!(),
                },
            }),
            path: receipt.directory,
        })
    }

    /// Narrow view used by consumers such as LocalTransport without exposing LoadedApk mutation.
    pub fn credential_protected_files_directory(
        &self,
    ) -> Result<ContextFilesDirectoryFacts, CallbackFailure> {
        self.create_credential_protected_storage_context()
            .get_files_dir()
    }
}

impl crate::native_window_manager_impl::WindowManagerContext for NativeApplicationContext {
    fn with_metrics_configuration(&self,
        read: &mut dyn FnMut(&crate::native_configuration::ConfigurationReference)
            -> crate::native_window_manager_impl::MetricsConfiguration)
        -> Result<crate::native_window_manager_impl::MetricsConfiguration, CallbackFailure> {
        crate::native_resources_manager::with_object_monitor(|| {
            let resources = self.resources_field().ok_or_else(context_failure::null_pointer)?;
            let configuration = unsafe { crate::native_system_resources::reference_configuration_object(
                resources.borrowed_handle()) }.map_err(|error| error.into_callback_failure())?;
            Ok(read(&configuration))
        })
    }
    fn metrics_token(&self) -> Result<Option<binder::SpIBinder>, CallbackFailure> {
        Ok(lock_unpoisoned(&self.visual).resource_token())
    }
    fn metrics_display_id(&self) -> Result<i32, CallbackFailure> {
        self.get_display_id().map_err(context_failure::boundary)
    }
    fn root_view_context(self: Arc<Self>) -> Result<Arc<dyn crate::native_view::ViewContext>, CallbackFailure> {
        // WindowManagerImpl's mContext is this original ContextImpl, not its
        // outer Activity or View's DecorContext. The facet stores an inward edge;
        // the real Root acquires this Context's full outward lease at construction.
        Ok(self.inflation_context())
    }
    fn display_no_verify(&self)
        -> Result<Option<native_display_client::Display>, CallbackFailure> {
        self.get_display_no_verify().map_err(context_failure::boundary)
    }
    fn user_id(&self) -> i32 { NativeApplicationContext::user_id(self) as i32 }
    fn window_provider(&self)
        -> Option<&dyn crate::native_window_manager_impl::WindowProviderTypeCheck> {
        // This allocating type is original ContextImpl, which does not implement
        // WindowProvider. No WindowContext or WindowProviderService producer is
        // represented by this concrete facade.
        None
    }
}

/// Original ContextImpl projected to the inflater's same-platform class facet.
/// The cached service retains the facet, not a strong cache -> Context -> cache
/// cycle. Escaped/in-flight references separately retain the exact Context Arc.
#[derive(Clone)]
struct ContextInflationProjection {
    context: std::sync::Weak<NativeApplicationContext>,
    // Only an escaping explicit constructor argument holds the allocating
    // Context wrapper here. Cached inflater facets remain inward/weak.
    _constructor_anchor:Option<Arc<NativeApplicationContext>>,
    // The original mOuterContext member is inward, not an APP root stored in
    // its own cached service. Escaping calls retain this same actual object.
    outer_application: Option<ApplicationContext>,
}
impl ContextInflationProjection {
    fn context(&self) -> Result<Arc<NativeApplicationContext>, CallbackFailure> {
        self.context.upgrade().ok_or_else(|| context_failure::boundary(
            "original inflater lost its retained Context allocation"))
    }

    fn assert_configuration(&self, method: &str) -> Result<(), CallbackFailure> {
        let context = self.context()?;
        crate::native_strictmode_runtime::NativeStrictMode::assert_configuration_context(
            method,
            || Ok(context.is_configuration_context()),
            || match self.outer_application {
                Some(application) => crate::native_activity_thread_runtime::application_object_to_string(application),
                None => context.context_impl_to_string(),
            },
        )
    }
}
impl NativeApplicationContext {
    fn context_impl_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        let identity = native_object_sdk::hash_code(&lock_unpoisoned(&self.visual).identity_hash);
        native_object_sdk::default_to_string("android.app.ContextImpl", identity)
    }

    /// Same original Context object, not a clone of its mutable fields or a new
    /// service owner. Called only while the actual Context Arc is retained.
    pub fn inflation_context(self: Arc<Self>) -> Arc<dyn crate::native_view::ViewContext> {
        Arc::new(ContextInflationProjection {
            context: Arc::downgrade(&self), outer_application: None,_constructor_anchor:None,
        })
    }
    /// Original ContextImpl used by the SystemUiContext Dialog constructor,
    /// projected to its SAME Window methods. The constructor's Context field
    /// retains this real allocation; cached inflater projections stay inward.
    pub fn window_context(self: Arc<Self>) -> Arc<dyn crate::native_window::WindowContext> {
        Arc::new(ContextInflationProjection {
            context: Arc::downgrade(&self), outer_application: None,
            _constructor_anchor: Some(self),
        })
    }
    /// Original Context.assertRuntimeOverlayThemable: identity against the
    /// one Resources.getSystem singleton, not a configuration/UI-flag guess.
    pub fn assert_runtime_overlay_themable(&self) -> Result<(), CallbackFailure> {
        let resources = self.resources_field();
        let _system = crate::native_system_resources::system_reference()
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        if resources.as_ref().map_or(false, |resources| resources.borrowed_handle().is_null()) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Non-UI context used to display UI; get a UI context from ActivityThread#getSystemUiContext()"
                    .to_utf16_vec())));
        }
        Ok(())
    }

}
impl crate::native_view_configuration::ConfigurationContext for ContextInflationProjection {
    unsafe fn assert_configuration_context(&self, method: &str) -> Result<(), CallbackFailure> {
        self.assert_configuration(method)
    }
    unsafe fn configuration_resources(&self)
        -> Result<native_system_resources_client::Resources, CallbackFailure> {
        self.context()?.resources_field().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    fn configuration_display_id(&self) -> Result<i32, CallbackFailure> {
        self.context()?.get_display_id().map_err(context_failure::boundary)
    }
}
impl crate::native_view::ViewContext for ContextInflationProjection {
    fn dialog_window_context(&self) -> Result<Option<Arc<dyn crate::native_window::WindowContext>>, CallbackFailure> {
        Ok(Some(Arc::new(self.clone())))
    }
    fn application_package_manager(&self) -> Result<Option<NativeContextPackageManager>, CallbackFailure> {
        self.context()?.package_manager().map_err(native_binder_failure_sdk::status_to_callback_failure)
    }

    unsafe fn start_activity(&self, intent: &native_application_abi::Reference)
        -> Result<(), crate::native_activity::StartActivityError> {
        let base = self.context()?;
        crate::native_activity::activity_launch::start_context_activity(self, &base, intent)
    }

    unsafe fn declared_view_constructors(&self)
        -> Result<Option<Arc<dyn crate::native_view::DeclaredViewConstructors>>, CallbackFailure> {
        Ok(self.context()?.declared_view_constructors())
    }
    fn audio_manager(&self) -> Result<Option<Arc<dyn crate::native_audio_manager_client::AudioManagerForView>>, CallbackFailure> {
        crate::native_context_theme_wrapper::BaseContext::audio_manager(self.context()?.as_ref())
    }
    fn sensor_manager(&self,create:&crate::native_sensor_manager_reference::SensorManagerFactory)
        ->Result<Option<crate::native_sensor_manager_reference::SensorManagerReference>,CallbackFailure>{self.context()?.sensor_manager_from_factory(create)}
    fn user_id(&self)->Result<i32,CallbackFailure>{crate::native_context_theme_wrapper::BaseContext::user_id(self.context()?.as_ref())}
fn window_manager_reference(&self)->Result<Option<Reference>,CallbackFailure>{self.context()?.window_manager().map(|manager|Some(unsafe{manager.sdk_reference()}))}
    fn display(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{self.context()?.get_display()}
    fn display_no_verify(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{crate::native_context_theme_wrapper::BaseContext::display_no_verify(self.context()?.as_ref())}
    fn search_manager(&self)->Result<Option<::native_search_manager_client::SearchManager>,CallbackFailure>{
        crate::native_context_theme_wrapper::BaseContext::search_manager(self.context()?.as_ref())
    }
    fn app_widget_manager(&self)->Result<Option<::native_context_sdk_abi::AppWidgetManagerHandle>,CallbackFailure>{
        crate::native_context_theme_wrapper::BaseContext::app_widget_manager(self.context()?.as_ref())
    }
    fn autofill_manager(&self)
        -> Result<Option<crate::native_autofill_manager_reference::AutofillManagerReference>, CallbackFailure> {
        self.context()?.autofill_manager()
    }
    fn text_classification_settings(&self)
        -> Result<Arc<crate::native_text_classification_constants::TextClassificationConstants>, CallbackFailure> {
        self.context()?.text_classification_settings()
    }
    unsafe fn bind_service(&self, intent: Option<&native_application_abi::Reference>,
        connection: Option<&native_context_sdk::ServiceConnection>, flags: i32)
        -> Result<bool, CallbackFailure> {
        self.context()?.bind_service_sdk(intent, connection, flags)
    }
    unsafe fn unbind_service(&self, connection: Option<&native_context_sdk::ServiceConnection>)
        -> Result<(), CallbackFailure> { self.context()?.unbind_service_sdk(connection) }
    fn accessibility_manager(&self)->Result<Option<native_accessibility_manager_client::AccessibilityManager>,CallbackFailure>{
        NativeApplicationContext::accessibility_manager(self.context()?.as_ref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn register_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        registration: native_context_sdk::ReceiverRegistrationSpec,
        handler: Option<&native_handler_runtime::Handler>)
        -> Result<Option<native_context_sdk::Intent>, CallbackFailure> {
        crate::native_context_theme_wrapper::BaseContext::register_receiver(self.context()?.as_ref(), receiver, registration, handler)
    }
    fn unregister_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject)
        -> Result<(), CallbackFailure> {
        crate::native_context_theme_wrapper::BaseContext::unregister_receiver(self.context()?.as_ref(), receiver)
    }
    fn context_class(&self)->Result<crate::native_view::context_class_metadata::ContextClass,CallbackFailure>{
        let (name, is_wrapper) = match self.outer_application {
            Some(application) => {
                (crate::native_activity_thread_runtime::application_declared_class_name(application), true)
            }
            None => ("android.app.ContextImpl".to_utf16_vec(), false),
        };
        Ok(crate::native_view::context_class_metadata::ContextClass{
            name: Arc::new(name), is_wrapper, component: None,
        })
    }
    unsafe fn wrapper_base_context(&self) -> Result<Option<(Arc<dyn crate::native_view::ViewContext>,
        native_application_abi::SharedReference)>, CallbackFailure> {
        let application = self.outer_application.ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let base = application.inherited_base_context()?;
        let reference = base.clone().context_reference();
        Ok(Some((base.view_context()?, reference)))
    }
    fn application_context_sdk(&self)->Result<Option<native_application_abi::ApplicationContextResult>,CallbackFailure>{
        crate::native_context_theme_wrapper::BaseContext::application_context_sdk(self.context()?.as_ref())
    }
    unsafe fn layout_inflater_reference(&self)
        -> Result<native_application_abi::Reference, CallbackFailure> {
        self.context()?.application_layout_inflater()?.reference().map(|value| value.as_reference())
    }
    unsafe fn wallpaper_manager(&self)
        ->Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>,CallbackFailure>{
        crate::native_context_theme_wrapper::BaseContext::wallpaper_manager(self.context()?.as_ref())
    }
    fn content_resolver(&self) -> Result<native_application_abi::ContentResolver, CallbackFailure> {
        match self.outer_application {
            Some(application) => {
                // This is the actual allocator-issued attached Application
                // Context, not a cast of retained_context().data.
                let context = application.actual_application()?.context_reference()?;
                let resolver = native_context_content_sdk::content_resolver(&context)
                    .map_err(|cause| cause.into_callback_failure())?;
                let client = resolver.resolver_client();
                let reference = client.as_c_reference();
                unsafe { (reference.retain)(reference.data) };
                Ok(reference)
            }
            None => crate::native_context_theme_wrapper::BaseContext::content_resolver(self.context()?.as_ref()),
        }
    }
    fn op_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.context()?.op_package_name().map(|package| Some(package.to_utf16_vec()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn next_autofill_id(&self) -> Result<i32, CallbackFailure> {
        Ok(next_context_autofill_id())
    }
    fn back_activity_info(&self) -> Result<Option<Option<(bool, bool)>>, CallbackFailure> {
        // This facet is the original ContextImpl, not its outer Activity.
        // ContextWrapper facets unwrap/delegate before reaching this fact.
        Ok(None)
    }
    fn application_predictive_back_enabled(&self) -> Result<bool, CallbackFailure> {
        self.context()?.application_on_back_invoked_callback_enabled()
    }
    fn content_capture_options(&self)
        -> Result<Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>, CallbackFailure> {
        Ok(self.context()?.content_capture_options())
    }
    fn update_display(&self, display_id: i32) -> Result<(), CallbackFailure> {
        self.context()?.update_display(display_id)
    }
    fn main_thread_handler(&self) -> Result<Option<native_handler_runtime::Handler>, CallbackFailure> {
        self.context()?.main_thread_handler().map(Some)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        Ok(Some(self.context()?.package_name().to_utf16_vec()))
    }
    fn package_manager(&self)
        -> Result<Option<native_package_manager_reference::PackageManagerReference>, CallbackFailure> {
        self.context()?.package_manager().map(|manager| manager.map(|manager| manager.reference()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn base_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        Ok(self.context()?.base_package_name())
    }
    fn input_method_manager(&self)
        -> Result<Option<crate::native_input_method_manager_reference::InputMethodManagerReference>, CallbackFailure> {
        self.context()?.input_method_manager()
    }
    /// Same original Context IMM through its allocating owner's SDK projection.
    fn input_method_manager_sdk(&self) -> Result<Option<native_input_method_manager_client::InputMethodManager>, CallbackFailure>{
        self.context()?.input_method_manager_sdk()
    }

    fn is_configuration_context(&self) -> Result<bool, CallbackFailure> {
        Ok(self.context()?.is_configuration_context())
    }
    fn default_theme_resource(&self, resource: u32) -> Result<u32, CallbackFailure> {
        crate::native_context_theme_wrapper::BaseContext::default_theme_resource(
            self.context()?.as_ref(), resource)
    }
    unsafe fn wrap_theme(self: Arc<Self>, resource: u32)
        -> Result<Arc<dyn crate::native_view::ViewContext>, CallbackFailure> {
        crate::native_context_theme_wrapper::InflationThemeContext::new(self, resource)
            .map(|context| context as Arc<dyn crate::native_view::ViewContext>)
    }
    fn accessibility_constructor_context(&self)
        -> Result<Arc<dyn native_accessibility_manager_client::ConstructorContext + Send + Sync>, CallbackFailure> {
        Ok(self.context()?)
    }
    unsafe fn assert_layout_inflater_context(&self) -> Result<(), CallbackFailure> {
        self.assert_configuration("LayoutInflater")
    }
    fn retained_context(&self) -> Result<native_application_abi::SharedReference, CallbackFailure> {
        let context = self.context()?;
        Ok(match self.outer_application {
            Some(application) => application.shared_reference(),
            None => context.shared_context_reference(),
        })
    }
    unsafe fn view_resources(&self) -> Result<Option<native_system_resources_client::Resources>, CallbackFailure> {
        match self.outer_application {
            Some(application) => application.actual_application()?.application_resources(),
            None => Ok(self.context()?.resources_field()),
        }
    }
    unsafe fn view_theme(&self) -> Result<Option<native_system_resources_client::Theme>, CallbackFailure> {
        self.context()?.get_theme_classified().map(Some)
    }
    fn application_target_sdk(&self) -> Result<i32, CallbackFailure> {
        self.context()?.application_target_sdk().map_err(context_failure::boundary)
    }
    fn application_flags(&self) -> Result<u32, CallbackFailure> { self.context()?.application_flags() }
    fn is_restricted(&self) -> Result<bool, CallbackFailure> {
        Ok(self.context()?.is_restricted())
    }
    fn can_load_unsafe_resources(&self) -> Result<bool, CallbackFailure> {
        self.context()?.can_load_unsafe_resources()
    }
    fn autofill_compatibility_enabled(&self) -> Result<bool, CallbackFailure> {
        Ok(self.context()?.autofill_options().as_ref().map_or(false, |options| options.compat_mode_enabled))
    }
    unsafe fn accessibility_enabled(&self) -> Result<bool, CallbackFailure> {
        crate::native_view::context_accessibility_enabled(self, self.context()?)
    }
}

// Same allocating ContextImpl facet. Theme/resources/services stay in the
// existing Context and CachedServiceFetcher; no Dialog-specific cache is made.
impl crate::native_window::WindowContext for ContextInflationProjection {
    fn view_context(&self) -> Result<Arc<dyn crate::native_view::ViewContext>, CallbackFailure> {
        Ok(Arc::new(self.clone()))
    }
    fn context_reference(&self) -> Result<Reference, CallbackFailure> {
        crate::native_view::ViewContext::retained_context(self).map(native_application_abi::SharedReference::into_reference)
    }
    fn package_name(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(crate::native_context_theme_wrapper::BaseContext::package_name(self.context()?.as_ref())?
            .to_utf16_vec())
    }
    fn application_context(&self) -> Result<Option<crate::native_context_theme_wrapper::ApplicationContextReference>, CallbackFailure> {
        crate::native_context_theme_wrapper::BaseContext::application_context(self.context()?.as_ref())
    }
    fn display_no_verify(&self) -> Result<Option<native_display_client::Display>, CallbackFailure> {
        self.context()?.get_display_no_verify().map_err(context_failure::boundary)
    }
    fn is_ui_context(&self) -> Result<bool, CallbackFailure> { Ok(self.context()?.is_ui_context()) }
    unsafe fn resources(&self) -> Result<Option<native_system_resources_client::Resources>, CallbackFailure> {
        crate::native_view::ViewContext::view_resources(self)
    }
    unsafe fn window_style(&self) -> Result<native_system_resources_client::ThemedTypedArray, CallbackFailure> {
        crate::native_view::ViewContext::view_theme(self)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .obtain_styled_attributes_null_classified(&native_system_resources_client::styleables::WINDOW, 0, 0)
    }
    unsafe fn layout_inflater(&self) -> Result<Arc<crate::native_layout_inflater::LayoutInflater>, CallbackFailure> {
        self.context()?.application_layout_inflater()
    }
    fn global_setting(&self, name: &str, fallback: i32) -> Result<i32, CallbackFailure> {
        crate::native_context_theme_wrapper::BaseContext::global_setting(self.context()?.as_ref(), name, fallback)
    }
    fn has_picture_in_picture_feature(&self) -> Result<bool, CallbackFailure> {
        crate::native_context_theme_wrapper::BaseContext::has_system_feature(self.context()?.as_ref(), "android.software.picture_in_picture")
    }
    unsafe fn context_color(&self, id: u32) -> Result<i32, CallbackFailure> {
        let resources = crate::native_view::ViewContext::view_resources(self)?;
        let theme = crate::native_view::ViewContext::view_theme(self)?;
        resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .color_with_theme(id, theme.as_ref()).map(|color| color as i32)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
    }
    unsafe fn context_drawable(&self, id: u32) -> Result<Option<DrawableInstanceHandle>, CallbackFailure> {
        let resources = crate::native_view::ViewContext::view_resources(self)?;
        let theme = crate::native_view::ViewContext::view_theme(self)?;
        crate::native_system_resources::reference_drawable_for_density(
            resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?.borrowed_handle(),
            id, 0, theme.as_ref().map_or(std::ptr::null(), native_system_resources_client::Theme::borrowed_handle))
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
    }
    fn has_watch_feature(&self) -> Result<bool, CallbackFailure> {
        crate::native_context_theme_wrapper::BaseContext::has_system_feature(self.context()?.as_ref(), "android.hardware.type.watch")
    }
}

impl crate::native_context_theme_wrapper::BaseContext for NativeApplicationContext {
    fn audio_manager(&self) -> Result<Option<Arc<dyn crate::native_audio_manager_client::AudioManagerForView>>, CallbackFailure> {
        Ok(Some(self.services.audio_for_view(self)))
    }
    fn sensor_manager(&self,create:&crate::native_sensor_manager_reference::SensorManagerFactory)
        ->Result<Option<crate::native_sensor_manager_reference::SensorManagerReference>,CallbackFailure>{self.sensor_manager_from_factory(create)}
    fn launcher_apps(&self)->Result<Option<::native_context_sdk::LauncherApps>,CallbackFailure>{
        NativeApplicationContext::launcher_apps(self)
            .map(|manager|Some(manager.into_sdk()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn search_manager(&self)->Result<Option<::native_search_manager_client::SearchManager>,CallbackFailure>{
        NativeApplicationContext::search_manager(self)
            .map(|manager| manager.map(crate::native_search_manager::ManagerLease::into_sdk))
    }
    fn autofill_manager(&self)
        -> Result<Option<crate::native_autofill_manager_reference::AutofillManagerReference>, CallbackFailure> {
        NativeApplicationContext::autofill_manager(self)
    }
    fn content_capture_manager(&self)
        -> Result<Option<native_application_abi::Reference>, CallbackFailure> {
        NativeApplicationContext::content_capture_manager(self)
    }
    fn text_classification_settings(&self)
        -> Result<Arc<crate::native_text_classification_constants::TextClassificationConstants>, CallbackFailure> {
        NativeApplicationContext::text_classification_settings(self)
    }
    unsafe fn bind_service(&self, intent: Option<&native_application_abi::Reference>,
        connection: Option<&native_context_sdk::ServiceConnection>, flags: i32)
        -> Result<bool, CallbackFailure> { self.bind_service_sdk(intent, connection, flags) }
    unsafe fn unbind_service(&self, connection: Option<&native_context_sdk::ServiceConnection>)
        -> Result<(), CallbackFailure> { self.unbind_service_sdk(connection) }
    fn accessibility_manager(&self)->Result<Option<native_accessibility_manager_client::AccessibilityManager>,CallbackFailure>{
        NativeApplicationContext::accessibility_manager(self).map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn view_context(self:Arc<Self>)->Result<Arc<dyn crate::native_view::ViewContext>,CallbackFailure>{
        Ok(self.inflation_context())
    }
    fn attribution_source(&self)
        -> Result<framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState,
            CallbackFailure> {
        NativeApplicationContext::attribution_source(self)
    }
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn back_activity_info(&self) -> Result<Option<Option<(bool, bool)>>, CallbackFailure> {
        // This actual implementation is ContextImpl, not its mOuterContext or an
        // Activity subclass. Checker stops unwrapping here, before its app-info read.
        Ok(None)
    }
    fn op_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        NativeApplicationContext::op_package_name(self)
            .map(|package| Some(package.to_utf16_vec()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn next_autofill_id(&self) -> Result<i32, CallbackFailure> {
        Ok(next_context_autofill_id())
    }
    fn register_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject,
        registration: native_context_sdk::ReceiverRegistrationSpec,
        handler: Option<&native_handler_runtime::Handler>)
        -> Result<Option<native_context_sdk::Intent>, CallbackFailure> {
        // The typed object owns the real Frame-issued receiver for this synchronous
        // call. Context/LoadedApk, not this facet, selects outer Context and dispatcher.
        unsafe { self.register_receiver_sdk(receiver.as_reference(), registration, handler) }
    }
    fn unregister_receiver(&self, receiver: &native_context_sdk::NativeBroadcastReceiverObject)
        -> Result<(), CallbackFailure> {
        unsafe { self.unregister_receiver_sdk(receiver.as_reference()) }
    }
    fn send_broadcast(&self, intent: crate::native_intent::Intent) -> Result<(), CallbackFailure> {
        #[cfg(target_os = "android")]
        {
            NativeApplicationContext::send_broadcast(self, intent)
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = intent;
            Err(context_failure("Context.sendBroadcast is Android-only".into()))
        }
    }
    fn application_context(&self)
        -> Result<Option<crate::native_context_theme_wrapper::ApplicationContextReference>, CallbackFailure> {
        self.application_context().map(|application| {
            let object = application.native_reference();
            let inherited_base = application.inherited_base_context()?;
            let object = unsafe { native_application_abi::SharedReference::from_owned(object) };
            Ok(crate::native_context_theme_wrapper::ApplicationContextReference { object, inherited_base })
        }).transpose()
    }
    fn application_context_sdk(&self)
        -> Result<Option<native_application_abi::ApplicationContextResult>, CallbackFailure> {
        Ok(NativeApplicationContext::application_context(self)
            .map(ApplicationContext::sdk_result))
    }
    fn package_name(&self) -> Result<String, CallbackFailure> {
        Ok(NativeApplicationContext::package_name(self))
    }
    fn base_package_name(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        Ok(NativeApplicationContext::base_package_name(self))
    }
    fn main_looper_queue(&self) -> Result<Option<native_handler_runtime::MessageQueue>, CallbackFailure> {
        NativeApplicationContext::main_looper_queue(self)
    }
    fn main_thread_handler(&self) -> Result<Option<native_handler_runtime::Handler>, CallbackFailure> {
        NativeApplicationContext::main_thread_handler(self).map(Some)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn input_method_manager(&self)
        -> Result<Option<crate::native_input_method_manager_reference::InputMethodManagerReference>, CallbackFailure> {
        NativeApplicationContext::input_method_manager(self)
    }
    /// Same original Context IMM through its allocating owner's SDK projection.
    fn input_method_manager_sdk(&self) -> Result<Option<native_input_method_manager_client::InputMethodManager>, CallbackFailure>{
        NativeApplicationContext::input_method_manager_sdk(self)
    }

    fn user_id(&self) -> Result<i32, CallbackFailure> {
        Ok(NativeApplicationContext::user_id(self) as i32)
    }
    fn set_outer_activity(&self,
        context: std::sync::Weak<dyn crate::native_context_theme_wrapper::ActivityOuterContext>) {
        NativeApplicationContext::set_outer_activity(self, context)
    }
    unsafe fn wallpaper_manager(&self)
        -> Result<Option<native_wallpaper_manager_client::ContextWallpaperManager>, CallbackFailure> {
        NativeApplicationContext::wallpaper_manager(self)
            .map_err(WallpaperConstructionError::into_callback_failure)
            .and_then(|manager| manager.map(|manager| manager.sdk_view().map(|view|
                native_wallpaper_manager_client::ContextWallpaperManager::from_sdk_view(view)))
                .transpose())
    }
    fn user_manager(&self) -> Result<Option<::native_context_sdk::UserManager>, CallbackFailure> {
        NativeApplicationContext::user_manager(self)
            .map(|manager| manager.map(NativeContextUserManager::into_sdk))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn app_widget_manager(&self)->Result<Option<::native_context_sdk_abi::AppWidgetManagerHandle>,CallbackFailure>{
        NativeApplicationContext::app_widget_manager(self)
            .map(|manager| manager.map(NativeContextAppWidgetManager::into_sdk))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn power_manager(&self) -> Result<Option<::native_context_sdk::PowerManager>, CallbackFailure> {
        NativeApplicationContext::power_manager(self)
            .map(|manager| manager.map(NativeContextPowerManager::into_sdk))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn package_manager(&self) -> Result<Option<::native_context_sdk::PackageManager>, CallbackFailure> {
        NativeApplicationContext::package_manager(self)
            .map(|manager| manager.map(NativeContextPackageManager::into_sdk))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn package_manager_typed_reference(&self)
        -> Result<Option<native_package_manager_reference::PackageManagerReference>, CallbackFailure> {
        NativeApplicationContext::package_manager(self)
            .map(|manager| manager.map(|manager| manager.reference()))
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn application_package_manager(&self) -> Result<Option<NativeContextPackageManager>, CallbackFailure> {
        NativeApplicationContext::package_manager(self).map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn accessibility_constructor_context(self: Arc<Self>)
        -> Arc<dyn native_accessibility_manager_client::ConstructorContext + Send + Sync> {
        self
    }
    fn set_autofill_client(&self,
        client: Option<Arc<dyn crate::native_autofill_manager_reference::AutofillClient>>) {
        NativeApplicationContext::set_autofill_client(self, client)
    }
    fn context_reference(self: Arc<Self>) -> native_application_abi::SharedReference {
        // The typed attach owns precisely this Arc<ContextImpl>. Unlike a general legacy
        // value facade, this new Activity path must not allocate Arc::new(self.clone())
        // and silently replace the actual Context identity at its superclass attach.
        self.shared_context_reference()
    }
    fn content_resolver(&self) -> Result<native_application_abi::ContentResolver, CallbackFailure> {
        NativeApplicationContext::content_resolver(self)
            .map(|resolver| resolver.into_c_reference()).map_err(context_failure::boundary)
    }
    fn configuration_context(&self, configuration: &crate::native_configuration::ConfigurationReference)
        -> Result<Arc<dyn crate::native_context_theme_wrapper::BaseContext>, CallbackFailure> {
        self.create_configuration_context(&configuration.snapshot())
            .map(|context| Arc::new(context) as Arc<dyn crate::native_context_theme_wrapper::BaseContext>)
    }
    fn resources(&self) -> Result<Option<native_system_resources_client::Resources>, CallbackFailure> {
        Ok(self.resources_field())
    }
    fn theme(&self) -> Result<Option<native_system_resources_client::Theme>, CallbackFailure> {
        self.get_theme_classified().map(Some)
    }
    fn default_theme_resource(&self, resource: u32) -> Result<u32, CallbackFailure> {
        let target = self.application_target_sdk().map_err(context_failure::boundary)?;
        Ok(native_system_resources_client::select_system_theme(resource, target,
            resource_ids::THEME, resource_ids::THEME_HOLO, resource_ids::THEME_DEVICEDEFAULT,
            resource_ids::THEME_DEVICEDEFAULT_LIGHT_DARKACTIONBAR))
    }
    fn is_configuration_context(&self) -> bool { NativeApplicationContext::is_configuration_context(self) }
    fn is_ui_context(&self) -> bool { NativeApplicationContext::is_ui_context(self) }
    fn application_target_sdk(&self) -> Result<i32, CallbackFailure> {
        NativeApplicationContext::application_target_sdk(self).map_err(context_failure::boundary)
    }
    fn application_info_target_sdk(&self) -> Result<Option<i32>, CallbackFailure> {
        NativeApplicationContext::application_info_target_sdk(self)
    }
    fn main_executor(&self) -> Result<Arc<native_handler_runtime::HandlerExecutor>, CallbackFailure> {
        self.activity_thread_context()?.main_executor()
    }
    fn application_thread(&self)->Result<binder::SpIBinder,CallbackFailure>{self.activity_thread_context()?.application_thread()}
    fn check_self_permission(&self,permission:Option<&str>)->Result<i32,CallbackFailure>{
        let permission=permission.ok_or_else(||native_throwable_sdk::illegal_argument_message(Some(
            &"permission is null".to_utf16_vec())))?;
        NativeApplicationContext::check_self_permission(self,permission)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn application_flags(&self) -> Result<u32, CallbackFailure> {
        NativeApplicationContext::application_flags(self)
    }
    fn is_restricted(&self) -> bool { NativeApplicationContext::is_restricted(self) }
    fn can_load_unsafe_resources(&self) -> Result<bool, CallbackFailure> {
        NativeApplicationContext::can_load_unsafe_resources(self)
    }
    fn application_on_back_invoked_callback_enabled(&self) -> Result<bool, CallbackFailure> {
        NativeApplicationContext::application_on_back_invoked_callback_enabled(self)
    }
    fn global_setting(&self, name: &str, fallback: i32) -> Result<i32, CallbackFailure> {
        let resolver = self.content_resolver().map_err(context_failure::boundary)?;
        // Settings.Global.getString uses the original resolver/Context user. This client
        // has no provider/cache state and delegates to the shared NameValueCache holder.
        let settings = crate::native_content_settings_client::NativeAppContextSettingsClient::new(
            resolver, self.user_handle_id)
            .map_err(crate::native_content_runtime::ContentError::into_callback_failure)?;
        settings.global_int(name, fallback)
            .map_err(crate::native_content_runtime::ContentError::into_callback_failure)
    }
    fn has_system_feature(&self, name: &str) -> Result<bool, CallbackFailure> {
        let manager = self.package_manager()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        manager.has_system_feature(Some(name), 0)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)
    }
    fn window_manager(self: Arc<Self>)
        -> Result<crate::native_window_manager_impl::WindowManagerReference, CallbackFailure> {
        NativeApplicationContext::window_manager(&self)
    }
    fn display_id(&self) -> Result<i32, CallbackFailure> {
        self.get_display_id().map_err(context_failure::boundary)
    }
    fn display(&self)->Result<Option<native_display_client::Display>,CallbackFailure>{self.get_display()}
    fn display_no_verify(&self)
        -> Result<Option<native_display_client::Display>, CallbackFailure> {
        self.get_display_no_verify().map_err(context_failure::boundary)
    }
    fn update_display(&self, display_id: i32) -> Result<(), CallbackFailure> {
        NativeApplicationContext::update_display(self, display_id)
    }
    unsafe fn layout_inflater(self: Arc<Self>, outer: Arc<dyn crate::native_view::ViewContext>)
        -> Result<Arc<crate::native_layout_inflater::LayoutInflater>, CallbackFailure> {
        self.layout_inflater_for_outer(outer)
    }
    fn autofill_options(&self) -> Option<Arc<crate::native_autofill_options::AutofillOptions>> {
        NativeApplicationContext::autofill_options(self)
    }
    fn set_autofill_options(&self, options: Option<Arc<crate::native_autofill_options::AutofillOptions>>) {
        NativeApplicationContext::set_autofill_options(self, options)
    }
    fn content_capture_options(&self)
        -> Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>> {
        NativeApplicationContext::content_capture_options(self)
    }
    fn set_content_capture_options(&self,
        options: Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>) {
        NativeApplicationContext::set_content_capture_options(self, options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_package_context_as_user_retains_loaded_apk_but_not_context_caches() {
        let parent = NativeApplicationContext::new_unattached();
        let profile = parent.create_package_context_as_user("android", 0, 10)
            .unwrap().unwrap();
        assert_eq!(profile.package_name(), "android");
        assert_eq!(profile.registration_user_id(), 10);
        assert!(Arc::ptr_eq(&parent.inner, &profile.inner));
        assert!(!Arc::ptr_eq(&parent.services, &profile.services));
        assert!(!Arc::ptr_eq(&parent.content_resolver, &profile.content_resolver));
        assert!(!Arc::ptr_eq(&parent.system_resources, &profile.system_resources));
        assert!(parent.create_package_context_as_user("com.example", 0, 10).is_err());
        assert!(parent.create_package_context_as_user("android", 1, 10).is_err());
        assert!(parent.create_package_context_as_user("android", 0, -1).is_err());
    }

    struct RecordingAppData(Mutex<Vec<EnsurePrivateDirectoryRequest>>);

    impl NativeContextAppDataEffects for RecordingAppData {
        fn ensure_private_directory(
            &self,
            request: &EnsurePrivateDirectoryRequest,
        ) -> Result<EnsurePrivateDirectoryReceipt, CallbackFailure> {
            lock_unpoisoned(&self.0).push(request.clone());
            Ok(EnsurePrivateDirectoryReceipt {
                directory: request.directory.clone(),
            })
        }
    }

    fn storage(ce_unlocked: bool) -> ApplicationStorageData {
        ApplicationStorageData {
            package_name: "com.example".to_owned(),
            uid: 1_001_234,
            user_id: 10,
            package_generation: 5,
            storage_generation: 7,
            data_dir: PathBuf::from("/owner/ce/com.example"),
            credential_protected_data_dir: PathBuf::from("/owner/ce/com.example"),
            device_protected_data_dir: PathBuf::from("/owner/de/com.example"),
            default_to_device_protected_storage: false,
            app_data_allowed: true,
            app_data_paths_verified: true,
            credential_encrypted_storage_unlocked: ce_unlocked,
            credential_protected_data_prepared: ce_unlocked,
            device_protected_data_prepared: true,
        }
    }

    #[test]
    fn ce_files_dir_is_lazy_and_locked_ce_reaches_local_filesystem() {
        let app_data = Arc::new(RecordingAppData(Mutex::new(Vec::new())));
        let context = NativeApplicationContext::new(app_data.clone());
        let mut data = storage(false);
        data.device_protected_data_prepared = false;
        context.bind(data).unwrap();
        assert!(lock_unpoisoned(&app_data.0).is_empty());
        let facts = context.credential_protected_files_directory().unwrap();
        assert_eq!(facts.path, PathBuf::from("/owner/ce/com.example/files"));
        assert_eq!(lock_unpoisoned(&app_data.0).len(), 1);
    }

    #[test]
    fn files_dir_uses_bound_path_and_app_data_receipt() {
        let app_data = Arc::new(RecordingAppData(Mutex::new(Vec::new())));
        let context = NativeApplicationContext::new(app_data.clone());
        context.bind(storage(true)).unwrap();
        let facts = context.credential_protected_files_directory().unwrap();
        assert_eq!(facts.path, PathBuf::from("/owner/ce/com.example/files"));
        let calls = lock_unpoisoned(&app_data.0);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].mode, 0o771);
        assert_eq!(calls[0].uid, 1_001_234);
        drop(calls);
        let path_context = context.create_package_context_from_paths(
            ApplicationDataPaths::from_storage(&storage(true)), 34, false,
        ).unwrap();
        assert!(path_context.storage_snapshot().is_err());
        let path_facts = path_context.credential_protected_files_directory().unwrap();
        assert_eq!(path_facts.path, facts.path);
        assert!(path_facts.storage_receipt.is_none());
    }

    #[test]
    fn direct_boot_default_context_uses_bound_de_path_while_ce_is_locked() {
        let app_data = Arc::new(RecordingAppData(Mutex::new(Vec::new())));
        let context = NativeApplicationContext::new(app_data);
        let mut direct_boot = storage(false);
        direct_boot.default_to_device_protected_storage = true;
        direct_boot.data_dir = direct_boot.device_protected_data_dir.clone();
        context.bind(direct_boot).unwrap();
        let facts = context.get_files_dir().unwrap();
        assert_eq!(facts.storage_kind, ContextStorageKind::DeviceProtected);
        assert_eq!(facts.path, PathBuf::from("/owner/de/com.example/files"));
    }

    #[test]
    fn newer_storage_generation_preserves_existing_context_files_dir() {
        let app_data = Arc::new(RecordingAppData(Mutex::new(Vec::new())));
        let context = NativeApplicationContext::new(app_data.clone());
        context.bind(storage(true)).unwrap();
        let existing = context.create_credential_protected_storage_context();
        let existing_handle = existing.clone();
        let unqueried = context.create_credential_protected_storage_context();
        existing.get_files_dir().unwrap();

        let mut replacement = storage(true);
        replacement.storage_generation = 8;
        replacement.data_dir = PathBuf::from("/owner/new-ce/com.example");
        replacement.credential_protected_data_dir = replacement.data_dir.clone();
        context.update(replacement).unwrap();
        assert_eq!(existing_handle.get_files_dir().unwrap().path,
            PathBuf::from("/owner/ce/com.example/files"));
        assert_eq!(unqueried.get_files_dir().unwrap().path,
            PathBuf::from("/owner/new-ce/com.example/files"));
        let facts = context.credential_protected_files_directory().unwrap();
        assert_eq!(facts.path, PathBuf::from("/owner/new-ce/com.example/files"));
        assert_eq!(lock_unpoisoned(&app_data.0).len(), 4);
    }

    #[test]
    fn loaded_apk_accepts_package_paths_without_early_app_data_receipt() {
        let mut invalid = storage(true);
        invalid.credential_protected_data_dir = PathBuf::from("/owner/ce/../com.example");
        invalid.data_dir = invalid.credential_protected_data_dir.clone();
        assert!(invalid.validate().is_err());
        invalid = storage(true);
        invalid.app_data_paths_verified = false;
        invalid.credential_protected_data_prepared = false;
        invalid.device_protected_data_prepared = false;
        invalid.validate().unwrap();
    }
}

static CONTEXT_REFERENCE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();

static MANAGER_CONTEXT_REFERENCE_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
