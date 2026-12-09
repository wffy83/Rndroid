// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! Resources.mSystem's original default-configuration construction, in one shared owner image.
//! Original resource caches remain here; preload orchestration/configuration updates are separate.
#![deny(warnings)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_system_resources;
#[cfg(not(native_framework_libcore))]
extern crate native_activity_thread_package_manager;
#[cfg(not(native_framework_libcore))]
extern crate native_apk_assets;
#[cfg(not(native_framework_libcore))]
extern crate native_application_activity_facet;
#[cfg(not(native_framework_libcore))]
extern crate native_bitmap;
#[cfg(not(native_framework_libcore))]
extern crate native_color_state_list;
#[cfg(not(native_framework_libcore))]
extern crate native_configuration;
#[cfg(not(native_framework_libcore))]
extern crate native_default_compatibility_info_client;
#[cfg(not(native_framework_libcore))]
extern crate native_display_adjustments;
#[cfg(not(native_framework_libcore))]
extern crate native_graphics_drawable;
#[cfg(not(native_framework_libcore))]
extern crate native_image_decoder;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
use native_framework::native_parcel_file_descriptor;
#[cfg(not(target_os = "android"))]
extern crate native_parcel_file_descriptor;
#[cfg(not(native_framework_libcore))]
extern crate native_spannable;
#[cfg(not(native_framework_libcore))]
extern crate native_strictmode_runtime;
#[cfg(not(native_framework_libcore))]
extern crate native_system_assets;
#[cfg(not(native_framework_libcore))]
extern crate native_typed_value_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_value_animator;
#[cfg(not(native_framework_libcore))]
extern crate native_xml_utils_value;

#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_framework_libcore)]
use crate::native_build_version;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(native_framework_libcore)]
use crate::native_display_metrics_value;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
use native_framework::native_build_version;

use native_utf16::EncodeUtf16 as _;
use crate::native_typed_value_owner as typed_value;
mod system_color_resources;
#[cfg(native_framework_libcore)]
pub(crate) use system_color_resources::system_color_value;
mod complex_color_resources;
mod system_drawable_resources;
#[cfg(native_framework_libcore)]
pub(crate) use system_drawable_resources::copy_constant_drawable;
#[cfg(native_framework_libcore)]
pub(crate) use system_drawable_resources::system_drawable;
#[cfg(target_os="android")]
pub use system_drawable_resources::{install_declared_drawable_constructor,inherit_declared_drawable_constructor,
    state_list_animator_resources, StateListAnimatorResources};
#[cfg(target_os="android")]
mod animator_inflater_sdk;
pub(crate) mod package_resources;
#[cfg(native_framework_libcore)]
pub(crate) use package_resources::{Array as ResourceArray, ResourceReader, resource_read_error as classify_resource_read_failure};

/// Reads the density field on the current ResourcesImpl under its original access lock.
#[cfg(native_framework_libcore)]
pub(crate) fn density_for_resources(resources: &native_system_resources_client::Resources)
    -> Result<f32, native_resources_read_abi::ResourceReadError> {
    ResourceReader::new(resources).density().map_err(classify_resource_read_failure)
}
mod asset_file_descriptor;
mod asset_input_stream;
pub use asset_input_stream::{AssetInputStream, reference_open_raw_resource,borrowed as borrowed_asset_input_stream};
mod resource_theme;
#[cfg(native_framework_libcore)]
pub(crate) use resource_theme::{ParentResources, Theme};
#[cfg(all(target_os = "android", native_framework_libcore))]
pub(crate) use resource_theme::XmlTypedArray;

#[cfg(target_os = "android")]
mod rich_text;

/// Original Resources.getTextArray on the same AssetManager, including null
/// entries and the existing pooled String/SpannedString allocations.
#[cfg(all(native_framework_libcore, target_os = "android"))]
pub(crate) fn resource_text_array(resources: &native_system_resources_client::Resources, id: u32)
    -> Result<Vec<Option<crate::native_spannable::TextRef>>, native_handler_runtime::CallbackFailure> {
    let assets = unsafe { package_resources::source(resources.borrowed_handle()) }?;
    text_array_from_assets(&assets, id)
}

