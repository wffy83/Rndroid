// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Immutable, RRO-resolved framework resource facts shared by Native framework owners.
//!
//! `AssetManager2` and ordered idmaps preserve Android resource/RRO precedence. AssetManager's
//! shared owner image supplies the framework graph preloaded in Native Zygote;
//! D04 retains mutable-overlay state and runtime overlay ownership.

use std::collections::BTreeSet;
#[cfg(native_framework_libcore)]
use crate::native_display_metrics_value;
use std::ffi::{c_char, c_void, CStr, CString};
use std::fmt;
use std::os::fd::RawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::slice;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

mod system_resource_assets;
mod asset_manager_value;
pub use asset_manager_value::{AssetManagerValue, AssetManagerValueFields};
pub mod resource_array;
pub mod themed_resource_cache;
pub mod typed_array;
/// Stateless operations of the same original TypedValue owner.
#[path = "typed_value_scalar.rs"]
pub mod typed_value;
mod xml_block_cache;
mod xml_open_failure;
pub use xml_open_failure::XmlFileNotFound;
pub use system_resource_assets::{ResourceArrayId, SystemResourceAssets, SystemResourceValue};
#[cfg(native_framework_libcore)]
pub(crate) use system_resource_assets::original_failure as original_system_failure;
#[cfg(not(native_framework_libcore))]
pub use system_resource_assets::{
    SystemColorReader, SystemColorValueReader, SystemDimensionReader, SystemDrawableValueReader,
    SystemDensityReader, SystemManagerReader, SystemResourceSource, SystemXmlReader,
};
use xml_block_cache::NativeXmlBlock;
pub use xml_block_cache::{ResourceXmlBlock, XmlBlockCache};

const RESOURCE_VALUE_TYPE_STRING: u8 = 3;

#[repr(C)]
struct NativeFrameworkResources {
    _private: [u8; 0],
}

#[repr(C)]
struct NativePackageResources {
    _private: [u8; 0],
}

#[repr(C)]
struct NativeSystemTheme {
    _private: [u8; 0],
}

#[repr(C)]
struct NativeCompiledXml {
    _private: [u8; 0],
}

#[derive(Clone, Copy)]
#[repr(C)]
struct NativeStyledResourceValue {
    data_type: u32,
    data: u32,
    cookie: u32,
    resource_id: u32,
    changing_configurations: u32,
    density: u32,
    source_resource_id: u32,
}

#[repr(C)]
struct NativeResourcesConfiguration {
    mcc: i32,
    mnc: i32,
    bcp47_locale: *const c_char,
    orientation: i32,
    touchscreen: i32,
    density_dpi: i32,
    keyboard: i32,
    keyboard_hidden: i32,
    navigation: i32,
    screen_width_px: i32,
    screen_height_px: i32,
    smallest_screen_width_dp: i32,
    screen_width_dp: i32,
    screen_height_dp: i32,
    screen_layout: i32,
    layout_direction: i32,
    ui_mode: i32,
    color_mode: i32,
    grammatical_gender: i32,
    sdk_version: i32,
}

/// Internal synchronous resource-facts callback; all strings are borrowed only during the call.
pub type NativeCallback = unsafe extern "C" fn(
    *mut c_void,
    *const c_char,
    bool,
    bool,
    bool,
    bool,
    bool,
    bool,
    i32,
    *const *const c_char,
    usize,
    *const *const c_char,
    usize,
    *const *const c_char,
    usize,
    *const *const c_char,
    usize,
    *const *const c_char,
    usize,
    *const *const c_char,
    usize,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
) -> bool;

type NativeResourceValueCallback =
    unsafe extern "C" fn(*mut c_void, i32, u8, u32, u32, u32, u16, *const c_char) -> bool;

type NativeAssetBytesCallback = unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool;
type NativeStringCallback = unsafe extern "C" fn(*mut c_void, *const c_char) -> bool;
type NativeXmlEventCallback = unsafe extern "C" fn(
    *mut c_void,
    i32,
    u32,
    *const c_char,
    *const c_char,
    *const c_char,
) -> bool;
type NativeXmlAttributeCallback = unsafe extern "C" fn(
    *mut c_void,
    u32,
    *const c_char,
    *const c_char,
    u8,
    u32,
    *const c_char,
    *const c_char,
) -> bool;

