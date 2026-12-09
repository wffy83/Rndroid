// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/ArraySet.java
// Copyright (C) 2013 The Android Open Source Project

//! Actual nullable String ArraySet API. Collection construction reads the live
//! source in size/capacity/iterator order; copied_strings remains a toArray view.
use native_application_abi::Reference;
use native_array_set_sdk::{StringCollection, StringIterator, StringReceive};
use native_handler_runtime::CallbackFailure;
use crate::native_map_collections::{ArrayIterator, Cursor};
use std::{ffi::c_void, sync::Arc};

/// values / member / same immutable nullable String buffers in original physical arrays / removal or owner end.
struct Set {
    values: super::ArraySet<Vec<u16>>,
}
// API: C:android.util.ArraySet#<init>(java.util.Collection<?extendsE>)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Set>());
}
// API: C:android.util.ArraySet#<init>(java.util.Collection<?extendsE>)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Set>()));
}
fn size_of(set: &Set) -> i32 {
    set.values.size()
}
fn read(set: &Set, index: i32, _offset: i32) -> Result<Option<Arc<Vec<u16>>>, CallbackFailure> {
    set.values.value_at_unchecked(index)
}
fn remove_at(set: &Set, index: i32) -> Result<(), CallbackFailure> {
    set.values.remove_at(index).map(drop)
}
/// iterator / external hold / original ArrayIterator and its actual Set / cursor end.
struct StringCursor {
    iterator: ArrayIterator<Arc<Vec<u16>>, Set>,
}
// API: M:android.util.ArraySet#iterator()
unsafe extern "C" fn retain_cursor(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<StringCursor>());
}
// API: M:android.util.ArraySet#iterator()
unsafe extern "C" fn release_cursor(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<StringCursor>()));
}
// API: M:java.util.Collection#size()
unsafe extern "C" fn size(data: *const c_void, output: *mut i32) -> *mut c_void {
    output.write(size_of(&*data.cast::<Set>()));
    std::ptr::null_mut()
}
// API: M:android.util.ArraySet#iterator()
unsafe extern "C" fn open_iterator(
    data: *const c_void,
    output: *mut StringIterator,
) -> *mut c_void {
    Arc::increment_strong_count(data.cast::<Set>());
    let owner = Arc::from_raw(data.cast::<Set>());
    let iterator = ArrayIterator::from_accessors(owner, 0, size_of, read, remove_at);
    let cursor = Arc::new(StringCursor { iterator });
    // Same StringCursor allocation, with its original ArrayIterator callbacks.
    output.write(StringIterator::from_parts(
        unsafe { Reference::from_raw_parts(
            Arc::into_raw(cursor).cast(),
            retain_cursor,
            release_cursor,
        ) },
        has_next, next,
    ));
    std::ptr::null_mut()
}
// API: M:java.util.Iterator#hasNext()
unsafe extern "C" fn has_next(data: *const c_void, output: *mut bool) -> *mut c_void {
    match (&*data.cast::<StringCursor>()).iterator.has_next() {
        Ok(value) => {
            output.write(value);
            std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}
// API: M:java.util.Iterator#next()
unsafe extern "C" fn next(
    data: *const c_void,
    context: *mut c_void,
    receive: StringReceive,
) -> *mut c_void {
    match (&*data.cast::<StringCursor>()).iterator.next() {
        Err(failure) => failure.into_owned_handle(),
        Ok(value) => {
            // The same immutable buffer stays pinned through the receiver's
            // failing return. No Set/iterator data loan crosses this callback.
            receive(
                context,
                value.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                value.as_ref().map_or(0, |v| v.len()),
                value.is_some(),
            )
        }
    }
}
// API: M:java.util.Collection#toArray()
unsafe extern "C" fn copy_strings(
    data: *const c_void,
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> bool,
) -> *mut c_void {
    let result = (|| {
        let values = (*data.cast::<Set>()).values.snapshot()?;
        for value in values {
            if !receive(
                context,
                value.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                value.as_ref().map_or(0, |v| v.len()),
                value.is_some(),
            ) {
                return Err(native_throwable_sdk::out_of_memory_failure());
            }
        }
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original nullable Collection constructor; every successful add precedes the
/// next source iterator call and remains committed if a later source call fails.
/// # Safety
/// Source descriptor and output are constructor-issued synchronous API loans.
// API: C:android.util.ArraySet#<init>(java.util.Collection<?extendsE>)
#[no_mangle]
pub unsafe extern "C" fn native_array_set_sdk_new_string_collection(
    collection: *const StringCollection,
    output: *mut StringCollection,
) -> *mut c_void {
    let result = (|| {
        let set = Arc::new(Set {
            values: super::ArraySet::new(super::units_hash, super::units_equals),
        });
        if let Some(collection) = collection.as_ref() {
            let count = collection.size()?;
            set.values.ensure_capacity(count)?;
            let iterator = collection.iterator()?;
            while iterator.has_next()? {
                set.values.add(iterator.next()?.map(Arc::new))?;
            }
        }
        // All operations below interpret this same Set, retained by the reference.
        output.write(StringCollection::from_parts(
            unsafe { Reference::from_class_parts(
                Arc::into_raw(set).cast(),
                retain,
                release, REFERENCE_CLASS.identity()) },
            copy_strings, size, open_iterator,
        ));
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original add to this same nullable String set.
/// # Safety
/// Canonical set, optional UTF-16 loan and exclusive result remain live through return.
// API: M:android.util.ArraySet#add(E)
#[no_mangle]
pub unsafe extern "C" fn native_array_set_sdk_add_string(
    reference: *const Reference,
    value: *const u16,
    length: usize,
    present: bool,
    output: *mut bool,
) -> *mut c_void {
    let result = (|| {
        let reference = reference
            .as_ref()
            .filter(|value| {
                value.has_class(REFERENCE_CLASS.identity())
            })
            .ok_or_else(|| {
                CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "String ArraySet has another allocating issuer",
                ))
            })?;
        let key = if present {
            let mut units = Vec::new();
            units
                .try_reserve_exact(length)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            if length != 0 {
                units.extend_from_slice(std::slice::from_raw_parts(value, length));
            }
            Some(Arc::new(units))
        } else {
            None
        };
        let changed = (*reference.as_ptr().cast::<Set>()).values.add(key)?;
        output.write(changed);
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
