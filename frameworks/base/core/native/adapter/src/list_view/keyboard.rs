// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ListView.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original ListView key navigation over the attached rows and adapter selection.

use super::{
    super::view::{AdapterViewOwner, INVALID_POSITION},
    input::Kind,
    scroll_listener::IDLE,
    LayoutMode, ListView, Result, ViewObject, ViewReference, TOUCH_MODE_REST,
};
use crate::native_rect::Rect;
use crate::{native_key_event::KeyEvent, native_view_configuration::ViewConfiguration};
use std::sync::{Arc, Mutex, PoisonError};

const ACTION_UP: i32 = 1;
const ALT: i32 = 0x02;
const SHIFT: i32 = 0x01;
const DPAD_UP: i32 = 19;
const DPAD_DOWN: i32 = 20;
const DPAD_LEFT: i32 = 21;
const DPAD_RIGHT: i32 = 22;
const FOCUS_LEFT: i32 = 17;
const FOCUS_RIGHT: i32 = 66;
const TAB: i32 = 61;
const PAGE_UP: i32 = 92;
const PAGE_DOWN: i32 = 93;
const MOVE_HOME: i32 = 122;
const MOVE_END: i32 = 123;
const MAX_SCROLL_FACTOR: f32 = 0.33;
const MIN_PREVIEW: i32 = 2;
const SOUND_NAVIGATION_UP: i32 = 2;
const SOUND_NAVIGATION_DOWN: i32 = 4;

impl ListView {
    pub(super) fn max_scroll_amount(&self) -> i32 {
        (MAX_SCROLL_FACTOR * self.base.view().height() as f32) as i32
    }

    pub(super) unsafe fn list_focus_changed(
        &self,
        gain: bool,
        direction: i32,
        previous: Option<&Arc<Mutex<Rect>>>,
    ) -> Result<()> {
        let view = self.base.view();
        unsafe { view.on_focus_changed_super(self, gain, direction, previous)? };

        // AbsListView refreshes a detached observer's count before resurrecting selection.
        let selected = self.base.state().selected_position;
        if gain && selected < 0 && !self.is_in_touch_mode()? {
            if !view.is_attached_to_window() {
                if let Some(adapter) = self.binding.adapter() {
                    {
                        let mut state = self.base.state();
                        state.data_changed = true;
                        state.old_item_count = state.item_count;
                    }
                    let count = adapter.count()?;
                    self.base.state().item_count = count;
                }
            }
            unsafe { self.resurrect_selection()? };
        }

        let (Some(adapter), true, Some(previous)) = (self.binding.adapter(), gain, previous) else {
            return view.request_layout();
        };
        let [scroll_x, scroll_y] = view.scroll();
        {
            let mut rect = previous.lock().unwrap_or_else(PoisonError::into_inner);
            rect.left = rect.left.wrapping_add(scroll_x);
            rect.right = rect.right.wrapping_add(scroll_x);
            rect.top = rect.top.wrapping_add(scroll_y);
            rect.bottom = rect.bottom.wrapping_add(scroll_y);
        }
        let group = self.base.group();
        if adapter.count()?
            < (group.child_count() as i32).wrapping_add(self.base.first_visible_position())
        {
            self.state().layout_mode = LayoutMode::Normal;
            unsafe { self.layout_children()? };
        }

        let first = self.base.first_visible_position();
        let mut closest = None;
        let mut minimum = i32::MAX;
        for index in 0..group.child_count() as i32 {
            if !adapter.is_enabled(first.wrapping_add(index))? {
                continue;
            }
            let child = self.required_child(index)?;
            let mut bounds = child.view().drawing_rect();
            group.offset_descendant_rect_to_my_coords(child.view(), &mut bounds)?;
            let source = {
                let rect = previous.lock().unwrap_or_else(PoisonError::into_inner);
                [rect.left, rect.top, rect.right, rect.bottom]
            };
            let distance = focus_distance(source, bounds, direction)?;
            if distance < minimum {
                minimum = distance;
                closest = Some((index, child.view().bounds()[1]));
            }
        }
        match closest {
            Some((index, top)) => self.set_selection_from_top(
                self.base.first_visible_position().wrapping_add(index),
                top,
            ),
            None => view.request_layout(),
        }
    }

