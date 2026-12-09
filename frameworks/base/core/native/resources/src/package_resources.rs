// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! Package ResourcesImpl instances in the same shared Resources owner as system Resources.
#[cfg(native_core_oj_image)]
#[cfg(native_framework_libcore)]
use crate::native_build_version;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
use native_framework::native_build_version;

use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{ensure_system, DisplayMetrics, ResourceConfiguration};
use native_framework_resources::{PackageResourcesError, ResourceAssets};
#[cfg(target_os = "android")]
use native_framework_resources::{PackageResourcesAssetFacts, PreparedPackageResources};
use native_application_abi::{Reference, ReferenceClass};
#[cfg(target_os = "android")]
use std::ffi::{c_char, c_void, CStr};
#[cfg(target_os = "android")]
use crate::native_graphics_drawable::WeakOriginalConstantState as WeakDrawableFactory;
#[cfg(not(target_os = "android"))]
use native_drawable_factory_client::WeakDrawableFactory;
use std::sync::{Arc, Mutex, RwLock};
use native_resources_read_abi::{ReadFailure, ResourceReadError};
use native_handler_runtime::CallbackFailure;
mod typed_array_owner;
pub(crate) use typed_array_owner::Array;
#[path="resource_text_sdk.rs"] mod resource_text_sdk;
pub use resource_text_sdk::styled_string;

pub struct PackageImpl {
    pub(super) access: Mutex<PackageImplAccess>,
    pub(super) color_cache: native_framework_resources::themed_resource_cache::ThemedResourceCache<
        Vec<(u32, bool)>, native_color_state_list_client::WeakColorStateList>,
    pub(super) drawable_cache: native_framework_resources::themed_resource_cache::ThemedResourceCache<
        Vec<(u32, bool)>, WeakDrawableFactory>,
    pub(super) color_drawable_cache: native_framework_resources::themed_resource_cache::ThemedResourceCache<
        Vec<(u32, bool)>, WeakDrawableFactory>,
    #[cfg(target_os = "android")]
    pub(super) animator_cache: Arc<crate::native_value_animator::animator_inflater::AnimatorCache>,
    #[cfg(target_os = "android")]
    pub(super) state_list_animator_cache: Arc<crate::native_value_animator::animator_inflater::StateListAnimatorCache>,
    // The immutable DisplayAdjustments reference is published separately from mAccessLock.
    adjustments: Arc<crate::native_display_adjustments::DisplayAdjustments>,
}

pub(super) struct PackageImplAccess {
    assets: ResourceAssets,
    pub(super) configuration: ResourceConfiguration,
}

impl PackageImpl {
    pub(super) fn assets(&self) -> ResourceAssets { self.access.lock().unwrap().assets.clone() }

    pub(super) fn configuration(&self) -> crate::native_configuration::Configuration {
        self.configuration_object().snapshot()
    }

    pub(super) fn configuration_object(&self) -> crate::native_configuration::ConfigurationReference {
        self.access.lock().unwrap().configuration.runtime.clone()
    }
}

// Resources.mResourcesImpl is a replaceable reference, not the identity of Resources itself.
// Reads snapshot it before calling assets/other owners; no reference lock crosses those calls.
pub struct PackageResource {
    pub(super) update_lock: native_monitor_client::Monitor,
    pub(super) update_callbacks: Mutex<Option<Arc<dyn std::any::Any + Send + Sync>>>,
    // The finite constructor projection from this same native image. Unlike Impl,
    // this is original Resources identity metadata and survives setImpl/rebase.
    #[cfg(target_os="android")]
    pub(super) declared_drawable_constructor:RwLock<Option<Arc<dyn crate::native_graphics_drawable::DeclaredDrawableConstructor>>>,
    implementation: RwLock<Arc<PackageImpl>>,
    pub(super) themes: super::resource_theme::ThemeReferences,
}

impl PackageResource {
    pub(super) fn compatibility(&self) -> Option<super::CompatibilityInfo> {
        let implementation = self.color_implementation();
        implementation.adjustments.compatibility_override()
    }
    pub(super) fn display_adjustments(&self) -> Arc<crate::native_display_adjustments::DisplayAdjustments> {
        self.color_implementation().adjustments.clone()
    }
    pub fn color_implementation(&self) -> Arc<PackageImpl> {
        self.implementation.read().unwrap().clone()
    }
    pub(super) fn assets(&self) -> ResourceAssets {
        self.implementation.read().unwrap().assets()
    }
    pub(super) fn configuration(&self) -> crate::native_configuration::Configuration {
        self.color_implementation().configuration()
    }
    pub(super) fn configuration_object(&self) -> crate::native_configuration::ConfigurationReference {
        self.color_implementation().configuration_object()
    }
}

/// Borrows the original Resources object at the SDK handle boundary. Each read resolves
/// the current ResourcesImpl again, as the individual Android Resources methods do.
pub(crate) struct ResourceReader<'a>(Option<&'a PackageResource>);

impl<'a> ResourceReader<'a> {
    #[cfg(native_framework_libcore)]
    pub(crate) fn new(resources: &'a native_system_resources_client::Resources) -> Self {
        // The typed SDK reference keeps this exact Resources object alive.
        unsafe { Self::from_handle(resources.borrowed_handle()) }
    }

    /// The handle must borrow an issued Resources for 'a. Null is Resources.mSystem.
    pub(crate) unsafe fn from_handle(handle: *const c_void) -> Self {
        Self(handle.cast::<PackageResource>().as_ref())
    }

    fn assets(&self) -> Result<ResourceAssets, PackageResourcesError> {
        match self.0 {
            Some(resources) => Ok(resources.color_implementation().assets()),
            None => Ok(ensure_system().map_err(super::original_resource_error)?.assets.clone().into()),
        }
    }

