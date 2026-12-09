// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original BaseAllAppsAdapter -> AllAppsGridAdapter ->
//! AppsGridLayoutManager/ScrollableLayoutManager path, on the actual RV and
//! same AdapterItem/AppInfo objects. AndroidX remains its original APP library.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{adapter_item::VIEW_TYPE_ICON, alphabetical_apps_list::AlphabeticalAppsList,
    base_all_apps_adapter::BaseAllAppsAdapter, search::default_search_adapter_provider::DefaultSearchAdapterProvider};
use crate::launcher::Launcher;
use native_androidx_recyclerview::{adapter::{Adapter, AdapterFields}, batching_list_update_callback::ListUpdateCallback,
    grid_layout_manager::{GridCallbacks, GridLayoutManager}, layout_manager::{self, LayoutHost, LayoutManager, LayoutManagerFields, LayoutManagerObject},
    span_size_lookup::{SpanSize, SpanSizeLookup}, state::State, view_holder::RootedHolder};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use native_layout_inflater_client::LayoutInflaterResident;
use native_view_client::{LayoutParams, ViewResult, ViewWeak};
use std::{cell::{Cell, RefCell}, collections::HashMap, rc::{Rc, Weak}};

pub struct AllAppsGridAdapter {
    pub base: BaseAllAppsAdapter, layout: Rc<AppsGridLayoutManager>, layout_listeners: Vec<Reference>,
}
pub struct AppsGridLayoutManager {
    pub grid: Rc<GridLayoutManager>, outer: RefCell<Weak<AllAppsGridAdapter>>,
    cached_sizes: RefCell<HashMap<i32, i32>>, rv: RefCell<Option<ViewWeak>>,
    total_height_cache: RefCell<Vec<i32>>, last_valid_height_index: Cell<i32>,
}
struct GridSpanSizer { adapter: Weak<AllAppsGridAdapter> }
impl AllAppsGridAdapter {
    /// Original MAIN constructor. The returned layout retains its actual enclosing Adapter.
    pub fn new(activity: &Rc<Launcher>, inflater: LayoutInflaterResident, apps: Rc<AlphabeticalAppsList>,
        provider: Rc<DefaultSearchAdapterProvider>) -> Result<(Rc<Self>, LayoutManagerObject), CallbackFailure> {
        let base = BaseAllAppsAdapter::new(activity, inflater, apps, provider)?;
        let layout_listeners = Vec::new();
        // ScrollableLayoutManager's actual super(context,1,VERTICAL,false),
        // then its own height cache and its int[1].
        let grid = GridLayoutManager::new(1, false, 1)?;
        let mut cached_sizes = HashMap::new();
        cached_sizes.try_reserve(10).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let layout = Rc::new(AppsGridLayoutManager { grid, outer: RefCell::new(Weak::new()), cached_sizes: RefCell::new(cached_sizes),
            rv: RefCell::new(None), total_height_cache: RefCell::new(vec![0]), last_valid_height_index: Cell::new(0) });
        let value = Rc::new(Self { base, layout: layout.clone(), layout_listeners });
        *layout.outer.borrow_mut() = Rc::downgrade(&value);
        let lookup = SpanSizeLookup::custom(Rc::new(GridSpanSizer { adapter: Rc::downgrade(&value) }))?;
        lookup.set_index_cache_enabled(true)?;
        value.layout.grid.set_span_size_lookup(lookup);
        value.set_apps_per_row(activity.device_profile()?.num_shown_all_apps_columns)?;
        let layout = LayoutManagerObject { value: layout, enclosing_adapter: Some(value.clone()) };
        Ok((value, layout))
    }
    pub fn layout(&self) -> &AppsGridLayoutManager { &self.layout }
    pub fn set_apps_per_row(&self, value: i32) -> Result<(), CallbackFailure> {
        self.base.apps_per_row.set(value); let mut total_spans = value;
        for items_per_row in self.base.provider.supported_items_per_row() {
            if items_per_row == 0 { return Err(divide_by_zero()); }
            if total_spans.wrapping_rem(items_per_row) != 0 { total_spans = total_spans.wrapping_mul(items_per_row); }
        }
        self.layout.grid.set_span_count(total_spans)
    }
    pub fn span_index(&self, index: i32) -> Result<i32, CallbackFailure> {
        self.layout.grid.lookup().span_index(index, self.layout.grid.span_count())
    }
}
impl Adapter for AllAppsGridAdapter {
    fn fields(&self) -> &AdapterFields { &self.base.recycler }
    fn item_count(&self) -> Result<i32, CallbackFailure> { Ok(self.base.item_count()) }
    fn item_view_type(&self, position: i32) -> Result<i32, CallbackFailure> { self.base.item_view_type(position) }
    fn on_create_view_holder(&self, parent: &ViewResult, kind: i32) -> Result<RootedHolder, CallbackFailure> {
        self.base.on_create_view_holder(parent, kind)
    }
    fn on_bind_view_holder(&self, holder: &RootedHolder, position: i32) -> Result<(), CallbackFailure> {
        self.base.on_bind_view_holder(holder, position)
    }
    fn on_failed_to_recycle_view(&self, _holder: &RootedHolder) -> bool { true }
}
impl ListUpdateCallback for AllAppsGridAdapter {
    fn on_inserted(&self, position: i32, count: i32) -> Result<(), CallbackFailure> {
        self.base.recycler.observable.notify_item_range_inserted(position, count)
    }
    fn on_removed(&self, position: i32, count: i32) -> Result<(), CallbackFailure> {
        self.base.recycler.observable.notify_item_range_removed(position, count)
    }
    fn on_changed(&self, position: i32, count: i32) -> Result<(), CallbackFailure> {
        self.base.recycler.observable.notify_item_range_changed(position, count)
    }
}
impl SpanSize for GridSpanSizer {
    fn span_size(&self, position: i32) -> Result<i32, CallbackFailure> {
        let adapter = self.adapter.upgrade().ok_or_else(|| crate::boundary("same rooted GridSpanSizer enclosing adapter required"))?;
        let total = adapter.layout.grid.span_count(); let items = adapter.base.apps.adapter_items();
        if position >= items.borrow().len() as i32 { return Ok(total); }
        let kind = items.borrow().get(position as usize).map(|item| item.view_type)
            .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))?;
        let denominator = if kind & VIEW_TYPE_ICON != 0 { adapter.base.apps_per_row.get() }
            else if adapter.base.provider.is_view_supported(kind) { adapter.base.provider.items_per_row(kind, adapter.base.apps_per_row.get()) }
            else { return Ok(total); };
        if denominator == 0 { return Err(divide_by_zero()); }
        Ok(total.wrapping_div(denominator))
    }
}
impl AppsGridLayoutManager {
    fn outer(&self) -> Result<Rc<AllAppsGridAdapter>, CallbackFailure> {
        self.outer.borrow().upgrade().ok_or_else(|| crate::boundary("same original AppsGridLayoutManager enclosing adapter required"))
    }
    fn invalidate_scroll_cache(&self) { self.last_valid_height_index.set(0); }
    pub fn vertical_scroll_extent(&self, _state: &State) -> Result<i32, CallbackFailure> {
        let rv = self.rv.borrow().clone(); match rv { None => Ok(0), Some(rv) => Ok(rv.rooted()?.view().geometry()?[1]) }
    }
    fn item_heights(&self, until: i32) -> Result<i32, CallbackFailure> {
        let adapter = self.outer()?; let count = adapter.base.item_count();
        if self.total_height_cache.borrow().len() < count.wrapping_add(1) as usize {
            let mut values = Vec::new(); values.try_reserve_exact(count.wrapping_add(1) as usize)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            values.resize(count.wrapping_add(1) as usize, 0);
            let old = self.total_height_cache.replace(values); drop(old); self.last_valid_height_index.set(0);
        }
        let until = until.min(count).max(0);
        if until <= self.last_valid_height_index.get() { return Ok(self.total_height_cache.borrow()[until as usize]); }
        let mut height = self.total_height_cache.borrow()[self.last_valid_height_index.get() as usize];
        for index in self.last_valid_height_index.get()..until {
            let item = adapter.base.apps.adapter_items().borrow().get(index as usize).cloned()
                .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))?;
            if item.view_type & VIEW_TYPE_ICON == 0 || item.row_app_index.get() == 0 {
                let item_height = self.cached_sizes.borrow().get(&item.view_type).copied().unwrap_or(0);
                height = height.wrapping_add(item_height);
            }
            self.total_height_cache.borrow_mut()[index.wrapping_add(1) as usize] = height;
        }
        self.last_valid_height_index.set(until); Ok(height)
    }
    pub fn vertical_scroll_range(&self, _state: &State) -> Result<i32, CallbackFailure> {
        if self.rv.borrow().is_none() { return Ok(0); } self.item_heights(self.outer()?.base.item_count())
    }
    pub unsafe fn vertical_scroll_offset(&self, host: &dyn LayoutHost, _state: &State) -> Result<i32, CallbackFailure> {
        if self.rv.borrow().is_none() { return Ok(0); }
        let outer = self.outer()?; if outer.base.item_count() == 0 || unsafe { host.child_count() }? == 0 { return Ok(0); }
        let child = unsafe { host.child_at(0) }?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let position = layout_manager::position(&child)?; if position < 0 { return Ok(0); }
        Ok(self.grid.fields().padding()?[1].wrapping_add(self.item_heights(position)?)
            .wrapping_sub(layout_manager::decorated_start(&child, 1)?
                .wrapping_add(layout_manager::view_params(&child)?.margins()?[1])))
    }
    fn changed(&self) -> Result<(), CallbackFailure> { self.grid.invalidate_span_caches()?; self.invalidate_scroll_cache(); Ok(()) }
}
impl GridCallbacks for AppsGridLayoutManager {
    fn extra_layout_space(&self, _state: &State, height: i32, mut base: [i32; 2]) -> [i32; 2] {
        let extra = (height as f32 * ((1.0f32 - 0.9f32) / 2.0f32)) as i32; base[1] = base[1].max(extra); base
    }
    fn after_layout_decorated_with_margins(&self, child: &ViewResult) -> Result<(), CallbackFailure> {
        // Original mRv dereference is after the decorated child layout. It is
        // not replaced by a captured Application or another RV's adapter.
        let rv = self.rv.borrow().clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
        let parent = child.view().parent()?;
        if let Some(parent) = parent {
            if !parent.is_same_view(&rv.weak_binding()?) {
                return Err(crate::boundary("original getChildViewHolder parent validation required"));
            }
        }
        let params = layout_manager::view_params(child)?;
        let kind = native_androidx_recyclerview::layout_params::with_params(
            &params, native_androidx_recyclerview::layout_params::Params::item_view_type,
        )?;
        let size = child.view().measured_size()?[1];
        let mut cached_sizes = self.cached_sizes.borrow_mut();
        let previous = cached_sizes.get(&kind).copied();
        if previous.unwrap_or(-1) != size { self.invalidate_scroll_cache(); }
        if previous.is_none() {
            cached_sizes.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        }
        cached_sizes.insert(kind, size);
        Ok(())
    }
}
impl LayoutManager for AppsGridLayoutManager {
    fn can_scroll_vertically(&self)->bool{self.grid.linear.orientation.get()==1}
    unsafe fn compute_vertical_scroll_extent(&self,_host:&dyn LayoutHost,state:&State)->Result<i32,CallbackFailure>{self.vertical_scroll_extent(state)}
    unsafe fn compute_vertical_scroll_offset(&self,host:&dyn LayoutHost,state:&State)->Result<i32,CallbackFailure>{unsafe { self.vertical_scroll_offset(host,state) }}
    unsafe fn compute_vertical_scroll_range(&self,_host:&dyn LayoutHost,state:&State)->Result<i32,CallbackFailure>{self.vertical_scroll_range(state)}
    fn scroll_to_position(&self,position:i32)->Result<(),CallbackFailure>{self.grid.linear.scroll_to_position(position)}
    fn fields(&self) -> &LayoutManagerFields { self.grid.fields() }
    fn is_auto_measure_enabled(&self) -> bool { true }
    unsafe fn set_measured_dimension_from_children(&self,host:&dyn LayoutHost,width:i32,height:i32)
        ->Result<(),CallbackFailure>{unsafe { self.grid.set_measured_dimension_from_children(host,width,height) }}
    unsafe fn should_measure_twice(&self,host:&dyn LayoutHost)->Result<bool,CallbackFailure>{unsafe { self.grid.should_measure_twice(host) }}
    fn generate_default_layout_params(&self) -> Result<LayoutParams, CallbackFailure> { self.grid.generate_default_layout_params() }
    fn generate_layout_params(&self, value: &LayoutParams) -> Result<LayoutParams, CallbackFailure> { self.grid.generate_layout_params(value) }
    fn generate_layout_params_xml(&self,context:&native_view_client::ConstructorContext,
        attributes:&native_system_resources_client::XmlParserSdkView)->Result<LayoutParams,CallbackFailure>{
        self.grid.generate_layout_params_xml(context,attributes)
    }
    fn check_layout_params(&self, value: &LayoutParams) -> Result<bool, CallbackFailure> { self.grid.check_layout_params(value) }
    unsafe fn on_layout_children(&self, host: &dyn LayoutHost, state: &State) -> Result<(), CallbackFailure> { unsafe { self.grid.on_layout_children(host, state, self) } }
    unsafe fn on_attached_to_window(&self, value: &ViewResult) -> Result<(), CallbackFailure> {
        let old = self.rv.replace(Some(value.weak_binding()?)); drop(old); Ok(())
    }
    unsafe fn on_layout_completed(&self, state: &State) -> Result<(), CallbackFailure> {
        unsafe { self.grid.on_layout_completed(state) }?;
        if !self.outer()?.layout_listeners.is_empty() {
            // This tree has no addOnLayoutCompletedListener caller. An actual
            // positive registration must supply its original callback before
            // this branch can be claimed, never silently skip that callback.
            return Err(crate::boundary("positive AppsGridLayoutManager completion listener is not paired"));
        }
        Ok(())
    }
    fn on_items_changed(&self) -> Result<(), CallbackFailure> { self.changed() }
    fn on_items_added(&self, _start: i32, _count: i32) -> Result<(), CallbackFailure> { self.changed() }
    fn on_items_removed(&self, _start: i32, _count: i32) -> Result<(), CallbackFailure> { self.changed() }
    fn on_items_updated(&self, _start: i32, _count: i32) -> Result<(), CallbackFailure> { self.changed() }
    fn on_items_moved(&self, _from: i32, _to: i32) -> Result<(), CallbackFailure> { self.changed() }
    fn supports_predictive_item_animations(&self) -> bool { !self.grid.pending_span_count_change.get() }
}
fn divide_by_zero() -> CallbackFailure { native_throwable_sdk::arithmetic_message(Some(&"/ by zero".to_utf16_vec())) }
