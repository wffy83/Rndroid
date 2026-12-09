// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/AbsListView.java
//   Copyright (C) 2006 The Android Open Source Project
// frameworks/base/core/java/android/widget/ListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! AbsListView measurement prefix and ListView fill/recycle/layout.

use super::{
    r, LayoutMode, ListView, TOUCH_MODE_DONE_WAITING, TOUCH_MODE_DOWN, TOUCH_MODE_SCROLL,
    TOUCH_MODE_TAP, TRANSCRIPT_ALWAYS_SCROLL, TRANSCRIPT_NORMAL,
};
use crate::{
    native_adapter::{
        list_layout_params::ListLayoutParams,
        recycle_bin::{RecycleBin, RecycleOwner},
        view::{AdapterViewOwner, INVALID_POSITION},
        Result, HEADER_OR_FOOTER_VIEW_TYPE,
    },
    native_trace_client::{trace_begin, trace_end, TRACE_TAG_VIEW},
    native_view::{
        object_owner::check_ui_owner, with_drawable, LayoutParamsObject, MeasureSpec, View, ViewGroup,
        ViewLayoutParamsReference, ViewObject, ViewReference,
    },
};
use std::sync::Arc;

const MEASURED_STATE_MASK: i32 = 0xff00_0000_u32 as i32;
const FOCUS_DOWN: i32 = 130;

enum SelectorHotspot {
    Unchanged,
    Focus,
    Touch([f32; 2]),
}

struct AccessibilityFocus {
    host: Option<ViewReference>,
    position: i32,
}

impl ListView {
    /// Original ListView.getHeightForPosition, including off-screen measurement and recycling.
    pub(super) unsafe fn height_for_position(&self, position: i32) -> Result<i32> {
        let index = position.wrapping_sub(self.base.first_visible_position());
        let height = if (0..self.base.group().child_count() as i32).contains(&index) {
            self.required_child(index)?.view().height()
        } else {
            let child = self.obtain_list_row(position, &mut false)?;
            let width = self.state().width_measure_spec;
            unsafe { child.measure(width, MeasureSpec::UNSPECIFIED) }
                .inspect_err(|_| self.retire_failed_row(&child))?;
            let height = child.view().measured_height();
            self.binding.recycler().add_scrap_view(self, &child, position)?;
            height
        };
        if self.should_adjust_height_for_divider(position)? {
            Ok(height.wrapping_add(self.state().divider_height))
        } else {
            Ok(height)
        }
    }

    pub(super) fn invalidate_views(&self) -> Result<()> {
        self.base.state().data_changed = true;
        self.base.remember_sync_state(self)?;
        self.base.view().request_layout()?;
        self.base.view().invalidate()
    }

    pub(super) unsafe fn reclaim_views(&self, mut reclaim: impl FnMut(ViewReference) -> Result<()>) -> Result<()> {
        let group = self.base.group();
        let recycler = self.binding.recycler();
        let listener = recycler.listener();
        for index in 0..group.child_count() as i32 {
            let child = self.required_child(index)?;
            let Some(params) = child.view().layout_params() else { continue; };
            let params = params.group_parameters().and_then(|params| params.list_layout())
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            if !RecycleBin::should_recycle_view_type(params.fields().view_type) {
                continue;
            }
            reclaim(child.clone())?;
            child.clear_recycled_accessibility_delegate()?;
            View::reset_subtree_autofill_ids(child.allocation()?.as_ref())?;
            if let Some(listener) = &listener {
                listener.on_moved_to_scrap_heap(&child)?;
            }
        }
        recycler.reclaim_scrap_views(&mut reclaim)?;
        let parent = self.base.view().reference()?;
        unsafe { group.remove_all_views_in_layout(Some(&parent)) }
    }

    pub(super) unsafe fn measure_list(&self, width: i32, height: i32) -> Result<()> {
        let view = self.base.view();
        let needs_selector = self.state().selector.is_none();
        if needs_selector {
            let selector = unsafe { view.context_resource_drawable(r::LIST_SELECTOR_BACKGROUND)? };
            unsafe {
                self.set_selector(selector)?;
            }
        }
        let padding = {
            let content = view.padding();
            let mut state = self.state();
            state.list_padding = std::array::from_fn(|index| {
                content[index].wrapping_add(state.selector_padding[index])
            });
            state.list_padding
        };
        self.update_transcript_measurement()?;

        let width_mode = MeasureSpec::mode(width);
        let height_mode = MeasureSpec::mode(height);
        let mut width_size = MeasureSpec::size(width);
        let mut height_size = MeasureSpec::size(height);
        let mut child_width = 0;
        let mut child_height = 0;
        let mut child_state = 0;
        let count = self
            .binding
            .adapter()
            .map(|adapter| adapter.count())
            .transpose()?
            .unwrap_or(0);
        self.base.state().item_count = count;
        if count > 0 && (width_mode == 0 || height_mode == 0) {
            let child = self.obtain_list_row(0, &mut false)?;
            unsafe {
                self.measure_scrap_child(&child, 0, width, height_size)?;
            }
            child_width = child.view().measured_width();
            child_height = child.view().measured_height();
            child_state = child.view().measured_state();
            self.scrap_measured_child(&child, 0)?;
        }
        if width_mode == 0 {
            width_size = padding[0]
                .wrapping_add(padding[2])
                .wrapping_add(child_width)
                .wrapping_add(unsafe { view.scrollbar_size(true)? });
        } else {
            width_size |= child_state & MEASURED_STATE_MASK;
        }
        if height_mode == 0 {
            height_size = padding[1]
                .wrapping_add(padding[3])
                .wrapping_add(child_height)
                .wrapping_add(view.vertical_fading_edge_length().wrapping_mul(2));
        } else if height_mode == MeasureSpec::AT_MOST {
            height_size = unsafe {
                self.measure_height_of_children(width, 0, INVALID_POSITION, height_size, -1)?
            };
        }
        view.set_measured_dimension(self, width_size, height_size)?;
        self.state().width_measure_spec = width;
        Ok(())
    }

    fn update_transcript_measurement(&self) -> Result<()> {
        let (mode, previous) = {
            let state = self.state();
            (state.transcript_mode, state.last_handled_item_count)
        };
        if mode == TRANSCRIPT_NORMAL {
            let count = self.base.group().child_count() as i32;
            let view = self.base.view();
            let end = view.height().wrapping_sub(view.padding()[3]);
            let last = self
                .child(count.wrapping_sub(1))?
                .map_or(end, |child| child.view().bounds()[3]);
            let first = self.base.state().first_position;
            self.state().force_transcript_scroll =
                first.wrapping_add(count) >= previous && last <= end;
        }
        Ok(())
    }

