// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/ArrayMap.java
// Copyright (C) 2013 The Android Open Source Project

//! Same-product typed ArrayMap handle over the one physical implementation.
//! Only data transport is generic; table algorithms remain in raw_map.rs.
use super::{
    element::{Element, Result},
    raw_map::RawMap,
};
use native_array_map_data_abi::Borrowed;
use native_array_map_sdk::{MapCompare, MapData, MapHash, MapKey, MapText};
use std::{marker::PhantomData, sync::Arc};

/// Typed owning facade over the one shared compact-map implementation.
pub struct ArrayMap<K, V> {
    pub(super) raw: Arc<RawMap>,
    _types: PhantomData<(K, V, fn(K, V) -> (K, V))>,
}
impl<K, V> Clone for ArrayMap<K, V> {
    fn clone(&self) -> Self {
        Self {
            raw: self.raw.clone(),
            _types: PhantomData,
        }
    }
}

// The erased physical owner is private. Only typed handles can transfer it;
// both Native types must permit shared access as all aliases address one table.
// MapData/MapKey's unsafe binding contract covers their actual owners/callbacks.
unsafe impl<K: MapKey + Send + Sync, V: MapData + Send + Sync> Send for ArrayMap<K, V> {}
unsafe impl<K: MapKey + Send + Sync, V: MapData + Send + Sync> Sync for ArrayMap<K, V> {}

pub(super) fn input<T: MapData>(value: Option<&T>) -> Result<Option<Element>> {
    value
        .map(|value| value.with_input(|input| Ok(unsafe { Element::input(input) })))
        .transpose()
}
pub(super) fn output<T: MapData>(value: Option<Element>) -> Result<Option<T>> {
    value
        .map(|value| value.borrow(|value| unsafe { T::from_borrowed(value) }))
        .transpose()
}

