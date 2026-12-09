// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/ArrayMap.java
// Copyright (C) 2013 The Android Open Source Project

//! Single physical ArrayMap algorithm over retained canonical Native K/V data.
//! Typed handles and API callbacks provide only the actual operations required.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::element::{Element, Result};
use super::operations;
use super::storage::{self as storage, lock, Elements, Ints};
use native_array_map_data_abi::{EqualsPlan, HashPlan, KeyPlan};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};
pub(super) fn failure_bounds(length: usize, index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}")
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}
fn cme() -> CallbackFailure {
    native_throwable_sdk::concurrent_modification_failure()
}
fn concurrent_access<T>(result: Result<T>) -> Result<T> {
    result.map_err(|error| {
        if native_throwable_sdk::has_catch_membership(
            &error,
            native_throwable_sdk::CatchMembership::ArrayIndexOutOfBounds,
        ) {
            cme()
        } else {
            error
        }
    })
}
pub(super) trait Lookup {
    fn same_map(&self, map: &RawMap) -> bool;
    fn size(&self) -> Result<i32>;
    fn contains(&self, key: Option<&Element>) -> Result<bool>;
    fn get(
        &self,
        key: Option<&Element>,
        compare: &mut dyn FnMut(Option<&native_array_map_data_abi::Borrowed<'_>>) -> Result<bool>,
    ) -> Result<bool>;
}
struct Fields {
    hashes: Arc<Ints>,
    array: Arc<Elements>,
    size: i32,
    immutable: bool,
}
/// fields / members / actual mHashes, mArray and size, including initialized spare slots / replacement or owner end.
/// collections / member / lazy original MapCollections and three cached view identities / owner end.
///
/// Physical arrays are independently retained at each original array capture.
/// Every virtual call and final member retirement occurs after all data guards.
pub struct RawMap {
    fields: Mutex<Fields>,
    pub(super) key_plan: KeyPlan,
    pub(super) collections: Mutex<Weak<super::collection_owner::ViewOwner>>,
}
impl RawMap {
    /// Original capacity initialization. The actual Native key declares its
    /// required hash/equality; a Java-wide identity-hash mode is not an object
    /// requirement. Negative capacity selects the immutable sentinel; it is
    /// not NegativeArraySizeException.
    pub fn new(capacity: i32, key_plan: KeyPlan) -> Result<Arc<Self>> {
        let map = Self::initial(capacity, key_plan);
        if capacity > 0 {
            map.allocate(capacity)?;
        }
        Ok(map)
    }
    /// Original ordinary zero-capacity constructor. Its Native empty-storage
    /// initialization has no fallible array-growth step; every call is a fresh Map.
    pub fn new_empty(key_plan: KeyPlan) -> Arc<Self> {
        Self::initial(0, key_plan)
    }
    fn initial(capacity: i32, key_plan: KeyPlan) -> Arc<Self> {
        let (hashes, array) = if capacity < 0 {
            storage::immutable_empty()
        } else {
            storage::empty()
        };
        Arc::new(Self {
            fields: Mutex::new(Fields {
                hashes,
                array,
                size: 0,
                immutable: capacity < 0,
            }),
            key_plan,
            collections: Mutex::new(Weak::new()),
        })
    }
    /// Original scalar size.
    pub fn size(&self) -> i32 {
        lock(&self.fields).size
    }
    /// Original mSize <= 0.
    pub fn is_empty(&self) -> bool {
        self.size() <= 0
    }
    fn arrays(&self) -> (Arc<Ints>, Arc<Elements>) {
        let fields = lock(&self.fields);
        (fields.hashes.clone(), fields.array.clone())
    }
    pub(super) fn array(&self) -> Arc<Elements> {
        lock(&self.fields).array.clone()
    }
    pub(super) fn owns_array(&self, array: &Elements) -> bool {
        std::ptr::eq(&*lock(&self.fields).array, array)
    }
    fn hashes(&self) -> Arc<Ints> {
        lock(&self.fields).hashes.clone()
    }
    fn allocate(&self, capacity: i32) -> Result<()> {
        if lock(&self.fields).immutable {
            return Err(native_throwable_sdk::unsupported_operation_message(Some(
                &"ArrayMap is immutable".encode_utf16().collect::<Vec<_>>(),
            )));
        }
        // Native arrays belong to their actual Arc loans. No retired array
        // is repurposed for another Map's K/V, even when capacities are 4/8.
        // The original fallible allocation and hashes-before-values prefix stay.
        let hashes = Ints::new(capacity)?;
        let old = { std::mem::replace(&mut lock(&self.fields).hashes, hashes) };
        drop(old);
        let array = Elements::new(capacity.wrapping_shl(1))?;
        let old = { std::mem::replace(&mut lock(&self.fields).array, array) };
        drop(old);
        Ok(())
    }
    fn empty_arrays(&self, size: Option<i32>) -> Result<(Arc<Ints>, Arc<Elements>)> {
        let (hashes, array) = storage::empty();
        let mut fields = lock(&self.fields);
        let old = (
            std::mem::replace(&mut fields.hashes, hashes),
            std::mem::replace(&mut fields.array, array),
        );
        if let Some(size) = size {
            fields.size = size;
        }
        Ok(old)
    }
    /// Original clear publishes size/empty arrays before releasing old storage.
    /// Native lifetime boundary: a captured private backing array retains its
    /// own values until its last actual loan ends. Java's 4/8 cache instead
    /// overwrites its header/slots and may repurpose it for another Map. That
    /// VM optimization is removed; no snapshot, retired-data CME or weak/strong
    /// count gate replaces it. Live field reads and original structural checks
    /// remain at their original points; all final release follows field guards.
    pub fn clear(&self) -> Result<()> {
        let size = self.size();
        if size > 0 {
            let (hashes, array) = self.empty_arrays(Some(0))?;
            drop((hashes, array));
        }
        if self.size() > 0 {
            Err(cme())
        } else {
            Ok(())
        }
    }
    /// Original erase captures mArray and N, clears in ascending order, then size.
    pub fn erase(&self) -> Result<()> {
        if self.size() > 0 {
            let n = self.size().wrapping_shl(1);
            let array = self.array();
            for i in 0..n {
                drop(array.set(i, None)?);
            }
            lock(&self.fields).size = 0;
        }
        Ok(())
    }
    /// Original ensureCapacity allocation/copy order and final size comparison.
    pub fn ensure_capacity(&self, minimum: i32) -> Result<()> {
        let size = self.size();
        if (self.hashes().len() as i64) < i64::from(minimum) {
            let (old_hashes, old_array) = self.arrays();
            self.allocate(minimum)?;
            if self.size() > 0 {
                Ints::copy(&old_hashes, 0, &self.hashes(), 0, size)?;
                Elements::copy(&old_array, 0, &self.array(), 0, size.wrapping_shl(1))?;
            }
            drop((old_hashes, old_array));
        }
        if size != self.size() {
            Err(cme())
        } else {
            Ok(())
        }
    }
    fn binary_search(&self, size: i32, hash: i32) -> Result<i32> {
        // Only this primitive array's bounds failure occurs here. The original
        // binarySearchHashes catches AIOOBE and replaces it with CME.
        concurrent_access(self.hashes().search(size, hash))
    }
    fn raw(&self, index: i32) -> Result<Option<Element>> {
        self.array().get(index)
    }
    fn index_by(&self, hash: i32, matches: impl Fn(i32) -> Result<bool>) -> Result<i32> {
        let n = self.size();
        if n == 0 {
            return Ok(!0);
        }
        let index = self.binary_search(n, hash)?;
        if index < 0 {
            return Ok(index);
        }
        if matches(index)? {
            return Ok(index);
        }
        let mut end = index.wrapping_add(1);
        while end < n && concurrent_access(self.hashes().get(end))? == hash {
            if matches(end)? {
                return Ok(end);
            }
            end = end.wrapping_add(1);
        }
        let mut i = index.wrapping_sub(1);
        while i >= 0 && concurrent_access(self.hashes().get(i))? == hash {
            if matches(i)? {
                return Ok(i);
            }
            i = i.wrapping_sub(1);
        }
        Ok(!end)
    }
    fn index_hashed(&self, key: Option<&Element>, hash: i32) -> Result<i32> {
        self.index_by(hash, |index| {
            let stored = concurrent_access(self.raw(index.wrapping_shl(1)))?;
            match key {
                None => Ok(stored.is_none()),
                Some(key) => operations::key_equals(self.key_plan, key, stored.as_ref()),
            }
        })
    }
    /// Existing Native UTF-16 value-borrowed String query on an ordinary map.
    /// It neither constructs a String nor supplies object identity from text.
    pub fn string_index(&self, units: &[u16]) -> Result<i32> {
        // The typed Utf16String entry point proves this canonical K.
        let hash = native_core_oj::native_java_lang_string::value_hash_code(units);
        self.index_by(hash, |index| {
            match concurrent_access(self.raw(index.wrapping_shl(1)))? {
                Some(key) => key.borrow(|key| Ok(unsafe { key.utf16() == units })),
                None => Ok(false),
            }
        })
    }
    /// Original key hash virtual occurs BEFORE indexOf snapshots mSize.
    pub fn index_of_key(&self, key: Option<&Element>) -> Result<i32> {
        let hash = key
            .map(|key| operations::key_hash(self.key_plan, key))
            .transpose()?
            .unwrap_or(0);
        self.index_hashed(key, hash)
    }
    /// Original linear search retains the captured array, with live slots and N.
    pub fn index_of_value(&self, value: Option<&Element>, compare: EqualsPlan) -> Result<i32> {
        let n = self.size().wrapping_mul(2);
        let array = self.array();
        let mut i = 1;
        while i < n {
            let slot = array.get(i)?;
            if match value {
                None => slot.is_none(),
                Some(value) => operations::value_equals(compare, value, slot.as_ref())?,
            } {
                return Ok(i >> 1);
            }
            i = i.wrapping_add(2);
        }
        Ok(-1)
    }
    /// Original containsKey.
    pub fn contains_key(&self, key: Option<&Element>) -> Result<bool> {
        Ok(self.index_of_key(key)? >= 0)
    }
    /// Original containsValue.
    pub fn contains_value(&self, value: Option<&Element>, compare: EqualsPlan) -> Result<bool> {
        Ok(self.index_of_value(value, compare)? >= 0)
    }
    /// Original nullable get uses the current array after key comparison returns.
    pub fn get(&self, key: Option<&Element>) -> Result<Option<Element>> {
        let i = self.index_of_key(key)?;
        if i >= 0 {
            self.raw(i.wrapping_shl(1).wrapping_add(1))
        } else {
            Ok(None)
        }
    }
    fn upper(&self, index: i32) -> Result<()> {
        if index >= self.size()
            && crate::native_util_config::throw_exception_for_upper_array_out_of_bounds()
        {
            Err(native_throwable_sdk::array_index_out_of_bounds(index))
        } else {
            Ok(())
        }
    }
    /// Original keyAt with the target-SDK gate then physical Element[] bounds.
    pub fn key_at(&self, index: i32) -> Result<Option<Element>> {
        self.upper(index)?;
        self.raw(index.wrapping_shl(1))
    }
    /// Original valueAt, including initialized spare slots for older targets.
    pub fn value_at(&self, index: i32) -> Result<Option<Element>> {
        self.upper(index)?;
        self.raw(index.wrapping_shl(1).wrapping_add(1))
    }
    /// Original setValueAt. Returned handle retains the SAME replaced object.
    pub fn set_value_at(&self, index: i32, value: Option<Element>) -> Result<Option<Element>> {
        self.upper(index)?;
        let index = index.wrapping_shl(1).wrapping_add(1);
        let old = self.raw(index)?;
        drop(self.array().set(index, value)?);
        Ok(old)
    }
    /// Original put captures size BEFORE hashCode, rechecks after allocations,
    /// copies full old physical capacity, and commits size after both slots.
    pub fn put(&self, key: Option<Element>, value: Option<Element>) -> Result<Option<Element>> {
        let size = self.size();
        let hash = key
            .as_ref()
            .map(|key| operations::key_hash(self.key_plan, key))
            .transpose()?
            .unwrap_or(0);
        let index = self.index_hashed(key.as_ref(), hash)?;
        if index >= 0 {
            let index = index.wrapping_shl(1).wrapping_add(1);
            let old = concurrent_access(self.raw(index))?;
            drop(concurrent_access(self.array().set(index, value))?);
            return Ok(old);
        }
        let index = !index;
        if i64::from(size) >= self.hashes().len() as i64 {
            let n = if size >= 8 {
                size.wrapping_add(size >> 1)
            } else if size >= 4 {
                8
            } else {
                4
            };
            let (hashes, array) = self.arrays();
            self.allocate(n)?;
            if size != self.size() {
                return Err(cme());
            }
            if self.hashes().len() > 0 {
                concurrent_access(Ints::copy(
                    &hashes,
                    0,
                    &self.hashes(),
                    0,
                    hashes.len() as i32,
                ))?;
                concurrent_access(Elements::copy(
                    &array,
                    0,
                    &self.array(),
                    0,
                    array.len() as i32,
                ))?;
            }
            drop((hashes, array));
        }
        if index < size {
            let hashes = self.hashes();
            concurrent_access(Ints::copy(
                &hashes,
                index,
                &hashes,
                index.wrapping_add(1),
                size.wrapping_sub(index),
            ))?;
            let array = self.array();
            concurrent_access(Elements::copy(
                &array,
                index.wrapping_shl(1),
                &array,
                index.wrapping_add(1).wrapping_shl(1),
                self.size().wrapping_sub(index).wrapping_shl(1),
            ))?;
        }
        if size != self.size() || i64::from(index) >= self.hashes().len() as i64 {
            return Err(cme());
        }
        concurrent_access(self.hashes().set(index, hash))?;
        drop(concurrent_access(
            self.array().set(index.wrapping_shl(1), key),
        )?);
        drop(concurrent_access(
            self.array()
                .set(index.wrapping_shl(1).wrapping_add(1), value),
        )?);
        {
            let mut fields = lock(&self.fields);
            fields.size = fields.size.wrapping_add(1);
        }
        Ok(None)
    }
    /// Original hidden append; the warning and fallback still invoke put's hash.
    pub fn append(&self, key: Option<Element>, value: Option<Element>) -> Result<()> {
        let mut index = self.size();
        let hash = key
            .as_ref()
            .map(|key| operations::key_hash(self.key_plan, key))
            .transpose()?
            .unwrap_or(0);
        if i64::from(index) >= self.hashes().len() as i64 {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Array is full".encode_utf16().collect::<Vec<_>>(),
            )));
        }
        if index > 0 && self.hashes().get(index.wrapping_sub(1))? > hash {
            super::diagnostic::append_warning(
                hash,
                self.hashes().get(index.wrapping_sub(1))?,
                index,
            )?;
            drop(self.put(key, value)?);
            return Ok(());
        }
        lock(&self.fields).size = index.wrapping_add(1);
        self.hashes().set(index, hash)?;
        index = index.wrapping_shl(1);
        drop(self.array().set(index, key)?);
        drop(self.array().set(index.wrapping_add(1), value)?);
        Ok(())
    }
    /// Original same-hash duplicate validation and key text on its IAE branch.
    pub fn validate(&self, key_text: native_array_map_data_abi::TextPlan) -> Result<()> {
        let n = self.size();
        if n <= 1 {
            return Ok(());
        }
        let mut hash = self.hashes().get(0)?;
        let mut base = 0;
        for i in 1..n {
            let next = self.hashes().get(i)?;
            if next != hash {
                hash = next;
                base = i;
                continue;
            }
            let cur = self.raw(i.wrapping_shl(1))?;
            let mut j = i.wrapping_sub(1);
            while j >= base {
                let prev = self.raw(j.wrapping_shl(1))?;
                let same = match (&cur, &prev) {
                    (None, None) => true,
                    (Some(a), b) => {
                        operations::key_equals_with_shortcut(self.key_plan, a, b.as_ref(), true)?
                    }
                    _ => false,
                };
                if same {
                    let mut message = "Duplicate key in ArrayMap: "
                        .encode_utf16()
                        .collect::<Vec<_>>();
                    let mut append = |text: Option<&[u16]>| -> Result<()> {
                        let text = text.unwrap_or(&[110, 117, 108, 108]);
                        message
                            .try_reserve(text.len())
                            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                        message.extend_from_slice(text);
                        Ok(())
                    };
                    match &cur {
                        None => append(None)?,
                        Some(cur) => operations::with_text(key_text, cur, append)?,
                    }
                    return Err(native_throwable_sdk::illegal_argument_message(Some(
                        &message,
                    )));
                }
                j = j.wrapping_sub(1);
            }
        }
        Ok(())
    }
    /// Original RawMap overload, preserving the vacant fast copy and live keyAt/valueAt loop.
    pub fn put_all_array(&self, source: Option<&Self>) -> Result<()> {
        let source = source.ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to read from field 'int android.util.ArrayMap.mSize' on a null object reference".encode_utf16().collect::<Vec<_>>())))?;
        let n = source.size();
        self.ensure_capacity(self.size().wrapping_add(n))?;
        if self.size() == 0 {
            if n > 0 {
                Ints::copy(&source.hashes(), 0, &self.hashes(), 0, n)?;
                Elements::copy(&source.array(), 0, &self.array(), 0, n.wrapping_shl(1))?;
                lock(&self.fields).size = n;
            }
        } else {
            for i in 0..n {
                let key = source.key_at(i)?;
                let value = source.value_at(i)?;
                drop(self.put(key, value)?);
            }
        }
        Ok(())
    }
    /// Original Map overload after its size has been read at the caller's
    /// actual expression point. Entry/iterator getters remain live calls.
    pub(super) fn put_all_entries(
        &self,
        total: i32,
        source: &dyn crate::native_map_collections::BorrowedEntries<super::collection_owner::Member>,
    ) -> Result<()> {
        self.ensure_capacity(total)?;
        source.with_iterator(&mut |iterator| {
            while iterator.has_next()? {
                iterator.with_next(&mut |entry| {
                    let entry = entry.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let key = entry.key()?.map(|member| member.value);
                    let value = entry.value()?.map(|member| member.value);
                    drop(self.put(key, value)?);
                    Ok(true)
                })?;
            }
            Ok(true)
        })?;
        Ok(())
    }
    /// Original remove delegates to removeAt only after indexOfKey succeeds.
    pub fn remove(&self, key: Option<&Element>) -> Result<Option<Element>> {
        let index = self.index_of_key(key)?;
        if index >= 0 {
            self.remove_at(index)
        } else {
            Ok(None)
        }
    }
    /// Original removeAt physical-index/error prefix and two shrink paths.
    pub fn remove_at(&self, index: i32) -> Result<Option<Element>> {
        self.upper(index)?;
        let old = self.raw(index.wrapping_shl(1).wrapping_add(1))?;
        let size = self.size();
        let nsize;
        if size <= 1 {
            let (hashes, array) = self.empty_arrays(None)?;
            drop((hashes, array));
            nsize = 0;
        } else {
            nsize = size.wrapping_sub(1);
            let capacity = self.hashes().len();
            if capacity > 8 && i64::from(self.size()) < (capacity / 3) as i64 {
                let n = if size > 8 {
                    size.wrapping_add(size >> 1)
                } else {
                    8
                };
                let (hashes, array) = self.arrays();
                self.allocate(n)?;
                if size != self.size() {
                    return Err(cme());
                }
                if index > 0 {
                    Ints::copy(&hashes, 0, &self.hashes(), 0, index)?;
                    Elements::copy(&array, 0, &self.array(), 0, index.wrapping_shl(1))?;
                }
                if index < nsize {
                    Ints::copy(
                        &hashes,
                        index.wrapping_add(1),
                        &self.hashes(),
                        index,
                        nsize.wrapping_sub(index),
                    )?;
                    Elements::copy(
                        &array,
                        index.wrapping_add(1).wrapping_shl(1),
                        &self.array(),
                        index.wrapping_shl(1),
                        nsize.wrapping_sub(index).wrapping_shl(1),
                    )?;
                }
                // Original shrink branch does not call freeArrays.
                drop((hashes, array));
            } else {
                if index < nsize {
                    let hashes = self.hashes();
                    Ints::copy(
                        &hashes,
                        index.wrapping_add(1),
                        &hashes,
                        index,
                        nsize.wrapping_sub(index),
                    )?;
                    let array = self.array();
                    Elements::copy(
                        &array,
                        index.wrapping_add(1).wrapping_shl(1),
                        &array,
                        index.wrapping_shl(1),
                        nsize.wrapping_sub(index).wrapping_shl(1),
                    )?;
                }
                drop(self.array().set(nsize.wrapping_shl(1), None)?);
                drop(
                    self.array()
                        .set(nsize.wrapping_shl(1).wrapping_add(1), None)?,
                );
            }
        }
        if size != self.size() {
            return Err(cme());
        }
        lock(&self.fields).size = nsize;
        Ok(old)
    }
    /// Cached key hashes plus live values from the captured actual arrays.
    /// Original identity/size prefix and live loop; catches only NPE/CCE.
    pub(super) fn equals(&self, source: Option<&dyn Lookup>, plan: EqualsPlan) -> Result<bool> {
        let Some(source) = source else { return Ok(false); };
        if source.same_map(self) {
            return Ok(true);
        }
        if self.size() != source.size()? {
            return Ok(false);
        }
        let result = (|| {
            let mut i: i32 = 0;
            while i < self.size() {
                let key = self.key_at(i)?;
                let mine = self.value_at(i)?;
                let same = source.get(key.as_ref(), &mut |theirs| match mine.as_ref() {
                    Some(mine) => {
                        mine.borrow(|mine| operations::equal_borrowed(plan, mine, theirs, false))
                    }
                    None if theirs.is_some() => Ok(false),
                    None => source.contains(key.as_ref()),
                })?;
                if !same {
                    return Ok(false);
                }
                i = i.wrapping_add(1);
            }
            Ok(true)
        })();
        match result {
            Err(error)
                if native_throwable_sdk::has_catch_membership(
                    &error,
                    native_throwable_sdk::CatchMembership::NullPointer,
                ) || native_throwable_sdk::has_catch_membership(
                    &error,
                    native_throwable_sdk::CatchMembership::ClassCast,
                ) =>
            {
                Ok(false)
            }
            result => result,
        }
    }
    pub fn hash_code(&self, hash: HashPlan) -> Result<i32> {
        let (hashes, array) = self.arrays();
        let size = self.size();
        let mut result = 0i32;
        for i in 0..size {
            let value = array.get(i.wrapping_shl(1).wrapping_add(1))?;
            let value_hash = value
                .as_ref()
                .map(|v| operations::value_hash(hash, v))
                .transpose()?
                .unwrap_or(0);
            result = result.wrapping_add(hashes.get(i)? ^ value_hash);
        }
        Ok(result)
    }
    pub fn to_string(
        &self,
        key_text: native_array_map_data_abi::TextPlan,
        value_text: native_array_map_data_abi::TextPlan,
    ) -> Result<Vec<u16>> {
        let mut output = Vec::new();
        let size = self.size();
        if size <= 0 {
            output
                .try_reserve_exact(2)
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            output.extend_from_slice(&[123, 125]);
            return Ok(output);
        }
        // Original StringBuilder(mSize * 28) prefix, represented by native
        // UTF16 storage rather than an additional String/Builder object.
        let capacity = size.wrapping_mul(28);
        if capacity < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &capacity.to_string().encode_utf16().collect::<Vec<_>>(),
            )));
        }
        output
            .try_reserve_exact(capacity as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let mut append = |text: Option<&[u16]>| -> Result<()> {
            let text = text.unwrap_or(&[110, 117, 108, 108]);
            output
                .try_reserve(text.len())
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            output.extend_from_slice(text);
            Ok(())
        };
        append(Some(&[123]))?;
        let mut index = 0;
        while index < self.size() {
            if index > 0 {
                append(Some(&[44, 32]))?;
            }
            let key = self.key_at(index)?;
            match key {
                Some(key) if key.is_map(self) => {
                    append(Some(&[40, 116, 104, 105, 115, 32, 77, 97, 112, 41]))?
                }
                Some(key) => operations::with_text(key_text, &key, &mut append)?,
                None => append(None)?,
            }
            append(Some(&[61]))?;
            let value = self.value_at(index)?;
            match value {
                Some(value) if value.is_map(self) => {
                    append(Some(&[40, 116, 104, 105, 115, 32, 77, 97, 112, 41]))?
                }
                Some(value) => operations::with_text(value_text, &value, &mut append)?,
                None => append(None)?,
            }
            index = index.wrapping_add(1);
        }
        append(Some(&[125]))?;
        Ok(output)
    }
    /// Original forEach snapshots size and checks it before each action.
    pub fn for_each(
        &self,
        action: Option<&mut dyn FnMut(Option<Element>, Option<Element>) -> Result<()>>,
    ) -> Result<()> {
        let action = action.ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(
                &"action must not be null".encode_utf16().collect::<Vec<_>>(),
            ))
        })?;
        let size = self.size();
        for i in 0..size {
            if size != self.size() {
                return Err(cme());
            }
            let key = self.key_at(i)?;
            let value = self.value_at(i)?;
            action(key, value)?;
        }
        Ok(())
    }
    /// Original LHS array capture occurs before the live callback arguments.
    pub fn replace_all(
        &self,
        function: Option<
            &mut dyn FnMut(Option<Element>, Option<Element>) -> Result<Option<Element>>,
        >,
    ) -> Result<()> {
        let function = function.ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(
                &"function must not be null"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            ))
        })?;
        let size = self.size();
        let result = (|| {
            for i in 0..size {
                let index = i.wrapping_shl(1).wrapping_add(1);
                let target = self.array();
                let key = self.raw(i.wrapping_shl(1))?;
                let value = self.raw(index)?;
                let replacement = function(key, value)?;
                drop(target.set(index, replacement)?);
            }
            Ok(())
        })();
        if let Err(error) = result {
            if native_throwable_sdk::has_catch_membership(
                &error,
                native_throwable_sdk::CatchMembership::ArrayIndexOutOfBounds,
            ) {
                return Err(cme());
            }
            return Err(error);
        }
        if size != self.size() {
            Err(cme())
        } else {
            Ok(())
        }
    }
}
