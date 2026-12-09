// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ResourcesManager.java
// Copyright (C) 2013 The Android Open Source Project

//! Default, non-activity ResourcesKey weak cache. State remains under ResourcesManager.mLock.
#[cfg(native_framework_libcore)]
use crate::native_system_resources::{create_package_impl, prepare_package_impl, PackageImpl, PackageResource};
#[cfg(not(native_framework_libcore))]
use native_system_resources::{create_package_impl, prepare_package_impl, PackageImpl, PackageResource};
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use native_handler_runtime::CallbackFailure;
use crate::native_configuration::{wire::ConfigurationWire, Configuration};
use crate::native_default_compatibility_info_client::CompatibilityInfo;
use std::ffi::{c_char, c_void, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Weak};
use crate::native_apk_assets::ApkAssets;

#[derive(Clone)]
pub(super) struct ResourcesKey {
    base: Option<String>,
    splits: Option<Vec<String>>,
    libraries: Option<Vec<String>>,
    overlays: Option<Vec<String>>,
    pub(super) display_id: i32,
    pub(super) override_configuration: Configuration,
    pub(super) compatibility: Option<CompatibilityInfo>,
    pub(super) java_hash: i32,
}

impl PartialEq for ResourcesKey {
    fn eq(&self, other: &Self) -> bool {
        self.base == other.base && self.splits == other.splits
            && self.libraries == other.libraries && self.overlays == other.overlays
            && self.display_id == other.display_id
            && self.java_hash == other.java_hash && self.compatibility == other.compatibility
            && self.override_configuration.equals_for_resources_key(&other.override_configuration)
    }
}
impl Eq for ResourcesKey {}
impl Hash for ResourcesKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        // All equal keys hash alike. Configuration comparison remains with its original owner;
        // collisions are resolved by the full AOSP ResourcesKey comparison above.
        self.base.hash(state); self.splits.hash(state); self.libraries.hash(state);
        self.overlays.hash(state); self.display_id.hash(state);
        self.java_hash.hash(state);
    }
}

impl ResourcesKey {
    fn java_string_hash(value: &str) -> i32 {
        value.encode_utf16().fold(0_i32, |hash, unit|
            hash.wrapping_mul(31).wrapping_add(i32::from(unit)))
    }

    fn java_array_hash(values: &Option<Vec<String>>) -> i32 {
        values.as_ref().map_or(0, |values| values.iter().fold(1_i32, |hash, value|
            hash.wrapping_mul(31).wrapping_add(Self::java_string_hash(value))))
    }

    fn java_configuration_hash(config: &Configuration) -> i32 {
        let float_bits = (if config.font_scale.is_nan() { 0x7fc0_0000_u32 }
            else { config.font_scale.to_bits() }) as i32;
        let mut result = 17_i32;
        for value in [float_bits, config.mcc, config.mnc, config.locales.hash_code(),
            config.touchscreen, config.keyboard, config.keyboard_hidden,
            config.hard_keyboard_hidden, config.navigation, config.navigation_hidden,
            config.orientation, config.screen_layout, config.color_mode, config.ui_mode,
            config.screen_width_dp, config.screen_height_dp, config.smallest_screen_width_dp,
            config.density_dpi, config.assets_seq, config.font_weight_adjustment,
            config.grammatical_gender] {
            result = result.wrapping_mul(31).wrapping_add(value);
        }
        result
    }

    pub(super) fn refresh_java_hash(&mut self) {
        // ResourcesKey.java computes and retains mHash at construction.
        // Actual DisplayAdjustments compatibility participates in the original key. DEFAULT
        // reads its captured density from CompatibilityInfo's existing owner, not live metrics.
        let compatibility = self.compatibility.unwrap_or_else(
            crate::native_default_compatibility_info_client::default_compatibility_info);
        let bits = |value: f32| if value.is_nan() { 0x7fc0_0000_u32 as i32 }
            else { value.to_bits() as i32 };
        let compatibility_hash = [compatibility.compatibility_flags, compatibility.application_density,
            bits(compatibility.application_scale), bits(compatibility.application_inverted_scale)]
            .into_iter().fold(17_i32, |hash, value|
                hash.wrapping_mul(31).wrapping_add(value));
        let mut result = 17_i32;
        for value in [self.base.as_deref().map_or(0, Self::java_string_hash),
            Self::java_array_hash(&self.splits), Self::java_array_hash(&self.overlays),
            Self::java_array_hash(&self.libraries), self.display_id,
            Self::java_configuration_hash(&self.override_configuration), compatibility_hash,
            0 /* null loaders */] {
            result = result.wrapping_mul(31).wrapping_add(value);
        }
        self.java_hash = result;
    }

