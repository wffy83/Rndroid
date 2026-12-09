// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/SparseLongArray.java
//   Copyright (C) 2011 The Android Open Source Project

//! Original android.util.SparseLongArray's primitive arrays. This is a
//! distinct original class, not SparseArray/DELETED or an APP tree substitute.
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex},
};
type Result<T> = std::result::Result<T, CallbackFailure>;
struct Object(Mutex<super::SparseLongArray>);
// API: C:android.util.SparseLongArray#<init>()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Object>());
}
// API: C:android.util.SparseLongArray#<init>()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Object>()));
}
unsafe fn original<'a>(input: *const Reference) -> Result<&'a Object> {
    let value = input
        .as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity())
    {
        return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "SparseLongArray has another allocating API issuer",
        )));
    }
    Ok(&*value.as_ptr().cast::<Object>())
}
fn finish(result: Result<()>) -> *mut c_void {
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original empty constructor; zero capacity has no primitive array allocation.
/// # Safety
/// The successful owned output slot is uninitialized and writable.
// API: C:android.util.SparseLongArray#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_sparse_long_array_sdk_new(output: *mut Reference) -> *mut c_void {
    let array = Arc::new(Object(Mutex::new(super::SparseLongArray::new())));
    output.write(unsafe { Reference::from_class_parts(
        Arc::into_raw(array).cast(),
        retain,
        release, REFERENCE_CLASS.identity()) });
    std::ptr::null_mut()
}
/// Original signed-key replacement/insertion on this same primitive container.
/// # Safety
/// The canonical receiver remains retained through return.
// API: M:android.util.SparseLongArray#put(int,long)
#[no_mangle]
pub unsafe extern "C" fn native_sparse_long_array_sdk_put(
    input: *const Reference,
    key: i32,
    value: i64,
) -> *mut c_void {
    finish((|| {
        original(input)?
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .put(key, value)
    })())
}
/// Original clear only changes mSize; both backing arrays/capacity stay intact.
/// # Safety
/// The canonical receiver remains retained through return.
// API: M:android.util.SparseLongArray#clear()
#[no_mangle]
pub unsafe extern "C" fn native_sparse_long_array_sdk_clear(
    input: *const Reference,
) -> *mut c_void {
    finish((|| {
        original(input)?
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        Ok(())
    })())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
