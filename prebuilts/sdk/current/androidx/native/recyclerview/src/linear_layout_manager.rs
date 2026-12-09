// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LinearLayoutManager's anchor, two-direction fill and first-layout gap
//! repair, shared by the actual Grid subclass. No layout state borrow/lock is
//! held across a View, Adapter, source acquisition or APP override call.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{grid_layout_manager::{ChunkResult, GridCallbacks, GridLayoutManager, LayoutState},
    layout_manager::{self, LayoutHost, LayoutManagerFields}, layout_measure, layout_params,
    state::State, view_holder::FLAG_REMOVED};
use native_handler_runtime::CallbackFailure;
use native_view_client::ViewResult;
use std::{cell::{Cell, RefCell}, rc::Rc};
const INVALID: i32 = i32::MIN;
struct Anchor { position: Cell<i32>, coordinate: Cell<i32>, from_end: Cell<bool>, valid: Cell<bool> }
impl Anchor {
    fn new() -> Self { Self { position: Cell::new(-1), coordinate: Cell::new(INVALID), from_end: Cell::new(false), valid: Cell::new(false) } }
    fn reset(&self) { self.position.set(-1); self.coordinate.set(INVALID); self.from_end.set(false); self.valid.set(false); }
}
pub struct LinearLayoutManager {
    pub fields: LayoutManagerFields, pub orientation: Cell<i32>, reverse: Cell<bool>,
    should_reverse: Cell<bool>, stack_from_end: Cell<bool>, last_stack_from_end: Cell<bool>,
    smooth_scrollbar_enabled: Cell<bool>, pending_scroll_position: Cell<i32>, pending_scroll_offset: Cell<i32>,
    recycle_children_on_detach: Cell<bool>, initial_prefetch_count: Cell<i32>,
    anchor: Anchor, layout_state: RefCell<Option<Rc<LayoutState>>>, total_space: Cell<i32>,
}
impl LinearLayoutManager {
    pub fn scroll_to_position(&self,position:i32)->Result<(),CallbackFailure>{
        self.pending_scroll_position.set(position);self.pending_scroll_offset.set(INVALID);
        // This selected same allocation has no SavedState writer. Its pending
        // restored anchor positive branch is retained by RV's explicit gate.
        self.fields.request_layout()
    }
    pub fn new(orientation: i32, reverse: bool) -> Result<Self, CallbackFailure> {
        let value = Self { fields: LayoutManagerFields::new(), orientation: Cell::new(1), reverse: Cell::new(false),
            should_reverse: Cell::new(false), stack_from_end: Cell::new(false), last_stack_from_end: Cell::new(false),
            smooth_scrollbar_enabled: Cell::new(true), pending_scroll_position: Cell::new(-1), pending_scroll_offset: Cell::new(INVALID),
            recycle_children_on_detach: Cell::new(false), initial_prefetch_count: Cell::new(2), anchor: Anchor::new(),
            layout_state: RefCell::new(None), total_space: Cell::new(INVALID) };
        if orientation != 0 && orientation != 1 { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("invalid orientation:{orientation}").to_utf16_vec()))); }
        value.orientation.set(orientation); value.reverse.set(reverse); Ok(value)
    }
    fn ensure_layout_state(&self) -> Rc<LayoutState> {
        let existing = self.layout_state.borrow().clone();
        if let Some(value) = existing { return value; }
        let value = Rc::new(LayoutState::new()); *self.layout_state.borrow_mut() = Some(value.clone()); value
    }
    unsafe fn start(&self) -> Result<i32, CallbackFailure> { Ok(self.fields.padding()?[if self.orientation.get() == 1 { 1 } else { 0 }]) }
    unsafe fn end(&self) -> Result<i32, CallbackFailure> {
        let padding = self.fields.padding()?;
        Ok(if self.orientation.get() == 1 { self.fields.height.get().wrapping_sub(padding[3]) }
            else { self.fields.width.get().wrapping_sub(padding[2]) })
    }
    unsafe fn end_padding(&self) -> Result<i32, CallbackFailure> { Ok(self.fields.padding()?[if self.orientation.get() == 1 { 3 } else { 2 }]) }
    fn full_end(&self) -> i32 { if self.orientation.get() == 1 { self.fields.height.get() } else { self.fields.width.get() } }
    fn primary_mode(&self) -> i32 { if self.orientation.get() == 1 { self.fields.height_mode.get() } else { self.fields.width_mode.get() } }
    unsafe fn total_space(&self) -> Result<i32, CallbackFailure> { Ok(self.end()?.wrapping_sub(self.start()?)) }
    unsafe fn space_change(&self) -> Result<i32, CallbackFailure> {
        Ok(if self.total_space.get() == INVALID { 0 } else { self.total_space()?.wrapping_sub(self.total_space.get()) })
    }
    unsafe fn start_of(&self, view: &ViewResult) -> Result<i32, CallbackFailure> { layout_manager::decorated_start(view, self.orientation.get()) }
    unsafe fn end_of(&self, view: &ViewResult) -> Result<i32, CallbackFailure> { layout_manager::decorated_end(view, self.orientation.get()) }
    unsafe fn measurement(&self, view: &ViewResult) -> Result<i32, CallbackFailure> { layout_manager::decorated_measurement(view, self.orientation.get()) }
    unsafe fn removed(&self, view: &ViewResult) -> Result<bool, CallbackFailure> {
        layout_params::with_params(&layout_manager::view_params(view)?, |params| {
            let holder = params.holder.borrow();
            Ok(holder.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.has_any_flags(FLAG_REMOVED))
        })
    }
    unsafe fn coordinate_from_padding(&self) -> Result<(), CallbackFailure> {
        self.anchor.coordinate.set(if self.anchor.from_end.get() { self.end()? } else { self.start()? }); Ok(())
    }
    unsafe fn assign_from_view(&self, view: &ViewResult, position: i32, keep_visible: bool) -> Result<(), CallbackFailure> {
        let change = self.space_change()?;
        if !keep_visible || change >= 0 {
            self.anchor.coordinate.set(if self.anchor.from_end.get() { self.end_of(view)?.wrapping_add(change) } else { self.start_of(view)? });
            self.anchor.position.set(position); return Ok(());
        }
        self.anchor.position.set(position);
        if self.anchor.from_end.get() {
            let previous_end = self.end()?.wrapping_sub(change);
            let previous_margin = previous_end.wrapping_sub(self.end_of(view)?);
            self.anchor.coordinate.set(self.end()?.wrapping_sub(previous_margin));
            if previous_margin > 0 {
                let estimated_start = self.anchor.coordinate.get().wrapping_sub(self.measurement(view)?);
                let start = self.start()?; let previous_start_margin = self.start_of(view)?.wrapping_sub(start);
                let reference = start.wrapping_add(previous_start_margin.min(0));
                let margin = estimated_start.wrapping_sub(reference);
                if margin < 0 { self.anchor.coordinate.set(self.anchor.coordinate.get().wrapping_add(previous_margin.min(margin.wrapping_neg()))); }
            }
        } else {
            let child_start = self.start_of(view)?; let start_margin = child_start.wrapping_sub(self.start()?);
            self.anchor.coordinate.set(child_start);
            if start_margin > 0 {
                let estimated_end = child_start.wrapping_add(self.measurement(view)?);
                let previous_end = self.end()?.wrapping_sub(change);
                let previous_margin = previous_end.wrapping_sub(self.end_of(view)?);
                let reference = self.end()?.wrapping_sub(previous_margin.min(0));
                let end_margin = reference.wrapping_sub(estimated_end);
                if end_margin < 0 { self.anchor.coordinate.set(self.anchor.coordinate.get().wrapping_sub(start_margin.min(end_margin.wrapping_neg()))); }
            }
        }
        Ok(())
    }
    unsafe fn find_by_position(&self, host: &dyn LayoutHost, position: i32) -> Result<Option<ViewResult>, CallbackFailure> {
        let count = host.child_count()?;
        for index in 0..count {
            let view = host.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if layout_manager::position(&view)? == position { return Ok(Some(view)); }
        }
        Ok(None)
    }
    unsafe fn update_pending_anchor(&self, host: &dyn LayoutHost, state: &State) -> Result<bool, CallbackFailure> {
        let pending = self.pending_scroll_position.get();
        if state.in_pre_layout.get() || pending == -1 { return Ok(false); }
        if pending < 0 || pending >= state.get_item_count() {
            self.pending_scroll_position.set(-1); self.pending_scroll_offset.set(INVALID); return Ok(false);
        }
        self.anchor.position.set(pending);
        if self.pending_scroll_offset.get() == INVALID {
            if let Some(child) = self.find_by_position(host, pending)? {
                if self.measurement(&child)? > self.total_space()? { self.coordinate_from_padding()?; return Ok(true); }
                if self.start_of(&child)?.wrapping_sub(self.start()?) < 0 {
                    self.anchor.coordinate.set(self.start()?); self.anchor.from_end.set(false); return Ok(true);
                }
                if self.end()?.wrapping_sub(self.end_of(&child)?) < 0 {
                    self.anchor.coordinate.set(self.end()?); self.anchor.from_end.set(true); return Ok(true);
                }
                self.anchor.coordinate.set(if self.anchor.from_end.get() { self.end_of(&child)?.wrapping_add(self.space_change()?) } else { self.start_of(&child)? });
            } else {
                if host.child_count()? > 0 {
                    let first = host.child_at(0)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    self.anchor.from_end.set((pending < layout_manager::position(&first)?) == self.should_reverse.get());
                }
                self.coordinate_from_padding()?;
            }
        } else {
            self.anchor.from_end.set(self.should_reverse.get());
            self.anchor.coordinate.set(if self.should_reverse.get() { self.end()?.wrapping_sub(self.pending_scroll_offset.get()) }
                else { self.start()?.wrapping_add(self.pending_scroll_offset.get()) });
        }
        Ok(true)
    }
    unsafe fn reference_child(&self, grid: &GridLayoutManager, host: &dyn LayoutHost, state: &State) -> Result<Option<ViewResult>, CallbackFailure> {
        let count = host.child_count()?; let start = self.start()?; let end = self.end()?;
        let mut invalid = None; let mut first = None; let mut second = None;
        for step in 0..count {
            let index = if self.stack_from_end.get() { count - 1 - step } else { step };
            let view = host.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let position = layout_manager::position(&view)?;
            // Grid's override chooses only span-index zero reference items.
            if grid.lookup().cached_span_index(position, grid.span_count())? != 0 { continue; }
            let child_start = self.start_of(&view)?; let child_end = self.end_of(&view)?;
            if position >= 0 && position < state.get_item_count() {
                if self.removed(&view)? { if invalid.is_none() { invalid = Some(view); } }
                else {
                    let before = child_end <= start && child_start < start;
                    let after = child_start >= end && child_end > end;
                    if !before && !after { return Ok(Some(view)); }
                    if if self.anchor.from_end.get() { after } else { before } { first = Some(view); }
                    else if second.is_none() { second = Some(view); }
                }
            }
        }
        Ok(second.or(first).or(invalid))
    }
    unsafe fn update_anchor(&self, grid: &GridLayoutManager, host: &dyn LayoutHost, state: &State) -> Result<(), CallbackFailure> {
        if self.update_pending_anchor(host, state)? { return Ok(()); }
        if host.child_count()? > 0 {
            if let Some(focused) = host.focused_child()? {
                let position = layout_manager::position(&focused)?;
                if !self.removed(&focused)? && position >= 0 && position < state.get_item_count() {
                    self.assign_from_view(&focused, position, true)?; return Ok(());
                }
            }
            if self.last_stack_from_end.get() == self.stack_from_end.get() {
                if let Some(view) = self.reference_child(grid, host, state)? {
                    self.assign_from_view(&view, layout_manager::position(&view)?, false)?;
                    if !state.in_pre_layout.get() && !grid.pending_span_count_change.get() {
                        let child_start = self.start_of(&view)?; let child_end = self.end_of(&view)?;
                        let start = self.start()?; let end = self.end()?;
                        if (child_end <= start && child_start < start) || (child_start >= end && child_end > end) {
                            self.anchor.coordinate.set(if self.anchor.from_end.get() { end } else { start });
                        }
                    }
                    return Ok(());
                }
            }
        }
        self.coordinate_from_padding()?;
        self.anchor.position.set(if self.stack_from_end.get() { state.get_item_count().wrapping_sub(1) } else { 0 }); Ok(())
    }
    unsafe fn to_fill(&self, layout: &LayoutState, direction: i32, position: i32, offset: i32) -> Result<(), CallbackFailure> {
        layout.available.set(if direction == 1 { self.end()?.wrapping_sub(offset) } else { offset.wrapping_sub(self.start()?) });
        layout.current_position.set(position);
        layout.item_direction.set(if direction == 1 { if self.should_reverse.get() { -1 } else { 1 } }
            else if self.should_reverse.get() { 1 } else { -1 });
        layout.layout_direction.set(direction); layout.offset.set(offset); layout.scrolling_offset.set(INVALID); Ok(())
    }
    pub unsafe fn on_layout_children(&self, grid: &GridLayoutManager, callbacks: &dyn GridCallbacks,
        host: &dyn LayoutHost, state: &State) -> Result<(), CallbackFailure> {
        if self.pending_scroll_position.get() != -1 && state.get_item_count() == 0 {
            host.remove_and_recycle_all_views()?; return Ok(());
        }
        let layout = self.ensure_layout_state(); layout.recycle.set(false);
        self.should_reverse.set(if self.orientation.get() == 1 || !self.fields.rtl()? { self.reverse.get() } else { !self.reverse.get() });
        let focused = host.focused_child()?;
        if !self.anchor.valid.get() || self.pending_scroll_position.get() != -1 {
            self.anchor.reset(); self.anchor.from_end.set(self.should_reverse.get() ^ self.stack_from_end.get());
            self.update_anchor(grid, host, state)?; self.anchor.valid.set(true);
        } else if let Some(focused) = focused {
            if self.start_of(&focused)? >= self.end()? || self.end_of(&focused)? <= self.start()? {
                self.assign_from_view(&focused, layout_manager::position(&focused)?, true)?;
            }
        }
        layout.layout_direction.set(if layout.last_scroll_delta.get() >= 0 { 1 } else { -1 });
        let target_extra = if state.target_position.get() != -1 { self.total_space()? } else { 0 };
        let base = if layout.layout_direction.get() == -1 { [target_extra, 0] } else { [0, target_extra] };
        let extra = callbacks.extra_layout_space(state, self.fields.height.get(), base);
        let mut extra_start = extra[0].max(0).wrapping_add(self.start()?);
        let mut extra_end = extra[1].max(0).wrapping_add(self.end_padding()?);
        if state.in_pre_layout.get() && self.pending_scroll_position.get() != -1 && self.pending_scroll_offset.get() != INVALID {
            if let Some(existing) = self.find_by_position(host, self.pending_scroll_position.get())? {
                let offset = if self.should_reverse.get() {
                    self.end()?.wrapping_sub(self.end_of(&existing)?).wrapping_sub(self.pending_scroll_offset.get())
                } else { self.pending_scroll_offset.get().wrapping_sub(self.start_of(&existing)?.wrapping_sub(self.start()?)) };
                if offset > 0 { extra_start = extra_start.wrapping_add(offset); } else { extra_end = extra_end.wrapping_sub(offset); }
            }
        }
        let direction = if self.anchor.from_end.get() { if self.should_reverse.get() { 1 } else { -1 } }
            else if self.should_reverse.get() { -1 } else { 1 };
        let mut anchor_position = self.anchor.position.get(); grid.anchor_ready(state, &mut anchor_position, direction)?;
        self.anchor.position.set(anchor_position);
        host.detach_and_scrap_attached_views()?;
        layout.infinite.set(self.primary_mode() == layout_measure::UNSPECIFIED && self.full_end() == 0);
        layout.is_pre_layout.set(state.in_pre_layout.get()); layout.no_recycle_space.set(0);
        let (mut start_offset, mut end_offset);
        if self.anchor.from_end.get() {
            self.to_fill(&layout, -1, self.anchor.position.get(), self.anchor.coordinate.get())?;
            layout.extra_fill_space.set(extra_start); self.fill(grid, callbacks, host, state, &layout, false)?;
            start_offset = layout.offset.get(); let first = layout.current_position.get();
            if layout.available.get() > 0 { extra_end = extra_end.wrapping_add(layout.available.get()); }
            self.to_fill(&layout, 1, self.anchor.position.get(), self.anchor.coordinate.get())?; layout.extra_fill_space.set(extra_end);
            layout.current_position.set(layout.current_position.get().wrapping_add(layout.item_direction.get()));
            self.fill(grid, callbacks, host, state, &layout, false)?; end_offset = layout.offset.get();
            if layout.available.get() > 0 {
                extra_start = layout.available.get(); self.to_fill(&layout, -1, first, start_offset)?;
                layout.extra_fill_space.set(extra_start); self.fill(grid, callbacks, host, state, &layout, false)?;
                start_offset = layout.offset.get();
            }
        } else {
            self.to_fill(&layout, 1, self.anchor.position.get(), self.anchor.coordinate.get())?;
            layout.extra_fill_space.set(extra_end); self.fill(grid, callbacks, host, state, &layout, false)?;
            end_offset = layout.offset.get(); let last = layout.current_position.get();
            if layout.available.get() > 0 { extra_start = extra_start.wrapping_add(layout.available.get()); }
            self.to_fill(&layout, -1, self.anchor.position.get(), self.anchor.coordinate.get())?; layout.extra_fill_space.set(extra_start);
            layout.current_position.set(layout.current_position.get().wrapping_add(layout.item_direction.get()));
            self.fill(grid, callbacks, host, state, &layout, false)?; start_offset = layout.offset.get();
            if layout.available.get() > 0 {
                extra_end = layout.available.get(); self.to_fill(&layout, 1, last, end_offset)?;
                layout.extra_fill_space.set(extra_end); self.fill(grid, callbacks, host, state, &layout, false)?;
                end_offset = layout.offset.get();
            }
        }
        if host.child_count()? > 0 {
            if self.should_reverse.get() ^ self.stack_from_end.get() {
                let offset = self.fix_end_gap(grid, callbacks, host, state, end_offset, true)?;
                start_offset = start_offset.wrapping_add(offset); end_offset = end_offset.wrapping_add(offset);
                let offset = self.fix_start_gap(grid, callbacks, host, state, start_offset, false)?;
                start_offset = start_offset.wrapping_add(offset); end_offset = end_offset.wrapping_add(offset);
            } else {
                let offset = self.fix_start_gap(grid, callbacks, host, state, start_offset, true)?;
                start_offset = start_offset.wrapping_add(offset); end_offset = end_offset.wrapping_add(offset);
                let offset = self.fix_end_gap(grid, callbacks, host, state, end_offset, false)?;
                start_offset = start_offset.wrapping_add(offset); end_offset = end_offset.wrapping_add(offset);
            }
        }
        if state.run_predictive_animations.get() && host.child_count()? != 0 && !state.in_pre_layout.get() && !grid.pending_span_count_change.get() {
            return Err(boundary("positive predictive Grid scrap fill is not paired"));
        }
        let _ = (start_offset, end_offset);
        if !state.in_pre_layout.get() { self.total_space.set(self.total_space()?); } else { self.anchor.reset(); }
        self.last_stack_from_end.set(self.stack_from_end.get()); Ok(())
    }
    unsafe fn fill(&self, grid: &GridLayoutManager, callbacks: &dyn GridCallbacks, host: &dyn LayoutHost,
        state: &State, layout: &LayoutState, stop_on_focusable: bool) -> Result<i32, CallbackFailure> {
        let start = layout.available.get();
        if layout.scrolling_offset.get() != INVALID {
            if layout.available.get() < 0 { layout.scrolling_offset.set(layout.scrolling_offset.get().wrapping_add(layout.available.get())); }
            self.recycle_by_layout_state(host, layout)?;
        }
        let mut remaining = layout.available.get().wrapping_add(layout.extra_fill_space.get());
        while (layout.infinite.get() || remaining > 0) && layout.has_more(state) {
            let mut result = ChunkResult::default(); grid.layout_chunk(host, state, layout, &mut result, callbacks)?;
            if result.finished { break; }
            layout.offset.set(layout.offset.get().wrapping_add(result.consumed.wrapping_mul(layout.layout_direction.get())));
            if !result.ignore_consumed || !state.in_pre_layout.get() {
                layout.available.set(layout.available.get().wrapping_sub(result.consumed)); remaining = remaining.wrapping_sub(result.consumed);
            }
            if layout.scrolling_offset.get() != INVALID {
                layout.scrolling_offset.set(layout.scrolling_offset.get().wrapping_add(result.consumed));
                if layout.available.get() < 0 { layout.scrolling_offset.set(layout.scrolling_offset.get().wrapping_add(layout.available.get())); }
                self.recycle_by_layout_state(host, layout)?;
            }
            if stop_on_focusable && result.focusable { break; }
        }
        Ok(start.wrapping_sub(layout.available.get()))
    }
    unsafe fn recycle_by_layout_state(&self, host: &dyn LayoutHost, layout: &LayoutState) -> Result<(), CallbackFailure> {
        if !layout.recycle.get() || layout.infinite.get() { return Ok(()); }
        let offset = layout.scrolling_offset.get(); if offset < 0 { return Ok(()); }
        let count = host.child_count()?; let reverse = self.should_reverse.get();
        if layout.layout_direction.get() == -1 {
            let limit = self.full_end().wrapping_sub(offset).wrapping_add(layout.no_recycle_space.get());
            for step in 0..count {
                let index = if reverse { step } else { count - 1 - step };
                let child = host.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if self.start_of(&child)? < limit || host.transformed_start(&child, self.orientation.get())? < limit {
                    return self.recycle_children(host, if reverse { 0 } else { count - 1 }, index);
                }
            }
        } else {
            let limit = offset.wrapping_sub(layout.no_recycle_space.get());
            for step in 0..count {
                let index = if reverse { count - 1 - step } else { step };
                let child = host.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if self.end_of(&child)? > limit || host.transformed_end(&child, self.orientation.get())? > limit {
                    return self.recycle_children(host, if reverse { count - 1 } else { 0 }, index);
                }
            }
        }
        Ok(())
    }
    unsafe fn recycle_children(&self, host: &dyn LayoutHost, start: i32, end: i32) -> Result<(), CallbackFailure> {
        if end > start { for index in (start..end).rev() { host.remove_and_recycle_view_at(index)?; } }
        else { let mut index = start; while index > end { host.remove_and_recycle_view_at(index)?; index -= 1; } }
        Ok(())
    }
    unsafe fn scroll_by_for_gap(&self, grid: &GridLayoutManager, callbacks: &dyn GridCallbacks, host: &dyn LayoutHost,
        state: &State, delta: i32) -> Result<i32, CallbackFailure> {
        let count = host.child_count()?; if count == 0 || delta == 0 { return Ok(0); }
        let layout = self.ensure_layout_state(); layout.recycle.set(true);
        let direction = if delta > 0 { 1 } else { -1 }; let required = delta.wrapping_abs();
        layout.infinite.set(self.primary_mode() == layout_measure::UNSPECIFIED && self.full_end() == 0);
        layout.layout_direction.set(direction);
        let target_extra = if state.target_position.get() != -1 { self.total_space()? } else { 0 };
        let base = if direction == -1 { [target_extra, 0] } else { [0, target_extra] };
        let extra = callbacks.extra_layout_space(state, self.fields.height.get(), base);
        let extra_start = extra[0].max(0); let extra_end = extra[1].max(0);
        layout.extra_fill_space.set(if direction == 1 { extra_end } else { extra_start });
        layout.no_recycle_space.set(if direction == 1 { extra_start } else { extra_end });
        let index = if direction == 1 { if self.should_reverse.get() { 0 } else { count - 1 } }
            else if self.should_reverse.get() { count - 1 } else { 0 };
        let child = host.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let scrolling_offset;
        if direction == 1 {
            layout.extra_fill_space.set(layout.extra_fill_space.get().wrapping_add(self.end_padding()?));
            layout.item_direction.set(if self.should_reverse.get() { -1 } else { 1 });
            layout.offset.set(self.end_of(&child)?); scrolling_offset = self.end_of(&child)?.wrapping_sub(self.end()?);
        } else {
            layout.extra_fill_space.set(layout.extra_fill_space.get().wrapping_add(self.start()?));
            layout.item_direction.set(if self.should_reverse.get() { 1 } else { -1 });
            layout.offset.set(self.start_of(&child)?); scrolling_offset = self.start()?.wrapping_sub(self.start_of(&child)?);
        }
        layout.current_position.set(layout_manager::position(&child)?.wrapping_add(layout.item_direction.get()));
        layout.available.set(required.wrapping_sub(scrolling_offset)); layout.scrolling_offset.set(scrolling_offset);
        let consumed = layout.scrolling_offset.get().wrapping_add(self.fill(grid, callbacks, host, state, &layout, false)?);
        if consumed < 0 { return Ok(0); }
        let scrolled = if required > consumed { direction.wrapping_mul(consumed) } else { delta };
        layout_manager::offset_children(host, self.orientation.get(), scrolled.wrapping_neg())?;
        layout.last_scroll_delta.set(scrolled); Ok(scrolled)
    }
    unsafe fn fix_start_gap(&self, grid: &GridLayoutManager, callbacks: &dyn GridCallbacks, host: &dyn LayoutHost,
        state: &State, start_offset: i32, can_offset: bool) -> Result<i32, CallbackFailure> {
        let gap = start_offset.wrapping_sub(self.start()?); if gap <= 0 { return Ok(0); }
        let offset = self.scroll_by_for_gap(grid, callbacks, host, state, gap)?.wrapping_neg();
        if can_offset {
            let gap = start_offset.wrapping_add(offset).wrapping_sub(self.start()?);
            if gap > 0 { layout_manager::offset_children(host, self.orientation.get(), gap.wrapping_neg())?; return Ok(offset.wrapping_sub(gap)); }
        }
        Ok(offset)
    }
    unsafe fn fix_end_gap(&self, grid: &GridLayoutManager, callbacks: &dyn GridCallbacks, host: &dyn LayoutHost,
        state: &State, end_offset: i32, can_offset: bool) -> Result<i32, CallbackFailure> {
        let gap = self.end()?.wrapping_sub(end_offset); if gap <= 0 { return Ok(0); }
        let offset = self.scroll_by_for_gap(grid, callbacks, host, state, gap.wrapping_neg())?.wrapping_neg();
        if can_offset {
            let gap = self.end()?.wrapping_sub(end_offset.wrapping_add(offset));
            if gap > 0 { layout_manager::offset_children(host, self.orientation.get(), gap)?; return Ok(gap.wrapping_add(offset)); }
        }
        Ok(offset)
    }
    pub fn scroll_to_position_with_offset(&self, position: i32, offset: i32) -> Result<(), CallbackFailure> {
        self.pending_scroll_position.set(position); self.pending_scroll_offset.set(offset); self.fields.request_layout()
    }
    pub fn on_layout_completed(&self, _state: &State) {
        self.pending_scroll_position.set(-1); self.pending_scroll_offset.set(INVALID); self.anchor.reset();
    }
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
