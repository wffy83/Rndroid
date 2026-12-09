// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/ConfigurationContainer.java
// Copyright (C) 2017 The Android Open Source Project

//! Original ConfigurationContainer update points over actual fields.
//! Native field guards cover visits only; the enclosing Android Global monitor
//! remains with the caller. No DTO replacement, owner, Reference or state table.
use super::{ConfigurationContainerState,Configuration};
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_configuration::{ConfigurationFieldAccess,
    set_to_fields_original};
use std::sync::Arc;

/// Short synchronous storage access to this original ConfigurationContainer.
/// Exactly one visit, primitives/reference loans only; never retain its borrow.
pub(in crate::window_manager) trait ConfigurationContainerFieldAccess {
    fn with_configuration_container_fields(&self,visit:&mut dyn FnMut(&mut ConfigurationContainerState))->Result<(),CallbackFailure>;
}
#[derive(Clone,Copy)]
pub(in crate::window_manager) enum ConfigurationContainerMember { Requested, RequestsTemporary, Resolved, ResolvedTemporary, Merged, Full }
/// Same actual inline member; this object only borrows its original container.
pub(in crate::window_manager) struct ConfigurationContainerMemberFields<'a> {
    owner:&'a dyn ConfigurationContainerFieldAccess,
    member:ConfigurationContainerMember,
}
impl<'a> ConfigurationContainerMemberFields<'a>{
    pub(in crate::window_manager) fn new(owner:&'a dyn ConfigurationContainerFieldAccess,member:ConfigurationContainerMember)->Self{Self{owner,member}}
}
impl ConfigurationFieldAccess for ConfigurationContainerMemberFields<'_>{
    fn with_configuration_fields(&self,visit:&mut dyn FnMut(&mut Configuration))->Result<(),CallbackFailure>{
        if matches!(self.member,ConfigurationContainerMember::Full){
            let full=read_container(self.owner,|fields|fields.full_reference())?;
            return full.with_configuration_fields(visit);
        }
        self.owner.with_configuration_container_fields(&mut|fields|visit(match self.member{
            ConfigurationContainerMember::Requested=>&mut fields.requested_override,
            ConfigurationContainerMember::RequestsTemporary=>&mut fields.requests_tmp,
            ConfigurationContainerMember::Resolved=>&mut fields.resolved_override,
            ConfigurationContainerMember::ResolvedTemporary=>&mut fields.resolved_temporary,
            ConfigurationContainerMember::Merged=>&mut fields.merged_override,
            ConfigurationContainerMember::Full=>unreachable!("Full uses its same final Reference after the container loan"),
        }))
    }
}
/// Synchronous strong loan of the same actual tree container. This metadata
/// carries neither copied Configuration nor a second configuration authority.
#[derive(Clone)]
pub(in crate::window_manager) struct ConfigurationTreeSource {
    owner:Arc<dyn ConfigurationContainerFieldAccess+Send+Sync>,
    member:ConfigurationContainerMember,
}
impl ConfigurationTreeSource {
    pub(in crate::window_manager) fn new(owner:Arc<dyn ConfigurationContainerFieldAccess+Send+Sync>,member:ConfigurationContainerMember)->Self{Self{owner,member}}
    pub(in crate::window_manager) fn task(owner:Arc<crate::window_manager::task::Task>,member:ConfigurationContainerMember)->Self{Self::new(owner,member)}
}
impl ConfigurationFieldAccess for ConfigurationTreeSource {
    fn with_configuration_fields(&self,visit:&mut dyn FnMut(&mut Configuration))->Result<(),CallbackFailure>{
        ConfigurationContainerMemberFields::new(self.owner.as_ref(),self.member).with_configuration_fields(visit)
    }
}

fn read_container<T>(owner:&dyn ConfigurationContainerFieldAccess,mut read:impl FnMut(&mut ConfigurationContainerState)->T)->Result<T,CallbackFailure>{
    let mut value=None;owner.with_configuration_container_fields(&mut|fields|value=Some(read(fields)))?;
    value.ok_or_else(||CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,"ConfigurationContainer omitted its actual field visit")))
}
pub(in crate::window_manager) fn read_configuration<T>(fields:&dyn ConfigurationFieldAccess,mut read:impl FnMut(&mut Configuration)->T)->Result<T,CallbackFailure>{
    let mut value=None;fields.with_configuration_fields(&mut|fields|value=Some(read(fields)))?;
    value.ok_or_else(||CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,"Configuration member omitted its actual field visit")))
}
/// Original updateRequestedOverrideConfiguration: equals -> bool commit -> setTo
/// -> conditional max-bounds suffix. Earlier source fix-ups and writes survive CF.
pub(in crate::window_manager) fn update_requested_override_from_fields(owner:&dyn ConfigurationContainerFieldAccess,
    source:&dyn ConfigurationFieldAccess,provides_max_bounds:&mut dyn FnMut()->Result<bool,CallbackFailure>)->Result<(),CallbackFailure>{
    let target=ConfigurationContainerMemberFields::new(owner,ConfigurationContainerMember::Requested);
    crate::native_configuration_container::update_requested_override(&target,source,
        &mut|value|read_container(owner,|fields|fields.has_requested_override=value),
        &mut||read_container(owner,|fields|fields.has_requested_override),provides_max_bounds)
}
/// Original mRequestsTmpConfig.setTo followed by caller's primitive request edit.
/// The actual virtual/requested callback then uses this same member as source.
pub(in crate::window_manager) fn prepare_requests_temporary(owner:&dyn ConfigurationContainerFieldAccess)->Result<(),CallbackFailure>{
    let source=ConfigurationContainerMemberFields::new(owner,ConfigurationContainerMember::Requested);
    let target=ConfigurationContainerMemberFields::new(owner,ConfigurationContainerMember::RequestsTemporary);
    set_to_fields_original(&target,&source)
}