    pub(super) unsafe fn list_key(&self, code: i32, repeat: i32, event: &KeyEvent) -> Result<bool> {
        if self.binding.adapter().is_none() || !self.base.view().is_attached_to_window() {
            return Ok(false);
        }
        if self.base.state().data_changed {
            unsafe { self.layout_children()? };
        }
        let no_modifiers = event.has_no_modifiers();
        if event.action() == ACTION_UP {
            if KeyEvent::is_confirm_key(code) && unsafe { self.release_confirm_key()? } {
                return Ok(true);
            }
            if unsafe { self.send_to_text_filter(code, repeat, event)? } {
                return Ok(true);
            }
            return unsafe { self.base.view().on_key_up_super(self, code, event) };
        }
        if KeyEvent::is_confirm_key(code) && no_modifiers {
            if unsafe { self.resurrect_selection_if_needed()? } {
                return Ok(true);
            }
            if event.repeat_count() == 0 && self.base.group().child_count() > 0 {
                unsafe { self.press_confirm_key()? };
                return Ok(true);
            }
        }
        let handled = match code {
            DPAD_UP | DPAD_DOWN if no_modifiers => {
                if unsafe { self.resurrect_selection_if_needed()? } {
                    return Ok(true);
                }
                let mut handled = false;
                for _ in 0..repeat {
                    if !unsafe { self.arrow_scroll(code == DPAD_DOWN)? } {
                        break;
                    }
                    handled = true;
                }
                Ok(handled)
            }
            DPAD_UP | DPAD_DOWN if event.has_modifiers(ALT)? => Ok(unsafe {
                self.resurrect_selection_if_needed()? || self.full_scroll(code == DPAD_DOWN)?
            }),
            DPAD_LEFT | DPAD_RIGHT if no_modifiers => unsafe {
                self.horizontal_focus_in_item(if code == DPAD_LEFT { FOCUS_LEFT } else { FOCUS_RIGHT })
            },
            PAGE_UP | PAGE_DOWN if no_modifiers => Ok(unsafe {
                self.resurrect_selection_if_needed()? || self.page_scroll(code == PAGE_DOWN)?
            }),
            PAGE_UP | PAGE_DOWN if event.has_modifiers(ALT)? => Ok(unsafe {
                self.resurrect_selection_if_needed()? || self.full_scroll(code == PAGE_DOWN)?
            }),
            MOVE_HOME | MOVE_END if no_modifiers => Ok(unsafe {
                self.resurrect_selection_if_needed()? || self.full_scroll(code == MOVE_END)?
            }),
            TAB if no_modifiers || event.has_modifiers(SHIFT)? => Ok(unsafe {
                self.resurrect_selection_if_needed()? || self.arrow_scroll(no_modifiers)?
            }),
            _ => Ok(false),
        }?;
        if handled || unsafe { self.send_to_text_filter(code, repeat, event)? } {
            return Ok(true);
        }
        if event.action() == 0 {
            return unsafe { self.base.view().on_key_down_super(self, code, event) };
        }
        Ok(false)
    }

    unsafe fn horizontal_focus_in_item(&self, direction: i32) -> Result<bool> {
        if !self.state().items_can_focus || self.base.group().child_count() == 0 {
            return Ok(false);
        }
        let Some(selected) = self.selected_view()? else {
            return Ok(false);
        };
        let selected_object = selected.allocation()?;
        let Some(selected_group) = selected_object.inherited_group().filter(|_| selected_object.has_focus()) else {
            return Ok(false);
        };
        let current = selected.find_focus()?;
        if let Some(next) = unsafe { selected_group.find_next_focus(current.as_ref(), None, direction)? } {
            let bounds = current.as_ref().map(|current| -> Result<Rect> {
                let mut bounds = current.with_read(|read| unsafe { current.allocation()?.focused_rectangle(read) })?;
                let group = self.base.group();
                group.offset_descendant_rect_to_my_coords(current.view(), &mut bounds)?;
                group.offset_rect_into_descendant_coords(next.view(), &mut bounds)?;
                Ok(Rect { left: bounds[0], top: bounds[1], right: bounds[2], bottom: bounds[3] })
            }).transpose()?;
            if unsafe { next.allocation()?.request_focus(direction, bounds.as_ref())? } {
                return Ok(true);
            }
        }
        let root = self.base.view().root_view()?.allocation()?;
        let root = root.inherited_group().ok_or_else(|| native_throwable_sdk::class_cast_message(None))?;
        let Some(next) = (unsafe { root.find_next_focus(current.as_ref(), None, direction)? }) else {
            return Ok(false);
        };
        let mut candidate = Some(next.view().clone());
        while let Some(view) = candidate {
            if Arc::ptr_eq(&view, self.base.view()) {
                return Ok(true);
            }
            candidate = view.parent()?.and_then(|parent| parent.field_view());
        }
        Ok(false)
    }