extern "C" {
    fn native_framework_assets_open(
        framework_res_apk: *const c_char,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> *mut NativeFrameworkResources;
    fn native_framework_assets_with_overlays(
        base: *const NativeFrameworkResources,
        idmap_paths: *const *const c_char,
        idmap_path_count: usize,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> *mut NativeFrameworkResources;
    fn native_framework_resources_read_config(
        resources: *const NativeFrameworkResources,
        callback: NativeCallback,
        context: *mut c_void,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> *mut NativeFrameworkResources;
    fn native_framework_resources_destroy(resources: *mut NativeFrameworkResources);
    fn native_framework_resources_is_up_to_date(resources: *const NativeFrameworkResources)
        -> bool;
    fn native_package_resources_reconfigure(
        resources: *const NativePackageResources,
        configuration: *const NativeResourcesConfiguration,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> *mut NativePackageResources;
    fn native_package_resources_from_assets(framework: *const NativeFrameworkResources,
        assets: *const *const c_void, count: usize, error: *mut c_char, capacity: usize)
        -> *mut NativePackageResources;
    fn native_package_resources_configure(resources: *mut NativePackageResources,
        configuration: *const NativeResourcesConfiguration, error: *mut c_char, capacity: usize) -> bool;
    fn native_package_resources_is_up_to_date(resources: *const NativePackageResources) -> bool;
    fn native_package_resources_destroy(resources: *mut NativePackageResources);
    fn native_system_theme_create(
        resources: *const NativePackageResources,
        style_resource_ids: *const u32,
        force: *const u8,
        style_count: usize,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> *mut NativeSystemTheme;
    fn native_system_theme_destroy(theme: *mut NativeSystemTheme);
    fn native_package_resources_get_resource(
        resources: *const NativePackageResources,
        resource_id: u32,
        density_override: u16,
        resolve_references: bool,
        callback: NativeResourceValueCallback,
        context: *mut c_void,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
    fn native_system_theme_resolve_attribute(
        theme: *const NativeSystemTheme,
        attribute_id: u32,
        callback: NativeResourceValueCallback,
        context: *mut c_void,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> bool;
    fn native_package_resources_read_asset(
        resources: *const NativePackageResources,
        cookie: i32,
        path: *const c_char,
        callback: NativeAssetBytesCallback,
        context: *mut c_void,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> bool;
    fn native_package_resources_get_string(
        resources: *const NativePackageResources,
        cookie: i32,
        string_index: u32,
        callback: NativeStringCallback,
        context: *mut c_void,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> bool;
    fn native_package_resources_get_config_icon_mask(
        resources: *const NativePackageResources,
        callback: NativeStringCallback,
        context: *mut c_void,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> bool;
    fn native_apk_assets_open_compiled_xml(
        apk_path: *const c_char,
        xml_path: *const c_char,
        apk_loaded: *mut bool,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> *mut NativeCompiledXml;
    fn native_apk_assets_open_compiled_xml_fd(
        fd: i32,
        debug_name: *const c_char,
        xml_path: *const c_char,
        apk_loaded: *mut bool,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> *mut NativeCompiledXml;
    fn native_package_resources_open_xml_block(
        resources: *const NativePackageResources,
        cookie: i32,
        path: *const c_char,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
        failure_kind: *mut i32,
    ) -> *mut NativeXmlBlock;
    fn native_compiled_xml_destroy(xml: *mut NativeCompiledXml);
    fn native_compiled_xml_source_resource_id(xml: *const NativeCompiledXml) -> u32;
    fn native_compiled_xml_position_description(xml: *const NativeCompiledXml,
        context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> bool;
    fn native_compiled_xml_next(
        xml: *mut NativeCompiledXml,
        callback: NativeXmlEventCallback,
        context: *mut c_void,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
    fn native_compiled_xml_visit_attributes(
        xml: *const NativeCompiledXml,
        callback: NativeXmlAttributeCallback,
        context: *mut c_void,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> bool;
    fn native_system_theme_apply_style_to_xml(
        theme: *mut NativeSystemTheme,
        xml: *mut NativeCompiledXml,
        def_style_attribute: u32,
        def_style_resource: u32,
        requested_attributes: *const u32,
        requested_attribute_count: usize,
        output_values: *mut NativeStyledResourceValue,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> bool;
}

struct FrameworkAssetGraph(NonNull<NativeFrameworkResources>);

// FrameworkResources equality remains value equality; the retained native owner is an
// implementation detail of the same already-compared RRO-resolved snapshot.
impl PartialEq for FrameworkAssetGraph {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

impl Eq for FrameworkAssetGraph {}

impl fmt::Debug for FrameworkAssetGraph {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("FrameworkAssetGraph")
            .field(&self.0)
            .finish()
    }
}

// The graph is immutable after creation. AssetManager2 used during boot extraction is not retained.
unsafe impl Send for FrameworkAssetGraph {}
unsafe impl Sync for FrameworkAssetGraph {}

impl Drop for FrameworkAssetGraph {
    fn drop(&mut self) {
        // SAFETY: This wrapper uniquely owns the bridge allocation and drops it exactly once.
        unsafe { native_framework_resources_destroy(self.0.as_ptr()) }
    }
}

/// One immutable, RRO-resolved framework resource generation.
#[derive(Debug, Eq, PartialEq)]
pub struct FrameworkResources {
    native: Option<Arc<FrameworkAssetGraph>>,
    module_metadata_package_name: String,
    force_system_packages_queryable: bool,
    allow_3rd_party_app_on_internal: bool,
    voice_capable: bool,
    sms_capable: bool,
    mobile_data_capable: bool,
    use_round_icon: bool,
    app_exit_info_history_list_size: i32,
    force_queryable_packages: BTreeSet<String>,
    cross_profile_apps: Vec<String>,
    vendor_cross_profile_apps: Vec<String>,
    sku_disabled_apks: Vec<String>,
    matching_skus: Vec<String>,
    integrity_rule_provider_packages: Vec<String>,
    services_extension_package: String,
    default_text_classifier_package: String,
    device_configurator_package: String,
    device_provisioning_package: String,
    default_app_prediction_service: String,
    incident_report_approver_package: String,
    override_component_ui_package: String,
    retail_demo_package: String,
    retail_demo_package_signature: String,
    recents_component_name: String,
    system_ui_service_component: String,
    system_ambient_audio_intelligence: String,
    system_ui_intelligence: String,
    system_audio_intelligence: String,
    system_notification_intelligence: String,
    system_text_intelligence: String,
    system_visual_intelligence: String,
    default_assistant: String,
    default_dialer: String,
    default_sms: String,
    custom_resolver_activity: String,
}

/// Same original AssetManager.mApkAssets field, erased only to keep the
/// stateless client crate independent of the Frame-only text/cache owner.
#[derive(Clone)]
pub struct ApkAssetsArrayReference(Arc<dyn std::any::Any + Send + Sync>);
impl ApkAssetsArrayReference {
    /// Only the original ApkAssets owner issues this array reference.
    pub fn new(value: Arc<dyn std::any::Any + Send + Sync>) -> Self { Self(value) }
    /// Same array allocation, interpreted only by its allocating class owner.
    pub fn owner_reference(&self) -> Arc<dyn std::any::Any + Send + Sync> { self.0.clone() }
}
impl fmt::Debug for ApkAssetsArrayReference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AssetManager.mApkAssets")
    }
}

/// One retained framework/immutable-idmap ApkAssets graph, without Package or User facts.
#[derive(Clone, Debug)]
pub struct FrameworkAssets {
    native: Arc<FrameworkAssetGraph>,
    apk_assets: Option<ApkAssetsArrayReference>,
}

impl FrameworkAssets {
    /// Borrows the original system ApkAssets peers for a mature C++ AssetManager.
    /// This copies only the pointer array, never APK data or a second resource owner.
    /// Keep this FrameworkAssets alive until the last native use/manager destruction;
    /// the pointers do not transfer ownership and must not be freed by the consumer.
    pub fn native_apk_assets(&self) -> Vec<*const c_void> {
        extern "C" {
            fn native_framework_assets_apk_count(assets: *const NativeFrameworkResources) -> usize;
            fn native_framework_assets_apk_at(assets: *const NativeFrameworkResources, index: usize) -> *const c_void;
        }
        unsafe { (0..native_framework_assets_apk_count(self.native.0.as_ptr()))
            .map(|index| native_framework_assets_apk_at(self.native.0.as_ptr(), index)).collect() }
    }
    /// AssetManager.Builder without loaders: retains the original manager's already accepted
    /// user APK objects after these shared system assets; no file loading or catch policy here.
    /// # Safety
    /// Each entry is a live strong ApkAssets handle from the shared ResourcesManager, borrowed
    /// until this synchronous operation returns. The builder retains its own strong references.
    pub unsafe fn prepare_package_impl(&self, facts: PackageResourcesAssetFacts,
        assets: &[*const c_void]) -> Result<PreparedPackageResources, PackageResourcesError> {
        let text_value = AssetManagerValue::default();
        let mut error = [0 as c_char; 512];
        let native = native_package_resources_from_assets(self.native.0.as_ptr(),
            assets.as_ptr(), assets.len(), error.as_mut_ptr(), error.len());
        let native = NonNull::new(native).ok_or_else(|| package_bridge_error(&error))?;
        Ok(PreparedPackageResources { framework: self.native.clone(),
            apk_assets: self.apk_assets.clone(),
            text_value,
            native: NativePackageResourceGraph(native), facts,
            loaders: AssetManagerLoaders::None })
    }
    /// Takes ownership of a retained Resources C graph handle without reopening its APKs.
    ///
    /// # Safety
    /// A non-null handle must be an exclusively owned NativeFrameworkResources allocation from
    /// the shared Resources bridge, transferred exactly once and not destroyed by the caller.
    pub unsafe fn from_owned_native_handle(
        handle: *mut c_void,
    ) -> Result<Self, FrameworkConfigError> {
        let native = NonNull::new(handle.cast::<NativeFrameworkResources>()).ok_or_else(|| {
            FrameworkConfigError::Bridge("missing owned framework asset handle".to_owned())
        })?;
        Ok(Self {
            native: Arc::new(FrameworkAssetGraph(native)),
            apk_assets: None,
        })
    }

    /// Original first construction step, before OverlayConfig generates immutable idmaps.
    pub fn load_framework(path: impl AsRef<Path>) -> Result<Self, FrameworkConfigError> {
        let path = path_c_string(path.as_ref())?;
        let mut error = [0 as c_char; 512];
        // SAFETY: Call borrows the path/output and returns an owned native graph handle.
        let result =
            unsafe { native_framework_assets_open(path.as_ptr(), error.as_mut_ptr(), error.len()) };
        Self::from_native(result, &error)
    }

    /// Adds authorized overlays in original precedence order without reloading the framework APK.
    pub fn with_overlays(self, paths: &[PathBuf]) -> Result<Self, FrameworkConfigError> {
        let paths = paths
            .iter()
            .map(|path| path_c_string(path))
            .collect::<Result<Vec<_>, _>>()?;
        let pointers = paths.iter().map(|path| path.as_ptr()).collect::<Vec<_>>();
        let mut error = [0 as c_char; 512];
        // SAFETY: Input graph/paths live for the call; output retains the same framework ApkAssets.
        let result = unsafe {
            native_framework_assets_with_overlays(
                self.native.0.as_ptr(),
                pointers.as_ptr(),
                pointers.len(),
                error.as_mut_ptr(),
                error.len(),
            )
        };
        Self::from_native(result, &error)
    }

    fn from_native(
        result: *mut NativeFrameworkResources,
        error: &[c_char],
    ) -> Result<Self, FrameworkConfigError> {
        let native = NonNull::new(result).ok_or_else(|| {
            FrameworkConfigError::Bridge(
                c_string(error.as_ptr(), "framework asset error")
                    .unwrap_or_else(|_| "framework asset load failed".to_owned()),
            )
        })?;
        Ok(Self {
            native: Arc::new(FrameworkAssetGraph(native)),
            apk_assets: None,
        })
    }

    /// Assigns the original already-created mApkAssets array, before publishing
    /// this manager. The same original class owner alone interprets the field.
    pub fn with_apk_assets(mut self, assets: ApkAssetsArrayReference) -> Self {
        self.apk_assets = Some(assets);
        self
    }
    /// Same original immutable array field; no per-query objects or registry.
    pub fn apk_assets(&self) -> Option<ApkAssetsArrayReference> { self.apk_assets.clone() }
    /// Native-only graph loan for SystemAssets' actual ApkAssets allocations.
    /// Deliberately excludes the logical mApkAssets array and its caches.
    pub fn native_graph_lease(&self) -> Arc<dyn std::any::Any + Send + Sync> { self.native.clone() }

    /// Borrowed opaque handle for synchronous owner-specific C bridges. This object must outlive
    /// every AssetManager2 using its ApkAssets; the pointer conveys no ownership to a consumer.
    pub fn as_native_handle(&self) -> *const c_void {
        self.native.0.as_ptr().cast()
    }
}

impl FrameworkResources {
    /// Loads the framework APK with already-authorized idmaps in precedence order.
    pub fn load(
        framework_res_apk: impl AsRef<Path>,
        idmap_paths: &[PathBuf],
    ) -> Result<Self, FrameworkConfigError> {
        let assets =
            FrameworkAssets::load_framework(framework_res_apk)?.with_overlays(idmap_paths)?;
        Self::from_assets(&assets)
    }

    /// Reads this owner's configuration facts from already constructed shared ApkAssets.
    pub fn from_assets(assets: &FrameworkAssets) -> Result<Self, FrameworkConfigError> {
        Self::read_with(|callback, context, error, capacity| unsafe {
            native_framework_resources_read_config(
                assets.native.0.as_ptr(),
                callback,
                context,
                error,
                capacity,
            )
        })
    }

    #[cfg(native_framework_libcore)]
    pub(crate) fn from_system_assets() -> Result<Self, FrameworkConfigError> {
        Self::read_with(|callback, context, error, capacity| unsafe {
            // read_with owns the callback state and writable buffer for the call.
            crate::native_system_assets::native_system_assets_read_config(
                callback, context, error, capacity,
            ).cast()
        })
    }

    fn read_with(
        reader: impl FnOnce(
            NativeCallback,
            *mut c_void,
            *mut c_char,
            usize,
        ) -> *mut NativeFrameworkResources,
    ) -> Result<Self, FrameworkConfigError> {
        let mut state = CallbackState::default();
        let mut error_buffer = [0 as c_char; 512];
        // SAFETY: Every CString and pointer array remains alive for the synchronous call. The
        // callback copies all native strings and retains no borrowed pointers.
        let result = reader(
            framework_config_callback,
            (&mut state as *mut CallbackState).cast(),
            error_buffer.as_mut_ptr(),
            error_buffer.len(),
        );
        if let Some(error) = state.error {
            if !result.is_null() {
                // SAFETY: A non-null result is an owned bridge allocation.
                unsafe { native_framework_resources_destroy(result) };
            }
            return Err(FrameworkConfigError::Invalid(error));
        }
        let native = NonNull::new(result).ok_or_else(|| {
            let diagnostic = c_string(error_buffer.as_ptr(), "resource bridge error")
                .unwrap_or_else(|_| "native resource bridge failed without diagnostic".to_owned());
            FrameworkConfigError::Bridge(diagnostic)
        })?;
        let mut config = match state.config {
            Some(config) => config,
            None => {
                // SAFETY: `native` was just created and ownership has not escaped.
                unsafe { native_framework_resources_destroy(native.as_ptr()) };
                return Err(FrameworkConfigError::Invalid(
                    "resource bridge returned no configuration".to_owned(),
                ));
            }
        };
        config.native = Some(Arc::new(FrameworkAssetGraph(native)));
        Ok(config)
    }

    /// Validates that every framework APK/idmap retained by this exact generation is still live.
    /// Consumers use this before returning immutable facts that do not otherwise require a native
    /// lookup; a superseded overlay generation is never treated as current policy.
    pub fn ensure_current(&self) -> Result<(), FrameworkConfigError> {
        let native = self.native.as_ref().ok_or_else(|| {
            FrameworkConfigError::Bridge(
                "framework asset graph is unavailable after resource bootstrap".to_owned(),
            )
        })?;
        // SAFETY: the Arc keeps the immutable bridge allocation alive for the synchronous probe.
        if unsafe { native_framework_resources_is_up_to_date(native.0.as_ptr()) } {
            Ok(())
        } else {
            Err(FrameworkConfigError::Stale(
                "framework APK/idmap generation is no longer current".to_owned(),
            ))
        }
    }

    /// Package name returned by `IPackageManagerNative.getModuleMetadataPackageName`.
    pub fn module_metadata_package_name(&self) -> &str {
        &self.module_metadata_package_name
    }

    /// RRO-resolved framework boolean for diagnostic/conformance checks.
    pub fn force_system_packages_queryable(&self) -> bool {
        self.force_system_packages_queryable
    }

    /// RRO-resolved `R.array.cross_profile_apps` in resource order.
    pub fn cross_profile_apps(&self) -> Result<&[String], FrameworkConfigError> {
        self.ensure_current()?;
        Ok(&self.cross_profile_apps)
    }

    /// RRO-resolved `R.array.vendor_cross_profile_apps` in resource order.
    pub fn vendor_cross_profile_apps(&self) -> Result<&[String], FrameworkConfigError> {
        self.ensure_current()?;
        Ok(&self.vendor_cross_profile_apps)
    }

    /// RRO-resolved packages disabled unless the hardware SKU matches.
    pub fn sku_disabled_apks(&self) -> Result<&[String], FrameworkConfigError> {
        self.ensure_current()?;
        Ok(&self.sku_disabled_apks)
    }

    /// RRO-resolved accepted hardware SKU values paired with [`Self::sku_disabled_apks`].
    pub fn matching_skus(&self) -> Result<&[String], FrameworkConfigError> {
        self.ensure_current()?;
        Ok(&self.matching_skus)
    }

    /// RRO-resolved `config_allow3rdPartyAppOnInternal` from this framework generation.
    ///
    /// The value is not returned once any retained framework APK/idmap is out of date. A caller
    /// must obtain the replacement D04 generation instead of using a stale placement-policy fact.
    pub fn allow_3rd_party_app_on_internal(&self) -> Result<bool, FrameworkConfigError> {
        self.ensure_current()?;
        Ok(self.allow_3rd_party_app_on_internal)
    }

    /// RRO-resolved icon preference used by Package parsing and presentation.
    pub fn use_round_icon(&self) -> bool {
        self.use_round_icon
    }

    /// RRO-resolved `config_voice_capable` consumed by TelephonyManager.
    pub fn voice_capable(&self) -> Result<bool, FrameworkConfigError> {
        self.ensure_current()?;
        Ok(self.voice_capable)
    }

    /// RRO-resolved `config_sms_capable` consumed by TelephonyManager.
    pub fn sms_capable(&self) -> Result<bool, FrameworkConfigError> {
        self.ensure_current()?;
        Ok(self.sms_capable)
    }

    /// RRO-resolved `config_mobile_data_capable` consumed by TelephonyManager.
    pub fn mobile_data_capable(&self) -> Result<bool, FrameworkConfigError> {
        self.ensure_current()?;
        Ok(self.mobile_data_capable)
    }

    /// RRO-resolved AppExitInfo retention capacity from the same immutable resource snapshot.
    ///
    /// API 34 reads this with `Resources.getInteger()`. The Native tracker stores its capacity as
    /// `usize`, so values outside that domain are rejected instead of being clamped or replaced by
    /// the framework-res default.
    pub fn app_exit_info_history_capacity(&self) -> Result<usize, FrameworkConfigError> {
        usize::try_from(self.app_exit_info_history_list_size)
            .ok()
            .filter(|capacity| *capacity != 0)
            .ok_or_else(|| {
                FrameworkConfigError::Invalid(format!(
                    "config_app_exit_info_history_list_size must be positive, got {}",
                    self.app_exit_info_history_list_size
                ))
            })
    }

    /// RRO-resolved explicit package exceptions.
    pub fn force_queryable_packages(&self) -> &BTreeSet<String> {
        &self.force_queryable_packages
    }

    /// RRO-resolved `config_integrityRuleProviderPackages` in declaration order.
    /// App Integrity performs the Package-owned system-app filtering and regex interpretation.
    pub fn integrity_rule_provider_packages(&self) -> &[String] {
        &self.integrity_rule_provider_packages
    }

    /// RRO-resolved `config_servicesExtensionPackage` used by PMS KnownPackages.
    pub fn services_extension_package(&self) -> &str {
        &self.services_extension_package
    }

    /// RRO-resolved `config_defaultTextClassifierPackage` used by PMS KnownPackages.
    pub fn default_text_classifier_package(&self) -> &str {
        &self.default_text_classifier_package
    }

    /// RRO-resolved `config_deviceConfiguratorPackageName`.
    pub fn device_configurator_package(&self) -> &str {
        &self.device_configurator_package
    }

    /// RRO-resolved `config_deviceProvisioningPackage` used by Package `ProtectedPackages`.
    pub fn device_provisioning_package(&self) -> &str {
        &self.device_provisioning_package
    }

    /// RRO-resolved `config_defaultAppPredictionService` flattened component string.
    pub fn default_app_prediction_service(&self) -> &str {
        &self.default_app_prediction_service
    }

    /// RRO-resolved `config_incidentReportApproverPackage`.
    pub fn incident_report_approver_package(&self) -> &str {
        &self.incident_report_approver_package
    }

    /// RRO-resolved `config_overrideComponentUiPackage`.
    pub fn override_component_ui_package(&self) -> &str {
        &self.override_component_ui_package
    }

    /// RRO-resolved `config_retailDemoPackage`.
    pub fn retail_demo_package(&self) -> &str {
        &self.retail_demo_package
    }

    /// RRO-resolved `config_retailDemoPackageSignature` SHA-256 digest spelling.
    pub fn retail_demo_package_signature(&self) -> &str {
        &self.retail_demo_package_signature
    }

    /// RRO-resolved `config_recentsComponentName` flattened component string.
    pub fn recents_component_name(&self) -> &str {
        &self.recents_component_name
    }

    /// RRO-resolved PMS `config_customResolverActivity`; empty means platform resolver.
    pub fn custom_resolver_activity(&self) -> &str {
        &self.custom_resolver_activity
    }

    /// RRO-resolved `config_systemUIServiceComponent` flattened component string.
    pub fn system_ui_service_component(&self) -> &str {
        &self.system_ui_service_component
    }

    /// RRO-resolved indicator-exemption resources in `PermissionManager.EXEMPTED_ROLES` order.
    /// Empty strings are retained: Java's `getString()` result is non-null and is added to the
    /// `ArraySet` unchanged.
    pub fn indicator_exempted_package_resource_values(&self) -> [&str; 6] {
        [
            &self.system_ambient_audio_intelligence,
            &self.system_ui_intelligence,
            &self.system_audio_intelligence,
            &self.system_notification_intelligence,
            &self.system_text_intelligence,
            &self.system_visual_intelligence,
        ]
    }

    /// Clones only the Resources-owned strings used by API-34 legacy role migration.
    ///
    /// The projection carries values from this exact framework/idmap generation and performs no
    /// resource loading or default-package substitution.
    pub fn role_legacy_resources(&self) -> FrameworkRoleResources {
        FrameworkRoleResources {
            default_assistant: self.default_assistant.clone(),
            default_dialer: self.default_dialer.clone(),
            default_sms: self.default_sms.clone(),
        }
    }

}

/// Immutable narrow projection consumed by API-34 legacy role migration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FrameworkRoleResources {
    default_assistant: String,
    default_dialer: String,
    default_sms: String,
}

impl FrameworkRoleResources {
    /// Exact RRO-resolved value of `android:string/config_defaultAssistant`.
    pub fn config_default_assistant(&self) -> &str {
        &self.default_assistant
    }

    /// Exact RRO-resolved value of `android:string/config_defaultDialer`.
    pub fn config_default_dialer(&self) -> &str {
        &self.default_dialer
    }

    /// Exact RRO-resolved value of `android:string/config_defaultSms`.
    pub fn config_default_sms(&self) -> &str {
        &self.default_sms
    }
}

/// Layout-direction qualifier supplied by the current API-34 `Configuration`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum ResourceLayoutDirection {
    /// No layout-direction qualifier.
    Undefined = 0,
    /// Left-to-right qualifier.
    LeftToRight = 1,
    /// Right-to-left qualifier.
    RightToLeft = 2,
}

/// Exact configuration inputs used by API-34 `AssetManager.setConfiguration`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageResourcesConfiguration {
    /// Mobile country code qualifier.
    pub mcc: i32,
    /// Mobile network code qualifier.
    pub mnc: i32,
    /// Locale list encoded in the BCP-47 form accepted by `ResTable_config`.
    pub bcp47_locale: String,
    /// `Configuration.orientation` qualifier.
    pub orientation: i32,
    /// `Configuration.touchscreen` qualifier.
    pub touchscreen: i32,
    /// Target display density in dots per inch.
    pub density_dpi: i32,
    /// `Configuration.keyboard` qualifier.
    pub keyboard: i32,
    /// Combined keyboard-hidden/navigation-hidden input flags.
    pub keyboard_hidden: i32,
    /// `Configuration.navigation` qualifier.
    pub navigation: i32,
    /// Current display width in pixels.
    pub screen_width_px: i32,
    /// Current display height in pixels.
    pub screen_height_px: i32,
    /// Smallest available screen width in density-independent pixels.
    pub smallest_screen_width_dp: i32,
    /// Current screen width in density-independent pixels.
    pub screen_width_dp: i32,
    /// Current screen height in density-independent pixels.
    pub screen_height_dp: i32,
    /// API-34 `Configuration.screenLayout`, including round/not-round bits.
    pub screen_layout: i32,
    /// Explicit layout-direction qualifier for the calling user's configuration.
    pub layout_direction: ResourceLayoutDirection,
    /// API-34 `Configuration.uiMode` qualifier.
    pub ui_mode: i32,
    /// API-34 `Configuration.colorMode` qualifier.
    pub color_mode: i32,
    /// API-34 grammatical-gender qualifier.
    pub grammatical_gender: i32,
    /// Resource SDK version qualifier used by API-34 AssetManager.
    pub sdk_version: i32,
}

/// Immutable Package-authority asset facts for one user and package generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageResourcesAssetFacts {
    package_name: String,
    user_id: u32,
    package_generation: u64,
    base_apk: Option<PathBuf>,
    split_apks: Vec<PathBuf>,
    // Original ApplicationInfo/ResourcesKey library array, including code-only entries.
    shared_library_apks: Vec<PathBuf>,
    overlay_paths: Vec<PathBuf>,
}

impl PackageResourcesAssetFacts {
    /// Captures paths in API-34 ResourcesKey precedence order without querying Package state.
    pub fn new(
        package_name: String,
        user_id: u32,
        package_generation: u64,
        base_apk: Option<PathBuf>,
        split_apks: Vec<PathBuf>,
        shared_library_apks: Vec<PathBuf>,
        overlay_paths: Vec<PathBuf>,
    ) -> Result<Self, PackageResourcesError> {
        if package_name.is_empty() {
            return Err(PackageResourcesError::InvalidFacts(
                "package name is empty".to_owned(),
            ));
        }
        for (kind, path) in base_apk
            .iter()
            .map(|path| ("base APK", path))
            .chain(split_apks.iter().map(|path| ("split APK", path)))
            .chain(overlay_paths.iter().map(|path| ("overlay path", path)))
        {
            validate_package_asset_path(kind, path)?;
        }
        // ResourcesKey hashes/compares the complete original libDirs, which may include
        // code-only .jar files and native sonames. They are not APK paths to validate here.
        // ResourcesManager.apk_keys selects only .apk at its original asset-load point;
        // that loader owns shared-APK IOException logging/skipping and other failures.
        Ok(Self {
            package_name,
            user_id,
            package_generation,
            base_apk,
            split_apks,
            shared_library_apks,
            overlay_paths,
        })
    }

    /// Package identity associated with this exact asset graph.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Android user whose ordered overlay/idmap assets are captured.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// Caller-authoritative package/overlay asset generation.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    /// Optional package base APK; absent for a framework-only `android` ResourcesKey.
    pub fn base_apk(&self) -> Option<&Path> {
        self.base_apk.as_deref()
    }

    /// Split APK paths in Package authority order.
    pub fn split_apks(&self) -> &[PathBuf] {
        &self.split_apks
    }

    /// Complete ApplicationInfo library entries in dependency order, not a filtered APK key.
    /// ResourcesManager alone selects the .apk entries when opening assets.
    pub fn shared_library_apks(&self) -> &[PathBuf] {
        &self.shared_library_apks
    }

    /// ApplicationInfo overlay paths, including APK and fabricated paths, in Package order.
    pub fn overlay_paths(&self) -> &[PathBuf] {
        &self.overlay_paths
    }
}

/// Optional asset failure that API-34 ResourcesManager logs and skips.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageAssetLoadWarning {
    /// Optional asset class whose failure was skipped.
    pub kind: PackageAssetWarningKind,
    /// Exact authority-supplied path that failed to load.
    pub path: PathBuf,
    /// Native loading diagnostic corresponding to API-34 ResourcesManager logging.
    pub message: String,
}

/// Asset classes whose load failure API-34 ResourcesManager treats as non-fatal.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageAssetWarningKind {
    /// A dynamic shared-library APK.
    SharedLibrary,
    /// A per-user runtime-overlay idmap.
    Overlay,
}

struct NativePackageResourceGraph(NonNull<NativePackageResources>);

impl fmt::Debug for NativePackageResourceGraph {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("NativePackageResourceGraph")
            .field(&self.0)
            .finish()
    }
}

// ApkAssets remain immutable. Same-manager configuration updates and resource
// reads serialize through the resident AssetManager monitor/native borrowing lock.
unsafe impl Send for NativePackageResourceGraph {}
unsafe impl Sync for NativePackageResourceGraph {}

impl Drop for NativePackageResourceGraph {
    fn drop(&mut self) {
        // SAFETY: This wrapper uniquely owns the bridge allocation and drops it exactly once.
        unsafe { native_package_resources_destroy(self.0.as_ptr()) }
    }
}

#[derive(Debug)]
struct PackageResourcesGenerationInner {
    // The ResourcesImpl's actual final metrics allocation, shared rather than
    // reconstructed from AssetManager qualifiers. It does not retain the Impl.
    metrics: Arc<Mutex<native_display_metrics_value::DisplayMetrics>>,
    // Retained independently even though the native package graph also shares the framework graph.
    framework: Arc<FrameworkAssetGraph>,
    apk_assets: Option<ApkAssetsArrayReference>,
    text_value: AssetManagerValue,
    // Original AssetManager.this monitor, distinct from the native borrowing lock below.
    // The allocation belongs to this exact manager and is shared by every assets clone.
    java_monitor: Arc<parking_lot::ReentrantMutex<()>>,
    // AssetManager.Builder's actual mLoaders reference, not a Package identity inference.
    loaders: AssetManagerLoaders,
    native: Mutex<NativePackageResourceGraph>,
    xml_blocks: Arc<Mutex<XmlBlockCache>>,
    facts: Arc<PackageResourcesAssetFacts>,
    configuration: Mutex<PackageAssetConfiguration>,
    warnings: Arc<[PackageAssetLoadWarning]>,
    current: AtomicBool,
}

#[derive(Debug)]
struct PackageAssetConfiguration {
    generation: u64,
    value: PackageResourcesConfiguration,
}
impl PackageResourcesGenerationInner {
    fn configuration_generation(&self) -> u64 {
        self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner).generation
    }
    fn configuration(&self) -> PackageResourcesConfiguration {
        self.configuration.lock().unwrap_or_else(std::sync::PoisonError::into_inner).value.clone()
    }
}

/// Cloneable projection of one exact package/configuration generation.
#[derive(Clone, Debug)]
pub struct PackageResourcesGeneration {
    inner: Arc<PackageResourcesGenerationInner>,
}

/// The unconfigured AssetManager produced by the original builder. It is private to construction
/// until configuration/display inputs have been read; dropping it releases the same assets.
#[derive(Debug)]
pub struct PreparedPackageResources {
    framework: Arc<FrameworkAssetGraph>,
    apk_assets: Option<ApkAssetsArrayReference>,
    text_value: AssetManagerValue,
    native: NativePackageResourceGraph,
    facts: PackageResourcesAssetFacts,
    loaders: AssetManagerLoaders,
}

impl PreparedPackageResources {
    /// Original Builder assigns its complete accepted mApkAssets array to the
    /// same unpublished manager, retaining its original per-Apk StringBlocks.
    pub fn set_apk_assets(&mut self, assets: ApkAssetsArrayReference) {
        self.apk_assets = Some(assets);
    }
    /// Completes ResourcesImpl using that same AssetManager, not a new manager or copied engine.
    pub fn finish(self, configuration: PackageResourcesConfiguration,
        metrics: Arc<Mutex<native_display_metrics_value::DisplayMetrics>>)
        -> Result<PackageResourcesGeneration, PackageResourcesError> {
        let native_configuration = NativeConfiguration::new(&configuration)?;
        let mut error = [0 as c_char; 512];
        // SAFETY: The unshared prepared manager and borrowed qualifiers remain live throughout.
        if !unsafe { native_package_resources_configure(self.native.0.as_ptr(),
            &native_configuration.raw, error.as_mut_ptr(), error.len()) } {
            return Err(package_bridge_error(&error));
        }
        Ok(PackageResourcesGeneration { inner: Arc::new(PackageResourcesGenerationInner {
            metrics,
            framework: self.framework, native: Mutex::new(self.native),
            apk_assets: self.apk_assets,
            text_value: self.text_value,
            java_monitor: Arc::new(parking_lot::ReentrantMutex::new(())),
            loaders: self.loaders,
            xml_blocks: Arc::new(Mutex::new(XmlBlockCache::default())),
            facts: Arc::new(self.facts), configuration: Mutex::new(PackageAssetConfiguration {
                generation: 0, value: configuration }),
            warnings: Vec::new().into(), current: AtomicBool::new(true),
        }) })
    }
}

impl PackageResourcesGeneration {
    /// The same mApkAssets reference issued for this manager generation.
    pub fn apk_assets(&self) -> Option<ApkAssetsArrayReference> { self.inner.apk_assets.clone() }
    /// Returns the immutable identity and ordered asset facts for this generation.
    pub fn facts(&self) -> &PackageResourcesAssetFacts {
        &self.inner.facts
    }

    /// Caller-authoritative configuration generation.
    pub fn configuration_generation(&self) -> u64 {
        self.inner.configuration_generation()
    }

    /// Exact native configuration applied to this generation's AssetManager2.
    pub fn configuration(&self) -> PackageResourcesConfiguration {
        self.inner.configuration()
    }

    /// Optional shared-library/overlay failures skipped while constructing this asset graph.
    pub fn warnings(&self) -> &[PackageAssetLoadWarning] {
        &self.inner.warnings
    }

    /// Resolves a value using this retained AssetManager and optional density override.
    /// As in AssetManager, isUpToDate governs cache reuse, not reads from a live manager.
    pub fn resolve_resource(
        &self,
        resource_id: u32,
        density_override: u16,
        resolve_references: bool,
    ) -> Result<ResolvedResourceValue, PackageResourcesError> {
        if resource_id == 0 {
            return Err(PackageResourcesError::NotFound(
                "Resource ID #0x0".to_owned(),
            ));
        }
        let _asset_monitor = self.inner.java_monitor.lock();
        let native = self.inner.native.lock().map_err(|_| {
            PackageResourcesError::Stale(
                "package resource AssetManager2 lock was poisoned".to_owned(),
            )
        })?;
        let mut state = ResourceValueCallbackState::default();
        let mut error_buffer = [0 as c_char; 512];
        // SAFETY: The native handle and callback state remain alive for the synchronous lookup.
        let success = unsafe {
            native_package_resources_get_resource(
                native.0.as_ptr(),
                resource_id,
                density_override,
                resolve_references,
                resource_value_callback,
                &mut state as *mut ResourceValueCallbackState as *mut c_void,
                error_buffer.as_mut_ptr(),
                error_buffer.len(),
            )
        };
        drop(native);
        if success == 1 {
            return Err(PackageResourcesError::NotFound(format!("Resource ID #0x{resource_id:x}")));
        }
        resolved_resource_from_callback(
            ResourceSource::Package(Arc::clone(&self.inner)),
            resource_id,
            success == 0,
            state,
            &error_buffer,
        )
    }

    /// Creates a system Context theme bound to this exact Resources/configuration generation.
    /// The caller invokes this on the framework Resources generation backing the system Context.
    pub fn system_context_theme_generation(
        &self,
        theme_generation: u64,
        styles: Vec<SystemContextThemeStyle>,
    ) -> Result<SystemContextThemeGeneration, PackageResourcesError> {
        SystemContextThemeGeneration::create(self, theme_generation, styles)
    }

    /// True only while explicitly valid and every retained ApkAssets/idmap is up to date.
    pub fn is_current(&self) -> bool {
        if !self.inner.current.load(Ordering::Acquire) {
            return false;
        }
        let _asset_monitor = self.inner.java_monitor.lock();
        let native = match self.inner.native.lock() {
            Ok(native) => native,
            Err(_) => {
                self.inner.current.store(false, Ordering::Release);
                return false;
            }
        };
        // SAFETY: The native allocation lives for the entire call and access to AssetManager2 is
        // serialized by the generation lock.
        let up_to_date = unsafe { native_package_resources_is_up_to_date(native.0.as_ptr()) };
        if !up_to_date {
            self.inner.current.store(false, Ordering::Release);
        }
        up_to_date
    }

    /// Checks exact user/package/package-config generations before a consumer uses this graph.
    pub fn matches(
        &self,
        user_id: u32,
        package_name: &str,
        package_generation: u64,
        configuration_generation: u64,
    ) -> bool {
        self.inner.facts.user_id == user_id
            && self.inner.facts.package_name == package_name
            && self.inner.facts.package_generation == package_generation
            && self.inner.configuration_generation() == configuration_generation
            && self.is_current()
    }

    /// Invalidates this generation and every clone. Publication/overlay owners call this when
    /// the injected package graph is superseded.
    pub fn invalidate(&self) {
        self.inner.current.store(false, Ordering::Release);
    }

    /// Publishes a new configuration view over the same exact loaded asset graph.
    ///
    /// The old generation is atomically invalidated only after the new native view succeeds.
    pub fn reconfigure(
        &self,
        configuration_generation: u64,
        configuration: PackageResourcesConfiguration,
    ) -> Result<Self, PackageResourcesError> {
        if configuration_generation <= self.inner.configuration_generation() {
            return Err(PackageResourcesError::InvalidFacts(format!(
                "configuration generation {configuration_generation} does not supersede {}",
                self.inner.configuration_generation()
            )));
        }
        if !self.is_current() {
            return Err(PackageResourcesError::Stale(
                "package resources generation is no longer current".to_owned(),
            ));
        }
        let native_configuration = NativeConfiguration::new(&configuration)?;
        let mut error_buffer = [0 as c_char; 512];
        // Match loadXmlResourceParser's cache -> AssetManager order. Configuration flushes
        // the same ResourcesImpl cache without resetting its cyclical replacement position.
        let mut xml_blocks = self.inner.xml_blocks.lock().map_err(|_| {
            PackageResourcesError::Stale("resource XML cache lock was poisoned".to_owned())
        })?;
        let _asset_monitor = self.inner.java_monitor.lock();
        let source_native = self.inner.native.lock().map_err(|_| {
            PackageResourcesError::Stale(
                "package resource AssetManager2 lock was poisoned".to_owned(),
            )
        })?;
        // SAFETY: The source handle and configuration buffer remain alive for the call. The
        // bridge returns a separately owned AssetManager2 sharing immutable ApkAssets.
        let native = unsafe {
            native_package_resources_reconfigure(
                source_native.0.as_ptr(),
                &native_configuration.raw,
                error_buffer.as_mut_ptr(),
                error_buffer.len(),
            )
        };
        let native = NonNull::new(native).ok_or_else(|| package_bridge_error(&error_buffer))?;
        // SAFETY: The newly created native generation is owned locally and its asset graph is
        // immutable. Reject an already-stale graph before publication.
        if !unsafe { native_package_resources_is_up_to_date(native.as_ptr()) } {
            // SAFETY: The allocation has not been published.
            unsafe { native_package_resources_destroy(native.as_ptr()) };
            self.inner.current.store(false, Ordering::Release);
            return Err(PackageResourcesError::Stale(
                "package assets changed during reconfiguration".to_owned(),
            ));
        }
        if self
            .inner
            .current
            .compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            // SAFETY: Publication lost the currentness race; destroy the unpublished allocation.
            unsafe { native_package_resources_destroy(native.as_ptr()) };
            return Err(PackageResourcesError::Stale(
                "package resources generation was invalidated during reconfiguration".to_owned(),
            ));
        }
        xml_blocks.flush();
        Ok(Self {
            inner: Arc::new(PackageResourcesGenerationInner {
                metrics: self.inner.metrics.clone(),
                framework: Arc::clone(&self.inner.framework),
                apk_assets: self.inner.apk_assets.clone(),
                text_value: AssetManagerValue::default(),
                java_monitor: Arc::new(parking_lot::ReentrantMutex::new(())),
                loaders: self.inner.loaders,
                native: Mutex::new(NativePackageResourceGraph(native)),
                xml_blocks: Arc::clone(&self.inner.xml_blocks),
                facts: Arc::clone(&self.inner.facts),
                configuration: Mutex::new(PackageAssetConfiguration {
                    generation: configuration_generation, value: configuration }),
                warnings: Arc::clone(&self.inner.warnings),
                current: AtomicBool::new(true),
            }),
        })
    }
}

/// One ordered style application in the system Context theme generation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SystemContextThemeStyle {
    /// Style resource identifier already selected by the system Context authority.
    pub resource_id: u32,
    /// Whether this style replaces attributes applied by earlier styles.
    pub force: bool,
}

struct NativeSystemThemeGraph(NonNull<NativeSystemTheme>);

impl fmt::Debug for NativeSystemThemeGraph {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("NativeSystemThemeGraph")
            .field(&self.0)
            .finish()
    }
}

unsafe impl Send for NativeSystemThemeGraph {}

impl Drop for NativeSystemThemeGraph {
    fn drop(&mut self) {
        // SAFETY: This wrapper uniquely owns the bridge allocation and drops it exactly once.
        unsafe { native_system_theme_destroy(self.0.as_ptr()) }
    }
}

#[derive(Debug)]
struct SystemContextThemeGenerationInner {
    package: Arc<PackageResourcesGenerationInner>,
    native: Mutex<NativeSystemThemeGraph>,
    theme_generation: u64,
    styles: Arc<[SystemContextThemeStyle]>,
    current: AtomicBool,
}

/// Cloneable system Context theme tied to one exact package/configuration generation.
#[derive(Clone, Debug)]
pub struct SystemContextThemeGeneration {
    inner: Arc<SystemContextThemeGenerationInner>,
}

/// Exact `android:string/config_icon_mask` value retained with its originating generations.
///
/// Consumers must compare the identities and call [`Self::is_current`] immediately before use;
/// this value must never be cached across Package, configuration, theme, overlay, or idmap changes.
#[derive(Clone, Debug)]
pub struct AdaptiveIconMaskResource {
    theme: Arc<SystemContextThemeGenerationInner>,
    path_data: String,
}

impl AdaptiveIconMaskResource {
    /// Path data in the API-34 adaptive-icon 100x100 viewport.
    pub fn path_data(&self) -> &str {
        &self.path_data
    }

    /// Android package whose exact asset graph supplied the framework resource.
    pub fn package_name(&self) -> &str {
        &self.theme.package.facts.package_name
    }

    /// Android user whose ordered overlay/idmap assets supplied the resource.
    pub fn user_id(&self) -> u32 {
        self.theme.package.facts.user_id
    }

    /// Package/overlay authority generation that supplied the resource.
    pub fn package_generation(&self) -> u64 {
        self.theme.package.facts.package_generation
    }

    /// Resources configuration generation that selected the resource.
    pub fn configuration_generation(&self) -> u64 {
        self.theme.package.configuration_generation()
    }

    /// System Context theme generation retained beside the resource.
    pub fn theme_generation(&self) -> u64 {
        self.theme.theme_generation
    }

    /// True only while the exact package/configuration/theme graph remains current.
    pub fn is_current(&self) -> bool {
        SystemContextThemeGeneration {
            inner: Arc::clone(&self.theme),
        }
        .is_current()
    }

    /// Checks the full identity expected by a generation-bound Graphics adapter.
    pub fn matches(
        &self,
        package_name: &str,
        user_id: u32,
        package_generation: u64,
        configuration_generation: u64,
        theme_generation: u64,
    ) -> bool {
        self.package_name() == package_name
            && self.user_id() == user_id
            && self.package_generation() == package_generation
            && self.configuration_generation() == configuration_generation
            && self.theme_generation() == theme_generation
            && self.is_current()
    }
}

impl SystemContextThemeGeneration {
    fn create(
        package: &PackageResourcesGeneration,
        theme_generation: u64,
        styles: Vec<SystemContextThemeStyle>,
    ) -> Result<Self, PackageResourcesError> {
        if styles.is_empty() {
            return Err(PackageResourcesError::InvalidFacts(
                "system Context theme has no applied style".to_owned(),
            ));
        }
        if styles.iter().any(|style| style.resource_id == 0) {
            return Err(PackageResourcesError::InvalidFacts(
                "system Context theme contains a zero style resource identifier".to_owned(),
            ));
        }
        if !package.is_current() {
            return Err(PackageResourcesError::Stale(
                "package resources generation is no longer current".to_owned(),
            ));
        }
        let style_ids = styles
            .iter()
            .map(|style| style.resource_id)
            .collect::<Vec<_>>();
        let force = styles
            .iter()
            .map(|style| u8::from(style.force))
            .collect::<Vec<_>>();
        let _asset_monitor = package.inner.java_monitor.lock();
        let package_native = package.inner.native.lock().map_err(|_| {
            PackageResourcesError::Stale(
                "package resource AssetManager2 lock was poisoned".to_owned(),
            )
        })?;
        let mut error_buffer = [0 as c_char; 512];
        // SAFETY: The package handle and style arrays remain alive for the synchronous call.
        let native = unsafe {
            native_system_theme_create(
                package_native.0.as_ptr(),
                style_ids.as_ptr(),
                force.as_ptr(),
                styles.len(),
                error_buffer.as_mut_ptr(),
                error_buffer.len(),
            )
        };
        drop(package_native);
        let native = NonNull::new(native).ok_or_else(|| package_bridge_error(&error_buffer))?;
        if !package.is_current() {
            // SAFETY: The theme was not published and is uniquely owned here.
            unsafe { native_system_theme_destroy(native.as_ptr()) };
            return Err(PackageResourcesError::Stale(
                "package resources changed while constructing the system theme".to_owned(),
            ));
        }
        Ok(Self {
            inner: Arc::new(SystemContextThemeGenerationInner {
                package: Arc::clone(&package.inner),
                native: Mutex::new(NativeSystemThemeGraph(native)),
                theme_generation,
                styles: styles.into(),
                current: AtomicBool::new(true),
            }),
        })
    }

    /// Caller-authoritative system theme generation.
    pub fn theme_generation(&self) -> u64 {
        self.inner.theme_generation
    }

    /// Configuration generation to which the native Theme is bound.
    pub fn configuration_generation(&self) -> u64 {
        self.inner.package.configuration_generation()
    }

    /// Framework/system resource facts on which this Context theme was constructed.
    pub fn resource_facts(&self) -> &PackageResourcesAssetFacts {
        &self.inner.package.facts
    }

    /// Ordered style applications captured by this theme generation.
    pub fn styles(&self) -> &[SystemContextThemeStyle] {
        &self.inner.styles
    }

    /// True only while this theme and its package/configuration generation remain current.
    pub fn is_current(&self) -> bool {
        if !self.inner.current.load(Ordering::Acquire) {
            return false;
        }
        PackageResourcesGeneration {
            inner: Arc::clone(&self.inner.package),
        }
        .is_current()
    }

    /// Checks the exact theme and configuration generations before Graphics consumes the theme.
    pub fn matches(&self, theme_generation: u64, configuration_generation: u64) -> bool {
        self.inner.theme_generation == theme_generation
            && self.inner.package.configuration_generation() == configuration_generation
            && self.is_current()
    }

    /// Invalidates this theme generation and every clone.
    pub fn invalidate(&self) {
        self.inner.current.store(false, Ordering::Release);
    }

    /// Recreates the same ordered system styles on a new package/configuration generation.
    pub fn rebase(
        &self,
        package: &PackageResourcesGeneration,
        theme_generation: u64,
    ) -> Result<Self, PackageResourcesError> {
        self.replace(package, theme_generation, self.inner.styles.to_vec())
    }

    /// Publishes a new theme/style generation and invalidates every clone of this generation.
    pub fn replace(
        &self,
        package: &PackageResourcesGeneration,
        theme_generation: u64,
        styles: Vec<SystemContextThemeStyle>,
    ) -> Result<Self, PackageResourcesError> {
        if theme_generation <= self.inner.theme_generation {
            return Err(PackageResourcesError::InvalidFacts(format!(
                "theme generation {theme_generation} does not supersede {}",
                self.inner.theme_generation
            )));
        }
        if self.inner.package.facts.package_name != package.inner.facts.package_name
            || self.inner.package.facts.user_id != package.inner.facts.user_id
        {
            return Err(PackageResourcesError::InvalidFacts(
                "system theme replacement changed package or user identity".to_owned(),
            ));
        }
        if package.inner.configuration_generation() < self.inner.package.configuration_generation()
            || package.inner.facts.package_generation < self.inner.package.facts.package_generation
        {
            return Err(PackageResourcesError::InvalidFacts(
                "system theme replacement moved package/configuration generation backwards"
                    .to_owned(),
            ));
        }
        let rebased = Self::create(package, theme_generation, styles)?;
        if self
            .inner
            .current
            .compare_exchange(true, false, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            rebased.invalidate();
            return Err(PackageResourcesError::Stale(
                "system theme was invalidated during replacement".to_owned(),
            ));
        }
        Ok(rebased)
    }

    /// Resolves one theme attribute and follows ordinary resource references.
    pub fn resolve_attribute(
        &self,
        attribute_id: u32,
    ) -> Result<ResolvedResourceValue, PackageResourcesError> {
        if attribute_id == 0 {
            return Err(PackageResourcesError::InvalidFacts(
                "theme attribute identifier is zero".to_owned(),
            ));
        }
        if !self.is_current() {
            return Err(PackageResourcesError::Stale(
                "system Context theme is no longer current".to_owned(),
            ));
        }
        let native = self.inner.native.lock().map_err(|_| {
            PackageResourcesError::Stale("native Theme lock was poisoned".to_owned())
        })?;
        let _asset_monitor = self.inner.package.java_monitor.lock();
        let mut state = ResourceValueCallbackState::default();
        let mut error_buffer = [0 as c_char; 512];
        // SAFETY: The native theme and callback state remain alive for the synchronous lookup.
        let success = unsafe {
            native_system_theme_resolve_attribute(
                native.0.as_ptr(),
                attribute_id,
                resource_value_callback,
                &mut state as *mut ResourceValueCallbackState as *mut c_void,
                error_buffer.as_mut_ptr(),
                error_buffer.len(),
            )
        };
        drop(native);
        if !self.is_current() {
            return Err(PackageResourcesError::Stale(
                "system Context theme changed during attribute resolution".to_owned(),
            ));
        }
        resolved_resource_from_callback(
            ResourceSource::Package(Arc::clone(&self.inner.package)),
            attribute_id,
            success,
            state,
            &error_buffer,
        )
    }

    /// Resolves the adaptive-icon mask from this exact system Context Resources generation.
    ///
    /// The lookup is fixed to `android:string/config_icon_mask`; it does not scan assets or accept
    /// a caller-provided name. Missing, wrong-type, empty, stale, or superseded values fail closed.
    pub fn adaptive_icon_mask_resource(
        &self,
    ) -> Result<AdaptiveIconMaskResource, PackageResourcesError> {
        if !self.is_current() {
            return Err(PackageResourcesError::Stale(
                "system Context theme is no longer current".to_owned(),
            ));
        }
        let path_data = read_config_icon_mask_from_generation(&self.inner.package)?;
        if path_data.is_empty() || path_data.as_bytes().contains(&0) {
            return Err(PackageResourcesError::InvalidFacts(
                "android:string/config_icon_mask is empty or contains NUL".to_owned(),
            ));
        }
        if !self.is_current() {
            return Err(PackageResourcesError::Stale(
                "system Context theme changed during config_icon_mask resolution".to_owned(),
            ));
        }
        Ok(AdaptiveIconMaskResource {
            theme: Arc::clone(&self.inner),
            path_data,
        })
    }
}

#[derive(Debug)]
struct NativeResourceValueData {
    cookie: i32,
    data_type: u8,
    data: u32,
    resolved_resource_id: u32,
    changing_configurations: u32,
    density: u16,
    string_value: Option<String>,
}

#[derive(Default)]
struct ResourceValueCallbackState {
    value: Option<NativeResourceValueData>,
    error: Option<String>,
}

#[derive(Clone, Debug)]
enum ResourceSource {
    Package(Arc<PackageResourcesGenerationInner>),
    System(SystemResourceAssets),
}

/// Original AssetManager.mLoaders reference produced by the reached system/no-loader builders.
/// Non-empty ResourcesLoader construction/addition has no admitted producer in this owner yet;
/// it must supply its actual objects before that separate path can be implemented.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AssetManagerLoaders {
    /// The builder received no loaders and stored its original null array.
    None,
}

/// ResourcesImpl's shared asset access, preserving system versus package manager ownership.
#[derive(Clone, Debug)]
pub struct ResourceAssets {
    source: ResourceSource,
}

impl From<PackageResourcesGeneration> for ResourceAssets {
    fn from(resources: PackageResourcesGeneration) -> Self {
        Self {
            source: ResourceSource::Package(resources.inner),
        }
    }
}

impl From<SystemResourceAssets> for ResourceAssets {
    fn from(resources: SystemResourceAssets) -> Self {
        Self {
            source: ResourceSource::System(resources),
        }
    }
}

impl ResourceAssets {
    /// AssetManager.getLoaders on this exact manager. Its null array becomes the original
    /// empty List, which ResourcesKey in turn normalizes to its null-loader key.
    pub fn loaders(&self) -> AssetManagerLoaders {
        match &self.source {
            ResourceSource::Package(package) => package.loaders,
            ResourceSource::System(system) => system.loaders(),
        }
    }
    /// Binds the seven already-selected STYLE columns to their actual AssetManager source.
    /// Cookie is the original native cookie (Java's +1 has already been removed by the
    /// AttributeResolution bridge). No resource ID lookup or Theme replay occurs here.
    pub fn styled_value(&self, attribute_id: u32, columns: [u32; 7],
        string_value: Option<String>) -> StyledResourceValue {
        StyledResourceValue { source: self.source.clone(), attribute_id,
            data_type: columns[0] as u8, data: columns[1], cookie: columns[2] as i32,
            resource_id: columns[3], changing_configurations: columns[4],
            density: columns[5] as u16, source_resource_id: columns[6], string_value }
    }

    /// ResourcesImpl.flushLayoutCache on this exact package generation's shared XmlBlock cache.
    pub fn flush_layout_cache(&self) -> Result<(), PackageResourcesError> {
        let ResourceSource::Package(package) = &self.source else {
            return Err(PackageResourcesError::InvalidFacts(
                "package layout cache requested from system Resources".to_owned()));
        };
        package.xml_blocks.lock().map_err(|_|
            PackageResourcesError::Stale("resource XML cache lock was poisoned".to_owned()))?
            .flush();
        Ok(())
    }

    /// Returns this package ResourcesImpl's current AssetManager configuration generation.
    /// System ResourcesImpl uses its distinct mutable system AssetManager path.
    pub fn configuration_generation(&self) -> Option<u64> {
        match &self.source {
            ResourceSource::Package(package) => Some(package.configuration_generation()),
            ResourceSource::System(_) => None,
        }
    }

    /// Original AssetManager.setConfiguration for ResourcesImpl.updateConfiguration.
    /// Mutate the same AssetManager2 and its qualifier fields; existing Theme/XML
    /// references keep that same manager. This does not invalidate an asset graph
    /// or create the separate ResourcesManager replacement-generation operation.
    pub fn configure_same_manager(&self, configuration: PackageResourcesConfiguration)
        -> Result<(), PackageResourcesError> {
        let ResourceSource::Package(package) = &self.source else {
            return Err(PackageResourcesError::InvalidFacts(
                "system AssetManager uses its original system configure entry".to_owned()));
        };
        let configuration_native = NativeConfiguration::new(&configuration)?;
        let mut error = [0 as c_char; 512];
        let _monitor = package.java_monitor.lock();
        let native = package.native.lock().map_err(|_| PackageResourcesError::Bridge(
            "Native package AssetManager borrowing lock was poisoned".to_owned()))?;
        // SAFETY: This exact resident manager and qualifiers stay live under the
        // original AssetManager monitor and native borrow for the synchronous setter.
        if !unsafe { native_package_resources_configure(native.0.as_ptr(),
            &configuration_native.raw, error.as_mut_ptr(), error.len()) } {
            return Err(package_bridge_error(&error));
        }
        let mut state = package.configuration.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.value = configuration;
        state.generation = state.generation.wrapping_add(1);
        Ok(())
    }

    /// Reconfigures a package ResourcesImpl over its same loaded asset graph, invalidating the
    /// previous view only after the replacement is ready. Called under ResourcesImpl mAccessLock.
    pub fn reconfigure(&self, generation: u64,
        configuration: PackageResourcesConfiguration) -> Result<Self, PackageResourcesError> {
        let ResourceSource::Package(package) = &self.source else {
            return Err(PackageResourcesError::InvalidFacts(
                "system ResourcesImpl cannot use package reconfigure".to_owned()));
        };
        PackageResourcesGeneration { inner: Arc::clone(package) }
            .reconfigure(generation, configuration).map(Self::from)
    }

    /// Converts a dimension with the actual owning ResourcesImpl metrics.
    pub fn apply_dimension(&self, unit: u32, value: f32) -> Result<f32, PackageResourcesError> {
        match &self.source {
            ResourceSource::System(system) => system.apply_dimension(unit, value),
            ResourceSource::Package(package) => {
                let metrics = package.metrics.lock().unwrap().clone();
                typed_value::apply_dimension(unit, value, &metrics).map_err(|failure| {
                    let is_exception = native_throwable_sdk::is_exception(&failure);
                    PackageResourcesError::Original { failure, not_found: false, is_exception }
                })
            },
        }
    }

    /// Calls the original unthemed ResourcesImpl color loader, not a Graphics-local parser.
    ///
    /// # Safety
    /// Adopt or release the result once through the ColorStateList owner's C boundary.
    #[cfg(not(native_framework_libcore))]
    pub unsafe fn load_color_handle(
        &self,
        id: u32,
    ) -> Result<NonNull<c_void>, PackageResourcesError> {
        match &self.source {
            ResourceSource::System(system) => system.color_handle(id),
            ResourceSource::Package(_) => Err(PackageResourcesError::Bridge(
                "package ResourcesImpl complex-color loader is not attached".to_owned(),
            )),
        }
    }

    /// Resolves through the originating manager, without creating a new asset view.
    pub fn resolve_resource(
        &self,
        resource_id: u32,
        density: u16,
        resolve: bool,
    ) -> Result<ResolvedResourceValue, PackageResourcesError> {
        match &self.source {
            ResourceSource::Package(package) => PackageResourcesGeneration {
                inner: Arc::clone(package),
            }
            .resolve_resource(resource_id, density, resolve),
            ResourceSource::System(system) => {
                system.resolve_resource(resource_id, density, resolve)
            }
        }
    }

    /// Current density of the originating ResourcesImpl for original Drawable field reads.
    /// Package asset generations retain the same final metrics object supplied by their Impl.
    pub fn density_dpi(&self) -> i32 {
        match &self.source {
            ResourceSource::Package(package) => package.metrics.lock().unwrap().density_dpi,
            ResourceSource::System(system) => system.density_dpi(),
        }
    }

    /// Cache-reuse eligibility, separate from the lifetime of retained AssetManager readers.
    pub fn is_current(&self) -> bool {
        self.source.ensure_current().is_ok()
    }
}

impl ResourceSource {
    fn ensure_current(&self) -> Result<(), PackageResourcesError> {
        match self {
            Self::Package(package) => ensure_package_inner_current(package),
            // AssetManager.sSystem has no Package generation; it lives with its original owner.
            Self::System(_) => Ok(()),
        }
    }

    fn read_asset(&self, cookie: i32, path: &str) -> Result<Vec<u8>, PackageResourcesError> {
        match self {
            Self::Package(package) => read_asset_from_generation(package, cookie, path),
            Self::System(system) => system.read_asset(cookie, path),
        }
    }
}

/// Resolved TypedValue data retaining its original Resources/AssetManager source.
#[derive(Clone, Debug)]
pub struct ResolvedResourceValue {
    source: ResourceSource,
    requested_resource_id: u32,
    value: Arc<NativeResourceValueData>,
}

impl ResolvedResourceValue {
    /// Original system binding retained by this value; package bindings are not interchangeable.
    pub fn system_source(&self) -> Option<&SystemResourceAssets> {
        match &self.source {
            ResourceSource::System(system) => Some(system),
            ResourceSource::Package(_) => None,
        }
    }

    #[cfg(native_framework_libcore)]
    fn validate_system_lookup(&self, package_error: &str) -> Result<(), PackageResourcesError> {
        if self.system_source().is_none() {
            return Err(PackageResourcesError::Bridge(package_error.to_owned()));
        }
        if self.value.string_value.as_deref().is_some_and(|path| path.as_bytes().contains(&0)) {
            return Err(PackageResourcesError::Bridge("resource path contains NUL".to_owned()));
        }
        Ok(())
    }

    /// Loads the exact selected value through the original system ResourcesImpl cache.
    #[cfg(native_framework_libcore)]
    pub(crate) fn load_drawable(&self, density: u16, uptime: u64)
        -> Result<Option<crate::native_graphics_drawable::DrawableInstanceHandle>, PackageResourcesError> {
        self.validate_system_lookup("package ResourcesImpl drawable loader is not attached")?;
        crate::native_system_resources::system_drawable(self, density, uptime)
            .map_err(original_system_failure)
    }

    /// Loads the exact selected unthemed color through the original system ResourcesImpl cache.
    #[cfg(native_framework_libcore)]
    pub(crate) fn load_color(&self)
        -> Result<native_color_state_list_client::ColorStateList, PackageResourcesError> {
        self.validate_system_lookup("package ResourcesImpl complex-color loader is not attached")?;
        crate::native_system_resources::system_color_value(self).map_err(original_system_failure)
    }

    /// Original inline ComplexColor lookup through getColorStateListFromInt.
    #[cfg(native_framework_libcore)]
    pub(crate) fn load_inline_complex_color(&self)
        -> Result<native_color_state_list_client::ColorStateList, PackageResourcesError> {
        if !(0x1c..=0x1f).contains(&self.data_type()) {
            return Err(PackageResourcesError::Bridge(
                "ResourcesImpl non-inline ComplexColor dispatch is not attached".to_owned(),
            ));
        }
        self.load_color()
    }

    /// Loads through this value's original ResourcesImpl, including its Drawable caches.
    ///
    /// # Safety
    /// Adopt a present unique handle in the single Drawable owner and release it exactly once.
    /// None is the original nullable ResourcesImpl decode result, not a failure.
    #[cfg(not(native_framework_libcore))]
    pub unsafe fn load_drawable_handle(
        &self,
        density: u16,
        uptime: u64,
    ) -> Result<Option<NonNull<c_void>>, PackageResourcesError> {
        let source = self.system_source().ok_or_else(|| {
            PackageResourcesError::Bridge(
                "package ResourcesImpl drawable loader is not attached".to_owned(),
            )
        })?;
        source.drawable_value_handle(self, density, uptime)
    }

    /// Borrows the exact selected TypedValue through C without repeating resource resolution.
    pub fn with_native_value<T>(
        &self,
        call: impl FnOnce(*const SystemResourceValue) -> T,
    ) -> Result<T, PackageResourcesError> {
        let string = self
            .value
            .string_value
            .as_deref()
            .map(CString::new)
            .transpose()
            .map_err(|_| PackageResourcesError::Bridge("resource path contains NUL".to_owned()))?;
        let raw = SystemResourceValue {
            cookie: self.value.cookie,
            data_type: self.data_type(),
            data: self.data(),
            requested_id: self.requested_resource_id(),
            resolved_id: self.resolved_resource_id(),
            configurations: self.changing_configurations(),
            density: self.density(),
            string: string.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
        };
        Ok(call(&raw))
    }

    /// Reached ResourcesImpl.loadComplexColor inline branch, sharing getColorStateListFromInt.
    /// XML GradientColor/selector dispatch is not yet attached to this entry.
    ///
    /// # Safety
    /// Adopt/release the returned ColorStateList handle exactly once through its owner.
    #[cfg(not(native_framework_libcore))]
    pub unsafe fn load_inline_complex_color_handle(
        &self,
    ) -> Result<NonNull<c_void>, PackageResourcesError> {
        if !(0x1c..=0x1f).contains(&self.data_type()) {
            return Err(PackageResourcesError::Bridge(
                "ResourcesImpl non-inline ComplexColor dispatch is not attached".to_owned(),
            ));
        }
        self.load_color_handle()
    }
    /// Loads this exact value through its ResourcesImpl's unthemed complex-color cache.
    ///
    /// # Safety
    /// Adopt/release the returned ColorStateList owner's handle exactly once.
    #[cfg(not(native_framework_libcore))]
    pub unsafe fn load_color_handle(&self) -> Result<NonNull<c_void>, PackageResourcesError> {
        match &self.source {
            ResourceSource::System(system) => system.color_value_handle(self),
            ResourceSource::Package(_) => Err(PackageResourcesError::Bridge(
                "package ResourcesImpl complex-color loader is not attached".to_owned(),
            )),
        }
    }
    /// ResourcesImpl's Java long key: TypedValue.data is sign-extended before the OR.
    pub fn cache_key(&self) -> i64 {
        (i64::from(self.value.cookie.wrapping_add(1)) << 32) | i64::from(self.value.data as i32)
    }

    /// Resource identifier supplied to the lookup or theme-attribute request.
    pub fn requested_resource_id(&self) -> u32 {
        self.requested_resource_id
    }

    /// Final resource identifier after reference traversal.
    pub fn resolved_resource_id(&self) -> u32 {
        self.value.resolved_resource_id
    }

    /// API-34 `TypedValue.type` value.
    pub fn data_type(&self) -> u8 {
        self.value.data_type
    }

    /// API-34 `TypedValue.data` payload.
    pub fn data(&self) -> u32 {
        self.value.data
    }

    /// Native configuration-change mask accumulated during resolution.
    pub fn changing_configurations(&self) -> u32 {
        self.value.changing_configurations
    }

    /// Density qualifier selected for this value.
    pub fn density(&self) -> u16 {
        self.value.density
    }

    /// UTF-8 string-pool value when the resolved type is `TYPE_STRING`.
    pub fn string_value(&self) -> Option<&str> {
        self.value.string_value.as_deref()
    }

    /// Copies the non-asset bytes named by this string value from its exact ApkAssets cookie.
    pub fn read_asset(&self) -> Result<Vec<u8>, PackageResourcesError> {
        let path = self.value.string_value.as_deref().ok_or_else(|| {
            PackageResourcesError::InvalidFacts(
                "resolved resource value does not contain an asset path".to_owned(),
            )
        })?;
        self.source.read_asset(self.value.cookie, path)
    }

    /// Opens this string value as compiled binary XML with dynamic references remapped.
    pub fn open_compiled_xml(&self) -> Result<CompiledResourceXml, PackageResourcesError> {
        let path = self.value.string_value.as_deref().ok_or_else(|| {
            PackageResourcesError::InvalidFacts(
                "resolved resource value does not contain an XML path".to_owned(),
            )
        })?;
        match &self.source {
            ResourceSource::Package(package) => open_compiled_xml_from_generation(
                Arc::clone(package),
                self.value.cookie,
                path,
                self.requested_resource_id,
            ),
            ResourceSource::System(system) => {
                system.open_xml(self.value.cookie, path, self.requested_resource_id)
            }
        }
    }
}

unsafe extern "C" fn resource_value_callback(
    context: *mut c_void,
    cookie: i32,
    data_type: u8,
    data: u32,
    resolved_resource_id: u32,
    changing_configurations: u32,
    density: u16,
    string_value: *const c_char,
) -> bool {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if context.is_null() {
            return Err("resource bridge returned a null value context".to_owned());
        }
        let state = &mut *(context as *mut ResourceValueCallbackState);
        if state.value.is_some() {
            return Err("resource bridge returned more than one value".to_owned());
        }
        let string_value = if string_value.is_null() {
            None
        } else {
            Some(c_string(string_value, "resource string value")?)
        };
        state.value = Some(NativeResourceValueData {
            cookie,
            data_type,
            data,
            resolved_resource_id,
            changing_configurations,
            density,
            string_value,
        });
        Ok(())
    }));
    match result {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            if !context.is_null() {
                (*(context as *mut ResourceValueCallbackState)).error = Some(error);
            }
            false
        }
        Err(_) => {
            if !context.is_null() {
                (*(context as *mut ResourceValueCallbackState)).error =
                    Some("resource value callback panicked across native ABI".to_owned());
            }
            false
        }
    }
}