    pub(super) fn set_compatibility(&mut self, compatibility: CompatibilityInfo) {
        // None is this owner's existing DEFAULT representation. ResourcesKey.equals compares
        // CompatibilityInfo values, so an explicitly supplied DEFAULT must share that key.
        self.compatibility = (compatibility != crate::native_default_compatibility_info_client::
            default_compatibility_info()).then_some(compatibility);
        self.refresh_java_hash();
    }

    fn apk_keys(&self) -> Vec<(String, bool, bool)> {
        self.base.iter().map(|path| (path.clone(), false, false))
            .chain(self.splits.iter().flatten().map(|path| (path.clone(), false, false)))
            .chain(self.libraries.iter().flatten().filter(|path| path.ends_with(".apk"))
                .map(|path| (path.clone(), true, false)))
            .chain(self.overlays.iter().flatten().map(|path| (path.clone(), false, true))).collect()
    }
    pub(super) fn from_facts(
        facts: &native_framework_resources::PackageResourcesAssetFacts,
        display_id: i32,
    ) -> Self {
        fn text(path: &Path) -> String {
            path.to_str().expect("Package UTF-8 asset path").to_owned()
        }
        fn paths(values: &[PathBuf]) -> Option<Vec<String>> {
            (!values.is_empty()).then(|| values.iter().map(|path| text(path)).collect())
        }
        let mut key = Self {
            base: facts.base_apk().map(text),
            splits: paths(facts.split_apks()),
            libraries: paths(facts.shared_library_apks()),
            overlays: paths(facts.overlay_paths()),
            display_id,
            override_configuration: Configuration::default(),
            compatibility: None,
            java_hash: 0,
        };
        key.refresh_java_hash();
        key
    }

    fn asset_facts(&self, origin: &Origin)
        -> Result<native_framework_resources::PackageResourcesAssetFacts, CallbackFailure> {
        let paths = |values: &Option<Vec<String>>| {
            values.iter().flatten().map(PathBuf::from).collect()
        };
        native_framework_resources::PackageResourcesAssetFacts::new(
            origin.package_name.clone(), origin.user_id, origin.package_generation,
            self.base.as_ref().map(PathBuf::from), paths(&self.splits),
            paths(&self.libraries), paths(&self.overlays),
        ).map_err(CallbackFailure::new)
    }
}

/// Retained Native construction provenance, never ResourcesKey equality or an invalidation epoch.
#[derive(Clone)]
pub(super) struct Origin {
    package_name: String,
    pub(super) user_id: u32,
    package_generation: u64,
}
impl Origin {
    pub(super) fn from_facts(facts: &native_framework_resources::PackageResourcesAssetFacts)
        -> Result<Self, CallbackFailure> {
        let paths = facts.base_apk().into_iter()
            .chain(facts.split_apks().iter().map(PathBuf::as_path))
            .chain(facts.shared_library_apks().iter().map(PathBuf::as_path))
            .chain(facts.overlay_paths().iter().map(PathBuf::as_path));
        for input in std::iter::once(facts.package_name().as_bytes())
            .chain(paths.map(|path| path.as_os_str().as_bytes())) {
            if input.contains(&0) {
                return Err(CallbackFailure::new(CString::new(input).unwrap_err()));
            }
        }
        Ok(Self {
            package_name: facts.package_name().to_owned(),
            user_id: facts.user_id(),
            package_generation: facts.package_generation(),
        })
    }
}

pub(super) struct WeakImpl {
    pub(super) value: Weak<PackageImpl>,
    origin: Origin,
}

