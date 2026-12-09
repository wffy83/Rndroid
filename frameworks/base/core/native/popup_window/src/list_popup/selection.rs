// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ListPopupWindow.java
//   Copyright (C) 2010 The Android Open Source Project

//! ListPopupWindow selection and listeners use the resident DropDownListView.
use super::{ListPopupWindow, Result, INVALID_POSITION};
use crate::{
    native_adapter::{list_view::ListView, AdapterItem, ItemSelectedListener},
    native_view::{ViewObject, ViewReference},
};
use std::sync::{Arc, Weak};

const INVALID_ROW_ID: i64 = i64::MIN;

impl ListPopupWindow {
    pub(crate) fn list(&self) -> Option<Arc<ListView>> {
        self.fields().list.clone()
    }

    pub(super) fn require_list(&self) -> Result<Arc<ListView>> {
        self.list().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(super) fn shown_list(&self) -> Option<Arc<ListView>> {
        if self.popup.is_showing() {
            self.list()
        } else {
            None
        }
    }

    pub(super) fn install_selection_visibility(&self) -> Result<()> {
        self.require_list()?.set_dropdown_item_selected_listener(
            Arc::new(SelectionVisibility(self.same.clone())));
        Ok(())
    }

    pub(crate) fn set_selection(&self, position: i32) -> Result<()> {
        if let Some(list) = self.shown_list() {
            list.check_dropdown_selection(position)?;
        }
        Ok(())
    }

    pub(super) fn clear_list_selection(&self) -> Result<()> {
        if let Some(list) = self.list() {
            crate::native_view::object_owner::check_ui_owner(list.inherited_view().as_ref())?;
            list.clear_dropdown_selection()?;
        }
        Ok(())
    }

    pub(super) fn perform_item_click(&self, position: i32) -> Result<bool> {
        if !self.is_showing() {
            return Ok(false);
        }
        let listener = self.fields().item_click.clone();
        if let Some(listener) = listener {
            let list = self.require_list()?;
            let child = list.dropdown_row(position)?;
            let adapter = list
                .dropdown_adapter()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let id = adapter.item_id(position)?;
            listener.on_item_click(
                &list.inherited_view().reference()?,
                child.as_ref(),
                position,
                id,
            )?;
        }
        Ok(true)
    }

    pub(super) fn selected_item(&self) -> Result<Option<AdapterItem>> {
        if !self.is_showing() { return Ok(None); }
        self.require_list()?.dropdown_selected_item()
    }

    pub(super) fn selection_identity(&self) -> Result<(i32, i64)> {
        if !self.is_showing() { return Ok((INVALID_POSITION, INVALID_ROW_ID)); }
        Ok(self.require_list()?.dropdown_selection_identity())
    }

    pub(super) fn selected_view(&self) -> Result<Option<ViewReference>> {
        if !self.is_showing() { return Ok(None); }
        self.require_list()?.dropdown_selected_view()
    }
}

struct SelectionVisibility(Weak<ListPopupWindow>);

impl ItemSelectedListener for SelectionVisibility {
    fn on_item_selected(
        &self,
        _parent: &ViewReference,
        _child: Option<&ViewReference>,
        position: i32,
        _id: i64,
    ) -> Result<()> {
        if position != INVALID_POSITION {
            if let Some(list) = self.0.upgrade().and_then(|popup| popup.list()) {
                list.set_dropdown_selection_hidden(false);
            }
        }
        Ok(())
    }

    fn on_nothing_selected(&self, _parent: &ViewReference) -> Result<()> {
        Ok(())
    }
}