    pub(super) unsafe fn measure_height_of_children(
        &self,
        width: i32,
        start: i32,
        end: i32,
        maximum: i32,
        disallow_partial: i32,
    ) -> Result<i32> {
        let (padding, divider) = {
            let state = self.state();
            (state.list_padding, state.divider_height)
        };
        let mut height = padding[1].wrapping_add(padding[3]);
        let Some(adapter) = self.binding.adapter() else {
            return Ok(height);
        };
        let end = if end == INVALID_POSITION {
            adapter.count()?.wrapping_sub(1)
        } else {
            end
        };
        let mut previous = 0;
        for position in start..=end {
            let child = self.obtain_list_row(position, &mut false)?;
            unsafe {
                self.measure_scrap_child(&child, position, width, maximum)?;
            }
            if position > 0 {
                height = height.wrapping_add(divider);
            }
            self.scrap_measured_child(&child, INVALID_POSITION)?;
            height = height.wrapping_add(child.view().measured_height());
            if height >= maximum {
                return Ok(
                    if disallow_partial >= 0
                        && position > disallow_partial
                        && previous > 0
                        && height != maximum
                    {
                        previous
                    } else {
                        maximum
                    },
                );
            }
            if disallow_partial >= 0 && position >= disallow_partial {
                previous = height;
            }
        }
        Ok(height)
    }

    fn child_layout_params(
        &self,
        child: &ViewReference,
    ) -> Result<(Arc<dyn LayoutParamsObject>, bool)> {
        match child.view().layout_params() {
            Some(ViewLayoutParamsReference::Group(params)) => Ok((params, false)),
            Some(other) => {
                ListLayoutParams::checked(&other)?;
                Err(native_throwable_sdk::class_cast_message(None))
            }
            None => {
                let params = self.generate_default_row_layout_params()?;
                Ok((params, true))
            }
        }
    }

    fn record_row_metadata(&self, params: &ListLayoutParams, position: i32) -> Result<()> {
        let view_type = self.binding.required_adapter()?.item_view_type(position)?;
        params.fields().view_type = view_type;
        let enabled = self.binding.required_adapter()?.is_enabled(position)?;
        params.fields().is_enabled = enabled;
        Ok(())
    }

    unsafe fn measure_scrap_child(
        &self,
        child: &ViewReference,
        position: i32,
        width: i32,
        height: i32,
    ) -> Result<()> {
        let result = (|| {
            let (params, created) = self.child_layout_params(child)?;
            if created {
                child.view().set_layout_params(Some(params.clone()))?;
            }
            let row = params
                .list_layout()
                .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
            self.record_row_metadata(row, position)?;
            row.fields().force_add = true;
            unsafe {
                self.measure_row(child, params.as_ref(), width, height)?;
                child.allocation()?.force_layout();
            }
            Ok(())
        })();
        result.inspect_err(|_| self.retire_failed_row(child))
    }

    unsafe fn measure_row(
        &self,
        child: &ViewReference,
        params: &dyn LayoutParamsObject,
        width: i32,
        height: i32,
    ) -> Result<()> {
        let padding = self.state().list_padding;
        let (child_width, child_height) = params.base().size();
        let width_spec =
            ViewGroup::child_measure_spec(width, padding[0].wrapping_add(padding[2]), child_width);
        let height_spec = if child_height > 0 {
            MeasureSpec::make(child_height, MeasureSpec::EXACTLY)
        } else {
            MeasureSpec::safe_make(height, 0)
        };
        unsafe { child.measure(width_spec, height_spec) }
    }

    fn scrap_measured_child(&self, child: &ViewReference, position: i32) -> Result<()> {
        let params = child
            .view()
            .layout_params()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view_type = ListLayoutParams::checked(&params)?.fields().view_type;
        if RecycleBin::should_recycle_view_type(view_type) {
            self.binding
                .recycler()
                .add_scrap_view(self, child, position)?;
        }
        Ok(())
    }

    pub(super) unsafe fn layout_list(&self, changed: bool, height: i32) -> Result<()> {
        self.base.on_layout();
        self.base.state().in_layout = true;
        let layout = (|| {
            if changed {
                let group = self.base.group();
                for index in 0..group.child_count() as i32 {
                    let child = self.required_child(index)?;
                    unsafe {
                        child.allocation()?.force_layout();
                    }
                }
                self.binding.recycler().mark_children_dirty()?;
            }
            unsafe { self.layout_children()? };
            self.state().overscroll_max = height / 3;
            unsafe { self.fast_scroll_items_laid_out() }
        })();
        self.base.state().in_layout = false;
        layout
    }

    pub(super) unsafe fn layout_children(&self) -> Result<()> {
        {
            let mut base = self.base.state();
            if base.block_layout_requests {
                return Ok(());
            }
            base.block_layout_requests = true;
        }
        let mut detaching_fixed = Vec::new();
        let mut temporary_focus_detach = None;
        let result = unsafe {
            self.layout_children_body(&mut detaching_fixed, &mut temporary_focus_detach)
        };
        if result.is_err() { self.recover_failed_row_pass(); }
        let result = result.and(self.binding.finish_detaching_fixed_views(self, detaching_fixed));
        let result = result.and(Self::finish_focus_temporary_detach(&mut temporary_focus_detach));
        self.finish_focus_selector_layout();
        self.base.state().block_layout_requests = false;
        result
    }

    pub(super) fn recover_failed_row_pass(&self) {
        let previous = std::mem::replace(&mut self.base.state().block_layout_requests, true);
        self.binding.recycler().recover_failed_pass(self.base.group());
        if let Ok(source) = self.base.view().reference() {
            let _ = self.binding.remove_unused_fixed_views(self, &source);
        }
        self.base.state().block_layout_requests = previous;
    }

    pub(super) fn retire_failed_row(&self, child: &ViewReference) {
        let group = self.base.group();
        let attachment = group.view().attach_info();
        super::super::recycle_bin::retire_failed_row(group, child, attachment.as_ref());
    }