fn resolved_resource_from_callback(
    source: ResourceSource,
    requested_resource_id: u32,
    success: bool,
    state: ResourceValueCallbackState,
    error_buffer: &[c_char],
) -> Result<ResolvedResourceValue, PackageResourcesError> {
    if let Some(error) = state.error {
        return Err(PackageResourcesError::Bridge(error));
    }
    if !success {
        return Err(package_bridge_error(error_buffer));
    }
    let value = state.value.ok_or_else(|| {
        PackageResourcesError::Bridge("resource bridge returned no value".to_owned())
    })?;
    Ok(ResolvedResourceValue {
        source,
        requested_resource_id,
        value: Arc::new(value),
    })
}

/// Owned native XML parser retaining its XmlBlock independently of the ResourcesImpl cache.
pub struct XmlParserHandle(NonNull<NativeCompiledXml>);

impl XmlParserHandle {
    /// Borrows an existing C parser without acquiring ownership or changing its cursor.
    ///
    /// # Safety
    /// Handle must name a live native parser, exclusively available for this synchronous call.
    /// The callback must not destroy or retain it beyond the caller's owning XML lifetime.
    pub unsafe fn with_borrowed<T>(
        handle: *mut c_void,
        use_parser: impl FnOnce(&mut Self) -> Result<T, PackageResourcesError>,
    ) -> Result<T, PackageResourcesError> {
        let native = NonNull::new(handle.cast::<NativeCompiledXml>()).ok_or_else(|| {
            PackageResourcesError::InvalidFacts("native XML parser is null".to_owned())
        })?;
        let mut parser = std::mem::ManuallyDrop::new(Self(native));
        use_parser(&mut parser)
    }

