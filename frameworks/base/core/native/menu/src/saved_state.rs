// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/view/menu/MenuBuilder.java
//   Copyright (C) 2006 The Android Open Source Project

//! MenuBuilder's original presenter and action View state in the caller's Bundle.
use super::{MenuBuilder, Presenter, Result};
use crate::{
    native_abs_saved_state::{SavedState, SavedStateCreator}, native_bundle_object::BundleReference,
    native_sparse_array::SparseArray, native_view::HierarchyState,
};
use std::{borrow::Cow, sync::{Arc, Mutex}};

const PRESENTER_KEY: &str = "android:menu:presenters";
const ACTION_VIEW_STATES_KEY: &str = "android:menu:actionviewstates";
const EXPANDED_ACTION_VIEW_ID: &str = "android:menu:expandedactionview";

impl MenuBuilder {
    fn action_view_states_key(&self) -> Option<Cow<'static, str>> {
        if self.parent.is_none() {
            return Some(Cow::Borrowed(ACTION_VIEW_STATES_KEY));
        }
        let id = self.parent_item().map_or(0, |item| item.id());
        (id != 0).then(|| Cow::Owned(format!("{ACTION_VIEW_STATES_KEY}:{id}")))
    }

    pub(crate) fn save_presenter_states(&self, out: &BundleReference) -> Result<()> {
        if self.fields().presenters.is_none() {
            return Ok(());
        }
        let mut states = SparseArray::new();
        for presenter in self.registered_presenters() {
            let id = presenter.id();
            if id > 0 {
                if let Some(state) = presenter.save_instance_state()? {
                    drop(states.put(id, state)?);
                }
            }
        }
        out.put_sparse_saved_states(Some(PRESENTER_KEY), Some(Arc::new(Mutex::new(states))))
    }

    pub(crate) fn read_presenter_states(
        from: &BundleReference,
        creator: &dyn SavedStateCreator,
    ) -> Result<Option<HierarchyState>> {
        from.get_sparse_saved_states(PRESENTER_KEY, creator)
    }

    /// Deliver to the original registered presenters in registration order.
    /// A caller may defer a saved entry until its actual menu View exists.
    pub(crate) fn restore_presenter_states(
        &self,
        pending: &mut SparseArray<SavedState>,
        ready: impl Fn(i32, &Arc<dyn Presenter>) -> bool,
    ) -> Result<()> {
        for presenter in self.registered_presenters() {
            let id = presenter.id();
            if id <= 0 { continue; }
            let Some(state) = pending.get(id) else { continue; };
            let registered = self.fields().presenters.as_ref().is_some_and(|registrations| {
                registrations.iter().any(|member| std::ptr::addr_eq(member.as_ptr(), Arc::as_ptr(&presenter)))
            });
            if !registered || !ready(id, &presenter) || !presenter.has_restore_target() { continue; }
            presenter.restore_instance_state(&state.rooted()?)?;
            drop(pending.remove_return_old(id));
        }
        Ok(())
    }

    /// # Safety
    /// The active menu, action Views and original callbacks remain on their owner.
    pub(crate) unsafe fn save_action_view_states(&self, out: &BundleReference) -> Result<()> {
        let mut states: Option<HierarchyState> = None;
        for index in 0..self.size() {
            let item = self.item(index as i32)?;
            if let Some(view) = item
                .action_view()?
                .filter(|view| view.inherited_view().id() != -1)
            {
                let states = states.get_or_insert_with(|| Arc::new(Mutex::new(SparseArray::new())));
                let view = view.rooted()?;
                unsafe {
                    view.allocation()?
                        .dispatch_save_instance_state(Some(states))?
                };
                if item.is_action_view_expanded() {
                    out.put_int(Some(EXPANDED_ACTION_VIEW_ID), item.id())?;
                }
            }
            if let Some(submenu) = item.submenu() {
                unsafe { submenu.save_action_view_states(out)? };
            }
        }
        if let Some(states) = states {
            let key = self.action_view_states_key();
            out.put_sparse_saved_states(key.as_deref(), Some(states))?;
        }
        Ok(())
    }

    /// # Safety
    /// The actual View hierarchy and its state CREATOR remain on the original UI owner.
    pub(crate) unsafe fn restore_action_view_states(
        &self,
        from: Option<&BundleReference>,
        creator: &dyn SavedStateCreator,
    ) -> Result<()> {
        let Some(from) = from else {
            return Ok(());
        };
        let key = self.action_view_states_key();
        let states = from.get_nullable_sparse_saved_states(key.as_deref(), creator)?;
        for index in 0..self.size() {
            let item = self.item(index as i32)?;
            if let Some(view) = item
                .action_view()?
                .filter(|view| view.inherited_view().id() != -1)
            {
                let view = view.rooted()?;
                unsafe {
                    view.allocation()?
                        .dispatch_restore_instance_state(states.as_ref())?
                };
            }
            if let Some(submenu) = item.submenu() {
                unsafe { submenu.restore_action_view_states(Some(from), creator)? };
            }
        }
        let expanded_id = from.get_int(EXPANDED_ACTION_VIEW_ID, 0)?;
        if expanded_id > 0 {
            if let Some(item) = self.find_item(expanded_id) {
                item.expand_action_view()?;
            }
        }
        Ok(())
    }
}
