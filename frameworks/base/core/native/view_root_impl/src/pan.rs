// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ViewRootImpl.java
// Copyright (C) 2006 The Android Open Source Project

//! ViewRootImpl's focus and rectangle panning when system insets cover the window.

use super::ViewRootImpl;
use crate::{native_animation_utils::current_animation_time_millis, native_rect::Rect};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, PoisonError};

const SCROLL_DURATION_MS: i32 = 250;

/// The original Scroller's startScroll mode used by ViewRootImpl.
pub(super) struct PanScroll {
    start_time: i64,
    start: i32,
    target: i32,
}

impl ViewRootImpl {
    pub(super) unsafe fn scroll_to_rect_or_focus(&self, mut rectangle: Option<Rect>, immediate: bool)
        -> Result<bool, CallbackFailure> {
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        let (content, visible) = {
            let fields = attach.fields.lock().unwrap_or_else(PoisonError::into_inner);
            (fields.content_insets, fields.visible_insets)
        };
        let mut target = 0;
        let mut handled = false;
        if visible.left > content.left || visible.top > content.top
            || visible.right > content.right || visible.bottom > content.bottom
        {
            let root = self.live_view()?;
            let Some(focus) = root.find_focus()? else { return Ok(false); };
            {
                let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
                let same_focus = fields.last_scrolled_focus.as_ref().and_then(|focus| focus.binding())
                    .is_some_and(|last| Arc::ptr_eq(last.inherited_view(), focus.view()));
                if !same_focus { rectangle = None; }
                if same_focus && !fields.scroll_may_change && rectangle.is_none() { return Ok(false); }
                fields.last_scrolled_focus = Some(focus.inward_binding().weak_binding());
                fields.scroll_may_change = false;
                target = fields.scroll_y;
            }
            let mut visible_focus = Rect::default();
            if unsafe { focus.view().global_visible_rect(Some(&mut visible_focus), None)? } {
                let mut requested = match rectangle {
                    Some(rect) => rect,
                    None => {
                        let mut bounds = focus.with_read(|read| unsafe { focus.allocation()?.focused_rectangle(read) })?;
                        if let Some(group) = root.allocation()?.inherited_group() {
                            group.offset_descendant_rect_to_my_coords(focus.view(), &mut bounds)?;
                        }
                        let [left, top, right, bottom] = bounds;
                        Rect { left, top, right, bottom }
                    }
                };
                if requested.intersect(visible_focus) {
                    let viewport_bottom = root.view().height().wrapping_sub(visible.bottom);
                    if requested.height() <= viewport_bottom.wrapping_sub(visible.top) {
                        target = if requested.top < visible.top {
                            requested.top.wrapping_sub(visible.top)
                        } else {
                            requested.bottom.wrapping_sub(viewport_bottom).max(0)
                        };
                    }
                    handled = true;
                }
            }
        }
        let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
        if target != fields.scroll_y {
            fields.pan_scroll = (!immediate).then(|| PanScroll {
                start_time: current_animation_time_millis(), start: fields.scroll_y, target,
            });
            fields.scroll_y = target;
        }
        Ok(handled)
    }

    pub(super) fn advance_pan_scroll(&self) -> (i32, bool) {
        let mut fields = self.fields.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(scroll) = &fields.pan_scroll else { return (fields.scroll_y, false); };
        let elapsed = current_animation_time_millis().wrapping_sub(scroll.start_time) as i32;
        if elapsed >= SCROLL_DURATION_MS {
            fields.pan_scroll = None;
            return (fields.scroll_y, true);
        }
        let progress = crate::native_over_scroller::viscous_fluid_interpolation(
            elapsed as f32 * (1.0 / SCROLL_DURATION_MS as f32));
        let delta = scroll.target.wrapping_sub(scroll.start) as f32;
        (scroll.start.wrapping_add(crate::native_java_math::round_float(progress * delta)), true)
    }
}