/// Each phase preserves original setTo/updateFrom order. No enclosing storage
/// loan survives into Core locale, error construction, callbacks or retirement.
pub(in crate::window_manager) fn save_previous_resolution(owner:&dyn ConfigurationContainerFieldAccess)->Result<(),CallbackFailure>{
    crate::native_configuration_container::save_previous_resolution(&ConfigurationContainerMemberFields::new(owner,ConfigurationContainerMember::ResolvedTemporary),
        &ConfigurationContainerMemberFields::new(owner,ConfigurationContainerMember::Resolved))
}
pub(in crate::window_manager) fn resolve_requested_override(owner:&dyn ConfigurationContainerFieldAccess)->Result<(),CallbackFailure>{
    crate::native_configuration_container::resolve_requested_override(&ConfigurationContainerMemberFields::new(owner,ConfigurationContainerMember::Resolved),
        &ConfigurationContainerMemberFields::new(owner,ConfigurationContainerMember::Requested))
}
pub(in crate::window_manager) fn commit_resolved_parent(owner:&dyn ConfigurationContainerFieldAccess,parent_full:&dyn ConfigurationFieldAccess)->Result<(),CallbackFailure>{
    crate::native_configuration_container::commit_resolved_parent(&ConfigurationContainerMemberFields::new(owner,ConfigurationContainerMember::Full),parent_full,
        &ConfigurationContainerMemberFields::new(owner,ConfigurationContainerMember::Resolved))
}
pub(in crate::window_manager) fn begin_parent_configuration(owner:&dyn ConfigurationContainerFieldAccess,parent_full:&dyn ConfigurationFieldAccess)->Result<(),CallbackFailure>{
    save_previous_resolution(owner)?;resolve_requested_override(owner)?;commit_resolved_parent(owner,parent_full)
}
pub(in crate::window_manager) fn apply_merged_parent(owner:&dyn ConfigurationContainerFieldAccess,parent_merged:Option<&dyn ConfigurationFieldAccess>)->Result<(),CallbackFailure>{
    crate::native_configuration_container::apply_merged_parent(&ConfigurationContainerMemberFields::new(owner,ConfigurationContainerMember::Merged),parent_merged,
        &ConfigurationContainerMemberFields::new(owner,ConfigurationContainerMember::Resolved))
}
pub(in crate::window_manager) fn resolved_override_changed(owner:&dyn ConfigurationContainerFieldAccess)->Result<bool,CallbackFailure>{
    crate::native_configuration_container::resolved_override_changed(&ConfigurationContainerMemberFields::new(owner,ConfigurationContainerMember::ResolvedTemporary),
        &ConfigurationContainerMemberFields::new(owner,ConfigurationContainerMember::Resolved))
}

/// Original listener delivery after merged children, before full child dispatch.
pub(in crate::window_manager) fn dispatch_configuration_listeners(owner:&dyn ConfigurationContainerFieldAccess)->Result<(),CallbackFailure>{
    if resolved_override_changed(owner)?{
        let count=read_container(owner,|fields|fields.change_listener_count())?;
        for index in (0..count).rev(){
            let listener=read_container(owner,|fields|fields.change_listener_at(index))?.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            listener.on_requested_override_configuration_changed(&ConfigurationContainerMemberFields::new(owner,ConfigurationContainerMember::Resolved))?;
        }
    }
    let count=read_container(owner,|fields|fields.change_listener_count())?;
    for index in (0..count).rev(){
        let listener=read_container(owner,|fields|fields.change_listener_at(index))?.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
        listener.on_merged_override_configuration_changed(&ConfigurationContainerMemberFields::new(owner,ConfigurationContainerMember::Merged))?;
    }Ok(())
}


impl ConfigurationContainerFieldAccess for super::RootWindowContainer {
    fn with_configuration_container_fields(&self,visit:&mut dyn FnMut(&mut ConfigurationContainerState))->Result<(),CallbackFailure>{
        let visited={let mut storage=self.base.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(base)=storage.as_mut(){visit(&mut base.configuration);true}else{false}};
        if visited{Ok(())}else{Err(native_throwable_sdk::null_pointer_failure())}
    }
}

impl ConfigurationContainerFieldAccess for crate::window_manager::window_token::WindowToken {
    fn with_configuration_container_fields(&self,visit:&mut dyn FnMut(&mut ConfigurationContainerState))->Result<(),CallbackFailure>{
        self.fields(|state|visit(state.container.configuration_container_fields()))
    }
}