pub(super) struct WeakResource {
    pub(super) value: Weak<PackageResource>,
    // ResourcesImpl can be shared across users while their keys are equal.
    pub(super) user_id: u32,
    // Original ActivityResource fields, unused by the non-token reference list.
    pub(super) override_configuration: Configuration,
    pub(super) override_display_id: Option<i32>,
}

fn resource_references<'a>(state: &'a mut super::ResourcesManager, token: Option<&binder::WpIBinder>)
    -> &'a mut Vec<WeakResource> {
    match token {
        Some(token) => &mut state.token_resources.get_mut(token).unwrap().references,
        None => &mut state.resource_references,
    }
}

pub(super) fn create_resource(implementation: Arc<PackageImpl>, user_id: u32,
    token: Option<(&binder::WpIBinder, &Configuration, Option<i32>)>)
    -> Result<Arc<PackageResource>, CallbackFailure> {
    let token_key = token.map(|(token, _, _)| token);
    let monitor = super::INSTANCE.lock();
    let retired = {
        let mut state = monitor.borrow_mut();
        let references = resource_references(state.as_mut().unwrap(), token_key);
        // cleanupReferences fills dead slots from the right, retaining the original live order.
        let mut index = 0;
        let mut retired = Vec::new();
        while index < references.len() {
            if references[index].value.strong_count() == 0 {
                retired.push(references.swap_remove(index));
            } else {
                index += 1;
            }
        }
        retired
    };
    drop(retired);
    let resource = PackageResource::new(implementation);
    let callbacks = monitor.borrow().as_ref().unwrap().update_callbacks.clone();
    // Same original Resources.setCallbacks(mUpdateCallbacks), before weak publication.
    resource.set_callbacks(callbacks)?;
    let (override_configuration, override_display_id) = token.map_or_else(
        || (Configuration::default(), None), |(_, configuration, display)| (configuration.clone(), display));
    resource_references(monitor.borrow_mut().as_mut().unwrap(), token_key).push(
        WeakResource { value: Arc::downgrade(&resource), user_id, override_configuration, override_display_id });
    Ok(resource)
}

type ApkKey = (String, bool, bool);
type AssetResult = Result<Arc<ApkAssets>, super::apk_assets::ApkLoadFailure>;
pub(super) struct ApkSupplier(std::collections::HashMap<ApkKey, Arc<ApkAssets>>);

unsafe fn load_apk(key: &ApkKey) -> AssetResult {
    super::apk_assets::load_apk(&key.0, key.1, key.2)
}

unsafe fn log_asset(priority: i32, message: String) {
    extern "C" { fn __android_log_write(priority: i32, tag: *const c_char, text: *const c_char) -> i32; }
    let message = CString::new(message).expect("NUL-free asset diagnostic");
    __android_log_write(priority, b"ResourcesManager\0".as_ptr().cast(), message.as_ptr());
}

impl ApkSupplier {
    unsafe fn load(&mut self, key: &ApkKey) -> AssetResult {
        if let Some(value) = self.0.get(key) { return Ok(value.clone()); }
        let value = load_apk(key)?;
        self.0.insert(key.clone(), value.clone());
        Ok(value)
    }
    unsafe fn preload(key: &ResourcesKey) -> Result<Self, native_handler_runtime::CallbackFailure> {
        let mut supplier = Self(std::collections::HashMap::new());
        for apk in key.apk_keys() {
            match supplier.load(&apk) {
                Ok(_) => (),
                Err(cause) if cause.io_exception => log_asset(5,
                    format!("failed to preload asset path '{}': {}", apk.0, cause.describe()?)),
                Err(cause) => return Err(cause.original),
            }
        }
        Ok(supplier)
    }
}

