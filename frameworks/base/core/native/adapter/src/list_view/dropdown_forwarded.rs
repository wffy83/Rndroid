// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/DropDownListView.java
//   Copyright (C) 2015 The Android Open Source Project

//! DropDownListView's forwarded touch selection on the resident ListView rows.
use super::{ListView, Result, ViewObject, ViewReference};
use crate::native_motion_event::MotionEvent;

impl ListView {
    pub(crate) unsafe fn on_forwarded_dropdown_event(
        &self,
        event: &MotionEvent,
        active_pointer: i32,
    ) -> Result<bool> {
        let action = event.action_masked();
        let mut handled = !matches!(action, 1 | 3);
        let mut clear = false;
        if matches!(action, 1 | 2) {
            let index = event.find_pointer_index(active_pointer);
            if index < 0 {
                handled = false;
            } else {
                let point = event.point(index)?;
                let [x, y] = [point.x as i32, point.y as i32];
                let position = unsafe { self.point_to_position(x, y)? };
                if position < 0 {
                    clear = true;
                } else {
                    let row = self
                        .dropdown_row(position)?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    unsafe { self.set_forwarded_pressed_item(&row, position, [x as f32, y as f32])? };
                    handled = true;
                    if action == 1 {
                        let id = self.base.item_id_at_position(self, position)?;
                        unsafe { self.perform_list_click(Some(&row), position, id)? };
                    }
                }
            }
        }
        if !handled || clear {
            unsafe { self.clear_forwarded_dropdown_press()? };
        }
        unsafe { self.update_forwarded_auto_scroll(event, handled)? };
        Ok(handled)
    }

    pub(super) fn dropdown_draws_pressed(&self) -> bool {
        self.state()
            .class
            .dropdown()
            .is_some_and(|state| state.draws_pressed)
    }

    pub(super) unsafe fn clear_forwarded_dropdown_press(&self) -> Result<()> {
        if let Some(dropdown) = self.state().class.dropdown_mut() {
            dropdown.draws_pressed = false;
        }
        unsafe {
            self.set_pressed(false)?;
            self.update_selector_state()?;
            let position = self.state().motion_position;
            if let Some(row) = self.dropdown_row(position)? {
                row.allocation()?.set_pressed(false)?;
            }
        }
        Ok(())
    }

    unsafe fn set_forwarded_pressed_item(
        &self,
        row: &ViewReference,
        position: i32,
        point: [f32; 2],
    ) -> Result<()> {
        if let Some(dropdown) = self.state().class.dropdown_mut() {
            dropdown.draws_pressed = true;
        }
        unsafe {
            self.drawable_hotspot_changed(point[0], point[1])?;
            if !self.base.view().is_pressed() {
                self.set_pressed(true)?;
            }
        }
        let changed = self.base.state().data_changed;
        if changed {
            unsafe { self.layout_children()? };
        }
        let previous = self.state().motion_position;
        if let Some(old) = self.dropdown_row(previous)? {
            if !std::sync::Arc::ptr_eq(old.view(), row.view()) && old.view().is_pressed() {
                unsafe { old.allocation()?.set_pressed(false)? };
            }
        }
        self.state().motion_position = position;
        let [left, top, _, _] = row.view().bounds();
        let row_allocation = row.allocation()?;
        unsafe {
            row_allocation
                .drawable_hotspot_changed(point[0] - left as f32, point[1] - top as f32)?;
            if !row.view().is_pressed() {
                row_allocation.set_pressed(true)?;
            }
        }
        self.base.set_selected_position_int(self, position)?;
        self.position_selector_for_touch(position, row, point)?;
        unsafe { self.refresh_drawable_state() }
    }
}
