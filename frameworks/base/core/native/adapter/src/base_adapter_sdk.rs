// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/BaseAdapter.java
//   Copyright (C) 2007 The Android Open Source Project

//! APP implementations of the original BaseAdapter virtuals and observer state.
use super::super::{
    callback_owner::DeclaredCallback,
    filter::{Filter, Filterable},
    section_indexer::SectionIndexer,
    AdapterItem, BaseAdapter, BaseAdapterOverrides, Result,
};
use super::{abi, adapter, adapter_reference, callback_result, finish, item};
use crate::native_view::{
    acquire_view_reference,
    object_owner::{check_ui_owner, result as view_result},
    ViewGroup, ViewReference,
};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit, ptr, sync::Arc};

struct DeclaredAdapter {
    callbacks: DeclaredCallback<abi::BaseAdapter>,
    filterable: bool,
    indexer: Option<Box<dyn SectionIndexer>>,
}

impl DeclaredAdapter {
    fn read(&self, kind: abi::AdapterRead, position: i32) -> Result<i64> {
        self.callbacks
            .with(|callback| {
                let mut output = 0;
                callback_result(unsafe {
                    (callback.read)(
                        callback.instance.as_ptr(),
                        kind as u32,
                        position,
                        &mut output,
                    )
                })?;
                Ok(output)
            })
            .map_err(CallbackFailure::new)?
    }

    fn row(
        &self,
        position: i32,
        convert_view: Option<&ViewReference>,
        parent: Option<&ViewGroup>,
        dropdown: bool,
    ) -> Result<Option<ViewReference>> {
        self.callbacks
            .with(|callback| {
                let convert_view = convert_view.cloned().map(view_result);
                let parent = parent
                    .map(|parent| parent.view().reference())
                    .transpose()?
                    .map(view_result);
                let mut present = false;
                let mut output = MaybeUninit::uninit();
                callback_result(unsafe {
                    (callback.view)(
                        callback.instance.as_ptr(),
                        position,
                        convert_view.as_ref().map_or(ptr::null(), ptr::from_ref),
                        parent.as_ref().map_or(ptr::null(), ptr::from_ref),
                        dropdown,
                        &mut present,
                        output.as_mut_ptr(),
                    )
                })?;
                if !present {
                    return Ok(None);
                }
                let output = unsafe { output.assume_init() };
                let view = unsafe { acquire_view_reference(&output)? };
                check_ui_owner(view.view())?;
                Ok(Some(view))
            })
            .map_err(CallbackFailure::new)?
    }
}

impl BaseAdapterOverrides for DeclaredAdapter {
    fn count(&self) -> Result<i32> {
        Ok(self.read(abi::AdapterRead::Count, 0)? as i32)
    }
    fn item_id(&self, position: i32) -> Result<i64> {
        self.read(abi::AdapterRead::ItemId, position)
    }
    fn has_stable_ids(&self) -> Result<bool> {
        Ok(self.read(abi::AdapterRead::StableIds, 0)? != 0)
    }
    fn are_all_items_enabled(&self) -> Result<bool> {
        Ok(self.read(abi::AdapterRead::AllEnabled, 0)? != 0)
    }
    fn is_enabled(&self, position: i32) -> Result<bool> {
        Ok(self.read(abi::AdapterRead::Enabled, position)? != 0)
    }
    fn item_view_type(&self, position: i32) -> Result<i32> {
        Ok(self.read(abi::AdapterRead::ViewType, position)? as i32)
    }
    fn view_type_count(&self) -> Result<i32> {
        Ok(self.read(abi::AdapterRead::ViewTypeCount, 0)? as i32)
    }
    fn is_empty(&self) -> Result<bool> {
        Ok(self.read(abi::AdapterRead::Empty, 0)? != 0)
    }

