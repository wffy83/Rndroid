// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/ArrayMap.java
// Copyright (C) 2013 The Android Open Source Project

//! Typed Native SDK over the single shared Framework ArrayMap implementation.
use native_application_abi::Reference;
mod format_client;
mod typed_data;
pub use crate::typed_data::{
    BorrowedValue, MapCompare, MapData, MapHash, MapKey, MapText, MapView,
};
use data::{
    Borrowed, EqualsPlan, HashPlan, Input, KeyPlan, MapReadOps, Receive, TextPlan, TextReceive,
};
pub use format_client::{return_display, return_float, return_text};
pub use native_array_map_data_abi as data;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, marker::PhantomData};
type Result<T> = std::result::Result<T, CallbackFailure>;

/// Owning typed handle to the one shared Framework compact map.
/// Clones retain the same table; K/V keep their actual thread constraints.
pub struct ArrayMap<K, V> {
    owner: Reference,
    _types: PhantomData<(K, V, fn(K, V) -> (K, V))>,
}
// The original RawMap uses atomic lifetime operations and serializes its table.
// The map can have multiple aliases, so even transferring one alias requires
// both types to permit concurrent cloning, inspection and release.
unsafe impl<K: Send + Sync, V: Send + Sync> Send for ArrayMap<K, V> {}
unsafe impl<K: Send + Sync, V: Send + Sync> Sync for ArrayMap<K, V> {}

impl<K, V> Clone for ArrayMap<K, V> {
    fn clone(&self) -> Self {
        Self {
            owner: self.owner.clone(),
            _types: PhantomData,
        }
    }
}

fn check(error: *mut c_void) -> Result<()> {
    if error.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}