    /// Transfers the parser to the internal C boundary. The receiver must adopt this handle
    /// exactly once or release it with native_compiled_xml_destroy.
    pub fn into_native_handle(self) -> *mut c_void {
        let parser = std::mem::ManuallyDrop::new(self);
        parser.0.as_ptr().cast()
    }
}

impl fmt::Debug for XmlParserHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("XmlParserHandle")
            .field(&self.0)
            .finish()
    }
}

// SAFETY: The parser cursor is uniquely owned and only advanced through mutable access; its
// shared block and asset references outlive it. It may move between threads but is not Sync.
unsafe impl Send for XmlParserHandle {}

impl Drop for XmlParserHandle {
    fn drop(&mut self) {
        // SAFETY: This wrapper uniquely owns the bridge allocation and drops it exactly once.
        unsafe { native_compiled_xml_destroy(self.0.as_ptr()) }
    }
}

/// Event types emitted by an Android compiled binary XML resource.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompiledXmlEventKind {
    /// Beginning of the document.
    StartDocument,
    /// End of the document.
    EndDocument,
    /// Namespace scope begins.
    StartNamespace,
    /// Namespace scope ends.
    EndNamespace,
    /// Element start tag.
    StartTag,
    /// Element end tag.
    EndTag,
    /// Text node.
    Text,
}