/// ResourcesManager applies the original null or skip policy before the C++ builder.
unsafe fn load_assets(key: &ResourcesKey, mut supplier: Option<&mut ApkSupplier>)
    -> Result<Option<Vec<Arc<ApkAssets>>>, CallbackFailure> {
    let mut assets = Vec::new();
    for apk in key.apk_keys() {
        let result = match supplier.as_deref_mut() {
            Some(supplier) => supplier.load(&apk),
            None => load_apk(&apk),
        };
        match result {
            Ok(asset) => assets.push(asset),
            Err(cause) => {
                if !cause.io_exception {
                    return Err(cause.original);
                }
                let text = cause.describe()?;
                if apk.2 {
                    log_asset(5, format!("failed to add overlay path '{}': {text}", apk.0));
                } else if apk.1 {
                    log_asset(5, format!("asset path '{}' does not exist or contains no resources: {text}", apk.0));
                } else {
                    log_asset(6, format!("failed to add asset path '{}': {text}", apk.0));
                    return Ok(None);
                }
            }
        }
    }
    Ok(Some(assets))
}

pub(super) enum ResourceFailure {
    Original(CallbackFailure),
    Detail(String),
}

impl From<CallbackFailure> for ResourceFailure {
    fn from(cause: CallbackFailure) -> Self { Self::Original(cause) }
}

impl ResourceFailure {
    pub(super) fn into_failure(self, operation: &str) -> CallbackFailure {
        match self {
            Self::Original(cause) => cause,
            Self::Detail(detail) => {
                // Preserve the diagnostic text limit of the former boundary.
                let bytes = detail.as_bytes();
                let message = bytes[..bytes.len().min(511)].split(|byte| *byte == 0)
                    .next().unwrap_or_default();
                let message = String::from_utf8_lossy(message);
                CallbackFailure::new(std::io::Error::other(
                    format!("NativeBoundary: ResourcesManager {operation}: {message}")))
            }
        }
    }
}

/// ContextImpl.createConfigurationContext's same-platform createResources call. Compatibility
/// and loaders are read from separate current-Impl snapshots of its actual parent Resources,
/// before the caller's LoadedApk split selection. The original normal createAppContext supplies
/// null token and no display override; activity-token/forced-display rebasing remains unported.
/// # Safety
/// The borrowed parent handle is null for system Resources or protected by a live Resources
/// lease. No Rust layout or operation table is exposed to an APP by this platform-only call.
pub unsafe fn create_configuration_resources<A>(parent: *const c_void,
    token: Option<&binder::SpIBinder>, override_display_id: Option<i32>,
    configuration: &Configuration, asset_source: A)
    -> Result<Option<native_system_resources_client::PackageResources>, native_handler_runtime::CallbackFailure>
where A: FnOnce() -> Result<native_framework_resources::PackageResourcesAssetFacts,
    native_handler_runtime::CallbackFailure> {
    create_configuration_resources_with(parent, token, override_display_id,
        || Ok(configuration.clone()), asset_source)
}

/// Original ResourcesKey copies the override object after Context's compatibility,
/// loaders and LoadedApk asset arguments have been evaluated. The supplier retains
/// that same Configuration through the actual copy, without another resource cache.
/// # Safety
/// Parent/token stay live and both suppliers execute synchronously.
pub unsafe fn create_configuration_resources_with<A, C>(parent: *const c_void,
    token: Option<&binder::SpIBinder>, override_display_id: Option<i32>, configuration: C,
    asset_source: A)
    -> Result<Option<native_system_resources_client::PackageResources>, native_handler_runtime::CallbackFailure>
where A: FnOnce() -> Result<native_framework_resources::PackageResourcesAssetFacts,
    native_handler_runtime::CallbackFailure>,
    C: FnOnce() -> Result<Configuration, native_handler_runtime::CallbackFailure> {
    let compatibility = crate::native_system_resources::reference_compatibility(parent)?;
    let loaders = crate::native_system_resources::reference_loaders(parent)?;
    let facts = asset_source()?;
    create_context_resources(&facts, token, override_display_id, || configuration().map(Some),
        compatibility, loaders)
}

