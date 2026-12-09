// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ArrayAdapter.java
//   Copyright (C) 2006 The Android Open Source Project

//! Public Adapter and ArrayAdapter calls over the original owner objects.

use super::{
    abi,
    array_adapter::ArrayAdapter,
    view::{ItemClickListener, ItemLongClickListener, ItemSelectedListener, INVALID_POSITION, INVALID_ROW_ID},
    AdapterItem, ListAdapter, Result,
};
use crate::{
    native_handler_runtime_owner::OwnerLocalValue,
    native_spannable::{self, PlainText},
    native_view::{
        acquire_view_reference, constructor_context,
        object_abi::ConstructorContext,
        object_owner::{check_ui_owner, result as view_result},
        ViewReference,
    },
};
use native_application_abi::{DeclaredReferenceClass, Reference};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Theme;
use std::{
    ffi::c_void,
    ptr,
    sync::Arc,
};

static LIST_ADAPTER: DeclaredReferenceClass = DeclaredReferenceClass::new();

#[path = "array_source_sdk.rs"]
mod array_source_sdk;
#[path = "base_adapter_sdk.rs"]
mod base_adapter_sdk;
#[path = "data_set_observer_sdk.rs"]
mod data_set_observer_sdk;
#[path = "filter_sdk.rs"]
mod filter_sdk;
#[path = "header_view_sdk.rs"]
mod header_view_sdk;
#[path = "section_indexer_sdk.rs"]
mod section_indexer_sdk;

struct AdapterLease(Arc<dyn ListAdapter>);

// API: M:android.widget.ListView#getAdapter()
unsafe extern "C" fn retain(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<AdapterLease>()) };
}

// API: M:android.widget.ListView#getAdapter()
unsafe extern "C" fn release(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<AdapterLease>()) });
}

pub(super) fn adapter_reference(adapter: Arc<dyn ListAdapter>) -> Reference {
    let data = Arc::into_raw(Arc::new(AdapterLease(adapter)));
    unsafe { Reference::from_class_parts(data.cast(), retain, release, LIST_ADAPTER.identity()) }
}

pub(crate) fn acquire_adapter(reference: &Reference) -> Result<Arc<dyn ListAdapter>> {
    Ok(adapter(reference)?.clone())
}

pub(crate) fn foreign_click_listener(input: &abi::ItemListener) -> Result<Arc<dyn ItemClickListener>> {
    Ok(Arc::new(ForeignListener::new(input)?))
}

pub(super) fn foreign_long_click_listener(input: &abi::ItemListener) -> Result<Arc<dyn ItemLongClickListener>> {
    Ok(Arc::new(ForeignListener::new(input)?))
}

pub(crate) fn foreign_selected_listener(
    input: &abi::ItemListener,
) -> Result<Arc<dyn ItemSelectedListener>> {
    Ok(Arc::new(ForeignListener::new(input)?))
}

struct ForeignListener(OwnerLocalValue<abi::ItemListener>);

impl ForeignListener {
    fn new(input: &abi::ItemListener) -> Result<Self> {
        if input.instance.as_ptr().is_null() {
            return Err(native_throwable_sdk::null_pointer_failure());
        }
        let listener = abi::ItemListener {
            instance: input.instance.clone(),
            invoke: input.invoke,
        };
        let local = OwnerLocalValue::bind(listener, None)
            .map_err(|_| CallbackFailure::new(native_handler_runtime::LooperError::WrongThread))?;
        Ok(Self(local))
    }

    fn original_identity(&self) -> Result<usize> {
        self.0.with(|listener| listener.instance.as_ptr() as usize).map_err(CallbackFailure::new)
    }

    fn invoke(
        &self,
        parent: &ViewReference,
        child: Option<&ViewReference>,
        position: i32,
        id: i64,
        selected: bool,
    ) -> Result<bool> {
        let parent = view_result(parent.clone());
        let child = child.cloned().map(view_result);
        self.0
            .with(|listener| {
                let mut handled = false;
                // The installed Looper and both View sources stay live through the callback.
                let error = unsafe {
                    (listener.invoke)(
                        listener.instance.as_ptr(),
                        &parent,
                        child.as_ref().map_or(ptr::null(), ptr::from_ref),
                        position,
                        id,
                        selected,
                        &mut handled,
                    )
                };
                if error.is_null() {
                    Ok(handled)
                } else {
                    Err(unsafe { CallbackFailure::from_owned_handle(error) })
                }
            })
            .map_err(CallbackFailure::new)?
    }
}