/// One immutable event copied from the generation-bound compiled XML cursor.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompiledXmlEvent {
    /// Event category.
    pub kind: CompiledXmlEventKind,
    /// Source line recorded by aapt2.
    pub line_number: u32,
    /// Element namespace URI for tag events.
    pub namespace_uri: Option<String>,
    /// Element name for tag events.
    pub name: Option<String>,
    /// Text contents for text events.
    pub text: Option<String>,
}

/// One attribute on the current compiled XML start tag.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompiledXmlAttribute {
    /// Runtime resource identifier of the attribute name, or zero when none exists.
    pub name_resource_id: u32,
    /// Attribute namespace URI.
    pub namespace_uri: Option<String>,
    /// Attribute name.
    pub name: String,
    /// Android value type; raw ApkAssets XML uses XmlBlock's normalized reference type.
    pub data_type: u8,
    /// Android value data, remapped only when the cursor has a resource generation.
    pub data: u32,
    /// XML string-pool value for `TYPE_STRING`.
    pub string_value: Option<String>,
    /// Original XML rawValue for any type, including present-empty strings.
    /// XmlBlock uses this before TypedValue coercion; it is not a resolved resource string.
    pub raw_value: Option<String>,
}

impl CompiledXmlAttribute {
    /// XmlBlock.getAttributeValue: rawValue first, then shared TypedValue coercion.
    pub fn xml_value(&self) -> Result<Option<String>, PackageResourcesError> {
        if let Some(raw) = &self.raw_value {
            return Ok(Some(raw.clone()));
        }
        if self.data_type == 0 {
            return Err(PackageResourcesError::InvalidFacts(
                "XmlBlock attribute has TYPE_NULL without rawValue".to_owned(),
            ));
        }
        typed_value::coerce_to_string(self.data_type, self.data).map_err(|error| {
            PackageResourcesError::InvalidFacts(format!("TypedValue string coercion: {error:?}"))
        })
    }
    /// XmlBlock integer access: only compiled integer types participate, not string parsing.
    pub fn int_value(&self, default_value: i32) -> i32 {
        if (0x10..=0x1f).contains(&self.data_type) {
            self.data as i32
        } else {
            default_value
        }
    }