/// Original createDisplayContext uses the supplied DisplayAdjustments
/// compatibility, then this same parent Resources' loaders, before split paths.
/// # Safety
/// parent is protected by the caller's live Resources lease throughout this read.
pub unsafe fn create_display_context_resources<A>(parent: *const c_void,
    token: Option<&binder::SpIBinder>, override_display_id: Option<i32>,
    configuration: &Configuration,
    compatibility: crate::native_default_compatibility_info_client::CompatibilityInfo,
    asset_source: A)
    -> Result<Option<native_system_resources_client::PackageResources>, native_handler_runtime::CallbackFailure>
where A: FnOnce() -> Result<native_framework_resources::PackageResourcesAssetFacts,
    native_handler_runtime::CallbackFailure> {
    let loaders = crate::native_system_resources::reference_loaders(parent)?;
    let facts = asset_source()?;
    create_context_resources(&facts, token, override_display_id, || Ok(Some(configuration.clone())),
        Some(compatibility), loaders)
}

/// ContextImpl.createPackageContextAsUser's createResources call. Compatibility
/// is read from the container's Resources at the original argument point; its
/// loaders argument is null, not the container's loader list. LoadedApk supplies
/// the already selected getSplitPaths(null)/library/overlay paths.
pub fn create_package_context_resources(
    facts: &native_framework_resources::PackageResourcesAssetFacts,
    token: Option<&binder::SpIBinder>, override_display_id: Option<i32>,
    compatibility: Option<crate::native_default_compatibility_info_client::CompatibilityInfo>,
) -> Result<Option<native_system_resources_client::PackageResources>, native_handler_runtime::CallbackFailure> {
    // Same-platform allocating owner call, not an APP/Rust C bridge.
    unsafe { create_context_resources(facts, token, override_display_id, || Ok(None), compatibility,
        native_framework_resources::AssetManagerLoaders::None) }
}

// Both ContextImpl factories use the original getResources supplier, key,
// weak Impl/reference maps and UpdateHandler. Only their original arguments
// differ; there is no second resource cache or state authority.
unsafe fn create_context_resources<C>(
    facts: &native_framework_resources::PackageResourcesAssetFacts,
    token: Option<&binder::SpIBinder>, override_display_id: Option<i32>,
    configuration: C,
    compatibility: Option<crate::native_default_compatibility_info_client::CompatibilityInfo>,
    loaders: native_framework_resources::AssetManagerLoaders,
) -> Result<Option<native_system_resources_client::PackageResources>, native_handler_runtime::CallbackFailure>
where C: FnOnce() -> Result<Option<Configuration>, native_handler_runtime::CallbackFailure> {
    let _trace = super::token_resources::ResourceTrace::begin(b"ResourcesManager#getResources\0");
    match loaders { native_framework_resources::AssetManagerLoaders::None => {} }
    let origin = Origin::from_facts(facts)?;
    let display_id = override_display_id.unwrap_or(-1);
    // The original key constructor copies the SAME override only here, after
    // getResources trace/path argument preparation, not at Context admission.
    let configuration = configuration()?;
    let mut key = ResourcesKey::from_facts(facts, display_id);
    if let Some(configuration) = configuration {
        key.override_configuration = configuration;
    }
    key.set_compatibility(compatibility.unwrap_or_else(
        crate::native_default_compatibility_info_client::default_compatibility_info));
    // The same supplier is prepared outside mLock, then retained across original creation.
    let mut supplier = ApkSupplier::preload(&key)?;
    if let Some(display) = override_display_id {
        let metrics = super::display_metrics_original(display, &key.override_configuration,
            key.compatibility.as_ref())?;
        let mut rebased = Configuration::default();
        super::apply_display_metrics_to_configuration(&metrics, &mut rebased);
        if !key.override_configuration.equals_exact(&Configuration::default()) {
            rebased.update_from_owned(&key.override_configuration, true)?;
        }
        // ResourcesKey.mHash is the original constructor's final field. Both
        // original rebase methods mutate the key without recalculating it.
        key.override_configuration = rebased;
    }
    let initial_override = key.override_configuration.clone();
    let mut strong_token = token.cloned();
    let token = strong_token.as_mut().map(binder::SpIBinder::downgrade);
    if let Some(token) = token.as_ref() {
        let monitor = super::INSTANCE.lock();
        super::token_resources::expunge_dead_tokens();
        let (base, display) = {
            let mut state = monitor.borrow_mut();
            let entries = &mut state.get_or_insert_with(super::ResourcesManager::default).token_resources;
            let resources = entries.entry(token.clone()).or_default();
            (resources.configuration.clone(), resources.display_id)
        };
        if key.display_id == -1 { key.display_id = display; }
        let mut rebased = base;
        if !key.override_configuration.equals_exact(&Configuration::default()) {
            rebased.update_from_owned(&key.override_configuration, true)?;
        }
        if override_display_id.is_some() && key.override_configuration.window.app_bounds.is_none() {
            rebased.window.app_bounds = None;
        }
        key.override_configuration = rebased;
    }
    let _monitor = super::INSTANCE.lock();
    let Some(implementation) = find_or_create(&key, &origin, Some(&mut supplier))
        .map_err(|cause| cause.into_failure("construction"))? else { return Ok(None); };
    let resource = create_resource(implementation, origin.user_id,
        token.as_ref().map(|token| (token, &initial_override, override_display_id)))?;
    Ok(Some(resource.into_sdk_resources()))
}