    unsafe fn press_confirm_key(&self) -> Result<()> {
        let view = self.base.view();
        let (selector, [left, top, right, bottom]) = {
            let state = self.state();
            (state.selector.clone(), state.selector_bounds)
        };
        let Some(selector) = selector else { return Ok(()); };
        if !view.is_enabled()
            || !view.is_clickable()
            || !(self.is_focused()? || self.touch_mode_draws_in_pressed_state())
            || left >= right
            || top >= bottom
        {
            return Ok(());
        }
        let row = self.selected_view()?;
        if let Some(row) = row.as_ref() {
            if unsafe { row.allocation()?.has_explicit_focusable()? } {
                return Ok(());
            }
        }
        unsafe { self.press_row(row.as_ref(), true)? };
        let long_clickable = view.is_long_clickable();
        unsafe {
            Self::set_selector_transition(&selector, || long_clickable.then(ViewConfiguration::long_press_timeout).transpose())?;
        }
        if long_clickable && !self.base.state().data_changed {
            let attach_count = view.window_attach_count();
            unsafe {
                self.schedule_press(Kind::KeyLongPress(attach_count), ViewConfiguration::long_press_timeout()?)?
            };
        }
        Ok(())
    }

    pub(super) unsafe fn check_key_long_press(&self, attach_count: i32) -> Result<()> {
        let view = self.base.view();
        if !view.is_pressed() { return Ok(()); }
        let (position, first) = {
            let state = self.base.state();
            (state.selected_position, state.first_position)
        };
        if position < 0 { return Ok(()); }
        let row = self.child(position.wrapping_sub(first))?;
        if self.base.state().data_changed {
            unsafe { self.set_pressed(false)?; }
            if let Some(row) = row {
                unsafe { row.allocation()?.set_pressed(false)?; }
            }
            return Ok(());
        }
        if view.window_attach_count() != attach_count { return Ok(()); }
        let (position, id) = {
            let state = self.base.state();
            (state.selected_position, state.selected_row_id)
        };
        if unsafe { self.call_long_click(row.as_ref(), position, id, None)? } {
            unsafe { self.set_pressed(false)?; }
            let row = row.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { row.allocation()?.set_pressed(false)?; }
        }
        Ok(())
    }

    unsafe fn release_confirm_key(&self) -> Result<bool> {
        let view = self.base.view();
        if !view.is_enabled() {
            return Ok(true);
        }
        let position = self.base.state().selected_position;
        if !view.is_clickable() || !view.is_pressed() || position < 0 {
            return Ok(false);
        }
        let Some(adapter) = self.binding.adapter() else { return Ok(false); };
        if position >= adapter.count()? { return Ok(false); }
        let (position, first) = {
            let state = self.base.state();
            (state.selected_position, state.first_position)
        };
        if let Some(row) = self.child(position.wrapping_sub(first))? {
            let (position, id) = {
                let state = self.base.state();
                (state.selected_position, state.selected_row_id)
            };
            unsafe {
                self.perform_list_click(Some(&row), position, id)?;
                row.allocation()?.set_pressed(false)?;
            }
        }
        unsafe { self.set_pressed(false)?; }
        Ok(true)
    }