    pub(crate) fn boolean(&self, id: u32) -> Result<bool, PackageResourcesError> {
        self.assets()?.boolean(id)
    }

    pub(crate) fn string(&self, id: u32) -> Result<String, PackageResourcesError> {
        super::resource_string(&self.assets()?, id)
    }

    pub(crate) fn string_array(&self, id: u32) -> Result<Vec<Option<String>>, PackageResourcesError> {
        self.assets()?.string_array(id)
    }

    pub(crate) fn dimension(&self, id: u32) -> Result<i32, PackageResourcesError> {
        let (data, pixels) = self.dimension_pixels(id)?;
        Ok(native_framework_resources::typed_value::complex_to_dimension_pixel_size(data, pixels))
    }

    pub(crate) fn typed_array(&self, id: u32) -> Result<Array, PackageResourcesError> {
        Array::obtain(self, id)
    }

    fn read_metrics<T>(&self, read: impl FnOnce(&DisplayMetrics) -> T) -> Result<T, PackageResourcesError> {
        match self.0 {
            Some(resources) => {
                let instance = resources.color_implementation();
                let access = instance.access.lock().unwrap();
                let value = read(&access.configuration.metrics.fields());
                Ok(value)
            }
            None => {
                let resources = ensure_system().map_err(super::original_resource_error)?;
                let access = resources.access.lock().unwrap();
                let value = read(&access.metrics.fields());
                Ok(value)
            }
        }
    }

    pub(super) fn density(&self) -> Result<f32, PackageResourcesError> {
        self.read_metrics(|metrics| metrics.density)
    }

    fn dimension_pixels(&self, id: u32) -> Result<(u32, f32), PackageResourcesError> {
        let value = self.assets()?.resolve_resource(id, 0, true)?;
        if value.data_type() != 5 {
            return Err(PackageResourcesError::NotFound(format!(
                "Resource ID #0x{id:x} type #0x{:x} is not valid", value.data_type())));
        }
        let metrics = self.read_metrics(Clone::clone)?;
        let data = value.data();
        let pixels = super::typed_value::apply_dimension_value(data & 0xf,
            native_framework_resources::typed_value::complex_to_float(data), &metrics);
        Ok((data, pixels))
    }
}

pub(super) unsafe fn resource_reference(handle: *const c_void) -> Arc<PackageResource> {
    let resource = handle.cast::<PackageResource>();
    Arc::increment_strong_count(resource);
    Arc::from_raw(resource)
}

/// The inherited Object.equals allocation identity of these original Resources.
/// # Safety
/// Each handle is a retained original Resources object (null is mSystem), not
/// an Impl or SDK callback's foreign Rust allocation.
// API: M:java.lang.Object#equals(Object)
#[no_mangle]
pub unsafe extern "C" fn native_resources_same_object(left: *const c_void, right: *const c_void) -> bool {
    std::ptr::eq(left, right)
}

/// ResourcesImpl.flushLayoutCache on the same retained Resources reference.
/// # Safety
/// `handle` is null for Resources.mSystem or a live package Resources reference; the writable
/// error buffer remains valid for the synchronous call.
#[no_mangle]
pub unsafe extern "C" fn native_resources_flush_layout_cache(handle: *const c_void) -> *mut c_void {
    let result = if handle.is_null() {
        super::ensure_system().and_then(|resources| resources.xml_blocks.lock()
            .map_err(|_| super::native_configuration_failure("system XML cache lock poisoned".to_owned()))
            .map(|mut blocks| blocks.flush()))
    } else {
        resource_reference(handle).assets().flush_layout_cache().map_err(resource_failure)
    };
    match result {
        Ok(()) => std::ptr::null_mut(),
        Err(cause) => cause.into_owned_handle(),
    }
}

unsafe fn implementation(handle: *const c_void) -> Arc<PackageImpl> {
    (&*handle.cast::<PackageResource>()).color_implementation()
}

impl PackageResource {
    /// Constructs the original Resources for its initial ResourcesImpl.
    pub fn new(implementation: Arc<PackageImpl>) -> Arc<Self> {
        Arc::new(Self {
            update_lock: native_monitor_client::Monitor::new(),
            update_callbacks: Mutex::new(None),
            #[cfg(target_os = "android")]
            declared_drawable_constructor: RwLock::new(None),
            implementation: RwLock::new(implementation),
            themes: super::resource_theme::ThemeReferences::default(),
        })
    }

    /// Transfers this original owned Resources reference to the SDK.
    pub fn into_sdk_resources(self: Arc<Self>) -> native_system_resources_client::PackageResources {
        let reference = unsafe {
            Reference::from_class_parts(Arc::into_raw(self).cast(), retain_package_resource,
                release_package_resource, ReferenceClass::PACKAGE_RESOURCES)
        };
        native_system_resources_client::PackageResources::from_owned_reference(reference)
            .unwrap_or_else(|_| unreachable!("original package Resources class"))
    }

    pub fn set_implementation(&self, value: &Arc<PackageImpl>) -> Result<(), CallbackFailure> {
        let value = value.clone();
        if Arc::ptr_eq(&self.implementation.read().unwrap(), &value) {
            return Ok(());
        }
        let assets = value.assets();
        let previous = std::mem::replace(&mut *self.implementation.write().unwrap(), value);
        // Original setImpl commits the reference first; a later Theme error does not roll it back.
        let result = self.themes.rebase(&assets);
        drop(previous);
        result
    }

    pub fn rebase_configuration(&self) -> Result<(), CallbackFailure> {
        let assets = self.assets();
        self.themes.rebase(&assets)
    }

    /// Original Resources.setCallbacks on this same newly constructed Resources.
    pub fn set_callbacks(&self, callbacks: Arc<dyn std::any::Any + Send + Sync>)
        -> Result<(), CallbackFailure> {
        let mut slot = self.update_callbacks.lock().unwrap();
        if slot.is_some() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"callback already registered".to_utf16_vec())));
        }
        *slot = Some(callbacks);
        Ok(())
    }
}

