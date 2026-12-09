// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project

use super::{
    super::view::{INVALID_POSITION, INVALID_ROW_ID},
    ListView, Result,
};
use crate::native_view::ViewObject;

impl ListView {
    pub(super) unsafe fn scroll_wheel(
        &self,
        event: &crate::native_motion_event::MotionEvent,
    ) -> Result<bool> {
        let (delta, mouse) =
            crate::native_view::vertical_scroll_pixels(event, self.vertical_scroll_factor)?;
        if delta == 0 {
            return Ok(false);
        }
        let index = if delta > 0 {
            0
        } else {
            self.base.group().child_count() as i32 - 1
        };
        let row = self.child(index)?;
        let old_top = row.as_ref().map_or(0, |row| row.view().bounds()[1]);
        let overscroll_mode = self.base.view().over_scroll_mode();
        if !unsafe { self.track_motion_scroll(delta, delta)? } {
            return Ok(true);
        }
        let Some(row) = row else {
            return Ok(false);
        };
        if mouse || !self.can_overscroll_in_mode(overscroll_mode)? {
            return Ok(false);
        }
        let change = row.view().bounds()[1].wrapping_sub(old_top);
        let overscroll = delta.wrapping_sub(change) as f32 / self.base.view().height() as f32;
        let (edge, distance) = if delta > 0 {
            (&self.top, overscroll)
        } else {
            (&self.bottom, -overscroll)
        };
        edge.on_pull_distance(distance, 0.5);
        edge.on_release();
        self.base.view().invalidate()?;
        Ok(true)
    }

    pub(super) fn vertical_scroll_extent(&self) -> Result<i32> {
        let count = self.base.group().child_count() as i32;
        if count == 0 {
            return Ok(0);
        }
        if !self.state().smooth_scrollbar {
            return Ok(1);
        }
        let mut extent = count.wrapping_mul(100);
        let [_, top, _, bottom] = self.child_bounds(0)?;
        let height = bottom.wrapping_sub(top);
        if height > 0 {
            extent = extent.wrapping_add(top.wrapping_mul(100) / height);
        }
        let [_, top, _, bottom] = self.child_bounds(count - 1)?;
        let height = bottom.wrapping_sub(top);
        if height > 0 {
            extent = extent.wrapping_sub(
                bottom
                    .wrapping_sub(self.base.view().height())
                    .wrapping_mul(100)
                    / height,
            );
        }
        Ok(extent)
    }

    pub(super) fn vertical_scroll_offset(&self) -> Result<i32> {
        let first = self.base.first_visible_position();
        let visible = self.base.group().child_count() as i32;
        if first < 0 || visible == 0 {
            return Ok(0);
        }
        let count = self.base.count();
        if self.state().smooth_scrollbar {
            let [_, top, _, bottom] = self.child_bounds(0)?;
            let height = bottom.wrapping_sub(top);
            if height > 0 {
                return Ok(first
                    .wrapping_mul(100)
                    .wrapping_sub(top.wrapping_mul(100) / height)
                    .wrapping_add(self.scrollbar_overscroll(count))
                    .max(0));
            }
            return Ok(0);
        }
        let index = if first == 0 {
            0
        } else if first.wrapping_add(visible) == count {
            count
        } else {
            first.wrapping_add(visible / 2)
        };
        Ok((first as f32 + visible as f32 * (index as f32 / count as f32)) as i32)
    }

    pub(super) fn vertical_scroll_range(&self) -> i32 {
        let count = self.base.count();
        if !self.state().smooth_scrollbar {
            return count;
        }
        let range = count.wrapping_mul(100).max(0);
        if self.base.view().scroll()[1] == 0 {
            range
        } else {
            range.wrapping_add(self.scrollbar_overscroll(count).wrapping_abs())
        }
    }

    fn scrollbar_overscroll(&self, count: i32) -> i32 {
        let view = self.base.view();
        (view.scroll()[1] as f32 / view.height() as f32 * count as f32 * 100.0) as i32
    }