#[cfg(all(native_framework_libcore, target_os = "android"))]
fn text_array_from_assets(assets: &native_framework_resources::ResourceAssets, id: u32)
    -> Result<Vec<Option<crate::native_spannable::TextRef>>, native_handler_runtime::CallbackFailure> {
    let text = assets.with_asset_monitor(|| -> Result<_, native_handler_runtime::CallbackFailure> {
        let raw = native_framework_resources::resource_array::read(assets, id)
            .map_err(package_resources::resource_failure)?;
        if raw.length < 0 {
            return Ok(None);
        }
        let mut text = Vec::new();
        text.try_reserve_exact(raw.rows.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for [kind, index, cookie, ..] in raw.rows {
            let cookie = cookie as i32;
            let value = if kind == crate::native_typed_value_owner::TYPE_STRING as u32
                && cookie >= 0 && index as i32 >= 0 {
                rich_text::pool_text(assets, cookie, index)?.map(|value| value.resident())
            } else {
                None
            };
            text.push(value);
        }
        Ok(Some(text))
    }).map_err(package_resources::resource_failure)??;
    text.ok_or_else(|| {
        let error = native_framework_resources::PackageResourcesError::NotFound(
            format!("Text array resource ID #0x{id:x}"),
        );
        package_resources::resource_read_error(error).into_callback_failure()
    })
}

#[cfg(all(native_framework_libcore, target_os = "android"))]
pub(crate) use resource_theme::styled_text_array;
#[cfg(target_os = "android")]
pub use resource_theme::{styled_text, styled_value};
#[cfg(native_framework_libcore)]
pub(crate) use resource_theme::styled_drawable;
pub use package_resources::styled_string;
#[cfg(target_os = "android")]
pub use package_resources::resource_identifier;
#[cfg(target_os="android")]
pub use package_resources::resource_identifier_with_defaults;
#[cfg(target_os="android")]
pub use package_resources::resource_string_arguments;
#[cfg(target_os = "android")]
pub use rich_text::resources_text;

// Original getString projection, shared by all system/package String API
// readers. Host metadata tools retain their existing non-Android boundary.
fn resource_string(assets: &native_framework_resources::ResourceAssets, id: u32)
    -> Result<String, PackageResourcesError> {
    #[cfg(target_os = "android")]
    { rich_text::string(assets, id).map_err(original_resource_error) }
    #[cfg(not(target_os = "android"))]
    { assets.string(id) }
}
mod display_resources;
#[cfg(native_framework_libcore)]
pub use display_resources::DisplayResources;
#[cfg(not(native_framework_libcore))]
pub use display_resources::reference_for_display;
mod resource_xml;
#[cfg(target_os="android")]
pub use resource_xml::xml_attributes::{XmlAttributes, xml_attribute_set, xml_layout_parser};
#[cfg(target_os="android")]
pub(crate) use resource_xml::layout_for_resources;
mod resource_string_format;
#[cfg(target_os = "android")]
pub use resource_theme::resolve_theme_attribute;
#[cfg(native_framework_libcore)]
pub(crate) use package_resources::{create_package_impl, prepare_package_impl, PackageImpl, PackageResource};
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
pub use package_resources::{create_package_impl, prepare_package_impl, PackageImpl, PackageResource};
#[cfg(target_os = "android")]
pub use system_drawable_resources::reference_drawable_for_density;
use native_color_state_list_client::WeakColorStateList;
#[cfg(target_os = "android")]
use crate::native_graphics_drawable::WeakOriginalConstantState as WeakDrawableFactory;
#[cfg(not(target_os = "android"))]
use native_drawable_factory_client::WeakDrawableFactory;
use native_framework_resources::themed_resource_cache::ThemedResourceCache;
use std::sync::atomic::AtomicBool;

use native_display_metrics_value::DisplayMetrics;
use native_framework_resources::{
    PackageResourcesConfiguration, PackageResourcesError,
    ResourceLayoutDirection, SystemResourceAssets,
    XmlBlockCache,
};
use native_locale_list_client::LocaleList;
use native_handler_runtime::CallbackFailure;
use std::ffi::{c_char, c_void};
#[cfg(not(native_framework_libcore))]
use std::ffi::CStr;
use std::sync::{Arc, Mutex};
use crate::native_default_compatibility_info_client::CompatibilityInfo;

struct ResourceConfiguration {
    // Original ResourcesImpl's final DisplayMetrics object, independent of the Impl lifetime.
    metrics: crate::native_display_metrics::DisplayMetricsObject,
    // ResourcesImpl.mConfiguration is one final, mutable Configuration object.
    // Value projections below snapshot it; getConfiguration retains this object.
    runtime: crate::native_configuration::ConfigurationReference,
    resources_sdk_int: i32,
}

impl ResourceConfiguration {
    // Shared ResourcesImpl configuration preparation; the owning instance applies it to its own
    // AssetManager and invalidates its own caches after this returns.
    fn update(&mut self, configuration: Option<&crate::native_configuration::Configuration>,
        metrics: Option<&DisplayMetrics>, is_system: bool,
        compatibility: Option<&CompatibilityInfo>) -> Result<u32, CallbackFailure> {
        self.update_with(|| Ok(configuration.cloned()), metrics, is_system, compatibility,
            |runtime, delta, system| runtime.update_from_owned(delta, system))
    }

    fn update_owned_reference(&mut self,
        configuration: Option<&crate::native_configuration::ConfigurationReference>,
        metrics: Option<&DisplayMetrics>,
        compatibility: Option<&CompatibilityInfo>) -> Result<u32, native_handler_runtime::CallbackFailure> {
        self.update_with(|| configuration.map(|value| value.copy_for_set_to()).transpose(),
            metrics, false, compatibility,
            |runtime, delta, system| runtime.update_from_owned(delta, system))
    }

    fn update_with(&mut self, configuration: impl FnOnce()
            -> Result<Option<crate::native_configuration::Configuration>, CallbackFailure>,
        metrics: Option<&DisplayMetrics>, is_system: bool,
        compatibility: Option<&CompatibilityInfo>,
        update_runtime: impl FnOnce(&crate::native_configuration::ConfigurationReference,
            &crate::native_configuration::Configuration, bool) -> Result<u32, CallbackFailure>)
        -> Result<u32, CallbackFailure> {
        if let Some(metrics) = metrics { self.metrics.set_to(metrics); }
        {
            // These original CompatibilityInfo operations only transform metrics fields.
            // No metric field guard crosses Configuration/locale update or callback dispatch.
            let mut fields = self.metrics.fields();
            if let Some(compatibility) = compatibility {
                compatibility.apply_to_display_metrics(&mut fields);
            } else {
                crate::native_default_compatibility_info_client::apply_to_display_metrics(&mut fields);
            }
        }
        let config_changes = if let Some(mut delta) = configuration()? {
            let density = if delta.density_dpi == 0 {
                self.metrics.fields().noncompat.2
            } else {
                delta.density_dpi
            };
            if let Some(compatibility) = compatibility {
                compatibility.apply_to_configuration(density, &mut delta);
            } else {
                crate::native_default_compatibility_info_client::apply_to_configuration(density, &mut delta);
            }
            delta.fix_up_locale_list()?;
            if delta.locales.is_empty() {
                delta.set_locales(LocaleList::default_list(false)?.unwrap_or_else(LocaleList::empty))
                    .map_err(native_configuration_failure)?;
            }
            update_runtime(&self.runtime, &delta, is_system)?
        } else {
            u32::MAX
        };
        let current_locales = self.runtime.locales()?;
        let locales = if current_locales.is_empty() {
            let locales = LocaleList::default_list(false)?;
            self.runtime.set_locales(locales.clone().unwrap_or_else(LocaleList::empty))
                .map_err(native_configuration_failure)?;
            locales
        } else { Some(current_locales) };
        if config_changes & 4 != 0 {
            // setLocales(null) assigned EMPTY above, but the original local variable
            // stays null and is dereferenced here before density/asset updates.
            let locales = locales.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if locales.len() > 1 {
                return Err(native_configuration_failure("Resources multi-locale matching is not implemented".to_owned()));
            }
        }
        if self.runtime.snapshot().density_dpi != 0 {
            self.metrics.fields().density_dpi = self.runtime.snapshot().density_dpi;
            self.metrics.fields().density = self.runtime.snapshot().density_dpi as f32 * (1.0_f32 / 160.0_f32);
        }
        let font_scale = self.runtime.snapshot().font_scale;
        let mut fields = self.metrics.fields();
        fields.scaled_density = fields.density
            * if font_scale != 0.0 { font_scale } else { 1.0 };
        drop(fields);
        // ResourcesImpl updates this same nullable field from the raw config scale,
        // separately from scaledDensity's zero-scale fallback.
        let converter = crate::native_display_metrics::font_scale_converter_for_scale(font_scale);
        let previous = std::mem::replace(&mut self.metrics.fields().font_scale_converter, converter);
        drop(previous);
        Ok(config_changes)
    }

    // ResourcesImpl.setConfiguration inputs are a projection, not separately mutable state.
    // Locale matching belongs to updateConfiguration; use its already selected first locale.
    fn asset_configuration(&self) -> Result<PackageResourcesConfiguration, CallbackFailure> {
        let config = self.runtime.snapshot();
        let locale = self.runtime.locales()?.get(0)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let units = locale.language_tag_units_classified().map_err(|error| match error {
            native_locale_client::FieldsError::Allocation => native_throwable_sdk::out_of_memory_failure(),
            error => CallbackFailure::new(error),
        })?;
        let tag = String::from_utf16(&units).map_err(CallbackFailure::new)?;
        let language_end = tag.find('-').unwrap_or(tag.len());
        let language = match &tag[..language_end] {
            "id" => "in",
            "yi" => "ji",
            "he" => "iw",
            language => language,
        };
        let metrics = self.metrics.snapshot();
        Ok(PackageResourcesConfiguration {
            mcc: config.mcc,
            mnc: config.mnc,
            bcp47_locale: format!("{}{}", language, &tag[language_end..]),
            orientation: config.orientation,
            touchscreen: config.touchscreen,
            density_dpi: config.density_dpi,
            keyboard: config.keyboard,
            keyboard_hidden: if config.keyboard_hidden == 1 && config.hard_keyboard_hidden == 2 {
                3
            } else {
                config.keyboard_hidden
            },
            navigation: config.navigation,
            screen_width_px: metrics.width_pixels.max(metrics.height_pixels),
            screen_height_px: metrics.width_pixels.min(metrics.height_pixels),
            smallest_screen_width_dp: config.smallest_screen_width_dp,
            screen_width_dp: config.screen_width_dp,
            screen_height_dp: config.screen_height_dp,
            screen_layout: config.screen_layout,
            layout_direction: match config.screen_layout & 0xc0 {
                0x40 => ResourceLayoutDirection::LeftToRight,
                0x80 => ResourceLayoutDirection::RightToLeft,
                _ => ResourceLayoutDirection::Undefined,
            },
            ui_mode: config.ui_mode,
            color_mode: config.color_mode,
            grammatical_gender: config.grammatical_gender,
            sdk_version: self.resources_sdk_int,
        })
    }
}

fn native_configuration_failure(detail: String) -> native_handler_runtime::CallbackFailure {
    native_handler_runtime::CallbackFailure::new(PackageResourcesError::Bridge(detail))
}

// Preserve the same producer failure through Resources' existing original-error channel.
pub(crate) fn original_resource_error(failure: CallbackFailure) -> PackageResourcesError {
    let is_exception = native_throwable_sdk::is_exception(&failure);
    PackageResourcesError::Original { failure, not_found: false, is_exception }
}

fn resource_read_error(failure: CallbackFailure) -> native_resources_read_abi::ResourceReadError {
    native_resources_read_abi::ResourceReadError {
        original: Some(native_binder_failure_sdk::callback_failure_local_exception(failure)),
        not_found: false, message: String::new(),
    }
}

/// Preserves the Resources owner's existing concrete NotFound/FileNotFound producer.
/// Opaque backend errors stay the same error, not a guessed RuntimeException.
pub fn preload_read_failure(error: PackageResourcesError) -> CallbackFailure {
    match error {
        PackageResourcesError::Original { failure, .. } => failure,
        error @ (PackageResourcesError::NotFound(_) | PackageResourcesError::XmlFileNotFound(_)) => {
            let mut result = None;
            // Reuse the original shared producer/cause/stack and its owned-error receiver.
            unsafe { package_resources::read_failure(error,
                &native_resources_read_abi::ReadFailure::receiver(&mut result)); }
            result.expect("Resources supplied its concrete read failure").into_callback_failure()
        }
        error => CallbackFailure::new(error),
    }
}

pub(crate) struct SystemResources {
    update_lock: native_monitor_client::Monitor,
    update_callbacks: Mutex<Option<Arc<dyn std::any::Any + Send + Sync>>>,
    themes: resource_theme::ThemeReferences,
    access: Mutex<ResourceConfiguration>,
    // Distinct from mConfiguration: the original final DisplayAdjustments holds
    // its override Configuration and volatile compatibility reference.
    adjustments: Arc<crate::native_display_adjustments::DisplayAdjustments>,
    assets: SystemResourceAssets,
    xml_blocks: Mutex<XmlBlockCache>,
    color_cache: ThemedResourceCache<Vec<(u32, bool)>, WeakColorStateList>,
    drawable_cache: ThemedResourceCache<Vec<(u32, bool)>, WeakDrawableFactory>,
    color_drawable_cache: ThemedResourceCache<Vec<(u32, bool)>, WeakDrawableFactory>,
    #[cfg(target_os = "android")]
    animator_cache: Arc<crate::native_value_animator::animator_inflater::AnimatorCache>,
    #[cfg(target_os = "android")]
    state_list_animator_cache: Arc<crate::native_value_animator::animator_inflater::StateListAnimatorCache>,
    preloading: AtomicBool,
}

// Resources.sSync/mSystem, distinct from AssetManager.sSystem and LocaleList's default lock.
static SYSTEM: Mutex<Option<Arc<SystemResources>>> = Mutex::new(None);
// ResourcesImpl.sSync/sPreloaded, not Resources.sSync/mSystem above.
#[cfg(target_os = "android")]
static PRELOAD_SYNC: Mutex<bool> = Mutex::new(false);

/// Copies Resources.getConfiguration from the same live Resources reference.
/// # Safety
/// Null denotes system Resources; otherwise `handle` is a borrowed Resources owner handle.
pub unsafe fn reference_configuration(handle: *const c_void)
    -> Result<crate::native_configuration::Configuration, native_resources_read_abi::ResourceReadError> {
    reference_configuration_object(handle).map(|configuration| configuration.snapshot())
}

/// Resources.getConfiguration's same current ResourcesImpl Configuration object.
/// Retaining this reference does not copy its fields or retarget it when Resources.setImpl
/// replaces the current Impl. Later calls read that new Impl at their own getter point.
/// # Safety
/// Null is system Resources; otherwise the handle retains this owner's Resources object.
pub unsafe fn reference_configuration_object(handle: *const c_void)
    -> Result<crate::native_configuration::ConfigurationReference,
        native_resources_read_abi::ResourceReadError> {
    if handle.is_null() {
        ensure_system().map(|resources| resources.access.lock().unwrap().runtime.clone())
            .map_err(resource_read_error)
    } else { Ok(package_resources::resource_reference(handle).configuration_object()) }
}

/// Returns the configuration of the current ResourcesImpl to Framework callers.
pub(crate) fn configuration_for_resources(resources: &native_system_resources_client::Resources)
    -> Result<crate::native_configuration::ConfigurationReference, CallbackFailure> {
    // Resources supplies and retains the same handle as its SDK getter.
    unsafe { reference_configuration_object(resources.borrowed_handle()) }
        .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)
}