    unsafe fn layout_children_body(
        &self,
        detaching_fixed: &mut Vec<crate::native_view::ViewBinding>,
        temporary_focus_detach: &mut Option<ViewReference>,
    ) -> Result<()> {
        self.base.view().invalidate()?;
        if !self.binding.has_adapter() {
            self.stop_position_scroll()?;
            self.binding.reset_list(self)?;
            return unsafe { self.notify_item_scroll() };
        }
        let parent = self.base.view().reference()?;
        let padding = self.state().list_padding;
        let top = padding[1];
        let bottom = self.base.view().height().wrapping_sub(padding[3]);
        let group = self.base.group();
        let child_count = group.child_count() as i32;
        let first = self.base.state().first_position;
        let (selected, next, data_changed) = {
            let state = self.base.state();
            (
                state.selected_position,
                state.next_selected_position,
                state.data_changed,
            )
        };
        let starting_mode = self.state().layout_mode;
        let mut delta = 0;
        let mut old_first = None;
        let mut old_selected = None;
        let mut new_selected = None;
        match starting_mode {
            LayoutMode::SetSelection => new_selected = self.child(next.wrapping_sub(first))?,
            LayoutMode::ForceTop
            | LayoutMode::ForceBottom
            | LayoutMode::Specific
            | LayoutMode::Sync => {}
            LayoutMode::MoveSelection | LayoutMode::Normal => {
                let index = selected.wrapping_sub(first);
                old_selected = self.child(index)?;
                old_first = self.child(0)?;
                if next >= 0 {
                    delta = next.wrapping_sub(selected);
                }
                new_selected = self.child(index.wrapping_add(delta))?;
            }
        }

        if data_changed {
            unsafe {
                self.handle_list_data_changed()?;
            }
        }
        let item_count = self.base.state().item_count;
        if item_count == 0 {
            self.stop_position_scroll()?;
            self.binding.reset_list(self)?;
            return unsafe { self.notify_item_scroll() };
        }
        if item_count != self.binding.required_adapter()?.count()? {
            let units: Vec<u16> = format!(
                "The content of the adapter has changed but ListView did not receive a notification. Make sure the content of your adapter is not modified from a background thread, but only from the UI thread. Make sure your adapter calls notifyDataSetChanged() when its content changes. [in ListView({}, class android.widget.ListView)]",
                self.base.view().id(),
            ).encode_utf16().collect();
            return Err(native_throwable_sdk::illegal_state_message(Some(&units)));
        }
        let next = self.base.state().next_selected_position;
        self.base.set_selected_position_int(self, next)?;

        let root = self.base.view().view_root()?;
        let accessibility_focus = match &root {
            Some(root) => unsafe { self.capture_accessibility_focus(root, data_changed)? },
            None => None,
        };
        let focused_child = group.focused_child()?;
        if let Some(focused_child) = &focused_child {
            if !data_changed
                || self.binding.is_fixed_view(focused_child)
                || focused_child.allocation()?.has_transient_state()
                || self.binding.adapter_has_stable_ids()
            {
                if let Some(focused) = parent.find_focus()? {
                    let start = focused.dispatch_start_temporary_detach();
                    if start.is_ok() || focused.view().is_temporarily_detached() {
                        *temporary_focus_detach = Some(focused);
                    }
                    start?;
                }
            }
            unsafe {
                self.request_focus(FOCUS_DOWN, None)?;
            }
        }

        let recycler = self.binding.recycler();
        let first = self.base.state().first_position;
        if data_changed {
            for index in 0..child_count {
                recycler.add_scrap_view(
                    self,
                    &self.required_child(index)?,
                    first.wrapping_add(index),
                )?;
            }
        } else {
            recycler.fill_active_views(self, child_count as usize, first)?;
        }
        self.binding.capture_detaching_fixed_views(self, 0..child_count as usize, detaching_fixed)?;
        unsafe {
            group.detach_all_views_from_parent()?;
        }
        recycler.remove_skipped_scrap(group)?;

        let mode = self.state().layout_mode;
        let selection = unsafe {
            match mode {
                LayoutMode::SetSelection => match new_selected {
                    Some(row) => self.fill_from_selection(row.view().bounds()[1], top, bottom)?,
                    None => self.fill_from_middle(top, bottom)?,
                },
                LayoutMode::Sync => {
                    let (position, offset) = {
                        let base = self.base.state();
                        (base.sync_position, base.specific_top)
                    };
                    self.fill_specific(position, offset)?
                }
                LayoutMode::ForceTop => {
                    self.base.state().first_position = 0;
                    let selected = self.fill_from_top(top)?;
                    self.adjust_views_up_or_down()?;
                    selected
                }
                LayoutMode::ForceBottom => {
                    let last = self.base.count().wrapping_sub(1);
                    let selected = self.fill_up(last, bottom)?;
                    self.adjust_views_up_or_down()?;
                    selected
                }
                LayoutMode::Specific => {
                    let selected = self.reconcile_selected_position();
                    let position = self.base.state().specific_top;
                    let row = self.fill_specific(selected, position)?;
                    if row.is_none() {
                        self.request_focus_after_layout(selected)?;
                    }
                    row
                }
                LayoutMode::MoveSelection => self.move_selection(
                    old_selected.as_ref(),
                    new_selected.as_ref(),
                    delta,
                    top,
                    bottom,
                )?,
                LayoutMode::Normal => {
                    if child_count == 0 {
                        if self.state().stack_from_bottom {
                            let last = self.base.count().wrapping_sub(1);
                            let position = self.look_for_selectable_position(last, false)?;
                            self.base.set_selected_position_int(self, position)?;
                            self.fill_up(self.base.count().wrapping_sub(1), bottom)?
                        } else {
                            let position = self.look_for_selectable_position(0, true)?;
                            self.base.set_selected_position_int(self, position)?;
                            self.fill_from_top(top)?
                        }
                    } else {
                        let (selected, first, count) = {
                            let base = self.base.state();
                            (base.selected_position, base.first_position, base.item_count)
                        };
                        if selected >= 0 && selected < count {
                            self.fill_specific(
                                selected,
                                old_selected
                                    .as_ref()
                                    .map_or(top, |row| row.view().bounds()[1]),
                            )?
                        } else if first < count {
                            self.fill_specific(
                                first,
                                old_first.as_ref().map_or(top, |row| row.view().bounds()[1]),
                            )?
                        } else {
                            self.fill_specific(0, top)?
                        }
                    }
                }
            }
        };
        recycler.scrap_active_views(self)?;
        self.binding.remove_unused_fixed_views(self, &parent)?;
        self.binding.finish_detaching_fixed_views(self, std::mem::take(detaching_fixed))?;
        unsafe {
            self.restore_selection(
                selection.as_ref(),
                focused_child.as_ref(),
                temporary_focus_detach.as_ref(),
            )?;
        }

        if let (Some(root), Some(focus)) = (root, accessibility_focus) {
            unsafe { self.restore_accessibility_focus(&root, focus)? };
        }
        Self::finish_focus_temporary_detach(temporary_focus_detach)?;
        self.state().layout_mode = LayoutMode::Normal;
        self.base.state().data_changed = false;
        unsafe { self.post_position_scroll_after_layout()? };
        let selected = {
            let mut base = self.base.state();
            base.need_sync = false;
            base.selected_position
        };
        self.base.set_next_selected_position_int(self, selected)?;
        unsafe { self.update_scroll_indicator_views()? };
        if self.base.state().item_count > 0 {
            unsafe {
                self.base.check_selection_changed(&self.same()?)?;
            }
        }
        unsafe { self.notify_item_scroll() }
    }