// API: M:android.content.Context#getResources()
unsafe extern "C" fn retain_package_resource(resource: *const c_void) {
    Arc::increment_strong_count(resource.cast::<PackageResource>());
}

// API: M:android.content.Context#getResources()
unsafe extern "C" fn release_package_resource(resource: *const c_void) {
    Arc::decrement_strong_count(resource.cast::<PackageResource>());
}

/// Builds the original package AssetManager from its accepted ApkAssets.
#[cfg(target_os = "android")]
pub fn prepare_package_impl(facts: PackageResourcesAssetFacts,
    assets: &[Arc<crate::native_apk_assets::ApkAssets>])
    -> Result<PreparedPackageResources, CallbackFailure> {
    // AssetManager.Builder gets shared system assets after accepting user APK objects.
    // It does not construct Resources.mSystem as a side effect of building package assets.
    let framework = crate::native_system_assets::framework_assets().map_err(construction_boundary)?;
    let mut all_apks = crate::native_apk_assets::ApkAssetsArray::from_reference(
        framework.apk_assets().expect("system original mApkAssets field").owner_reference())?
        .assets().to_vec();
    let loaded = assets.iter().map(|asset| asset.loaded_apk()).collect::<Vec<_>>();
    let native_handles = loaded.iter().map(|apk| apk.as_ref().map_or(std::ptr::null(), |apk| apk.as_ptr()))
        .collect::<Vec<_>>();
    all_apks.extend(assets.iter().cloned());
    let apk_assets = crate::native_apk_assets::ApkAssetsArray::new(all_apks);
    // Builder's field is published to its local object before the
    // synchronous nativeSetApkAssets. Failure drops this same array.
    unsafe {
        framework.with_apk_assets(native_framework_resources::ApkAssetsArrayReference::new(
            apk_assets.reference())).prepare_package_impl(facts, &native_handles)
    }.map_err(resource_failure)
}

/// Constructs ResourcesImpl from this manager's configuration and the original prepared assets.
#[cfg(target_os = "android")]
pub fn create_package_impl(prepared: PreparedPackageResources,
    override_configuration: &crate::native_configuration::Configuration,
    configuration: &crate::native_configuration::Configuration,
    metrics: &DisplayMetrics, compatibility: Option<&super::CompatibilityInfo>,
) -> Result<Arc<PackageImpl>, CallbackFailure> {
    let version = native_build_version::version().map_err(construction_boundary)?;
    let mut access = ResourceConfiguration {
        metrics: crate::native_display_metrics::DisplayMetricsObject::new(DisplayMetrics::default()),
        runtime: crate::native_configuration::ConfigurationReference::from_value(
            crate::native_configuration::Configuration::defaults()),
        resources_sdk_int: version.sdk_int.wrapping_add(version.active_codenames.len() as i32),
    };
    let adjustments = Arc::new(crate::native_display_adjustments::DisplayAdjustments::new(
        Some(override_configuration)));
    adjustments.set_compatibility_info(compatibility);
    let current_compatibility = adjustments.compatibility_override();
    access.update(Some(configuration), Some(metrics), false, current_compatibility.as_ref())?;
    let generation = prepared.finish(access.asset_configuration()?, access.metrics.shared_fields())
        .map_err(CallbackFailure::new)?;
    Ok(Arc::new(PackageImpl {
        color_cache: native_framework_resources::themed_resource_cache::ThemedResourceCache::default(),
        drawable_cache: native_framework_resources::themed_resource_cache::ThemedResourceCache::default(),
        color_drawable_cache: native_framework_resources::themed_resource_cache::ThemedResourceCache::default(),
        #[cfg(target_os = "android")]
        animator_cache: Arc::new(Default::default()),
        #[cfg(target_os = "android")]
        state_list_animator_cache: Arc::new(Default::default()),
        adjustments,
        access: Mutex::new(PackageImplAccess {
            assets: generation.into(), configuration: access,
        }),
    }))
}

#[cfg(target_os = "android")]
fn construction_boundary(detail: String) -> CallbackFailure {
    // These existing metadata/configuration helpers expose only a Native diagnostic; do not
    // pretend that their String carrier identifies a Java Exception or a catchable IOException.
    CallbackFailure::new(PackageResourcesError::Bridge(detail))
}
impl PackageImpl {
    pub fn is_current(&self) -> bool {
        self.assets().is_current()
    }

    pub fn display_adjustments(&self) -> Arc<crate::native_display_adjustments::DisplayAdjustments> {
        self.adjustments.clone()
    }

    pub fn update_configuration(&self,
        configuration: &crate::native_configuration::Configuration, metrics: &DisplayMetrics,
        compatibility: Option<&super::CompatibilityInfo>,
    ) -> Result<(), CallbackFailure> {
        // ResourcesImpl.updateConfiguration retains its own mAccessLock while it mutates qualifiers,
        // AssetManager and caches. The ResourcesImpl identity retained by Resources never changes.
        let mut access = self.access.lock().map_err(|_| super::native_configuration_failure(
            "ResourcesImpl lock poisoned".to_owned()))?;
        if let Some(compatibility) = compatibility {
            self.adjustments.set_compatibility_info(Some(compatibility));
        }
        let compatibility = self.adjustments.compatibility_override();
        let changes = access.configuration.update(Some(configuration), Some(metrics), false,
            compatibility.as_ref())?;
        let generation = access.assets.configuration_generation()
            .ok_or_else(|| super::native_configuration_failure("package ResourcesImpl has system assets".to_owned()))?
            .wrapping_add(1);
        let assets = access.assets.reconfigure(generation,
            access.configuration.asset_configuration()?).map_err(resource_failure)?;
        access.assets = assets;
        self.color_cache.on_configuration_change(changes,
            super::system_color_resources::invalid);
        self.drawable_cache.on_configuration_change(changes,
            super::system_drawable_resources::invalid);
        self.color_drawable_cache.on_configuration_change(changes,
            super::system_drawable_resources::invalid);
        #[cfg(target_os = "android")]
        self.animator_cache.on_configuration_change(changes,
            super::system_drawable_resources::animator_cache_invalid);
        #[cfg(target_os = "android")]
        self.state_list_animator_cache.on_configuration_change(changes,
            super::system_drawable_resources::state_list_animator_cache_invalid);
        Ok(())
    }
}