    unsafe fn resurrect_selection_if_needed(&self) -> Result<bool> {
        if self.base.state().selected_position >= 0 {
            return Ok(false);
        }
        if unsafe { self.resurrect_selection()? } {
            unsafe { self.update_selector_state()? };
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub(super) unsafe fn resurrect_selection(&self) -> Result<bool> {
        let count = self.base.group().child_count() as i32;
        if count == 0 {
            return Ok(false);
        }
        let first = self.base.first_visible_position();
        let end = first.wrapping_add(count);
        let (target, [_, mut top, _, bottom]) = {
            let state = self.state();
            (state.resurrect_to_position, state.list_padding)
        };
        let view = self.base.view();
        let mut bottom = view.height().wrapping_sub(bottom);
        let fade = view.vertical_fading_edge_length();
        let down = target < end;
        let (start, row_top) = if (first..end).contains(&target) {
            let [_, child_top, _, child_bottom] = self.child_bounds(target - first)?;
            let row_top = if child_top < top {
                top.wrapping_add(fade)
            } else if child_bottom > bottom {
                let height = self
                    .required_child(target - first)?
                    .view()
                    .measured_height();
                bottom.wrapping_sub(height).wrapping_sub(fade)
            } else {
                child_top
            };
            (target, row_top)
        } else if down {
            let first_top = self.child_bounds(0)?[1];
            if first > 0 || first_top < top {
                top = top.wrapping_add(fade);
            }
            let mut result = (first, first_top);
            for index in 0..count {
                let row_top = self.child_bounds(index)?[1];
                if row_top >= top {
                    result = (first.wrapping_add(index), row_top);
                    break;
                }
            }
            result
        } else {
            let [_, last_top, _, last_bottom] = self.child_bounds(count - 1)?;
            if end < self.base.count() || last_bottom > bottom {
                bottom = bottom.wrapping_sub(fade);
            }
            let mut result = (end - 1, last_top);
            for index in (0..count).rev() {
                let [_, row_top, _, row_bottom] = self.child_bounds(index)?;
                if row_bottom <= bottom {
                    result = (first.wrapping_add(index), row_top);
                    break;
                }
            }
            result
        };
        self.state().resurrect_to_position = INVALID_POSITION;
        self.cancel_fling()?;
        self.stop_position_scroll()?;
        self.state().touch_mode = TOUCH_MODE_REST;
        unsafe { self.clear_scrolling_cache()? };
        self.base.state().specific_top = row_top;
        let selected = self.look_for_selectable_position(start, down)?;
        let found = (first..end).contains(&selected);
        if found {
            self.state().layout_mode = LayoutMode::Specific;
            unsafe {
                self.update_selector_state()?;
                self.layout_key_selection(selected)?;
                self.notify_item_scroll()?;
            }
        }
        self.report_scroll_state(IDLE)?;
        Ok(found)
    }

    unsafe fn layout_key_selection(&self, position: i32) -> Result<()> {
        let selected = self.base.state().selected_position;
        self.base.set_next_selected_position_int(self, position)?;
        unsafe { self.layout_children()? };
        if selected >= 0 && selected.abs_diff(position) == 1 {
            unsafe { self.base.view().awaken_scroll_bars()? };
        }
        Ok(())
    }

    unsafe fn page_scroll(&self, down: bool) -> Result<bool> {
        let count = self.base.count();
        let children = self.base.group().child_count() as i32;
        let current = self.base.state().selected_position;
        let next = if down {
            current
                .wrapping_add(children)
                .wrapping_sub(1)
                .min(count - 1)
        } else {
            current.wrapping_sub(children).wrapping_sub(1).max(0)
        };
        if next < 0 {
            return Ok(false);
        }
        let position = self.selectable_position_after(current, next, down)?;
        if position < 0 {
            return Ok(false);
        }
        let view = self.base.view();
        self.state().layout_mode = if down && position > count - children {
            LayoutMode::ForceBottom
        } else if !down && position < children {
            LayoutMode::ForceTop
        } else {
            LayoutMode::Specific
        };
        self.base.state().specific_top =
            view.padding()[1].wrapping_add(view.vertical_fading_edge_length());
        unsafe {
            self.layout_key_selection(position)?;
            self.notify_item_scroll()?;
        }
        self.awaken_key_scroll_bars()?;
        Ok(true)
    }

    unsafe fn full_scroll(&self, down: bool) -> Result<bool> {
        let current = self.base.state().selected_position;
        let edge = if down { self.base.count() - 1 } else { 0 };
        if (!down && current == 0) || (down && current >= edge) {
            return Ok(false);
        }
        let position = self.selectable_position_after(current, edge, !down)?;
        if position >= 0 {
            self.state().layout_mode = if down {
                LayoutMode::ForceBottom
            } else {
                LayoutMode::ForceTop
            };
            unsafe {
                self.layout_key_selection(position)?;
                self.notify_item_scroll()?;
            }
        }
        let view = self.base.view();
        if !unsafe { view.awaken_scroll_bars()? } {
            unsafe { view.awaken_scroll_bars()? };
            self.base.view().invalidate()?;
        }
        Ok(true)
    }

    fn selectable_position_after(&self, current: i32, position: i32, down: bool) -> Result<i32> {
        let Some(adapter) = self.binding.adapter() else {
            return Ok(INVALID_POSITION);
        };
        if self.is_in_touch_mode()? {
            return Ok(INVALID_POSITION);
        }
        let candidate = self.look_for_selectable_position(position, down)?;
        if candidate >= 0 {
            return Ok(candidate);
        }
        let count = adapter.count()?;
        let current = current.max(-1).min(count - 1);
        if down {
            for index in (current.wrapping_add(1)..position.min(count)).rev() {
                if adapter.is_enabled(index)? {
                    return Ok(index);
                }
            }
        } else {
            for index in position.wrapping_add(1).max(0)..current {
                if adapter.is_enabled(index)? {
                    return Ok(index);
                }
            }
        }
        Ok(INVALID_POSITION)
    }

    unsafe fn arrow_scroll(&self, down: bool) -> Result<bool> {
        if self.base.group().child_count() == 0 {
            return Ok(false);
        }
        let in_layout = {
            let mut base = self.base.state();
            std::mem::replace(&mut base.in_layout, true)
        };
        let result = (|| unsafe {
            let handled = self.move_arrow_selection(down)?;
            if handled {
                let effect = if down { SOUND_NAVIGATION_DOWN } else { SOUND_NAVIGATION_UP };
                self.base.view().play_sound_effect(effect)?;
            }
            Ok(handled)
        })();
        self.base.state().in_layout = in_layout;
        result
    }

    unsafe fn move_arrow_selection(&self, down: bool) -> Result<bool> {
        let view = self.base.view();
        let first = self.base.first_visible_position();
        let current = self.base.state().selected_position;
        let total = self.base.count();
        let [_, top, _, padding_bottom] = self.state().list_padding;
        let bottom = view.height().wrapping_sub(padding_bottom);
        let selected = self.selected_view()?;
        let mut next = if let Some(row) = selected.as_ref() {
            let [_, row_top, _, row_bottom] = row.view().bounds();
            let candidate = if down && row_bottom <= bottom {
                current.max(first - 1).wrapping_add(1)
            } else if !down && row_top >= top {
                current.wrapping_sub(1)
            } else {
                INVALID_POSITION
            };
            if (0..total).contains(&candidate) {
                self.look_for_selectable_position(candidate, down)?
            } else {
                INVALID_POSITION
            }
        } else {
            INVALID_POSITION
        };

        let mut amount = unsafe { self.arrow_scroll_amount(down, next)? };
        let items_can_focus = self.state().items_can_focus;
        let focus = if items_can_focus {
            unsafe { self.arrow_scroll_focused(down, top, bottom)? }
        } else {
            None
        };
        if let Some((position, scroll)) = focus {
            next = position;
            amount = scroll;
        }
        if next >= 0 {
            let first = self.base.first_visible_position();
            let old = current.wrapping_sub(first);
            let new = next.wrapping_sub(first);
            for (index, selected) in if down {
                [(old, false), (new, true)]
            } else {
                [(new, true), (old, false)]
            } {
                unsafe { self.remeasure_selected_row(index, selected && focus.is_none())? };
            }
            self.base.set_selected_position_int(self, next)?;
            self.base.set_next_selected_position_int(self, next)?;
            if items_can_focus && focus.is_none() {
                if let Some(focused) = self.base.group().focused_child()? {
                    unsafe { focused.allocation()?.clear_focus()? };
                }
            }
            unsafe { self.base.check_selection_changed(&self.same()?)? };
        }
        if amount > 0 {
            let delta = if down { amount.wrapping_neg() } else { amount };
            unsafe { self.scroll_list_items_by(delta)? };
        }
        if items_can_focus && focus.is_none() {
            let selected = self.selected_view()?.or_else(|| selected.clone());
            if let Some(row) = selected {
                if row.allocation()?.has_focus() {
                    if let Some(focused) = row.find_focus()? {
                        if self.base.position_for_view(Some(&focused))? == INVALID_POSITION
                            || self.distance_to_view(&focused, top, bottom)? > 0
                        {
                            unsafe { focused.allocation()?.clear_focus()? };
                        }
                    }
                }
            }
        }
        if next < 0 && amount == 0 {
            return Ok(false);
        }
        if let Some(row) = self.selected_view()? {
            let position = self.base.state().selected_position;
            self.position_selector_for_focus(position, &row)?;
            self.state().selected_top = row.view().bounds()[1];
        } else if next < 0 && selected.is_some() {
            self.hide_selector()?;
            self.state().resurrect_to_position = INVALID_POSITION;
        }
        self.awaken_key_scroll_bars()?;
        unsafe { self.notify_item_scroll()? };
        Ok(true)
    }

    unsafe fn arrow_scroll_focused(
        &self,
        down: bool,
        top: i32,
        bottom: i32,
    ) -> Result<Option<(i32, i32)>> {
        let group = self.base.group();
        let direction = if down { 130 } else { 33 };
        let previous = self.selected_view()?;
        let preview = self
            .base
            .view()
            .vertical_fading_edge_length()
            .max(MIN_PREVIEW);
        let focused_row = match previous.as_ref() {
            Some(row) if row.allocation()?.has_focus() => Some(row),
            _ => None,
        };
        let next = if let Some(row) = focused_row {
            let focused = row.find_focus()?;
            unsafe { group.find_next_focus(focused.as_ref(), None, direction)? }
        } else {
            let y = if down {
                let edge = if self.base.first_visible_position() > 0 {
                    top.wrapping_add(preview)
                } else {
                    top
                };
                previous
                    .as_ref()
                    .map_or(edge, |row| edge.max(row.view().bounds()[1]))
            } else {
                let edge = if self.base.last_visible_position() < self.base.count() {
                    bottom.wrapping_sub(preview)
                } else {
                    bottom
                };
                previous
                    .as_ref()
                    .map_or(edge, |row| edge.min(row.view().bounds()[3]))
            };
            let origin = Rect {
                left: 0,
                top: y,
                right: 0,
                bottom: y,
            };
            unsafe { group.find_next_focus(None, Some(&origin), direction)? }
        };
        let Some(next) = next else {
            return Ok(None);
        };
        let position = self.base.position_for_view(Some(&next))?;
        if position < 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                crate::native_view::declaration_name!("newFocus is not a child of any of the children of the list!"),
            )));
        }
        let selected = self.base.state().selected_position;
        if selected != INVALID_POSITION && selected != position {
            let visible = self.selectable_position_on_screen(down, selected)?;
            if visible != INVALID_POSITION
                && ((down && visible < position) || (!down && visible > position))
            {
                return Ok(None);
            }
        }

        let mut rect = next.view().drawing_rect();
        group.offset_descendant_rect_to_my_coords(next.view(), &mut rect)?;
        let amount = if down && rect[3] > bottom {
            rect[3]
                .wrapping_sub(bottom)
                .wrapping_add(if position < self.base.count() - 1 {
                    preview
                } else {
                    0
                })
        } else if !down && rect[1] < top {
            top.wrapping_sub(rect[1])
                .wrapping_add(if position > 0 { preview } else { 0 })
        } else {
            0
        };
        let maximum = self.max_scroll_amount();
        if amount < maximum || self.distance_to_view(&next, top, bottom)? < maximum {
            unsafe { next.allocation()?.request_focus(direction, None)? };
            return Ok(Some((position, amount.min(maximum))));
        }
        Ok(None)
    }

    fn selectable_position_on_screen(&self, down: bool, selected: i32) -> Result<i32> {
        let adapter = self
            .binding
            .adapter()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let first = self.base.first_visible_position();
        let last = self.base.last_visible_position();
        let start = if down {
            selected.wrapping_add(1)
        } else {
            selected.wrapping_sub(1)
        };
        let count = adapter.count()?;
        if start >= count || (!down && start < 0) {
            return Ok(INVALID_POSITION);
        }
        let (mut position, step) = if down {
            (start.max(first), 1)
        } else {
            (start.min(last), -1)
        };
        while (first..=last).contains(&position) {
            if adapter.is_enabled(position)?
                && self
                    .required_child(position.wrapping_sub(first))?
                    .view()
                    .visibility()
                    == 0
            {
                return Ok(position);
            }
            position = position.wrapping_add(step);
        }
        Ok(INVALID_POSITION)
    }

    fn distance_to_view(&self, view: &ViewReference, top: i32, bottom: i32) -> Result<i32> {
        let mut rect = view.view().drawing_rect();
        self.base
            .group()
            .offset_descendant_rect_to_my_coords(view.view(), &mut rect)?;
        if rect[3] < top {
            Ok(top.wrapping_sub(rect[3]))
        } else if rect[1] > bottom {
            Ok(rect[1].wrapping_sub(bottom))
        } else {
            Ok(0)
        }
    }

    unsafe fn arrow_scroll_amount(&self, down: bool, next: i32) -> Result<i32> {
        let view = self.base.view();
        let [_, top, _, padding_bottom] = self.state().list_padding;
        let bottom = view.height().wrapping_sub(padding_bottom);
        let group = self.base.group();
        let mut count = group.child_count() as i32;
        let index = if down {
            let index = if next >= 0 {
                next.wrapping_sub(self.base.first_visible_position())
            } else {
                count.wrapping_sub(1)
            };
            while count <= index {
                let adjacent = self.required_child(count.wrapping_sub(1))?;
                let position = self.base.first_visible_position().wrapping_add(count);
                unsafe { self.add_adjacent_focus_row(&adjacent, position, true)? };
                count = count.wrapping_add(1);
            }
            index
        } else if next >= 0 {
            let mut index = next.wrapping_sub(self.base.first_visible_position());
            while index < 0 {
                let adjacent = self.required_child(0)?;
                let position = self.base.first_visible_position().wrapping_sub(1);
                unsafe { self.add_adjacent_focus_row(&adjacent, position, false)? };
                let mut state = self.base.state();
                state.first_position = state.first_position.wrapping_sub(1);
                index = next.wrapping_sub(state.first_position);
            }
            index
        } else {
            0
        };
        let first = self.base.first_visible_position();
        let position = first.wrapping_add(index);
        let [_, row_top, _, row_bottom] = self.child_bounds(index)?;
        let preview = view.vertical_fading_edge_length().max(MIN_PREVIEW);
        let max = self.max_scroll_amount();
        let total = self.base.count();
        let amount = if down {
            let goal = if position < total - 1 {
                bottom.wrapping_sub(preview)
            } else {
                bottom
            };
            if row_bottom <= goal || (next >= 0 && goal.wrapping_sub(row_top) >= max) {
                return Ok(0);
            }
            let amount = row_bottom.wrapping_sub(goal);
            if first.wrapping_add(count) == total {
                amount.min(self.child_bounds(count - 1)?[3].wrapping_sub(bottom))
            } else {
                amount
            }
        } else {
            let goal = if position > 0 {
                top.wrapping_add(preview)
            } else {
                top
            };
            if row_top >= goal || (next >= 0 && row_bottom.wrapping_sub(goal) >= max) {
                return Ok(0);
            }
            let amount = goal.wrapping_sub(row_top);
            if first == 0 {
                amount.min(top.wrapping_sub(self.child_bounds(0)?[1]))
            } else {
                amount
            }
        };
        Ok(amount.min(max).max(0))
    }

    fn awaken_key_scroll_bars(&self) -> Result<()> {
        let view = self.base.view();
        if !unsafe { view.awaken_scroll_bars()? } {
            view.invalidate()?;
        }
        Ok(())
    }
}

