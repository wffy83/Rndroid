// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/BaseAdapter.java
//   Copyright (C) 2007 The Android Open Source Project
// frameworks/base/core/java/android/widget/Filterable.java
//   Copyright (C) 2007 The Android Open Source Project

//! Safe APP declarations for the original BaseAdapter superclass.
#![deny(unsafe_op_in_unsafe_fn)]

use super::{
    abi, check, receive, section_indexer_client, Filter, Item, ItemValue, ListAdapter, SectionIndexer,
};
use crate::{ScopedViewResult, ViewObjectResult};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    panic::{catch_unwind, AssertUnwindSafe},
    ptr,
    rc::Rc,
};

type Result<T> = std::result::Result<T, CallbackFailure>;

/// Application overrides on the thread that constructed the adapter.
pub trait BaseAdapterCallbacks: 'static {
    /// Returns the current number of items.
    fn count(&self) -> Result<i32>;
    /// Returns the original object at this position, including null.
    fn item(&self, position: i32) -> Result<Option<ItemValue>>;
    /// Returns the row ID at this position.
    fn item_id(&self, position: i32) -> Result<i64>;
    /// Supplies a row, optionally returning the same supplied recycled view.
    fn view<'row>(
        &self,
        position: i32,
        convert_view: Option<ScopedViewResult<'row>>,
        parent: Option<ScopedViewResult<'row>>,
    ) -> Result<Option<ScopedViewResult<'row>>>;

    /// Reports whether IDs refer to the same items through data changes.
    fn has_stable_ids(&self) -> Result<bool> {
        Ok(false)
    }
    /// Reports whether all rows support selection.
    fn are_all_items_enabled(&self) -> Result<bool> {
        Ok(true)
    }
    /// Reports whether this row supports selection.
    fn is_enabled(&self, _position: i32) -> Result<bool> {
        Ok(true)
    }
    /// Returns the recycling type of this row.
    fn item_view_type(&self, _position: i32) -> Result<i32> {
        Ok(0)
    }
    /// Returns the number of recycling types supplied by this adapter.
    fn view_type_count(&self) -> Result<i32> {
        Ok(1)
    }
    /// Reports whether the adapter has any data to display.
    fn is_empty(&self) -> Result<bool> {
        Ok(self.count()? == 0)
    }

    /// Supplies the original dropdown row for Spinner, with the same reuse rule.
    fn drop_down_view<'row>(
        &self,
        position: i32,
        convert_view: Option<ScopedViewResult<'row>>,
        parent: Option<ScopedViewResult<'row>>,
    ) -> Result<Option<ScopedViewResult<'row>>> {
        self.view(position, convert_view, parent)
    }
}

/// A BaseAdapter subclass that implements the original Filterable interface.
pub trait FilterableAdapter: BaseAdapterCallbacks {
    /// Returns the Filter belonging to this adapter, or null.
    fn filter(&self) -> Result<Option<Filter>>;
}

/// The APP's actual BaseAdapter and its Framework-managed data set observers.
#[derive(Clone)]
pub struct BaseAdapter(ListAdapter);

impl BaseAdapter {
    /// Constructs the adapter on the current thread with the given subclass callbacks.
    pub fn new<T: BaseAdapterCallbacks>(callbacks: T) -> Result<Self> {
        Self::construct(Rc::new(callbacks), None, None)
    }

    /// Constructs a subclass that supplies a Filter to ListView and other consumers.
    pub fn new_filterable<T: FilterableAdapter>(callbacks: T) -> Result<Self> {
        Self::construct(Rc::new(callbacks), Some(get_filter::<T>), None)
    }

    /// Constructs a subclass that also implements SectionIndexer on the current thread.
    pub fn new_with_section_indexer<T: BaseAdapterCallbacks + SectionIndexer>(
        callbacks: T,
    ) -> Result<Self> {
        let callbacks = Rc::new(callbacks);
        let indexer = section_indexer_client::declaration(callbacks.clone());
        Self::construct(callbacks, None, Some(&indexer))
    }

    /// Constructs a subclass that implements both Filterable and SectionIndexer.
    pub fn new_filterable_with_section_indexer<T: FilterableAdapter + SectionIndexer>(
        callbacks: T,
    ) -> Result<Self> {
        let callbacks = Rc::new(callbacks);
        let indexer = section_indexer_client::declaration(callbacks.clone());
        Self::construct(callbacks, Some(get_filter::<T>), Some(&indexer))
    }

    fn construct<T: BaseAdapterCallbacks>(
        callbacks: Rc<T>,
        get_filter: Option<abi::GetFilter>,
        indexer: Option<&abi::SectionIndexer>,
    ) -> Result<Self> {
        let value = Rc::into_raw(callbacks);
        let declaration = abi::BaseAdapter {
            instance: unsafe { Reference::from_raw_parts(value.cast(), retain::<T>, release::<T>) },
            read: read::<T>,
            item: item::<T>,
            view: view::<T>,
            get_filter,
        };
        receive(|output| unsafe {
            match indexer {
                Some(indexer) => native_base_adapter_sdk_new_sectioned(&declaration, indexer, output),
                None => native_base_adapter_sdk_new(&declaration, output),
            }
        })
            .map(|reference| Self(ListAdapter(reference)))
    }

    /// Projects this same adapter to the ListAdapter interface.
    pub fn as_list_adapter(&self) -> &ListAdapter {
        &self.0
    }