/// Resources.updateConfiguration(config, null) on this same current Impl. The
/// original mAccessLock/AssetManager/caches remain here, not in the APP caller.
pub(super) unsafe fn update_same_impl_owned(handle: *const c_void,
    configuration: Option<&crate::native_configuration::ConfigurationReference>,
    metrics: Option<&DisplayMetrics>) -> Result<(), CallbackFailure> {
    let implementation = resource_reference(handle).color_implementation();
    let _trace = super::system_drawable_resources::ResourceTrace::begin("ResourcesImpl#updateConfiguration")
        .map_err(super::native_configuration_failure)?;
    let mut access = implementation.access.lock().map_err(|_| super::native_configuration_failure(
        "Native ResourcesImpl borrowing lock was poisoned".to_owned()))?;
    let compatibility = implementation.adjustments.compatibility_override();
    let changes = access.configuration.update_owned_reference(configuration, metrics, compatibility.as_ref())?;
    access.assets.configure_same_manager(access.configuration.asset_configuration()?)
        .map_err(resource_failure)?;
    implementation.drawable_cache.on_configuration_change(changes,
        super::system_drawable_resources::invalid);
    implementation.color_drawable_cache.on_configuration_change(changes,
        super::system_drawable_resources::invalid);
    implementation.color_cache.on_configuration_change(changes,
        super::system_color_resources::invalid);
    #[cfg(target_os = "android")]
    implementation.animator_cache.on_configuration_change(changes,
        super::system_drawable_resources::animator_cache_invalid);
    #[cfg(target_os = "android")]
    implementation.state_list_animator_cache.on_configuration_change(changes,
        super::system_drawable_resources::state_list_animator_cache_invalid);
    access.assets.flush_layout_cache().map_err(resource_failure)?;
    Ok(())
}

pub(super) fn resource_failure(error: PackageResourcesError) -> CallbackFailure {
    match error {
        PackageResourcesError::Original { failure, .. } => failure,
        error => CallbackFailure::new(error),
    }
}

/// Resources.getXml with original NotFound category and retained producer Throwable.
/// # Safety
/// The package Resources handle and synchronous failure sink remain live throughout the call.
/// `object` is writable for one owned Reference only on non-null return; the handle borrows it.
#[no_mangle]
pub unsafe extern "C" fn native_resources_package_xml_classified(handle: *const c_void, id: u32,
    failure: *const ReadFailure, object: *mut native_application_abi::Reference) -> *mut c_void {
    match super::resource_xml::open_result(&implementation(handle).assets(), id, "xml") {
        Ok(parser) => { object.write(super::resource_xml::parser_reference(parser)); parser }
        Err(cause) => { read_failure(cause, &*failure); std::ptr::null_mut() }
    }
}

/// Resources.getAnimation on the same package ResourcesImpl and compiled XML cache.
/// # Safety
/// The Resources handle and borrowed original-Throwable sink remain live for this call.
/// `object` is writable for one owned Reference only on non-null return; the handle borrows it.
#[no_mangle]
pub unsafe extern "C" fn native_resources_package_animation(handle: *const c_void, id: u32,
    failure: *const ReadFailure, object: *mut native_application_abi::Reference) -> *mut c_void {
    match super::resource_xml::open_result(&implementation(handle).assets(), id, "anim") {
        Ok(parser) => { object.write(super::resource_xml::parser_reference(parser)); parser }
        Err(cause) => { read_failure(cause, &*failure); std::ptr::null_mut() }
    }
}

unsafe fn read<T>(handle: *const c_void, failure: *const ReadFailure,
    operation: impl FnOnce(&ResourceAssets) -> Result<T, native_framework_resources::PackageResourcesError>)
    -> Option<T> {
    match operation(&implementation(handle).assets()) {
        Ok(value) => Some(value),
        Err(cause) => { read_failure(cause, &*failure); None }
    }
}

pub(super) unsafe fn source(handle: *const c_void) -> Result<ResourceAssets, CallbackFailure> {
    if handle.is_null() { Ok(ResourceAssets::from(ensure_system()?.assets.clone())) }
    else { Ok(implementation(handle).assets()) }
}

/// Original Resources.getIdentifier(name, null, null) on this retained receiver.
/// Snapshots the current Impl's assets before Integer.parseInt; only the original
/// catch(Exception) falls through to the same AssetManager with empty defaults.
/// The signed Integer result is returned with its unchanged resource-ID bits.
#[cfg(target_os = "android")]
pub fn resource_identifier(resources: &native_system_resources_client::Resources, name: &[u16])
    -> Result<u32, CallbackFailure> {
    resource_identifier_with_defaults(resources, name, None, None)
}

/// Same original three-argument Resources.getIdentifier; defaults are read
/// only by the original catch(Exception) fallback, and remain arbitrary UTF-16.
#[cfg(target_os="android")]
pub fn resource_identifier_with_defaults(resources: &native_system_resources_client::Resources,
    name: &[u16], kind: Option<&[u16]>, package: Option<&[u16]>) -> Result<u32, CallbackFailure> {
    let assets = unsafe { source(resources.borrowed_handle()) }?;
    match native_core_oj::native_integer_sdk_owner::parse_int(Some(name)) {
        Ok(value) => Ok(value as u32),
        Err(cause) if native_throwable_sdk::is_exception(&cause) => {
            drop(cause); // The original empty catch finishes before the AssetManager lookup.
            assets.named_identifier_units(name, kind.unwrap_or(&[]), package.unwrap_or(&[])).map_err(resource_failure)
        }
        Err(cause) => Err(cause),
    }
}