    /// Original local-coordinate lookup, including transformed child hit rects.
    ///
    /// # Safety
    /// The original Looper owns this hierarchy and its child transforms.
    pub(crate) unsafe fn point_to_position(&self, x: i32, y: i32) -> Result<i32> {
        let group = self.base.group();
        for index in (0..group.child_count()).rev() {
            let hit = group.with_child_at(index, |child| {
                let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let view = child.inherited_view();
                if view.visibility() != 0 {
                    return Ok(false);
                }
                let [left, top, right, bottom] = unsafe { view.hit_rect()? };
                Ok(left <= x && x < right && top <= y && y < bottom)
            })?;
            if hit {
                return Ok(self
                    .base
                    .first_visible_position()
                    .wrapping_add(index as i32));
            }
        }
        Ok(INVALID_POSITION)
    }

    /// # Safety
    /// Same hierarchy owner as point_to_position.
    pub(crate) unsafe fn point_to_row_id(&self, x: i32, y: i32) -> Result<i64> {
        let position = unsafe { self.point_to_position(x, y)? };
        if position < 0 {
            return Ok(INVALID_ROW_ID);
        }
        self.binding.required_adapter()?.item_id(position)
    }

    pub(super) fn can_scroll_list(&self, direction: i32) -> Result<bool> {
        let count = self.base.group().child_count() as i32;
        if count == 0 {
            return Ok(false);
        }
        let first = self.base.first_visible_position();
        let [_, top, _, bottom] = self.state().list_padding;
        if direction > 0 {
            Ok(first.wrapping_add(count) < self.base.count()
                || self.child_bounds(count - 1)?[3]
                    > self.base.view().height().wrapping_sub(bottom))
        } else {
            Ok(first > 0 || self.child_bounds(0)?[1] < top)
        }
    }

    pub(super) fn can_scroll_up(&self) -> Result<bool> {
        if self.base.first_visible_position() > 0 {
            return Ok(true);
        }
        if self.base.group().child_count() == 0 {
            return Ok(false);
        }
        Ok(self.child_bounds(0)?[1] < self.state().list_padding[1])
    }

    pub(super) fn can_scroll_down(&self) -> Result<bool> {
        let count = self.base.group().child_count() as i32;
        if self.base.first_visible_position().wrapping_add(count) < self.base.count() {
            return Ok(true);
        }
        if count == 0 {
            return Ok(false);
        }
        let bottom = self.base.view().bounds()[3].wrapping_sub(self.state().list_padding[3]);
        Ok(self.child_bounds(count - 1)?[3] > bottom)
    }

    pub(super) fn set_scroll_indicator_views(&self, up: Option<&super::ViewReference>,
        down: Option<&super::ViewReference>) -> Result<()> {
        let up = up.map(|up| self.base.associate_view(up)).transpose()?;
        let down = down.map(|down| self.base.associate_view(down)).transpose()?;
        let retired = std::mem::replace(&mut self.state().scroll_indicators, [up, down]);
        drop(retired);
        Ok(())
    }

    pub(super) unsafe fn update_scroll_indicator_views(&self) -> Result<()> {
        for index in 0..2 {
            let binding = self.state().scroll_indicators[index].as_ref()
                .and_then(crate::native_adapter::view::AssociatedView::binding);
            if let Some(binding) = binding {
                let indicator = binding.rooted()?;
                let visible = if index == 0 { self.can_scroll_up()? } else { self.can_scroll_down()? };
                unsafe { indicator.view().set_visibility(if visible { 0 } else { 4 })? };
            }
        }
        Ok(())
    }

    pub(super) unsafe fn scroll_list_by(&self, y: i32) -> Result<()> {
        let delta = y.wrapping_neg();
        unsafe { self.track_motion_scroll(delta, delta)? };
        Ok(())
    }

