// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/SparseSetArray.java
//   Copyright (C) 2018 The Android Open Source Project

//! android.util.SparseSetArray.java, reusing the original SparseArray/ArraySet owners.
//! Holding table:
//! data / member / original final SparseArray of nullable ArraySet handles / clear or owner end.
//! hash, equals / external method declarations / original resident element virtuals / owner end.
//! Returned sets are independent holds on those SAME mutable instances. Copy construction
//! copies each Set's reference arrays, retaining the same elements. Arc<T> is the original
//! object/code handle; no payload clone, new authority, class registry or Send bound is added.
use crate::native_sparse_array::{SparseArray, SparseValue};
use crate::native_array_set::ArraySet;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};
type Result<T> = std::result::Result<T, CallbackFailure>;
type Hash<T> = fn(&T) -> Result<i32>;
type Equals<T> = fn(&T, Option<&T>) -> Result<bool>;
/// Original int-keyed sets, with element virtuals statically supplied by their actual owner.
pub struct SparseSetArray<T> {
    data: Mutex<SparseArray<Arc<ArraySet<T>>>>,
    hash: Hash<T>,
    equals: Equals<T>,
}
impl<T: 'static> SparseSetArray<T> {
    /// Original empty constructor; virtuals are the real element owner's operations.
    pub fn new(hash: Hash<T>, equals: Equals<T>) -> Self {
        Self {
            data: Mutex::new(SparseArray::new()),
            hash,
            equals,
        }
    }
    /// Original copy constructor: source size first, then new SparseArray capacity,
    /// followed by each live source key/get and addAll. ArraySets themselves are copied.
    pub fn copy_of(source: Option<&Self>) -> Result<Self> {
        let source = source.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let size = source.size();
        let result = Self {
            data: Mutex::new(SparseArray::try_with_capacity(size)?),
            hash: source.hash,
            equals: source.equals,
        };
        for index in 0..size {
            let key = source.key_at(index)?;
            let values = source.get(key);
            result.add_all(key, values.as_deref())?;
        }
        Ok(result)
    }
    /// Original contains-before-add. A new empty Set mapping commits before
    /// its first virtual operation; the final add's own boolean is ignored.
    pub fn add(&self, key: i32, value: Option<Arc<T>>) -> Result<bool> {
        let set = match self.get(key) {
            Some(set) => set,
            None => {
                let set = Arc::new(ArraySet::new(self.hash, self.equals));
                let retired = lock(&self.data).put(key, set.clone())?;
                drop(retired);
                set
            }
        };
        if set.contains(value.as_ref())? {
            return Ok(false);
        }
        set.add(value)?;
        Ok(true)
    }
    /// Original nullable addAll(ArraySet). An absent mapping uses ArraySet's
    /// nullable copy constructor; an existing mapping invokes addAll and rejects null.
    pub fn add_all(&self, key: i32, values: Option<&ArraySet<T>>) -> Result<()> {
        let set = self.get(key);
        let Some(set) = set else {
            let copied = Arc::new(ArraySet::copy_of(values, self.hash, self.equals)?);
            let retired = lock(&self.data).put(key, copied.clone())?;
            drop(retired);
            return Ok(());
        };
        set.add_all_set(values.ok_or_else(native_throwable_sdk::null_pointer_failure)?)
    }
    /// Original clear of the same final SparseArray, with lock-free final retirement.
    pub fn clear(&self) -> Result<()> {
        SparseArray::clear_shared(&self.data)
    }
    /// Original absent-key short circuit before any element virtual call.
    pub fn contains(&self, key: i32, value: Option<&Arc<T>>) -> Result<bool> {
        let set = self.get(key);
        match set {
            None => Ok(false),
            Some(set) => set.contains(value),
        }
    }
    /// Original get returns the same nullable Set, without gc or a copied container.
    pub fn get(&self, key: i32) -> Option<Arc<ArraySet<T>>> {
        lock(&self.data).get(key)
    }
    /// Original remove(value), followed by the CURRENT key removal when the
    /// retained Set's size is exactly zero, even if a virtual callback replaced the mapping.
    pub fn remove_value(&self, key: i32, value: Option<&Arc<T>>) -> Result<bool> {
        let set = self.get(key);
        let Some(set) = set else {
            return Ok(false);
        };
        let removed = set.remove(value)?;
        if set.size() == 0 {
            self.remove_key(key);
        }
        Ok(removed)
    }
    /// Original key-only remove marks SparseArray DELETED; it never compacts here.
    pub fn remove_key(&self, key: i32) {
        let retired = lock(&self.data).remove(key);
        drop(retired);
    }
    /// Original data.size(), including its garbage compaction gate.
    pub fn size(&self) -> i32 {
        lock(&self.data).api_size()
    }
    /// Original data.keyAt(index), preserving the old-size policy check before gc.
    pub fn key_at(&self, index: i32) -> Result<i32> {
        lock(&self.data).key_at_compacted(index)
    }
    /// Original sizeAt returns zero for an actual null Set; DELETED is cast first.
    pub fn size_at(&self, index: i32) -> Result<i32> {
        Ok(self.values_at(index)?.map_or(0, |set| set.size()))
    }
    /// Original outer ArraySet cast/null check precedes the inner valueAt operation.
    pub fn value_at(&self, int_index: i32, value_index: i32) -> Result<Option<Arc<T>>> {
        self.values_at(int_index)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .value_at(value_index)
    }
    /// Original typed Set projection of data.valueAt. Legacy physical DELETED
    /// is a real Object and fails THIS declaring consumer's ArraySet cast.
    pub fn values_at(&self, int_index: i32) -> Result<Option<Arc<ArraySet<T>>>> {
        let value = lock(&self.data).erased_value_at(int_index)?;
        match value {
            SparseValue::Null => Ok(None),
            SparseValue::Value(set) => Ok(Some(set)),
            SparseValue::Deleted => Err(native_throwable_sdk::class_cast_message(Some(
                &"java.lang.Object cannot be cast to android.util.ArraySet"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            ))),
        }
    }
}
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