impl ItemClickListener for ForeignListener {
    fn on_item_click(&self, parent: &ViewReference, child: Option<&ViewReference>, position: i32, id: i64)
        -> Result<()> {
        self.invoke(parent, child, position, id, true).map(|_| ())
    }

    fn identity(&self) -> Result<usize> { self.original_identity() }
}

impl ItemLongClickListener for ForeignListener {
    fn on_item_long_click(&self, parent: &ViewReference, child: Option<&ViewReference>, position: i32, id: i64)
        -> Result<bool> {
        self.invoke(parent, child, position, id, true)
    }

    fn identity(&self) -> Result<usize> { self.original_identity() }
}

impl ItemSelectedListener for ForeignListener {
    fn on_item_selected(
        &self,
        parent: &ViewReference,
        child: Option<&ViewReference>,
        position: i32,
        id: i64,
    ) -> Result<()> {
        self.invoke(parent, child, position, id, true).map(|_| ())
    }

    fn on_nothing_selected(&self, parent: &ViewReference) -> Result<()> {
        self.invoke(parent, None, INVALID_POSITION, INVALID_ROW_ID, false)
            .map(|_| ())
    }

    fn identity(&self) -> Result<usize> { self.original_identity() }
}

fn adapter(reference: &Reference) -> Result<&Arc<dyn ListAdapter>> {
    if reference.as_ptr().is_null() {
        return Err(native_throwable_sdk::null_pointer_failure());
    }
    if !reference.has_class(LIST_ADAPTER.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Ok(&unsafe { &*reference.as_ptr().cast::<AdapterLease>() }.0)
}

fn array_adapter(reference: &Reference) -> Result<&ArrayAdapter> {
    adapter(reference)?
        .array_adapter()
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
}

pub(super) unsafe fn item(input: &abi::Item) -> Result<Option<AdapterItem>> {
    if let Some(object) = unsafe { input.object.as_ref() } {
        return Ok(Some(AdapterItem::Object(object.clone())));
    }
    if let Some(text) = unsafe { input.text.as_ref() } {
        return Ok(Some(AdapterItem::Text(
            native_spannable::sdk::resident_from_reference(text)?,
        )));
    }
    if !input.utf16.is_null() {
        let units = unsafe { std::slice::from_raw_parts(input.utf16, input.utf16_len) };
        let mut copy = Vec::new();
        copy.try_reserve_exact(units.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        copy.extend_from_slice(units);
        return Ok(Some(AdapterItem::Text(
            PlainText::from_owned(copy).rooted().resident(),
        )));
    }
    Ok(None)
}

/// # Safety
/// Same original Context constructor loan and writable result through return.
// API: C:android.widget.ArrayAdapter#<init>(android.content.Context,int), C:android.widget.ArrayAdapter#<init>(android.content.Context,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_new(
    context: &ConstructorContext,
    layout: u32,
    text_view_id: i32,
    indexer: Option<&abi::SectionIndexer>,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let context = unsafe { constructor_context::arguments(context)? };
        let indexer = indexer.map(section_indexer_sdk::bind).transpose()?;
        let adapter =
            unsafe { ArrayAdapter::empty(context.context, layout, text_view_id, indexer)? };
        unsafe { output.write(adapter_reference(adapter)) };
        Ok(())
    })())
}

/// # Safety
/// Same original Context constructor loan and writable result through return.
// API: M:android.widget.ArrayAdapter#createFromResource(android.content.Context,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_from_resource(
    context: &ConstructorContext,
    strings: u32,
    layout: u32,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let context = unsafe { constructor_context::arguments(context)? };
        let adapter =
            unsafe { ArrayAdapter::create_from_resource(context.context, strings, layout)? };
        unsafe { output.write(adapter_reference(adapter)) };
        Ok(())
    })())
}

/// # Safety
/// Adapter and nullable item loans remain live through registration callbacks.
// API: M:android.widget.ArrayAdapter#add(T)
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_add(
    reference: &Reference,
    value: &abi::Item,
) -> *mut c_void {
    finish((|| {
        array_adapter(reference)?.add(unsafe { item(value)? }.map(Arc::new))
    })())
}

/// # Safety
/// Same original adapter, item and live writable read-out.
// API: M:android.widget.ArrayAdapter#insert(T,int)
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_insert(
    reference: &Reference,
    value: &abi::Item,
    position: i32,
) -> *mut c_void {
    finish((|| {
        array_adapter(reference)?.insert(unsafe { item(value)? }.map(Arc::new), position)
    })())
}