    /// Retires out-of-range rows, moves the current window, and fills from
    /// the exposed edge with the same adapter and recycler as layout.
    pub(super) unsafe fn reveal_row_rectangle(
        &self, child: &super::ViewReference, rect: &mut [i32; 4],
    ) -> Result<bool> {
        let top_in_child = rect[1];
        child.view().offset_content_rect_into_parent(rect);
        let view = self.base.view();
        let height = view.height();
        let [_, original_top] = view.scroll();
        let mut top = original_top;
        let mut bottom = top.wrapping_add(height);
        let fade = view.vertical_fading_edge_length();
        let first = self.base.first_visible_position();
        let selected = self.base.state().selected_position;
        let [_, padding_top, _, padding_bottom] = self.state().list_padding;
        let first_top = self.child_bounds(0)?[1];
        if (first > 0 || first_top > original_top.wrapping_add(padding_top))
            && (selected > 0 || top_in_child > fade) {
            top = top.wrapping_add(fade);
        }

        let count = self.base.group().child_count() as i32;
        let last_bottom = self.child_bounds(count.wrapping_sub(1))?[3];
        let total = self.base.count();
        if (first.wrapping_add(count) < total || last_bottom < bottom.wrapping_sub(padding_bottom))
            && (selected < total.wrapping_sub(1) || rect[3] < last_bottom.wrapping_sub(fade)) {
            bottom = bottom.wrapping_sub(fade);
        }

        let tall = rect[3].wrapping_sub(rect[1]) > height;
        let delta = if rect[3] > bottom && rect[1] > top {
            let distance = if tall { rect[1].wrapping_sub(top) } else { rect[3].wrapping_sub(bottom) };
            distance.min(last_bottom.wrapping_sub(bottom))
        } else if rect[1] < top && rect[3] < bottom {
            let distance = if tall { rect[3].wrapping_sub(bottom) } else { rect[1].wrapping_sub(top) };
            distance.max(first_top.wrapping_sub(top))
        } else {
            0
        };
        if delta == 0 {
            return Ok(false);
        }
        unsafe { self.scroll_list_items_by(delta.wrapping_neg())? };
        self.position_selector(INVALID_POSITION, child)?;
        self.state().selected_top = child.view().bounds()[1];
        view.invalidate()?;
        Ok(true)
    }

    /// ListView's focus scroll is separate from AbsListView's touch drag and fling.
    pub(super) unsafe fn scroll_list_items_by(&self, amount: i32) -> Result<()> {
        let mut detaching_fixed = Vec::new();
        let result = unsafe { self.scroll_list_items_by_body(amount, &mut detaching_fixed) };
        if result.is_err() { self.recover_failed_row_pass(); }
        result.and(self.binding.finish_detaching_fixed_views(self, detaching_fixed))
    }

    unsafe fn scroll_list_items_by_body(&self, amount: i32,
        detaching_fixed: &mut Vec<crate::native_view::ViewBinding>) -> Result<()> {
        let view = self.base.view();
        let old_scroll = view.scroll();
        let group = self.base.group();
        unsafe { self.offset_rows(amount)? };
        let [_, top, _, bottom_padding] = self.state().list_padding;
        let bottom = view.height().wrapping_sub(bottom_padding);
        if amount < 0 {
            let mut count = group.child_count() as i32;
            let mut last = self.required_child(count.wrapping_sub(1))?;
            while last.view().bounds()[3] < bottom {
                let position = self.base.first_visible_position().wrapping_add(count);
                if position >= self.base.count() {
                    break;
                }
                last = unsafe { self.add_adjacent_focus_row(&last, position, true)? };
                count = count.wrapping_add(1);
            }
            let gap = bottom.wrapping_sub(last.view().bounds()[3]);
            if gap > 0 {
                unsafe { self.offset_rows(gap)? };
            }
            while self.child_bounds(0)?[3] < top {
                unsafe { self.recycle_focus_scroll_row(0, detaching_fixed)? };
                let mut state = self.base.state();
                state.first_position = state.first_position.wrapping_add(1);
            }
        } else {
            let mut first = self.required_child(0)?;
            while first.view().bounds()[1] > top && self.base.first_visible_position() > 0 {
                let position = self.base.first_visible_position().wrapping_sub(1);
                first = unsafe { self.add_adjacent_focus_row(&first, position, false)? };
                let mut state = self.base.state();
                state.first_position = state.first_position.wrapping_sub(1);
            }
            let gap = top.wrapping_sub(first.view().bounds()[1]);
            if gap < 0 {
                unsafe { self.offset_rows(gap)? };
            }
            let mut last = (group.child_count() as i32).wrapping_sub(1);
            while self.child_bounds(last)?[1] > bottom {
                unsafe { self.recycle_focus_scroll_row(last, detaching_fixed)? };
                last = last.wrapping_sub(1);
            }
        }
        self.binding.recycler().fully_detach_scrap_views(group)?;
        self.binding.remove_unused_fixed_views(self, &view.reference()?)?;
        self.binding.finish_detaching_fixed_views(self, std::mem::take(detaching_fixed))?;
        unsafe { view.on_scroll_changed(view.scroll(), old_scroll) }
    }

