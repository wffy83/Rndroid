// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/ArrayMap.java
// Copyright (C) 2013 The Android Open Source Project

//! Original ArrayMap API owner; typed data is transported without an Object base.
//!
//! Native entrypoints require this owner's actual map Reference and canonical
//! same-K/V inputs/plans. Callers keep the complete data/MAIN source live, use
//! writable outputs and synchronous non-unwinding callbacks, and consume each
//! returned non-null owned failure exactly once. Nullable results are delivered
//! only after the original method completes and remain loaned through RETURN.
#![deny(warnings)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_array_map_sdk_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_internal_util_primitives;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;

mod collection_owner;
mod deep;
mod diagnostic;
mod element;
mod operations;
mod owner_map;
mod raw_map;
mod storage;
mod typed_views;
/// Same-product typed map and live collection APIs over the shared owner.
pub mod original {
    pub use super::owner_map::{ArrayMap, Map, MapLookup};
    pub use super::typed_views::{
        Array, ArrayIterator, Entries, Entry, EntryCursor, EntrySet, EntrySetSource, KeySet,
        MapIterator, Values,
    };
    /// Original owned failure propagated by the map and its actual callbacks.
    pub type Result<T> = std::result::Result<T, native_handler_runtime::CallbackFailure>;
}
use element::{check, reference, Element, Result};
use native_application_abi::Reference;
use native_array_map_data_abi::{Input, KeyPlan, Receive};
use native_handler_runtime::CallbackFailure;
use raw_map::RawMap;
use std::{ffi::c_void, sync::Arc};

