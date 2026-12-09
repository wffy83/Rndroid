// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Shared WindowContainer sync operations on the original WMS subtree.

use crate::window_manager::{
    blast_sync_engine::BlastSyncEngine,
    display_area::{ordering_failure, AreaParent, DisplayAreaObject, PendingTransactionLease,
        WindowContainerState},
};
use crate::native_activity_task_manager::{ActivityTaskSyncGroup, ActivityTaskSyncMember};
use native_framework::{native_handler_runtime::CallbackFailure, native_surface_control_client::Transaction};
use std::sync::Arc;

pub(in crate::window_manager) type Result<T = ()> = std::result::Result<T, CallbackFailure>;
pub(in crate::window_manager) const SYNC_NONE: i32 = 0;
pub(in crate::window_manager) const WAITING_FOR_DRAW: i32 = 1;
pub(in crate::window_manager) const METHOD_BLAST: i32 = 1;

/// Uses the concrete owner of the embedded WindowContainer fields. A retained
/// WindowState lease is required when a child escapes this traversal.
pub(in crate::window_manager) fn sync_member(child: Arc<dyn DisplayAreaObject>) -> Result<Arc<dyn ActivityTaskSyncMember>> {
    if let Some(task) = child.clone().as_task() { return Ok(task); }
    if let Some(activity) = child.clone().as_activity_record() { return Ok(activity); }
    if let Some(area) = child.clone().as_display_area() { return Ok(area); }
    if let Some(area) = child.clone().as_task_display_area() { return Ok(area); }
    if let Some(ime) = child.clone().as_ime_container() { return Ok(ime); }
    if let Some(token) = child.clone().as_non_activity_window_token() { return Ok(token); }
    if let Some(window) = child.as_window_state() {
        return Ok(Arc::new(window.retained_window_reference()));
    }
    Err(ordering_failure("WindowContainer sync receiver has no concrete participant binding"))
}

/// Implement WindowContainer's inherited BLAST behavior for concrete owners
/// that use the base sync callbacks. Activity, Task and WindowState keep their
/// own overrides.
pub(in crate::window_manager) trait InheritedContainerSync: ContainerSync + Send + Sync + 'static {
    fn inherited_sync_identity_hash(&self) -> i32;
    fn inherited_sync_name(&self) -> Result<Vec<u16>>;
    fn inherited_sync_visibility(&self) -> Result<bool>;
    fn inherited_sync_fills_parent(&self) -> bool;
    fn draws_independently_during_rotation(&self) -> Result<bool> { Ok(false) }
}

macro_rules! inherited_sync_member {
    ($owner:ty) => {
        impl ActivityTaskSyncMember for $owner {
            fn sync_identity(&self) -> *const () {
                (self as *const Self).cast()
            }
            fn sync_identity_hash(&self) -> i32 {
                self.inherited_sync_identity_hash()
            }
            fn sync_object_to_string(&self) -> Result<Vec<u16>> {
                self.inherited_sync_name()
            }
            fn is_sync_window_state(&self) -> bool {
                false
            }
            fn is_sync_visible_requested(&self) -> Result<bool> {
                self.inherited_sync_visibility()
            }
            fn sync_fills_parent(&self) -> Result<bool> {
                Ok(self.inherited_sync_fills_parent())
            }
            fn own_sync_group(&self) -> Result<Option<Arc<dyn ActivityTaskSyncGroup>>> {
                self.container_own_group()
            }
            fn inherited_sync_group(&self) -> Result<Option<Arc<dyn ActivityTaskSyncGroup>>> {
                self.container_get_group()
            }
            fn set_sync_group(&self, group: Arc<dyn ActivityTaskSyncGroup>, replace: bool) -> Result {
                self.set_container_group(group, replace)
            }
            fn prepare_sync(&self) -> Result<bool> {
                if self.draws_independently_during_rotation()? { return Ok(false); }
                self.prepare_container_sync()
            }
            fn is_sync_finished(&self, group: &dyn ActivityTaskSyncGroup) -> Result<bool> {
                // The display sync can traverse an omitted token. This token's
                // redraw depends on the start commit, so it cannot gate it.
                if self.draws_independently_during_rotation()?
                    && self.with_sync_container(|state| state.sync_state())? == SYNC_NONE {
                    return Ok(true);
                }
                self.container_sync_finished(group)
            }
            fn finish_sync(&self, transaction: &mut Transaction, group: &dyn ActivityTaskSyncGroup,
                cancel: bool) -> Result {
                self.finish_container_sync(transaction, group, cancel)
            }
            fn wait_for_sync_commit(&self, awaiting: &mut Vec<Arc<dyn ActivityTaskSyncMember>>) -> Result {
                self.wait_for_container_commit(awaiting)
            }
            fn on_sync_committed(&self, transaction: &mut Transaction) -> Result {
                self.finish_container_commit(transaction)
            }
        }
    };
}

inherited_sync_member!(crate::window_manager::display_content::DisplayContent);
inherited_sync_member!(crate::window_manager::display_content::ImeContainer);
inherited_sync_member!(crate::window_manager::display_area::DisplayAreaNode);
inherited_sync_member!(crate::window_manager::display_area::TaskDisplayArea);
inherited_sync_member!(crate::window_manager::window_token::WindowToken);