/// Resources.getConfiguration returns this same original object, not its fields.
/// # Safety
/// The SDK caller retains this original Resources through the call; null is its
/// system sentinel. Output is writable, uninitialized storage for one SDK lease.
// API: M:android.content.res.Resources#getConfiguration()
#[no_mangle]
pub unsafe extern "C" fn native_resources_get_configuration_sdk(handle: *const c_void,
    output: *mut crate::native_configuration::ConfigurationSdkReference) -> *mut c_void {
    match reference_configuration_object(handle) {
        Ok(configuration) => { output.write(configuration.sdk_reference()); std::ptr::null_mut() }
        Err(error) => error.into_callback_failure().into_owned_handle(),
    }
}

/// The reached public Resources.updateConfiguration(config, null) consumer,
/// retaining the passed Configuration object through its original copy/read point.
/// # Safety
/// handle is this same resident Resources sentinel/SDK handle; configuration is
/// null or a borrowed same-version public Configuration SDK lease throughout.
// API: M:android.content.res.Resources#updateConfiguration(android.content.res.Configuration,android.util.DisplayMetrics)
#[no_mangle]
pub unsafe extern "C" fn native_resources_update_configuration_with_null_metrics(
    handle: *const c_void, configuration: *const crate::native_configuration::ConfigurationSdkReference)
    -> *mut c_void {
    native_resources_update_configuration_with_metrics(handle, configuration, std::ptr::null())
}