unsafe fn map(owner: *const Reference) -> Result<Arc<RawMap>> {
    let owner = owner
        .as_ref()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let data = owner.as_ptr().cast::<RawMap>();
    Arc::increment_strong_count(data);
    Ok(Arc::from_raw(data))
}
unsafe fn input(value: *const Input<'_>) -> Option<Element> {
    value.as_ref().map(|value| Element::input(value))
}
fn complete(result: Result<()>) -> *mut c_void {
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe fn output(
    result: Result<Option<Element>>,
    context: *mut c_void,
    receive: Receive,
) -> *mut c_void {
    complete(result.and_then(|value| match value {
        Some(value) => value.borrow(|value| check(receive(context, value))),
        None => check(receive(context, std::ptr::null())),
    }))
}
// API: C:android.util.ArrayMap#<init>(int)
#[no_mangle]
/// Constructs the actual capacity map and transfers its owning Reference.
pub unsafe extern "C" fn native_array_map_sdk_new(
    capacity: i32,
    key: KeyPlan,
    output: *mut Reference,
) -> *mut c_void {
    complete(RawMap::new(capacity, key).map(|map| output.write(reference(map))))
}
// API: M:android.util.ArrayMap#size()
#[no_mangle]
/// Reads the actual map size into the caller’s output.
pub unsafe extern "C" fn native_array_map_sdk_size(
    owner: *const Reference,
    output: *mut i32,
) -> *mut c_void {
    complete(map(owner).map(|map| output.write(map.size())))
}
// API: M:android.util.ArrayMap#clear()
#[no_mangle]
/// Clears the actual map before returning its original completion.
pub unsafe extern "C" fn native_array_map_sdk_clear(owner: *const Reference) -> *mut c_void {
    complete(map(owner).and_then(|map| map.clear()))
}
// API: M:android.util.ArrayMap#ensureCapacity(int)
#[no_mangle]
/// Ensures the original backing capacity without changing live entries.
pub unsafe extern "C" fn native_array_map_sdk_ensure_capacity(
    owner: *const Reference,
    minimum: i32,
) -> *mut c_void {
    complete(map(owner).and_then(|map| map.ensure_capacity(minimum)))
}
// API: M:android.util.ArrayMap#get(Object)
#[no_mangle]
/// Completes the live get before delivering its nullable actual value.
pub unsafe extern "C" fn native_array_map_sdk_get_object(
    owner: *const Reference,
    key: *const Input<'_>,
    context: *mut c_void,
    receive: Receive,
) -> *mut c_void {
    output(
        map(owner).and_then(|map| map.get(input(key).as_ref())),
        context,
        receive,
    )
}
// API: M:android.util.ArrayMap#put(K,V)
#[no_mangle]
/// Stores the same inputs before delivering the previous nullable value.
pub unsafe extern "C" fn native_array_map_sdk_put_object(
    owner: *const Reference,
    key: *const Input<'_>,
    value: *const Input<'_>,
    context: *mut c_void,
    receive: Receive,
) -> *mut c_void {
    output(
        map(owner).and_then(|map| {
            let key = input(key);
            let value = input(value);
            map.put(key, value)
        }),
        context,
        receive,
    )
}
// API: M:android.util.ArrayMap#containsKey(Object)
#[no_mangle]
/// Tests the actual nullable key using its original hash and equality.
pub unsafe extern "C" fn native_array_map_sdk_contains_key_object(
    owner: *const Reference,
    key: *const Input<'_>,
    output: *mut bool,
) -> *mut c_void {
    complete(map(owner).and_then(|map| {
        output.write(map.contains_key(input(key).as_ref())?);
        Ok(())
    }))
}
// API: M:android.util.ArrayMap#remove(Object)
#[no_mangle]
/// Removes the actual nullable key and delivers the displaced value.
pub unsafe extern "C" fn native_array_map_sdk_remove_object(
    owner: *const Reference,
    key: *const Input<'_>,
    context: *mut c_void,
    receive: Receive,
) -> *mut c_void {
    output(
        map(owner).and_then(|map| map.remove(input(key).as_ref())),
        context,
        receive,
    )
}
// API: M:android.util.ArrayMap#removeAt(int)
#[no_mangle]
/// Removes the indexed entry and delivers its displaced actual value.
pub unsafe extern "C" fn native_array_map_sdk_remove_at(
    owner: *const Reference,
    index: i32,
    context: *mut c_void,
    receive: Receive,
) -> *mut c_void {
    output(
        map(owner).and_then(|map| map.remove_at(index)),
        context,
        receive,
    )
}
// API: M:android.util.ArrayMap#valueAt(int)
#[no_mangle]
/// Delivers the actual nullable value from the current indexed slot.
pub unsafe extern "C" fn native_array_map_sdk_value_at(
    owner: *const Reference,
    index: i32,
    context: *mut c_void,
    receive: Receive,
) -> *mut c_void {
    output(
        map(owner).and_then(|map| map.value_at(index)),
        context,
        receive,
    )
}
// API: M:android.util.ArrayMap#keyAt(int)
#[no_mangle]
/// Delivers the actual nullable key from the current indexed slot.
pub unsafe extern "C" fn native_array_map_sdk_key_at_object(
    owner: *const Reference,
    index: i32,
    context: *mut c_void,
    receive: Receive,
) -> *mut c_void {
    output(
        map(owner).and_then(|map| map.key_at(index)),
        context,
        receive,
    )
}
// API: M:java.util.Map#keySet(), M:java.util.Collection#toArray()
#[no_mangle]
/// Allocates the actual Native result before copying each live key into it.
pub unsafe extern "C" fn native_array_map_sdk_key_set_to_array(
    owner: *const Reference,
    context: *mut c_void,
    begin: unsafe extern "C" fn(*mut c_void, usize) -> *mut c_void,
    receive: Receive,
) -> *mut c_void {
    use crate::native_map_collections::TypedArray;
    // This result array is the SDK's actual destination, allocated at the
    // original toArray allocation point. No full erased array is copied first.
    #[derive(Clone)]
    struct Destination {
        context: *mut c_void,
        begin: unsafe extern "C" fn(*mut c_void, usize) -> *mut c_void,
        receive: Receive,
        length: i32,
    }
    impl TypedArray<collection_owner::Member> for Destination {
        fn len(&self) -> i32 {
            self.length
        }
        fn new_same_component(&self, length: i32) -> Result<Self> {
            unsafe {
                check((self.begin)(self.context, length as usize))?;
            }
            Ok(Self {
                length,
                ..self.clone()
            })
        }
        fn store(&self, _index: i32, value: Option<collection_owner::Member>) -> Result<()> {
            // toArrayHelper emits each live slot in index order; the complete
            // member/MAIN loan stays held through this synchronous store.
            match value {
                Some(value) => value
                    .value
                    .borrow(|value| unsafe { check((self.receive)(self.context, value)) }),
                None => unsafe { check((self.receive)(self.context, std::ptr::null())) },
            }
        }
    }
    complete((|| {
        let map = map(owner)?;
        let helper = collection_owner::ViewOwner::for_map(&map);
        helper.key_set()?.to_array_with(|length| {
            check(begin(context, length as usize))?;
            Ok(Destination {
                context,
                begin,
                receive,
                length,
            })
        })?;
        Ok(())
    })())
}
// API: M:android.util.ArrayMap#putAll(android.util.ArrayMap<?extendsK,?extendsV>)
#[no_mangle]
/// Runs the original ArrayMap overload on two same-domain owning maps.
pub unsafe extern "C" fn native_array_map_sdk_put_all(
    owner: *const Reference,
    source: *const Reference,
) -> *mut c_void {
    complete((|| {
        let receiver = map(owner)?;
        let source = source.as_ref().map(|source| map(source)).transpose()?;
        receiver.put_all_array(source.as_deref())
    })())
}
// API: M:android.util.ArrayMap#putAll(java.util.Map<?extendsK,?extendsV>)
#[no_mangle]
/// Runs the original Map overload with its live entry and getter order.
pub unsafe extern "C" fn native_array_map_sdk_put_all_map(
    owner: *const Reference,
    source: *const Reference,
) -> *mut c_void {
    complete((|| {
        let receiver = map(owner)?;
        let size = receiver.size();
        let source=source.as_ref().ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to invoke interface method 'int java.util.Map.size()' on a null object reference".encode_utf16().collect::<Vec<_>>())))?;
        let source = map(source)?;
        let total = size.wrapping_add(source.size());
        // The original entrySet/iterator are constructed AFTER ensureCapacity.
        struct Source<'a> {
            map: &'a Arc<RawMap>,
        }
        impl crate::native_map_collections::BorrowedEntries<collection_owner::Member> for Source<'_> {
            fn with_iterator(
                &self,
                receive: &mut dyn FnMut(
                    &dyn crate::native_map_collections::BorrowedEntryCursor<collection_owner::Member>,
                ) -> Result<bool>,
            ) -> Result<bool> {
                let helper = collection_owner::ViewOwner::for_map(self.map);
                crate::native_map_collections::BorrowedEntries::with_iterator(
                    &helper.entry_set()?,
                    receive,
                )
            }
        }
        receiver.put_all_entries(total, &Source { map: &source })
    })())
}
fn with_nullable<R>(
    value: Option<&Element>,
    receive: impl FnOnce(*const native_array_map_data_abi::Borrowed<'_>) -> Result<R>,
) -> Result<R> {
    match value {
        Some(value) => value.borrow(|value| receive(value)),
        None => receive(std::ptr::null()),
    }
}
// API: M:java.util.Map#forEach(java.util.function.BiConsumer<?superK,?superV>)
#[no_mangle]
/// Runs the original live iteration and propagates the action’s same failure.
pub unsafe extern "C" fn native_array_map_sdk_for_each(
    owner: *const Reference,
    context: *mut c_void,
    action: Option<native_array_map_data_abi::Action>,
) -> *mut c_void {
    complete((|| {
        let map = map(owner)?;
        match action {
            None => map.for_each(None),
            Some(action) => map.for_each(Some(&mut |key, value| {
                with_nullable(key.as_ref(), |key| {
                    with_nullable(value.as_ref(), |value| check(action(context, key, value)))
                })
            })),
        }
    })())
}
// API: M:java.lang.Object#equals(Object)
#[no_mangle]
/// Runs original equality against the supplied positive same-domain Map view.
pub unsafe extern "C" fn native_array_map_sdk_equals(
    owner: *const Reference,
    source: *const native_array_map_data_abi::MapRead<'_>,
    compare: native_array_map_data_abi::EqualsPlan,
    out: *mut bool,
) -> *mut c_void {
    struct Lookup<'a>(&'a native_array_map_data_abi::MapRead<'a>);
    impl raw_map::Lookup for Lookup<'_> {
        fn same_map(&self, map: &RawMap) -> bool {
            unsafe {
                self.0
                    .array_map_owner()
                    .is_some_and(|owner| owner.as_ptr() == (map as *const RawMap).cast())
            }
        }
        fn size(&self) -> Result<i32> {
            let mut output = 0;
            unsafe {
                check(self.0.size(&mut output))?;
            }
            Ok(output)
        }
        fn contains(&self, key: Option<&Element>) -> Result<bool> {
            let call = |input: *const Input<'_>| {
                let mut output = false;
                unsafe {
                    check(self.0.contains(input, &mut output))?;
                }
                Ok(output)
            };
            match key {
                Some(key) => key.with_input(|key| call(key)),
                None => call(std::ptr::null()),
            }
        }
        fn get(
            &self,
            key: Option<&Element>,
            compare: &mut dyn FnMut(
                Option<&native_array_map_data_abi::Borrowed<'_>>,
            ) -> Result<bool>,
        ) -> Result<bool> {
            struct Output<'a> {
                compare: &'a mut dyn FnMut(
                    Option<&native_array_map_data_abi::Borrowed<'_>>,
                ) -> Result<bool>,
                value: Option<bool>,
            }
            // API: M:java.lang.Object#equals(Object)
            unsafe extern "C" fn receive(
                context: *mut c_void,
                value: *const native_array_map_data_abi::Borrowed<'_>,
            ) -> *mut c_void {
                let output = &mut *context.cast::<Output<'_>>();
                assert!(
                    output.value.is_none(),
                    "actual Map.get delivers exactly one nullable result"
                );
                match (output.compare)(value.as_ref()) {
                    Ok(value) => {
                        output.value = Some(value);
                        std::ptr::null_mut()
                    }
                    Err(error) => error.into_owned_handle(),
                }
            }
            let mut output = Output {
                compare,
                value: None,
            };
            let mut call = |input: *const Input<'_>| unsafe {
                check(
                    self.0
                        .get(input, (&mut output as *mut Output<'_>).cast(), receive),
                )
            };
            match key {
                Some(key) => key.with_input(|key| call(key))?,
                None => call(std::ptr::null())?,
            }
            Ok(output
                .value
                .expect("actual Map.get completes one nullable result"))
        }
    }
    complete((|| {
        let receiver = map(owner)?;
        let source = source.as_ref().map(Lookup);
        out.write(receiver.equals(
            source.as_ref().map(|source| source as &dyn raw_map::Lookup),
            compare,
        )?);
        Ok(())
    })())
}
// API: M:java.lang.Object#hashCode()
#[no_mangle]
/// Computes the original sum of the requested actual entry hashes.
pub unsafe extern "C" fn native_array_map_sdk_hash_code(
    owner: *const Reference,
    plan: native_array_map_data_abi::HashPlan,
    out: *mut i32,
) -> *mut c_void {
    complete(map(owner).and_then(|map| {
        out.write(map.hash_code(plan)?);
        Ok(())
    }))
}
// API: M:java.lang.Object#toString()
#[no_mangle]
/// Formats the live map through the supplied actual key/value text operations.
pub unsafe extern "C" fn native_array_map_sdk_to_string(
    owner: *const Reference,
    key: native_array_map_data_abi::TextPlan,
    value: native_array_map_data_abi::TextPlan,
    context: *mut c_void,
    receive: native_array_map_data_abi::TextReceive,
) -> *mut c_void {
    complete(map(owner).and_then(|map| {
        let text = map.to_string(key, value)?;
        check(receive(context, text.as_ptr(), text.len(), true))
    }))
}
// API: M:android.util.ArrayMap#setValueAt(int,V)
#[no_mangle]
/// Replaces an indexed value before delivering the displaced actual value.
pub unsafe extern "C" fn native_array_map_sdk_set_value_at(
    owner: *const Reference,
    index: i32,
    value: *const Input<'_>,
    context: *mut c_void,
    receive: Receive,
) -> *mut c_void {
    output(
        map(owner).and_then(|map| map.set_value_at(index, input(value))),
        context,
        receive,
    )
}
unsafe fn units<'a>(data: *const u16, length: usize) -> &'a [u16] {
    if length == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(data, length)
    }
}
// API: M:android.util.ArrayMap#get(Object)
#[no_mangle]
/// Queries a UTF16-key map by borrowed text without creating another key.
pub unsafe extern "C" fn native_array_map_sdk_get_string(
    owner: *const Reference,
    data: *const u16,
    length: usize,
    context: *mut c_void,
    receive: Receive,
) -> *mut c_void {
    output(
        map(owner).and_then(|map| {
            let index = map.string_index(units(data, length))?;
            if index < 0 {
                Ok(None)
            } else {
                map.value_at(index)
            }
        }),
        context,
        receive,
    )
}
// API: M:android.util.ArrayMap#remove(Object)
#[no_mangle]
/// Removes a UTF16 key by content and delivers its previous actual value.
pub unsafe extern "C" fn native_array_map_sdk_remove_string(
    owner: *const Reference,
    data: *const u16,
    length: usize,
    context: *mut c_void,
    receive: Receive,
) -> *mut c_void {
    output(
        map(owner).and_then(|map| {
            let index = map.string_index(units(data, length))?;
            if index < 0 {
                Ok(None)
            } else {
                map.remove_at(index)
            }
        }),
        context,
        receive,
    )
}