fn key<K: MapData, R>(
    value: Option<&K>,
    call: impl FnOnce(*const Input<'_>) -> Result<R>,
) -> Result<R> {
    match value {
        Some(value) => value.with_input(|value| call(value)),
        None => call(std::ptr::null()),
    }
}

impl<K: MapKey, V: MapData> ArrayMap<K, V> {
    /// Constructs a fresh ordinary zero-capacity map.
    pub fn new() -> Result<Self> {
        Self::new_with_capacity(0)
    }
    /// Constructs the original capacity map, including its allocation failure.
    pub fn new_with_capacity(capacity: i32) -> Result<Self> {
        let mut owner = std::mem::MaybeUninit::uninit();
        unsafe {
            check(native_array_map_sdk_new(
                capacity,
                K::key_plan(),
                owner.as_mut_ptr(),
            ))?;
        }
        Ok(Self {
            owner: unsafe { owner.assume_init() },
            _types: PhantomData,
        })
    }
    /// # Safety
    /// Issued by this actual ArrayMap owner for precisely this Native K/V.
    /// MAIN type/thread bounds survive; no safe re-labelling constructor exists.
    pub unsafe fn from_owned_reference(owner: Reference) -> Self {
        Self {
            owner,
            _types: PhantomData,
        }
    }
    /// # Safety
    /// Same K/V and actual source through the borrow; raw MAIN References must
    /// never escape/send. Ordinary SDK operations keep this carrier private.
    pub unsafe fn reference(&self) -> &Reference {
        &self.owner
    }
    fn receive<T: MapData>(
        &self,
        operation: impl FnOnce(*mut c_void, Receive) -> *mut c_void,
    ) -> Result<Option<T>> {
        struct Context<V> {
            result: Option<Option<V>>,
            failure: Option<CallbackFailure>,
        }
        // API: M:android.util.ArrayMap#get(Object), M:android.util.ArrayMap#put(K,V)
        unsafe extern "C" fn receive<V: MapData>(
            context: *mut c_void,
            value: *const Borrowed<'_>,
        ) -> *mut c_void {
            let context = &mut *context.cast::<Context<V>>();
            if context.result.is_some() || context.failure.is_some() {
                let failure = CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "Native ArrayMap delivered a repeated result",
                ));
                context.failure = Some(failure.clone());
                return failure.into_owned_handle();
            }
            match value
                .as_ref()
                .map(|value| V::from_borrowed(value))
                .transpose()
            {
                Ok(value) => {
                    context.result = Some(value);
                    std::ptr::null_mut()
                }
                Err(error) => {
                    context.failure = Some(error.clone());
                    error.into_owned_handle()
                }
            }
        }
        let mut context = Context {
            result: None,
            failure: None,
        };
        check(operation(
            (&mut context as *mut Context<T>).cast(),
            receive::<T>,
        ))?;
        if let Some(error) = context.failure {
            return Err(error);
        }
        context.result.ok_or_else(|| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Native ArrayMap omitted its nullable result",
            ))
        })
    }
    /// Returns the current number of entries from the actual owner.
    pub fn size(&self) -> Result<i32> {
        let mut output = 0;
        unsafe {
            check(native_array_map_sdk_size(&self.owner, &mut output))?;
        }
        Ok(output)
    }
    /// Tests the original current size without another owner or cached state.
    pub fn is_empty(&self) -> Result<bool> {
        Ok(self.size()? <= 0)
    }
    /// Clears the actual map and retires displaced members outside data loans.
    pub fn clear(&self) -> Result<()> {
        unsafe { check(native_array_map_sdk_clear(&self.owner)) }
    }
    /// Ensures original backing capacity while retaining the current entries.
    pub fn ensure_capacity(&self, minimum: i32) -> Result<()> {
        unsafe { check(native_array_map_sdk_ensure_capacity(&self.owner, minimum)) }
    }
    /// Looks up a nullable same-domain key and retains its actual nullable value.
    pub fn get(&self, argument: Option<&K>) -> Result<Option<V>> {
        key(argument, |argument| {
            self.receive(|context, receive| unsafe {
                native_array_map_sdk_get_object(&self.owner, argument, context, receive)
            })
        })
    }
    /// Stores the same key/value owners and returns the previous nullable value.
    pub fn put(&self, argument: Option<&K>, value: Option<&V>) -> Result<Option<V>> {
        key(argument, |argument| {
            key(value, |value| {
                self.receive(|context, receive| unsafe {
                    native_array_map_sdk_put_object(&self.owner, argument, value, context, receive)
                })
            })
        })
    }
    /// Uses the declaring key's actual hash and receiver-directed equality.
    pub fn contains_key(&self, argument: Option<&K>) -> Result<bool> {
        key(argument, |argument| {
            let mut output = false;
            unsafe {
                check(native_array_map_sdk_contains_key_object(
                    &self.owner,
                    argument,
                    &mut output,
                ))?;
            }
            Ok(output)
        })
    }
    /// Removes the matching nullable key and returns its previous actual value.
    pub fn remove(&self, argument: Option<&K>) -> Result<Option<V>> {
        key(argument, |argument| {
            self.receive(|context, receive| unsafe {
                native_array_map_sdk_remove_object(&self.owner, argument, context, receive)
            })
        })
    }
    /// Removes an indexed entry with the original bounds and shrink behavior.
    pub fn remove_at(&self, index: i32) -> Result<Option<V>> {
        self.receive(|context, receive| unsafe {
            native_array_map_sdk_remove_at(&self.owner, index, context, receive)
        })
    }
    /// Retains the nullable key in the current indexed slot.
    pub fn key_at(&self, index: i32) -> Result<Option<K>> {
        self.receive(|context, receive| unsafe {
            native_array_map_sdk_key_at_object(&self.owner, index, context, receive)
        })
    }
    /// Original keySet().toArray(), retaining each same typed K/MAIN carrier.
    pub fn key_set_to_array(&self) -> Result<Vec<Option<K>>> {
        struct Output<K> {
            values: Vec<Option<K>>,
        }
        // API: M:java.util.Collection#toArray()
        unsafe extern "C" fn begin<K>(context: *mut c_void, length: usize) -> *mut c_void {
            let output = &mut *context.cast::<Output<K>>();
            match output.values.try_reserve_exact(length) {
                Ok(()) => std::ptr::null_mut(),
                Err(_) => native_throwable_sdk::out_of_memory_failure().into_owned_handle(),
            }
        }
        // API: M:java.util.Collection#toArray()
        unsafe extern "C" fn receive<K: MapData>(
            context: *mut c_void,
            input: *const Borrowed<'_>,
        ) -> *mut c_void {
            let output = &mut *context.cast::<Output<K>>();
            match input
                .as_ref()
                .map(|input| K::from_borrowed(input))
                .transpose()
            {
                Ok(value) => {
                    output.values.push(value);
                    std::ptr::null_mut()
                }
                Err(error) => error.into_owned_handle(),
            }
        }
        let mut output = Output { values: Vec::new() };
        unsafe {
            check(native_array_map_sdk_key_set_to_array(
                &self.owner,
                (&mut output as *mut Output<K>).cast(),
                begin::<K>,
                receive::<K>,
            ))?;
        }
        Ok(output.values)
    }
    /// Borrows this same map's live size/get/contains operations synchronously.
    pub fn view(&self) -> MapView<'_, K, V> {
        unsafe { MapView::from_array_map(&self.owner, &MAP_READ) }
    }
    /// Runs the original ArrayMap overload, including its empty-table fast copy.
    pub fn put_all_array_map(&self, source: Option<&Self>) -> Result<()> {
        unsafe {
            check(native_array_map_sdk_put_all(
                &self.owner,
                source.map_or(std::ptr::null(), |source| &source.owner),
            ))
        }
    }
    /// Original Map overload: live entry iterator and separate key/value reads.
    pub fn put_all_map(&self, source: Option<&Self>) -> Result<()> {
        unsafe {
            check(native_array_map_sdk_put_all_map(
                &self.owner,
                source.map_or(std::ptr::null(), |source| &source.owner),
            ))
        }
    }
    /// Runs the original live iteration and propagates the action's same error.
    pub fn for_each(
        &self,
        action: Option<&mut dyn FnMut(Option<K>, Option<V>) -> Result<()>>,
    ) -> Result<()> {
        struct Action<'a, K, V> {
            action: &'a mut dyn FnMut(Option<K>, Option<V>) -> Result<()>,
        }
        // API: M:java.util.Map#forEach(java.util.function.BiConsumer<?superK,?superV>)
        unsafe extern "C" fn call<K: MapData, V: MapData>(
            context: *mut c_void,
            key: *const Borrowed<'_>,
            value: *const Borrowed<'_>,
        ) -> *mut c_void {
            let context = &mut *context.cast::<Action<'_, K, V>>();
            let result = (|| {
                let key = key.as_ref().map(|key| K::from_borrowed(key)).transpose()?;
                let value = value
                    .as_ref()
                    .map(|value| V::from_borrowed(value))
                    .transpose()?;
                (context.action)(key, value)
            })();
            result
                .err()
                .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        unsafe {
            match action {
                None => check(native_array_map_sdk_for_each(
                    &self.owner,
                    std::ptr::null_mut(),
                    None,
                )),
                Some(action) => {
                    let mut context = Action { action };
                    check(native_array_map_sdk_for_each(
                        &self.owner,
                        (&mut context as *mut Action<'_, K, V>).cast(),
                        Some(call::<K, V>),
                    ))
                }
            }
        }
    }
    /// Retains the nullable value in the current indexed slot.
    pub fn value_at(&self, index: i32) -> Result<Option<V>> {
        self.receive(|context, receive| unsafe {
            native_array_map_sdk_value_at(&self.owner, index, context, receive)
        })
    }
    /// Replaces an indexed value and returns the displaced actual owner.
    pub fn set_value_at(&self, index: i32, value: Option<&V>) -> Result<Option<V>> {
        key(value, |value| {
            self.receive(|context, receive| unsafe {
                native_array_map_sdk_set_value_at(&self.owner, index, value, context, receive)
            })
        })
    }
}