/// Resources.getAssets, retaining the exact current Impl's original manager.
/// # Safety
/// Handle is null for System or a live package Resources SDK handle. Output points to
/// writable, uninitialized storage for a new AssetManager reference.
// API: M:android.content.res.Resources#getAssets()
#[no_mangle]
pub unsafe extern "C" fn native_resources_get_assets_sdk(handle: *const c_void,
    output: *mut native_resources_read_abi::AssetManagerReference) -> *mut c_void {
    match source(handle) {
        Ok(assets) => {
            // This outer SDK lease contains no additional Android state or
            // new AssetManager: ResourceAssets.clone shares the original graph,
            // manager and both monitors; replacement only changes future getters.
            output.write(native_resources_read_abi::AssetManagerReference::from_owner_parts(
                Arc::into_raw(Arc::new(assets)).cast(), retain_assets, release_assets, asset_locales));
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}
// API: M:android.content.res.Resources#getAssets()
unsafe extern "C" fn retain_assets(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<ResourceAssets>());
}
// API: M:android.content.res.Resources#getAssets()
unsafe extern "C" fn release_assets(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<ResourceAssets>()));
}
// API: M:android.content.res.AssetManager#getLocales()
unsafe extern "C" fn asset_locales(data: *const c_void, output: *mut c_void,
    receive: native_resources_read_abi::AssetLocaleReceiver) -> *mut c_void {
    match (*data.cast::<ResourceAssets>()).locales() {
        Ok(locales) => {
            for locale in locales { receive(output, locale.as_ptr(), locale.len()); }
            std::ptr::null_mut()
        }
        Err(error) => CallbackFailure::new(error).into_owned_handle(),
    }
}

unsafe fn scalar_read<T>(result: Result<T, PackageResourcesError>, output: *mut T,
    failure: *const ReadFailure) -> i32 {
    match result {
        Ok(value) => { *output = value; 0 }
        Err(cause) => read_failure(cause, &*failure),
    }
}

/// Shared ResourcesImpl.getValue -> TypedValue.complexToDimension calculation. The float and
/// pixel-size overloads must observe the same ResourcesImpl and metrics, but only the latter
/// rounds or applies TypedValue's nonzero-pixel rule.
unsafe fn dimension_pixels(handle: *const c_void, id: u32)
    -> Result<(u32, f32), PackageResourcesError> {
    ResourceReader::from_handle(handle).dimension_pixels(id)
}

/// Resources.getDimensionPixelSize on this exact ResourcesImpl.
/// # Safety
/// Optional package handle and writable output/error storage remain live for this call.
#[no_mangle]
pub unsafe extern "C" fn native_resources_dimension_pixel_size(handle: *const c_void, id: u32,
    output: *mut i32, failure: *const ReadFailure) -> i32 {
    scalar_read(ResourceReader::from_handle(handle).dimension(id), output, failure)
}

/// Original Resources.getDimensionPixelOffset, with truncation rather than rounding.
/// # Safety
/// Optional original Resources handle and synchronous result/failure slots.
// API: M:android.content.res.Resources#getDimensionPixelOffset(int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_dimension_pixel_offset(handle:*const c_void,id:u32,
    output:*mut i32,failure:*const ReadFailure)->i32{
    // complexToDimensionPixelOffset is Java's truncating float-to-int cast,
    // unlike getDimensionPixelSize's rounding and nonzero minimum.
    scalar_read(dimension_pixels(handle,id).map(|(_,pixels)|pixels as i32),output,failure)
}

/// Resources.getDimension keeps the unrounded TypedValue.complexToDimension float.
/// # Safety
/// Optional package handle, writable output and synchronous failure sink remain live.
#[no_mangle]
pub unsafe extern "C" fn native_resources_dimension_float(handle: *const c_void, id: u32,
    output: *mut f32, failure: *const ReadFailure) -> i32 {
    scalar_read(dimension_pixels(handle, id).map(|(_, pixels)| pixels), output, failure)
}

/// Resources.getValue(id, outValue, resolveRefs) on this exact ResourcesImpl. The current
/// consumer observes only TypedValue.type and data; the remaining fields stay in the owner.
/// # Safety
/// The optional Resources handle and both writable outputs/error storage live for this call.
#[no_mangle]
pub unsafe extern "C" fn native_resources_raw_value(handle: *const c_void, id: u32,
    resolve_refs: bool, data_type: *mut u8, data: *mut u32,
    failure: *const ReadFailure) -> i32 {
    let result: Result<(u8, u32), PackageResourcesError> = (|| {
        let assets = source(handle).map_err(super::original_resource_error)?;
        let value = assets.resolve_resource(id, 0, resolve_refs)?;
        Ok((value.data_type(), value.data()))
    })();
    match result {
        Ok((kind, value)) => { *data_type = kind; *data = value; 0 }
        Err(cause) => read_failure(cause, &*failure)
    }
}

/// Resources.getColor(id, null): integral values return directly, without a ColorStateList cache.
/// # Safety
/// Optional package handle and writable output/error storage remain live for this call.
#[no_mangle]
pub unsafe extern "C" fn native_resources_color(handle: *const c_void, id: u32, output: *mut u32,
    failure: *const ReadFailure) -> i32 {
    let result = (|| {
        let assets = source(handle).map_err(super::original_resource_error)?;
        let value = assets.resolve_resource(id, 0, true)?;
        match value.data_type() {
            0x10..=0x1f => Ok(value.data()),
            3 if handle.is_null() => ensure_system().map_err(super::original_resource_error)?
                .load_color(&value).map(|color| color.default_color()),
            3 => {
                let resources = resource_reference(handle);
                super::complex_color_resources::load_color_state_list(
                    &super::resource_theme::ParentResources::Package(resources), &value, None)
                    .map(|color| color.default_color())
            }
            kind => Err(PackageResourcesError::NotFound(format!(
                "Resource ID #0x{id:x} type #0x{kind:x} is not valid"))),
        }
    })();
    scalar_read(result, output, failure)
}