impl<K: MapKey, V: MapData> ArrayMap<K, V> {
    /// Fresh zero-capacity owner, without a second object or table allocation.
    pub fn new_empty() -> Self {
        Self {
            raw: RawMap::new_empty(K::key_plan()),
            _types: PhantomData,
        }
    }
    /// Original capacity constructor and fallible storage allocation.
    pub fn new_with_capacity(capacity: i32) -> Result<Self> {
        Ok(Self {
            raw: RawMap::new(capacity, K::key_plan())?,
            _types: PhantomData,
        })
    }
    /// Immutable empty value. The VM's one Object-valued EMPTY instance is no
    /// longer an identity source; no current consumer observes that identity.
    /// Storage still uses the original immutable zero-length sentinel.
    pub fn empty() -> Result<Self> {
        Self::new_with_capacity(-1)
    }
    /// Returns the current live entry count.
    pub fn size(&self) -> i32 {
        self.raw.size()
    }
    /// Tests whether the live view has no entries.
    pub fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }
    /// Clears the same backing map and retires members outside its data guard.
    pub fn clear(&self) -> Result<()> {
        self.raw.clear()
    }
    /// Clears live entries while preserving the original allocated capacity.
    pub fn erase(&self) -> Result<()> {
        self.raw.erase()
    }
    /// Ensures backing capacity with the original fallible allocation order.
    pub fn ensure_capacity(&self, minimum: i32) -> Result<()> {
        self.raw.ensure_capacity(minimum)
    }
    /// Returns the original cached live key view over this same map.
    pub fn key_set(&self) -> Result<super::typed_views::KeySet<K, V>> {
        super::typed_views::KeySet::new(&super::collection_owner::ViewOwner::for_map(&self.raw))
    }
    /// Returns the original cached live values view over this same map.
    pub fn values(&self) -> Result<super::typed_views::Values<K, V>> {
        super::typed_views::Values::new(&super::collection_owner::ViewOwner::for_map(&self.raw))
    }
    /// Returns the original cached live entry view over this same map.
    pub fn entry_set(&self) -> Result<super::typed_views::EntrySet<K, V>> {
        super::typed_views::EntrySet::new(&super::collection_owner::ViewOwner::for_map(&self.raw))
    }
    /// Constructs the original shallow map copy, retaining the same members.
    pub fn copy_of(source: Option<&Self>) -> Result<Self> {
        let map = Self::new_empty();
        if let Some(source) = source {
            map.raw.put_all_array(Some(&source.raw))?;
        }
        Ok(map)
    }
    /// Moves nullable Native inputs through the same ordinary put operation.
    pub fn put_owned(&self, key: Option<K>, value: Option<V>) -> Result<Option<V>> {
        self.put(key.as_ref(), value.as_ref())
    }
    /// Finds the nullable key using its actual hash and receiver-directed equality.
    pub fn index_of_key(&self, key: Option<&K>) -> Result<i32> {
        self.raw.index_of_key(input(key)?.as_ref())
    }
    /// Tests for the nullable key using the declaring key operations.
    pub fn contains_key(&self, key: Option<&K>) -> Result<bool> {
        self.raw.contains_key(input(key)?.as_ref())
    }
    /// Returns the actual nullable member at the requested key or array index.
    pub fn get(&self, key: Option<&K>) -> Result<Option<V>> {
        output(self.raw.get(input(key)?.as_ref())?)
    }
    /// Stores the same nullable Native key/value and returns the displaced value.
    pub fn put(&self, key: Option<&K>, value: Option<&V>) -> Result<Option<V>> {
        let key = input(key)?;
        let value = input(value)?;
        output(self.raw.put(key, value)?)
    }
    /// Appends using the original sorted-hash fast path and fallback behavior.
    pub fn append(&self, key: Option<&K>, value: Option<&V>) -> Result<()> {
        let key = input(key)?;
        let value = input(value)?;
        self.raw.append(key, value)
    }
    /// Retains the nullable key at the current indexed slot.
    pub fn key_at(&self, index: i32) -> Result<Option<K>> {
        output(self.raw.key_at(index)?)
    }
    /// Retains the nullable value at the current indexed slot.
    pub fn value_at(&self, index: i32) -> Result<Option<V>> {
        output(self.raw.value_at(index)?)
    }
    /// Replaces an indexed value and returns the actual displaced value.
    pub fn set_value_at(&self, index: i32, value: Option<&V>) -> Result<Option<V>> {
        output(self.raw.set_value_at(index, input(value)?)?)
    }
    /// Runs the original remove operation on the same live view or iterator.
    pub fn remove(&self, key: Option<&K>) -> Result<Option<V>> {
        output(self.raw.remove(input(key)?.as_ref())?)
    }
    /// Removes an indexed entry, including the original shrink behavior.
    pub fn remove_at(&self, index: i32) -> Result<Option<V>> {
        output(self.raw.remove_at(index)?)
    }
    /// Runs the original ArrayMap overload, including the empty-map fast copy.
    pub fn put_all_array_map(&self, source: Option<&Self>) -> Result<()> {
        self.raw.put_all_array(source.map(|source| &*source.raw))
    }
    /// Runs the original Map overload with live entry iteration and separate getters.
    pub fn put_all_map(&self, source: Option<&dyn Map<K, V>>) -> Result<()> {
        let size = self.size();
        let source=source.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to invoke interface method 'int java.util.Map.size()' on a null object reference".encode_utf16().collect::<Vec<_>>())))?;
        let total = size.wrapping_add(source.read_size()?);
        self.raw
            .put_all_entries(total, &super::typed_views::EntriesLoan { source })
    }
    /// Invokes the action on live entries with the original structural checks.
    pub fn for_each(
        &self,
        action: Option<&mut dyn FnMut(Option<K>, Option<V>) -> Result<()>>,
    ) -> Result<()> {
        match action {
            None => self.raw.for_each(None),
            Some(action) => self
                .raw
                .for_each(Some(&mut |key, value| action(output(key)?, output(value)?))),
        }
    }
    /// Replaces live values while preserving callback errors and structural checks.
    pub fn replace_all(
        &self,
        function: Option<&mut dyn FnMut(Option<K>, Option<V>) -> Result<Option<V>>>,
    ) -> Result<()> {
        match function {
            None => self.raw.replace_all(None),
            Some(function) => self.raw.replace_all(Some(&mut |key, value| {
                let replacement = function(output(key)?, output(value)?)?;
                input(replacement.as_ref())
            })),
        }
    }
}

