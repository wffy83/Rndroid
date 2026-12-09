// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ResourcesManager.java
// Copyright (C) 2013 The Android Open Source Project

//! ResourcesManager's token Resources path with default compatibility and no loaders.
//! Token base configuration updates rebase the same weak Resources references,
//! retaining each original ActivityResource's own override and display choice.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use super::resource_impls::{self, Origin, ResourceFailure, ResourcesKey, WeakResource};
#[cfg(native_framework_libcore)]
use crate::native_system_resources::PackageResource;
#[cfg(not(native_framework_libcore))]
use native_system_resources::PackageResource;
use binder::{WpIBinder, unstable_api::{AIBinder, new_spibinder}};
use crate::native_configuration::{wire::ConfigurationWire, Configuration};
use std::ffi::{c_char, c_void, CString};
use std::ptr;
use std::sync::{Arc, Weak};

const TRACE_TAG_RESOURCES: u64 = 1 << 13;
extern "C" {
    fn atrace_get_enabled_tags() -> u64;
    fn atrace_begin_body(name: *const c_char);
    fn atrace_end_body();
}
pub(super) struct ResourceTrace;
impl ResourceTrace {
    pub(super) unsafe fn begin(name: &'static [u8]) -> Self {
        if atrace_get_enabled_tags() & TRACE_TAG_RESOURCES != 0 {
            atrace_begin_body(name.as_ptr().cast());
        }
        Self
    }
}
impl Drop for ResourceTrace {
    fn drop(&mut self) {
        unsafe {
            if atrace_get_enabled_tags() & TRACE_TAG_RESOURCES != 0 { atrace_end_body(); }
        }
    }
}

pub(super) struct TokenResources {
    pub(super) configuration: Configuration,
    pub(super) display_id: i32,
    pub(super) references: Vec<WeakResource>,
}
impl Default for TokenResources {
    fn default() -> Self {
        Self { configuration: Configuration::default(), display_id: -1,
            references: Vec::new() }
    }
}


/// Original ResourcesManager singleton update with the same retained Configuration.
/// # Safety
/// Token/configuration are live original issuer loans; the token is retained before adopt.
// API: M:android.app.ResourcesManager#updateResourcesForActivity(android.os.IBinder,android.content.res.Configuration,int)
#[no_mangle]
pub unsafe extern "C" fn native_resources_manager_sdk_update_resources_for_activity(
    raw_token: *const c_void, configuration: *const native_application_abi::Reference,
    display_id: i32) -> *mut c_void {
    let result = (|| {
        extern "C" { fn AIBinder_incStrong(token: *mut AIBinder); }
        if raw_token.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        AIBinder_incStrong(raw_token.cast_mut().cast());
        let mut token = new_spibinder(raw_token.cast_mut().cast()).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let token = token.downgrade();
        let configuration = configuration.as_ref().map(|value|
            crate::native_configuration::ConfigurationReference::from_borrowed_reference(value)).transpose()?;
        update_base(&token, configuration.as_ref().map(OverrideConfiguration::Object), display_id)
            .map_err(|cause| cause.into_failure("update"))
    })();
    result.err().map_or(ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}

pub(super) fn expunge_dead_tokens() {
    let monitor = super::INSTANCE.lock();
    let keys = monitor.borrow_mut().get_or_insert_with(super::ResourcesManager::default)
        .token_resources.keys().cloned().collect::<Vec<_>>();
    let dead = keys.into_iter().filter(|key| key.promote().is_none()).collect::<Vec<_>>();
    let retired = {
        let mut state = monitor.borrow_mut();
        let entries = &mut state.as_mut().unwrap().token_resources;
        dead.into_iter().filter_map(|key| entries.remove(&key)).collect::<Vec<_>>()
    };
    drop(retired);
}

fn reference_count(token: &WpIBinder) -> usize {
    super::INSTANCE.lock().borrow().as_ref().unwrap().token_resources
        .get(token).unwrap().references.len()
}
fn reference_at(token: &WpIBinder, index: usize)
    -> Result<(Weak<PackageResource>, Configuration, Option<i32>), native_handler_runtime::CallbackFailure> {
    let monitor = super::INSTANCE.lock();
    let state = monitor.borrow();
    let records = &state.as_ref().unwrap().token_resources.get(token).unwrap().references;
    let result = records.get(index).map(|value|
        (value.value.clone(), value.override_configuration.clone(), value.override_display_id));
    let size = records.len();
    drop(state);
    result.ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(Some(
        &format!("Index {index} out of bounds for length {size}").to_utf16_vec())))
}