    /// XmlBlock boolean access: every compiled integer type uses a nonzero test.
    pub fn boolean_value(&self, default_value: bool) -> bool {
        if (0x10..=0x1f).contains(&self.data_type) {
            self.data != 0
        } else {
            default_value
        }
    }
}

/// Styled value returned by API-34 `AttributeResolution::ApplyStyle`.
#[derive(Clone, Debug)]
pub struct StyledResourceValue {
    source: ResourceSource,
    attribute_id: u32,
    cookie: i32,
    data_type: u8,
    data: u32,
    resource_id: u32,
    changing_configurations: u32,
    density: u16,
    source_resource_id: u32,
    string_value: Option<String>,
}

impl StyledResourceValue {
    /// Copies the original selected STYLE7 row without resolving the resource again.
    /// Cookie retains its native signed bit pattern; the AttributeResolution bridge has
    /// already removed Java's cookie offset.
    pub fn native_row(&self) -> [u32; 7] {
        [u32::from(self.data_type), self.data, self.cookie as u32, self.resource_id,
            self.changing_configurations, u32::from(self.density), self.source_resource_id]
    }

    /// TypedArray.getValueAt retains the exact selected value; it does not look up the ID again.
    pub fn as_resolved_value(&self) -> ResolvedResourceValue {
        ResolvedResourceValue {
            source: self.source.clone(),
            requested_resource_id: self.resource_id,
            value: Arc::new(NativeResourceValueData {
                cookie: self.cookie,
                data_type: self.data_type,
                data: self.data,
                resolved_resource_id: self.resource_id,
                changing_configurations: self.changing_configurations,
                density: self.density,
                string_value: self.string_value.clone(),
            }),
        }
    }

    /// Requested styleable attribute identifier.
    pub fn attribute_id(&self) -> u32 {
        self.attribute_id
    }

    /// API-34 `TypedValue.type`.
    pub fn data_type(&self) -> u8 {
        self.data_type
    }

    /// API-34 `TypedValue.data`.
    pub fn data(&self) -> u32 {
        self.data
    }

    /// Final referenced resource identifier, if present.
    pub fn resource_id(&self) -> u32 {
        self.resource_id
    }

    /// Native configuration-change mask accumulated during style resolution.
    pub fn changing_configurations(&self) -> u32 {
        self.changing_configurations
    }

    /// Density qualifier selected for this value.
    pub fn density(&self) -> u16 {
        self.density
    }

    /// Resource identifier that supplied the selected styled value.
    pub fn source_resource_id(&self) -> u32 {
        self.source_resource_id
    }

    /// UTF-8 string-pool value for `TYPE_STRING`.
    pub fn string_value(&self) -> Option<&str> {
        self.string_value.as_deref()
    }

    /// Copies asset bytes referenced by this styled string value.
    pub fn read_asset(&self) -> Result<Vec<u8>, PackageResourcesError> {
        let path = self.string_value.as_deref().ok_or_else(|| {
            PackageResourcesError::InvalidFacts(
                "styled resource value does not contain an asset path".to_owned(),
            )
        })?;
        self.source.read_asset(self.cookie, path)
    }
}

/// ApkAssets XML cursor without a Resources generation or resource-reference resolution.
/// Its owned XML bytes use the same native parser and release implementation as resource XML.
#[derive(Debug)]
pub struct ApkAssetsXml {
    native: XmlParserHandle,
}

/// ApkAssets load failure is distinct from a subsequent openXml failure.
#[derive(Debug)]
pub enum ApkAssetsXmlOpenError {
    /// APK itself could not be loaded.
    Load(PackageResourcesError),
    /// APK loaded, but its requested XML could not be opened.
    Xml(PackageResourcesError),
}

impl ApkAssetsXml {
    /// Duplicates a borrowed descriptor and opens its XML with the original ApkAssets owner.
    pub fn open_fd(
        fd: RawFd,
        debug_name: &str,
        xml_path: &str,
    ) -> Result<Self, ApkAssetsXmlOpenError> {
        let debug_name = CString::new(debug_name).map_err(|_| {
            ApkAssetsXmlOpenError::Load(PackageResourcesError::InvalidFacts(
                "APK source name contains NUL".to_owned(),
            ))
        })?;
        let xml_path = CString::new(xml_path).map_err(|_| {
            ApkAssetsXmlOpenError::Xml(PackageResourcesError::InvalidFacts(
                "APK XML path contains NUL".to_owned(),
            ))
        })?;
        let mut error_buffer = [0 as c_char; 512];
        let mut apk_loaded = false;
        // SAFETY: Strings and outputs live for the call; native duplicates rather than owns fd.
        let native = unsafe {
            native_apk_assets_open_compiled_xml_fd(
                fd,
                debug_name.as_ptr(),
                xml_path.as_ptr(),
                &mut apk_loaded,
                error_buffer.as_mut_ptr(),
                error_buffer.len(),
            )
        };
        let native = NonNull::new(native).ok_or_else(|| {
            let error = package_bridge_error(&error_buffer);
            if apk_loaded {
                ApkAssetsXmlOpenError::Xml(error)
            } else {
                ApkAssetsXmlOpenError::Load(error)
            }
        })?;
        Ok(Self {
            native: XmlParserHandle(native),
        })
    }
    /// Opens compiled XML directly from one APK, matching ApkAssets.openXml.
    pub fn open(apk_path: &Path, xml_path: &str) -> Result<Self, ApkAssetsXmlOpenError> {
        let apk_path = package_path_c_string(apk_path).map_err(ApkAssetsXmlOpenError::Load)?;
        let xml_path = CString::new(xml_path).map_err(|_| {
            ApkAssetsXmlOpenError::Xml(PackageResourcesError::InvalidFacts(
                "APK XML path contains an embedded NUL".to_owned(),
            ))
        })?;
        let mut error_buffer = [0 as c_char; 512];
        let mut apk_loaded = false;
        // SAFETY: Input strings live for this call; the returned tree owns its XML bytes.
        let native = unsafe {
            native_apk_assets_open_compiled_xml(
                apk_path.as_ptr(),
                xml_path.as_ptr(),
                &mut apk_loaded,
                error_buffer.as_mut_ptr(),
                error_buffer.len(),
            )
        };
        let native = NonNull::new(native).ok_or_else(|| {
            let error = package_bridge_error(&error_buffer);
            if apk_loaded {
                ApkAssetsXmlOpenError::Xml(error)
            } else {
                ApkAssetsXmlOpenError::Load(error)
            }
        })?;
        Ok(Self {
            native: XmlParserHandle(native),
        })
    }

    /// Advances the shared native compiled-XML cursor.
    pub fn next_event(&mut self) -> Result<CompiledXmlEvent, PackageResourcesError> {
        self.native.next_event()
    }

    /// Copies raw attributes without resolving resource references.
    pub fn attributes(&self) -> Result<Vec<CompiledXmlAttribute>, PackageResourcesError> {
        self.native.attributes()
    }
}

/// Generation-bound cursor over one compiled Android XML resource.
#[derive(Debug)]
pub struct CompiledResourceXml {
    source: ResourceSource,
    native: XmlParserHandle,
    depth: i32,
    decrease_depth: bool,
    depth_valid: bool,
}

impl XmlParserHandle {
    /// Advances the cursor and copies the next binary XML event.
    pub fn next_event(&mut self) -> Result<CompiledXmlEvent, PackageResourcesError> {
        let mut state = XmlEventCallbackState::default();
        let mut error_buffer = [0 as c_char; 512];
        // SAFETY: Exclusive Rust access serializes the native parser cursor.
        let success = unsafe {
            native_compiled_xml_next(
                self.0.as_ptr(),
                xml_event_callback,
                &mut state as *mut XmlEventCallbackState as *mut c_void,
                error_buffer.as_mut_ptr(),
                error_buffer.len(),
            )
        };
        if let Some(error) = state.error {
            return Err(PackageResourcesError::Bridge(error));
        }
        if success == -1 {
            return Err(PackageResourcesError::XmlParser("Corrupt XML binary file".to_owned()));
        }
        if success != 1 {
            return Err(package_bridge_error(&error_buffer));
        }
        state.event.ok_or_else(|| {
            PackageResourcesError::Bridge("compiled XML bridge returned no event".to_owned())
        })
    }

    /// Copies raw attributes from the current start tag.
    pub fn attributes(&self) -> Result<Vec<CompiledXmlAttribute>, PackageResourcesError> {
        let mut state = XmlAttributeCallbackState::default();
        let mut error_buffer = [0 as c_char; 512];
        // SAFETY: This read does not advance the parser and CompiledResourceXml is not Sync.
        let success = unsafe {
            native_compiled_xml_visit_attributes(
                self.0.as_ptr(),
                xml_attribute_callback,
                &mut state as *mut XmlAttributeCallbackState as *mut c_void,
                error_buffer.as_mut_ptr(),
                error_buffer.len(),
            )
        };
        if let Some(error) = state.error {
            return Err(PackageResourcesError::Bridge(error));
        }
        if !success {
            return Err(package_bridge_error(&error_buffer));
        }
        Ok(state.attributes)
    }
}

impl CompiledResourceXml {
    /// The same original Parser.mBlock owner, with no new tree, pool or parser.
    pub fn retain_block(&self) -> ResourceXmlBlock { self.native.retain_block() }

    /// Original XmlBlock.Parser source resource ID, with no readiness or cursor advance.
    pub fn source_resource_id(&self) -> u32 {
        unsafe { native_compiled_xml_source_resource_id(self.native.0.as_ptr()) }
    }
    /// Original XmlBlock.Parser position text at the current native cursor, not an obtain-time
    /// snapshot. None is only nativeGetLineNumber's actual null-document result.
    pub fn position_description(&self) -> Option<Vec<u16>> {
        // Resident result receiver of the original AttributeSet public operation.
        // API: M:android.util.AttributeSet#getPositionDescription()
        unsafe extern "C" fn receive_parser_position_description(context: *mut c_void, text: *const u16, length: usize) {
            *context.cast::<Option<Vec<u16>>>() = Some(std::slice::from_raw_parts(text, length).to_vec());
        }
        let mut result = None;
        // The parser instance/immutable XmlBlock stay owned by self. Like original getLineNumber,
        // this call neither advances nor imposes an isUpToDate/resource-generation readiness.
        if unsafe { native_compiled_xml_position_description(self.native.0.as_ptr(),
            (&mut result as *mut Option<Vec<u16>>).cast(), receive_parser_position_description) } {
            Some(result.expect("paired original XmlBlock position receiver"))
        } else { None }
    }

    /// Borrows the current compiled XML cursor for attribute resolution without advancing it.
    /// The original XmlBlock.Parser remains positioned at its current START_TAG.
    ///
    /// # Safety
    /// The caller provides exclusive access to this parser for the synchronous callback and
    /// must not retain or destroy the native cursor.
    pub unsafe fn with_native_parser_read<T>(
        &self,
        read: impl FnOnce(*mut c_void) -> Result<T, PackageResourcesError>,
    ) -> Result<T, PackageResourcesError> {
        read(self.native.0.as_ptr().cast())
    }

    /// Borrows the native cursor for an original-owner C call while retaining this source.
    ///
    /// # Safety
    /// The callback must not retain/destroy the cursor. Any callback into this XML wrapper must
    /// be synchronous and must not access the cursor concurrently with its native borrower.
    pub unsafe fn with_native_parser<T>(
        &mut self,
        use_parser: impl FnOnce(*mut c_void, &mut Self) -> Result<T, PackageResourcesError>,
    ) -> Result<T, PackageResourcesError> {
        // A raw borrower may advance without the Rust XmlBlock.Parser bookkeeping.
        // Do not report a fabricated depth if such a borrower later queries it.
        self.depth_valid = false;
        use_parser(self.native.0.as_ptr().cast(), self)
    }

    /// Advances the generation-bound cursor using the shared compiled XML reader.
    pub fn next_event(&mut self) -> Result<CompiledXmlEvent, PackageResourcesError> {
        let event = self.native.next_event()?;
        if self.decrease_depth {
            self.depth = self.depth.wrapping_sub(1);
            self.decrease_depth = false;
        }
        match event.kind {
            CompiledXmlEventKind::StartTag => self.depth = self.depth.wrapping_add(1),
            CompiledXmlEventKind::EndTag => self.decrease_depth = true,
            _ => {}
        }
        Ok(event)
    }

    /// XmlBlock.Parser depth; an end tag retains its depth until the following next call.
    pub fn depth(&self) -> Result<i32, PackageResourcesError> {
        if !self.depth_valid {
            return Err(PackageResourcesError::Bridge(
                "XML depth after raw native cursor borrowing is not attached".to_owned(),
            ));
        }
        Ok(self.depth)
    }

    /// Copies raw attributes from the retained XmlBlock.Parser.
    pub fn attributes(&self) -> Result<Vec<CompiledXmlAttribute>, PackageResourcesError> {
        self.native.attributes()
    }

