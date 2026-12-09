// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RecyclerView.LayoutManager's same original superclass fields and inner
//! RecyclerView/Recycler calls. These are library Rust calls, not an Android
//! API, another View allocation, or a Frame-owned layout algorithm.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{layout_params::{self, Kind, Params}, state::State, view_holder::RootedHolder};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_view_client::{LayoutParams, ViewResult, ViewWeak};
use std::{cell::{Cell, RefCell}, rc::Rc};

/// One original strong LayoutManager reference, including an actual Java
/// inner class's enclosing Adapter. The inward backedge inside that same
/// Adapter's own mLayoutManager field may be weak, not this outward value.
#[derive(Clone)]
pub struct LayoutManagerObject {
    pub value: Rc<dyn LayoutManager>,
    pub enclosing_adapter: Option<Rc<dyn crate::adapter::Adapter>>,
}

pub trait LayoutHost {
    unsafe fn rooted_view(&self) -> Result<ViewResult, CallbackFailure>;
    unsafe fn get_view_for_position(&self, position: i32) -> Result<RootedHolder, CallbackFailure>;
    unsafe fn child_count(&self) -> Result<i32, CallbackFailure>;
    unsafe fn child_at(&self, index: i32) -> Result<Option<ViewResult>, CallbackFailure>;
    unsafe fn focused_child(&self) -> Result<Option<ViewResult>, CallbackFailure>;
    unsafe fn transformed_start(&self, child: &ViewResult, orientation: i32) -> Result<i32, CallbackFailure>;
    unsafe fn transformed_end(&self, child: &ViewResult, orientation: i32) -> Result<i32, CallbackFailure>;
    unsafe fn add_layout_view(&self, value: &ViewResult, index: i32, disappearing: bool) -> Result<(), CallbackFailure>;
    unsafe fn detach_and_scrap_attached_views(&self) -> Result<(), CallbackFailure>;
    unsafe fn remove_and_recycle_all_views(&self) -> Result<(), CallbackFailure>;
    unsafe fn remove_and_recycle_view_at(&self, index: i32) -> Result<(), CallbackFailure>;
    unsafe fn calculate_item_decorations(&self, child: &ViewResult) -> Result<[i32; 4], CallbackFailure>;
    unsafe fn assert_not_in_layout_or_scroll(&self) -> Result<(), CallbackFailure>;
}
pub struct LayoutManagerFields {
    pub recycler_view: RefCell<Option<ViewWeak>>, pub width: Cell<i32>, pub height: Cell<i32>,
    pub width_mode: Cell<i32>, pub height_mode: Cell<i32>, pub attached: Cell<bool>,
    pub measurement_cache_enabled: Cell<bool>, pub item_prefetch_enabled: Cell<bool>,
    pub prefetch_max_count_observed: Cell<i32>, pub prefetch_max_observed_in_initial_prefetch: Cell<bool>,
    pub requested_simple_animations: Cell<bool>,
    pub smooth_scroller:RefCell<Option<Reference>>,
}
impl LayoutManagerFields {
    pub fn new() -> Self { Self { recycler_view: RefCell::new(None), width: Cell::new(0), height: Cell::new(0),
        width_mode: Cell::new(0), height_mode: Cell::new(0), attached: Cell::new(false),
        measurement_cache_enabled: Cell::new(true), item_prefetch_enabled: Cell::new(true),
        prefetch_max_count_observed: Cell::new(0), prefetch_max_observed_in_initial_prefetch: Cell::new(false),
        requested_simple_animations: Cell::new(false),smooth_scroller:RefCell::new(None) } }
    pub fn set_recycler_view(&self, value: Option<&ViewResult>) -> Result<(), CallbackFailure> {
        let next = value.map(|value| value.weak_binding()).transpose()?;
        let old = self.recycler_view.replace(next); drop(old);
        if let Some(value) = value {
            let geometry = value.view().geometry()?;
            self.width.set(geometry[0]); self.height.set(geometry[1]);
        } else { self.width.set(0); self.height.set(0); }
        self.width_mode.set(crate::layout_measure::EXACTLY); self.height_mode.set(crate::layout_measure::EXACTLY); Ok(())
    }
    pub fn set_measure_specs(&self, width: i32, height: i32) {
        self.width.set(crate::layout_measure::size(width)); self.width_mode.set(crate::layout_measure::mode(width));
        self.height.set(crate::layout_measure::size(height)); self.height_mode.set(crate::layout_measure::mode(height));
        // ALLOW_SIZE_IN_UNSPECIFIED_SPEC is the library's API >=23 selector;
        // this Native product is API34, not the old pre-M compatibility branch.
    }
    pub fn request_layout(&self) -> Result<(), CallbackFailure> {
        let view = self.recycler_view.borrow().clone();
        if let Some(view) = view {
            // Original mRecyclerView.requestLayout is virtual: retain this
            // same allocation through the RV interception override and CF.
            let original = view.rooted()?;
            original.view().request_layout()?;
        } Ok(())
    }
    pub fn padding(&self) -> Result<[i32; 4], CallbackFailure> {
        let value = self.recycler_view.borrow().clone();
        match value {
            None => Ok([0; 4]), Some(value) => { let value = value.rooted()?; let geometry = value.view().geometry()?;
                Ok([geometry[2], geometry[3], geometry[4], geometry[5]]) }
        }
    }
    pub fn rtl(&self) -> Result<bool, CallbackFailure> {
        let value = self.recycler_view.borrow().clone();
        match value { None => Ok(false), Some(value) => Ok(value.rooted()?.view().layout_direction()? == 1) }
    }
}