    unsafe fn recycle_focus_scroll_row(&self, index: i32,
        detaching_fixed: &mut Vec<crate::native_view::ViewBinding>) -> Result<()> {
        let child = self.required_child(index)?;
        let params = child.view().layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let params = super::ListLayoutParams::checked(&params)?;
        let view_type = params.fields().view_type;
        if super::super::recycle_bin::RecycleBin::should_recycle_view_type(view_type) {
            let position = self.base.first_visible_position().wrapping_add(index);
            self.binding.recycler().add_scrap_view(self, &child, position)?;
        } else if view_type == super::super::HEADER_OR_FOOTER_VIEW_TYPE {
            detaching_fixed.push(crate::native_view::ViewBinding::from_allocation(&child.allocation()?));
        }
        unsafe { self.base.group().detach_view_from_parent(index) }
    }

    pub(super) unsafe fn track_motion_scroll(&self, delta: i32, movement: i32) -> Result<bool> {
        let mut detaching_fixed = Vec::new();
        let result = unsafe { self.track_motion_scroll_body(delta, movement, &mut detaching_fixed) };
        // ListView retires fixed rows after the AbsListView scroll, including
        // calls that return at the content edge before moving any children.
        let fixed = self.base.view().reference()
            .and_then(|source| self.binding.remove_unused_fixed_views(self, &source));
        let detached = self.binding.finish_detaching_fixed_views(self, detaching_fixed);
        let result = result.and_then(|at_edge| fixed.and(detached).map(|()| at_edge));
        if result.is_err() { self.recover_failed_row_pass(); }
        result
    }