/// Constructs the original default-display Resources for these exact LoadedApk assets.
pub(super) unsafe fn get_package_resources(
    facts: &native_framework_resources::PackageResourcesAssetFacts,
    configuration: Option<&Configuration>,
) -> Result<Option<Arc<PackageResource>>, ResourceFailure> {
    let origin = Origin::from_facts(facts)?;
    let snapshot = configuration.map(|value| ConfigurationWire::borrow(value).copy_value());
    let mut key = ResourcesKey::from_facts(facts, -1);
    if let Some(configuration) = snapshot {
        key.override_configuration = configuration;
        key.refresh_java_hash();
    }
    // The per-call supplier is consulted before the process APK weak cache.
    let mut supplier = ApkSupplier::preload(&key)?;
    let _monitor = super::INSTANCE.lock();
    let Some(implementation) = find_or_create(&key, &origin, Some(&mut supplier))? else {
        return Ok(None);
    };
    Ok(Some(create_resource(implementation, origin.user_id, None)?))
}

pub(super) fn find_key(implementation: &Arc<PackageImpl>) -> Option<(ResourcesKey, Origin)> {
    let monitor = super::INSTANCE.lock();
    let state = monitor.borrow();
    state.as_ref().unwrap().resource_impls.iter()
        .find(|(_, value)| std::ptr::eq(value.value.as_ptr(), Arc::as_ptr(implementation)))
        .map(|(key, value)| (key.clone(), value.origin.clone()))
}