    unsafe fn capture_accessibility_focus(
        &self,
        root: &crate::native_view_root_impl::ViewRootReference,
        data_changed: bool,
    ) -> Result<Option<AccessibilityFocus>> {
        let Some(host) = (unsafe { root.accessibility_focused_view()? }) else { return Ok(None); };
        let Some(child) = self.base.group().direct_child_containing(host.clone())? else { return Ok(None); };
        let keep_host = !data_changed || self.binding.is_fixed_view(&child)
            || (child.allocation()?.has_transient_state() && self.binding.adapter_has_stable_ids());
        let position = self.base.position_for_view(Some(&child))?;
        Ok(Some(AccessibilityFocus { host: keep_host.then_some(host), position }))
    }

    unsafe fn restore_accessibility_focus(
        &self,
        root: &crate::native_view_root_impl::ViewRootReference,
        focus: AccessibilityFocus,
    ) -> Result<()> {
        if unsafe { root.accessibility_focused_view()? }.is_some() {
            return Ok(());
        }
        let child_count = self.base.group().child_count() as i32;
        let view = if let Some(host) = focus.host.filter(|host| host.view().is_attached_to_window()) {
            Some(host)
        } else if focus.position != INVALID_POSITION && child_count > 0 {
            let index = focus.position.wrapping_sub(self.base.first_visible_position());
            self.child(index.clamp(0, child_count - 1))?
        } else {
            None
        };
        if let Some(view) = view {
            unsafe { view.with_read(|read| read.view().request_accessibility_focus(read))? };
        }
        Ok(())
    }

    fn finish_focus_temporary_detach(detached: &mut Option<ViewReference>) -> Result<()> {
        if let Some(focused) = detached.take() {
            if focused.view().is_attached_to_window() {
                focused.dispatch_finish_temporary_detach()?;
            }
        }
        Ok(())
    }

    unsafe fn handle_list_data_changed(&self) -> Result<()> {
        use crate::native_adapter::view::SyncMode;
        let count = self.base.state().item_count;
        let last_count = {
            let mut state = self.state();
            std::mem::replace(&mut state.last_handled_item_count, count)
        };
        self.confirm_checked_positions()?;
        self.binding.recycler().clear_transient_state_views(self.base.group())?;
        if count > 0 {
            let sync = std::mem::take(&mut self.base.state().need_sync);
            if sync {
                let pending = self.state().pending_sync.take();
                drop(pending);
                let (transcript, force_scroll) = {
                    let mut state = self.state();
                    let mode = state.transcript_mode;
                    let force = mode == TRANSCRIPT_NORMAL && std::mem::take(&mut state.force_transcript_scroll);
                    (mode, force)
                };
                if transcript == TRANSCRIPT_ALWAYS_SCROLL || force_scroll {
                    self.state().layout_mode = LayoutMode::ForceBottom;
                    return Ok(());
                }
                if transcript == TRANSCRIPT_NORMAL {
                    let children = self.base.group().child_count() as i32;
                    let end = self.base.view().height().wrapping_sub(self.base.view().padding()[3]);
                    let bottom = if children == 0 { end } else { self.child_bounds(children - 1)?[3] };
                    if self.base.first_visible_position().wrapping_add(children) >= last_count && bottom <= end {
                        self.state().layout_mode = LayoutMode::ForceBottom;
                        return Ok(());
                    }
                    unsafe { self.base.view().awaken_scroll_bars()? };
                }
                let mode = self.base.state().sync_mode;
                if mode == SyncMode::FirstPosition || self.is_in_touch_mode()? {
                    self.state().layout_mode = LayoutMode::Sync;
                    let mut base = self.base.state();
                    base.sync_position = base.sync_position.clamp(0, count - 1);
                    return Ok(());
                }
                let position = self.base.find_sync_position(self)?;
                if position >= 0 && self.look_for_selectable_position(position, true)? == position {
                    let height = {
                        let mut base = self.base.state();
                        base.sync_position = position;
                        base.sync_height
                    };
                    self.state().layout_mode = if height == i64::from(self.base.view().height()) {
                        LayoutMode::Sync
                    } else {
                        LayoutMode::SetSelection
                    };
                    return self.base.set_next_selected_position_int(self, position);
                }
            }
            if !self.is_in_touch_mode()? {
                let position = self.base.selected_item_position().clamp(0, count - 1);
                let down = self.look_for_selectable_position(position, true)?;
                let next = if down >= 0 { down } else { self.look_for_selectable_position(position, false)? };
                if next >= 0 {
                    return self.base.set_next_selected_position_int(self, next);
                }
            } else if self.state().resurrect_to_position >= 0 {
                return Ok(());
            }
        }
        let pending = {
            let mut state = self.state();
            state.layout_mode = if state.stack_from_bottom { LayoutMode::ForceBottom } else { LayoutMode::ForceTop };
            state.selector_position = INVALID_POSITION;
            state.pending_sync.take()
        };
        drop(pending);
        {
            let mut base = self.base.state();
            base.clear_selection();
        }
        unsafe { self.base.check_selection_changed(&self.same()?) }
    }

