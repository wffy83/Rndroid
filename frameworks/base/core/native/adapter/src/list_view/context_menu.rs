// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! AbsListView's ordinary context menu from a row, coordinates, or the View parent path.
use super::{ListView, Result, INVALID_POSITION};
use crate::{native_adapter::context_menu_info::AdapterContextMenuInfo, native_view::ViewReference};
use std::sync::Arc;

impl ListView {
    pub(crate) fn context_menu_info(&self) -> Option<Arc<AdapterContextMenuInfo>> {
        self.state().context_menu_info.clone()
    }

    fn set_row_context(&self, row: Option<&ViewReference>, position: i32, id: i64) {
        let info = AdapterContextMenuInfo::for_list(self.base.view(), row, position, id);
        let previous = self.state().context_menu_info.replace(info);
        drop(previous);
    }

    pub(super) unsafe fn show_long_press_context(
        &self, row: Option<&ViewReference>, position: i32, id: i64, point: Option<[f32; 2]>,
    ) -> Result<bool> {
        self.set_row_context(row, position, id);
        let view = self.base.view().reference()?;
        let receiver = view.allocation()?;
        unsafe { self.base.group().show_context_menu_for_child_super(receiver.as_ref(), Some(&view), point) }
    }

    pub(crate) unsafe fn show_list_context_menu(&self, view: &ViewReference, point: Option<[f32; 2]>) -> Result<bool> {
        let [x, y] = point.unwrap_or_default();
        let position = unsafe { self.point_to_position(x as i32, y as i32)? };
        if position != INVALID_POSITION {
            let id = self.binding.required_adapter()?.item_id(position)?;
            if let Some(row) = self.child(position.wrapping_sub(self.base.first_visible_position()))? {
                self.set_row_context(Some(&row), position, id);
                let receiver = view.allocation()?;
                return unsafe { self.base.group().show_context_menu_for_child_super(receiver.as_ref(), Some(view), point) };
            }
        }
        unsafe { view.view().show_context_menu_super(view, point) }
    }

    pub(crate) unsafe fn show_row_context_menu(&self, child: Option<&ViewReference>, point: Option<[f32; 2]>) -> Result<bool> {
        if point.is_none() && self.base.group().is_showing_context_menu_with_coords() {
            return Ok(false);
        }
        let position = self.base.position_for_view(child)?;
        if position < 0 {
            return Ok(false);
        }
        let id = self.binding.required_adapter()?.item_id(position)?;
        if let Some(listener) = self.base.on_item_long_click_listener() {
            if listener.on_item_long_click(&self.base.view().reference()?, child, position, id)? {
                return Ok(true);
            }
        }
        let row = self.child(position.wrapping_sub(self.base.first_visible_position()))?;
        self.set_row_context(row.as_ref(), position, id);
        let receiver = self.base.view().reference()?.allocation()?;
        unsafe { self.base.group().show_context_menu_for_child_super(receiver.as_ref(), child, point) }
    }
}