/// Resources.getColor(int,Theme) on one original ResourcesImpl read, retaining the
/// caller's real nullable Theme through the existing complex-color cache/loader.
/// # Safety
/// Resources and optional Theme are same-owner retained synchronous borrows; only success
/// initializes output. The failure sink retains the original exception before returning.
// API: M:android.content.res.Resources#getColor(int,android.content.res.Resources.Theme)
#[no_mangle]
pub unsafe extern "C" fn native_resources_color_with_theme(handle: *const c_void, id: u32,
    theme: *const c_void, output: *mut u32, failure: *const ReadFailure) -> i32 {
    let theme = theme.cast::<super::resource_theme::Theme>().as_ref();
    let resolve = |assets: ResourceAssets,
        load: &dyn Fn(&native_framework_resources::ResolvedResourceValue)
            -> Result<native_color_state_list_client::ColorStateList, PackageResourcesError>| {
        let value = assets.resolve_resource(id, 0, true)?;
        match value.data_type() {
            0x10..=0x1f => Ok(value.data()),
            3 => load(&value).map(|color| color.default_color()),
            kind => Err(PackageResourcesError::NotFound(format!(
                "Resource ID #0x{id:x} type #0x{kind:x} is not valid"))),
        }
    };
    let result = if handle.is_null() {
        ensure_system().map_err(super::original_resource_error).and_then(|resources|
            resolve(resources.assets.clone().into(), &|value|
                super::complex_color_resources::load_system(&resources, value, theme)))
    } else {
        let implementation = resource_reference(handle).color_implementation();
        resolve(implementation.assets(), &|value|
            super::complex_color_resources::load_package(&implementation, value, theme))
    };
    match result {
        Ok(value) => { output.write(value); 0 }
        Err(error) => read_failure(error, &*failure),
    }
}

/// Resources.getResourceName on this receiver's real current AssetManager.
/// # Safety
/// Resources, synchronous result callback and failure sink remain retained for this call.
// API: M:android.content.res.Resources#getResourceName(int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_resource_name(handle: *const c_void, id: u32,
    receive: unsafe extern "C" fn(*mut c_void, *const u8, usize), context: *mut c_void,
    failure: *const ReadFailure) -> i32 {
    let result = source(handle).map_err(super::original_resource_error)
        .and_then(|assets| assets.resource_name(id));
    match result {
        Ok(name) => { receive(context, name.as_ptr(), name.len()); 0 }
        Err(error) => read_failure(error, &*failure),
    }
}

/// The originating ResourcesImpl's DisplayMetrics.density, including GestureNavigation's
/// normal read. This is not a replacement for a failed dimension or color lookup.
/// # Safety
/// Optional package handle, writable output and synchronous failure sink remain live.
#[no_mangle]
pub unsafe extern "C" fn native_resources_density(handle: *const c_void, output: *mut f32,
    failure: *const ReadFailure) -> i32 {
    scalar_read(ResourceReader::from_handle(handle).density(), output, failure)
}

/// # Safety
/// Optional package handle, output and non-null synchronous failure sink remain live.
/// Returns 0 on success, 1 for Resources.NotFoundException, 2 for other failures.
#[no_mangle]
pub unsafe extern "C" fn native_resources_boolean(handle: *const c_void, id: u32,
    output: *mut bool, failure: *const ReadFailure) -> i32 {
    scalar_read(ResourceReader::from_handle(handle).boolean(id), output, failure)
}

/// # Safety
/// Optional package handle, string callback and non-null synchronous failure sink remain live.
#[no_mangle]
pub unsafe extern "C" fn native_resources_string(handle: *const c_void, id: u32,
    callback: unsafe extern "C" fn(*mut c_void, *const u8, usize), context: *mut c_void,
    failure: *const ReadFailure) -> i32 {
    match ResourceReader::from_handle(handle).string(id) {
        Ok(value) => { callback(context, value.as_ptr(), value.len()); 0 }
        Err(cause) => read_failure(cause, &*failure),
    }
}

/// # Safety
/// Optional retained Resources handle, borrowed string callbacks and failure sink stay live.
#[no_mangle]
pub unsafe extern "C" fn native_resources_string_array_classified(handle: *const c_void, id: u32,
    callback: unsafe extern "C" fn(*mut c_void, *const u8, usize), context: *mut c_void,
    failure: *const ReadFailure) -> i32 {
    let result = ResourceReader::from_handle(handle).string_array(id);
    match result {
        Ok(values) => {
            for value in values {
                callback(context, value.as_ref().map_or(std::ptr::null(), |value| value.as_ptr()),
                    value.as_ref().map_or(0, String::len));
            }
            0
        }
        Err(cause) => read_failure(cause, &*failure),
    }
}

/// Resources' original NotFound producer, in the Resources owner. Native bridge/stale-facts
/// failures have no proven Java exception class and retain their diagnostic separately.
/// No TLS last-error slot or error registry is introduced.
pub(super) unsafe fn read_failure(cause: PackageResourcesError, sink: &ReadFailure) -> i32 {
    let error = resource_read_error(cause);
    let code = if error.not_found { 1 } else { 2 };
    (sink.report)(sink.context, code, error.message.as_ptr(), error.message.len(),
        error.original.as_ref().map_or(std::ptr::null(), |value| value));
    code
}