    unsafe fn restore_selection(
        &self,
        selection: Option<&ViewReference>,
        focused_child: Option<&ViewReference>,
        restore: Option<&ViewReference>,
    ) -> Result<()> {
        if let Some(selected) = selection {
            let items_can_focus = self.state().items_can_focus;
            let selected_object = selected.allocation()?;
            if items_can_focus && self.has_focus() && !selected_object.has_focus() {
                let restored = if focused_child.is_some_and(|child| selected.same_instance(child)) {
                    match restore {
                        Some(restore) => unsafe {
                            restore.allocation()?.request_focus(FOCUS_DOWN, None)?
                        },
                        None => false,
                    }
                } else {
                    false
                };
                let taken = restored || unsafe { selected_object.request_focus(FOCUS_DOWN, None)? };
                if taken {
                    unsafe {
                        selected_object.set_selected(false)?;
                    }
                    self.state().selector_bounds = [0; 4];
                } else {
                    if let Some(focused) = self.base.group().focused_child()? {
                        unsafe {
                            focused.allocation()?.clear_focus()?;
                        }
                    }
                    self.position_selector(INVALID_POSITION, selected)?;
                }
            } else {
                self.position_selector(INVALID_POSITION, selected)?;
            }
            self.state().selected_top = selected.view().bounds()[1];
        } else {
            let (touch, motion_position, selector) = {
                let state = self.state();
                (
                    state.touch_mode,
                    state.motion_position,
                    state.selector_position,
                )
            };
            let in_touch = matches!(touch, TOUCH_MODE_TAP | TOUCH_MODE_DONE_WAITING);
            if in_touch || selector != INVALID_POSITION {
                let position = if in_touch { motion_position } else { selector };
                let first = self.base.state().first_position;
                if let Some(row) = self.child(position.wrapping_sub(first))? {
                    self.position_selector(position, &row)?;
                }
            } else {
                let mut state = self.state();
                state.selected_top = 0;
                state.selector_bounds = [0; 4];
            }
            if self.has_focus() {
                if let Some(restore) = restore {
                    unsafe {
                        restore.allocation()?.request_focus(FOCUS_DOWN, None)?;
                    }
                }
            }
        }
        unsafe { self.update_selector_state() }
    }

    pub(super) fn position_selector(&self, position: i32, row: &ViewReference) -> Result<()> {
        self.position_selector_at(position, row, SelectorHotspot::Unchanged)
    }

    pub(super) fn position_selector_for_focus(&self, position: i32, row: &ViewReference) -> Result<()> {
        self.position_selector_at(position, row, SelectorHotspot::Focus)
    }

    pub(super) fn position_selector_for_touch(
        &self, position: i32, row: &ViewReference, point: [f32; 2],
    ) -> Result<()> {
        self.position_selector_at(position, row, SelectorHotspot::Touch(point))
    }

