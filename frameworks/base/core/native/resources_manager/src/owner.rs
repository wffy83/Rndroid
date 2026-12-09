// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ResourcesManager.java
// Copyright (C) 2013 The Android Open Source Project

//! Shared ResourcesManager state, APK weak cache and system Context input query.
//! Resources/ResourcesImpl references remain distinct. Base-token null overrides are supported;
//! Per-Impl compatibility and global dispatch stay under their original locks; pending app-info
//! changes and unsupported resource-construction shapes remain separate unfinished paths.

#[cfg(not(native_framework_libcore))]
extern crate self as native_resources_manager;

#[cfg(target_os = "android")]
mod apk_assets;
#[cfg(target_os = "android")]
#[cfg(not(native_framework_libcore))]
pub use apk_assets::{load_apk, ApkLoadFailure};
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(native_framework_libcore)]
use crate::native_system_resources::DisplayResources;
#[cfg(all(target_os = "android", not(native_framework_libcore)))]
use native_display_client::Resources as DisplayResources;
#[cfg(native_framework_libcore)]
use crate::native_display_metrics_value;
#[cfg(target_os = "android")]
mod resource_impls;
#[cfg(target_os = "android")]
mod token_resources;
#[cfg(target_os = "android")]
mod configuration_update;
#[cfg(target_os = "android")]
pub use configuration_update::{apply_configuration_to_resources_with_compatibility,apply_configuration_to_resources_from_fields};
#[cfg(target_os = "android")]
pub use token_resources::update_resources_for_activity;
#[cfg(native_framework_libcore)]
pub(crate) use token_resources::is_same_resources_override_config;
#[cfg(target_os = "android")]
pub use token_resources::create_base_token_resources;
#[cfg(target_os = "android")]
pub use resource_impls::create_configuration_resources;
#[cfg(target_os = "android")]
pub use resource_impls::create_configuration_resources_with;
#[cfg(target_os = "android")]
pub use resource_impls::create_package_context_resources;
#[cfg(target_os = "android")]
pub use resource_impls::create_display_context_resources;
#[cfg(target_os = "android")]
pub use resource_impls::apply_application_resource_paths;
#[cfg(target_os = "android")]
use crate::native_default_compatibility_info_client::CompatibilityInfo;
#[cfg(target_os = "android")]
use crate::native_configuration::{wire::ConfigurationWire, Configuration};
#[cfg(target_os = "android")]
use native_display_metrics_value::DisplayMetrics;
#[cfg(target_os = "android")]
use std::collections::HashSet;
#[cfg(target_os = "android")]
use std::cell::RefCell;
use parking_lot::ReentrantMutex;

    /// ContextImpl.createConfigurationContext for the original pre-install `android` LoadedApk:
    /// a distinct Resources reference and ResourcesImpl selected by ResourcesManager's override
    /// key, with framework assets, no activity token/display override/loaders, and default compat.
#[cfg(target_os = "android")]
pub fn create_configured_system_resources(user_id: u32,
        override_configuration: &crate::native_configuration::Configuration)
        -> Result<Option<native_system_resources_client::PackageResources>, native_handler_runtime::CallbackFailure> {
        let facts = native_framework_resources::PackageResourcesAssetFacts::new("android".to_owned(), user_id, 0,
            None, Vec::new(), Vec::new(), Vec::new()).map_err(native_handler_runtime::CallbackFailure::new)?;
        create_configured_package_resources(&facts, override_configuration)
    }

    /// ContextImpl.createResources with the same LoadedApk asset inputs and a non-null
    /// override. This uses the shared ResourcesManager key/cache, not a parent Resources alias.
    /// The reached non-activity form has default compatibility, no display override or loaders.
#[cfg(target_os = "android")]
pub fn create_configured_package_resources(facts: &native_framework_resources::PackageResourcesAssetFacts,
        override_configuration: &crate::native_configuration::Configuration)
        -> Result<Option<native_system_resources_client::PackageResources>, native_handler_runtime::CallbackFailure> {
        construct_package_reference(facts, None, Some(override_configuration))
    }

    /// ContextImpl token Resources: actual token and LoadedApk paths, default
    /// compatibility, nullable base override Configuration and no ResourcesLoaders. This creates or
    /// retains Resources, not a client-local configuration or cache.
    /// None preserves createAssetManager's nullable result for the original caller to handle.