    fn item(&self, position: i32) -> Result<Option<AdapterItem>> {
        self.callbacks
            .with(|callback| {
                let mut output = None;
                callback_result(unsafe {
                    (callback.item)(
                        callback.instance.as_ptr(),
                        position,
                        ptr::from_mut::<Option<AdapterItem>>(&mut output).cast(),
                        receive_item,
                    )
                })?;
                Ok(output)
            })
            .map_err(CallbackFailure::new)?
    }

    fn view(
        &self,
        position: i32,
        convert_view: Option<&ViewReference>,
        parent: Option<&ViewGroup>,
    ) -> Result<Option<ViewReference>> {
        self.row(position, convert_view, parent, false)
    }

    fn drop_down_view(
        &self,
        position: i32,
        convert_view: Option<&ViewReference>,
        parent: Option<&ViewGroup>,
    ) -> Result<Option<ViewReference>> {
        self.row(position, convert_view, parent, true)
    }

    fn filterable(&self) -> Option<&dyn Filterable> {
        self.filterable.then_some(self)
    }

    fn section_indexer(&self) -> Option<&dyn SectionIndexer> {
        self.indexer.as_deref()
    }
}

impl Filterable for DeclaredAdapter {
    fn get_filter(&self) -> Result<Option<Arc<Filter>>> {
        self.callbacks
            .with(|callback| {
                let get_filter = callback.get_filter.expect("declared Filterable callback");
                let mut present = false;
                let mut output = MaybeUninit::uninit();
                callback_result(unsafe {
                    get_filter(
                        callback.instance.as_ptr(),
                        &mut present,
                        output.as_mut_ptr(),
                    )
                })?;
                present
                    .then(|| super::filter_sdk::filter(&unsafe { output.assume_init() }))
                    .transpose()
            })
            .map_err(CallbackFailure::new)?
    }
}

// API: M:android.widget.Adapter#getItem(int)
unsafe extern "C" fn receive_item(output: *mut c_void, loan: &abi::Item) -> *mut c_void {
    finish(unsafe { item(loan) }.map(|item| unsafe {
        *output.cast::<Option<AdapterItem>>() = item;
    }))
}

/// # Safety
/// The APP's declared adapter is live on its declaring thread and output is writable.
// API: C:android.widget.BaseAdapter#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_base_adapter_sdk_new(
    declaration: &abi::BaseAdapter,
    output: *mut Reference,
) -> *mut c_void {
    finish(declared_adapter(declaration, None).map(|adapter| unsafe { output.write(adapter) }))
}

/// # Safety
/// Both APP declarations belong to the current thread and output is writable.
// API: C:android.widget.BaseAdapter#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_base_adapter_sdk_new_sectioned(
    declaration: &abi::BaseAdapter,
    indexer: &abi::SectionIndexer,
    output: *mut Reference,
) -> *mut c_void {
    finish(declared_adapter(declaration, Some(indexer)).map(|adapter| unsafe { output.write(adapter) }))
}

fn declared_adapter(
    declaration: &abi::BaseAdapter,
    indexer: Option<&abi::SectionIndexer>,
) -> Result<Reference> {
    if declaration.instance.as_ptr().is_null() {
        return Err(native_throwable_sdk::null_pointer_failure());
    }
    let callbacks = DeclaredCallback::bind(declaration.clone()).map_err(CallbackFailure::new)?;
    let indexer = indexer.map(super::section_indexer_sdk::bind).transpose()?;
    let adapter = Arc::new(BaseAdapter::new(DeclaredAdapter {
        callbacks,
        filterable: declaration.get_filter.is_some(),
        indexer,
    }));
    Ok(adapter_reference(adapter))
}

/// # Safety
/// The original adapter is live on its owner through all observer callbacks.
// API: M:android.widget.BaseAdapter#notifyDataSetChanged(), M:android.widget.BaseAdapter#notifyDataSetInvalidated()
#[no_mangle]
pub unsafe extern "C" fn native_base_adapter_sdk_notify(
    reference: &Reference,
    invalidated: bool,
) -> *mut c_void {
    finish(adapter(reference).and_then(|adapter| adapter.notify_base_data_set(invalidated)))
}
