// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/SparseArray.java
// Copyright (C) 2006 The Android Open Source Project

//! SDK boundary for Object-valued SparseArray instances.
use native_application_abi::{LocalFieldValue, Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use crate::native_sparse_array::{SparseArray, SparseValue};
use std::{
    ffi::c_void,
    sync::{Arc, Mutex},
};

/// Shared payloads and retained MAIN field capabilities use their original owners.
enum StoredObject {
    Resident(SharedReference),
    Main(LocalFieldValue),
}

struct ObjectArray {
    values: Mutex<SparseArray<Arc<StoredObject>>>,
}
// API: C:android.util.SparseArray#<init>()
unsafe extern "C" fn retain(value: *const c_void) {
    Arc::increment_strong_count(value.cast::<ObjectArray>());
}
// API: C:android.util.SparseArray#<init>()
unsafe extern "C" fn release(value: *const c_void) {
    drop(Arc::from_raw(value.cast::<ObjectArray>()));
}
unsafe fn owner(value: *const Reference) -> Result<Arc<ObjectArray>, CallbackFailure> {
    let value = value
        .as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if !value.has_class(REFERENCE_CLASS.identity())
    {
        return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "SparseArray API has an unpaired allocating issuer",
        )));
    }
    Arc::increment_strong_count(value.as_ptr().cast::<ObjectArray>());
    Ok(Arc::from_raw(value.as_ptr().cast::<ObjectArray>()))
}
fn result(value: Result<(), CallbackFailure>) -> *mut c_void {
    value
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
impl ObjectArray {
    unsafe fn output_object(
        &self,
        key: i32,
        indexed: bool,
        context: *mut c_void,
        receive: ObjectReceive,
    ) -> Result<(), CallbackFailure> {
        let value = {
            let mut values = self.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if indexed {
                values.erased_value_at(key)?
            } else {
                values.get(key).map_or(SparseValue::Null, SparseValue::Value)
            }
        };
        match value {
            SparseValue::Value(value) => match value.as_ref() {
                StoredObject::Resident(object) => receive(context, object.as_reference(), std::ptr::null()),
                StoredObject::Main(value) => {
                    let mut object = std::ptr::null();
                    let failure = (value.borrow_operation())(value.owner().as_ptr(), &mut object);
                    if !failure.is_null() {
                        return Err(CallbackFailure::from_owned_handle(failure));
                    }
                    // The receiver retains the object and its MAIN source before this loan ends.
                    receive(context, object, value.owner().as_reference());
                }
            },
            SparseValue::Deleted => {
                let object = crate::native_sparse_array::deleted_object_reference();
                receive(context, &object, std::ptr::null());
            }
            SparseValue::Null => receive(context, std::ptr::null(), std::ptr::null()),
        }
        Ok(())
    }
}
type ObjectReceive = unsafe extern "C" fn(*mut c_void, *const Reference, *const Reference);

/// # Safety
/// Output is uninitialized and writable for an owned array reference.
// API: C:android.util.SparseArray#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_sparse_array_sdk_new(output: *mut Reference) -> *mut c_void {
    result((|| {
        let value = Arc::new(ObjectArray {
            values: Mutex::new(SparseArray::new()),
        });
        output.write(unsafe { Reference::from_class_parts(
            Arc::into_raw(value).cast(),
            retain,
            release, REFERENCE_CLASS.identity()) });
        Ok(())
    })())
}
/// # Safety
/// Original same-array Object.put. Selected objects are Send resident APP
/// allocations with no View/Activity backedge. The caller's outer Application
/// covers this operation; MAIN values use their actual LocalFieldValue.
// API: M:android.util.SparseArray#put(int,E)
#[no_mangle]
pub unsafe extern "C" fn native_sparse_array_sdk_put_object(
    value: *const Reference,
    key: i32,
    object: *const Reference,
    local: *const LocalFieldValue,
) -> *mut c_void {
    result((|| {
        let owner = owner(value)?;
        // Foreign retain and eventual retirement never execute in state Mutex.
        let object = if let Some(local) = local.as_ref() {
            crate::native_view::local_field_value::require_owned(local)?;
            Some(Arc::new(StoredObject::Main(local.clone())))
        } else {
            object
                .as_ref()
                .map(|object| Arc::new(StoredObject::Resident(SharedReference::from_owned(object.clone()))))
        };
        let retired = owner.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .put_nullable(key, object.clone())?;
        drop(retired);
        Ok(())
    })())
}
/// # Safety
/// Same serialized original array; synchronous collector cannot unwind and
/// retains both references before this resident result is retired.
// API: M:android.util.SparseArray#get(int), M:android.util.SparseArray#valueAt(int)
#[no_mangle]
pub unsafe extern "C" fn native_sparse_array_sdk_get_object(
    value: *const Reference,
    key: i32,
    indexed: bool,
    context: *mut c_void,
    receive: ObjectReceive,
) -> *mut c_void {
    result(owner(value).and_then(|owner| owner.output_object(key, indexed, context, receive)))
}
/// # Safety
/// Same original serialized array and writable key output, preserving pre-gc bounds.
// API: M:android.util.SparseArray#keyAt(int)
#[no_mangle]
pub unsafe extern "C" fn native_sparse_array_sdk_key_at(
    value: *const Reference,
    index: i32,
    output: *mut i32,
) -> *mut c_void {
    result((|| {
        let owner = owner(value)?;
        let key = owner.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .key_at_compacted(index)?;
        output.write(key);
        Ok(())
    })())
}
/// # Safety
/// Same serialized owner and writable primitive output.
// API: M:android.util.SparseArray#size()
#[no_mangle]
pub unsafe extern "C" fn native_sparse_array_sdk_size(
    value: *const Reference,
    output: *mut i32,
) -> *mut c_void {
    result((|| {
        let owner = owner(value)?;
        let size = owner.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .size_compacted();
        output.write(size as i32);
        Ok(())
    })())
}
/// # Safety
/// Same serialized owner through original values/source retirement.
// API: M:android.util.SparseArray#remove(int)
#[no_mangle]
pub unsafe extern "C" fn native_sparse_array_sdk_remove(
    value: *const Reference,
    key: i32,
) -> *mut c_void {
    result(owner(value).map(|owner| {
        let retired = owner.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .delete(key);
        drop(retired);
    }))
}
/// # Safety
/// Same serialized owner through original values/source retirement.
// API: M:android.util.SparseArray#clear()
#[no_mangle]
pub unsafe extern "C" fn native_sparse_array_sdk_clear(value: *const Reference) -> *mut c_void {
    result(owner(value).and_then(|owner| SparseArray::clear_with(|operation| {
        operation(&mut owner.values.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
    })))
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