pub trait LayoutManager {
    fn fields(&self) -> &LayoutManagerFields;
    fn is_auto_measure_enabled(&self) -> bool { false }
    unsafe fn on_measure(&self, host: &dyn LayoutHost, _state: &State, width: i32, height: i32)
        -> Result<(), CallbackFailure> { crate::layout_measure::default_on_measure(host.rooted_view()?.view(), width, height) }
    unsafe fn set_measured_dimension_from_children(&self,host:&dyn LayoutHost,width:i32,height:i32)
        ->Result<(),CallbackFailure>{
        match children_bounds(host)?{None=>crate::layout_measure::default_on_measure(host.rooted_view()?.view(),width,height),
            Some(bounds)=>set_measured_dimension(host,bounds,width,height)}
    }
    unsafe fn should_measure_twice(&self,_host:&dyn LayoutHost)->Result<bool,CallbackFailure>{Ok(false)}
    fn generate_default_layout_params(&self) -> Result<LayoutParams, CallbackFailure>;
    fn generate_layout_params(&self, source: &LayoutParams) -> Result<LayoutParams, CallbackFailure>;
    fn generate_layout_params_xml(&self,context:&native_view_client::ConstructorContext,
        attributes:&native_system_resources_client::XmlParserSdkView)->Result<LayoutParams,CallbackFailure>{
        Params::from_xml(context,attributes,Kind::Recycler)
    }
    fn check_layout_params(&self, _source: &LayoutParams) -> Result<bool, CallbackFailure> { Ok(true) }
    unsafe fn on_layout_children(&self, host: &dyn LayoutHost, state: &State) -> Result<(), CallbackFailure>;
    unsafe fn on_layout_completed(&self, _state: &State) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_attached_to_window(&self, _view: &ViewResult) -> Result<(), CallbackFailure> { Ok(()) }
    unsafe fn on_detached_from_window(&self, _host: &dyn LayoutHost) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_items_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_items_added(&self, _start: i32, _count: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_items_removed(&self, _start: i32, _count: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_items_updated(&self, _start: i32, _count: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_items_moved(&self, _from: i32, _to: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn supports_predictive_item_animations(&self) -> bool { false }
    /// Original LayoutManager horizontal capability; subclasses opt in themselves.
    fn can_scroll_horizontally(&self)->bool{false}
    /// Original default horizontal scrollbar extent.
    /// # Safety
    /// The same RecyclerView host/state is borrowed on its original layout owner.
    unsafe fn compute_horizontal_scroll_extent(&self,_host:&dyn LayoutHost,_state:&State)->Result<i32,CallbackFailure>{Ok(0)}
    /// Original default horizontal scrollbar offset.
    /// # Safety
    /// The same RecyclerView host/state is borrowed on its original layout owner.
    unsafe fn compute_horizontal_scroll_offset(&self,_host:&dyn LayoutHost,_state:&State)->Result<i32,CallbackFailure>{Ok(0)}
    /// Original default horizontal scrollbar range.
    /// # Safety
    /// The same RecyclerView host/state is borrowed on its original layout owner.
    unsafe fn compute_horizontal_scroll_range(&self,_host:&dyn LayoutHost,_state:&State)->Result<i32,CallbackFailure>{Ok(0)}
    fn can_scroll_vertically(&self)->bool{false}
    unsafe fn compute_vertical_scroll_extent(&self,_host:&dyn LayoutHost,_state:&State)->Result<i32,CallbackFailure>{Ok(0)}
    unsafe fn compute_vertical_scroll_offset(&self,_host:&dyn LayoutHost,_state:&State)->Result<i32,CallbackFailure>{Ok(0)}
    unsafe fn compute_vertical_scroll_range(&self,_host:&dyn LayoutHost,_state:&State)->Result<i32,CallbackFailure>{Ok(0)}
    fn scroll_to_position(&self,_position:i32)->Result<(),CallbackFailure>{
        native_log_output::println(6,Some(&"RecyclerView".to_utf16_vec()),
            Some(&"You MUST implement scrollToPosition. It will soon become abstract".to_utf16_vec()))?;Ok(())
    }
    fn on_adapter_changed(&self,_old:Option<&Rc<dyn crate::adapter::Adapter>>,_new:Option<&Rc<dyn crate::adapter::Adapter>>)
        ->Result<(),CallbackFailure>{Ok(())}
    fn on_scroll_state_changed(&self,_state:i32)->Result<(),CallbackFailure>{Ok(())}
    fn stop_smooth_scroller(&self)->Result<(),CallbackFailure>{
        if self.fields().smooth_scroller.borrow().is_some(){return Err(native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,"positive SmoothScroller stop is not selected by first idle layout")));}Ok(())
    }
}
pub unsafe fn children_bounds(host:&dyn LayoutHost)->Result<Option<[i32;4]>,CallbackFailure>{
    let count=host.child_count()?;if count==0{return Ok(None);}
    let mut bounds=[i32::MAX,i32::MAX,i32::MIN,i32::MIN];
    for index in 0..count{
        let child=host.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let rect=decorated_bounds_with_margins(&child)?;
        bounds[0]=bounds[0].min(rect[0]);bounds[1]=bounds[1].min(rect[1]);
        bounds[2]=bounds[2].max(rect[2]);bounds[3]=bounds[3].max(rect[3]);
    }Ok(Some(bounds))
}
pub fn decorated_bounds_with_margins(child:&ViewResult)->Result<[i32;4],CallbackFailure>{
    let params=view_params(child)?;let insets=layout_params::with_params(&params,|params|Ok(params.decor_insets.get()))?;
    let margins=params.margins()?;let bounds=child.view().bounds()?;
    Ok([bounds[0].wrapping_sub(insets[0]).wrapping_sub(margins[0]),
        bounds[1].wrapping_sub(insets[1]).wrapping_sub(margins[1]),
        bounds[2].wrapping_add(insets[2]).wrapping_add(margins[2]),
        bounds[3].wrapping_add(insets[3]).wrapping_add(margins[3])])
}
pub unsafe fn set_measured_dimension(host:&dyn LayoutHost,bounds:[i32;4],width:i32,height:i32)->Result<(),CallbackFailure>{
    let view=host.rooted_view()?;let geometry=view.view().geometry()?;
    let used_width=bounds[2].wrapping_sub(bounds[0]).wrapping_add(geometry[2]).wrapping_add(geometry[4]);
    let used_height=bounds[3].wrapping_sub(bounds[1]).wrapping_add(geometry[3]).wrapping_add(geometry[5]);
    let width=crate::layout_measure::choose_size(width,used_width,view.view().minimum_width()?);
    let height=crate::layout_measure::choose_size(height,used_height,view.view().minimum_height()?);
    view.view().set_measured_dimension(width,height)
}
pub fn view_params(view: &ViewResult) -> Result<LayoutParams, CallbackFailure> {
    view.view().layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)
}
pub fn position(view: &ViewResult) -> Result<i32, CallbackFailure> {
    layout_params::with_params(&view_params(view)?, Params::layout_position)
}
pub fn removed_or_changed(view: &ViewResult) -> Result<bool, CallbackFailure> {
    layout_params::with_params(&view_params(view)?, |params| {
        let holder = params.holder.borrow();
        let holder = holder.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(holder.has_any_flags(crate::view_holder::FLAG_REMOVED | crate::view_holder::FLAG_UPDATE))
    })
}
pub fn decorated_measurement(view: &ViewResult, orientation: i32) -> Result<i32, CallbackFailure> {
    let value = view_params(view)?;
    let measured = view.view().measured_size()?; let margins = value.margins()?;
    layout_params::with_params(&value, |params| {
        let insets = params.decor_insets.get();
        Ok(if orientation == 1 { measured[1].wrapping_add(insets[1]).wrapping_add(insets[3])
            .wrapping_add(margins[1]).wrapping_add(margins[3]) }
        else { measured[0].wrapping_add(insets[0]).wrapping_add(insets[2])
            .wrapping_add(margins[0]).wrapping_add(margins[2]) })
    })
}
pub fn decorated_start(view: &ViewResult, orientation: i32) -> Result<i32, CallbackFailure> {
    let value = view_params(view)?; let bounds = view.view().bounds()?; let margins = value.margins()?;
    layout_params::with_params(&value, |params| {
        let insets = params.decor_insets.get(); let index = if orientation == 1 { 1 } else { 0 };
        Ok(bounds[index].wrapping_sub(insets[index]).wrapping_sub(margins[index]))
    })
}
pub fn decorated_end(view: &ViewResult, orientation: i32) -> Result<i32, CallbackFailure> {
    let value = view_params(view)?; let bounds = view.view().bounds()?; let margins = value.margins()?;
    layout_params::with_params(&value, |params| {
        let insets = params.decor_insets.get(); let index = if orientation == 1 { 3 } else { 2 };
        Ok(bounds[index].wrapping_add(insets[index]).wrapping_add(margins[index]))
    })
}
pub fn layout_decorated_with_margins(view: &ViewResult, bounds: [i32; 4]) -> Result<(), CallbackFailure> {
    let params = view_params(view)?; let margins = params.margins()?;
    let insets = layout_params::with_params(&params, |params| Ok(params.decor_insets.get()))?;
    view.view().layout([
        bounds[0].wrapping_add(insets[0]).wrapping_add(margins[0]),
        bounds[1].wrapping_add(insets[1]).wrapping_add(margins[1]),
        bounds[2].wrapping_sub(insets[2]).wrapping_sub(margins[2]),
        bounds[3].wrapping_sub(insets[3]).wrapping_sub(margins[3]),
    ])
}
pub unsafe fn offset_children(host: &dyn LayoutHost, orientation: i32, amount: i32) -> Result<(), CallbackFailure> {
    let count = host.child_count()?;
    for index in 0..count {
        let child = host.child_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if orientation == 1 { child.view().offset_top_and_bottom(amount)?; }
        else { child.view().offset_left_and_right(amount)?; }
    }
    Ok(())
}
pub fn default_params(orientation: i32) -> Result<LayoutParams, CallbackFailure> {
    let (width, height) = if orientation == 0 { (-2, -1) } else { (-1, -2) };
    Params::new(width, height, Kind::Grid)
}
