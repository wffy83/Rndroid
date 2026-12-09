// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original checked positions and stable IDs on AbsListView's single owner.

use super::{super::view::INVALID_POSITION, ListView, Result, ViewObject, ViewReference};
use super::super::list_binding::{lock, set_checked_id, CheckedIds};
use crate::{native_menu::{MenuBuilder, MenuItem},
    native_sparse_boolean_array::{Object as CheckedPositions, SparseBooleanArray},
    native_toolbar::action_mode::{Callback, StandaloneActionMode}};
use std::sync::{Arc, Weak};

const NONE: i32 = 0;
const SINGLE: i32 = 1;
const MULTIPLE: i32 = 2;
pub(super) const MULTIPLE_MODAL: i32 = 3;
const CHECK_SEARCH_DISTANCE: i32 = 20;

pub(super) trait MultiChoiceModeListener: Callback {
    unsafe fn item_checked(&self, mode: Option<&Arc<StandaloneActionMode>>, position: i32,
        id: i64, checked: bool) -> Result<()>;
}

#[derive(Default)]
pub(super) struct ChoiceActionMode {
    /// The original mode returned to this list, until replacement, destroy or list release.
    active: Option<Arc<StandaloneActionMode>>,
    listener: Option<Arc<dyn MultiChoiceModeListener>>,
    wrapper: Option<Arc<ChoiceCallback>>,
}

struct ChoiceCallback(Weak<ListView>);

impl ChoiceCallback {
    fn list(&self) -> Result<Arc<ListView>> {
        self.0.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
}

impl Callback for ChoiceCallback {
    fn active_view(&self) -> Option<Arc<dyn ViewObject>> {
        self.0.upgrade().map(|list| list as Arc<dyn ViewObject>)
    }

    unsafe fn create(&self, mode: &Arc<StandaloneActionMode>, menu: &Arc<MenuBuilder>) -> Result<bool> {
        let list = self.list()?;
        let listener = list.choice_listener().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !listener.create(mode, menu)? { return Ok(false); }
        list.base.view().set_long_clickable(false)?;
        Ok(true)
    }

    unsafe fn prepare(&self, mode: &Arc<StandaloneActionMode>, menu: &Arc<MenuBuilder>) -> Result<bool> {
        let list = self.list()?;
        let listener = list.choice_listener().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        listener.prepare(mode, menu)
    }

    unsafe fn item_clicked(&self, mode: &Arc<StandaloneActionMode>, item: &Arc<MenuItem>) -> Result<bool> {
        let list = self.list()?;
        let listener = list.choice_listener().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        listener.item_clicked(mode, item)
    }

    unsafe fn destroy(&self, mode: &Arc<StandaloneActionMode>) -> Result<()> {
        let list = self.list()?;
        let notified = list.choice_listener().ok_or_else(native_throwable_sdk::null_pointer_failure)
            .and_then(|listener| unsafe { listener.destroy(mode) });
        let retired = {
            let mut state = list.state();
            let active = &mut state.choice_action_mode.active;
            // Leave any replacement installed by a failed callback intact.
            if notified.is_err() && !active.as_ref().is_some_and(|current| Arc::ptr_eq(current, mode)) {
                return notified;
            }
            active.take()
        };
        drop(retired);
        let cleanup = (|| {
            list.binding.clear_choices();
            list.base.state().data_changed = true;
            list.base.remember_sync_state(list.as_ref())?;
            list.base.view().request_layout()?;
            list.base.view().set_long_clickable(true)
        })();
        notified.and(cleanup)
    }
}

impl ListView {
    pub(super) fn set_multi_choice_listener(&self, listener: Option<Arc<dyn MultiChoiceModeListener>>) {
        let previous = {
            let mut state = self.state();
            let mode = &mut state.choice_action_mode;
            mode.wrapper.get_or_insert_with(|| Arc::new(ChoiceCallback(self.same.clone())));
            std::mem::replace(&mut mode.listener, listener)
        };
        drop(previous);
    }

    fn choice_listener(&self) -> Option<Arc<dyn MultiChoiceModeListener>> {
        self.state().choice_action_mode.listener.clone()
    }

    pub(super) fn choice_mode_active(&self) -> Option<Arc<StandaloneActionMode>> {
        self.state().choice_action_mode.active.clone()
    }

    pub(super) fn has_active_choice_mode(&self) -> bool {
        self.state().choice_action_mode.active.is_some()
    }

    fn store_choice_action_mode(&self, mode: Option<Arc<StandaloneActionMode>>) {
        let retired = std::mem::replace(&mut self.state().choice_action_mode.active, mode);
        drop(retired);
    }

