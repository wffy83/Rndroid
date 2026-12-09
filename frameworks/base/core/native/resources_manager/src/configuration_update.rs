// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ResourcesManager.java
// Copyright (C) 2013 The Android Open Source Project

//! ResourcesManager.applyConfigurationToResources, under its original private mLock.

use super::{resource_impls::ResourcesKey, ResourcesManager, INSTANCE};
#[cfg(native_framework_libcore)]
use crate::native_display_metrics_value;
use crate::native_configuration::{Configuration,ConfigurationFieldAccess,ConfigurationValueFields,
    set_to_fields_original,update_from_field_sources_original};
use std::ffi::c_char;
use std::sync::Arc;
use native_handler_runtime::CallbackFailure;

const TRACE_TAG_RESOURCES: u64 = 1 << 13;
extern "C" {
    fn atrace_get_enabled_tags() -> u64;
    fn atrace_begin_body(name: *const c_char);
    fn atrace_end_body();
}

struct ResourceTrace;
impl ResourceTrace {
    unsafe fn begin() -> Self {
        if atrace_get_enabled_tags() & TRACE_TAG_RESOURCES != 0 {
            atrace_begin_body(b"ResourcesManager#applyConfigurationToResources\0".as_ptr().cast());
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

fn native_failure(detail: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, detail))
}

/// Same Framework product, original applyConfigurationToResources(config, nullable compat).
/// It holds mLock across system Resources, PackageManager, and the reverse weak-Impl traversal.
/// Some compatibility bypasses the seq-only skip and is committed before owner callbacks;
/// None preserves the previous shared compatibility value and every Impl's own adjustments.
pub fn apply_configuration_to_resources_with_compatibility<S, P>(
    incoming: &crate::native_configuration::Configuration,
    compatibility: Option<&crate::native_default_compatibility_info_client::CompatibilityInfo>,
    system_update: S, package_cache_changed: P,
) -> Result<bool, CallbackFailure>
where
    S: FnMut(&crate::native_configuration::Configuration, &native_display_metrics_value::DisplayMetrics,
        Option<&crate::native_default_compatibility_info_client::CompatibilityInfo>) -> Result<(), CallbackFailure>,
    P: FnMut() -> Result<(), CallbackFailure>,
{
    let mut value=incoming.clone();
    apply_configuration_to_resources_from_fields(&ConfigurationValueFields::new(&mut value),compatibility,system_update,package_cache_changed)
}

/// Actual Configuration input and the same resident ResourcesManager receiver.
/// mLock spans the original operation; its RefCell storage loans end before
/// Core algorithms, owner callbacks, error construction and final retirement.
pub fn apply_configuration_to_resources_from_fields<S, P>(
    incoming: &dyn ConfigurationFieldAccess,
    compatibility: Option<&crate::native_default_compatibility_info_client::CompatibilityInfo>,
    mut system_update: S, mut package_cache_changed: P,
) -> Result<bool, CallbackFailure>
where
    S: FnMut(&crate::native_configuration::Configuration, &native_display_metrics_value::DisplayMetrics,
        Option<&crate::native_default_compatibility_info_client::CompatibilityInfo>) -> Result<(), CallbackFailure>,
    P: FnMut() -> Result<(), CallbackFailure>,
{
    apply_configuration_to_resources_fields_inner(incoming,compatibility,&mut system_update,&mut package_cache_changed)
}

// One original owner body. Generic platform callers erase only their synchronous
// callbacks here; state and the Impl traversal do not monomorphize into callers.
#[inline(never)]
fn apply_configuration_to_resources_fields_inner(
    incoming:&dyn ConfigurationFieldAccess,
    compatibility:Option<&crate::native_default_compatibility_info_client::CompatibilityInfo>,
    system_update:&mut dyn FnMut(&Configuration,&native_display_metrics_value::DisplayMetrics,Option<&crate::native_default_compatibility_info_client::CompatibilityInfo>)->Result<(),CallbackFailure>,
    package_cache_changed:&mut dyn FnMut()->Result<(),CallbackFailure>,
)->Result<bool,CallbackFailure>{
    let monitor = INSTANCE.lock();
    let _trace = unsafe { ResourceTrace::begin() };
    let absent=monitor.borrow().is_none();
    if absent{
        let manager=ResourcesManager::default();
        let retired=monitor.borrow_mut().replace(manager);drop(retired);
    }
    let receiver=ManagerConfigurationFields;
    if !is_source_seq_newer(&receiver,incoming)?&&compatibility.is_none(){return Ok(false);}
    let mut changes=update_from_field_sources_original(&receiver,incoming,true)?;
    if let Some(compatibility)=compatibility{
        let mut slot=monitor.borrow_mut();let state=slot.as_mut().expect("same initialized ResourcesManager");
        if state.compatibility.as_ref()!=Some(compatibility){
            state.compatibility=Some(*compatibility);changes|=0x100|0x400|0x800;
        }
    }
    // The original pending-app-info branch has no producer in this owner; no list is invented.
    // Global metrics use DEFAULT_DISPLAY_ADJUSTMENTS and the actual incoming config, not the
    // process compatibility. ResourcesImpl applies compat afterwards under its own mAccessLock.
    let metrics=super::display_metrics_from_fields(incoming)?;
    // This callback's existing internal value boundary is evaluated only here,
    // after the real metrics query; it never serves as updateFrom's source.
    {let system_configuration=read_configuration(incoming,|fields|fields.clone())?;
        system_update(&system_configuration,&metrics,compatibility)?;}
    package_cache_changed()?;

    // Original explicit new Configuration(), one temporary reused by every Impl.
    let mut temporary=Configuration::default();
    let temporary_fields=ConfigurationValueFields::new(&mut temporary);
    let keys: Vec<ResourcesKey> = monitor.borrow().as_ref().unwrap()
        .resource_impl_order.iter().rev().cloned().collect();
    for key in keys {
        let entry = monitor.borrow().as_ref().unwrap().resource_impls.get(&key)
            .map(|weak| weak.value.clone());
        let Some(weak) = entry else { continue; };
        let Some(implementation) = weak.upgrade() else {
            let retired={let mut slot=monitor.borrow_mut();let state=slot.as_mut().unwrap();
                let implementation=state.resource_impls.remove_entry(&key);
                let order=state.resource_impl_order.iter().position(|candidate|candidate==&key)
                    .map(|index|state.resource_impl_order.remove(index));
                (implementation,order)};
            drop(retired);continue;
        };
        set_to_fields_original(&temporary_fields,incoming)?;
        if !key.override_configuration.equals_for_resources_key(&Configuration::default()){
            crate::native_configuration::update_from_fields_original(&temporary_fields,&key.override_configuration,true)?;
        }
        let configuration=read_configuration(&temporary_fields,|fields|fields.clone())?;
        // The same Impl supplies one original DisplayAdjustments object. Only a
        // non-null compat makes the metrics-query copy; otherwise setConfiguration
        // mutates the original final configuration before querying metrics.
        let original_adjustments = implementation.display_adjustments();
        let adjustments = match compatibility {
            Some(value) => {
                let copy = std::sync::Arc::new(crate::native_display_adjustments::DisplayAdjustments::copy_of(
                    &original_adjustments));
                copy.set_compatibility_info(Some(value));
                copy
            }
            None => original_adjustments,
        };
        adjustments.set_configuration(Some(&configuration));
        let effective = adjustments.compatibility_override();
        let display_id=if key.display_id==-1{
            let slot=monitor.borrow();slot.as_ref().expect("same ResourcesManager").display_id
        }else{key.display_id};
        let metrics=super::display_metrics_original(display_id,&configuration,effective.as_ref())?;
        implementation.update_configuration(&configuration, &metrics, compatibility)?;

        // Native AssetManager replacement still rebases Themes of these same Resources.
        // Promote each weak reference only for its own iteration.
        let references = {
            let state = monitor.borrow();
            let state = state.as_ref().unwrap();
            state.resource_references.iter().chain(state.token_resources.values()
                .flat_map(|token| token.references.iter()))
                .map(|reference| reference.value.clone())
                .collect::<Vec<_>>()
        };
        for weak_resource in references {
            let Some(resource) = weak_resource.upgrade() else { continue; };
            if Arc::ptr_eq(&resource.color_implementation(), &implementation) {
                resource.rebase_configuration()?;
            }
        }
    }
    Ok(changes != 0)
}

/// Short access to the same original mResConfiguration, not a second Reference.
struct ManagerConfigurationFields;
impl ConfigurationFieldAccess for ManagerConfigurationFields{
    fn with_configuration_fields(&self,visit:&mut dyn FnMut(&mut Configuration))->Result<(),CallbackFailure>{
        let monitor=INSTANCE.lock();
        let visited={let mut slot=monitor.borrow_mut();if let Some(manager)=slot.as_mut(){visit(&mut manager.configuration);true}else{false}};
        if visited{Ok(())}else{Err(native_failure("ResourcesManager configuration visited before its original instance initialization".to_owned()))}
    }
}
pub(super) fn read_configuration<T>(source:&dyn ConfigurationFieldAccess,mut read:impl FnMut(&mut Configuration)->T)->Result<T,CallbackFailure>{
    let mut value=None;source.with_configuration_fields(&mut|fields|value=Some(read(fields)))?;
    value.ok_or_else(||native_failure("Configuration source omitted its original field visit".to_owned()))
}
fn is_source_seq_newer(current:&dyn ConfigurationFieldAccess,incoming:&dyn ConfigurationFieldAccess)->Result<bool,CallbackFailure>{
    if read_configuration(incoming,|fields|fields.seq)?==0{return Ok(true);}
    if read_configuration(current,|fields|fields.seq)?==0{return Ok(true);}
    let diff=read_configuration(incoming,|fields|fields.seq)?.wrapping_sub(read_configuration(current,|fields|fields.seq)?);
    Ok(if diff.wrapping_abs()>0x1000_0000{diff<0}else{diff>0})
}
