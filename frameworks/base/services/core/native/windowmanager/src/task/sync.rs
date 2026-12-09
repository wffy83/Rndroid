// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original WindowContainer sync methods on the same Task subtree.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Task, TaskDisplayAreaTask, task_boundary, DisplayAreaObject, AreaParent,
    CallbackFailure, Transaction, WindowContainerState};
use crate::window_manager::window_container_sync::ContainerSync;
use crate::native_activity_task_manager::{ActivityTaskSyncGroup, ActivityTaskSyncMember};
use std::sync::Arc;

impl Task {
    pub(in crate::window_manager) fn original_object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        if let Some(string) = self.string_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone() {
            return Ok(string);
        }
        let mut string:Vec<u16>=format!("Task{{{:x} #",self.original_identity_hash_code() as u32).to_utf16_vec();
        let id={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_ref().map(|fields|fields.id)}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        string.extend(id.to_string().encode_utf16());string.extend(" type=".encode_utf16());
        let kind = match self.activity_type() {
            0 => "undefined".to_owned(), 1 => "standard".to_owned(), 2 => "home".to_owned(),
            3 => "recents".to_owned(), 4 => "assistant".to_owned(), 5 => "dream".to_owned(),
            other => other.to_string(),
        };
        string.extend(kind.encode_utf16());
        let affinity={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.as_ref().map(|fields|fields.affinity.clone())}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(affinity) = affinity {
            string.extend(" A=".encode_utf16()); string.extend(affinity.encode_utf16());
        } else {
            let intent={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.as_ref().map(|fields|fields.base_intent.clone())}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let component = intent.as_ref().and_then(|intent| intent.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).value.component.clone());
            if let Some(component) = component {
                string.extend(" I=".encode_utf16());
                string.extend(component.flatten_to_short_string().encode_utf16());
            } else {
                let affinity_intent={let fields=self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.as_ref().map(|fields|fields.affinity_intent.clone())}.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if let Some(component)=affinity_intent.as_ref().and_then(|intent|intent.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).value.component.clone()){
                    string.extend(" aI=".encode_utf16());string.extend(component.flatten_to_short_string().encode_utf16());
                }
            }
        }
        string.push('}' as u16);
        *self.string_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(string.clone());
        Ok(string)
    }
    fn task_fragment_ready_to_transit(&self) -> Result<bool, CallbackFailure> {
        let (organizer, removal, embedded, cleared_pip) = {
            let fragment = self.fragment.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let fragment = fragment.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            (fragment.task_fragment_organizer.clone(), fragment.is_removal_requested,
                fragment.is_embedded, fragment.cleared_task_for_pip)
        };
        if organizer.is_none() { return Ok(true); }
        if self.activities_top_to_bottom().map_err(task_boundary)?.iter()
            .any(|activity| !activity.is_finishing()) || removal { return Ok(true); }
        if embedded && self.windowing_mode_for_launch()? == 2 { return Ok(true); }
        if cleared_pip && !self.visible_requested().map_err(task_boundary)? { return Ok(true); }
        Ok(false)
    }
    fn sync_field<T>(&self, call: impl FnOnce(&mut WindowContainerState) -> T)
        -> Result<T, CallbackFailure> {
        let mut fields = self.superclass.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(call(fields.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?))
    }
    fn sync_proto(&self, hash: i32, first: Vec<u16>) -> Result<(), CallbackFailure> {
        native_framework::native_protolog_owner::verbose_wm_debug_sync_engine_strings(hash,
            &[Some(&first), Some(&self.original_object_to_string()?)])
    }
}
impl ContainerSync for Task {
    fn with_sync_container<T>(&self, body: impl FnOnce(&mut WindowContainerState) -> T)
        -> Result<T, CallbackFailure> {
        self.sync_field(body)
    }
    fn sync_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>, CallbackFailure> {
        self.children_for_ordering()
    }
    fn sync_parent(&self) -> Option<AreaParent> { self.parent_for_ordering() }
    fn retained_sync_member(&self) -> Result<Arc<dyn ActivityTaskSyncMember>, CallbackFailure> {
        Ok(self.self_reference.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }
}
impl ActivityTaskSyncMember for Task {
    fn sync_identity(&self) -> *const () { (self as *const Task).cast() }
    fn sync_identity_hash(&self) -> i32 { self.original_identity_hash_code() }
    fn sync_object_to_string(&self) -> Result<Vec<u16>, CallbackFailure> { self.original_object_to_string() }
    fn is_sync_window_state(&self) -> bool { false }
    fn is_sync_visible_requested(&self) -> Result<bool, CallbackFailure> {
        self.visible_requested().map_err(task_boundary)
    }
    fn sync_fills_parent(&self) -> Result<bool, CallbackFailure> {
        self.fills_parent_for_configuration()
    }
    fn own_sync_group(&self) -> Result<Option<Arc<dyn ActivityTaskSyncGroup>>, CallbackFailure> {
        self.container_own_group()
    }
    fn inherited_sync_group(&self) -> Result<Option<Arc<dyn ActivityTaskSyncGroup>>, CallbackFailure> {
        self.container_get_group()
    }
    fn set_sync_group(&self, group: Arc<dyn ActivityTaskSyncGroup>, replace: bool)
        -> Result<(), CallbackFailure> {
        if native_framework::native_protolog_owner::wm_debug_sync_engine_enabled() {
            self.sync_proto(959486822, group.sync_id().to_string().to_utf16_vec())?;
        }
        self.set_container_group(group, replace)
    }
    fn prepare_sync(&self) -> Result<bool, CallbackFailure> { self.prepare_container_sync() }
    fn is_sync_finished(&self, group: &dyn ActivityTaskSyncGroup) -> Result<bool, CallbackFailure> {
        if !self.container_sync_finished(group)? { return Ok(false); }
        self.task_fragment_ready_to_transit()
    }
    fn finish_sync(&self, transaction: &mut Transaction, group: &dyn ActivityTaskSyncGroup, cancel: bool)
        -> Result<(), CallbackFailure> {
        if self.sync_field(|fields| fields.sync_state())? != 0
            && self.inherited_sync_group()?.is_none_or(|own| own.sync_id() == group.sync_id())
            && native_framework::native_protolog_owner::wm_debug_sync_engine_enabled() {
            self.sync_proto(371173718, if cancel { "true" } else { "false" }.to_utf16_vec())?;
        }
        self.finish_container_sync(transaction, group, cancel)
    }
    fn wait_for_sync_commit(&self, awaiting: &mut Vec<Arc<dyn ActivityTaskSyncMember>>)
        -> Result<(), CallbackFailure> {
        self.wait_for_container_commit(awaiting)
    }
    fn on_sync_committed(&self, transaction: &mut Transaction) -> Result<(), CallbackFailure> {
        self.finish_container_commit(transaction)
    }
}
