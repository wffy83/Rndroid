// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The sole allocation/reference/serialization boundary for Framework PersistableBundle.
// All exported pointers below borrow this owner's live handles, and Parcel calls borrow
// their caller's cursor exclusively until return. Retain/release never move the allocation.
#![allow(missing_docs, clippy::missing_safety_doc)]
#[cfg(native_framework_libcore)]
use crate::native_persistable_bundle_abi;
use super::{PersistableBundle, State, Value};
use binder::{binder_impl::BorrowedParcel, StatusCode};
use native_persistable_bundle_abi as abi;
use std::{ffi::c_void, mem::ManuallyDrop, sync::{Arc, Mutex}};

/// Original inherited getString API on this SAME PersistableBundle, without Parcel conversion.
/// # Safety
/// value is a live owner handle and all text/sink inputs are borrowed for this call.
// API: M:android.os.BaseBundle#getString(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_pb_sdk_get_string_default(value: *const c_void,
    key: abi::Text, default: abi::Text, output: *mut c_void,
    receive: abi::TextReceiver) -> *mut c_void {
    match borrowed(value).get_string(key.read(), default.read()) {
        Ok(value) => {
            receive(output, value.as_deref().map(abi::Text::new).unwrap_or_else(abi::Text::null));
            std::ptr::null_mut()
        },
        Err(original) => original.into_owned_handle(),
    }
}

fn owned(value: PersistableBundle) -> *const c_void { Arc::into_raw(value.0).cast() }
unsafe fn borrowed(value: *const c_void) -> ManuallyDrop<PersistableBundle> {
    ManuallyDrop::new(PersistableBundle(Arc::from_raw(value.cast::<Mutex<State>>())))
}
#[no_mangle]
pub extern "C" fn native_pb_new() -> *const c_void { owned(PersistableBundle::new()) }
#[no_mangle]
pub unsafe extern "C" fn native_pb_retain(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<Mutex<State>>());
}
#[no_mangle]
pub unsafe extern "C" fn native_pb_release(value: *const c_void) {
    drop(Arc::from_raw(value.cast::<Mutex<State>>()));
}
#[no_mangle]
pub unsafe extern "C" fn native_pb_copy(value: *const c_void, deep: bool,
    output: *mut *const c_void) -> *mut c_void {
    *output = std::ptr::null();
    let value = borrowed(value);
    match if deep { value.deep_copy() } else { value.shallow_copy() } {
        Ok(value) => { *output = owned(value); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_pb_len(value: *const c_void, output: *mut usize) -> *mut c_void {
    match borrowed(value).len() {
        Ok(value) => { *output = value; std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_pb_put(value: *const c_void, key: abi::Text, item: abi::Value) -> *mut c_void {
    let item = match item.tag {
        -1 => Value::Null, 0 => Value::String(item.text.read().unwrap().to_owned()),
        1 => Value::Integer(item.bits as i32), 6 => Value::Long(item.bits),
        8 => Value::Double(f64::from_bits(item.bits as u64)), 9 => Value::Boolean(item.bits != 0),
        25 => Value::Bundle((*borrowed(item.bundle)).clone()),
        _ => unreachable!("private PersistableBundle ABI value"),
    };
    borrowed(value).put(key.read(), item).err()
        .map_or(std::ptr::null_mut(), native_handler_runtime::CallbackFailure::into_owned_handle)
}
unsafe fn emit(context: *mut c_void, receive: abi::ValueReceiver, key: Option<&str>, value: Option<Value>) {
    let mut view = abi::Value { tag: -2, bits: 0, text: abi::Text::null(), bundle: std::ptr::null() };
    match &value {
        None => {}, Some(Value::Null) => view.tag = -1,
        Some(Value::String(text)) => { view.tag = 0; view.text = abi::Text::new(text); },
        Some(Value::Integer(number)) => { view.tag = 1; view.bits = i64::from(*number); },
        Some(Value::Long(number)) => { view.tag = 6; view.bits = *number; },
        Some(Value::Double(number)) => { view.tag = 8; view.bits = number.to_bits() as i64; },
        Some(Value::Boolean(number)) => { view.tag = 9; view.bits = i64::from(*number); },
        Some(Value::Bundle(bundle)) => { view.tag = 25; view.bundle = Arc::as_ptr(&bundle.0).cast(); },
    }
    receive(context, key.map(abi::Text::new).unwrap_or_else(abi::Text::null), view);
}
#[no_mangle]
pub unsafe extern "C" fn native_pb_get(value: *const c_void, key: abi::Text,
    context: *mut c_void, receive: abi::ValueReceiver) -> *mut c_void {
    match borrowed(value).get(key.read()) {
        Ok(value) => { emit(context, receive, key.read(), value); std::ptr::null_mut() },
        Err(original) => original.into_owned_handle(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_pb_entries(value: *const c_void, context: *mut c_void,
    receive: abi::ValueReceiver) -> *mut c_void {
    // No owner mutex is held during foreign callbacks or retain/release re-entry.
    match borrowed(value).entries() {
        Ok(entries) => {
            for (key, item) in entries { emit(context, receive, key.as_deref(), Some(item)); }
            std::ptr::null_mut()
        },
        Err(original) => original.into_owned_handle(),
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_pb_read(parcel: *const c_void, output: *mut *const c_void) -> i32 {
    *output = std::ptr::null();
    let Some(parcel) = BorrowedParcel::from_raw(parcel.cast_mut().cast()) else {
        return StatusCode::BAD_VALUE as i32;
    };
    match PersistableBundle::read_nullable(&parcel) {
        Ok(value) => { *output = value.map(owned).unwrap_or(std::ptr::null()); 0 },
        Err(error) => error as i32,
    }
}
#[no_mangle]
pub unsafe extern "C" fn native_pb_write(value: *const c_void, parcel: *mut c_void) -> i32 {
    let Some(mut parcel) = BorrowedParcel::from_raw(parcel.cast()) else {
        return StatusCode::BAD_VALUE as i32;
    };
    let value = (!value.is_null()).then(|| borrowed(value));
    PersistableBundle::write_nullable(&mut parcel, value.as_deref())
        .map(|()| 0).unwrap_or_else(|error| error as i32)
}