/// # Safety
/// Values is a live array of item loans for the synchronous call.
// API: M:android.widget.ArrayAdapter#addAll(T...)
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_add_all(
    reference: &Reference,
    values: *const abi::Item,
    count: usize,
) -> *mut c_void {
    finish((|| {
        let adapter = array_adapter(reference)?;
        let values = if count == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(values, count) }
        };
        let mut items = Vec::new();
        items
            .try_reserve_exact(count)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for value in values {
            items.push(unsafe { item(value)? }.map(Arc::new));
        }
        adapter.add_all_array(Some(&items))
    })())
}

/// # Safety
/// Same original adapter and item loans through all data callbacks.
// API: M:android.widget.ArrayAdapter#remove(T)
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_remove(
    reference: &Reference,
    value: &abi::Item,
) -> *mut c_void {
    finish((|| {
        array_adapter(reference)?.remove(unsafe { item(value)? }.as_ref())
    })())
}

/// # Safety
/// Same original adapter loan through the data change callbacks.
// API: M:android.widget.ArrayAdapter#clear()
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_clear(reference: &Reference) -> *mut c_void {
    finish(array_adapter(reference).and_then(ArrayAdapter::clear))
}

/// # Safety
/// The adapter and optional stack-scoped comparator remain valid through return.
// API: M:android.widget.ArrayAdapter#sort(java.util.Comparator<?superT>)
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_sort(
    reference: &Reference,
    comparator: *mut c_void,
    compare: Option<abi::CompareItems>,
) -> *mut c_void {
    finish(array_adapter(reference).and_then(|adapter| {
        let Some(compare) = compare else { return adapter.sort_naturally(); };
        adapter.sort(&mut |first, second| {
            let first_text = comparator_text(first.as_deref());
            let second_text = comparator_text(second.as_deref());
            let first = comparator_item(first.as_deref(), first_text.as_ref());
            let second = comparator_item(second.as_deref(), second_text.as_ref());
            let mut ordering = 0;
            callback_result(unsafe { compare(comparator, &first, &second, &mut ordering) })?;
            Ok(ordering)
        })
    }))
}

fn comparator_text(value: Option<&AdapterItem>) -> Option<Reference> {
    match value {
        Some(AdapterItem::Text(text)) => Some(native_spannable::sdk::reference(text.rooted())),
        _ => None,
    }
}

fn comparator_item(value: Option<&AdapterItem>, text: Option<&Reference>) -> abi::Item {
    abi::Item {
        object: match value {
            Some(AdapterItem::Object(object)) => object,
            _ => ptr::null(),
        },
        text: text.map_or(ptr::null(), ptr::from_ref),
        utf16: ptr::null(),
        utf16_len: 0,
    }
}

/// # Safety
/// Same original adapter and item loans and writable result through return.
// API: M:android.widget.ArrayAdapter#getPosition(T)
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_position(
    reference: &Reference,
    value: &abi::Item,
    output: *mut i32,
) -> *mut c_void {
    finish((|| {
        let position = array_adapter(reference)?.position(unsafe { item(value)? }.as_ref())?;
        unsafe { output.write(position) };
        Ok(())
    })())
}

/// # Safety
/// Original adapter remains live through its observer callbacks.
// API: M:android.widget.BaseAdapter#notifyDataSetChanged()
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_notify(reference: &Reference) -> *mut c_void {
    finish(array_adapter(reference).and_then(ArrayAdapter::notify_data_set_changed))
}

/// # Safety
/// The original adapter and its observers remain live through the notification.
// API: M:android.widget.BaseAdapter#notifyDataSetInvalidated()
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_notify_invalidated(
    reference: &Reference,
) -> *mut c_void {
    finish(array_adapter(reference).and_then(ArrayAdapter::notify_data_set_invalidated))
}

/// # Safety
/// Original adapter remains live through its flag assignment.
// API: M:android.widget.ArrayAdapter#setNotifyOnChange(boolean)
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_notify_on_change(
    reference: &Reference,
    enabled: bool,
) -> *mut c_void {
    finish(array_adapter(reference).map(|adapter| adapter.set_notify_on_change(enabled)))
}

/// # Safety
/// Original adapter remains live through its resource assignment.
// API: M:android.widget.ArrayAdapter#setDropDownViewResource(int)
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_set_drop_down_view_resource(
    reference: &Reference,
    layout: u32,
) -> *mut c_void {
    finish(array_adapter(reference).map(|adapter| adapter.set_drop_down_view_resource(layout)))
}

