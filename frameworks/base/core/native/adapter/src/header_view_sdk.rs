// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/HeaderViewListAdapter.java
//   Copyright (C) 2006 The Android Open Source Project

//! Checked APP loans over the original fixed rows and HeaderViewListAdapter.
use super::{
    abi, acquire_adapter, adapter, adapter_reference, filter_sdk, finish, item, write_item_result,
    Result,
};
use crate::{
    native_adapter::{
        filter::Filterable,
        header_view::{
            DeclaredRow, DeclaredRows, FixedViews, HeaderViewListAdapter, WrapperListAdapter,
        },
    },
    native_view::{
        acquire_view_reference,
        object_abi::Object,
        object_owner::{check_ui_owner, result as view_result},
    },
};
use native_application_abi::{DeclaredReferenceClass, Reference};
use std::{
    ffi::c_void,
    sync::{Arc, Mutex, PoisonError},
};

static INFO: DeclaredReferenceClass = DeclaredReferenceClass::new();
static INFOS: DeclaredReferenceClass = DeclaredReferenceClass::new();

// API: C:android.widget.ListView.FixedViewInfo#<init>(), C:java.util.ArrayList#<init>()
unsafe extern "C" fn retain<T>(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<T>()) };
}

// API: C:android.widget.ListView.FixedViewInfo#<init>(), C:java.util.ArrayList#<init>()
unsafe extern "C" fn release<T>(data: *const c_void) {
    unsafe { Arc::decrement_strong_count(data.cast::<T>()) };
}

fn info_reference(info: Arc<Mutex<DeclaredRow>>) -> Reference {
    unsafe {
        Reference::from_class_parts(
            Arc::into_raw(info).cast(),
            retain::<Mutex<DeclaredRow>>,
            release::<Mutex<DeclaredRow>>,
            INFO.identity(),
        )
    }
}