    /// Notifies the original registered observers after data changes.
    pub fn notify_data_set_changed(&self) -> Result<()> {
        check(unsafe { native_base_adapter_sdk_notify(&self.0 .0, false) })
    }

    /// Invalidates this data set through the original registered observers.
    pub fn notify_data_set_invalidated(&self) -> Result<()> {
        check(unsafe { native_base_adapter_sdk_notify(&self.0 .0, true) })
    }

    /// Sets the original array of suggestions exposed to Autofill.
    pub fn set_autofill_options(&self, options: Option<&super::AutofillOptions>) -> Result<()> {
        self.0.set_base_autofill_options(options)
    }
}

// API: M:android.widget.Filterable#getFilter()
unsafe extern "C" fn get_filter<T: FilterableAdapter>(
    source: *const c_void,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    let source = unsafe { &*source.cast::<T>() };
    call(|| {
        let filter = source.filter()?;
        unsafe {
            present.write(filter.is_some());
            if let Some(filter) = filter {
                output.write(filter.into_reference());
            }
        }
        Ok(())
    })
}

// API: C:android.widget.BaseAdapter#<init>()
unsafe extern "C" fn retain<T>(source: *const c_void) {
    unsafe { Rc::increment_strong_count(source.cast::<T>()) };
}

// API: C:android.widget.BaseAdapter#<init>()
unsafe extern "C" fn release<T>(source: *const c_void) {
    drop(unsafe { Rc::from_raw(source.cast::<T>()) });
}

fn call(callback: impl FnOnce() -> Result<()>) -> *mut c_void {
    catch_unwind(AssertUnwindSafe(callback))
        .unwrap_or_else(|_| {
            Err(CallbackFailure::new(std::io::Error::other(
                "BaseAdapter callback panicked",
            )))
        })
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// API: M:android.widget.Adapter#getCount(), M:android.widget.Adapter#getItemId(int), M:android.widget.Adapter#hasStableIds(), M:android.widget.ListAdapter#areAllItemsEnabled(), M:android.widget.ListAdapter#isEnabled(int), M:android.widget.Adapter#getItemViewType(int), M:android.widget.Adapter#getViewTypeCount(), M:android.widget.Adapter#isEmpty()
unsafe extern "C" fn read<T: BaseAdapterCallbacks>(
    source: *const c_void,
    operation: u32,
    position: i32,
    output: *mut i64,
) -> *mut c_void {
    let source = unsafe { &*source.cast::<T>() };
    use abi::AdapterRead as Operation;
    call(|| {
        let value = match operation {
            op if op == Operation::Count as u32 => source.count()? as i64,
            op if op == Operation::ItemId as u32 => source.item_id(position)?,
            op if op == Operation::StableIds as u32 => i64::from(source.has_stable_ids()?),
            op if op == Operation::AllEnabled as u32 => i64::from(source.are_all_items_enabled()?),
            op if op == Operation::Enabled as u32 => i64::from(source.is_enabled(position)?),
            op if op == Operation::ViewType as u32 => source.item_view_type(position)? as i64,
            op if op == Operation::ViewTypeCount as u32 => source.view_type_count()? as i64,
            op if op == Operation::Empty as u32 => i64::from(source.is_empty()?),
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        unsafe { output.write(value) };
        Ok(())
    })
}

// API: M:android.widget.Adapter#getItem(int)
unsafe extern "C" fn item<T: BaseAdapterCallbacks>(
    source: *const c_void,
    position: i32,
    output: *mut c_void,
    receive: abi::ItemReceiver,
) -> *mut c_void {
    let source = unsafe { &*source.cast::<T>() };
    call(|| {
        let item = source.item(position)?;
        let argument = Item::abi(item.as_ref().map(|value| match value {
            ItemValue::Object(value) => Item::Object(value),
            ItemValue::Text(value) => Item::Text(value),
        }));
        check(unsafe { receive(output, &argument) })
    })
}

// API: M:android.widget.Adapter#getView(int,android.view.View,android.view.ViewGroup), M:android.widget.SpinnerAdapter#getDropDownView(int,android.view.View,android.view.ViewGroup)
unsafe extern "C" fn view<T: BaseAdapterCallbacks>(
    source: *const c_void,
    position: i32,
    convert_view: *const ViewObjectResult,
    parent: *const ViewObjectResult,
    dropdown: bool,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    let source = unsafe { &*source.cast::<T>() };
    call(|| {
        let convert_view = unsafe { convert_view.as_ref() }.map(ScopedViewResult::borrowed);
        let parent = unsafe { parent.as_ref() }.map(ScopedViewResult::borrowed);
        let value = if dropdown {
            source.drop_down_view(position, convert_view, parent)?
        } else {
            source.view(position, convert_view, parent)?
        };
        unsafe {
            present.write(value.is_some());
            if let Some(value) = value {
                output.write(value.view().as_reference().clone());
            }
        }
        Ok(())
    })
}

extern "C" {
    fn native_base_adapter_sdk_new(
        declaration: &abi::BaseAdapter,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_base_adapter_sdk_new_sectioned(
        declaration: &abi::BaseAdapter,
        indexer: &abi::SectionIndexer,
        output: *mut Reference,
    ) -> *mut c_void;
    fn native_base_adapter_sdk_notify(adapter: &Reference, invalidated: bool) -> *mut c_void;
}
