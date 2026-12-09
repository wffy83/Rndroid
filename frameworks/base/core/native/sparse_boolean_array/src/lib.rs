// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/SparseBooleanArray.java
//   Copyright (C) 2006 The Android Open Source Project

//! Original SparseBooleanArray, including its two separately committed arrays.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex, MutexGuard},
};
mod owner;
pub use owner::SparseBooleanArray;
pub(crate) struct Object {
    fields: Mutex<SparseBooleanArray>,
}
impl Object {
    pub(crate) fn new(fields: SparseBooleanArray) -> Arc<Self> {
        Arc::new(Self { fields: Mutex::new(fields) })
    }

    pub(crate) fn fields(&self) -> MutexGuard<'_, SparseBooleanArray> {
        lock(&self.fields)
    }

    pub(crate) fn sdk_reference(self: &Arc<Self>) -> Reference {
        unsafe {
            Reference::from_class_parts(
                Arc::into_raw(self.clone()).cast(), retain, release, REFERENCE_CLASS.identity(),
            )
        }
    }
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
unsafe fn array<'a>(value: *const Reference) -> Result<&'a Object, CallbackFailure> {
    let value = value
        .as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity())
    {
        return Err(native_throwable_sdk::class_cast_message(None));
    }
    Ok(&*value.as_ptr().cast::<Object>())
}
fn finish(result: Result<(), CallbackFailure>) -> *mut c_void {
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
// API: C:android.util.SparseBooleanArray#<init>()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Object>());
}
// API: C:android.util.SparseBooleanArray#<init>()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Object>()));
}
// API: C:android.util.SparseBooleanArray#<init>()
/// Constructs the original empty array and writes one owned canonical reference.
/// # Safety
/// `out` must point to writable, uninitialized Reference storage.
#[no_mangle]
pub unsafe extern "C" fn native_sparse_boolean_array_sdk_new(out: *mut Reference) -> *mut c_void {
    let value = SparseBooleanArray::with_capacity(0);
    finish(value.map(|fields| out.write(Object::new(fields).sdk_reference())))
}
// API: M:android.util.SparseBooleanArray#size()
/// Reads the original array's logical size.
/// # Safety
/// `value` must borrow a live canonical array and `out` must be writable i32 storage.
#[no_mangle]
pub unsafe extern "C" fn native_sparse_boolean_array_sdk_size(
    value: *const Reference,
    out: *mut i32,
) -> *mut c_void {
    finish((|| {
        out.write(lock(&array(value)?.fields).size());
        Ok(())
    })())
}
// API: M:android.util.SparseBooleanArray#get(int)
/// Reads the original key's value, with the original false default on absence.
/// # Safety
/// `value` must borrow a live canonical array and `out` must be writable bool storage.
#[no_mangle]
pub unsafe extern "C" fn native_sparse_boolean_array_sdk_get(
    value: *const Reference,
    key: i32,
    out: *mut bool,
) -> *mut c_void {
    finish((|| {
        let fields = lock(&array(value)?.fields);
        out.write(fields.get_default(key));
        Ok(())
    })())
}
// API: M:android.util.SparseBooleanArray#valueAt(int)
/// Reads the original value slot under its target-version bounds policy.
/// # Safety
/// `value` must borrow a live canonical array; `out` is writable and read only on success.
#[no_mangle]
pub unsafe extern "C" fn native_sparse_boolean_array_sdk_value_at(
    value: *const Reference,
    index: i32,
    out: *mut bool,
) -> *mut c_void {
    finish((|| {
        let fields = lock(&array(value)?.fields);
        out.write(fields.value_at(index)?);
        Ok(())
    })())
}
// API: M:android.util.SparseBooleanArray#put(int,boolean)
/// Updates the original sorted arrays, preserving their separate allocation prefix.
/// # Safety
/// `value` must borrow a live canonical array for the entire call and failure return.
#[no_mangle]
pub unsafe extern "C" fn native_sparse_boolean_array_sdk_put(
    value: *const Reference,
    key: i32,
    entry: bool,
) -> *mut c_void {
    finish((|| {
        let object = array(value)?;
        let result = lock(&object.fields).put(key, entry);
        result
    })())
}

// API: M:android.util.SparseBooleanArray#indexOfKey(int)
/// Original binary-search index, including the complemented insertion point.
/// # Safety
/// Canonical live array and writable output; original caller serialization.
#[no_mangle]
pub unsafe extern "C" fn native_sparse_boolean_array_sdk_index_of_key(
    value: *const Reference,
    key: i32,
    out: *mut i32,
) -> *mut c_void {
    finish((|| {
        let fields = lock(&array(value)?.fields);
        out.write(fields.index_of_key(key));
        Ok(())
    })())
}
// API: M:android.util.SparseBooleanArray#keyAt(int)
/// Original sorted key slot with the same target-version bounds policy.
/// # Safety
/// Canonical live array and writable output; output is only read on success.
#[no_mangle]
pub unsafe extern "C" fn native_sparse_boolean_array_sdk_key_at(
    value: *const Reference,
    index: i32,
    out: *mut i32,
) -> *mut c_void {
    finish((|| {
        let fields = lock(&array(value)?.fields);
        out.write(fields.key_at(index)?);
        Ok(())
    })())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