#[cfg(target_os = "android")]
pub fn create_base_token_package_resources(facts: &native_framework_resources::PackageResourcesAssetFacts, token: &mut binder::SpIBinder,
        display_id: i32, override_configuration: Option<&crate::native_configuration::Configuration>)
        -> Result<Option<native_system_resources_client::PackageResources>, native_handler_runtime::CallbackFailure> {
        construct_package_reference(facts, Some((token, display_id)), override_configuration)
    }


#[cfg(native_framework_libcore)]
pub(crate) fn get_package_resources(facts: &native_framework_resources::PackageResourcesAssetFacts)
    -> Result<Option<native_system_resources_client::PackageResources>, native_handler_runtime::CallbackFailure> {
    construct_package_reference(facts, None, None)
}

#[cfg(target_os = "android")]
fn construct_package_reference(facts: &native_framework_resources::PackageResourcesAssetFacts,
        token: Option<(&mut binder::SpIBinder, i32)>,
        override_configuration: Option<&crate::native_configuration::Configuration>)
        -> Result<Option<native_system_resources_client::PackageResources>, native_handler_runtime::CallbackFailure> {
    let resource = unsafe {
        match token {
            Some((token, display_id)) => token_resources::create_default_token_resources(
                token, facts, display_id, override_configuration),
            None => resource_impls::get_package_resources(facts, override_configuration),
        }
    }.map_err(|cause| cause.into_failure("construction"))?;
    Ok(resource.map(|resources| resources.into_sdk_resources()))
}

#[cfg(target_os = "android")]
#[derive(Default)]
struct ResourcesManager {
    // Original final mUpdateCallbacks: one inner UpdateHandler per same manager.
    // Positive loader updates are not admitted here; no separate manager state is stored.
    #[cfg(target_os = "android")]
    update_callbacks: std::sync::Arc<UpdateHandler>,
    #[cfg(target_os = "android")]
    resource_impls: std::collections::HashMap<resource_impls::ResourcesKey, resource_impls::WeakImpl>,
    #[cfg(target_os = "android")]
    resource_impl_order: Vec<resource_impls::ResourcesKey>,
    #[cfg(target_os = "android")]
    resource_references: Vec<resource_impls::WeakResource>,
    #[cfg(target_os = "android")]
    token_resources: std::collections::BTreeMap<binder::WpIBinder, token_resources::TokenResources>,
    #[cfg(target_os = "android")]
    configuration: Configuration,
    #[cfg(target_os = "android")]
    compatibility: Option<CompatibilityInfo>,
    #[cfg(target_os = "android")]
    display_id: i32,
    application_owned: HashSet<String>,
}

#[cfg(target_os = "android")]
#[derive(Default)]
struct UpdateHandler;
// ResourcesManager.mLock is a Java monitor: resource construction may reenter it through
// APK loading on the same thread. Keep RefCell borrows shorter than the monitor scope;
// never retain a state borrow across an owner callback.
#[cfg(target_os = "android")]
static INSTANCE: ReentrantMutex<RefCell<Option<ResourcesManager>>> =
    ReentrantMutex::new(RefCell::new(None));

// synchronized(mResourcesManager) in ActivityThread is the instance object's monitor, NOT
// ResourcesManager.mLock (INSTANCE above). Keep these distinct as in API 34.
static OBJECT_MONITOR: ReentrantMutex<()> = ReentrantMutex::new(());

/// Same original ResourcesManager instance monitor for platform Rust callers.
/// Its scope is separate from mLock; no field borrow spans the read closure.
pub fn with_object_monitor<R>(read: impl FnOnce() -> R) -> R {
    let _monitor = OBJECT_MONITOR.lock();
    read()
}

