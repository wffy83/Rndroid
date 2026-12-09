// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/widget/ArrayAdapter.java
//   Copyright (C) 2006 The Android Open Source Project

//! SDK loans over the canonical Core list or fixed array held by ArrayAdapter.

use super::super::{
    array_adapter::{array_index_out_of_bounds, ArrayAdapter, Source},
    AdapterItem, AutofillOptions, AutofillSlots,
};
use super::{abi, adapter_reference, finish, item, write_item_result, Result};
use crate::{
    native_spannable::{Text, TextRef},
    native_view::{constructor_context, object_abi::ConstructorContext},
};
use native_application_abi::{DeclaredReferenceClass, Reference};
use std::{ffi::c_void, slice, sync::{Arc, Mutex, PoisonError}};

static ITEMS: DeclaredReferenceClass = DeclaredReferenceClass::new();
static AUTOFILL_ARRAY: DeclaredReferenceClass = DeclaredReferenceClass::new();

// API: C:java.util.ArrayList#<init>(java.util.Collection<?extendsE>), M:java.util.Arrays#asList(T...)
unsafe extern "C" fn retain(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<Source>()) };
}

// API: C:java.util.ArrayList#<init>(java.util.Collection<?extendsE>), M:java.util.Arrays#asList(T...)
unsafe extern "C" fn release(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<Source>()) });
}

fn source(value: &Reference) -> Result<&Source> {
    if !value.has_class(ITEMS.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Ok(unsafe { &*value.as_ptr().cast::<Source>() })
}

// API: M:android.widget.Adapter#getAutofillOptions(), M:android.widget.BaseAdapter#setAutofillOptions(java.lang.CharSequence...)
unsafe extern "C" fn retain_autofill_array(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<AutofillSlots>()) };
}

// API: M:android.widget.Adapter#getAutofillOptions(), M:android.widget.BaseAdapter#setAutofillOptions(java.lang.CharSequence...)
unsafe extern "C" fn release_autofill_array(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<AutofillSlots>()) });
}

pub(super) fn autofill_array_reference(options: AutofillOptions) -> Reference {
    let data = Arc::into_raw(options);
    unsafe { Reference::from_class_parts(data.cast(), retain_autofill_array, release_autofill_array,
        AUTOFILL_ARRAY.identity()) }
}

fn autofill_array(value: &Reference) -> Option<&AutofillSlots> {
    value.has_class(AUTOFILL_ARRAY.identity())
        .then(|| unsafe { &*value.as_ptr().cast::<AutofillSlots>() })
}

pub(super) fn acquire_autofill_array(value: &Reference) -> Result<AutofillOptions> {
    if !value.has_class(AUTOFILL_ARRAY.identity()) {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    let data = value.as_ptr().cast::<AutofillSlots>();
    // The live SDK handle holds this same allocation through the retain.
    unsafe {
        Arc::increment_strong_count(data);
        Ok(Arc::from_raw(data))
    }
}

fn option_text(value: Option<AdapterItem>) -> Result<Option<Arc<dyn Text>>> {
    match value {
        Some(AdapterItem::Text(text)) => Ok(Some(text.shared_text())),
        Some(AdapterItem::Object(_)) => Err(native_throwable_sdk::runtime_exception_declared_message(
            "java.lang.ArrayStoreException", None)),
        None => Ok(None),
    }
}

/// # Safety
/// Items are live synchronous argument loans and output is writable on success.
// API: C:java.util.ArrayList#<init>(java.util.Collection<?extendsE>), M:java.util.Arrays#asList(T...), M:android.widget.BaseAdapter#setAutofillOptions(java.lang.CharSequence...)
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_items_sdk_new(
    kind: u8,
    values: *const abi::Item,
    count: usize,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        if count > i32::MAX as usize {
            return Err(native_throwable_sdk::out_of_memory_failure());
        }
        let values = if count == 0 {
            &[]
        } else {
            unsafe { slice::from_raw_parts(values, count) }
        };
        if kind == abi::SourceKind::AutofillOptions as u8 {
            let mut options = Vec::new();
            options.try_reserve_exact(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            for value in values {
                options.push(option_text(unsafe { item(value)? })?);
            }
            let array = Arc::new(Mutex::new(options.into_boxed_slice()));
            unsafe { output.write(autofill_array_reference(array)); }
            return Ok(());
        }
        let fixed = match kind {
            kind if kind == abi::SourceKind::List as u8 => false,
            kind if kind == abi::SourceKind::Fixed as u8 => true,
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        let mut items = Vec::new();
        items
            .try_reserve_exact(count)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for value in values {
            items.push(unsafe { item(value)? }.map(Arc::new));
        }
        let pointer = Arc::into_raw(Arc::new(Source::from_items(items, fixed)));
        unsafe {
            output.write(Reference::from_class_parts(
                pointer.cast(),
                retain,
                release,
                ITEMS.identity(),
            ))
        };
        Ok(())
    })())
}