    pub(super) unsafe fn start_choice_action_mode(&self) -> Result<Option<Arc<StandaloneActionMode>>> {
        let view = self.base.view();
        let mode = if let Some(parent) = view.parent()? {
            // A missing listener is observed only if the parent reaches onCreateActionMode.
            let callback = self.state().choice_action_mode.wrapper.clone()
                .unwrap_or_else(|| Arc::new(ChoiceCallback(self.same.clone())));
            parent.start_primary_action_mode(&view.reference()?, callback)?
        } else {
            None
        };
        self.store_choice_action_mode(mode.clone());
        Ok(mode)
    }

    pub(super) fn has_choice_mode_listener(&self) -> bool { self.choice_listener().is_some() }

    pub(super) fn has_choice_mode_wrapper(&self) -> bool {
        self.state().choice_action_mode.wrapper.is_some()
    }

    fn notify_choice_change(&self, mode: Option<&Arc<StandaloneActionMode>>, position: i32,
        id: i64, checked: bool) -> Result<()> {
        let listener = self.choice_listener().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { listener.item_checked(mode, position, id, checked)?; }
        let count = self.binding.choices().checked_count;
        if count == 0 {
            unsafe { mode.ok_or_else(native_throwable_sdk::null_pointer_failure)?.finish()?; }
        }
        Ok(())
    }

    pub(in crate::native_adapter) unsafe fn set_choice_mode(&self, mode: i32) -> Result<()> {
        self.binding.choices().mode = mode;
        if let Some(previous) = self.choice_mode_active() {
            previous.finish()?;
            self.store_choice_action_mode(None);
        }
        let needs_checked_ids = {
            let mut choices = self.binding.choices();
            if choices.mode == NONE { return Ok(()); }
            choices.checked.get_or_insert_with(|| CheckedPositions::new(SparseBooleanArray::new()));
            choices.checked_ids.is_none()
        };
        if needs_checked_ids && self.binding.adapter()
            .map(|adapter| adapter.has_stable_ids()).transpose()?.unwrap_or(false) {
            let retired = self.binding.choices().checked_ids.replace(CheckedIds::default());
            drop(retired);
        }
        if self.binding.choices().mode == MULTIPLE_MODAL {
            self.binding.clear_choices();
            unsafe { self.base.view().set_long_clickable(true)? };
        }
        Ok(())
    }

    pub(super) fn checked_item_position(&self) -> Result<i32> {
        let choices = self.binding.choices();
        if choices.mode == SINGLE {
            if let Some(checked) = &choices.checked {
                let checked = checked.fields();
                if checked.size() == 1 { return checked.key_at(0); }
            }
        }
        Ok(INVALID_POSITION)
    }

    pub(super) fn item_checked(&self, position: i32) -> bool {
        let choices = self.binding.choices();
        choices.mode != NONE
            && choices
                .checked
                .as_ref()
                .is_some_and(|array| array.fields().get_default(position))
    }

    pub(super) fn checked_item_positions(&self) -> Option<Arc<CheckedPositions>> {
        let choices = self.binding.choices();
        (choices.mode != NONE).then(|| choices.checked.clone()).flatten()
    }

    pub(super) fn stable_checked_ids(&self) -> Option<CheckedIds> {
        if !self.binding.has_adapter() {
            return None;
        }
        let choices = self.binding.choices();
        if choices.mode == NONE {
            return None;
        }
        choices.checked_ids.clone()
    }