impl<V: MapData> ArrayMap<native_java_lang_string_sdk::Utf16String, V> {
    /// Queries a UTF16-key map by borrowed text, without allocating a new key.
    pub fn get_string(&self, value: &[u16]) -> Result<Option<V>> {
        self.receive(|context, receive| unsafe {
            native_array_map_sdk_get_string(
                &self.owner,
                value.as_ptr(),
                value.len(),
                context,
                receive,
            )
        })
    }
    /// Removes by UTF16 content using the original String value hash/equality.
    pub fn remove_string(&self, value: &[u16]) -> Result<Option<V>> {
        self.receive(|context, receive| unsafe {
            native_array_map_sdk_remove_string(
                &self.owner,
                value.as_ptr(),
                value.len(),
                context,
                receive,
            )
        })
    }
}

unsafe impl<K: MapKey, V: MapData> MapData for ArrayMap<K, V> {
    fn with_input<R>(&self, receive: impl FnOnce(&Input<'_>) -> Result<R>) -> Result<R> {
        receive(&unsafe { Input::array_map(&self.owner, 0) })
    }
    unsafe fn from_borrowed(value: &Borrowed<'_>) -> Result<Self> {
        Ok(Self::from_owned_reference(
            value.reference().expect("canonical ArrayMap owner").clone(),
        ))
    }
}

impl<K: MapKey, V: MapCompare> ArrayMap<K, V> {
    /// Compares this same-domain map using the original live Map equality loop.
    pub fn equals(&self, source: Option<&Self>) -> Result<bool> {
        let source = source.map(Self::view);
        self.equals_view(source.as_ref())
    }
    /// Same original algorithm against another actual same-domain Map owner.
    pub fn equals_view(&self, source: Option<&MapView<'_, K, V>>) -> Result<bool> {
        let mut out = false;
        unsafe {
            check(native_array_map_sdk_equals(
                &self.owner,
                source.map_or(std::ptr::null(), |source| source.read()),
                V::equals_plan(),
                &mut out,
            ))?;
        }
        Ok(out)
    }
}
impl<K: MapKey, V: MapHash> ArrayMap<K, V> {
    /// Sums original per-entry key/value hashes without a randomized Rust seed.
    pub fn hash_code(&self) -> Result<i32> {
        let mut out = 0;
        unsafe {
            check(native_array_map_sdk_hash_code(
                &self.owner,
                V::hash_plan(),
                &mut out,
            ))?;
        }
        Ok(out)
    }
}
impl<K: MapKey + MapText, V: MapText> ArrayMap<K, V> {
    /// Formats the live map through only its declared key/value text operations.
    pub fn to_string(&self) -> Result<Vec<u16>> {
        struct Text {
            value: Option<Vec<u16>>,
        }
        // API: M:java.lang.Object#toString()
        unsafe extern "C" fn receive(
            context: *mut c_void,
            data: *const u16,
            length: usize,
            present: bool,
        ) -> *mut c_void {
            let text = &mut *context.cast::<Text>();
            let mut value = Vec::new();
            if let Err(_) = value.try_reserve_exact(length) {
                return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
            }
            if present && length != 0 {
                value.extend_from_slice(std::slice::from_raw_parts(data, length));
            }
            text.value = Some(value);
            std::ptr::null_mut()
        }
        let mut text = Text { value: None };
        unsafe {
            check(native_array_map_sdk_to_string(
                &self.owner,
                K::text_plan(),
                V::text_plan(),
                (&mut text as *mut Text).cast(),
                receive,
            ))?;
        }
        Ok(text
            .value
            .expect("same-version original Map toString completes its result"))
    }
}
static MAP_READ: MapReadOps = MapReadOps {
    size: native_array_map_sdk_size,
    contains_key: native_array_map_sdk_contains_key_object,
    get: native_array_map_sdk_get_object,
};

extern "C" {
    fn native_array_map_sdk_put_all_map(
        map: *const Reference,
        source: *const Reference,
    ) -> *mut c_void;
    fn native_array_map_sdk_for_each(
        map: *const Reference,
        context: *mut c_void,
        action: Option<data::Action>,
    ) -> *mut c_void;
    fn native_array_map_sdk_key_set_to_array(
        map: *const Reference,
        context: *mut c_void,
        begin: unsafe extern "C" fn(*mut c_void, usize) -> *mut c_void,
        receive: Receive,
    ) -> *mut c_void;
    fn native_array_map_sdk_new(capacity: i32, key: KeyPlan, output: *mut Reference)
        -> *mut c_void;
    fn native_array_map_sdk_key_at_object(
        map: *const Reference,
        index: i32,
        context: *mut c_void,
        receive: Receive,
    ) -> *mut c_void;
    fn native_array_map_sdk_put_all(map: *const Reference, source: *const Reference)
        -> *mut c_void;
    fn native_array_map_sdk_equals(
        map: *const Reference,
        source: *const data::MapRead<'_>,
        compare: EqualsPlan,
        out: *mut bool,
    ) -> *mut c_void;
    fn native_array_map_sdk_hash_code(
        map: *const Reference,
        hash: HashPlan,
        out: *mut i32,
    ) -> *mut c_void;
    fn native_array_map_sdk_to_string(
        map: *const Reference,
        key: TextPlan,
        value: TextPlan,
        context: *mut c_void,
        receive: TextReceive,
    ) -> *mut c_void;
    fn native_array_map_sdk_size(map: *const Reference, output: *mut i32) -> *mut c_void;
    fn native_array_map_sdk_clear(map: *const Reference) -> *mut c_void;
    fn native_array_map_sdk_ensure_capacity(map: *const Reference, minimum: i32) -> *mut c_void;
    fn native_array_map_sdk_get_object(
        map: *const Reference,
        key: *const Input<'_>,
        context: *mut c_void,
        receive: Receive,
    ) -> *mut c_void;
    fn native_array_map_sdk_put_object(
        map: *const Reference,
        key: *const Input<'_>,
        value: *const Input<'_>,
        context: *mut c_void,
        receive: Receive,
    ) -> *mut c_void;
    fn native_array_map_sdk_contains_key_object(
        map: *const Reference,
        key: *const Input<'_>,
        output: *mut bool,
    ) -> *mut c_void;
    fn native_array_map_sdk_remove_object(
        map: *const Reference,
        key: *const Input<'_>,
        context: *mut c_void,
        receive: Receive,
    ) -> *mut c_void;
    fn native_array_map_sdk_remove_at(
        map: *const Reference,
        index: i32,
        context: *mut c_void,
        receive: Receive,
    ) -> *mut c_void;
    fn native_array_map_sdk_value_at(
        map: *const Reference,
        index: i32,
        context: *mut c_void,
        receive: Receive,
    ) -> *mut c_void;
    fn native_array_map_sdk_set_value_at(
        map: *const Reference,
        index: i32,
        value: *const Input<'_>,
        context: *mut c_void,
        receive: Receive,
    ) -> *mut c_void;
    fn native_array_map_sdk_get_string(
        map: *const Reference,
        data: *const u16,
        length: usize,
        context: *mut c_void,
        receive: Receive,
    ) -> *mut c_void;
    fn native_array_map_sdk_remove_string(
        map: *const Reference,
        data: *const u16,
        length: usize,
        context: *mut c_void,
        receive: Receive,
    ) -> *mut c_void;
}

/// Emits one actual array member's nullable input/formatter pair, with no box.
/// # Safety
/// Context/receiver are valid for this synchronous non-unwinding callback.
/// The declaring array holds its complete original field/source through RETURN
/// and ends its data guards before calling. T's actual MapData/MapText binding
/// admits retained storage of that same value, including MAIN capability.
pub unsafe fn return_array_field<T: MapData + MapText>(
    value: Option<&T>,
    context: *mut c_void,
    receive: data::ArrayTextReceive,
) -> *mut c_void {
    let result = match value {
        None => check(receive(context, std::ptr::null(), std::ptr::null())),
        Some(value) => value.with_input(|input| check(receive(context, input, &T::text_plan()))),
    };
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

// Same complete public API contracts on each actual declaration/definition.
const _: data::api::New = native_array_map_sdk_new;
const _: data::api::Size = native_array_map_sdk_size;
const _: data::api::Clear = native_array_map_sdk_clear;
const _: data::api::Ensure = native_array_map_sdk_ensure_capacity;
const _: data::api::Get = native_array_map_sdk_get_object;
const _: data::api::Get = native_array_map_sdk_remove_object;
const _: data::api::Put = native_array_map_sdk_put_object;
const _: data::api::Contains = native_array_map_sdk_contains_key_object;
const _: data::api::At = native_array_map_sdk_key_at_object;
const _: data::api::At = native_array_map_sdk_value_at;
const _: data::api::At = native_array_map_sdk_remove_at;
const _: data::api::SetValue = native_array_map_sdk_set_value_at;
const _: data::api::StringGet = native_array_map_sdk_get_string;
const _: data::api::StringGet = native_array_map_sdk_remove_string;
const _: data::api::PutAll = native_array_map_sdk_put_all;
const _: data::api::PutAll = native_array_map_sdk_put_all_map;
const _: data::api::Equals = native_array_map_sdk_equals;
const _: data::api::Hash = native_array_map_sdk_hash_code;
const _: data::api::Text = native_array_map_sdk_to_string;
const _: data::api::ForEach = native_array_map_sdk_for_each;
const _: data::api::ToArray = native_array_map_sdk_key_set_to_array;