fn info(value: &Reference) -> Result<&Mutex<DeclaredRow>> {
    if !value.has_class(INFO.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Ok(unsafe { &*value.as_ptr().cast::<Mutex<DeclaredRow>>() })
}

fn infos(value: &Reference) -> Result<&DeclaredRows> {
    if !value.has_class(INFOS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Ok(unsafe { &*value.as_ptr().cast::<DeclaredRows>() })
}

fn retain_infos(value: &Reference) -> Result<Arc<DeclaredRows>> {
    let data = infos(value)? as *const DeclaredRows;
    unsafe {
        Arc::increment_strong_count(data);
        Ok(Arc::from_raw(data))
    }
}

fn declared(value: Option<&Reference>) -> Result<Option<Arc<Mutex<DeclaredRow>>>> {
    let Some(value) = value else {
        return Ok(None);
    };
    let data = info(value)? as *const Mutex<DeclaredRow>;
    unsafe {
        Arc::increment_strong_count(data);
        Ok(Some(Arc::from_raw(data)))
    }
}

fn header_adapter(value: &Reference) -> Result<&HeaderViewListAdapter> {
    adapter(value)?
        .header_view_adapter()
        .ok_or_else(|| native_throwable_sdk::class_cast_message(None))
}

/// # Safety
/// The output slot is writable and takes ownership of the new row.
// API: C:android.widget.ListView.FixedViewInfo#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_fixed_view_info_sdk_new(output: *mut Reference) {
    unsafe { output.write(info_reference(Arc::new(Mutex::new(DeclaredRow::default())))) };
}

/// # Safety
/// Arguments stay live through the selected field assignment.
// API: F:android.widget.ListView.FixedViewInfo#view, F:android.widget.ListView.FixedViewInfo#data, F:android.widget.ListView.FixedViewInfo#isSelectable
#[no_mangle]
pub unsafe extern "C" fn native_fixed_view_info_sdk_set(
    value: &Reference,
    field: u8,
    view: Option<&Reference>,
    data: Option<&abi::Item>,
    selectable: bool,
) -> *mut c_void {
    finish((|| {
        let row = info(value)?;
        match field {
            0 => {
                let view = view
                    .map(|view| -> Result<_> {
                        let view = unsafe { acquire_view_reference(view)? };
                        check_ui_owner(view.view())?;
                        Ok(view.inward_binding())
                    })
                    .transpose()?;
                let retired = row
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .replace_view(view)?;
                drop(retired);
            }
            1 => {
                let data = data
                    .map(|data| unsafe { item(data) })
                    .transpose()?
                    .flatten();
                let retired = std::mem::replace(
                    &mut row
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .fields_mut()
                        .data,
                    data,
                );
                drop(retired);
            }
            2 => {
                row.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .fields_mut()
                    .selectable = selectable
            }
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        }
        Ok(())
    })())
}

/// # Safety
/// The original row is retained and only present View results occupy the writable result.
// API: F:android.widget.ListView.FixedViewInfo#view
#[no_mangle]
pub unsafe extern "C" fn native_fixed_view_info_sdk_view(
    value: &Reference,
    present: *mut bool,
    output: *mut Object,
) -> *mut c_void {
    finish((|| {
        let view = info(value)?
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .fields()
            .view
            .clone();
        let view = view
            .map(|view| {
                check_ui_owner(view.inherited_view())?;
                view.rooted()
            })
            .transpose()?;
        unsafe {
            present.write(view.is_some());
            if let Some(view) = view {
                output.write(view_result(view));
            }
        }
        Ok(())
    })())
}

/// # Safety
/// Result slots can receive the original nullable Object.
// API: F:android.widget.ListView.FixedViewInfo#data
#[no_mangle]
pub unsafe extern "C" fn native_fixed_view_info_sdk_data(
    value: &Reference,
    kind: *mut i32,
    output: *mut abi::ItemResult,
) -> *mut c_void {
    finish((|| {
        let data = info(value)?
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .fields()
            .data
            .clone();
        unsafe { write_item_result(data, kind, output) };
        Ok(())
    })())
}

/// # Safety
/// The row is retained and the result is writable.
// API: F:android.widget.ListView.FixedViewInfo#isSelectable
#[no_mangle]
pub unsafe extern "C" fn native_fixed_view_info_sdk_selectable(
    value: &Reference,
    output: *mut bool,
) -> *mut c_void {
    finish(info(value).map(|row| unsafe {
        output.write(
            row.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .fields()
                .selectable,
        )
    }))
}

/// # Safety
/// The output slot takes ownership of a new typed list of FixedViewInfo values.
// API: C:java.util.ArrayList#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_fixed_view_infos_sdk_new(output: *mut Reference) {
    let rows = Arc::new(DeclaredRows::new());
    unsafe {
        output.write(Reference::from_class_parts(
            Arc::into_raw(rows).cast(),
            retain::<DeclaredRows>,
            release::<DeclaredRows>,
            INFOS.identity(),
        ));
    }
}

/// # Safety
/// The row list and result slot remain live through the count query.
// API: M:java.util.Collection#size()
#[no_mangle]
pub unsafe extern "C" fn native_fixed_view_infos_sdk_count(
    value: &Reference,
    output: *mut i32,
) -> *mut c_void {
    finish(infos(value).map(|rows| unsafe { output.write(rows.size()) }))
}

