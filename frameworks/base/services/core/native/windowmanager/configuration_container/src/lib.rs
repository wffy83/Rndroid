// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original com.android.server.wm.ConfigurationContainer field phases.
//! This services-internal rlib contains no instance state. The actual containers
//! provide short field loans; Core callbacks and retired values remain outside.

#[cfg(not(native_services_image))]
extern crate self as native_configuration_container;

use native_framework::native_configuration::{ConfigurationFieldAccess,ConfigurationReference,
    equals_fields_original,set_to_fields_original,update_from_field_sources_original};
use native_framework::native_handler_runtime::CallbackFailure;

/// Original requested-override prefix and post-setTo max-bounds suffix. The bool
/// is committed before setTo and read afresh after all its callbacks return.
pub fn update_requested_override(requested:&dyn ConfigurationFieldAccess,source:&dyn ConfigurationFieldAccess,
    commit_has_override:&mut dyn FnMut(bool)->Result<(),CallbackFailure>,
    has_override:&mut dyn FnMut()->Result<bool,CallbackFailure>,
    provides_max_bounds:&mut dyn FnMut()->Result<bool,CallbackFailure>)->Result<(),CallbackFailure>{
    let value=!equals_fields_original(&ConfigurationReference::empty(),source)?;
    commit_has_override(value)?;
    set_to_fields_original(requested,source)?;
    if has_override()?&&provides_max_bounds()?{
        let bounds=read(requested,|fields|fields.window.bounds)?;
        let max_bounds=read(requested,|fields|fields.window.max_bounds)?;
        if bounds!=max_bounds{read(requested,|fields|fields.window.max_bounds=bounds)?;}
    }Ok(())
}
/// Original first statement before the virtual resolver.
pub fn save_previous_resolution(previous:&dyn ConfigurationFieldAccess,resolved:&dyn ConfigurationFieldAccess)->Result<(),CallbackFailure>{set_to_fields_original(previous,resolved)}
/// Original default virtual resolver.
pub fn resolve_requested_override(resolved:&dyn ConfigurationFieldAccess,requested:&dyn ConfigurationFieldAccess)->Result<(),CallbackFailure>{set_to_fields_original(resolved,requested)}
/// Original full setTo, unsetAlwaysOnTop, updateFrom in that exact order.
pub fn commit_resolved_parent(full:&dyn ConfigurationFieldAccess,parent_full:&dyn ConfigurationFieldAccess,resolved:&dyn ConfigurationFieldAccess)->Result<(),CallbackFailure>{
    set_to_fields_original(full,parent_full)?;
    read(full,|fields|fields.window.always_on_top=0)?;
    update_from_field_sources_original(full,resolved,true)?;Ok(())
}
/// Original merged local phase, before visiting each current live child.
pub fn apply_merged_parent(merged:&dyn ConfigurationFieldAccess,parent:Option<&dyn ConfigurationFieldAccess>,resolved:&dyn ConfigurationFieldAccess)->Result<(),CallbackFailure>{
    if let Some(parent)=parent{
        set_to_fields_original(merged,parent)?;
        read(merged,|fields|fields.window.always_on_top=0)?;
        update_from_field_sources_original(merged,resolved,true)?;
    }else{set_to_fields_original(merged,resolved)?;}Ok(())
}
/// Original comparison after the entire merged-child pass.
pub fn resolved_override_changed(previous:&dyn ConfigurationFieldAccess,resolved:&dyn ConfigurationFieldAccess)->Result<bool,CallbackFailure>{Ok(!equals_fields_original(previous,resolved)?)}
fn read<T>(fields:&dyn ConfigurationFieldAccess,mut reader:impl FnMut(&mut native_framework::native_configuration::Configuration)->T)->Result<T,CallbackFailure>{
    let mut value=None;fields.with_configuration_fields(&mut|fields|value=Some(reader(fields)))?;
    value.ok_or_else(||CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,"ConfigurationContainer actual member omitted its field visit")))
}
