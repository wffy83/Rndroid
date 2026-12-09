// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original filtered/sorted AllApps list and real DiffUtil notifications.
//! Store and Adapter are the actual original fields, including a null Store
//! for SEARCH. Data is owned directly; owner/UI backedges are accepted at use.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{adapter_item::{AdapterItem, AdapterItems, VIEW_TYPE_ICON, VIEW_TYPE_ALL_APPS_DIVIDER},
    all_apps_store::{AllAppsStore, OnUpdateListener}, app_info_comparator::AppInfoComparator};
use crate::{launcher::Launcher, model::data::app_info::AppInfo};
use native_androidx_recyclerview::{batching_list_update_callback::ListUpdateCallback,
    diff_util::{self, Callback}};
use native_handler_runtime::CallbackFailure;
use std::{cell::{Cell, RefCell}, rc::{Rc, Weak}, sync::{Arc, Mutex}};

pub type ItemFilter = Rc<dyn Fn(&Arc<Mutex<AppInfo>>) -> Result<bool, CallbackFailure>>;
pub trait WorkItems {
    fn add_work_items(&self, items: &AdapterItems) -> Result<i32, CallbackFailure>;
    fn should_show_work_apps(&self) -> bool;
}
pub struct FastScrollSectionInfo { pub section_name: Vec<u16>, pub position: i32 }
pub struct AlphabeticalAppsList {
    activity: Weak<Launcher>,
    // Store owns registered Lists; Adapter owns its List. These reverse
    // edges do not own either container and must resolve the same live owner.
    store: Option<Weak<AllAppsStore>>,
    work: Option<Rc<dyn WorkItems>>,
    apps: RefCell<Vec<Arc<Mutex<AppInfo>>>>,
    accessibility_results_count: Cell<i32>,
    adapter_items: AdapterItems,
    fast_scroller_sections: RefCell<Vec<FastScrollSectionInfo>>,
    search_results: RefCell<Vec<Rc<AdapterItem>>>,
    adapter: RefCell<Option<Weak<dyn ListUpdateCallback>>>,
    app_name_comparator: AppInfoComparator,
    num_apps_per_row: i32, num_app_rows: Cell<i32>, item_filter: RefCell<Option<ItemFilter>>,
}
impl AlphabeticalAppsList {
    /// Original constructor order and nullable SEARCH Store. Callback data
    /// stays in the real COW array; no private field support graph is created.
    pub fn new(activity: &Rc<Launcher>, store: Option<&Rc<AllAppsStore>>,
        work: Option<Rc<dyn WorkItems>>) -> Result<Rc<Self>, CallbackFailure> {
        let comparator = AppInfoComparator::new(activity.application_context())?;
        let columns = activity.device_profile()?.invariant_profile()?.fields().num_all_apps_columns;
        let list = Rc::new(Self { activity: Rc::downgrade(activity),
            store: store.map(Rc::downgrade), work, apps: RefCell::new(Vec::new()),
            accessibility_results_count: Cell::new(0), adapter_items: Rc::new(RefCell::new(Vec::new())),
            fast_scroller_sections: RefCell::new(Vec::new()), search_results: RefCell::new(Vec::new()),
            adapter: RefCell::new(None), app_name_comparator: comparator,
            num_apps_per_row: columns, num_app_rows: Cell::new(0), item_filter: RefCell::new(None) });
        if let Some(store) = store { store.add_update_listener(Some(list.clone()))?; }
        Ok(list)
    }
    pub fn set_adapter(&self, adapter: &Rc<dyn ListUpdateCallback>) {
        let old=self.adapter.replace(Some(Rc::downgrade(adapter)));drop(old);
    }
    pub fn update_item_filter(&self, filter: Option<ItemFilter>) -> Result<(), CallbackFailure> {
        let old = self.item_filter.replace(filter); drop(old); self.on_apps_updated()
    }
    pub fn adapter_items(&self) -> AdapterItems { self.adapter_items.clone() }
    pub fn num_app_rows(&self) -> i32 { self.num_app_rows.get() }
    pub fn num_filtered_apps(&self) -> i32 { self.accessibility_results_count.get() }
    pub fn has_search_results(&self) -> bool { !self.search_results.borrow().is_empty() }
    pub fn focused_child_index(&self) -> i32 {
        self.adapter_items.borrow().iter().position(|item| item.is_counted_for_accessibility())
            .map_or(-1, |index| index as i32)
    }
    /// Original Objects.equals on the ArrayList uses AdapterItem's inherited
    /// Object.equals: compare element identity, not fields or AppInfo values.
    pub fn set_search_results(&self, results: Option<&[Rc<AdapterItem>]>) -> Result<bool, CallbackFailure> {
        let same = results.map_or(false, |results| {
            let old = self.search_results.borrow();
            old.len() == results.len() && old.iter().zip(results).all(|(a,b)| Rc::ptr_eq(a,b))
        });
        if same { return Ok(false); }
        let retired = std::mem::take(&mut *self.search_results.borrow_mut()); drop(retired);
        if let Some(results) = results {
            self.search_results.borrow_mut().extend_from_slice(results);
        }
        self.update_adapter_items()?; Ok(true)
    }
    fn update_apps(&self) -> Result<(), CallbackFailure> {
        let Some(store) = &self.store else { return Ok(()); };
        let store = store.upgrade().ok_or_else(|| crate::boundary(
            "same List owner AllAppsStore was released"))?;
        let retired = std::mem::take(&mut *self.apps.borrow_mut()); drop(retired);
        // The sorted Stream buffers before forEachOrdered. Comparator failure
        // leaves mApps empty, not a partially published sorted replacement.
        let input = store.apps();
        let filter = if !self.has_search_results() { self.item_filter.borrow().clone() } else { None };
        // Stream.sorted is lazy: resolve the original locale before any
        // filter/comparator executes at the terminal forEachOrdered/collect.
        let activity = self.activity.upgrade().ok_or_else(|| crate::boundary(
            "same AllApps ActivityContext was released"))?;
        let locale = activity.resources()?.configuration()?.locale()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let chinese = native_locale_client::LocaleValue::from_parts(&[122,104], &[67,78], &[]);
        let section_sort = locale == chinese;
        let mut sorted = Vec::new();
        for app in input.iter() {
            if filter.as_ref().map(|filter| filter(app)).transpose()?.unwrap_or(true) {
                sorted.push(app.clone());
            }
        }
        let mut order=Vec::new();
        order.try_reserve_exact(sorted.len()).map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
        order.extend(0..sorted.len());
        native_arrays_client::sort_stream_indices(&mut order,&mut|left,right|
            self.app_name_comparator.compare(&sorted[left],&sorted[right]))?;
        if section_sort {
            // Keep this actual selector; do not replace TreeMap grouping with
            // an APP map or claim other product locales have been qualified.
            return Err(crate::boundary("selected Simplified-Chinese AllApps TreeMap grouping is not paired"));
        }
        // Original ordered terminal sink; sort failures published no mApps.
        for index in order{self.apps.borrow_mut().push(sorted[index].clone());}
        if self.search_results.borrow().is_empty() { self.update_adapter_items()?; }
        Ok(())
    }
    pub fn update_adapter_items(&self) -> Result<(), CallbackFailure> {
        let old_items = self.adapter_items.borrow().clone();
        let retired = std::mem::take(&mut *self.fast_scroller_sections.borrow_mut()); drop(retired);
        let retired = std::mem::take(&mut *self.adapter_items.borrow_mut()); drop(retired);
        self.accessibility_results_count.set(0);
        if self.has_search_results() {
            let search = self.search_results.borrow().clone();
            self.adapter_items.borrow_mut().extend(search);
        } else {
            let mut position = 0_i32;
            let mut add_apps = true;
            if let Some(work) = &self.work {
                position = position.wrapping_add(work.add_work_items(&self.adapter_items)?);
                add_apps = work.should_show_work_apps();
            }
            if add_apps {
                let mut previous_section = None;
                let size = self.apps.borrow().len();
                for index in 0..size {
                    let app = self.apps.borrow()[index].clone();
                    self.adapter_items.borrow_mut().push(AdapterItem::as_app(app.clone()));
                    let section = app.lock().unwrap_or_else(std::sync::PoisonError::into_inner).section_name.clone();
                    if previous_section.as_ref() != Some(&section) {
                        previous_section = Some(section.clone());
                        self.fast_scroller_sections.borrow_mut().push(FastScrollSectionInfo {
                            section_name: section, position });
                    }
                    position = position.wrapping_add(1);
                }
            }
        }
        self.accessibility_results_count.set(self.adapter_items.borrow().iter()
            .filter(|item| item.is_counted_for_accessibility()).count() as i32);
        if self.num_apps_per_row != 0 {
            let mut section_count = 0_i32; let mut row_count = 0_i32; let mut row_index = -1_i32;
            for item in self.adapter_items.borrow().iter() {
                item.row_index.set(0);
                if item.view_type & VIEW_TYPE_ALL_APPS_DIVIDER != 0 { section_count = 0; }
                else if item.view_type & VIEW_TYPE_ICON != 0 {
                    if section_count % self.num_apps_per_row == 0 { row_count = 0; row_index = row_index.wrapping_add(1); }
                    item.row_index.set(row_index); item.row_app_index.set(row_count);
                    section_count = section_count.wrapping_add(1); row_count = row_count.wrapping_add(1);
                }
            }
            self.num_app_rows.set(row_index.wrapping_add(1));
        }
        let adapter = self.adapter.borrow().clone();
        if let Some(adapter) = adapter {
            let adapter = adapter.upgrade().ok_or_else(|| crate::boundary(
                "same List callback Adapter was released"))?;
            let callback = MyDiffCallback { old: old_items, new: self.adapter_items.clone() };
            diff_util::calculate_diff_no_moves(&callback)?.dispatch_updates_to(adapter.as_ref())?;
        }
        Ok(())
    }
}
impl OnUpdateListener for AlphabeticalAppsList {
    fn on_apps_updated(&self) -> Result<(), CallbackFailure> {
        // Java returns immediately for the SEARCH list's genuinely null Store.
        if self.store.is_none(){return Ok(());}
        self.update_apps()
    }
}
struct MyDiffCallback { old: Vec<Rc<AdapterItem>>, new: AdapterItems }
impl Callback for MyDiffCallback {
    fn old_list_size(&self) -> i32 { self.old.len() as i32 }
    fn new_list_size(&self) -> i32 { self.new.borrow().len() as i32 }
    fn are_items_the_same(&self, old: i32, new: i32) -> Result<bool, CallbackFailure> {
        Ok(item(&self.old, old)?.is_same_as(item(&self.new.borrow(), new)?.as_ref()))
    }
    fn are_contents_the_same(&self, old: i32, new: i32) -> Result<bool, CallbackFailure> {
        Ok(item(&self.old, old)?.is_content_same(item(&self.new.borrow(), new)?.as_ref()))
    }
}
fn item(items: &[Rc<AdapterItem>], index: i32) -> Result<Rc<AdapterItem>, CallbackFailure> {
    items.get(index as usize).cloned().ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(
        Some(&format!("Index {index} out of bounds for length {}", items.len()).to_utf16_vec())))
}
