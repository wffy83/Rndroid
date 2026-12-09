// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/LongSparseArray.java
//   Copyright (C) 2009 The Android Open Source Project

//! LongSparseArray SDK lowering uses the complete original Framework array owner.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex},
};
/// object / member / same resident canonical object / last stored or returned value hold.
struct Value {
    object: SharedReference,
}
/// fields / member / this original long-key array and nullable resident objects / owner end.
struct LongSparseArray(Mutex<crate::native_sparse_array::LongSparseArray<Arc<Value>>>);
// API: C:android.util.LongSparseArray#<init>()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<LongSparseArray>());
}
// API: C:android.util.LongSparseArray#<init>()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<LongSparseArray>()));
}
unsafe fn original<'a>(value: *const Reference) -> Result<&'a LongSparseArray, CallbackFailure> {
    let value = value
        .as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity())
    {
        return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "original Frame LongSparseArray issuer required",
        )));
    }
    Ok(&*value.as_ptr().cast::<LongSparseArray>())
}
type Receive = unsafe extern "C" fn(*mut c_void, *const Reference);
/// # Safety
/// Writable owned output. All arrays are allocated before the object escapes.
// API: C:android.util.LongSparseArray#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_long_sparse_array_sdk_new(output: *mut Reference) -> *mut c_void {
    match crate::native_sparse_array::LongSparseArray::new() {
        Ok(fields) => {
            let value = Arc::new(LongSparseArray(Mutex::new(fields)));
            output.write(unsafe { Reference::from_class_parts(
                Arc::into_raw(value).cast(),
                retain,
                release, REFERENCE_CLASS.identity()) });
            std::ptr::null_mut()
        }
        Err(error) => error.into_owned_handle(),
    }
}
/// # Safety
/// Canonical receiver, resident actual object/code and same declaring field
/// source remain live through the API and all foreign release RETURN.
// API: M:android.util.LongSparseArray#put(long,E)
#[no_mangle]
pub unsafe extern "C" fn native_long_sparse_array_sdk_put(
    value: *const Reference,
    key: i64,
    object: *const Reference,
) -> *mut c_void {
    let result = (|| {
        let value = original(value)?;
        let incoming = object.as_ref().map(|object| {
            Arc::new(Value {
                object: SharedReference::from_owned(object.clone()),
            })
        });
        let result = {
            value
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .put_nullable(key, incoming.clone())
        };
        // Allocation failure/Throwable and final foreign release are outside storage.
        let retired = result?;
        drop(retired);
        drop(incoming);
        Ok(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// # Safety
/// Retained original receiver; receive only clones canonical Object/code loans.
// API: M:android.util.LongSparseArray#get(long)
#[no_mangle]
pub unsafe extern "C" fn native_long_sparse_array_sdk_get(
    value: *const Reference,
    key: i64,
    context: *mut c_void,
    receive: Receive,
) -> *mut c_void {
    let result = (|| {
        let value = original(value)?;
        let object = {
            let fields = value
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.get(key)?
        };
        receive(
            context,
            object
                .as_ref()
                .map_or(std::ptr::null(), |value| value.object.as_reference()),
        );
        Ok(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