/// The actual finite Map getter capability for this Native K/V domain.
///
/// # Safety
/// All callback values use the same canonical K/V as the typed receiver.
/// `with_value` completes the real get before comparison, holds its result and
/// whole actual source through RETURN, and never relabels a MAIN data loan.
pub unsafe trait MapLookup<K: MapKey, V: MapData> {
    /// Tests actual same-map allocation while both owning facades remain live.
    fn same_map(&self, map: &ArrayMap<K, V>) -> bool;
    /// Reads the original source's current size, including its actual failure.
    fn read_size(&self) -> Result<i32>;
    /// Executes the original source containsKey for this same canonical K.
    fn has_key(&self, key: Option<&K>) -> Result<bool>;
    /// Completes the original get before a synchronous full nullable V loan.
    fn with_value(
        &self,
        key: Option<&K>,
        compare: &mut dyn FnMut(Option<&Borrowed<'_>>) -> Result<bool>,
    ) -> Result<bool>;
}
/// The actual read/entry capabilities of a Native Map with these same K/V.
/// No state, class registry or second table implementation lives in this trait.
pub trait Map<K: MapKey, V: MapData>: MapLookup<K, V> + super::typed_views::Entries<K, V> {}
impl<K: MapKey, V: MapData> Map<K, V> for ArrayMap<K, V> {}
impl<K: MapKey, V: MapData> super::typed_views::Entries<K, V> for ArrayMap<K, V> {
    fn with_iterator(
        &self,
        receive: &mut dyn FnMut(&dyn super::typed_views::EntryCursor<K, V>) -> Result<bool>,
    ) -> Result<bool> {
        super::typed_views::Entries::with_iterator(&self.entry_set()?, receive)
    }
}
unsafe impl<K: MapKey, V: MapData> MapLookup<K, V> for ArrayMap<K, V> {
    fn same_map(&self, map: &Self) -> bool {
        Arc::ptr_eq(&self.raw, &map.raw)
    }
    fn read_size(&self) -> Result<i32> {
        Ok(self.size())
    }
    fn has_key(&self, key: Option<&K>) -> Result<bool> {
        self.contains_key(key)
    }
    fn with_value(
        &self,
        key: Option<&K>,
        compare: &mut dyn FnMut(Option<&Borrowed<'_>>) -> Result<bool>,
    ) -> Result<bool> {
        let result = self.raw.get(input(key)?.as_ref())?;
        match result {
            Some(value) => value.borrow(|value| compare(Some(value))),
            None => compare(None),
        }
    }
}
unsafe impl<K: MapKey, V: MapData> MapLookup<K, V> for native_array_map_sdk::MapView<'_, K, V> {
    fn same_map(&self, map: &ArrayMap<K, V>) -> bool {
        unsafe {
            self.read()
                .array_map_owner()
                .is_some_and(|owner| owner.as_ptr() == Arc::as_ptr(&map.raw).cast())
        }
    }
    fn read_size(&self) -> Result<i32> {
        self.size()
    }
    fn has_key(&self, key: Option<&K>) -> Result<bool> {
        self.contains_key(key)
    }
    fn with_value(
        &self,
        key: Option<&K>,
        compare: &mut dyn FnMut(Option<&Borrowed<'_>>) -> Result<bool>,
    ) -> Result<bool> {
        self.get(key, |value| match value {
            Some(value) => unsafe { compare(Some(value.data())) },
            None => compare(None),
        })
    }
}
unsafe impl<K: MapKey, V: MapData> MapData for ArrayMap<K, V> {
    fn with_input<R>(
        &self,
        receive: impl FnOnce(&native_array_map_sdk::data::Input<'_>) -> Result<R>,
    ) -> Result<R> {
        let owner = super::element::reference(self.raw.clone());
        receive(&unsafe { native_array_map_sdk::data::Input::array_map(&owner, 0) })
    }
    unsafe fn from_borrowed(value: &Borrowed<'_>) -> Result<Self> {
        let data = value
            .reference()
            .expect("same actual typed ArrayMap")
            .as_ptr()
            .cast::<RawMap>();
        Arc::increment_strong_count(data);
        Ok(Self {
            raw: Arc::from_raw(data),
            _types: PhantomData,
        })
    }
}
impl<K: MapKey, V: MapCompare> ArrayMap<K, V> {
    /// Runs the original equality operation, including its nullable and failure behavior.
    pub fn equals(&self, source: Option<&dyn MapLookup<K, V>>) -> Result<bool> {
        struct Lookup<'a, K: MapKey, V: MapData> {
            receiver: &'a ArrayMap<K, V>,
            source: &'a dyn MapLookup<K, V>,
        }
        impl<K: MapKey, V: MapData> super::raw_map::Lookup for Lookup<'_, K, V> {
            fn same_map(&self, _: &RawMap) -> bool {
                self.source.same_map(self.receiver)
            }
            fn size(&self) -> Result<i32> {
                self.source.read_size()
            }
            fn contains(&self, key: Option<&Element>) -> Result<bool> {
                let key: Option<K> = output(key.cloned())?;
                self.source.has_key(key.as_ref())
            }
            fn get(
                &self,
                key: Option<&Element>,
                compare: &mut dyn FnMut(Option<&Borrowed<'_>>) -> Result<bool>,
            ) -> Result<bool> {
                let key: Option<K> = output(key.cloned())?;
                self.source.with_value(key.as_ref(), compare)
            }
        }
        let source = source.map(|source| Lookup {
            receiver: self,
            source,
        });
        self.raw.equals(
            source
                .as_ref()
                .map(|source| source as &dyn super::raw_map::Lookup),
            V::equals_plan(),
        )
    }
}
impl<K: MapKey + MapText, V: MapData> ArrayMap<K, V> {
    /// Checks adjacent equal-hash keys for the original duplicate-key error.
    pub fn validate(&self) -> Result<()> {
        self.raw.validate(K::text_plan())
    }
}

impl<K: MapKey, V: MapCompare> ArrayMap<K, V> {
    /// Finds a nullable value using only the requested actual comparison.
    pub fn index_of_value(&self, value: Option<&V>) -> Result<i32> {
        self.raw
            .index_of_value(input(value)?.as_ref(), V::equals_plan())
    }
    /// Tests a nullable value using only the requested actual comparison.
    pub fn contains_value(&self, value: Option<&V>) -> Result<bool> {
        self.raw
            .contains_value(input(value)?.as_ref(), V::equals_plan())
    }
}
impl<K: MapKey, V: MapHash> ArrayMap<K, V> {
    /// Computes the original sum of actual entry or element hashes.
    pub fn hash_code(&self) -> Result<i32> {
        self.raw.hash_code(V::hash_plan())
    }
}
impl<K: MapKey + MapText, V: MapText> ArrayMap<K, V> {
    /// Formats live entries using the explicitly requested Native text operations.
    pub fn to_string(&self) -> Result<Vec<u16>> {
        self.raw.to_string(K::text_plan(), V::text_plan())
    }
}
impl<V: MapData> ArrayMap<native_java_lang_string_sdk::Utf16String, V> {
    /// Queries by borrowed UTF16 content without constructing another key.
    pub fn get_string(&self, key: &[u16]) -> Result<Option<V>> {
        let index = self.raw.string_index(key)?;
        if index < 0 {
            Ok(None)
        } else {
            output(self.raw.value_at(index)?)
        }
    }
    /// Removes by borrowed UTF16 content and returns the actual previous value.
    pub fn remove_string(&self, key: &[u16]) -> Result<Option<V>> {
        let index = self.raw.string_index(key)?;
        if index < 0 {
            Ok(None)
        } else {
            output(self.raw.remove_at(index)?)
        }
    }
}

impl<K: MapKey + 'static, V: MapData> ArrayMap<K, V> {
    /// Tests all supplied elements or entries using the original live operations.
    pub fn contains_all(
        &self,
        values: Option<&dyn crate::native_map_collections::Collection<K>>,
    ) -> Result<bool> {
        self.key_set()?.contains_all(values)
    }
    /// Runs this view’s original removeAll operation and supported-operation checks.
    pub fn remove_all(
        &self,
        values: Option<&dyn crate::native_map_collections::Collection<K>>,
    ) -> Result<bool> {
        self.key_set()?.remove_all(values)
    }
    /// Runs this view’s original retainAll operation and supported-operation checks.
    pub fn retain_all(
        &self,
        values: Option<&dyn crate::native_map_collections::Collection<K>>,
    ) -> Result<bool> {
        self.key_set()?.retain_all(values)
    }
}