pub(crate) fn resource_read_error(mut cause: PackageResourcesError) -> ResourceReadError {
    use native_throwable_print_abi::{caused, leaf, BorrowedException, Cause, LocalExceptionReadout};
    use native_throwable_text_abi::Description;
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    static READOUT: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), java_error: false, thread_death: false, runtime_exception: true,
        root_view: None, get_cause: None, unknown_host: false, dead_system: false,
    };
    static INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout { describe: None, ..READOUT };
    let (not_found, original) = if let PackageResourcesError::Original { failure, not_found, .. } = &cause {
        (*not_found,
            Some(native_binder_failure_sdk::callback_failure_local_exception(failure.clone())))
    } else if let PackageResourcesError::NotFound(message) = &cause {
        let trace = unsafe { native_stack_trace_capture() };
        let description = Description::utf8("android.content.res.Resources$NotFoundException", Some(message))
            .with_catch_membership(native_throwable_text_abi::CatchMembership::ResourcesNotFound);
        let readout = if description.code() == 0 { &READOUT } else { &INCOMPLETE };
        let original = unsafe { binder::LocalException::from_owned(
            leaf::native_throwable_leaf_create(description, trace),
            (readout as *const LocalExceptionReadout).cast(),
            leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
        (true, Some(original))
    } else if let PackageResourcesError::XmlFileNotFound(error) = &mut cause {
        static FILE_READOUT: LocalExceptionReadout = LocalExceptionReadout {
            runtime_exception: false, ..READOUT
        };
        if let Some(message) = error.resources_message.as_ref() {
            static ROOT_READOUT: LocalExceptionReadout = LocalExceptionReadout {
                describe: Some(caused::native_throwable_caused_describe_utf8),
                print_stack: Some(caused::native_throwable_caused_print),
                leaf_view: Some(caused::native_throwable_caused_root_view),
                get_cause: Some(caused::native_throwable_caused_get_cause), ..READOUT
            };
            let description = Description::utf8("android.content.res.Resources$NotFoundException", Some(message))
                .with_catch_membership(native_throwable_text_abi::CatchMembership::ResourcesNotFound);
            let file_description = Description::utf8("java.io.FileNotFoundException", Some(&error.message))
                .with_catch_membership(native_throwable_text_abi::CatchMembership::IOException);
            let file = unsafe { leaf::native_throwable_leaf_create(file_description, error.take_trace()) };
            let file_cause = Cause {
                context: file, release: Some(leaf::native_throwable_leaf_release),
                describe: Some(leaf::native_throwable_leaf_describe_utf8),
                print_stack: Some(leaf::native_throwable_leaf_print),
                readout: BorrowedException { context: file.cast_const(), operations: FILE_READOUT },
            };
            let root = unsafe { caused::native_throwable_caused_create(description,
                native_stack_trace_capture(), file_cause) };
            let original = unsafe { binder::LocalException::from_owned(root,
                (&ROOT_READOUT as *const LocalExceptionReadout).cast(),
                caused::native_throwable_caused_retain, caused::native_throwable_caused_release) };
            (true, Some(original))
        } else {
            // AssetManager.openXmlResourceParser has already captured the actual
            // FileNotFoundException producer. Keep that owned Throwable before the
            // ResourcesImpl Drawable catch adds its own NotFoundException cause.
            let description = Description::utf8("java.io.FileNotFoundException", Some(&error.message))
                .with_catch_membership(native_throwable_text_abi::CatchMembership::IOException);
            let original = unsafe { binder::LocalException::from_owned(
                leaf::native_throwable_leaf_create(description, error.take_trace()),
                (&FILE_READOUT as *const LocalExceptionReadout).cast(),
                leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
            (false, Some(original))
        }
    } else { (false, None) };
    let message = if matches!(cause, PackageResourcesError::Original { .. }) {
        String::new()
    } else { cause.to_string() };
    ResourceReadError { not_found, message, original }
}

/// # Safety
/// Optional package handle, three non-null UTF-8 C strings, and outputs live through this call.
#[no_mangle]
pub unsafe extern "C" fn native_resources_named_identifier(handle: *const c_void,
    name: *const c_char, kind: *const c_char, package: *const c_char, output: *mut u32,
    failure: *const ReadFailure) -> bool {
    let result = (|| {
        let text = |value| CStr::from_ptr(value).to_str().map_err(|error|
            super::original_resource_error(CallbackFailure::new(error)));
        source(handle).map_err(super::original_resource_error)?
            .named_identifier(text(name)?, text(kind)?, text(package)?)
    })();
    match result {
        Ok(value) => { *output = value; true }
        Err(cause) => { read_failure(cause, &*failure); false }
    }
}

/// # Safety
/// Handle, synchronous callback/context and writable error storage must remain live.
#[no_mangle]
pub unsafe extern "C" fn native_resources_package_string(handle: *const c_void, id: u32,
    callback: unsafe extern "C" fn(*mut c_void, *const u8, usize), context: *mut c_void,
    failure: *const ReadFailure) -> bool {
    let Some(value) = read(handle, failure, |assets| super::resource_string(assets, id)) else { return false; };
    callback(context, value.as_ptr(), value.len());
    true
}

/// # Safety
/// Live Resources handle, nullable UTF-16 String argument and synchronous output/error receivers.
#[no_mangle]
pub unsafe extern "C" fn native_resources_package_string_argument(handle: *const c_void, id: u32,
    argument: *const u16, length: usize,
    callback: unsafe extern "C" fn(*mut c_void, *const u8, usize), context: *mut c_void,
    failure: *const ReadFailure) -> bool {
    let Some(raw) = read(handle, failure, |assets| super::resource_string(assets, id)) else { return false; };
    super::resource_string_format::format(raw, argument, length, callback, context, failure)
}

/// # Safety
/// Each nullable string is borrowed only during its callback, in original bag order.
#[no_mangle]
pub unsafe extern "C" fn native_resources_package_string_array(handle: *const c_void, id: u32,
    callback: unsafe extern "C" fn(*mut c_void, *const u8, usize), context: *mut c_void,
    failure: *const ReadFailure) -> bool {
    let Some(values) = read(handle, failure, |assets| assets.string_array(id))
        else { return false; };
    for value in values {
        callback(context, value.as_ref().map_or(std::ptr::null(), |value| value.as_ptr()),
            value.as_ref().map_or(0, String::len));
    }
    true
}

/// # Safety
/// Optional retained ResourcesImpl, output and synchronous failure sink remain live.
#[no_mangle]
pub unsafe extern "C" fn native_resources_float(handle: *const c_void, id: u32,
    output: *mut f32, failure: *const ReadFailure) -> i32 {
    let result = source(handle).map_err(super::original_resource_error).and_then(|assets| assets.float(id));
    scalar_read(result, output, failure)
}

/// # Safety
/// Optional retained ResourcesImpl and output/error storage remain live throughout the call.
#[no_mangle]
pub unsafe extern "C" fn native_resources_typed_float_or_nan(handle: *const c_void, id: u32,
    output: *mut f32, failure: *const ReadFailure) -> i32 {
    let result = source(handle).map_err(super::original_resource_error).and_then(|assets| assets.typed_float_or_nan(id));
    scalar_read(result, output, failure)
}
/// # Safety
/// Optional retained ResourcesImpl, output and synchronous failure sink remain live.
#[no_mangle]
pub unsafe extern "C" fn native_resources_integer_classified(handle: *const c_void, id: u32,
    output: *mut i32, failure: *const ReadFailure) -> i32 {
    let result = source(handle).map_err(super::original_resource_error).and_then(|assets| assets.integer(id));
    scalar_read(result, output, failure)
}

/// # Safety
/// Optional ResourcesImpl and borrowed result/error callbacks stay live for the call.
#[no_mangle]
pub unsafe extern "C" fn native_resources_int_array(handle: *const c_void, id: u32,
    callback: unsafe extern "C" fn(*mut c_void, *const i32, usize), context: *mut c_void,
    failure: *const ReadFailure) -> i32 {
    match source(handle).map_err(super::original_resource_error).and_then(|assets| assets.int_array(id)) {
        Ok(values) => { callback(context, values.as_ptr(), values.len()); 0 },
        Err(cause) => read_failure(cause, &*failure)
    }
}

/// Numeric/default TypedArray.getFloat array projection, in the shared Resources owner.
/// Non-numeric coercion remains the shared TypedArray's explicit unfinished boundary; it is
/// not silently converted to NaN or parsed by an AMS-local implementation.
/// # Safety
/// Optional package handle and synchronous output/error receivers remain live for the call.
#[no_mangle]
pub unsafe extern "C" fn native_resources_numeric_float_array(handle: *const c_void, id: u32,
    fallback: f32, callback: unsafe extern "C" fn(*mut c_void, *const f32, usize),
    context: *mut c_void, failure: *const ReadFailure) -> i32 {
    let result = (|| {
        let assets = source(handle).map_err(super::original_resource_error)?;
        if assets.resource_array_size(id)? < 0 {
            return Err(PackageResourcesError::NotFound(format!("Array resource ID #0x{id:x}")));
        }
        let values = assets.resource_array(id)?;
        values.iter().map(|value| {
            native_framework_resources::typed_array::get_float(
                native_framework_resources::typed_array::AttributeValue {
                    data_type: u32::from(value.data_type()), data: value.data(),
                    native_configurations: value.changing_configurations(),
                }, fallback)
        }).collect::<Result<Vec<f32>, PackageResourcesError>>()
    })();
    match result {
        Ok(values) => {
            // Native temporaries are released before returning; neither callback nor client
            // retains a pointer into ResourcesImpl or a TypedArray buffer.
            callback(context, values.as_ptr(), values.len());
            0
        }
        Err(cause) => read_failure(cause, &*failure)
    }
}

/// # Safety
/// Handle and output/error storage must remain live and writable throughout the call.
#[no_mangle]
pub unsafe extern "C" fn native_resources_package_fraction(handle: *const c_void, id: u32,
    base: i32, parent_base: i32, output: *mut f32, failure: *const ReadFailure) -> i32 {
    let result = source(handle).map_err(super::original_resource_error)
        .and_then(|assets| assets.fraction(id, base, parent_base));
    match result {
        Ok(value) => { *output = value; 0 },
        Err(cause) => read_failure(cause, &*failure),
    }
}

/// Original Resources.getResourceEntryName on this same live AssetManager.
/// # Safety
/// The nullable System/retained Package handle and both synchronous sinks are live.
// API: M:android.content.res.Resources#getResourceEntryName(int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_entry_name(handle: *const c_void, id: u32,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize), context: *mut c_void,
    failure: *const ReadFailure) -> i32 {
    let result = source(handle).map_err(super::original_resource_error)
        .and_then(|assets| assets.resource_entry_name(id));
    match result {
        Ok(name) => { receive(context, name.as_ptr(), name.len()); 0 }
        Err(cause) => read_failure(cause, &*failure),
    }
}

/// Original Resources.getString(id, String...) for the actual retained Resources.
/// getString is followed by a NEW current-Impl configuration read, then its SAME
/// LocaleList.get(0). It never substitutes the Core FORMAT default or copies Impl state.
#[cfg(target_os="android")]
pub fn resource_string_arguments(resources: &native_system_resources_client::Resources,
    id:u32, arguments:&[Option<&[u16]>]) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
    let raw=resources.string(id).map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
    let configuration=resources.configuration()?;
    let locales=configuration.locales()?;
    let locale=locales.get(0);
    native_core_oj::native_formatter_string_argument::format_strings_with_locale(
        locale.as_ref(), &raw.to_utf16_vec(), arguments)
}