    unsafe fn track_motion_scroll_body(&self, delta: i32, movement: i32,
        detaching_fixed: &mut Vec<crate::native_view::ViewBinding>) -> Result<bool> {
        let group = self.base.group();
        let count = group.child_count() as i32;
        if count == 0 {
            return Ok(true);
        }
        let view = self.base.view();
        let first = self.base.first_visible_position();
        let total = self.base.count();
        let first_top = self.child_bounds(0)?[1];
        let last_bottom = self.child_bounds(count - 1)?[3];
        let [_, top_padding, _, bottom_padding] = self.state().list_padding;
        let [effective_top, effective_bottom] = if group.clips_children_to_padding() {
            [top_padding, bottom_padding]
        } else {
            [0, 0]
        };
        let [_, padding_top, _, padding_bottom] = view.padding();
        let height = view.height();
        let max_offset = height
            .wrapping_sub(padding_bottom)
            .wrapping_sub(padding_top)
            .wrapping_sub(1);
        let limit = |offset: i32| {
            if offset < 0 {
                offset.max(max_offset.wrapping_neg())
            } else {
                offset.min(max_offset)
            }
        };
        let delta = limit(delta);
        let movement = limit(movement);
        {
            let mut state = self.state();
            state.first_position_distance_guess = if first == 0 {
                first_top.wrapping_sub(top_padding)
            } else {
                state.first_position_distance_guess.wrapping_add(movement)
            };
            state.last_position_distance_guess = if first.wrapping_add(count) == total {
                last_bottom.wrapping_add(bottom_padding)
            } else {
                state.last_position_distance_guess.wrapping_add(movement)
            };
        }
        if (first == 0 && first_top >= top_padding && movement >= 0)
            || (first.wrapping_add(count) == total
                && last_bottom <= height.wrapping_sub(bottom_padding)
                && movement <= 0)
        {
            return Ok(movement != 0);
        }

        let down = movement < 0;
        let in_touch = self.is_in_touch_mode()?;
        if in_touch {
            self.hide_selector()?;
        }
        let headers = self.binding.header_views_count();
        let footers_start = total.wrapping_sub(self.binding.footer_views_count());
        let recycler = self.binding.recycler();
        let mut detached = 0;
        for offset in 0..count {
            let index = if down { offset } else { count - 1 - offset };
            let row = self.required_child(index)?;
            let [_, top, _, bottom] = row.view().bounds();
            let stays_visible = if down {
                bottom >= effective_top.wrapping_sub(movement)
            } else {
                top <= height.wrapping_sub(movement).wrapping_sub(effective_bottom)
            };
            if stays_visible {
                break;
            }
            detached += 1;
            let position = first.wrapping_add(index);
            if (headers..footers_start).contains(&position) {
                unsafe { row.view().clear_accessibility_focus()? };
                recycler.add_scrap_view(self, &row, position)?;
            }
        }
        {
            let mut state = self.state();
            state.motion_view_new_top = state.motion_view_original_top.wrapping_add(delta);
        }

        let previous_block = {
            let mut state = self.base.state();
            std::mem::replace(&mut state.block_layout_requests, true)
        };
        let mut detached_prefix = false;
        let movement_result = (|| {
            if detached > 0 {
                let start = if down { 0 } else { count - detached };
                self.binding.capture_detaching_fixed_views(
                    self, start as usize..(start + detached) as usize, detaching_fixed)?;
                unsafe { group.detach_views_from_parent(start as usize, detached as usize)? };
                detached_prefix = down;
                recycler.remove_skipped_scrap(group)?;
            }
            if !unsafe { view.awaken_scroll_bars()? } {
                view.invalidate()?;
            }
            unsafe { self.offset_rows(movement)? };
            if down {
                self.base.state().first_position = first.wrapping_add(detached);
                detached_prefix = false;
            }
            let space_above = effective_top.wrapping_sub(first_top);
            let space_below = last_bottom.wrapping_sub(height.wrapping_sub(effective_bottom));
            let distance = movement.wrapping_abs();
            if space_above < distance || space_below < distance {
                unsafe { self.fill_gap(down)? };
            }
            Ok(())
        })();
        if detached_prefix {
            self.base.state().first_position = first.wrapping_add(detached);
        }
        // On failure a staging entry can still refer to a mounted row. Recover
        // that state before dispatching any further work from the recycler.
        let result = movement_result.and_then(|()| recycler.fully_detach_scrap_views(group)).and_then(|()| {
            let selected = self.base.state().selected_position;
            let position = if !in_touch && selected != INVALID_POSITION {
                selected
            } else {
                self.state().selector_position
            };
            let index = position.wrapping_sub(self.base.first_visible_position());
            if position != INVALID_POSITION && (0..group.child_count() as i32).contains(&index) {
                self.position_selector(position, &self.required_child(index)?)?;
            } else {
                self.state().selector_bounds = [0; 4];
            }
            Ok(())
        });
        self.base.state().block_layout_requests = previous_block;
        result.and_then(|()| unsafe { self.notify_item_scroll() })?;
        Ok(false)
    }
}
