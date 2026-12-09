// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original GridLayoutManager row collection/assignment/measurement/layout.
//! LinearLayoutManager owns anchors and fill; APP ScrollableLayoutManager's
//! actual override runs only after each original decorated child layout.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_java_math_sdk as native_math_sdk;
use crate::{grid_borders, layout_manager::{self, LayoutHost, LayoutManagerFields},
    layout_measure, layout_params::{self, Kind, Params}, span_size_lookup::SpanSizeLookup,
    state::State, view_holder::RootedHolder};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_sparse_int_array_client::SparseIntArray;
use native_view_client::{LayoutParams, ViewMember, ViewResult};
use std::{cell::{Cell, RefCell}, rc::Rc};
use crate::layout_measure as measure;
pub struct LayoutState {
    pub available: Cell<i32>, pub current_position: Cell<i32>, pub item_direction: Cell<i32>,
    pub layout_direction: Cell<i32>, pub offset: Cell<i32>, pub extra_fill_space: Cell<i32>,
    pub scrolling_offset: Cell<i32>, pub infinite: Cell<bool>, pub recycle: Cell<bool>,
    pub no_recycle_space: Cell<i32>, pub is_pre_layout: Cell<bool>, pub last_scroll_delta: Cell<i32>,
}
impl LayoutState {
    pub fn new() -> Self { Self { available: Cell::new(0), current_position: Cell::new(0), item_direction: Cell::new(0),
        layout_direction: Cell::new(0), offset: Cell::new(0), extra_fill_space: Cell::new(0), scrolling_offset: Cell::new(0),
        infinite: Cell::new(false), recycle: Cell::new(true), no_recycle_space: Cell::new(0), is_pre_layout: Cell::new(false), last_scroll_delta: Cell::new(0) } }
    pub fn has_more(&self, state: &State) -> bool { self.current_position.get() >= 0 && self.current_position.get() < state.get_item_count() }
    pub unsafe fn next(&self, host: &dyn LayoutHost) -> Result<RootedHolder, CallbackFailure> {
        let view = host.get_view_for_position(self.current_position.get())?;
        self.current_position.set(self.current_position.get().wrapping_add(self.item_direction.get())); Ok(view)
    }
}
#[derive(Default)]
pub struct ChunkResult { pub consumed: i32, pub finished: bool, pub ignore_consumed: bool, pub focusable: bool }
pub trait GridCallbacks {
    /// Original Linear base returns target extra space; Scrollable then takes
    /// max(extraEnd, (int)(getHeight()*((1-.9f)/2))). Not an RV policy override.
    fn extra_layout_space(&self, _state: &State, _height: i32, base: [i32; 2]) -> [i32; 2] { base }
    fn after_layout_decorated_with_margins(&self, _child: &ViewResult) -> Result<(), CallbackFailure> { Ok(()) }
}
pub struct GridLayoutManager {
    pub linear: crate::linear_layout_manager::LinearLayoutManager,
    pub pending_span_count_change: Cell<bool>, span_count: Cell<i32>,
    cached_borders: RefCell<Option<Vec<i32>>>, view_set: RefCell<Option<Vec<Option<ViewMember>>>>,
    pre_layout_size_cache: SparseIntArray, pre_layout_index_cache: SparseIntArray,
    lookup: RefCell<Rc<SpanSizeLookup>>, 
}
impl GridLayoutManager {
    pub fn new(orientation: i32, reverse: bool, span_count: i32)
        -> Result<Rc<Self>, CallbackFailure> {
        let linear = crate::linear_layout_manager::LinearLayoutManager::new(orientation, reverse)?;
        let pre_layout_size_cache = SparseIntArray::new()?;
        let pre_layout_index_cache = SparseIntArray::new()?;
        let lookup = SpanSizeLookup::default_lookup()?;
        let value = Rc::new(Self { linear, pending_span_count_change: Cell::new(false), span_count: Cell::new(-1),
            cached_borders: RefCell::new(None), view_set: RefCell::new(None),
            pre_layout_size_cache, pre_layout_index_cache, lookup: RefCell::new(lookup) });
        value.set_span_count(span_count)?; Ok(value)
    }
    pub fn fields(&self) -> &LayoutManagerFields { &self.linear.fields }
    pub fn span_count(&self) -> i32 { self.span_count.get() }
    pub fn lookup(&self) -> Rc<SpanSizeLookup> { self.lookup.borrow().clone() }
    pub unsafe fn set_measured_dimension_from_children(&self,host:&dyn LayoutHost,width_spec:i32,height_spec:i32)
        ->Result<(),CallbackFailure>{
        let Some(bounds)=layout_manager::children_bounds(host)? else{
            return crate::layout_measure::default_on_measure(host.rooted_view()?.view(),width_spec,height_spec);};
        if self.cached_borders.borrow().is_none(){layout_manager::set_measured_dimension(host,bounds,width_spec,height_spec)?;}
        let horizontal={let p=self.fields().padding()?;p[0].wrapping_add(p[2])};
        let vertical={let p=self.fields().padding()?;p[1].wrapping_add(p[3])};
        let view=host.rooted_view()?;
        let (width,height)=if self.linear.orientation.get()==1{
            let height=measure::choose_size(height_spec,bounds[3].wrapping_sub(bounds[1]).wrapping_add(vertical),view.view().minimum_height()?);
            let border=*self.cached_borders.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .last().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let width=measure::choose_size(width_spec,border.wrapping_add(horizontal),view.view().minimum_width()?);(width,height)
        }else{
            let width=measure::choose_size(width_spec,bounds[2].wrapping_sub(bounds[0]).wrapping_add(horizontal),view.view().minimum_width()?);
            let border=*self.cached_borders.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .last().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let height=measure::choose_size(height_spec,border.wrapping_add(vertical),view.view().minimum_height()?);(width,height)
        };view.view().set_measured_dimension(width,height)
    }
    pub unsafe fn should_measure_twice(&self,host:&dyn LayoutHost)->Result<bool,CallbackFailure>{
        if self.fields().height_mode.get()==measure::EXACTLY||self.fields().width_mode.get()==measure::EXACTLY{return Ok(false);}
        for index in 0..host.child_count()?{
            let view=host.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let params=layout_manager::view_params(&view)?;let size=params.size()?;
            if size[0]<0&&size[1]<0{return Ok(true);}
        }Ok(false)
    }
    pub fn set_span_size_lookup(&self, value: Rc<SpanSizeLookup>) { let old = self.lookup.replace(value); drop(old); }
    pub fn set_span_count(&self, value: i32) -> Result<(), CallbackFailure> {
        if value == self.span_count.get() { return Ok(()); }
        self.pending_span_count_change.set(true);
        if value < 1 { return Err(native_throwable_sdk::illegal_argument_message(Some(
            &format!("Span count should be at least 1. Provided {value}").to_utf16_vec()))); }
        self.span_count.set(value); self.lookup().invalidate_index_cache()?; self.fields().request_layout()
    }
    pub fn invalidate_span_caches(&self) -> Result<(), CallbackFailure> {
        self.lookup().invalidate_index_cache()?; self.lookup().invalidate_group_cache()
    }
    pub fn generate_default_layout_params(&self) -> Result<LayoutParams, CallbackFailure> {
        layout_manager::default_params(self.linear.orientation.get())
    }
    pub fn generate_layout_params(&self, value: &LayoutParams) -> Result<LayoutParams, CallbackFailure> {
        // Both actual declaring kinds are MarginLayoutParams; no exception
        // catch, XML requested name, or unconditional margin-overload guess
        // substitutes for a superclass fact on an unselected foreign source.
        let margin=layout_params::with_optional_params(value,|value|Ok(value.is_some()))?;
        if !margin{return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "foreign LayoutParams Margin superclass metadata is not paired for Grid copy overload")));}
        Params::copy(value,true,Kind::Grid)
    }
    pub fn generate_layout_params_xml(&self,context:&native_view_client::ConstructorContext,
        attributes:&native_system_resources_client::XmlParserSdkView)->Result<LayoutParams,CallbackFailure>{
        Params::from_xml(context,attributes,Kind::Grid)
    }
    pub fn check_layout_params(&self, value: &LayoutParams) -> Result<bool, CallbackFailure> {
        layout_params::with_optional_params(value, |value| Ok(value.map_or(false, |value| value.kind() == Kind::Grid)))
    }
    unsafe fn update_measurements(&self) -> Result<(), CallbackFailure> {
        let padding = self.fields().padding()?;
        let available = if self.linear.orientation.get() == 1 { self.fields().width.get().wrapping_sub(padding[2]).wrapping_sub(padding[0]) }
            else { self.fields().height.get().wrapping_sub(padding[3]).wrapping_sub(padding[1]) };
        grid_borders::calculate_item_borders(&mut self.cached_borders.borrow_mut(), self.span_count.get(), available)
    }
    unsafe fn ensure_view_set(&self) -> Result<(), CallbackFailure> {
        let count = self.span_count.get();
        if self.view_set.borrow().as_ref().map_or(false, |values| values.len() as i32 == count) { return Ok(()); }
        let mut values = Vec::new();
        values.try_reserve_exact(count as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        values.resize_with(count as usize, || None);
        let old = self.view_set.replace(Some(values));
        drop(old);
        Ok(())
    }
    unsafe fn store_set(&self, index: i32, value: Option<&ViewResult>) -> Result<(), CallbackFailure> {
        // Original array assignment owns this same View allocation. The input
        // already owns its member; a second independent UI acceptance and a
        // snapshot of every other slot are not part of this data store.
        let member = value.map(|view| view.member().clone());
        let old = {
            let mut current = self.view_set.borrow_mut();
            let current = current.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let slot = current.get_mut(index as usize)
                .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index))?;
            std::mem::replace(slot, member)
        };
        drop(old);
        Ok(())
    }
    unsafe fn set_view(&self, index: i32) -> Result<ViewResult, CallbackFailure> {
        let member = self.view_set.borrow().as_ref().and_then(|values| values.get(index as usize)).cloned()
            .ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index))?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        member.rooted()
    }
    unsafe fn span_size(&self, state: &State, position: i32) -> Result<i32, CallbackFailure> {
        if !state.in_pre_layout.get() { return self.lookup().span_size(position); }
        let cached = self.pre_layout_size_cache.get(position, -1)?;
        if cached != -1 { return Ok(cached); }
        Err(boundary("positive Grid pre-layout position conversion is not paired"))
    }
    pub unsafe fn anchor_ready(&self, state: &State, position: &mut i32, item_direction: i32) -> Result<(), CallbackFailure> {
        self.update_measurements()?;
        if state.get_item_count() > 0 && !state.in_pre_layout.get() {
            let count = self.span_count.get(); let lookup = self.lookup();
            let mut span = lookup.cached_span_index(*position, count)?;
            if item_direction == 1 { while span > 0 && *position > 0 {
                *position = position.wrapping_sub(1); span = lookup.cached_span_index(*position, count)?;
            } } else { let last = state.get_item_count().wrapping_sub(1); while *position < last {
                let next = lookup.cached_span_index(position.wrapping_add(1), count)?;
                if next > span { *position = position.wrapping_add(1); span = next; } else { break; }
            } }
        }
        self.ensure_view_set()
    }
    pub unsafe fn on_layout_children(&self, host: &dyn LayoutHost, state: &State, callbacks: &dyn GridCallbacks)
        -> Result<(), CallbackFailure> {
        if state.in_pre_layout.get() {
            // Original caches actual attached Params before Linear layout.
            let count = host.child_count()?;
            for index in 0..count {
                let view = host.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let params = layout_manager::view_params(&view)?;
                layout_params::with_params(&params, |params| { let position = params.layout_position()?;
                    self.pre_layout_size_cache.put(position, params.span_size.get())?;
                    self.pre_layout_index_cache.put(position, params.span_index.get())
                })?;
            }
        }
        self.linear.on_layout_children(self, callbacks, host, state)?;
        self.pre_layout_size_cache.clear()?; self.pre_layout_index_cache.clear()?; Ok(())
    }
    pub unsafe fn on_layout_completed(&self, state: &State) -> Result<(), CallbackFailure> {
        self.linear.on_layout_completed(state); self.pending_span_count_change.set(false); Ok(())
    }
    unsafe fn available_for_span(&self, start: i32, size: i32) -> Result<i32, CallbackFailure> {
        let rtl = self.linear.orientation.get() == 1 && self.fields().rtl()?;
        grid_borders::space_for_span_range(self.cached_borders.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            self.span_count.get(), start, size, rtl)
    }
    unsafe fn measure(&self, view: &ViewResult, other_mode: i32, already_measured: bool) -> Result<(), CallbackFailure> {
        let lp = layout_manager::view_params(view)?; let dimensions = lp.size()?; let margins = lp.margins()?;
        let (insets, start, span) = layout_params::with_params(&lp, |params| Ok((params.decor_insets.get(), params.span_index.get(), params.span_size.get())))?;
        let vertical = insets[1].wrapping_add(insets[3]).wrapping_add(margins[1]).wrapping_add(margins[3]);
        let horizontal = insets[0].wrapping_add(insets[2]).wrapping_add(margins[0]).wrapping_add(margins[2]);
        let available = self.available_for_span(start, span)?;
        let padding = self.fields().padding()?;
        let (w, h) = if self.linear.orientation.get() == 1 {
            (layout_measure::child_measure_spec(available, other_mode, horizontal, dimensions[0], false),
             layout_measure::child_measure_spec(self.fields().height.get().wrapping_sub(padding[1]).wrapping_sub(padding[3]),
                self.fields().height_mode.get(), vertical, dimensions[1], true))
        } else {
            (layout_measure::child_measure_spec(self.fields().width.get().wrapping_sub(padding[0]).wrapping_sub(padding[2]),
                self.fields().width_mode.get(), horizontal, dimensions[0], true),
             layout_measure::child_measure_spec(available, other_mode, vertical, dimensions[1], false))
        };
        if layout_measure::should_measure_child(view.view(), w, h, dimensions, self.fields().measurement_cache_enabled.get(), already_measured)? {
            view.view().measure(w, h)?;
        }
        Ok(())
    }
    pub unsafe fn layout_chunk(&self, host: &dyn LayoutHost, state: &State, layout: &LayoutState,
        result: &mut ChunkResult, callbacks: &dyn GridCallbacks) -> Result<(), CallbackFailure> {
        let orientation = self.linear.orientation.get();
        let other_mode = if orientation == 1 { self.fields().width_mode.get() } else { self.fields().height_mode.get() };
        let flexible = other_mode != layout_measure::EXACTLY;
        let current_other_size = if host.child_count()? > 0 {
            self.cached_borders.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?[self.span_count.get() as usize]
        } else { 0 };
        if flexible { self.update_measurements()?; }
        let primary = layout.item_direction.get() == 1; let mut count = 0i32; let mut remaining = self.span_count.get();
        if !primary { remaining = self.lookup().cached_span_index(layout.current_position.get(), self.span_count.get())?
            .wrapping_add(self.span_size(state, layout.current_position.get())?); }
        while count < self.span_count.get() && layout.has_more(state) && remaining > 0 {
            let position = layout.current_position.get(); let size = self.span_size(state, position)?;
            if size > self.span_count.get() { return Err(native_throwable_sdk::illegal_argument_message(Some(&format!(
                "Item at position {position} requires {size} spans but GridLayoutManager has only {} spans.", self.span_count.get())
                .to_utf16_vec()))); }
            remaining = remaining.wrapping_sub(size); if remaining < 0 { break; }
            let view = layout.next(host)?; self.store_set(count, Some(&view.item_view))?; count = count.wrapping_add(1);
        }
        if count == 0 { result.finished = true; return Ok(()); }
        let (mut index, end, difference) = if primary { (0, count, 1) } else { (count - 1, -1, -1) };
        let mut span = 0i32;
        while index != end {
            let view = self.set_view(index)?; let size = self.span_size(state, layout_manager::position(&view)?)?;
            layout_params::with_params(&layout_manager::view_params(&view)?, |params| {
                params.span_size.set(size); params.span_index.set(span); Ok(())
            })?;
            span = span.wrapping_add(size); index += difference;
        }
        let mut max_size = 0i32; let mut max_other = 0f32;
        for index in 0..count {
            let view = self.set_view(index)?;
            host.add_layout_view(&view, if primary { -1 } else { 0 }, false)?;
            let _ = host.calculate_item_decorations(&view)?;
            self.measure(&view, other_mode, false)?;
            max_size = max_size.max(layout_manager::decorated_measurement(&view, orientation)?);
            let span = layout_params::with_params(&layout_manager::view_params(&view)?, |params| Ok(params.span_size.get()))?;
            let other = layout_manager::decorated_measurement(&view, 1 - orientation)? as f32 / span as f32;
            if other > max_other { max_other = other; }
        }
        if flexible {
            let content = native_math_sdk::round_float(max_other * self.span_count.get() as f32);
            grid_borders::calculate_item_borders(&mut self.cached_borders.borrow_mut(), self.span_count.get(), content.max(current_other_size))?;
            max_size = 0;
            for index in 0..count { let view = self.set_view(index)?; self.measure(&view, layout_measure::EXACTLY, true)?;
                max_size = max_size.max(layout_manager::decorated_measurement(&view, orientation)?); }
        }
        for index in 0..count {
            let view = self.set_view(index)?;
            if layout_manager::decorated_measurement(&view, orientation)? != max_size {
                let lp = layout_manager::view_params(&view)?; let dimensions = lp.size()?; let margins = lp.margins()?;
                let (decor, start, span) = layout_params::with_params(&lp, |params| Ok((params.decor_insets.get(), params.span_index.get(), params.span_size.get())))?;
                let vertical = decor[1].wrapping_add(decor[3]).wrapping_add(margins[1]).wrapping_add(margins[3]);
                let horizontal = decor[0].wrapping_add(decor[2]).wrapping_add(margins[0]).wrapping_add(margins[2]);
                let other = self.available_for_span(start, span)?;
                let (w, h) = if orientation == 1 {
                    (layout_measure::child_measure_spec(other, layout_measure::EXACTLY, horizontal, dimensions[0], false),
                     layout_measure::make_spec(max_size.wrapping_sub(vertical), layout_measure::EXACTLY))
                } else { (layout_measure::make_spec(max_size.wrapping_sub(horizontal), layout_measure::EXACTLY),
                    layout_measure::child_measure_spec(other, layout_measure::EXACTLY, vertical, dimensions[1], false)) };
                if layout_measure::should_measure_child(view.view(), w, h, dimensions, self.fields().measurement_cache_enabled.get(), true)? {
                    view.view().measure(w, h)?;
                }
            }
        }
        result.consumed = max_size;
        let (mut left, mut right, mut top, mut bottom) = (0i32, 0i32, 0i32, 0i32);
        if orientation == 1 { if layout.layout_direction.get() == -1 { bottom = layout.offset.get(); top = bottom.wrapping_sub(max_size); }
            else { top = layout.offset.get(); bottom = top.wrapping_add(max_size); }
        } else if layout.layout_direction.get() == -1 { right = layout.offset.get(); left = right.wrapping_sub(max_size); }
        else { left = layout.offset.get(); right = left.wrapping_add(max_size); }
        for index in 0..count {
            let view = self.set_view(index)?;
            let span_index = layout_params::with_params(&layout_manager::view_params(&view)?, |params| Ok(params.span_index.get()))?;
            let padding = self.fields().padding()?;
            if orientation == 1 {
                if self.fields().rtl()? {
                    right = padding[0].wrapping_add(self.border(self.span_count.get().wrapping_sub(span_index))?);
                    left = right.wrapping_sub(layout_manager::decorated_measurement(&view, 0)?);
                } else { left = padding[0].wrapping_add(self.border(span_index)?);
                    right = left.wrapping_add(layout_manager::decorated_measurement(&view, 0)?); }
            } else { top = padding[1].wrapping_add(self.border(span_index)?);
                bottom = top.wrapping_add(layout_manager::decorated_measurement(&view, 1)?); }
            layout_manager::layout_decorated_with_margins(&view, [left, top, right, bottom])?;
            callbacks.after_layout_decorated_with_margins(&view)?;
            if layout_manager::removed_or_changed(&view)? { result.ignore_consumed = true; }
            result.focusable |= view.view().has_focusable()?;
        }
        // Original Arrays.fill is normal-only. Failure above deliberately keeps
        // every already assigned mSet reference and its same field roots.
        for index in 0..self.span_count.get() { self.store_set(index, None)?; }
        Ok(())
    }
    fn border(&self, index: i32) -> Result<i32, CallbackFailure> {
        self.cached_borders.borrow().as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .get(index as usize).copied().ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds(index))
    }
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