/// # Safety
/// The list and optional row loans remain live; the output is written only for a present row.
// API: M:java.util.List#get(int), M:java.util.List#set(int,E), M:java.util.List#add(int,E), M:java.util.List#remove(int)
#[no_mangle]
pub unsafe extern "C" fn native_fixed_view_infos_sdk_at(
    value: &Reference,
    operation: u8,
    position: i32,
    row: Option<&Reference>,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    use abi::SourceOperation;
    finish((|| {
        let result = match operation {
            op if op == SourceOperation::Get as u8 => infos(value)?.get(position)?,
            op if op == SourceOperation::Replace as u8 => {
                retain_infos(value)?.set(position, declared(row)?)?
            }
            op if op == SourceOperation::Insert as u8 => {
                retain_infos(value)?.add_at(position, declared(row)?)?;
                None
            }
            op if op == SourceOperation::Remove as u8 => infos(value)?.remove(position)?,
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        unsafe {
            present.write(result.is_some());
            if let Some(result) = result {
                output.write(info_reference(result));
            }
        }
        Ok(())
    })())
}

/// # Safety
/// The constructor loans stay live until the resulting adapter has retained them.
// API: C:android.widget.HeaderViewListAdapter#<init>(java.util.ArrayList<android.widget.ListView.FixedViewInfo>,java.util.ArrayList<android.widget.ListView.FixedViewInfo>,android.widget.ListAdapter)
#[no_mangle]
pub unsafe extern "C" fn native_header_view_adapter_sdk_new(
    headers: Option<&Reference>,
    footers: Option<&Reference>,
    wrapped: Option<&Reference>,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let headers = headers
            .map(retain_infos)
            .transpose()?
            .map(FixedViews::Declared)
            .unwrap_or(FixedViews::Empty);
        let footers = footers
            .map(retain_infos)
            .transpose()?
            .map(FixedViews::Declared)
            .unwrap_or(FixedViews::Empty);
        let wrapped = wrapped.map(acquire_adapter).transpose()?;
        let adapter = HeaderViewListAdapter::new(headers, footers, wrapped)?;
        unsafe { output.write(adapter_reference(Arc::new(adapter))) };
        Ok(())
    })())
}

/// # Safety
/// The original adapter is live and both array result slots are writable.
// API: M:android.widget.HeaderViewListAdapter#getHeadersCount(), M:android.widget.HeaderViewListAdapter#getFootersCount()
#[no_mangle]
pub unsafe extern "C" fn native_header_view_adapter_sdk_counts(
    value: &Reference,
    output: *mut [i32; 2],
) -> *mut c_void {
    finish(
        header_adapter(value).map(|adapter| unsafe {
            output.write([adapter.headers_count(), adapter.footers_count()])
        }),
    )
}

/// # Safety
/// The adapter and the optional View stay live on the original owner through removal.
// API: M:android.widget.HeaderViewListAdapter#removeHeader(android.view.View), M:android.widget.HeaderViewListAdapter#removeFooter(android.view.View)
#[no_mangle]
pub unsafe extern "C" fn native_header_view_adapter_sdk_remove(
    value: &Reference,
    footer: bool,
    view: Option<&Reference>,
    output: *mut bool,
) -> *mut c_void {
    finish((|| {
        let adapter = header_adapter(value)?;
        let view = view
            .map(|view| unsafe { acquire_view_reference(view) })
            .transpose()?;
        if let Some(view) = &view {
            check_ui_owner(view.view())?;
        }
        let removed = if footer {
            adapter.remove_footer(view.as_ref())?
        } else {
            adapter.remove_header(view.as_ref())?
        };
        unsafe { output.write(removed) };
        Ok(())
    })())
}

/// # Safety
/// The adapter is live and an optional result reference can be issued.
// API: M:android.widget.HeaderViewListAdapter#getWrappedAdapter(), M:android.widget.WrapperListAdapter#getWrappedAdapter(), M:android.widget.HeaderViewListAdapter#getFilter()
#[no_mangle]
pub unsafe extern "C" fn native_header_view_adapter_sdk_wrapped(
    value: &Reference,
    filter: bool,
    present: *mut bool,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let adapter = header_adapter(value)?;
        let reference = if filter {
            adapter.get_filter()?.map(filter_sdk::reference)
        } else {
            adapter.wrapped_adapter().map(adapter_reference)
        };
        unsafe {
            present.write(reference.is_some());
            if let Some(reference) = reference {
                output.write(reference);
            }
        }
        Ok(())
    })())
}