/// Original getAdjustedDisplay delegates to the same Global with the retained
/// Resources argument, after constructing this manager's original instance.
/// The manager lock never spans the display query or resource virtual getters.
#[cfg(target_os = "android")]
pub fn get_adjusted_display(display_id: i32,
    resources: Option<DisplayResources>)
    -> Result<Option<native_display_client::Display>, native_handler_runtime::CallbackFailure> {
    { INSTANCE.lock().borrow_mut().get_or_insert_with(ResourcesManager::default); }
    crate::native_display_manager_global::get_compatible_display(display_id, resources)
}

/// Original applyCompatConfiguration reads the process compatibility value under mLock.
/// Its result selects ConfigurationController's original mCompatConfiguration, not an AT copy.
#[cfg(target_os = "android")]
pub fn apply_compat_configuration(display_density: i32, configuration: &mut Configuration) -> bool {
    let monitor = INSTANCE.lock();
    let compatibility = monitor.borrow().as_ref().and_then(|state| state.compatibility);
    if let Some(compatibility) = compatibility.filter(|value| !value.supports_screen()) {
        compatibility.apply_to_configuration(display_density, configuration);
        true
    } else { false }
}

/// Original applyCompatConfiguration on actual caller fields. Keep mLock, but
/// retire the RefCell read before CompatibilityInfo's shared override query.
#[cfg(target_os="android")]
pub fn apply_compat_configuration_from_fields(display_density:i32,configuration:&dyn crate::native_configuration::ConfigurationFieldAccess)
    ->Result<bool,native_handler_runtime::CallbackFailure>{
    let monitor=INSTANCE.lock();
    let compatibility=monitor.borrow().as_ref().and_then(|state|state.compatibility);
    if let Some(compatibility)=compatibility.filter(|value|!value.supports_screen()){
        compatibility.apply_to_configuration_from_fields(display_density,configuration)?;Ok(true)
    }else{Ok(false)}
}

/// Snapshot of the original mResConfiguration for updateLocaleListFromAppContext.
#[cfg(native_framework_libcore)]
pub(crate) fn configuration() -> Configuration {
    let configuration = {
        let monitor = INSTANCE.lock();
        let mut slot = monitor.borrow_mut();
        slot.get_or_insert_with(ResourcesManager::default).configuration.clone()
    };
    // The former value boundary normalizes an absent locale list.
    unsafe { ConfigurationWire::borrow(&configuration).copy_value() }
}

/// Resource inputs for the original system Context constructor.
#[cfg(native_framework_libcore)]
pub(crate) fn system_context_inputs() -> Result<(Configuration, DisplayMetrics), String> {
    let (configuration, metrics) = resource_inputs_with_override(None, &Configuration::default(), None)
        .map_err(|cause| legacy_diagnostic(&cause))?;
    Ok((unsafe { ConfigurationWire::borrow(&configuration).copy_value() }, metrics))
}

#[cfg(native_framework_libcore)]
pub(crate) use apk_assets::initialize_application_paths;

#[cfg(target_os = "android")]
fn resource_inputs_with_override(
    requested_display: Option<i32>, override_configuration: &Configuration,
    compatibility: Option<&CompatibilityInfo>,
) -> Result<(Configuration, DisplayMetrics), String> {
    let (mut configuration, display_id) = {
        let monitor = INSTANCE.lock();
        let mut instance = monitor.borrow_mut();
        let manager = instance.get_or_insert_with(ResourcesManager::default);
        (manager.configuration.clone(), requested_display.unwrap_or(manager.display_id))
    };
    if !override_configuration.equals_for_resources_key(&Configuration::default()) {
        configuration.update_from(override_configuration, true)?;
    }
    let metrics = display_metrics(display_id, Some(override_configuration), compatibility)?;
    Ok((configuration, metrics))
}

/// Original ResourcesManager display metrics query, with the same Global's
/// nullable service/info branches and original failure object kept intact.
#[cfg(target_os = "android")]
fn display_metrics_original(display_id: i32, configuration: &Configuration,
    compatibility: Option<&CompatibilityInfo>) -> Result<DisplayMetrics, native_handler_runtime::CallbackFailure> {
    let info = match crate::native_display_manager_global::global_instance()? {
        Some(global) => global.get_display_info(display_id)?, None => None,
    };
    Ok(match info {
        Some(info) => info.app_metrics_with_compatibility(Some(configuration), compatibility),
        None => DisplayMetrics::default(),
    })
}