    fn position_selector_at(
        &self, position: i32, row: &ViewReference, hotspot: SelectorHotspot,
    ) -> Result<()> {
        let (changed, hotspot) = {
            let mut state = self.state();
            let changed = state.selector_position != position;
            let hotspot = match hotspot {
                SelectorHotspot::Focus if changed && position != INVALID_POSITION && state.selector.is_some() => {
                    let [left, top, right, bottom] = state.selector_bounds;
                    Some([left.wrapping_add(right) as f32 * 0.5, top.wrapping_add(bottom) as f32 * 0.5])
                }
                SelectorHotspot::Touch(point) => Some(point),
                _ => None,
            };
            if position != INVALID_POSITION {
                state.selector_position = position;
            }
            (changed, hotspot)
        };
        let mut bounds = row.view().bounds();
        if let Some(item) = row.allocation()?.list_menu_item_view() {
            item.adjust_selection_bounds(&mut bounds)?;
        }
        let selector = {
            let mut state = self.state();
            let padding = state.selector_padding;
            state.selector_bounds = [
                bounds[0].wrapping_sub(padding[0]),
                bounds[1].wrapping_sub(padding[1]),
                bounds[2].wrapping_add(padding[2]),
                bounds[3].wrapping_add(padding[3]),
            ];
            state.selector_child_enabled = row.view().is_enabled();
            state.selector.clone()
        };
        if let Some(selector) = selector {
            unsafe {
                with_drawable(&selector, |drawable| {
                    if changed {
                        drawable.set_visible(false, false)?;
                        drawable.set_state(Some(crate::native_state_set::nothing()))?;
                    }
                    let [left, top, right, bottom] = self.state().selector_bounds;
                    drawable.set_bounds(crate::native_graphics_drawable::Rect { left, top, right, bottom })?;
                    if changed && self.base.view().visibility() == 0 {
                        drawable.set_visible(true, false)?;
                    }
                    Ok(())
                })?;
                if changed { self.update_selector_state()?; }
                if let Some([x, y]) = hotspot {
                    with_drawable(&selector, |drawable| drawable.set_hotspot(x, y))?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn set_selection_after_header_view(&self) -> Result<()> {
        let count = self.binding.header_views_count();
        if count > 0 {
            self.base.state().next_selected_position = 0;
        } else if self.binding.adapter().is_some() {
            self.set_selection_from_top(count, 0)?;
        } else {
            self.base.state().next_selected_position = count;
            self.state().layout_mode = LayoutMode::SetSelection;
        }
        Ok(())
    }

    pub(super) fn set_selection_from_top(&self, mut position: i32, y: i32) -> Result<()> {
        check_ui_owner(self.base.view())?;
        if self.binding.adapter().is_none() {
            return Ok(());
        }
        if !self.is_in_touch_mode()? {
            position = self.look_for_selectable_position(position, true)?;
            if position >= 0 {
                self.base.set_next_selected_position_int(self, position)?;
            }
        } else {
            self.state().resurrect_to_position = position;
        }
        if position >= 0 {
            let padding = {
                let mut state = self.state();
                state.layout_mode = LayoutMode::Specific;
                state.list_padding[1]
            };
            let sync = {
                let mut state = self.base.state();
                state.specific_top = padding.wrapping_add(y);
                if state.need_sync {
                    state.sync_position = position;
                }
                state.need_sync
            };
            if sync {
                let id = self.binding.required_adapter()?.item_id(position)?;
                self.base.state().sync_row_id = id;
            }
            self.stop_position_scroll()?;
            self.base.view().request_layout()?;
        }
        Ok(())
    }

    pub(super) unsafe fn make_and_add_view(
        &self,
        position: i32,
        y: i32,
        down: bool,
        selected: bool,
    ) -> Result<ViewReference> {
        let recycler = self.binding.recycler();
        let changed = self.base.state().data_changed;
        if !changed {
            if let Some(child) = recycler.active_view(position)? {
                unsafe {
                    self.setup_child(&child, position, y, down, selected, true)?;
                }
                return Ok(child);
            }
        }
        let mut scrap = false;
        let child = self.obtain_list_row(position, &mut scrap)?;
        unsafe {
            self.setup_child(&child, position, y, down, selected, scrap)?;
        }
        Ok(child)
    }

    pub(super) unsafe fn add_adjacent_focus_row(
        &self, adjacent: &ViewReference, position: i32, down: bool,
    ) -> Result<ViewReference> {
        let mut scrap = false;
        let row = unsafe { self.obtain_list_row(position, &mut scrap)? };
        // getView can change the divider or the adjacent row's bounds. Read both
        // after the adapter returns, as ListView.addViewAbove/addViewBelow do.
        let divider = self.state().divider_height;
        let [_, top, _, bottom] = adjacent.view().bounds();
        let edge = if down { bottom.wrapping_add(divider) } else { top.wrapping_sub(divider) };
        unsafe { self.setup_child(&row, position, edge, down, false, scrap)? };
        Ok(row)
    }

    unsafe fn setup_child(
        &self,
        child: &ViewReference,
        position: i32,
        y: i32,
        down: bool,
        selected: bool,
        attached: bool,
    ) -> Result<()> {
        trace_begin(TRACE_TAG_VIEW, Some("setupListItem"));
        let mut mounting = false;
        let result = unsafe { self.setup_child_body(child, position, y, down, selected, attached, &mut mounting) };
        if result.is_err() {
            let group = self.base.group();
            if mounting {
                if let (Ok(receiver), Ok(source)) = (child.allocation(), group.view().reference()) {
                    // setupChild can publish before measure/layout or the attach callback throws.
                    let _ = unsafe { group.remove_view_in_layout(Some(receiver), Some(&source), Some(child)) };
                }
            }
            self.retire_failed_row(child);
        }
        trace_end(TRACE_TAG_VIEW);
        result
    }

    unsafe fn setup_child_body(
        &self, child: &ViewReference, position: i32, y: i32, down: bool, selected: bool,
        attached: bool, mounting: &mut bool,
    ) -> Result<()> {
        let left = self.state().list_padding[0];
        let selected = selected && self.should_show_selector()?;
        let pressed = {
            let state = self.state();
            state.touch_mode > TOUCH_MODE_DOWN
                && state.touch_mode < TOUCH_MODE_SCROLL
                && state.motion_position == position
        };
        let (was_selected, was_pressed, layout_requested) =
            child.view().selection_press_and_layout_request();
        let update_selected = selected != was_selected;
        let update_pressed = pressed != was_pressed;
        let needs_measure = !attached || update_selected || layout_requested;
        let (params, _) = self.child_layout_params(child)?;
        let row = params
            .list_layout()
            .ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        self.record_row_metadata(row, position)?;
        let receiver = child.allocation()?;
        unsafe {
            if update_selected {
                receiver.set_selected(selected)?;
            }
            if update_pressed {
                receiver.set_pressed(pressed)?;
            }
        }
        unsafe { self.apply_row_choice(receiver.as_ref(), position)? };
        let row_state = *row.fields();
        let index = if down { -1 } else { 0 };
        let group = self.base.group();
        *mounting = true;
        if (attached && !row_state.force_add)
            || (row_state.recycled_header_footer
                && row_state.view_type == HEADER_OR_FOOTER_VIEW_TYPE)
        {
            unsafe {
                group.attach_view_to_parent(receiver.clone(), index, params.clone())?;
            }
            if attached {
                let params = child.view().layout_params().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let previous = ListLayoutParams::checked(&params)?.fields().scrapped_from_position;
                if previous != position {
                    child.with_read(|read| unsafe {
                        receiver.jump_drawables_to_current_state(Some(read))
                    })?;
                }
            }
        } else {
            {
                let mut fields = row.fields();
                fields.force_add = false;
                if fields.view_type == HEADER_OR_FOOTER_VIEW_TYPE {
                    fields.recycled_header_footer = true;
                }
            }
            let parent = self.base.view().reference()?;
            unsafe {
                group.add_view_in_layout(child, index, params.clone(), Some(&parent))?;
            }
            child.with_read(|read| unsafe {
                receiver
                    .resolve_rtl_properties_if_needed(Some(read))
                    .map(|_| ())
            })?;
        }
        if needs_measure {
            let width = self.state().width_measure_spec;
            unsafe {
                self.measure_row(
                    child,
                    params.as_ref(),
                    width,
                    self.base.view().measured_height(),
                )?;
            }
        } else {
            group.cleanup_layout_state(child);
        }
        let height = child.view().measured_height();
        let top = if down { y } else { y.wrapping_sub(height) };
        if needs_measure {
            unsafe {
                child.layout(
                    left,
                    top,
                    left.wrapping_add(child.view().measured_width()),
                    top.wrapping_add(height),
                )?;
            }
        } else {
            unsafe {
                child
                    .view()
                    .offset_left_and_right(left.wrapping_sub(child.view().bounds()[0]))?;
                child
                    .view()
                    .offset_top_and_bottom(top.wrapping_sub(child.view().bounds()[1]))?;
            }
        }
        if self.state().caching_started && !child.view().is_drawing_cache_enabled() {
            unsafe { child.view().set_drawing_cache_enabled(true)?; }
        }
        Ok(())
    }

    pub(super) unsafe fn remeasure_selected_row(&self, index: i32, selected: bool) -> Result<()> {
        let Some(row) = self.child(index)? else { return Ok(()); };
        let receiver = row.allocation()?;
        let [_, top, _, bottom] = row.view().bounds();
        let old_height = bottom.wrapping_sub(top);
        let (params, _) = self.child_layout_params(&row)?;
        let (left, width) = {
            let state = self.state();
            (state.list_padding[0], state.width_measure_spec)
        };
        unsafe {
            receiver.set_selected(selected)?;
            self.measure_row(&row, params.as_ref(), width, self.base.view().measured_height())?;
        }
        let new_height = row.view().measured_height();
        let delta = new_height.wrapping_sub(old_height);
        if delta != 0 {
            unsafe {
                row.layout(left, top, left.wrapping_add(row.view().measured_width()),
                    top.wrapping_add(new_height))?;
            }
            for index in (index + 1)..self.base.group().child_count() as i32 {
                unsafe { self.required_child(index)?.view().offset_top_and_bottom(delta)? };
            }
        }
        Ok(())
    }

    unsafe fn fill_down(&self, mut position: i32, mut top: i32) -> Result<Option<ViewReference>> {
        let mut end = self.base.view().height();
        if self.base.group().clips_children_to_padding() {
            end = end.wrapping_sub(self.state().list_padding[3]);
        }
        let mut selected = None;
        while top < end && position < self.base.state().item_count {
            let is_selected = position == self.base.state().selected_position;
            let row = unsafe { self.make_and_add_view(position, top, true, is_selected)? };
            top = row.view().bounds()[3].wrapping_add(self.state().divider_height);
            if is_selected {
                selected = Some(row);
            }
            position = position.wrapping_add(1);
        }
        Ok(selected)
    }

    unsafe fn fill_up(&self, mut position: i32, mut bottom: i32) -> Result<Option<ViewReference>> {
        let end = if self.base.group().clips_children_to_padding() {
            self.state().list_padding[1]
        } else {
            0
        };
        let mut selected = None;
        while bottom > end && position >= 0 {
            let is_selected = position == self.base.state().selected_position;
            let row = match unsafe { self.make_and_add_view(position, bottom, false, is_selected) } {
                Ok(row) => row,
                Err(error) => {
                    // Earlier rows in this upward fill were already prepended.
                    self.base.state().first_position = position.wrapping_add(1);
                    return Err(error);
                }
            };
            bottom = row.view().bounds()[1].wrapping_sub(self.state().divider_height);
            if is_selected {
                selected = Some(row);
            }
            position = position.wrapping_sub(1);
        }
        self.base.state().first_position = position.wrapping_add(1);
        Ok(selected)
    }

    unsafe fn fill_from_top(&self, top: i32) -> Result<Option<ViewReference>> {
        let first = {
            let mut state = self.base.state();
            state.first_position = state
                .first_position
                .min(state.selected_position)
                .min(state.item_count.wrapping_sub(1))
                .max(0);
            state.first_position
        };
        unsafe { self.fill_down(first, top) }
    }

    unsafe fn fill_specific(&self, position: i32, top: i32) -> Result<Option<ViewReference>> {
        let selected = self.base.state().selected_position == position;
        let row = unsafe { self.make_and_add_view(position, top, true, selected)? };
        self.base.state().first_position = position;
        let (others, stack_from_bottom) = unsafe { self.fill_around(&row, position)? };
        unsafe {
            self.correct_after_fill(!stack_from_bottom)?;
        }
        Ok(if selected { Some(row) } else { others })
    }

    unsafe fn fill_from_middle(&self, top: i32, bottom: i32) -> Result<Option<ViewReference>> {
        let position = self.reconcile_selected_position();
        let row = unsafe { self.make_and_add_view(position, top, true, true)? };
        self.base.state().first_position = position;
        let height = bottom.wrapping_sub(top);
        let row_height = row.view().measured_height();
        if row_height <= height {
            unsafe {
                row.view()
                    .offset_top_and_bottom(height.wrapping_sub(row_height) / 2)?;
            }
        }
        unsafe {
            self.fill_around(&row, position)?;
            self.correct_viewport()?;
        }
        Ok(Some(row))
    }

    unsafe fn fill_from_selection(
        &self,
        row_top: i32,
        top: i32,
        bottom: i32,
    ) -> Result<Option<ViewReference>> {
        let selected = self.base.state().selected_position;
        let [top, bottom] = self.selection_pixels(selected, top, bottom);
        let row = unsafe { self.make_and_add_view(selected, row_top, true, true)? };
        let bounds = row.view().bounds();
        let mut offset = 0;
        if bounds[3] > bottom {
            offset = bounds[1]
                .wrapping_sub(top)
                .min(bounds[3].wrapping_sub(bottom))
                .wrapping_neg();
        } else if bounds[1] < top {
            offset = top
                .wrapping_sub(bounds[1])
                .min(bottom.wrapping_sub(bounds[3]));
        }
        if offset != 0 {
            unsafe {
                row.view().offset_top_and_bottom(offset)?;
            }
        }
        unsafe {
            self.fill_around(&row, selected)?;
            self.correct_viewport()?;
        }
        Ok(Some(row))
    }

    unsafe fn move_selection(
        &self,
        old: Option<&ViewReference>,
        new: Option<&ViewReference>,
        delta: i32,
        children_top: i32,
        children_bottom: i32,
    ) -> Result<Option<ViewReference>> {
        let selected = self.base.state().selected_position;
        let [top, bottom] = self.selection_pixels(selected, children_top, children_top);
        let half_height = children_bottom.wrapping_sub(children_top) / 2;
        if delta > 0 {
            let old = old.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let old = unsafe {
                self.make_and_add_view(
                    selected.wrapping_sub(1),
                    old.view().bounds()[1],
                    true,
                    false,
                )?
            };
            // The same divider is used for the newly selected row and both fills.
            let divider = self.state().divider_height;
            let y = old.view().bounds()[3].wrapping_add(divider);
            let row = unsafe { self.make_and_add_view(selected, y, true, true)? };
            let bounds = row.view().bounds();
            if bounds[3] > bottom {
                let offset = bounds[1]
                    .wrapping_sub(top)
                    .min(bounds[3].wrapping_sub(bottom))
                    .min(half_height)
                    .wrapping_neg();
                unsafe {
                    old.view().offset_top_and_bottom(offset)?;
                    row.view().offset_top_and_bottom(offset)?;
                }
            }
            // Each fill reads the selected position after the preceding View callbacks.
            if self.state().stack_from_bottom {
                let below = self.base.state().selected_position.wrapping_add(1);
                unsafe { self.fill_down(below, row.view().bounds()[3].wrapping_add(divider))? };
                unsafe { self.adjust_views_up_or_down()? };
                let above = self.base.state().selected_position.wrapping_sub(2);
                unsafe { self.fill_up(above, row.view().bounds()[1].wrapping_sub(divider))? };
            } else {
                let above = self.base.state().selected_position.wrapping_sub(2);
                unsafe { self.fill_up(above, row.view().bounds()[1].wrapping_sub(divider))? };
                unsafe { self.adjust_views_up_or_down()? };
                let below = self.base.state().selected_position.wrapping_add(1);
                unsafe { self.fill_down(below, row.view().bounds()[3].wrapping_add(divider))? };
            }
            return Ok(Some(row));
        }
        let (anchor, down) = if delta < 0 {
            match new {
                Some(new) => (new.view().bounds()[1], true),
                None => (
                    old.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .view()
                        .bounds()[1],
                    false,
                ),
            }
        } else {
            (
                old.ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .view()
                    .bounds()[1],
                true,
            )
        };
        let row = unsafe { self.make_and_add_view(selected, anchor, down, true)? };
        let bounds = row.view().bounds();
        if delta < 0 && bounds[1] < top {
            let offset = top
                .wrapping_sub(bounds[1])
                .min(bottom.wrapping_sub(bounds[3]))
                .min(half_height);
            unsafe {
                row.view().offset_top_and_bottom(offset)?;
            }
        } else if delta == 0 && anchor < children_top && bounds[3] < children_top.wrapping_add(20) {
            unsafe {
                row.view()
                    .offset_top_and_bottom(children_top.wrapping_sub(bounds[1]))?;
            }
        }
        unsafe {
            self.fill_around(&row, selected)?;
        }
        Ok(Some(row))
    }

    fn selection_pixels(&self, position: i32, top: i32, bottom: i32) -> [i32; 2] {
        let edge = self.base.view().vertical_fading_edge_length();
        let count = self.base.state().item_count;
        [
            if position > 0 {
                top.wrapping_add(edge)
            } else {
                top
            },
            if position != count.wrapping_sub(1) {
                bottom.wrapping_sub(edge)
            } else {
                bottom
            },
        ]
    }

    unsafe fn fill_around(
        &self,
        row: &ViewReference,
        position: i32,
    ) -> Result<(Option<ViewReference>, bool)> {
        let (stack, divider) = {
            let state = self.state();
            (state.stack_from_bottom, state.divider_height)
        };
        let above_position = position.wrapping_sub(1);
        let above;
        let below;
        if stack {
            below = unsafe {
                self.fill_down(
                    position.wrapping_add(1),
                    row.view().bounds()[3].wrapping_add(divider),
                )?
            };
            unsafe {
                self.adjust_views_up_or_down()?;
            }
            above = unsafe {
                self.fill_up(above_position, row.view().bounds()[1].wrapping_sub(divider))?
            };
        } else {
            above = unsafe {
                self.fill_up(above_position, row.view().bounds()[1].wrapping_sub(divider))?
            };
            unsafe {
                self.adjust_views_up_or_down()?;
            }
            below = unsafe {
                self.fill_down(
                    position.wrapping_add(1),
                    row.view().bounds()[3].wrapping_add(divider),
                )?
            };
        }
        Ok((above.or(below), stack))
    }

    unsafe fn adjust_views_up_or_down(&self) -> Result<()> {
        let count = self.base.group().child_count() as i32;
        if count == 0 {
            return Ok(());
        }
        let (first, total) = {
            let base = self.base.state();
            (base.first_position, base.item_count)
        };
        let (stack, divider, padding) = {
            let state = self.state();
            (
                state.stack_from_bottom,
                state.divider_height,
                state.list_padding,
            )
        };
        let delta = if stack {
            let end = self.base.view().height().wrapping_sub(padding[3]);
            let mut delta =
                self.required_child(count.wrapping_sub(1))?.view().bounds()[3].wrapping_sub(end);
            if first.wrapping_add(count) < total {
                delta = delta.wrapping_add(divider);
            }
            delta.min(0)
        } else {
            let mut delta = self.required_child(0)?.view().bounds()[1].wrapping_sub(padding[1]);
            if first != 0 {
                delta = delta.wrapping_sub(divider);
            }
            delta.max(0)
        };
        unsafe { self.offset_rows(delta.wrapping_neg()) }
    }

    unsafe fn correct_viewport(&self) -> Result<()> {
        let down = !self.state().stack_from_bottom;
        unsafe { self.correct_after_fill(down) }
    }

    pub(super) unsafe fn fill_gap(&self, down: bool) -> Result<()> {
        let count = self.base.group().child_count() as i32;
        let first = self.base.first_visible_position();
        let (divider, padding) = {
            let state = self.state();
            (state.divider_height, state.list_padding)
        };
        let clip = self.base.group().clips_children_to_padding();
        if down {
            let top = if count > 0 {
                self.required_child(count - 1)?.view().bounds()[3].wrapping_add(divider)
            } else if clip {
                padding[1]
            } else {
                0
            };
            unsafe { self.fill_down(first.wrapping_add(count), top)? };
        } else {
            let bottom = if count > 0 {
                self.required_child(0)?.view().bounds()[1].wrapping_sub(divider)
            } else {
                self.base.view().height().wrapping_sub(if clip { padding[3] } else { 0 })
            };
            unsafe { self.fill_up(first.wrapping_sub(1), bottom)? };
        }
        unsafe { self.correct_after_fill(down) }
    }

    unsafe fn correct_after_fill(&self, down: bool) -> Result<()> {
        let count = self.base.group().child_count() as i32;
        if count == 0 {
            return Ok(());
        }
        let (first, total) = {
            let base = self.base.state();
            (base.first_position, base.item_count)
        };
        let last_position = first.wrapping_add(count).wrapping_sub(1);
        let last_item = total.wrapping_sub(1);
        let at_edge = if down {
            last_position == last_item
        } else {
            first == 0
        };
        if !at_edge {
            return Ok(());
        }
        let padding = self.state().list_padding;
        let start = padding[1];
        let end = self.base.view().height().wrapping_sub(padding[3]);
        let top_row = self.required_child(0)?;
        let bottom_row = self.required_child(count.wrapping_sub(1))?;
        let top = top_row.view().bounds()[1];
        let bottom = bottom_row.view().bounds()[3];
        if down {
            let mut gap = end.wrapping_sub(bottom);
            if gap > 0 && (first > 0 || top < start) {
                if first == 0 {
                    gap = gap.min(start.wrapping_sub(top));
                }
                unsafe {
                    self.offset_rows(gap)?;
                }
                let first = self.base.state().first_position;
                if first > 0 {
                    let bottom = top_row.view().bounds()[1].wrapping_sub(self.state().divider_height);
                    unsafe {
                        self.fill_up(first.wrapping_sub(1), bottom)?;
                        self.adjust_views_up_or_down()?;
                    }
                }
            }
        } else {
            let mut gap = top.wrapping_sub(start);
            if gap <= 0 {
                return Ok(());
            }
            if last_position < last_item || bottom > end {
                if last_position == last_item {
                    gap = gap.min(bottom.wrapping_sub(end));
                }
                unsafe {
                    self.offset_rows(gap.wrapping_neg())?;
                }
                if last_position < self.base.state().item_count.wrapping_sub(1) {
                    let top = bottom_row.view().bounds()[3].wrapping_add(self.state().divider_height);
                    unsafe {
                        self.fill_down(last_position.wrapping_add(1), top)?;
                        self.adjust_views_up_or_down()?;
                    }
                }
            } else if last_position == last_item {
                unsafe {
                    self.adjust_views_up_or_down()?;
                }
            }
        }
        Ok(())
    }

    pub(super) unsafe fn offset_rows(&self, delta: i32) -> Result<()> {
        if delta == 0 {
            return Ok(());
        }
        for index in 0..self.base.group().child_count() as i32 {
            unsafe {
                self.required_child(index)?
                    .view()
                    .offset_top_and_bottom(delta)?;
            }
        }
        Ok(())
    }

    fn reconcile_selected_position(&self) -> i32 {
        let (selected, count) = {
            let base = self.base.state();
            (base.selected_position, base.item_count)
        };
        let selected = if selected < 0 {
            self.state().resurrect_to_position
        } else {
            selected
        };
        selected.max(0).min(count.wrapping_sub(1))
    }

}
