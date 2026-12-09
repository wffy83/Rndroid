// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/SparseIntArray.java
//   Copyright (C) 2006 The Android Open Source Project

use super::*;
#[path="append_owner.rs"] mod append;
use native_application_abi::Reference;
use std::{ffi::c_void, sync::{Arc, Mutex}};
type Object = Mutex<SparseIntArray>;
// API: C:android.util.SparseIntArray#<init>()
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Object>()); }
// API: C:android.util.SparseIntArray#<init>()
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Object>())); }
unsafe fn object(value: *const Reference) -> Result<Arc<Object>, CallbackFailure> {
    let value = value.as_ref().filter(|value| value.has_class(REFERENCE_CLASS.identity()))
        .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "same Framework SparseIntArray object required")))?;
    Arc::increment_strong_count(value.as_ptr().cast::<Object>()); Ok(Arc::from_raw(value.as_ptr().cast::<Object>()))
}
fn finish(value: Result<(), CallbackFailure>) -> *mut c_void { value.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle) }
/// # Safety
/// Writable owned object output from this constructor.
// API: C:android.util.SparseIntArray#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_sparse_int_array_sdk_new(output: *mut Reference) -> *mut c_void {
    finish(SparseIntArray::try_new().map(|value|output.write(unsafe { Reference::from_class_parts(
        Arc::into_raw(Arc::new(Mutex::new(value))).cast(),retain,release, REFERENCE_CLASS.identity()) })))
}
/// # Safety
/// Same original object and writable primitive output.
// API: M:android.util.SparseIntArray#get(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_sparse_int_array_sdk_get(value: *const Reference, key: i32, missing: i32, output: *mut i32) -> *mut c_void {
    finish((|| { let object = object(value)?; let result = object.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get(key, missing);
        output.write(result); Ok(()) })())
}
/// # Safety
/// Same serialized original SparseIntArray.
// API: M:android.util.SparseIntArray#put(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_sparse_int_array_sdk_put(value: *const Reference, key: i32, incoming: i32) -> *mut c_void {
    finish((|| { let object = object(value)?; let result = object.lock().unwrap_or_else(std::sync::PoisonError::into_inner).put(key, incoming); result })())
}
/// # Safety
/// Same original object and writable primitive output.
// API: M:android.util.SparseIntArray#size()
#[no_mangle]
pub unsafe extern "C" fn native_sparse_int_array_sdk_size(value: *const Reference, output: *mut i32) -> *mut c_void {
    finish((|| { let object = object(value)?; output.write(object.lock().unwrap_or_else(std::sync::PoisonError::into_inner).size()); Ok(()) })())
}
/// # Safety
/// Same original object and writable primitive output on success only.
// API: M:android.util.SparseIntArray#keyAt(int)
#[no_mangle]
pub unsafe extern "C" fn native_sparse_int_array_sdk_key_at(value: *const Reference, index: i32, output: *mut i32) -> *mut c_void {
    finish((|| { let object = object(value)?; let result = object.lock().unwrap_or_else(std::sync::PoisonError::into_inner).key_at(index)?;
        output.write(result); Ok(()) })())
}
/// # Safety
/// Same serialized original object; backing arrays are retained.
// API: M:android.util.SparseIntArray#clear()
#[no_mangle]
pub unsafe extern "C" fn native_sparse_int_array_sdk_clear(value: *const Reference) -> *mut c_void {
    finish((|| { object(value)?.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clear(); Ok(()) })())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