enum OverrideConfiguration<'a> {
    Value(&'a Configuration),
    Object(&'a crate::native_configuration::ConfigurationReference),
}
impl OverrideConfiguration<'_> {
    fn snapshot(&self) -> Configuration {
        match self { Self::Value(value) => (*value).clone(), Self::Object(value) => value.snapshot() }
    }
    fn copy_for_set_to(&self) -> Result<Configuration, native_handler_runtime::CallbackFailure> {
        match self { Self::Value(value) => Ok((*value).clone()), Self::Object(value) => value.copy_for_set_to() }
    }
}
unsafe fn update_base(token: &WpIBinder, configuration: Option<OverrideConfiguration<'_>>,
    display_id: i32) -> Result<(), ResourceFailure> {
    let _trace = ResourceTrace::begin(b"ResourcesManager#updateResourcesForActivity\0");
    if display_id == -1 {
        return Err(native_throwable_sdk::illegal_argument_message(Some(
            &"displayId can not be INVALID_DISPLAY".to_utf16_vec())).into());
    }
    let monitor = super::INSTANCE.lock();
    expunge_dead_tokens();
    let comparison = configuration.as_ref().map(OverrideConfiguration::snapshot);
    {
        let mut state = monitor.borrow_mut();
        let entries = &mut state.get_or_insert_with(super::ResourcesManager::default)
            .token_resources;
        let resources = entries.entry(token.clone()).or_default();
        if comparison.as_ref().map_or(false, |value|
            resources.configuration.equals_exact(value) && resources.display_id == display_id) {
            return Ok(());
        }
    }
    // Keep the original recursive ResourcesManager monitor, but not a native field
    // borrow, across Configuration's original fixUpLocaleList calls.
    let incoming = configuration.as_ref().map(OverrideConfiguration::copy_for_set_to).transpose()?;
    {
        let mut state = monitor.borrow_mut();
        let resources = state.as_mut().unwrap().token_resources.get_mut(token).unwrap();
        // Java stores the new base override and display before rebasing any Resources.
        // A later ResourcesImpl/Theme failure leaves this partial state visible.
        resources.configuration = incoming.clone().unwrap_or_default();
        resources.display_id = display_id;
    }
    // No pending ApplicationInfo update producer has been admitted in this owner yet. Its
    // original null-list branch does no work; any producer must wire applyAllPendingAppInfoUpdates.
    let count = reference_count(token);
    for index in 0..count {
        let (weak, override_configuration, override_display_id) = reference_at(token, index)?;
        let Some(resource) = weak.upgrade() else { continue; };
        let old = resource.color_implementation();
        let Some((mut key, origin)) = resource_impls::find_key(&old) else {
            extern "C" {
                fn __android_log_write(priority: i32, tag: *const c_char, message: *const c_char) -> i32;
            }
            let message = CString::new(format!("can't find ResourcesKey for resources impl={:p}", Arc::as_ptr(&old))).unwrap();
            __android_log_write(6, b"ResourcesManager\0".as_ptr().cast(), message.as_ptr());
            continue;
        };
        let mut rebased = incoming.clone().unwrap_or_default();
        if let Some(display) = override_display_id {
            let metrics = super::display_metrics_original(display, &override_configuration,
                key.compatibility.as_ref())?;
            super::apply_display_metrics_to_configuration(&metrics, &mut rebased);
        }
        if !override_configuration.equals_exact(&Configuration::default()) {
            rebased.update_from_owned(&override_configuration, true)?;
        }
        if override_display_id.is_some() && override_configuration.window.app_bounds.is_none() {
            rebased.window.app_bounds = None;
        }
        key.display_id = override_display_id.unwrap_or(display_id);
        key.override_configuration = rebased;
        key.refresh_java_hash();
        // A nullable createAssetManager result preserves the old binding.
        let Some(new) = resource_impls::find_or_create(&key, &origin, None)? else {
            continue;
        };
        if !Arc::ptr_eq(&new, &old) {
            resource.set_implementation(&new)?;
        }
    }
    Ok(())
}

/// Original createBaseTokenResources with default compatibility and no loaders. The caller
/// supplies actual LoadedApk paths, Binder token and nullable base override, not a merged
/// global configuration. Existing WindowContext callers retain their null override.
pub(super) unsafe fn create_default_token_resources(
    token: &mut binder::SpIBinder,
    facts: &native_framework_resources::PackageResourcesAssetFacts, display_id: i32,
    configuration: Option<&Configuration>,
) -> Result<Option<Arc<PackageResource>>, ResourceFailure> {
    let origin = Origin::from_facts(facts)?;
    let _trace = ResourceTrace::begin(b"ResourcesManager#createBaseActivityResources\0");
    let snapshot = configuration.map(|value| ConfigurationWire::borrow(value).copy_value());
    let token = token.downgrade();
    let mut key = ResourcesKey::from_facts(facts, display_id);
    if let Some(configuration) = snapshot.as_ref() {
        key.override_configuration = configuration.clone();
        key.refresh_java_hash();
    }
    create_base_resources(&token, &origin, &key, display_id, snapshot.as_ref())
}