fn focus_distance(source: [i32; 4], destination: [i32; 4], direction: i32) -> Result<i32> {
    let [left, top, right, bottom] = source;
    let [dest_left, dest_top, dest_right, dest_bottom] = destination;
    let half_width = right.wrapping_sub(left) / 2;
    let dest_half_width = dest_right.wrapping_sub(dest_left) / 2;
    let center_y = top.wrapping_add(bottom.wrapping_sub(top) / 2);
    let dest_center_y = dest_top.wrapping_add(dest_bottom.wrapping_sub(dest_top) / 2);
    let (start_x, start_y, end_x, end_y) = match direction {
        66 => (right, center_y, dest_left, dest_center_y),
        130 => (left.wrapping_add(half_width), bottom, dest_left.wrapping_add(dest_half_width), dest_top),
        17 => (left, center_y, dest_right, dest_center_y),
        33 => (left.wrapping_add(half_width), top, dest_left.wrapping_add(dest_half_width), dest_bottom),
        1 | 2 => (right.wrapping_add(half_width), center_y, dest_left.wrapping_add(dest_half_width), dest_center_y),
        _ => return Err(native_throwable_sdk::illegal_argument_message(Some(
            crate::native_view::declaration_name!(
                "direction must be one of {FOCUS_UP, FOCUS_DOWN, FOCUS_LEFT, FOCUS_RIGHT, FOCUS_FORWARD, FOCUS_BACKWARD}."
            ),
        ))),
    };
    let x = end_x.wrapping_sub(start_x);
    let y = end_y.wrapping_sub(start_y);
    Ok(y.wrapping_mul(y).wrapping_add(x.wrapping_mul(x)))
}