pub(in crate::window_manager) trait ContainerSync {
    fn with_sync_container<T>(&self, body: impl FnOnce(&mut WindowContainerState) -> T) -> Result<T>;
    fn sync_children(&self) -> Result<Vec<Arc<dyn DisplayAreaObject>>>;
    fn sync_parent(&self) -> Option<AreaParent>;
    fn retained_sync_member(&self) -> Result<Arc<dyn ActivityTaskSyncMember>>;

    fn sync_transaction_for_detaching_child(&self) -> Result<Option<Arc<std::sync::Mutex<Option<Transaction>>>>>
    {
        self.with_sync_container(|state| {
            if state.sync_state() == SYNC_NONE {
                None
            } else {
                Some(state.local_sync_transaction())
            }
        })
    }

    fn container_own_group(&self) -> Result<Option<Arc<dyn ActivityTaskSyncGroup>>> {
        self.with_sync_container(|state| state.own_sync_group())
    }

    fn container_get_group(&self) -> Result<Option<Arc<dyn ActivityTaskSyncGroup>>> {
        let own = self.container_own_group()?;
        if own.is_some() { return Ok(own); }
        self.sync_parent().map_or(Ok(None), |parent| parent.inherited_sync_group())
    }

    fn set_container_group(&self, group: Arc<dyn ActivityTaskSyncGroup>, replace: bool) -> Result {
        if !replace {
            if let Some(old) = self.container_own_group()?.filter(|old| old.sync_id() != group.sync_id()) {
                let mut message: Vec<u16> = format!(
                    "Can't sync on 2 groups simultaneously currentSyncId={} newSyncId={} wc=",
                    old.sync_id(), group.sync_id()).encode_utf16().collect();
                message.extend(self.retained_sync_member()?.sync_object_to_string()?);
                return Err(native_throwable_sdk::illegal_state_message(Some(&message)));
            }
        }
        self.with_sync_container(|state| state.replace_sync_group(group))
    }

    fn prepare_container_sync(&self) -> Result<bool> {
        if self.with_sync_container(|state| state.sync_state())? != SYNC_NONE { return Ok(false); }
        for child in self.sync_children()?.into_iter().rev() {
            sync_member(child)?.prepare_sync()?;
        }
        self.with_sync_container(WindowContainerState::prepare_sync_ready)?;
        Ok(true)
    }

    fn container_sync_finished(&self, group: &dyn ActivityTaskSyncGroup) -> Result<bool>
    where Self: ActivityTaskSyncMember {
        if !self.is_sync_visible_requested()? { return Ok(true); }
        if self.with_sync_container(|state| state.sync_state())? == SYNC_NONE { self.prepare_sync()?; }
        if self.with_sync_container(|state| state.sync_state())? == WAITING_FOR_DRAW { return Ok(false); }
        for child in self.sync_children()?.into_iter().rev() {
            let child = sync_member(child)?;
            let done = BlastSyncEngine::group_is_ignoring(group, child.as_ref())?
                || child.is_sync_finished(group)?;
            if !done { return Ok(false); }
            if child.is_sync_visible_requested()? && child.sync_fills_parent()? { break; }
        }
        Ok(true)
    }

    fn finish_container_sync(&self, transaction: &mut Transaction, group: &dyn ActivityTaskSyncGroup,
        cancel: bool) -> Result {
        if self.with_sync_container(|state| state.sync_state())? == SYNC_NONE { return Ok(()); }
        if self.container_get_group()?.is_some_and(|own| own.sync_id() != group.sync_id()) {
            return Ok(());
        }
        let owner = self.with_sync_container(|state| state.local_sync_transaction())?;
        {
            let mut local = PendingTransactionLease::new(owner).map_err(ordering_failure)?;
            transaction.merge(local.transaction());
        }
        for child in self.sync_children()?.into_iter().rev() {
            sync_member(child)?.finish_sync(transaction, group, cancel)?;
        }
        if cancel {
            if let Some(own) = self.container_own_group()? {
                BlastSyncEngine::cancel_member(own.as_ref(), &self.retained_sync_member()?)?;
            }
        }
        self.with_sync_container(WindowContainerState::finish_sync_fields)
    }

    fn wait_for_container_commit(&self, awaiting: &mut Vec<Arc<dyn ActivityTaskSyncMember>>) -> Result {
        let member = self.retained_sync_member()?;
        if awaiting.iter().any(|other| member.sync_identity() == other.sync_identity()) {
            return Ok(());
        }
        self.with_sync_container(WindowContainerState::add_sync_commit_depth)?;
        let hash = member.sync_identity_hash();
        let index = awaiting.iter().position(|other| other.sync_identity_hash() > hash).unwrap_or(awaiting.len());
        awaiting.insert(index, member);
        for child in self.sync_children()?.into_iter().rev() {
            sync_member(child)?.wait_for_sync_commit(awaiting)?;
        }
        Ok(())
    }

    fn finish_container_commit(&self, transaction: &mut Transaction) -> Result {
        if self.with_sync_container(WindowContainerState::retire_sync_commit_depth)? {
            let owner = self.with_sync_container(|state| state.local_sync_transaction())?;
            let mut local = PendingTransactionLease::new(owner).map_err(ordering_failure)?;
            transaction.merge(local.transaction());
        }
        Ok(())
    }
}