// Both the existing default-compatible WindowContext boundary and createActivityContext
// enter the same token map, update and weak Resources cache. No APK supplier is preloaded.
unsafe fn create_base_resources(token: &WpIBinder, origin: &Origin, key: &ResourcesKey,
    display_id: i32, configuration: Option<&Configuration>)
    -> Result<Option<Arc<PackageResource>>, ResourceFailure> {
    {
        let monitor = super::INSTANCE.lock();
        expunge_dead_tokens();
        let mut state = monitor.borrow_mut();
        let entries = &mut state.as_mut().unwrap().token_resources;
        entries.entry(token.clone()).or_default();
    }
    update_base(token, configuration.map(OverrideConfiguration::Value), display_id)?;
    {
        let _monitor = super::INSTANCE.lock();
        let count = reference_count(token);
        for index in 0..count {
            let (weak, _, _) = reference_at(token, index)?;
            let Some(resource) = weak.upgrade() else { continue; };
            let implementation = resource.color_implementation();
            let matches = resource_impls::find_key(&implementation)
                .map_or(false, |(candidate, _)| &candidate == key);
            if matches { return Ok(Some(resource)); }
        }
    }
    // Separate original createResourcesForActivity lock region. This path does
    // not preload the APK supplier outside mLock.
    let _monitor = super::INSTANCE.lock();
    let Some(implementation) = resource_impls::find_or_create(key, origin, None)? else {
        return Ok(None);
    };
    let resource = resource_impls::create_resource(implementation, origin.user_id,
        Some((token, &Configuration::default(), None)))?;
    Ok(Some(resource))
}

/// ContextImpl.createActivityContext's original createBaseTokenResources call. Paths are the
/// caller's already-selected LoadedApk split/overlay/library inputs, not queried again here.
/// Compatibility is the actual LoadedApk value for display 0 or DEFAULT for another display;
/// loaders come from the derived Application's same virtual Resources, or its real null branch.
/// None preserves createAssetManager's nullable result. The token's same Resources records,
/// key, compatibility and weak bindings remain owned by this ResourcesManager.
pub fn create_base_token_resources(facts: &native_framework_resources::PackageResourcesAssetFacts,
    token: &binder::SpIBinder, display_id: i32, configuration: Option<&Configuration>,
    compatibility: crate::native_default_compatibility_info_client::CompatibilityInfo,
    loaders: native_framework_resources::AssetManagerLoaders,
) -> Result<Option<native_system_resources_client::PackageResources>,
    native_handler_runtime::CallbackFailure> {
    let _trace = unsafe { ResourceTrace::begin(b"ResourcesManager#createBaseActivityResources\0") };
    // These current Resources owners have only their real null-loader builder. A future
    // non-null loader producer must extend the original ResourcesKey and AssetManager path.
    match loaders { native_framework_resources::AssetManagerLoaders::None => {} }
    let origin = Origin::from_facts(facts)?;
    let mut strong_token = token.clone();
    let token = strong_token.downgrade();
    let mut key = ResourcesKey::from_facts(facts, display_id);
    if let Some(configuration) = configuration {
        key.override_configuration = configuration.clone();
    }
    key.set_compatibility(compatibility);
    unsafe { create_base_resources(&token, &origin, &key, display_id, configuration) }
        .map(|resource| resource.map(|resources| resources.into_sdk_resources()))
        .map_err(|cause| cause.into_failure("construction"))
}

/// Both original nullable arguments are compared under the original mLock.
pub(crate) fn is_same_resources_override_config<'a, 'b>(
    token: impl Into<Option<&'a binder::SpIBinder>>,
    configuration: impl Into<Option<&'b Configuration>>,
) -> bool {
    let mut strong_token = token.into().cloned();
    let incoming = configuration.into().map(|value| {
        // This borrowed wire is issued by the same retained source.
        unsafe { ConfigurationWire::borrow(value).copy_value() }
    });
    let monitor = super::INSTANCE.lock();
    let mut state = monitor.borrow_mut();
    let entries = &mut state.get_or_insert_with(super::ResourcesManager::default).token_resources;
    let Some(token) = strong_token.as_mut().map(|value| value.downgrade()) else {
        return incoming.is_none();
    };
    entries.retain(|key, _| key.promote().is_some());
    match (entries.get(&token), incoming.as_ref()) {
        (None, incoming) => incoming.is_none(),
        (Some(resources), Some(incoming)) =>
            resources.configuration.equals_exact(incoming)
                || incoming.diff_public_only(&resources.configuration) == 0,
        (Some(_), None) => false,
    }
}

/// Original nullable override on the same token/mLock/rebase implementation. None is passed
/// as the actual reset input; update_base performs overrideConfig.unset before its callbacks.
/// The SDK entry borrows the original Configuration object with its own copy semantics.
pub fn update_resources_for_activity<'a>(token: &binder::SpIBinder,
    configuration: impl Into<Option<&'a Configuration>>, display_id: i32,
) -> Result<(), native_handler_runtime::CallbackFailure> {
    let mut strong_token = token.clone();
    let token = strong_token.downgrade();
    unsafe { update_base(&token, configuration.into().map(OverrideConfiguration::Value), display_id) }
        .map_err(|cause| cause.into_failure("update"))
}