/// # Safety
/// The ArrayAdapter and optional Theme remain live on their original owner.
// API: M:android.widget.ArrayAdapter#setDropDownViewTheme(android.content.res.Resources.Theme)
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_set_drop_down_view_theme(
    reference: &Reference,
    theme: Option<&Reference>,
) -> *mut c_void {
    finish((|| {
        let adapter = array_adapter(reference)?;
        let theme = theme
            .map(|theme| {
                Theme::from_reference(theme.clone())
                    .map_err(|_| native_throwable_sdk::class_cast_message(None))
            })
            .transpose()?;
        unsafe { adapter.set_drop_down_view_theme(theme) }
    })())
}

/// # Safety
/// The ArrayAdapter and nullable result slots remain live on their original owner.
// API: M:android.widget.ArrayAdapter#getDropDownViewTheme()
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_drop_down_view_theme(
    reference: &Reference,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let theme = unsafe { array_adapter(reference)?.drop_down_view_theme()? };
        unsafe {
            present.write(theme.is_some());
            if let Some(theme) = theme {
                output.write(theme.as_reference());
            }
        }
        Ok(())
    })())
}

/// # Safety
/// The adapter and optional array reference stay live through the setter.
// API: M:android.widget.BaseAdapter#setAutofillOptions(java.lang.CharSequence...)
#[no_mangle]
pub unsafe extern "C" fn native_base_adapter_sdk_set_autofill_options(
    reference: &Reference,
    options: Option<&Reference>,
) -> *mut c_void {
    finish((|| {
        let adapter = adapter(reference)?;
        let options = options.map(array_source_sdk::acquire_autofill_array).transpose()?;
        adapter.set_base_autofill_options(options)
    })())
}

/// # Safety
/// The adapter remains live and result slots are writable through the call.
// API: M:android.widget.Adapter#getAutofillOptions()
#[no_mangle]
pub unsafe extern "C" fn native_list_adapter_sdk_autofill_options(
    reference: &Reference,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let options = adapter(reference)?.autofill_options()?;
        unsafe {
            present.write(options.is_some());
            if let Some(options) = options {
                output.write(array_source_sdk::autofill_array_reference(options));
            }
        }
        Ok(())
    })())
}

/// # Safety
/// This is the original adapter and the result is writable through return.
// API: M:android.widget.ListAdapter#areAllItemsEnabled()
#[no_mangle]
pub unsafe extern "C" fn native_list_adapter_sdk_are_all_items_enabled(
    reference: &Reference,
    output: *mut bool,
) -> *mut c_void {
    finish(
        adapter(reference)
            .and_then(|adapter| adapter.are_all_items_enabled())
            .map(|value| unsafe { output.write(value) }),
    )
}

/// # Safety
/// This is the original adapter and the result is writable through return.
// API: M:android.widget.Adapter#getItemViewType(int)
#[no_mangle]
pub unsafe extern "C" fn native_list_adapter_sdk_item_view_type(
    reference: &Reference,
    position: i32,
    output: *mut i32,
) -> *mut c_void {
    finish(
        adapter(reference)
            .and_then(|adapter| adapter.item_view_type(position))
            .map(|value| unsafe { output.write(value) }),
    )
}

/// # Safety
/// This is the original adapter and the result is writable through return.
// API: M:android.widget.Adapter#getViewTypeCount()
#[no_mangle]
pub unsafe extern "C" fn native_list_adapter_sdk_view_type_count(
    reference: &Reference,
    output: *mut i32,
) -> *mut c_void {
    finish(
        adapter(reference)
            .and_then(|adapter| adapter.view_type_count())
            .map(|value| unsafe { output.write(value) }),
    )
}

/// # Safety
/// This is the original adapter and the result is writable through return.
// API: M:android.widget.Adapter#isEmpty()
#[no_mangle]
pub unsafe extern "C" fn native_list_adapter_sdk_is_empty(
    reference: &Reference,
    output: *mut bool,
) -> *mut c_void {
    finish(
        adapter(reference)
            .and_then(|adapter| adapter.is_empty())
            .map(|value| unsafe { output.write(value) }),
    )
}

/// # Safety
/// Actual adapter remains live and output remains writable through return.
// API: M:android.widget.Adapter#getCount()
#[no_mangle]
pub unsafe extern "C" fn native_list_adapter_sdk_count(
    reference: &Reference,
    output: *mut i32,
) -> *mut c_void {
    finish((|| {
        let count = adapter(reference)?.count()?;
        unsafe { output.write(count) };
        Ok(())
    })())
}