/// Same getDisplayMetrics(config) with its real input field source. The same
/// Global is queried first; only then is the existing DisplayInfo value boundary
/// read, outside all ResourcesManager/source storage loans.
#[cfg(target_os="android")]
fn display_metrics_from_fields(configuration:&dyn crate::native_configuration::ConfigurationFieldAccess)
    ->Result<DisplayMetrics,native_handler_runtime::CallbackFailure>{
    let info=match crate::native_display_manager_global::global_instance()?{
        Some(global)=>{
            let display_id={let monitor=INSTANCE.lock();let slot=monitor.borrow();slot.as_ref().expect("same initialized ResourcesManager").display_id};
            global.get_display_info(display_id)?
        },None=>None,
    };
    match info{
        Some(info)=>{let value=configuration_update::read_configuration(configuration,|fields|fields.clone())?;
            Ok(info.app_metrics_with_compatibility(Some(&value),None))},
        None=>Ok(DisplayMetrics::default()),
    }
}

/// Original ResourcesManager.applyDisplayMetricsToConfiguration.
#[cfg(target_os = "android")]
fn apply_display_metrics_to_configuration(metrics: &DisplayMetrics, configuration: &mut Configuration) {
    configuration.touchscreen = 1;
    configuration.density_dpi = metrics.density_dpi;
    configuration.screen_width_dp = (metrics.width_pixels as f32 / metrics.density + 0.5) as i32;
    configuration.screen_height_dp = (metrics.height_pixels as f32 / metrics.density + 0.5) as i32;
    let layout = Configuration::reset_screen_layout(configuration.screen_layout);
    if metrics.width_pixels > metrics.height_pixels {
        configuration.orientation = 2;
        configuration.screen_layout = Configuration::reduce_screen_layout(layout,
            configuration.screen_width_dp, configuration.screen_height_dp);
    } else {
        configuration.orientation = 1;
        configuration.screen_layout = Configuration::reduce_screen_layout(layout,
            configuration.screen_height_dp, configuration.screen_width_dp);
    }
    configuration.smallest_screen_width_dp = configuration.screen_width_dp.min(configuration.screen_height_dp);
    configuration.compat_screen_width_dp = configuration.screen_width_dp;
    configuration.compat_screen_height_dp = configuration.screen_height_dp;
    configuration.compat_smallest_screen_width_dp = configuration.smallest_screen_width_dp;
}

/// Metrics construction belongs to DisplayInfo and its CompatibilityInfo, never to RM.
/// The caller retains its original mLock scope (or the original constructor's unlocked query).
#[cfg(target_os = "android")]
fn display_metrics(display_id: i32, configuration: Option<&Configuration>,
    compatibility: Option<&CompatibilityInfo>) -> Result<DisplayMetrics, String> {
    let info = crate::native_display_manager_global::display_info_diagnostic(display_id)
        .map_err(|cause| legacy_diagnostic(&cause))?;
    let metrics = match info {
        Some(info) => info.app_metrics_with_compatibility(configuration, compatibility),
        None => DisplayMetrics::default(),
    };
    Ok(metrics)
}

/// Same getAdjustedDisplay for the existing callers that consume a diagnostic string.
#[cfg(native_framework_libcore)]
pub(crate) fn get_adjusted_display_diagnostic(display_id: i32,
    resources: Option<DisplayResources>)
    -> Result<Option<native_display_client::Display>, String> {
    { INSTANCE.lock().borrow_mut().get_or_insert_with(ResourcesManager::default); }
    crate::native_display_manager_global::get_compatible_display_diagnostic(display_id, resources)
        .map_err(|cause| legacy_diagnostic(&cause))
}

#[cfg(target_os = "android")]
fn legacy_diagnostic(cause: &str) -> String {
    let bytes = cause.as_bytes();
    let mut bytes = &bytes[..bytes.len().min(511)];
    if let Some(nul) = bytes.iter().position(|byte| *byte == 0) {
        bytes = &bytes[..nul];
    }
    String::from_utf8_lossy(bytes).into_owned()
}