/// Original Resources.updateConfiguration(config, metrics) on this same ResourcesImpl.
/// # Safety
/// handle is this same resident Resources sentinel/SDK handle; configuration and metrics
/// are null or live same-version public SDK references through synchronous completion.
// API: M:android.content.res.Resources#updateConfiguration(android.content.res.Configuration,android.util.DisplayMetrics)
#[no_mangle]
pub unsafe extern "C" fn native_resources_update_configuration_with_metrics(
    handle: *const c_void, configuration: *const crate::native_configuration::ConfigurationSdkReference,
    metrics: *const native_display_metrics_object_client::DisplayMetrics)
    -> *mut c_void {
    let result = (|| {
        let configuration = if configuration.is_null() { None } else {
            Some(crate::native_configuration::ConfigurationReference::adopt_sdk_reference(&*configuration)?)
        };
        let metrics = metrics.as_ref().map(crate::native_display_metrics::snapshot_sdk);
        if handle.is_null() {
            ensure_system()?
                .update_configuration_owned(configuration.as_ref(), metrics.as_ref())
        } else {
            package_resources::update_same_impl_owned(handle, configuration.as_ref(), metrics.as_ref())
        }
    })();
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// Original Resources.getCompatibilityInfo().supportsScreen() on this same ResourcesImpl.
/// # Safety
/// handle is null (system) or a live same-owner Resources handle; output is writable.
// API: M:android.content.res.Resources#getCompatibilityInfo(), M:android.content.res.CompatibilityInfo#supportsScreen()
#[no_mangle]
pub unsafe extern "C" fn native_resources_compatibility_supports_screen(
    handle: *const c_void, output: *mut bool) -> *mut c_void {
    let result = (|| {
        let supports = if handle.is_null() {
            ensure_system()?.adjustments.compatibility_override()
                .map_or(true, |compatibility| compatibility.supports_screen())
        } else {
            package_resources::resource_reference(handle)
                .compatibility()
                .map_or(true, |compatibility| compatibility.supports_screen())
        };
        output.write(supports);
        Ok::<_, native_handler_runtime::CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

/// Copies the actual ResourcesImpl.mMetrics at this getter's original read point.
/// This is not derived from configuration.densityDpi: compatibility and noncompat
/// metrics remain the same fields supplied by ResourcesManager/DisplayAdjustments.
/// # Safety
/// Null denotes system Resources; otherwise handle is its retained original SDK
/// Resources reference, not a ResourcesImpl pointer or an AssetManager handle.
pub unsafe fn reference_display_metrics(handle: *const c_void)
    -> Result<DisplayMetrics, native_resources_read_abi::ResourceReadError> {
    if handle.is_null() {
        ensure_system().map(|resources| resources.access.lock().unwrap().metrics.snapshot())
            .map_err(resource_read_error)
    } else {
        let resources = package_resources::resource_reference(handle);
        let implementation = resources.color_implementation();
        let metrics = implementation.access.lock().unwrap().configuration.metrics.snapshot();
        Ok(metrics)
    }
}

/// Original current-Impl DisplayMetrics object, independently retained from Resources/Impl.
/// # Safety
/// Null denotes mSystem; otherwise this owner's Resources handle remains live during the call.
unsafe fn reference_display_metrics_object(handle: *const c_void)
    -> Result<crate::native_display_metrics::DisplayMetricsObject,
        native_resources_read_abi::ResourceReadError> {
    if handle.is_null() {
        ensure_system().map(|resources| resources.access.lock().unwrap().metrics.clone())
            .map_err(resource_read_error)
    } else {
        let implementation = package_resources::resource_reference(handle).color_implementation();
        let metrics = implementation.access.lock().unwrap().configuration.metrics.clone();
        Ok(metrics)
    }
}

/// Gets the current original metrics object for a same-framework Resources consumer.
#[cfg(target_os = "android")]
pub fn display_metrics_for_resources(resources: &native_system_resources_client::Resources)
    -> Result<crate::native_display_metrics::DisplayMetricsObject, native_resources_read_abi::ResourceReadError> {
    // The Resources lease keeps its handle live across the same-owner lookup.
    unsafe { reference_display_metrics_object(resources.borrowed_handle()) }
}

/// Original Resources.getValue on the current Impl, writing the caller's SAME
/// reusable TypedValue under the original AssetManager monitor. The caller must
/// not hold its output field loan over this resource/StringBlock operation.
/// # Safety
/// Null denotes mSystem; otherwise handle is this owner's retained Resources
/// reference, kept alive for the complete synchronous operation and failure.
#[cfg(target_os = "android")]
pub unsafe fn reference_get_value(handle: *const c_void, id: u32, resolve_refs: bool,
    output: &Mutex<crate::native_typed_value_owner::TypedValue>)
    -> Result<(), CallbackFailure> {
    let assets = package_resources::source(handle)?;
    rich_text::get_value(&assets, id, resolve_refs, output)
}

/// Original Resources.getDisplayMetrics object, not the snapshot used by internal calculations.
/// # Safety
/// Retained original Resources handle (null mSystem sentinel) and writable uninitialized output.
// API: M:android.content.res.Resources#getDisplayMetrics()
#[no_mangle]
pub unsafe extern "C" fn native_resources_get_display_metrics_sdk(handle: *const c_void,
    output: *mut native_display_metrics_object_client::DisplayMetrics) -> *mut c_void {
    match reference_display_metrics_object(handle) {
        Ok(metrics) => { output.write(metrics.sdk_reference()); std::ptr::null_mut() }
        Err(failure) => failure.into_callback_failure().into_owned_handle(),
    }
}

/// Reads Resources.getDisplayAdjustments().getCompatibilityInfo from its current Impl.
/// None denotes the original immutable DEFAULT reference, not a guessed application policy.
/// # Safety
/// Null is the original system sentinel; otherwise the caller retains this owner's Resources.
pub unsafe fn reference_compatibility(handle: *const c_void)
    -> Result<Option<CompatibilityInfo>, native_handler_runtime::CallbackFailure> {
    if handle.is_null() {
        let resources = ensure_system()?;
        let compatibility = resources.adjustments.compatibility_override();
        Ok(compatibility)
    } else {
        Ok(package_resources::resource_reference(handle).compatibility())
    }
}

/// Reads Resources.getLoaders through a separately read current Impl/AssetManager reference.
/// # Safety
/// The same Resources lease remains live; this never accepts a ResourcesImpl pointer.
pub unsafe fn reference_loaders(handle: *const c_void)
    -> Result<native_framework_resources::AssetManagerLoaders, native_handler_runtime::CallbackFailure> {
    let assets = if handle.is_null() {
        let resources = ensure_system()?;
        native_framework_resources::ResourceAssets::from(resources.assets.clone())
    } else { package_resources::resource_reference(handle).assets() };
    Ok(assets.loaders())
}

// Original Resources.AssetManagerUpdateHandler, lazily created only for a Resources
// which was not associated with the original ResourcesManager UpdateHandler.
struct AssetManagerUpdateHandler {
    // Original inner-class Resources identity. This resident inward edge is weak;
    // any future outward loader callback must root the same Resources independently.
    _resources: CallbackResources,
}
enum CallbackResources {
    System { _owner: std::sync::Weak<SystemResources> },
    Package { _owner: std::sync::Weak<package_resources::PackageResource> },
}

/// Resources.addLoaders over the current real no-loader list: retain mUpdateLock,
/// checkCallbacksRegistered and the current Impl/assets read before its size early return.
/// # Safety
/// `handle` is this Resources owner's retained original reference on the calling owner;
/// `loaders` is the actual getLoaders result, not a substitute for positive loader objects.
pub unsafe fn reference_add_loaders(handle: *const c_void,
    loaders: native_framework_resources::AssetManagerLoaders)
    -> Result<(), native_handler_runtime::CallbackFailure> {
    fn empty_add(callbacks: &Mutex<Option<Arc<dyn std::any::Any + Send + Sync>>>,
        assets: impl FnOnce() -> native_framework_resources::ResourceAssets,
        owner: impl FnOnce() -> CallbackResources,
        input: native_framework_resources::AssetManagerLoaders) {
        {
            let mut slot = callbacks.lock().unwrap();
            if slot.is_none() {
                *slot = Some(Arc::new(AssetManagerUpdateHandler { _resources: owner() }));
            }
        }
        // Actual null mLoaders maps to the original empty List; argument and current
        // receiver lists are separate reads. No positive loader has this enum value.
        match (assets().loaders(), input) {
            (native_framework_resources::AssetManagerLoaders::None,
             native_framework_resources::AssetManagerLoaders::None) => {}
        }
        // Original loaderSet.size()==newLoaders.size(); no onLoadersChanged callback.
    }
    if handle.is_null() {
        let resources = ensure_system()?;
        let _update = resources.update_lock.enter();
        empty_add(&resources.update_callbacks, || resources.assets.clone().into(),
            || CallbackResources::System { _owner: Arc::downgrade(&resources) }, loaders);
    } else {
        let resources = package_resources::resource_reference(handle);
        let _update = resources.update_lock.enter();
        empty_add(&resources.update_callbacks, || resources.assets(),
            || CallbackResources::Package { _owner: Arc::downgrade(&resources) }, loaders);
    }
    Ok(())
}

/// Original Resources.getSizeConfigurations -> current Impl -> same AssetManager query.
/// Configuration() starts unset; only the five original JNI fields are populated.
/// # Safety
/// `handle` is null for system Resources or its live original Resources reference.
pub unsafe fn reference_size_configurations(handle: *const c_void)
    -> Result<Option<Vec<crate::native_configuration::Configuration>>, native_handler_runtime::CallbackFailure> {
    let assets: native_framework_resources::ResourceAssets = if handle.is_null() {
        let resources = ensure_system()?;
        resources.assets.clone().into()
    } else { package_resources::resource_reference(handle).assets() };
    let configurations = assets.size_configurations()
        .map_err(native_handler_runtime::CallbackFailure::new)?;
    Ok(configurations.map(|configurations| configurations.into_iter().map(|fields| {
        crate::native_configuration::Configuration {
            smallest_screen_width_dp: fields[0], screen_width_dp: fields[1],
            screen_height_dp: fields[2], screen_layout: fields[3], ui_mode: fields[4],
            ..Default::default()
        }
    }).collect()))
}

/// Resources.getResourceName in its original owner, retaining the actual NotFound Throwable.
/// # Safety
/// `handle` is null or a live borrowed Resources reference, never an AssetManager pointer.
pub unsafe fn reference_resource_name(handle: *const c_void, id: u32)
    -> Result<String, native_resources_read_abi::ResourceReadError> {
    let result = if handle.is_null() {
        ensure_system().map_err(original_resource_error)
            .and_then(|resources| native_framework_resources::ResourceAssets::from(
                resources.assets.clone()).resource_name(id))
    } else { package_resources::resource_reference(handle).assets().resource_name(id) };
    result.map_err(|cause| {
        let mut error = None;
        package_resources::read_failure(cause, &native_resources_read_abi::ReadFailure::receiver(&mut error));
        error.expect("Resources supplied its original read failure")
    })
}

/// Original Resources.getResourcePackageName, selecting this Resources' current
/// Impl at this call, not reusing a previous type/entry-name read's assets.
/// # Safety
/// `handle` is null or a borrowed live Resources handle retained through this read.
pub unsafe fn reference_resource_package_name(handle: *const c_void, id: u32)
    -> Result<Vec<u16>, native_resources_read_abi::ResourceReadError> {
    reference_resource_name_component(handle, |assets| assets.resource_package_name(id))
}

/// Original Resources.getResourceTypeName on this same Resources' current Impl.
/// # Safety
/// `handle` is null or a borrowed live Resources handle retained through this read.
pub unsafe fn reference_resource_type_name(handle: *const c_void, id: u32)
    -> Result<Vec<u16>, native_resources_read_abi::ResourceReadError> {
    reference_resource_name_component(handle, |assets| assets.resource_type_name(id))
}

/// Original Resources.getResourceEntryName; the returned value preserves UTF-16.
/// # Safety
/// `handle` is null or a borrowed live Resources handle retained through this read.
pub unsafe fn reference_resource_entry_name(handle: *const c_void, id: u32)
    -> Result<Vec<u16>, native_resources_read_abi::ResourceReadError> {
    reference_resource_name_component(handle, |assets| assets.resource_entry_name(id))
}

unsafe fn reference_resource_name_component(handle: *const c_void,
    read: impl FnOnce(native_framework_resources::ResourceAssets)
        -> Result<Vec<u16>, PackageResourcesError>)
    -> Result<Vec<u16>, native_resources_read_abi::ResourceReadError> {
    let assets = if handle.is_null() {
        ensure_system().map_err(original_resource_error)
            .map(|resources| native_framework_resources::ResourceAssets::from(resources.assets.clone()))
    } else { Ok(package_resources::resource_reference(handle).assets()) };
    assets.and_then(read).map_err(|cause| {
        let mut error = None;
        package_resources::read_failure(cause, &native_resources_read_abi::ReadFailure::receiver(&mut error));
        error.expect("Resources supplied its original read failure")
    })
}

fn construct() -> Result<SystemResources, CallbackFailure> {
    // Resources() creates default metrics/config before evaluating AssetManager.getSystem().
    let metrics = DisplayMetrics::default();
    let configuration = crate::native_configuration::Configuration::default();
    #[cfg(target_os = "android")]
    let assets = crate::native_system_assets::framework_assets().map_err(native_configuration_failure)?;
    #[cfg(not(target_os = "android"))]
    let assets = crate::native_system_assets_client::system_assets().map_err(native_configuration_failure)?;
    let version = native_build_version::version().map_err(native_configuration_failure)?;
    let access = ResourceConfiguration {
        metrics: crate::native_display_metrics::DisplayMetricsObject::new(DisplayMetrics::default()),
        runtime: crate::native_configuration::ConfigurationReference::from_value(
            crate::native_configuration::Configuration::defaults()),
        resources_sdk_int: version.sdk_int.wrapping_add(version.active_codenames.len() as i32),
    };
    #[cfg(native_framework_libcore)]
    let assets = SystemResourceAssets::from_framework(
        assets,
        crate::native_system_assets::java_monitor().map_err(native_configuration_failure)?,
        crate::native_system_assets::text_value().map_err(native_configuration_failure)?,
    );
    // SAFETY: These standalone readers borrow the same original manager
    // and stay loaded for the complete ResourcesImpl lifetime.
    #[cfg(not(native_framework_libcore))]
    let assets = unsafe {
        SystemResourceAssets::from_owner(
            assets,
            read_density_dpi,
            native_system_assets_with_manager,
            native_system_resources_open_xml,
            system_color_resources::native_system_resources_load_color,
            system_color_resources::load_color_value,
            native_system_resources_apply_dimension,
            system_drawable_resources::load_drawable_value,
            #[cfg(target_os = "android")]
            Some(crate::native_system_assets::java_monitor().map_err(native_configuration_failure)?),
            #[cfg(not(target_os = "android"))]
            None,
            #[cfg(target_os = "android")]
            Some(crate::native_system_assets::text_value().map_err(native_configuration_failure)?),
            #[cfg(not(target_os = "android"))]
            None,
        )
    };
    let resources = SystemResources {
        update_lock: native_monitor_client::Monitor::new(),
        update_callbacks: Mutex::new(None),
        themes: resource_theme::ThemeReferences::default(),
        access: Mutex::new(access),
        adjustments: Arc::new(crate::native_display_adjustments::DisplayAdjustments::new(None)),
        assets,
        xml_blocks: Mutex::new(XmlBlockCache::default()),
        color_cache: ThemedResourceCache::default(),
        drawable_cache: ThemedResourceCache::default(),
        color_drawable_cache: ThemedResourceCache::default(),
        #[cfg(target_os = "android")]
        animator_cache: Arc::new(Default::default()),
        #[cfg(target_os = "android")]
        state_list_animator_cache: Arc::new(Default::default()),
        preloading: AtomicBool::new(false),
    };
    // Undefined activity type cannot reach the process-specific WindowConfiguration rule.
    resources.update_configuration(Some(&configuration), Some(&metrics), false)?;
    Ok(resources)
}

impl SystemResources {
    fn update_configuration(
        &self, configuration: Option<&crate::native_configuration::Configuration>,
        metrics: Option<&DisplayMetrics>, is_system: bool,
    ) -> Result<(), CallbackFailure> {
        self.update_configuration_with_compatibility(configuration, metrics, is_system, None)
    }

    fn update_configuration_with_compatibility(&self,
        configuration: Option<&crate::native_configuration::Configuration>,
        metrics: Option<&DisplayMetrics>, is_system: bool,
        compatibility: Option<&CompatibilityInfo>,
    ) -> Result<(), CallbackFailure> {
        self.update_configuration_with_adapter(configuration, metrics, is_system, compatibility,
            ResourceConfiguration::update)
    }

    fn update_configuration_owned(&self, configuration: Option<&crate::native_configuration::ConfigurationReference>,
        metrics: Option<&DisplayMetrics>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.update_configuration_with_adapter(configuration, metrics, false, None,
            |access, configuration, metrics, _, compatibility|
                access.update_owned_reference(configuration, metrics, compatibility))
    }

    fn update_configuration_with_adapter<C>(&self,
        configuration: C, metrics: Option<&DisplayMetrics>,
        is_system: bool, compatibility: Option<&CompatibilityInfo>,
        update: impl FnOnce(&mut ResourceConfiguration, C,
            Option<&DisplayMetrics>, bool, Option<&CompatibilityInfo>) -> Result<u32, CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let _trace =
            system_drawable_resources::ResourceTrace::begin("ResourcesImpl#updateConfiguration")
                .map_err(native_configuration_failure)?;
        let mut access = self.access.lock().unwrap();
        if let Some(compatibility) = compatibility {
            self.adjustments.set_compatibility_info(Some(compatibility));
        }
        let compatibility = self.adjustments.compatibility_override();
        let config_changes = update(&mut access, configuration, metrics, is_system,
            compatibility.as_ref())?;
        // The reached constructor/preload/system-Context paths retain fontScale=1.
        crate::native_system_assets_client::configure(&access.asset_configuration()?)
            .map_err(native_configuration_failure)?;
        self.drawable_cache
            .on_configuration_change(config_changes, system_drawable_resources::invalid);
        self.color_drawable_cache
            .on_configuration_change(config_changes, system_drawable_resources::invalid);
        self.color_cache
            .on_configuration_change(config_changes, system_color_resources::invalid);
        #[cfg(target_os = "android")]
        self.animator_cache.on_configuration_change(config_changes,
            system_drawable_resources::animator_cache_invalid);
        #[cfg(target_os = "android")]
        self.state_list_animator_cache.on_configuration_change(config_changes,
            system_drawable_resources::state_list_animator_cache_invalid);
        self.xml_blocks.lock().unwrap().flush();
        // No reached plural-rule instance exists yet.
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn start_preloading(&self) -> Result<(), CallbackFailure> {
        let mut preloaded = PRELOAD_SYNC.lock().unwrap();
        if *preloaded {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Resources already preloaded".to_utf16_vec())));
        }
        *preloaded = true;
        self.preloading
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let device_density = DisplayMetrics::default().density_dpi;
        // startPreloading sets the original mutable configuration's density, then calls
        // updateConfiguration(null, null, null). Existing descriptors read this same owner.
        self.access.lock().unwrap().runtime.with_fields_mut(|configuration|
            configuration.density_dpi = device_density);
        self.update_configuration(None, None, false)
    }

    #[cfg(target_os = "android")]
    fn finish_preloading(&self) {
        if self.preloading.load(std::sync::atomic::Ordering::Relaxed) {
            self.preloading
                .store(false, std::sync::atomic::Ordering::Relaxed);
            self.xml_blocks.lock().unwrap().flush();
        }
    }
}

/// Copies the full current system Resources Configuration inside this original owner.
/// Retains the same LocaleList value exactly as the former synchronous wire receiver did.
pub fn configuration() -> Result<crate::native_configuration::Configuration, String> {
    // The callers retain an already-bound System Context/Resources, exactly as
    // ResourcesImpl.getConfiguration. Construction belongs to that earlier issuer,
    // not to a repeated getter. This is not the public SDK getSystem entry.
    let resources = SYSTEM.lock().map_err(|_| "Resources system lock poisoned".to_owned())?
        .as_ref().expect("configuration read without its issued Resources owner").clone();
    let configuration = resources.access.lock().unwrap().runtime.snapshot();
    // Keep the original snapshot and its LocaleList alive across the same wire copy.
    let wire = crate::native_configuration::wire::ConfigurationWire::borrow(&configuration);
    Ok(unsafe { wire.copy_value() })
}

/// Borrows the already-published ResourcesImpl's same AssetManager source.
/// These same-platform service getters run after their original System Context was
/// created. First issuance remains `system_source` and propagates construction CF.
pub fn published_assets() -> SystemResourceAssets {
    SYSTEM.lock().unwrap().as_ref()
        .expect("resource getter without its issued System Resources").assets.clone()
}

/// Applies real manager inputs to the same Resources.getSystem owner retained by system Context.
pub fn update_system_configuration(
    configuration: &crate::native_configuration::Configuration,
    metrics: &native_display_metrics_value::DisplayMetrics,
) -> Result<(), CallbackFailure> {
    ensure_system()?.update_configuration(Some(configuration), Some(metrics), true)
}

/// Resources.updateSystemConfiguration: do not construct mSystem if still null.
pub fn update_system_configuration_if_initialized(
    configuration: &crate::native_configuration::Configuration,
    metrics: &native_display_metrics_value::DisplayMetrics,
) -> Result<(), CallbackFailure> {
    update_configuration_if_initialized_with_compatibility(configuration, metrics, None)
}

/// Original nullable compat update; no construction when Resources.mSystem is null.
pub fn update_configuration_if_initialized_with_compatibility(
    configuration: &crate::native_configuration::Configuration, metrics: &DisplayMetrics,
    compatibility: Option<&CompatibilityInfo>,
) -> Result<(), CallbackFailure> {
    let resources = SYSTEM.lock().map_err(|_| native_configuration_failure(
        "Resources.mSystem lock poisoned".to_owned()))?.as_ref().cloned();
    let Some(resources) = resources else { return Ok(()); };
    resources.update_configuration_with_compatibility(
        Some(configuration), Some(metrics), true, compatibility)
}

/// Starts original preloading on the same Zygote thread.
#[cfg(target_os = "android")]
#[cfg_attr(not(native_framework_libcore), allow(dead_code))] // Standalone Resources rlib has no Zygote consumer.
pub(crate) fn start_preloading() -> Result<(), CallbackFailure> {
    ensure_system()?.start_preloading()
}

/// Clears preloading and flushes XML blocks after a successful preload.
#[cfg(target_os = "android")]
#[cfg_attr(not(native_framework_libcore), allow(dead_code))]
pub(crate) fn finish_preloading() -> Result<(), CallbackFailure> {
    ensure_system()?.finish_preloading();
    Ok(())
}

#[cfg(target_os = "android")]
#[cfg_attr(not(native_framework_libcore), allow(dead_code))]
pub(crate) fn system_source() -> Result<SystemResourceAssets, CallbackFailure> {
    let resources = ensure_system()?;
    #[cfg(native_framework_libcore)]
    return Ok(resources.assets.lookup_source());
    #[cfg(not(native_framework_libcore))]
    resources.assets
        .with_native_source(|source| unsafe { SystemResourceAssets::from_native_source(source) })
        .map_err(package_resources::resource_failure)?
        .map_err(package_resources::resource_failure)
}

/// Borrows this ResourcesImpl source outside the Resources/AssetManager locks.
/// # Safety
/// Callback/context and output remain live synchronously; the callback cannot unwind
/// or retain the descriptor pointer. It may retain the same native source object.
#[cfg(not(native_framework_libcore))]
#[cfg(not(target_os = "android"))]
#[no_mangle]
pub unsafe extern "C" fn native_system_resources_with_source(
    callback: unsafe extern "C" fn(*mut c_void,
        *const native_framework_resources::SystemResourceSource) -> bool,
    context: *mut c_void, output: *mut bool,
) -> *mut c_void {
    let result = ensure_system().and_then(|resources| resources.assets
        .with_native_source(|source| callback(context, source)).map_err(package_resources::resource_failure));
    match result {
        Ok(success) => { *output = success; std::ptr::null_mut() }
        Err(cause) => cause.into_owned_handle(),
    }
}

pub(crate) fn apply_system_dimension(unit: u32, value: f32) -> Result<f32, CallbackFailure> {
    let resources = ensure_system()?;
    let metrics = resources.access.lock().unwrap().metrics.clone();
    Ok(typed_value::apply_dimension(unit, value, &metrics))
}

// API: M:android.util.TypedValue#applyDimension(int,float,android.util.DisplayMetrics)
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn native_system_resources_apply_dimension(
    unit: u32, value: f32, output: *mut f32,
) -> *mut c_void {
    if output.is_null() {
        return native_configuration_failure("dimension output is null".to_owned()).into_owned_handle();
    }
    match apply_system_dimension(unit, value) {
        Ok(result) => {
            *output = result;
            std::ptr::null_mut()
        }
        Err(cause) => cause.into_owned_handle(),
    }
}

// A descriptor can only be obtained after construction succeeded. Drawable.resolveDensity
// reads this same final DisplayMetrics object, not a rebuilt Configuration/Locale projection.
pub(crate) fn system_density_dpi() -> i32 {
    let resources = SYSTEM.lock().unwrap().as_ref()
        .expect("live Resources descriptor without its owner").clone();
    let access = resources.access.lock().unwrap();
    let density = access.metrics.fields().density_dpi;
    density
}

// API: F:android.util.DisplayMetrics#densityDpi
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn read_density_dpi() -> i32 {
    system_density_dpi()
}

fn ensure_system() -> Result<Arc<SystemResources>, CallbackFailure> {
    let mut system = SYSTEM
        .lock()
        .map_err(|_| native_configuration_failure("Resources system lock poisoned".to_owned()))?;
    if let Some(resources) = system.as_ref() {
        return Ok(Arc::clone(resources));
    }
    let resources = Arc::new(construct()?);
    *system = Some(Arc::clone(&resources));
    Ok(resources)
}


/// An SDK strong lease to Resources.getSystem's actual singleton object. This is
/// produced in the platform owner, not a second SDK/System resource cache.
#[cfg(target_os = "android")]
pub fn system_reference() -> Result<native_application_abi::Reference,
    native_resources_read_abi::ResourceReadError> {
    ensure_system().map(|resources| unsafe { native_application_abi::Reference::from_class_parts(
        Arc::into_raw(resources).cast(),
        retain_system_resources_reference,
        release_system_resources_reference, native_application_abi::ReferenceClass::SYSTEM_RESOURCES) }).map_err(resource_read_error)
}

/// The original system Resources and its null read-handle sentinel.
#[cfg(target_os = "android")]
pub fn system_sdk_view() -> Result<native_resources_read_abi::ResourcesSdkView,
    native_resources_read_abi::ResourceReadError> {
    let object = system_reference()?;
    Ok(native_resources_read_abi::ResourcesSdkView::from_reference(object).unwrap_or_else(|_| {
        unreachable!("System Resources issues its own checked owner class")
    }))
}

/// Retains a live read handle for a platform API accepting the original Resources.
#[cfg(native_framework_libcore)]
pub(crate) unsafe fn resources_from_handle(handle: *const c_void)
    -> native_system_resources_client::Resources {
    use native_system_resources_client::Resources;
    if handle.is_null() {
        return Resources::system();
    }
    Resources::from_package(package_resources::resource_reference(handle).into_sdk_resources())
}

// API: M:android.content.res.Resources#getSystem()
#[cfg(target_os = "android")]
unsafe extern "C" fn retain_system_resources_reference(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<SystemResources>());
}

// API: M:android.content.res.Resources#getSystem()
#[cfg(target_os = "android")]
unsafe extern "C" fn release_system_resources_reference(value: *const c_void) {
    drop(Arc::from_raw(value.cast::<SystemResources>()));
}

unsafe fn report_error(error: *mut c_char, capacity: usize, cause: &str) {
    if error.is_null() || capacity == 0 {
        return;
    }
    let count = cause.len().min(capacity - 1);
    std::ptr::copy_nonoverlapping(cause.as_ptr(), error.cast::<u8>(), count);
    *error.add(count) = 0;
}

extern "C" {
    #[cfg(not(native_framework_libcore))]
    fn native_system_assets_with_manager(
        callback: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool,
        context: *mut c_void,
        error: *mut c_char,
        capacity: usize,
    ) -> bool;
}

/// Reads using the configured original AssetManager after releasing Resources.sSync.
#[cfg(native_framework_libcore)]
pub fn framework_configuration() -> Result<
    native_framework_resources::FrameworkResources, native_framework_resources::FrameworkConfigError,
> {
    ensure_system().map_err(native_framework_resources::FrameworkConfigError::Original)?;
    native_framework_resources::FrameworkResources::from_system_assets()
}

/// Borrows the configured system manager for original-owner C++ resource queries.
///
/// # Safety
/// Callback is a synchronous reader, must not retain the manager or reenter AssetManager, and
/// must not unwind. Context and writable error buffer must remain live for the call.
#[no_mangle]
pub unsafe extern "C" fn native_system_resources_with_manager(
    callback: unsafe extern "C" fn(*mut c_void, *mut c_void) -> bool,
    context: *mut c_void,
    error: *mut c_char,
    capacity: usize,
    failure: *mut *mut c_void,
) -> bool {
    *failure = ensure_system().err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle);
    if !(*failure).is_null() {
        return false;
    }
    #[cfg(native_framework_libcore)]
    return crate::native_system_assets::with_configured_manager(callback, context, error, capacity);
    #[cfg(not(native_framework_libcore))]
    native_system_assets_with_manager(callback, context, error, capacity)
}

fn system_xml_parser(cookie: i32, path: &str, resource_id: u32)
    -> Result<native_framework_resources::XmlParserHandle, PackageResourcesError> {
    let resources = ensure_system().map_err(original_resource_error)?;
    let parser = resources.xml_blocks.lock()
        .map_err(|_| PackageResourcesError::Stale("Resources XML cache lock poisoned".to_owned()))?
        .load(cookie, path, resource_id, || resources.assets.open_xml_block(cookie, path))?;
    Ok(parser)
}

#[cfg(native_framework_libcore)]
pub(crate) fn open_system_xml_parser(cookie: i32, path: &str, resource_id: u32)
    -> Result<native_framework_resources::XmlParserHandle, PackageResourcesError> {
    if path.as_bytes().contains(&0) {
        return Err(PackageResourcesError::InvalidFacts(
            "resource XML path contains NUL".to_owned()));
    }
    system_xml_parser(cookie, path, resource_id).map_err(|cause| match cause {
        PackageResourcesError::Original { failure, .. } =>
            native_framework_resources::original_system_failure(failure),
        PackageResourcesError::XmlFileNotFound(ref file) if file.message.is_empty() =>
            PackageResourcesError::Bridge("system XML file open failure omitted its message".to_owned()),
        PackageResourcesError::XmlFileNotFound(_) => cause,
        cause => {
            let diagnostic = cause.to_string();
            // These non-Throwable diagnostics were read through the original 512-byte slot.
            let bytes = &diagnostic.as_bytes()[..diagnostic.len().min(511)];
            let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
            PackageResourcesError::Bridge(
                std::str::from_utf8(&bytes[..end])
                    .unwrap_or("native package resource bridge failed without diagnostic").to_owned())
        }
    })
}

/// Opens XML through the system ResourcesImpl's cache after releasing Resources.sSync.
///
/// # Safety
/// Path must be a NUL-terminated UTF-8 string, error must span capacity writable bytes, and
/// the failure callback/context must remain valid for a synchronous borrowed UTF-8 message and
/// adopt the transferred stack capture exactly once.
/// The returned native parser must be adopted or destroyed exactly once by the receiver.
#[cfg(not(native_framework_libcore))]
unsafe extern "C" fn native_system_resources_open_xml(
    cookie: i32,
    path: *const c_char,
    resource_id: u32,
    error: *mut c_char,
    capacity: usize,
    failure_kind: *mut i32,
    failure_context: *mut c_void,
    report_file_message: unsafe extern "C" fn(*mut c_void, *const u8, usize, *mut c_void),
    failure: *mut *mut c_void,
) -> *mut c_void {
    *failure = std::ptr::null_mut();
    if !failure_kind.is_null() { *failure_kind = 0; }
    let load = || -> Result<*mut c_void, PackageResourcesError> {
        if path.is_null() {
            return Err(PackageResourcesError::Bridge("resource XML path is null".to_owned()));
        }
        let path = CStr::from_ptr(path)
            .to_str()
            .map_err(|_| PackageResourcesError::Bridge("resource XML path is not UTF-8".to_owned()))?;
        system_xml_parser(cookie, path, resource_id).map(|parser| parser.into_native_handle())
    };
    match load() {
        Ok(parser) => parser,
        Err(mut cause) => {
            if let PackageResourcesError::Original { failure: original, .. } = cause {
                *failure = original.into_owned_handle();
            } else if let PackageResourcesError::XmlFileNotFound(file) = &mut cause {
                if !failure_kind.is_null() { *failure_kind = 1; }
                let trace = file.take_trace();
                report_file_message(failure_context, file.message.as_ptr(), file.message.len(), trace);
                report_error(error, capacity, &file.message);
            } else {
                report_error(error, capacity, &cause.to_string());
            }
            std::ptr::null_mut()
        }
    }
}
