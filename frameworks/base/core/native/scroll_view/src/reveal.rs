// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/ScrollView.java
// Copyright (C) 2006 The Android Open Source Project

//! ScrollView descendant geometry and its original layout-time reveal.

use super::{saved_state, ScrollView};
use crate::native_view::{View, ViewReference};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, PoisonError};

impl ScrollView {
    pub(crate) unsafe fn reveal_descendant(
        &self,
        child: &ViewReference,
    ) -> Result<(), CallbackFailure> {
        let layout_dirty = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_layout_dirty;
        if layout_dirty {
            // Layout only uses the target if it is still in this hierarchy.
            // The tree owns those live targets, including this View itself.
            let pending = child.inward_binding().weak_binding();
            let retired = self
                .fields
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .child_to_scroll_to
                .replace(pending);
            drop(retired);
            return Ok(());
        }
        let rect = self.descendant_rect(child)?;
        unsafe { self.scroll_to_child_rect(rect, true)? };
        Ok(())
    }

    pub(super) fn descendant_rect(
        &self,
        child: &ViewReference,
    ) -> Result<[i32; 4], CallbackFailure> {
        let mut rect = child.view().drawing_rect();
        self.frame
            .group()
            .offset_descendant_rect_to_my_coords(child.view(), &mut rect)?;
        Ok(rect)
    }

    fn is_view_descendant(&self, child: &Arc<View>) -> Result<bool, CallbackFailure> {
        let mut child = child.clone();
        loop {
            if Arc::ptr_eq(&child, self.frame.view()) {
                return Ok(true);
            }
            let Some(parent) = child.parent()?.and_then(|parent| parent.field_view()) else {
                return Ok(false);
            };
            child = parent;
        }
    }

    pub(super) unsafe fn scroll_to_child_rect(
        &self,
        rect: [i32; 4],
        immediate: bool,
    ) -> Result<bool, CallbackFailure> {
        let delta = self.scroll_delta_to_reveal(rect)?;
        if delta == 0 {
            return Ok(false);
        }
        unsafe { self.move_to_reveal(delta, immediate)? };
        Ok(true)
    }

    pub(super) fn scroll_delta_to_reveal(
        &self,
        [_, top, _, bottom]: [i32; 4],
    ) -> Result<i32, CallbackFailure> {
        let Some(child) = self.child()? else {
            return Ok(0);
        };
        let view = self.frame.view();
        let height = view.height();
        let scroll_y = view.scroll()[1];
        let mut screen_top = scroll_y;
        let mut screen_bottom = scroll_y.wrapping_add(height);
        let fading = view.vertical_fading_edge_length();
        if top > 0 {
            screen_top = screen_top.wrapping_add(fading);
        }
        if bottom < child.view().height() {
            screen_bottom = screen_bottom.wrapping_sub(fading);
        }

        let taller_than_screen = bottom.wrapping_sub(top) > height;
        if bottom > screen_bottom && top > screen_top {
            let delta = if taller_than_screen {
                top.wrapping_sub(screen_top)
            } else {
                bottom.wrapping_sub(screen_bottom)
            };
            Ok(delta.min(child.view().bounds()[3].wrapping_sub(screen_bottom)))
        } else if top < screen_top && bottom < screen_bottom {
            let delta = if taller_than_screen {
                bottom.wrapping_sub(screen_bottom)
            } else {
                top.wrapping_sub(screen_top)
            };
            Ok(delta.max(scroll_y.wrapping_neg()))
        } else {
            Ok(0)
        }
    }

    unsafe fn move_to_reveal(&self, delta: i32, immediate: bool) -> Result<(), CallbackFailure> {
        if immediate {
            let [x, y] = self.frame.view().scroll();
            unsafe { self.scroll_to(x, y.wrapping_add(delta)) }
        } else {
            unsafe { self.animate_scroll_delta(0, delta) }
        }
    }

    pub(super) unsafe fn scroll_y_by(&self, delta: i32) -> Result<(), CallbackFailure> {
        if delta != 0 {
            unsafe { self.move_to_reveal(delta, !self.is_smooth_scrolling_enabled())? };
        }
        Ok(())
    }

    pub(super) unsafe fn finish_scroll_layout(&self, height: i32) -> Result<(), CallbackFailure> {
        let pending = {
            let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
            fields.is_layout_dirty = false;
            fields
                .child_to_scroll_to
                .as_ref()
                .and_then(|child| child.binding())
        };
        if let Some(ref child) = pending {
            if self.is_view_descendant(child.inherited_view())? {
                unsafe { self.reveal_descendant(&child.rooted()?)? };
            }
        }
        let retired = self
            .fields
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .child_to_scroll_to
            .take();
        drop(retired);
        drop(pending);

        let view = self.frame.view();
        if !view.is_laid_out() {
            let saved = self
                .fields
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .saved_state
                .take();
            if let Some(saved) = saved {
                view.set_scroll_y_during_layout(saved_state::position(&saved)?);
            }
            let child_height = self
                .child()?
                .map_or(0, |child| child.view().measured_height());
            let [_, top, _, bottom] = view.padding();
            let viewport = height.wrapping_sub(bottom).wrapping_sub(top);
            let range = child_height.wrapping_sub(viewport).max(0);
            view.set_scroll_y_during_layout(view.scroll()[1].clamp(0, range));
        }
        let [x, y] = view.scroll();
        unsafe { self.scroll_to(x, y) }
    }

    pub(super) unsafe fn reveal_after_resize(
        &self,
        old_height: i32,
    ) -> Result<(), CallbackFailure> {
        let view = self.frame.view();
        let Some(focused) = view.reference()?.find_focus()? else {
            return Ok(());
        };
        if Arc::ptr_eq(view, focused.view()) {
            return Ok(());
        }
        let rect = self.descendant_rect(&focused)?;
        let y = view.scroll()[1];
        if rect[3] >= y && rect[1] <= y.wrapping_add(old_height) {
            unsafe { self.scroll_y_by(self.scroll_delta_to_reveal(rect)?)? };
        }
        Ok(())
    }
}
