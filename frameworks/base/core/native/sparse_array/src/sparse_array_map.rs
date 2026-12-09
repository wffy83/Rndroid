// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/SparseArrayMap.java
//   Copyright (C) 2019 The Android Open Source Project

//! android.util.SparseArrayMap.java. The original outer SparseArray retains
//! the same independently mutable ArrayMaps; neither layer is a substitute map.
use crate::native_sparse_array::{SparseArray, SparseValue};
use native_array_map_sdk::{MapData, MapKey};
use crate::native_array_map_sdk_owner::original::ArrayMap;
use native_handler_runtime::CallbackFailure;
use std::sync::Mutex;
type Result<T> = std::result::Result<T, CallbackFailure>;
fn lock<T>(data: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    data.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn null_receiver(method: &str) -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(
        &format!("Attempt to invoke {method} on a null object reference")
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}
/// The original nested callback, with nullable actual object arguments.
/// The int/map-key/value loans and the original source remain held through RETURN.
pub trait TriConsumer<K, V> {
    /// Original accept(int,K,V), including the original callback failure.
    fn accept(&mut self, key: i32, map_key: Option<K>, value: Option<V>) -> Result<()>;
}
/// data / member / original final SparseArray of nullable SAME ArrayMaps / owner end.
/// Method-local typed Map handle / operation loan / original selected inner Map across callbacks / method or loop scope end.
/// Returned typed K/V / external hold / same actual resident or MAIN capability / caller's last hold.
///
/// The outer guard protects only primitive sparse-array work and nonvirtual Arc
/// retains. Inner Map virtuals, callback calls and final removed Map retirement
/// happen after that guard. Clearing inner Maps retains the outer mappings.
pub struct SparseArrayMap<K: MapKey, V: MapData> {
    data: Mutex<SparseArray<ArrayMap<K, V>>>,
}
impl<K: MapKey, V: MapData> Default for SparseArrayMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}
impl<K: MapKey, V: MapData> SparseArrayMap<K, V> {
    /// Original implicit constructor and its single final SparseArray field.
    pub fn new() -> Self {
        Self {
            data: Mutex::new(SparseArray::new()),
        }
    }
    fn get_map(&self, key: i32) -> Option<ArrayMap<K, V>> {
        lock(&self.data).get(key)
    }
    fn map_at(&self, index: i32) -> Result<Option<ArrayMap<K, V>>> {
        let value = lock(&self.data).erased_value_at(index)?;
        match value {
            SparseValue::Null => Ok(None),
            SparseValue::Value(map) => Ok(Some(map)),
            SparseValue::Deleted => Err(native_throwable_sdk::class_cast_message(Some(
                &"java.lang.Object cannot be cast to android.util.ArrayMap"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            ))),
        }
    }
    /// Original add: publish a new empty Map before its first key hash/equals.
    pub fn add(&self, key: i32, map_key: Option<K>, value: Option<V>) -> Result<Option<V>> {
        let map = match self.get_map(key) {
            Some(map) => map,
            None => {
                let map = ArrayMap::new_empty();
                let retired = lock(&self.data).put(key, map.clone())?;
                drop(retired);
                map
            }
        };
        map.put_owned(map_key, value)
    }
    /// Original clear: live size/valueAt, forward order; outer keys remain.
    pub fn clear(&self) -> Result<()> {
        let mut i: i32 = 0;
        while i < self.num_maps() {
            self.map_at(i)?
                .ok_or_else(|| {
                    null_receiver("virtual method 'void android.util.ArrayMap.clear()'")
                })?
                .clear()?;
            i = i.wrapping_add(1);
        }
        Ok(())
    }
    /// Original sparse contains/gc precedes the current get and inner containsKey.
    pub fn contains(&self, key: i32, map_key: Option<&K>) -> Result<bool> {
        if !lock(&self.data).contains(key) {
            return Ok(false);
        }
        self.get_map(key)
            .ok_or_else(|| {
                null_receiver(
                    "virtual method 'boolean android.util.ArrayMap.containsKey(java.lang.Object)'",
                )
            })?
            .contains_key(map_key)
    }
    /// Original delete(key), with no immediate garbage compaction.
    pub fn delete(&self, key: i32) {
        let retired = lock(&self.data).delete(key);
        drop(retired);
    }
    /// Original outer removeAt. The retired Map drops after the guard.
    pub fn delete_at(&self, key_index: i32) -> Result<()> {
        let retired = lock(&self.data).remove_at(key_index)?;
        drop(retired);
        Ok(())
    }
    /// Original delete(key,mapKey); an absent/null inner Map returns null.
    pub fn delete_value(&self, key: i32, map_key: Option<&K>) -> Result<Option<V>> {
        match self.get_map(key) {
            Some(map) => map.remove(map_key),
            None => Ok(None),
        }
    }
    /// Original outer valueAt/cast precedes inner removeAt and its target gate.
    pub fn delete_value_at(&self, key_index: i32, map_index: i32) -> Result<()> {
        let map = self.map_at(key_index)?.ok_or_else(|| {
            null_receiver("virtual method 'java.lang.Object android.util.ArrayMap.removeAt(int)'")
        })?;
        drop(map.remove_at(map_index)?);
        Ok(())
    }
    /// Original absent/null inner Map returns null before any key virtuals.
    pub fn get(&self, key: i32, map_key: Option<&K>) -> Result<Option<V>> {
        match self.get_map(key) {
            Some(map) => map.get(map_key),
            None => Ok(None),
        }
    }
    /// Original contains, current get, containsKey, then separate live get.
    pub fn get_or_default(
        &self,
        key: i32,
        map_key: Option<&K>,
        default: Option<V>,
    ) -> Result<Option<V>> {
        if lock(&self.data).contains(key) {
            if let Some(map) = self.get_map(key) {
                if map.contains_key(map_key)? {
                    return map.get(map_key);
                }
            }
        }
        Ok(default)
    }
    /// Original outer indexOfKey compacts first and returns complemented insertion.
    pub fn index_of_key(&self, key: i32) -> i32 {
        lock(&self.data).index_of_key(key)
    }
    /// Original inner indexOfKey; absent/null Map returns -1.
    pub fn index_of_map_key(&self, key: i32, map_key: Option<&K>) -> Result<i32> {
        match self.get_map(key) {
            Some(map) => map.index_of_key(map_key),
            None => Ok(-1),
        }
    }
    /// Original sparse keyAt, including its upper gate before gc.
    pub fn key_at(&self, index: i32) -> Result<i32> {
        lock(&self.data).key_at_compacted(index)
    }
    /// Original outer cast/null check before the current inner keyAt.
    pub fn map_key_at(&self, key_index: i32, map_index: i32) -> Result<Option<K>> {
        self.map_at(key_index)?
            .ok_or_else(|| {
                null_receiver("virtual method 'java.lang.Object android.util.ArrayMap.keyAt(int)'")
            })?
            .key_at(map_index)
    }
    /// Original data.size(), including its compaction gate.
    pub fn num_maps(&self) -> i32 {
        lock(&self.data).api_size()
    }
    /// Original lookup without gc and null-to-zero result.
    pub fn num_elements_for_key(&self, key: i32) -> i32 {
        self.get_map(key).map_or(0, |map| map.size())
    }
    /// Original valueAt/cast before null-to-zero result.
    pub fn num_elements_for_key_at(&self, key_index: i32) -> Result<i32> {
        Ok(self.map_at(key_index)?.map_or(0, |map| map.size()))
    }
    /// Original outer cast/null check before the current inner valueAt.
    pub fn value_at(&self, key_index: i32, map_index: i32) -> Result<Option<V>> {
        self.map_at(key_index)?
            .ok_or_else(|| {
                null_receiver(
                    "virtual method 'java.lang.Object android.util.ArrayMap.valueAt(int)'",
                )
            })?
            .value_at(map_index)
    }
    /// Original descending nested traversal. A null consumer is first dereferenced
    /// only after the current valueAt argument has completed; empty input accepts it.
    pub fn for_each(
        &self,
        mut consumer: Option<&mut dyn FnMut(Option<V>) -> Result<()>>,
    ) -> Result<()> {
        let mut i = self.num_maps().wrapping_sub(1);
        while i >= 0 {
            let map = self.map_at(i)?.ok_or_else(|| {
                null_receiver("virtual method 'int android.util.ArrayMap.size()'")
            })?;
            let mut j = map.size().wrapping_sub(1);
            while j >= 0 {
                let value = map.value_at(j)?;
                consumer.as_mut().ok_or_else(|| {
                    null_receiver(
                    "interface method 'void java.util.function.Consumer.accept(java.lang.Object)'"
                )
                })?(value)?;
                j = j.wrapping_sub(1);
            }
            i = i.wrapping_sub(1);
        }
        Ok(())
    }
    /// Original TriConsumer traversal captures each int key before the same live
    /// Map. KeyAt/valueAt arguments finish before a null callback is dereferenced.
    pub fn for_each_entry(&self, mut consumer: Option<&mut dyn TriConsumer<K, V>>) -> Result<()> {
        let mut i_index = self.num_maps().wrapping_sub(1);
        while i_index >= 0 {
            let key = self.key_at(i_index)?;
            let map = self.map_at(i_index)?.ok_or_else(|| {
                null_receiver("virtual method 'int android.util.ArrayMap.size()'")
            })?;
            let mut k_index = map.size().wrapping_sub(1);
            while k_index >= 0 {
                let map_key = map.key_at(k_index)?;
                let value = map.value_at(k_index)?;
                consumer.as_mut().ok_or_else(|| null_receiver(
                    "interface method 'void android.util.SparseArrayMap$TriConsumer.accept(int, java.lang.Object, java.lang.Object)'"
                ))?.accept(key, map_key, value)?;
                k_index = k_index.wrapping_sub(1);
            }
            i_index = i_index.wrapping_sub(1);
        }
        Ok(())
    }
}