/// # Safety
/// The source reference is live and output is writable.
// API: M:java.util.Collection#size(), M:android.widget.Adapter#getAutofillOptions()
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_items_sdk_count(
    value: &Reference,
    output: *mut i32,
) -> *mut c_void {
    finish((|| {
        let count = match autofill_array(value) {
            Some(array) => array.lock().unwrap_or_else(PoisonError::into_inner).len() as i32,
            None => source(value)?.count(),
        };
        unsafe { output.write(count); }
        Ok(())
    })())
}

/// # Safety
/// The loan and selected argument slots remain live. Result slots are writable for access,
/// replacement and removal. Insertion has no result.
// API: M:java.util.List#get(int), M:java.util.List#set(int,E), M:java.util.List#add(int,E), M:java.util.List#remove(int), M:android.widget.Adapter#getAutofillOptions()
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_items_sdk_at(
    value: &Reference,
    operation: u8,
    position: i32,
    input: Option<&abi::Item>,
    kind: *mut i32,
    output: *mut abi::ItemResult,
) -> *mut c_void {
    finish((|| {
        use abi::SourceOperation as Operation;
        if let Some(array) = autofill_array(value) {
            let incoming = match operation {
                op if op == Operation::Get as u8 => None,
                op if op == Operation::Replace as u8 => Some(
                    option_text(input.map(|item_arg| unsafe { item(item_arg) }).transpose()?.flatten())?),
                _ => return Err(native_throwable_sdk::unsupported_operation_message(None)),
            };
            let previous = {
                let mut slots = array.lock().unwrap_or_else(PoisonError::into_inner);
                let length = slots.len();
                let slot = slots.get_mut(position as usize)
                    .ok_or_else(|| array_index_out_of_bounds(length, position))?;
                match incoming {
                    Some(text) => std::mem::replace(slot, text),
                    None => slot.clone(),
                }
            };
            let previous = previous.map(|text| AdapterItem::Text(TextRef::new(text)));
            unsafe { write_item_result(previous, kind, output) };
            return Ok(());
        }
        let source = source(value)?;
        let value = || -> Result<_> {
            input
                .map(|value| unsafe { item(value) })
                .transpose()
                .map(|item| item.flatten().map(Arc::new))
        };
        let result = match operation {
            op if op == Operation::Get as u8 => source.item(position)?,
            op if op == Operation::Replace as u8 => source.replace(position, value()?)?,
            op if op == Operation::Insert as u8 => return source.insert(position, value()?),
            op if op == Operation::Remove as u8 => source.remove_at(position)?,
            _ => return Err(native_throwable_sdk::illegal_argument_message(None)),
        };
        unsafe { write_item_result(result.as_deref().cloned(), kind, output) };
        Ok(())
    })())
}

/// # Safety
/// Same original Context and source loans and writable adapter result.
// API: C:android.widget.ArrayAdapter#<init>(android.content.Context,int,T[]), C:android.widget.ArrayAdapter#<init>(android.content.Context,int,int,T[]), C:android.widget.ArrayAdapter#<init>(android.content.Context,int,java.util.List<T>), C:android.widget.ArrayAdapter#<init>(android.content.Context,int,int,java.util.List<T>)
#[no_mangle]
pub unsafe extern "C" fn native_array_adapter_sdk_from_items(
    context: &ConstructorContext,
    layout: u32,
    text_view_id: i32,
    items: Option<&Reference>,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let context = unsafe { constructor_context::arguments(context)? };
        let source = items.map(source).transpose()?.cloned();
        let adapter = unsafe {
            ArrayAdapter::new(context.context, layout, text_view_id, source, false, None)?
        };
        unsafe { output.write(adapter_reference(adapter)) };
        Ok(())
    })())
}