// Same complete public API contracts on each actual declaration/definition.
const _: native_array_map_data_abi::api::New = native_array_map_sdk_new;
const _: native_array_map_data_abi::api::Size = native_array_map_sdk_size;
const _: native_array_map_data_abi::api::Clear = native_array_map_sdk_clear;
const _: native_array_map_data_abi::api::Ensure = native_array_map_sdk_ensure_capacity;
const _: native_array_map_data_abi::api::Get = native_array_map_sdk_get_object;
const _: native_array_map_data_abi::api::Get = native_array_map_sdk_remove_object;
const _: native_array_map_data_abi::api::Put = native_array_map_sdk_put_object;
const _: native_array_map_data_abi::api::Contains = native_array_map_sdk_contains_key_object;
const _: native_array_map_data_abi::api::At = native_array_map_sdk_key_at_object;
const _: native_array_map_data_abi::api::At = native_array_map_sdk_value_at;
const _: native_array_map_data_abi::api::At = native_array_map_sdk_remove_at;
const _: native_array_map_data_abi::api::SetValue = native_array_map_sdk_set_value_at;
const _: native_array_map_data_abi::api::StringGet = native_array_map_sdk_get_string;
const _: native_array_map_data_abi::api::StringGet = native_array_map_sdk_remove_string;
const _: native_array_map_data_abi::api::PutAll = native_array_map_sdk_put_all;
const _: native_array_map_data_abi::api::PutAll = native_array_map_sdk_put_all_map;
const _: native_array_map_data_abi::api::Equals = native_array_map_sdk_equals;
const _: native_array_map_data_abi::api::Hash = native_array_map_sdk_hash_code;
const _: native_array_map_data_abi::api::Text = native_array_map_sdk_to_string;
const _: native_array_map_data_abi::api::ForEach = native_array_map_sdk_for_each;
const _: native_array_map_data_abi::api::ToArray = native_array_map_sdk_key_set_to_array;