    /// Resolves requested attributes with API-34 XML/style/default-style/theme precedence.
    pub fn styled_attributes(
        &mut self,
        theme: &SystemContextThemeGeneration,
        requested_attributes: &[u32],
        def_style_attribute: u32,
        def_style_resource: u32,
    ) -> Result<Vec<StyledResourceValue>, PackageResourcesError> {
        let ResourceSource::Package(package) = &self.source else {
            return Err(PackageResourcesError::InvalidFacts("system XML themed reads are not implemented".to_owned()));
        };
        if !theme.is_current() {
            return Err(PackageResourcesError::Stale(
                "system Context theme is no longer current".to_owned(),
            ));
        }
        if package.configuration_generation() != theme.inner.package.configuration_generation()
            || package.configuration() != theme.inner.package.configuration()
        {
            return Err(PackageResourcesError::Stale(
                "compiled XML and system theme use different configuration generations".to_owned(),
            ));
        }
        if requested_attributes.iter().any(|attribute| *attribute == 0) {
            return Err(PackageResourcesError::InvalidFacts(
                "styled attribute request contains a zero identifier".to_owned(),
            ));
        }
        let raw_attributes = self.attributes()?;
        let theme_native = theme.inner.native.lock().map_err(|_| {
            PackageResourcesError::Stale("native Theme lock was poisoned".to_owned())
        })?;
        let _asset_monitor = theme.inner.package.java_monitor.lock();
        let empty = NativeStyledResourceValue {
            data_type: 0,
            data: 0,
            cookie: u32::MAX,
            resource_id: 0,
            changing_configurations: 0,
            density: 0,
            source_resource_id: 0,
        };
        let mut native_values = vec![empty; requested_attributes.len()];
        let mut error_buffer = [0 as c_char; 512];
        // SAFETY: The parser is exclusively borrowed, and the Theme lock serializes its native
        // caches. API-34 permits a system Context Theme with a target-package XML parser.
        let success = unsafe {
            native_system_theme_apply_style_to_xml(
                theme_native.0.as_ptr(),
                self.native.0.as_ptr(),
                def_style_attribute,
                def_style_resource,
                requested_attributes.as_ptr(),
                requested_attributes.len(),
                native_values.as_mut_ptr(),
                error_buffer.as_mut_ptr(),
                error_buffer.len(),
            )
        };
        drop(theme_native);
        if !theme.is_current() {
            return Err(PackageResourcesError::Stale(
                "system Context theme changed during styled attribute resolution".to_owned(),
            ));
        }
        if !success {
            return Err(package_bridge_error(&error_buffer));
        }
        native_values
            .into_iter()
            .zip(requested_attributes.iter().copied())
            .map(|(value, attribute_id)| {
                let cookie = value.cookie as i32;
                let data_type = value.data_type as u8;
                let string_value = if data_type == RESOURCE_VALUE_TYPE_STRING && cookie >= 0 {
                    Some(read_string_from_generation(
                        &theme.inner.package,
                        cookie,
                        value.data,
                    )?)
                } else if data_type == RESOURCE_VALUE_TYPE_STRING {
                    raw_attributes
                        .iter()
                        .find(|raw| raw.name_resource_id == attribute_id)
                        .and_then(|raw| raw.string_value.clone())
                } else {
                    None
                };
                Ok(StyledResourceValue {
                    source: ResourceSource::Package(Arc::clone(&theme.inner.package)),
                    attribute_id,
                    cookie,
                    data_type,
                    data: value.data,
                    resource_id: value.resource_id,
                    changing_configurations: value.changing_configurations,
                    density: value.density as u16,
                    source_resource_id: value.source_resource_id,
                    string_value,
                })
            })
            .collect()
    }
}

#[derive(Default)]
struct XmlEventCallbackState {
    event: Option<CompiledXmlEvent>,
    error: Option<String>,
}

unsafe extern "C" fn xml_event_callback(
    context: *mut c_void,
    event: i32,
    line_number: u32,
    namespace_uri: *const c_char,
    name: *const c_char,
    text: *const c_char,
) -> bool {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if context.is_null() {
            return Err("compiled XML bridge returned a null event context".to_owned());
        }
        let state = &mut *(context as *mut XmlEventCallbackState);
        if state.event.is_some() {
            return Err("compiled XML bridge returned more than one event".to_owned());
        }
        let kind = match event {
            0 => CompiledXmlEventKind::StartDocument,
            1 => CompiledXmlEventKind::EndDocument,
            0x100 => CompiledXmlEventKind::StartNamespace,
            0x101 => CompiledXmlEventKind::EndNamespace,
            0x102 => CompiledXmlEventKind::StartTag,
            0x103 => CompiledXmlEventKind::EndTag,
            0x104 => CompiledXmlEventKind::Text,
            value => {
                return Err(format!(
                    "compiled XML bridge returned unknown event {value}"
                ))
            }
        };
        state.event = Some(CompiledXmlEvent {
            kind,
            line_number,
            namespace_uri: nonempty_c_string(namespace_uri, "XML namespace")?,
            name: nonempty_c_string(name, "XML element name")?,
            text: nonempty_c_string(text, "XML text")?,
        });
        Ok(())
    }));
    match result {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            if !context.is_null() {
                (*(context as *mut XmlEventCallbackState)).error = Some(error);
            }
            false
        }
        Err(_) => {
            if !context.is_null() {
                (*(context as *mut XmlEventCallbackState)).error =
                    Some("compiled XML event callback panicked across native ABI".to_owned());
            }
            false
        }
    }
}

#[derive(Default)]
struct XmlAttributeCallbackState {
    attributes: Vec<CompiledXmlAttribute>,
    error: Option<String>,
}

unsafe extern "C" fn xml_attribute_callback(
    context: *mut c_void,
    name_resource_id: u32,
    namespace_uri: *const c_char,
    name: *const c_char,
    data_type: u8,
    data: u32,
    string_value: *const c_char,
    raw_value: *const c_char,
) -> bool {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if context.is_null() {
            return Err("compiled XML bridge returned a null attribute context".to_owned());
        }
        let name = c_string(name, "compiled XML attribute name")?;
        if name.is_empty() {
            return Err("compiled XML attribute has an empty name".to_owned());
        }
        let state = &mut *(context as *mut XmlAttributeCallbackState);
        state.attributes.push(CompiledXmlAttribute {
            name_resource_id,
            namespace_uri: if namespace_uri.is_null() { None }
                else { Some(c_string(namespace_uri, "XML attribute namespace")?) },
            name,
            data_type,
            data,
            string_value: if string_value.is_null() {
                None
            } else {
                Some(c_string(string_value, "XML attribute string value")?)
            },
            raw_value: if raw_value.is_null() {
                None
            } else {
                Some(c_string(raw_value, "XML attribute raw value")?)
            },
        });
        Ok(())
    }));
    match result {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            if !context.is_null() {
                (*(context as *mut XmlAttributeCallbackState)).error = Some(error);
            }
            false
        }
        Err(_) => {
            if !context.is_null() {
                (*(context as *mut XmlAttributeCallbackState)).error =
                    Some("compiled XML attribute callback panicked across native ABI".to_owned());
            }
            false
        }
    }
}

fn ensure_package_inner_current(
    package: &Arc<PackageResourcesGenerationInner>,
) -> Result<(), PackageResourcesError> {
    if (PackageResourcesGeneration {
        inner: Arc::clone(package),
    })
    .is_current()
    {
        Ok(())
    } else {
        Err(PackageResourcesError::Stale(
            "package resources generation is no longer current".to_owned(),
        ))
    }
}

fn read_asset_from_generation(
    package: &Arc<PackageResourcesGenerationInner>,
    cookie: i32,
    path: &str,
) -> Result<Vec<u8>, PackageResourcesError> {
    if cookie < 0 {
        return Err(PackageResourcesError::InvalidFacts(
            "resource value has no asset cookie".to_owned(),
        ));
    }
    let path = CString::new(path.as_bytes()).map_err(|_| {
        PackageResourcesError::InvalidFacts(
            "resource asset path contains an embedded NUL".to_owned(),
        )
    })?;
    let _asset_monitor = package.java_monitor.lock();
    let native = package.native.lock().map_err(|_| {
        PackageResourcesError::Stale("package resource AssetManager2 lock was poisoned".to_owned())
    })?;
    let mut state = BytesCallbackState::default();
    let mut error_buffer = [0 as c_char; 512];
    // SAFETY: The native graph, path, and callback state remain alive for the synchronous read.
    let success = unsafe {
        native_package_resources_read_asset(
            native.0.as_ptr(),
            cookie,
            path.as_ptr(),
            asset_bytes_callback,
            &mut state as *mut BytesCallbackState as *mut c_void,
            error_buffer.as_mut_ptr(),
            error_buffer.len(),
        )
    };
    drop(native);
    if let Some(error) = state.error {
        return Err(PackageResourcesError::Bridge(error));
    }
    if !success {
        return Err(package_bridge_error(&error_buffer));
    }
    state.bytes.ok_or_else(|| {
        PackageResourcesError::Bridge("resource asset bridge returned no bytes".to_owned())
    })
}

#[derive(Default)]
struct BytesCallbackState {
    bytes: Option<Vec<u8>>,
    error: Option<String>,
}

unsafe extern "C" fn asset_bytes_callback(
    context: *mut c_void,
    data: *const u8,
    size: usize,
) -> bool {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if context.is_null() || (size > 0 && data.is_null()) {
            return Err("resource asset bridge returned invalid byte pointers".to_owned());
        }
        let state = &mut *(context as *mut BytesCallbackState);
        if state.bytes.is_some() {
            return Err("resource asset bridge returned bytes more than once".to_owned());
        }
        state.bytes = Some(if size == 0 {
            Vec::new()
        } else {
            slice::from_raw_parts(data, size).to_vec()
        });
        Ok(())
    }));
    match result {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            if !context.is_null() {
                (*(context as *mut BytesCallbackState)).error = Some(error);
            }
            false
        }
        Err(_) => {
            if !context.is_null() {
                (*(context as *mut BytesCallbackState)).error =
                    Some("resource asset callback panicked across native ABI".to_owned());
            }
            false
        }
    }
}

fn read_string_from_generation(
    package: &Arc<PackageResourcesGenerationInner>,
    cookie: i32,
    string_index: u32,
) -> Result<String, PackageResourcesError> {
    if cookie < 0 {
        return Err(PackageResourcesError::InvalidFacts(
            "resource string has no asset cookie".to_owned(),
        ));
    }
    let _asset_monitor = package.java_monitor.lock();
    let native = package.native.lock().map_err(|_| {
        PackageResourcesError::Stale("package resource AssetManager2 lock was poisoned".to_owned())
    })?;
    let mut state = StringCallbackState::default();
    let mut error_buffer = [0 as c_char; 512];
    // SAFETY: The native graph and callback state remain alive for the synchronous lookup.
    let success = unsafe {
        native_package_resources_get_string(
            native.0.as_ptr(),
            cookie,
            string_index,
            string_callback,
            &mut state as *mut StringCallbackState as *mut c_void,
            error_buffer.as_mut_ptr(),
            error_buffer.len(),
        )
    };
    drop(native);
    if let Some(error) = state.error {
        return Err(PackageResourcesError::Bridge(error));
    }
    if !success {
        return Err(package_bridge_error(&error_buffer));
    }
    state.value.ok_or_else(|| {
        PackageResourcesError::Bridge("resource string bridge returned no value".to_owned())
    })
}

fn read_config_icon_mask_from_generation(
    package: &Arc<PackageResourcesGenerationInner>,
) -> Result<String, PackageResourcesError> {
    let _asset_monitor = package.java_monitor.lock();
    let native = package.native.lock().map_err(|_| {
        PackageResourcesError::Stale("package resource AssetManager2 lock was poisoned".to_owned())
    })?;
    let mut state = StringCallbackState::default();
    let mut error_buffer = [0 as c_char; 512];
    // SAFETY: The native graph and callback state remain alive for the synchronous fixed-name
    // lookup. The bridge copies no pointers beyond the callback.
    let success = unsafe {
        native_package_resources_get_config_icon_mask(
            native.0.as_ptr(),
            string_callback,
            &mut state as *mut StringCallbackState as *mut c_void,
            error_buffer.as_mut_ptr(),
            error_buffer.len(),
        )
    };
    drop(native);
    if let Some(error) = state.error {
        return Err(PackageResourcesError::Bridge(error));
    }
    if !success {
        return Err(package_bridge_error(&error_buffer));
    }
    state.value.ok_or_else(|| {
        PackageResourcesError::Bridge("config_icon_mask bridge returned no value".to_owned())
    })
}

#[derive(Default)]
struct StringCallbackState {
    value: Option<String>,
    error: Option<String>,
}

unsafe extern "C" fn string_callback(context: *mut c_void, value: *const c_char) -> bool {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if context.is_null() {
            return Err("resource string bridge returned a null context".to_owned());
        }
        let state = &mut *(context as *mut StringCallbackState);
        if state.value.is_some() {
            return Err("resource string bridge returned more than one value".to_owned());
        }
        state.value = Some(c_string(value, "resource string")?);
        Ok(())
    }));
    match result {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            if !context.is_null() {
                (*(context as *mut StringCallbackState)).error = Some(error);
            }
            false
        }
        Err(_) => {
            if !context.is_null() {
                (*(context as *mut StringCallbackState)).error =
                    Some("resource string callback panicked across native ABI".to_owned());
            }
            false
        }
    }
}

fn open_compiled_xml_from_generation(
    package: Arc<PackageResourcesGenerationInner>,
    cookie: i32,
    path: &str,
    source_resource_id: u32,
) -> Result<CompiledResourceXml, PackageResourcesError> {
    if cookie < 0 || source_resource_id == 0 {
        return Err(PackageResourcesError::InvalidFacts(
            "compiled XML source has no cookie or resource identifier".to_owned(),
        ));
    }
    let native = {
        let mut blocks = package.xml_blocks.lock().map_err(|_| {
            PackageResourcesError::Stale("resource XML cache lock was poisoned".to_owned())
        })?;
        blocks.load(cookie, path, source_resource_id, || {
            let path = CString::new(path).map_err(|_| {
                PackageResourcesError::InvalidFacts("compiled XML path contains NUL".to_owned())
            })?;
            let _asset_monitor = package.java_monitor.lock();
            let package_native = package.native.lock().map_err(|_| {
                PackageResourcesError::Stale("package AssetManager lock was poisoned".to_owned())
            })?;
            let mut error = [0 as c_char; 512];
            let mut failure_kind = 0;
            // SAFETY: The manager is locked; the returned block retains this exact graph and
            // copies XML bytes. The cache owns the returned reference, not any parser cursor.
            let block = unsafe {
                native_package_resources_open_xml_block(
                    package_native.0.as_ptr(),
                    cookie,
                    path.as_ptr(),
                    error.as_mut_ptr(),
                    error.len(),
                    &mut failure_kind,
                )
            };
            NonNull::new(block)
                .map(ResourceXmlBlock)
                .ok_or_else(|| match failure_kind {
                    1 => PackageResourcesError::XmlFileNotFound(XmlFileNotFound::new(
                        path.to_string_lossy().into_owned())),
                    2 => PackageResourcesError::XmlFileNotFound(XmlFileNotFound::new(
                        "File not fully present due to incremental installation".to_owned())),
                    3 => PackageResourcesError::XmlFileNotFound(XmlFileNotFound::new(
                        "Corrupt XML binary file".to_owned())),
                    _ => package_bridge_error(&error),
                })
        })?
    };
    Ok(CompiledResourceXml {
        source: ResourceSource::Package(package),
        native,
        depth: 0,
        decrease_depth: false,
        depth_valid: true,
    })
}