/// Applies the new ApplicationInfo asset paths to the original live Resources.
/// A retained ResourcesImpl can still serve a different user's unchanged paths.
pub fn apply_application_resource_paths(facts: &native_framework_resources::PackageResourcesAssetFacts,
    old_source_dirs: &[String], owns_package: bool) -> Result<(), CallbackFailure> {
    fn path(value: &std::path::Path) -> Result<String, CallbackFailure> {
        value.to_str().map(str::to_owned).ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData, "ApplicationInfo resource path is not UTF-8")))
    }
    let base = facts.base_apk().map(path).transpose()?;
    let splits = facts.split_apks().iter().map(|value| path(value)).collect::<Result<Vec<_>, _>>()?;
    let overlays = facts.overlay_paths().iter().map(|value| path(value)).collect::<Result<Vec<_>, _>>()?;
    let origin = Origin { package_name: facts.package_name().to_owned(), user_id: facts.user_id(),
        package_generation: facts.package_generation() };
    let _trace = unsafe { super::token_resources::ResourceTrace::begin(
        b"ResourcesManager#applyNewResourceDirsLocked\0") };
    let monitor = super::INSTANCE.lock();
    let (updates, references) = {
        let mut room = monitor.borrow_mut();
        let state = room.get_or_insert_with(super::ResourcesManager::default);
        if owns_package {
            state.application_owned.extend(base.iter().chain(&splits).cloned());
        }
        // Snapshot and pin the existing weak entries. Field borrows end before APK loading,
        // display lookups and Theme rebase can reenter this monitor.
        let impls = state.resource_impl_order.iter().filter_map(|key| {
            if key.base.is_some() && key.base != base
                && !old_source_dirs.iter().any(|old| Some(old) == key.base.as_ref()) {
                return None;
            }
            let value = state.resource_impls.get(key)?;
            let implementation = value.value.upgrade()?;
            let mut next = key.clone();
            next.base = base.clone();
            next.splits = (!splits.is_empty()).then(|| splits.clone());
            next.overlays = (!overlays.is_empty()).then(|| overlays.clone());
            next.refresh_java_hash();
            Some((implementation, next))
        }).collect::<Vec<_>>();
        let references = state.resource_references.iter()
            .chain(state.token_resources.values().flat_map(|token| token.references.iter()))
            .filter(|weak| weak.user_id == origin.user_id)
            .filter_map(|weak| weak.value.upgrade()).collect::<Vec<_>>();
        (impls, references)
    };
    for resource in references {
        let current = resource.color_implementation();
        let Some((_, key)) = updates.iter().find(|(old, _)|
            Arc::ptr_eq(old, &current)) else { continue; };
        let replacement = match unsafe { find_or_create(key, &origin, None) } {
            Ok(replacement) => replacement,
            Err(ResourceFailure::Original(cause)) => return Err(cause),
            Err(ResourceFailure::Detail(_)) => None,
        };
        let Some(replacement) = replacement else {
            return Err(native_throwable_sdk::runtime_exception_declared_message(
                "android.content.res.Resources$NotFoundException",
                Some(&"failed to redirect ResourcesImpl".encode_utf16().collect::<Vec<_>>())));
        };
        resource.set_implementation(&replacement)?;
    }
    Ok(())
}

/// Original findOrCreateResourcesImplForKeyLocked, without an APK supplier for base tokens.
pub(super) unsafe fn find_or_create(key: &ResourcesKey, origin: &Origin,
    supplier: Option<&mut ApkSupplier>) -> Result<Option<Arc<PackageImpl>>, ResourceFailure> {
    let monitor = super::INSTANCE.lock();
    let cached = {
        let mut state = monitor.borrow_mut();
        let state = state.get_or_insert_with(super::ResourcesManager::default);
        state.resource_impls.get(key).and_then(|weak| weak.value.upgrade())
    };
    if let Some(strong) = cached {
        if strong.is_current() {
            return Ok(Some(strong));
        }
    }
    let Some(assets) = load_assets(key, supplier)? else { return Ok(None); };
    let prepared = prepare_package_impl(key.asset_facts(origin)?, &assets)?;
    // Reenters the owner monitor without a field borrow across construction or Binder.
    let (configuration, metrics) = super::resource_inputs_with_override(
        (key.display_id != -1).then_some(key.display_id), &key.override_configuration,
        key.compatibility.as_ref()).map_err(ResourceFailure::Detail)?;
    // Preserve the existing snapshots, including null locale state.
    let override_configuration = ConfigurationWire::borrow(&key.override_configuration).copy_value();
    let configuration = ConfigurationWire::borrow(&configuration).copy_value();
    let implementation = create_package_impl(prepared, &override_configuration,
        &configuration, &metrics, key.compatibility.as_ref())?;
    monitor.borrow_mut().as_mut().unwrap().resource_impls.insert(key.clone(),
        WeakImpl { value: Arc::downgrade(&implementation), origin: origin.clone() });
    // ArrayMap retains a stable positional order for reverse configuration traversal. The
    // native map's lookup hash is separate from this order and must not select traversal order.
    let mut state = monitor.borrow_mut();
    let state = state.as_mut().unwrap();
    if !state.resource_impl_order.contains(key) {
        // ArrayMap sorts signed Java hash codes. indexOf's collision scan inserts a new,
        // unequal key after existing equal-hash entries; reverse iteration follows this order.
        let index = state.resource_impl_order.partition_point(|candidate|
            candidate.java_hash <= key.java_hash);
        state.resource_impl_order.insert(index, key.clone());
    }
    Ok(Some(implementation))
}