/// # Safety
/// Actual adapter remains live and output remains writable through return.
// API: M:android.widget.Adapter#getItemId(int)
#[no_mangle]
pub unsafe extern "C" fn native_list_adapter_sdk_item_id(
    reference: &Reference,
    position: i32,
    output: *mut i64,
) -> *mut c_void {
    finish((|| {
        let id = adapter(reference)?.item_id(position)?;
        unsafe { output.write(id) };
        Ok(())
    })())
}

/// # Safety
/// Actual adapter remains live and output is written only on success.
// API: M:android.widget.Adapter#hasStableIds()
#[no_mangle]
pub unsafe extern "C" fn native_list_adapter_sdk_has_stable_ids(
    reference: &Reference,
    output: *mut bool,
) -> *mut c_void {
    finish((|| {
        let stable = adapter(reference)?.has_stable_ids()?;
        unsafe { output.write(stable) };
        Ok(())
    })())
}

/// Transfers the existing object or CharSequence capability in the selected slot.
///
/// # Safety
/// Actual adapter remains live, with writable kind and value result slots.
// API: M:android.widget.Adapter#getItem(int)
#[no_mangle]
pub unsafe extern "C" fn native_list_adapter_sdk_item(
    reference: &Reference,
    position: i32,
    kind: *mut i32,
    output: *mut abi::ItemResult,
) -> *mut c_void {
    finish((|| {
        let value = adapter(reference)?.item(position)?;
        unsafe { write_item_result(value, kind, output) };
        Ok(())
    })())
}

/// # Safety
/// Both result slots are writable, with the value slot initialized by its tag.
pub(crate) unsafe fn write_item_result(
    value: Option<AdapterItem>,
    kind: *mut i32,
    output: *mut abi::ItemResult,
) {
    let kind_value = match value {
        Some(AdapterItem::Object(object)) => {
            unsafe { (*output).object.write(object) };
            1
        }
        Some(AdapterItem::Text(text)) => {
            unsafe {
                (*output)
                    .text
                    .write(native_spannable::sdk::reference(text.rooted()))
            };
            2
        }
        None => 0,
    };
    unsafe { kind.write(kind_value) };
}

/// # Safety
/// Actual adapter remains live and output is writable through return.
// API: M:android.widget.ListAdapter#isEnabled(int)
#[no_mangle]
pub unsafe extern "C" fn native_list_adapter_sdk_is_enabled(
    reference: &Reference,
    position: i32,
    output: *mut bool,
) -> *mut c_void {
    finish((|| {
        let enabled = adapter(reference)?.is_enabled(position)?;
        unsafe { output.write(enabled) };
        Ok(())
    })())
}

/// # Safety
/// Live adapter and nullable View loans on their existing owner. Writable View result.
// API: M:android.widget.Adapter#getView(int,android.view.View,android.view.ViewGroup), M:android.widget.SpinnerAdapter#getDropDownView(int,android.view.View,android.view.ViewGroup)
#[no_mangle]
pub unsafe extern "C" fn native_list_adapter_sdk_view(
    reference: &Reference,
    position: i32,
    recycled: *const Reference,
    parent: *const Reference,
    dropdown: bool,
    present: *mut bool,
    output: *mut super::CallbackView,
) -> *mut c_void {
    finish((|| {
        let recycled = unsafe { recycled.as_ref() }
            .map(|value| unsafe { acquire_view_reference(value) })
            .transpose()?;
        let parent = unsafe { parent.as_ref() }
            .map(|value| unsafe { acquire_view_reference(value) })
            .transpose()?;
        if let Some(recycled) = recycled.as_ref() {
            check_ui_owner(recycled.view())?;
        }
        let parent = parent
            .as_ref()
            .map(|view| {
                check_ui_owner(view.view())?;
                view.allocation()?
                    .inherited_group()
                    .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
            })
            .transpose()?;
        let row = if dropdown {
            super::acquire_spinner_adapter(reference)?.drop_down_view(
                position,
                recycled.as_ref(),
                parent.as_deref(),
            )?
        } else {
            adapter(reference)?.view(position, recycled.as_ref(), parent.as_deref())?
        };
        unsafe { present.write(row.is_some()) };
        if let Some(row) = row {
            unsafe { output.write(view_result(row)) };
        }
        Ok(())
    })())
}

fn finish(result: Result<()>) -> *mut c_void {
    result
        .err()
        .map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}

fn callback_result(failure: *mut c_void) -> Result<()> {
    if failure.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}