fn nonempty_c_string(value: *const c_char, label: &str) -> Result<Option<String>, String> {
    let value = c_string(value, label)?;
    Ok((!value.is_empty()).then_some(value))
}

/// Retains configuration strings during a synchronous call into the original AssetManager.
pub struct NativeConfiguration {
    _locale: CString,
    raw: NativeResourcesConfiguration,
}

impl NativeConfiguration {
    /// Serializes resource qualifiers without transferring ownership across the C boundary.
    pub fn new(
        configuration: &PackageResourcesConfiguration,
    ) -> Result<Self, PackageResourcesError> {
        let locale = CString::new(configuration.bcp47_locale.as_bytes()).map_err(|_| {
            PackageResourcesError::InvalidFacts("BCP-47 locale contains an embedded NUL".to_owned())
        })?;
        let raw = NativeResourcesConfiguration {
            mcc: configuration.mcc,
            mnc: configuration.mnc,
            bcp47_locale: locale.as_ptr(),
            orientation: configuration.orientation,
            touchscreen: configuration.touchscreen,
            density_dpi: configuration.density_dpi,
            keyboard: configuration.keyboard,
            keyboard_hidden: configuration.keyboard_hidden,
            navigation: configuration.navigation,
            screen_width_px: configuration.screen_width_px,
            screen_height_px: configuration.screen_height_px,
            smallest_screen_width_dp: configuration.smallest_screen_width_dp,
            screen_width_dp: configuration.screen_width_dp,
            screen_height_dp: configuration.screen_height_dp,
            screen_layout: configuration.screen_layout,
            layout_direction: configuration.layout_direction as i32,
            ui_mode: configuration.ui_mode,
            color_mode: configuration.color_mode,
            grammatical_gender: configuration.grammatical_gender,
            sdk_version: configuration.sdk_version,
        };
        Ok(Self {
            _locale: locale,
            raw,
        })
    }
}

impl NativeConfiguration {
    /// Borrows the internal C configuration; the pointer must not outlive this wrapper.
    pub fn as_native_handle(&self) -> *const c_void {
        (&self.raw as *const NativeResourcesConfiguration).cast()
    }
}

fn validate_package_asset_path(kind: &str, path: &Path) -> Result<(), PackageResourcesError> {
    if !path.is_absolute() {
        return Err(PackageResourcesError::InvalidFacts(format!(
            "{kind} path {} is not absolute",
            path.display()
        )));
    }
    if path.to_str().is_none() {
        return Err(PackageResourcesError::InvalidFacts(format!(
            "{kind} path {} is not UTF-8",
            path.display()
        )));
    }
    package_path_c_string(path).map(|_| ())
}

fn package_path_c_string(path: &Path) -> Result<CString, PackageResourcesError> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| {
        PackageResourcesError::InvalidFacts(format!(
            "package asset path {} contains an embedded NUL",
            path.display()
        ))
    })
}

fn package_bridge_error(error_buffer: &[c_char]) -> PackageResourcesError {
    let diagnostic = c_string(error_buffer.as_ptr(), "package resource bridge error")
        .unwrap_or_else(|_| "native package resource bridge failed without diagnostic".to_owned());
    PackageResourcesError::Bridge(diagnostic)
}

/// Failure to validate, construct, refresh, or use a package resource generation.
#[derive(Debug, Eq, PartialEq)]
pub enum PackageResourcesError {
    /// Same owned producer Throwable across Resources' actual platform call/catch chain.
    /// not_found is set only by Resources' own reached NotFoundException constructor.
    Original {
        /// Owned original runtime carrier, including cause and readout leases.
        failure: native_handler_runtime::CallbackFailure,
        /// Positive Resources.NotFoundException fact from its actual constructor.
        not_found: bool,
        /// Positive fact from the reached actual Exception producer, not CatchMembership::Other.
        is_exception: bool,
    },
    /// Original AssetManager.openXmlBlockAsset FileNotFoundException, before Resources wraps it.
    XmlFileNotFound(XmlFileNotFound),
    /// Resources.getValue/getBoolean could not resolve a value of the required type.
    NotFound(String),
    /// XmlBlock.nativeNext reported BAD_DOCUMENT, distinct from Resources.NotFound failures.
    XmlParser(String),
    /// Caller-supplied identity, path, locale, or generation facts are invalid.
    InvalidFacts(String),
    /// AssetManager2, ApkAssets, idmap, or native callback construction failed.
    Bridge(String),
    /// The requested operation raced with or followed generation invalidation.
    Stale(String),
}

impl fmt::Display for PackageResourcesError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Original { failure, .. } => fmt::Display::fmt(failure, formatter),
            Self::XmlFileNotFound(error) => match &error.resources_message {
                Some(message) => write!(formatter, "Resources.NotFoundException: {message}"),
                None => write!(formatter, "java.io.FileNotFoundException: {}", error.message),
            },
            Self::NotFound(message) => write!(formatter, "Resources.NotFoundException: {message}"),
            Self::XmlParser(message) => write!(formatter, "XmlPullParserException: {message}"),
            Self::InvalidFacts(message) => {
                write!(formatter, "invalid package resource facts: {message}")
            }
            Self::Bridge(message) => write!(formatter, "package resource bridge: {message}"),
            Self::Stale(message) => {
                write!(formatter, "stale package resource generation: {message}")
            }
        }
    }
}

impl std::error::Error for PackageResourcesError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Original { failure, .. } => Some(failure), _ => None }
    }
}

#[derive(Default)]
struct CallbackState {
    config: Option<FrameworkResources>,
    error: Option<String>,
}

unsafe extern "C" fn framework_config_callback(
    context: *mut c_void,
    module_metadata_package: *const c_char,
    force_system_packages_queryable: bool,
    allow_3rd_party_app_on_internal: bool,
    voice_capable: bool,
    sms_capable: bool,
    mobile_data_capable: bool,
    use_round_icon: bool,
    app_exit_info_history_list_size: i32,
    force_queryable_packages: *const *const c_char,
    force_queryable_package_count: usize,
    cross_profile_apps: *const *const c_char,
    cross_profile_app_count: usize,
    vendor_cross_profile_apps: *const *const c_char,
    vendor_cross_profile_app_count: usize,
    sku_disabled_apks: *const *const c_char,
    sku_disabled_apk_count: usize,
    matching_skus: *const *const c_char,
    matching_sku_count: usize,
    integrity_rule_provider_packages: *const *const c_char,
    integrity_rule_provider_package_count: usize,
    services_extension_package: *const c_char,
    default_text_classifier_package: *const c_char,
    device_configurator_package: *const c_char,
    device_provisioning_package: *const c_char,
    default_app_prediction_service: *const c_char,
    incident_report_approver_package: *const c_char,
    override_component_ui_package: *const c_char,
    retail_demo_package: *const c_char,
    retail_demo_package_signature: *const c_char,
    recents_component_name: *const c_char,
    system_ui_service_component: *const c_char,
    system_ambient_audio_intelligence: *const c_char,
    system_ui_intelligence: *const c_char,
    system_audio_intelligence: *const c_char,
    system_notification_intelligence: *const c_char,
    system_text_intelligence: *const c_char,
    system_visual_intelligence: *const c_char,
    default_assistant: *const c_char,
    default_dialer: *const c_char,
    default_sms: *const c_char,
    custom_resolver_activity: *const c_char,
) -> bool {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if context.is_null() {
            return Err("resource bridge returned a null callback context".to_owned());
        }
        let state = &mut *(context as *mut CallbackState);
        if state.config.is_some() {
            return Err("resource bridge invoked its callback more than once".to_owned());
        }
        let module_metadata_package =
            c_string(module_metadata_package, "module metadata package resource")?;
        if module_metadata_package.is_empty() {
            return Err("module metadata package resource is empty".to_owned());
        }
        let package_pointers = if force_queryable_package_count == 0 {
            &[]
        } else {
            if force_queryable_packages.is_null() {
                return Err("resource bridge returned a null string-array pointer".to_owned());
            }
            slice::from_raw_parts(force_queryable_packages, force_queryable_package_count)
        };
        let mut packages = BTreeSet::new();
        for pointer in package_pointers {
            let package = c_string(*pointer, "force-queryable package")?;
            if package.is_empty() {
                return Err("force-queryable package resource contains an empty item".to_owned());
            }
            packages.insert(package);
        }
        let cross_profile_apps = string_array_from_callback(
            cross_profile_apps,
            cross_profile_app_count,
            "cross-profile package",
        )?;
        let vendor_cross_profile_apps = string_array_from_callback(
            vendor_cross_profile_apps,
            vendor_cross_profile_app_count,
            "vendor cross-profile package",
        )?;
        let sku_disabled_apks = string_array_from_callback(
            sku_disabled_apks,
            sku_disabled_apk_count,
            "SKU-disabled package",
        )?;
        let matching_skus =
            string_array_from_callback(matching_skus, matching_sku_count, "matching SKU")?;
        let integrity_provider_pointers = if integrity_rule_provider_package_count == 0 {
            &[]
        } else {
            if integrity_rule_provider_packages.is_null() {
                return Err(
                    "resource bridge returned a null integrity-provider string-array pointer"
                        .to_owned(),
                );
            }
            slice::from_raw_parts(
                integrity_rule_provider_packages,
                integrity_rule_provider_package_count,
            )
        };
        let mut integrity_rule_provider_packages =
            Vec::with_capacity(integrity_provider_pointers.len());
        for pointer in integrity_provider_pointers {
            integrity_rule_provider_packages
                .push(c_string(*pointer, "integrity rule-provider package")?);
        }
        let services_extension_package = c_string(
            services_extension_package,
            "services extension package resource",
        )?;
        let default_text_classifier_package = c_string(
            default_text_classifier_package,
            "default text classifier package resource",
        )?;
        let device_configurator_package = c_string(
            device_configurator_package,
            "device configurator package resource",
        )?;
        let device_provisioning_package = c_string(
            device_provisioning_package,
            "device provisioning package resource",
        )?;
        let default_app_prediction_service = c_string(
            default_app_prediction_service,
            "default app prediction service resource",
        )?;
        let incident_report_approver_package = c_string(
            incident_report_approver_package,
            "incident report approver package resource",
        )?;
        let override_component_ui_package = c_string(
            override_component_ui_package, "override component UI package resource")?;
        let retail_demo_package = c_string(retail_demo_package, "retail demo package resource")?;
        let retail_demo_package_signature = c_string(
            retail_demo_package_signature,
            "retail demo package signature resource",
        )?;
        let recents_component_name =
            c_string(recents_component_name, "recents component resource")?;
        let custom_resolver_activity =
            c_string(custom_resolver_activity, "custom resolver activity resource")?;
        let system_ui_service_component = c_string(
            system_ui_service_component,
            "SystemUI service component resource",
        )?;
        let system_ambient_audio_intelligence = c_string(
            system_ambient_audio_intelligence,
            "system ambient-audio intelligence resource",
        )?;
        let system_ui_intelligence =
            c_string(system_ui_intelligence, "system UI intelligence resource")?;
        let system_audio_intelligence = c_string(
            system_audio_intelligence,
            "system audio intelligence resource",
        )?;
        let system_notification_intelligence = c_string(
            system_notification_intelligence,
            "system notification intelligence resource",
        )?;
        let system_text_intelligence = c_string(
            system_text_intelligence,
            "system text intelligence resource",
        )?;
        let system_visual_intelligence = c_string(
            system_visual_intelligence,
            "system visual intelligence resource",
        )?;
        let default_assistant = c_string(default_assistant, "default assistant resource")?;
        let default_dialer = c_string(default_dialer, "default dialer resource")?;
        let default_sms = c_string(default_sms, "default SMS resource")?;
        state.config = Some(FrameworkResources {
            native: None,
            module_metadata_package_name: module_metadata_package,
            force_system_packages_queryable,
            allow_3rd_party_app_on_internal,
            voice_capable,
            sms_capable,
            mobile_data_capable,
            use_round_icon,
            app_exit_info_history_list_size,
            force_queryable_packages: packages,
            cross_profile_apps,
            vendor_cross_profile_apps,
            sku_disabled_apks,
            matching_skus,
            integrity_rule_provider_packages,
            services_extension_package,
            default_text_classifier_package,
            device_configurator_package,
            device_provisioning_package,
            default_app_prediction_service,
            incident_report_approver_package,
            override_component_ui_package,
            retail_demo_package,
            retail_demo_package_signature,
            recents_component_name,
            system_ui_service_component,
            system_ambient_audio_intelligence,
            system_ui_intelligence,
            system_audio_intelligence,
            system_notification_intelligence,
            system_text_intelligence,
            system_visual_intelligence,
            default_assistant,
            default_dialer,
            default_sms,
            custom_resolver_activity,
        });
        Ok(())
    }));
    match result {
        Ok(Ok(())) => true,
        Ok(Err(error)) => {
            if !context.is_null() {
                (*(context as *mut CallbackState)).error = Some(error);
            }
            false
        }
        Err(_) => {
            if !context.is_null() {
                (*(context as *mut CallbackState)).error =
                    Some("resource callback panicked across native ABI".to_owned());
            }
            false
        }
    }
}

fn path_c_string(path: &Path) -> Result<CString, FrameworkConfigError> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| {
        FrameworkConfigError::Invalid(format!("path {} contains an embedded NUL", path.display()))
    })
}

fn c_string(value: *const c_char, label: &str) -> Result<String, String> {
    if value.is_null() {
        return Err(format!("resource bridge returned null {label}"));
    }
    // SAFETY: The native bridge promises a NUL-terminated string for the callback duration.
    unsafe { CStr::from_ptr(value) }
        .to_str()
        .map(str::to_owned)
        .map_err(|_| format!("resource bridge returned non-UTF-8 {label}"))
}

unsafe fn string_array_from_callback(
    values: *const *const c_char,
    count: usize,
    label: &str,
) -> Result<Vec<String>, String> {
    let values = if count == 0 {
        &[]
    } else {
        if values.is_null() {
            return Err(format!("resource bridge returned a null {label} array"));
        }
        slice::from_raw_parts(values, count)
    };
    values.iter().map(|value| c_string(*value, label)).collect()
}

/// Framework APK, idmap, resource lookup, or validation failure.
#[derive(Debug)]
pub enum FrameworkConfigError {
    /// Original Resources initialization/configuration failure and its owning source.
    Original(native_handler_runtime::CallbackFailure),
    /// Native AssetManager2/idmap failure.
    Bridge(String),
    /// Invalid path or callback data.
    Invalid(String),
    /// The retained framework APK/idmap generation was superseded or changed on disk.
    Stale(String),
}

impl fmt::Display for FrameworkConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Original(failure) => fmt::Display::fmt(failure, formatter),
            Self::Bridge(message) => write!(formatter, "framework resource bridge: {message}"),
            Self::Invalid(message) => write!(formatter, "invalid framework config: {message}"),
            Self::Stale(message) => write!(formatter, "stale framework resource: {message}"),
        }
    }
}

impl std::error::Error for FrameworkConfigError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Original(failure) => Some(failure), _ => None }
    }
}