    /// ListView's deprecated query still resolves positional IDs on unstable adapters.
    pub(super) fn legacy_checked_item_ids(&self) -> Result<Vec<i64>> {
        if self.binding.adapter().map(|adapter| adapter.has_stable_ids()).transpose()?.unwrap_or(false) {
            let Some(ids) = self.stable_checked_ids() else { return Ok(Vec::new()); };
            let ids = lock(&ids);
            let mut result = Vec::new();
            result.try_reserve_exact(ids.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            result.extend(ids.iter().map(|&(id, _)| id));
            return Ok(result);
        }

        // hasStableIds can replace the adapter or the selection arrays.
        let Some(positions) = self.checked_item_positions() else { return Ok(Vec::new()); };
        let Some(adapter) = self.binding.adapter() else { return Ok(Vec::new()); };
        let count = positions.fields().size();
        let mut result = Vec::new();
        result.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for index in 0..count {
            let position = {
                let fields = positions.fields();
                if !fields.value_at(index)? { continue; }
                fields.key_at(index)?
            };
            // Compare subsequent indices against the same live array after reentry.
            result.push(adapter.item_id(position)?);
        }
        Ok(result)
    }

    fn required_checked_positions(&self) -> Result<Arc<CheckedPositions>> {
        self.binding.choices().checked.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn required_checked_ids(&self) -> Result<CheckedIds> {
        self.binding.choices().checked_ids.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn stable_choice_ids(&self) -> Result<bool> {
        let has_ids = self.binding.choices().checked_ids.is_some();
        Ok(has_ids && self.binding.required_adapter()?.has_stable_ids()?)
    }

    pub(super) fn set_item_checked(&self, position: i32, checked: bool) -> Result<()> {
        let mode = self.binding.choices().mode;
        if mode == NONE {
            return Ok(());
        }
        if mode == MULTIPLE_MODAL && checked && !self.has_active_choice_mode() {
            if !self.has_choice_mode_listener() {
                return Err(native_throwable_sdk::illegal_state_message(Some(crate::native_view::declaration_name!(
                    "AbsListView: attempted to start selection mode for CHOICE_MODE_MULTIPLE_MODAL but no choice mode callback was supplied. Call setMultiChoiceModeListener to set a callback."))));
            }
            let _ = unsafe { self.start_choice_action_mode()? };
        }
        // onCreateActionMode can change selection mode, listener and adapter.
        let mode = self.binding.choices().mode;
        let changing = if matches!(mode, MULTIPLE | MULTIPLE_MODAL) {
            let (_, changing) = self.update_multiple_choice(position, Some(checked))?;
            if self.has_active_choice_mode() {
                let id = self.binding.required_adapter()?.item_id(position)?;
                let active = self.choice_mode_active();
                self.notify_choice_change(active.as_ref(), position, id, checked)?;
            }
            changing
        } else {
            self.update_single_choice(position, checked)?
        };
        let needs_layout = {
            let mut base = self.base.state();
            let needs_layout = changing && !base.in_layout && !base.block_layout_requests;
            if needs_layout {
                base.data_changed = true;
            }
            needs_layout
        };
        if needs_layout {
            self.base.remember_sync_state(self)?;
            self.base.view().request_layout()?;
        }
        Ok(())
    }

    // A requested value comes from setItemChecked; a row click toggles the live value.
    fn update_multiple_choice(&self, position: i32, requested: Option<bool>) -> Result<(bool, bool)> {
        let (was_checked, checked) = {
            let positions = self.required_checked_positions()?;
            let mut positions = positions.fields();
            let was_checked = positions.get_default(position);
            let checked = requested.unwrap_or(!was_checked);
            positions.put(position, checked)?;
            (was_checked, checked)
        };
        // A stable-ID callback runs after the position write and before the count
        // changes. The destination is selected before getItemId, which may
        // replace the installed adapter or restore a different saved array.
        if self.stable_choice_ids()? {
            self.write_checked_id(position, checked)?;
        }
        let changed = was_checked != checked;
        if changed {
            let mut choices = self.binding.choices();
            let delta = if checked { 1 } else { -1 };
            choices.checked_count = choices.checked_count.wrapping_add(delta);
        }
        Ok((checked, changed))
    }

    fn update_single_choice(&self, position: i32, checked: bool) -> Result<bool> {
        let update_ids = self.stable_choice_ids()?;
        let was_checked = self.item_checked(position);
        if checked || was_checked {
            self.required_checked_positions()?.fields().clear();
            if update_ids {
                lock(self.required_checked_ids()?.as_ref()).clear();
            }
        }
        if checked {
            self.required_checked_positions()?.fields().put(position, true)?;
            if update_ids {
                self.write_checked_id(position, true)?;
            }
            self.binding.choices().checked_count = 1;
        } else {
            self.reset_empty_single_count()?;
        }
        Ok(was_checked != checked)
    }

    fn write_checked_id(&self, position: i32, checked: bool) -> Result<()> {
        let ids = self.binding.choices().checked_ids.clone();
        let id = self.binding.required_adapter()?.item_id(position)?;
        let ids = ids.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut ids = lock(&ids);
        set_checked_id(&mut ids, id, checked.then_some(position))
    }

    fn reset_empty_single_count(&self) -> Result<()> {
        let positions = self.required_checked_positions()?;
        let empty = {
            let positions = positions.fields();
            positions.size() == 0 || !positions.value_at(0)?
        };
        if empty { self.binding.choices().checked_count = 0; }
        Ok(())
    }

    fn select_single_on_click(&self, position: i32) -> Result<()> {
        let checked = self.required_checked_positions()?.fields().get_default(position);
        if checked { return self.reset_empty_single_count(); }
        {
            let positions = self.required_checked_positions()?;
            let mut positions = positions.fields();
            positions.clear();
            positions.put(position, true)?;
        }
        if self.stable_choice_ids()? {
            lock(self.required_checked_ids()?.as_ref()).clear();
            self.write_checked_id(position, true)?;
        }
        self.binding.choices().checked_count = 1;
        Ok(())
    }

    pub(super) unsafe fn perform_list_click(
        &self,
        row: Option<&ViewReference>,
        position: i32,
        id: i64,
    ) -> Result<bool> {
        let mode = self.binding.choices().mode;
        let mut dispatch = true;
        let multiple = mode == MULTIPLE || (mode == MULTIPLE_MODAL && self.has_active_choice_mode());
        if multiple {
            let (checked, _) = self.update_multiple_choice(position, None)?;
            if let Some(active) = self.choice_mode_active() {
                self.notify_choice_change(Some(&active), position, id, checked)?;
                dispatch = false;
            }
        } else if mode == SINGLE {
            self.select_single_on_click(position)?;
        }
        if multiple || mode == SINGLE {
            unsafe { self.update_visible_choices()? };
        }
        let dispatched = dispatch && unsafe { self.base.perform_item_click(row, position, id)? };
        Ok(mode != NONE || dispatched)
    }

    unsafe fn update_visible_choices(&self) -> Result<()> {
        let first = self.base.first_visible_position();
        let group = self.base.group();
        let count = group.child_count();
        let use_activated = self.use_activated_choices()?;
        for index in 0..count {
            group.with_child_at(index, |child| {
                let Some(child) = child else {
                    return if use_activated { Err(native_throwable_sdk::null_pointer_failure()) } else { Ok(()) };
                };
                let position = first.wrapping_add(index as i32);
                let checked = || Ok(self.required_checked_positions()?.fields().get_default(position));
                if !unsafe { crate::native_view::checkable::set(child.as_ref(), &checked)? } && use_activated {
                    unsafe { child.set_activated(checked()?)? };
                }
                Ok(())
            })?;
        }
        Ok(())
    }

    pub(super) unsafe fn apply_row_choice(
        &self,
        child: &dyn ViewObject,
        position: i32,
    ) -> Result<()> {
        {
            let choices = self.binding.choices();
            if choices.mode == NONE || choices.checked.is_none() { return Ok(()); }
        }
        let checked = || Ok(self.required_checked_positions()?.fields().get_default(position));
        if !unsafe { crate::native_view::checkable::set(child, checked)? } && self.use_activated_choices()? {
            unsafe { child.set_activated(checked()?)? };
        }
        Ok(())
    }

    fn use_activated_choices(&self) -> Result<bool> {
        let context = self
            .base
            .view()
            .context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(context.application_target_sdk()? >= 11)
    }

    pub(super) fn confirm_checked_positions(&self) -> Result<()> {
        if self.binding.choices().mode == NONE
            || !self.binding.adapter().map(|adapter| adapter.has_stable_ids()).transpose()?.unwrap_or(false) {
            return Ok(());
        }
        self.required_checked_positions()?.fields().clear();
        let mut changed = false;
        let mut index = 0;
        loop {
            let entry = lock(self.required_checked_ids()?.as_ref()).get(index).copied();
            let Some((id, previous)) = entry else { break; };
            if self.binding.required_adapter()?.item_id(previous)? == id {
                self.required_checked_positions()?.fields().put(previous, true)?;
                index += 1;
                continue;
            }
            let start = previous.wrapping_sub(CHECK_SEARCH_DISTANCE).max(0);
            let end = previous.wrapping_add(CHECK_SEARCH_DISTANCE).min(self.base.count());
            let mut found = None;
            for position in start..end {
                if self.binding.required_adapter()?.item_id(position)? == id { found = Some(position); break; }
            }

            if let Some(position) = found {
                self.required_checked_positions()?.fields().put(position, true)?;
                let ids = self.required_checked_ids()?;
                let mut ids = lock(&ids);
                let entry = ids.get_mut(index)
                    .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index as i32))?;
                entry.1 = position;
                index += 1;
            } else {
                set_checked_id(&mut lock(self.required_checked_ids()?.as_ref()), id, None)?;
                {
                    let mut choices = self.binding.choices();
                    choices.checked_count = choices.checked_count.wrapping_sub(1);
                }
                changed = true;
                if let Some(mode) = self.choice_mode_active().filter(|_| self.has_choice_mode_wrapper()) {
                    self.notify_choice_change(Some(&mode), previous, id, false)?;
                }
            }
        }
        if changed {
            if let Some(mode) = self.choice_mode_active() { unsafe { mode.invalidate()?; } }
        }
        Ok(())
    }
}
