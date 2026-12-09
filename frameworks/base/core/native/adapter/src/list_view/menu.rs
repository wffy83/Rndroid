// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/MenuPopupWindow.java
//   Copyright (C) 2015 The Android Open Source Project

//! MenuDropDownListView adds submenu navigation to the real DropDownListView.
use super::{ListView, Result, INVALID_POSITION};
use crate::{
    native_menu::{MenuBuilder, MenuItem},
    native_motion_event::MotionEvent,
};
use std::sync::{Arc, Mutex, PoisonError, Weak};

pub(crate) trait MenuHoverListener: Send + Sync {
    fn enter(&self, menu: &Arc<MenuBuilder>, item: &Arc<MenuItem>) -> Result<()>;
    fn exit(&self, menu: &Arc<MenuBuilder>, item: &Arc<MenuItem>) -> Result<()>;
}

pub(super) struct MenuNavigation {
    advance_key: i32,
    retreat_key: i32,
    listener: Weak<dyn MenuHoverListener>,
    hovered_item: Mutex<Option<Arc<MenuItem>>>,
}

impl MenuNavigation {
    pub(super) fn new(rtl: bool, listener: Weak<dyn MenuHoverListener>) -> Arc<Self> {
        let [advance_key, retreat_key] = if rtl { [21, 22] } else { [22, 21] };
        Arc::new(Self {
            advance_key,
            retreat_key,
            listener,
            hovered_item: Mutex::new(None),
        })
    }

    pub(super) unsafe fn handle_key(&self, list: &ListView, code: i32) -> Result<bool> {
        let Some(row) = list.dropdown_selected_view()? else {
            return Ok(false);
        };
        let allocation = row.allocation()?;
        let row_item = allocation
            .list_menu_item_view()
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        if code == self.advance_key {
            if row.view().is_enabled() {
                let item = row_item.item().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if item.submenu().is_some() {
                    let (position, id) = list.dropdown_selection_identity();
                    unsafe { list.perform_list_click(Some(&row), position, id)? };
                }
            }
            return Ok(true);
        }
        if code == self.retreat_key {
            list.clear_dropdown_selected_positions()?;
            let adapter = list
                .dropdown_adapter()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let adapter = adapter
                .menu_adapter()
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            adapter.menu().close(false)?;
            return Ok(true);
        }
        Ok(false)
    }

    pub(super) unsafe fn dispatch_hover(&self, list: &ListView, event: &MotionEvent) -> Result<()> {
        let Some(listener) = self.listener.upgrade() else {
            return Ok(());
        };
        let outer = list.dropdown_adapter();
        let (header_count, wrapped) = match outer.as_deref().and_then(|adapter| adapter.header_view_adapter()) {
            Some(wrapper) => (wrapper.headers_count(), wrapper.wrapped_adapter_ref()),
            None => (0, outer.as_deref()),
        };
        let adapter = wrapped.map(|adapter| {
            adapter.menu_adapter().ok_or_else(|| native_throwable_sdk::class_cast_message(None))
        }).transpose()?;
        let hovered = if event.action() == 10 {
            None
        } else {
            use crate::native_adapter::BaseAdapterOverrides;
            let point = event.point(0)?;
            let position = unsafe { list.point_to_position(point.x as i32, point.y as i32)? };
            let item_position = position.wrapping_sub(header_count);
            if position != INVALID_POSITION && item_position >= 0 {
                let adapter = adapter.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if item_position < adapter.count()? {
                    Some(adapter.menu_item(item_position)?)
                } else {
                    None
                }
            } else {
                None
            }
        };
        let previous = {
            let held = self.hovered_item.lock().unwrap_or_else(PoisonError::into_inner);
            if held.as_ref().map(Arc::as_ptr) == hovered.as_ref().map(Arc::as_ptr) {
                return Ok(());
            }
            held.clone()
        };
        let menu = adapter.ok_or_else(native_throwable_sdk::null_pointer_failure)?.menu();
        if let Some(item) = previous {
            listener.exit(menu, &item)?;
        }
        let retired = std::mem::replace(
            &mut *self
                .hovered_item
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
            hovered.clone(),
        );
        drop(retired);
        if let Some(item) = hovered {
            listener.enter(menu, &item)?;
        }
        Ok(())
    }
}
