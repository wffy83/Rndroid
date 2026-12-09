// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/SparseArray.java
//   Copyright (C) 2006 The Android Open Source Project

//! android.util.SparseArray.java and the sparse owners' private key/slot helpers.
//! T::clone retains the SAME object nonvirtually; it must never copy a payload.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::object_values::{backing, Slots, Values};
use crate::native_sparse_array::{array_bounds, builder_failure, grown_size};
use native_handler_runtime::CallbackFailure;
use std::sync::{atomic::AtomicI32, Arc, Mutex, MutexGuard};
/// An erased Object slot. DELETED remains a real distinct Object, including
/// legacy backing-array reads after gc; it is never silently changed to null.
#[derive(Clone, Debug)]
pub enum SparseValue<T> {
    /// A live null mapping or physical unused null slot.
    Null,
    /// The original class-local private sentinel Object.
    Deleted,
    /// The same object handle, never a cloned object.
    Value(T),
}
impl<T> SparseValue<T> {
    fn into_value(self) -> Option<T> {
        if let Self::Value(v) = self {
            Some(v)
        } else {
            None
        }
    }
    fn from_nullable(v: Option<T>) -> Self {
        v.map_or(Self::Null, Self::Value)
    }
}
impl<T: Clone> SparseValue<&T> {
    /// Clone the same object handle while preserving null and sentinel slots.
    pub fn cloned(self) -> SparseValue<T> {
        match self {
            Self::Null => SparseValue::Null,
            Self::Deleted => SparseValue::Deleted,
            Self::Value(v) => SparseValue::Value(v.clone()),
        }
    }
}
mod sealed {
    pub trait Key {}
    impl Key for i32 {}
    impl Key for i64 {}
}
/// Only the two original Android sparse key widths are admitted.
pub trait SparseKey: sealed::Key + Copy + Default + Ord + std::fmt::Display {
    #[doc(hidden)]
    fn as_long(self) -> i64;
    #[doc(hidden)]
    fn deleted_hash() -> i32;
    #[doc(hidden)]
    fn binary_search(a: &[Self], size: i32, key: Self) -> i32;
    #[doc(hidden)]
    fn insert(a: &mut Vec<Self>, size: i32, at: i32, v: Self) -> Result<(), CallbackFailure>;
    #[doc(hidden)]
    fn append(a: &mut Vec<Self>, size: i32, v: Self) -> Result<(), CallbackFailure>;
}
impl SparseKey for i32 {
    fn as_long(self) -> i64 {
        i64::from(self)
    }
    fn deleted_hash() -> i32 {
        static HASH: AtomicI32 = AtomicI32::new(0);
        native_core_oj::native_java_lang_object::identity_hash_code(&HASH)
    }
    fn binary_search(a: &[Self], size: i32, key: Self) -> i32 {
        crate::native_container_helpers::binary_search_int(a, size, key)
    }
    fn insert(a: &mut Vec<Self>, s: i32, i: i32, v: Self) -> Result<(), CallbackFailure> {
        crate::native_growing_array_utils::insert_int(a, s, i, v)
    }
    fn append(a: &mut Vec<Self>, s: i32, v: Self) -> Result<(), CallbackFailure> {
        crate::native_growing_array_utils::append_int(a, s, v)
    }
}
impl SparseKey for i64 {
    fn as_long(self) -> i64 {
        self
    }
    fn deleted_hash() -> i32 {
        static HASH: AtomicI32 = AtomicI32::new(0);
        native_core_oj::native_java_lang_object::identity_hash_code(&HASH)
    }
    fn binary_search(a: &[Self], size: i32, key: Self) -> i32 {
        crate::native_container_helpers::binary_search_long(a, size, key)
    }
    fn insert(a: &mut Vec<Self>, s: i32, i: i32, v: Self) -> Result<(), CallbackFailure> {
        crate::native_growing_array_utils::insert_long(a, s, i, v)
    }
    fn append(a: &mut Vec<Self>, s: i32, v: Self) -> Result<(), CallbackFailure> {
        crate::native_growing_array_utils::append_long(a, s, v)
    }
}
/// One original container's fields. No synchronization is added to the Java owner;
/// shared entry points take the caller's existing short storage lock.
///
/// Holding table:
/// - keys / member / original fixed key array / successful growth or container end.
/// - values / member / SAME fixed Object[] allocation / growth or owner end.
/// - old_values / synchronous strong loan / SAME original array across clear Drop / RETURN.
/// Growth copies object handles to a NEW array and preserves pinned old slots.
/// clear pins old array+n, nulls each slot without owner/data guards across Drop,
/// then commits size/garbage last, without an O(n) retirement allocation.
/// Returned handles are independent external holds; clone must clone an object handle,
/// never the object or arbitrary callback code. Arc/Rc are the intended native handles.
/// Old values are returned for retirement after caller storage guards end. RAII releases
/// removed objects earlier than Java's later GC; affected consumers retain their own
/// escaping handles, and component teardown remains the original owner's responsibility.
/// Identity hash uses the shared CoreOj Object lazy field; clone starts a fresh identity.
pub struct ObjectSparseArray<T, K: SparseKey> {
    keys: Vec<K>,
    values: Values<T>,
    size: i32,
    garbage: bool,
    identity_hash: AtomicI32,
}
impl<T: Clone> Default for ObjectSparseArray<T, i32> {
    fn default() -> Self {
        Self::new()
    }
}
impl<T: Clone> ObjectSparseArray<T, i32> {
    /// SparseArray() delegates to capacity zero.
    pub fn new() -> Self {
        Self::empty()
    }
    /// Original capacity constructor, preserving class-specific allocation order.
    pub fn try_with_capacity(capacity: i32) -> Result<Self, CallbackFailure> {
        let mut result = Self::empty();
        // SparseArray's object allocation precedes its int allocation.
        result.values = backing(Slots::Object(allocate(capacity)?));
        result.keys = allocate(capacity)?;
        Ok(result)
    }
    /// Original SparseArray.set alias, including nullable mapping values.
    pub fn set(&mut self, key: i32, value: Option<T>) -> Result<Option<T>, CallbackFailure> {
        self.put_nullable(key, value)
    }
    /// Original contains calls indexOfKey and therefore compacts pending deletions.
    pub fn contains(&mut self, key: i32) -> bool {
        self.index_of_key(key) >= 0
    }
    /// Original removeReturnOld preserves deferred compaction and returns the removed object.
    pub fn remove_return_old(&mut self, key: i32) -> Option<T> {
        self.delete(key)
    }
    /// Original allocation-free range removal for an exclusively owned instance.
    /// Shared owners use remove_at_range_shared to retire outside their field loan.
    pub fn remove_at_range(&mut self, index: i32, size: i32) -> Result<(), CallbackFailure> {
        let end = self.size.min(index.wrapping_add(size));
        for i in index..end {
            let removed = self.remove_at(i)?;
            drop(removed);
        }
        Ok(())
    }
    /// Objects.equals, including identity short-circuit and left-directed equals.
    /// Raw arrays are reread after each callback; the original captured size is retained.
    pub fn content_equals_shared(
        array: &Arc<Mutex<Self>>,
        other: Option<&Arc<Mutex<Self>>>,
        mut same: impl FnMut(&T, &T) -> bool,
        mut equals: impl FnMut(&T, &SparseValue<T>) -> Result<bool, CallbackFailure>,
    ) -> Result<bool, CallbackFailure>
    where
        T: Clone,
    {
        let Some(other) = other else {
            return Ok(false);
        };
        let size = lock(array).api_size();
        if size != lock(other).api_size() {
            return Ok(false);
        }
        for index in 0..size {
            let key = lock(array).raw_key(index)?;
            let other_key = lock(other).raw_key(index)?;
            if key != other_key {
                return Ok(false);
            }
            let value = lock(array).raw_value(index)?;
            let other_value = lock(other).raw_value(index)?;
            let equal = match (&value, &other_value) {
                (SparseValue::Null, SparseValue::Null)
                | (SparseValue::Deleted, SparseValue::Deleted) => true,
                (SparseValue::Value(a), SparseValue::Value(b)) if same(a, b) => true,
                (SparseValue::Value(a), _) => equals(a, &other_value)?,
                _ => false,
            };
            if !equal {
                return Ok(false);
            }
        }
        Ok(true)
    }
    /// Original contentHashCode captures size once and reads each live backing slot before its callback.
    pub fn content_hash_code_shared(
        array: &Arc<Mutex<Self>>,
        mut hash: impl FnMut(&T) -> Result<i32, CallbackFailure>,
    ) -> Result<i32, CallbackFailure>
    where
        T: Clone,
    {
        let size = lock(array).api_size();
        let mut result = 0_i32;
        for index in 0..size {
            let key = lock(array).raw_key(index)?;
            let value = lock(array).raw_value(index)?;
            result = result.wrapping_mul(31).wrapping_add(key);
            let value_hash = match &value {
                SparseValue::Null => 0,
                SparseValue::Deleted => <i32 as SparseKey>::deleted_hash(),
                SparseValue::Value(v) => hash(v)?,
            };
            result = result.wrapping_mul(31).wrapping_add(value_hash);
        }
        Ok(result)
    }
}
impl<T: Clone, K: SparseKey> ObjectSparseArray<T, K> {
    fn empty() -> Self {
        Self {
            keys: Vec::new(),
            values: backing(Slots::Object(Vec::new())),
            size: 0,
            garbage: false,
            identity_hash: AtomicI32::new(0),
        }
    }
    /// Original Object.equals uses same live allocation, not content equality.
    pub fn object_equals(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
    /// Stable hash of this allocation; unaffected by content, with a fresh lazy slot in a clone.
    pub fn object_hash_code(&self) -> i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.identity_hash)
    }
    /// Private raw mSize access for existing storage consumers; API size is api_size.
    pub fn size(&self) -> usize {
        self.size.max(0) as usize
    }
    /// Original signed API size after its pending-garbage compaction gate.
    pub fn api_size(&mut self) -> i32 {
        self.compact();
        self.size
    }
    /// Nonnegative native index/count projection after original gc gate.
    pub fn size_compacted(&mut self) -> usize {
        self.api_size().max(0) as usize
    }
    /// Original pending-deletion flag without triggering compaction.
    pub fn has_garbage(&self) -> bool {
        self.garbage
    }
    /// Physical key and object array lengths, independent of the logical size.
    pub fn backing_capacity(&self) -> (usize, usize) {
        (self.keys.len(), lock(&self.values).len())
    }
    fn check_upper(&self, index: i32) -> Result<(), CallbackFailure> {
        if index >= self.size && crate::native_util_config::throw_exception_for_upper_array_out_of_bounds()
        {
            Err(native_throwable_sdk::array_index_out_of_bounds(index))
        } else {
            Ok(())
        }
    }
    fn raw_key(&self, index: i32) -> Result<K, CallbackFailure> {
        self.keys
            .get(index as usize)
            .copied()
            .ok_or_else(|| array_bounds(self.keys.len(), index))
    }
    fn raw_value(&self, index: i32) -> Result<SparseValue<T>, CallbackFailure> {
        let values = lock(&self.values);
        values
            .get(index as usize)
            .ok_or_else(|| array_bounds(values.len(), index))
    }
    fn replace(
        &mut self,
        index: i32,
        incoming: SparseValue<T>,
    ) -> Result<Option<T>, CallbackFailure> {
        Ok(lock(&self.values).replace(index, incoming)?.into_value())
    }
    /// Raw storage helper retained for consumers already proven free of pending garbage.
    pub fn key_at(&self, index: i32) -> Result<K, CallbackFailure> {
        self.check_upper(index)?;
        self.raw_key(index)
    }
    /// Original keyAt checks old size, compacts, then reads without a second size check.
    pub fn key_at_compacted(&mut self, index: i32) -> Result<K, CallbackFailure> {
        self.check_upper(index)?;
        self.compact();
        self.raw_key(index)
    }
    /// Erased valueAt preserves the real DELETED sentinel at legacy/backing indices.
    pub fn erased_value_at(&mut self, index: i32) -> Result<SparseValue<T>, CallbackFailure> {
        self.check_upper(index)?;
        self.compact();
        self.raw_value(index)
    }
    /// Same original valueAt projection, with null and DELETED preserved. The
    /// declaring consumer performs its real cast only after this method returns.
    pub fn value_at_compacted(&mut self, index: i32) -> Result<SparseValue<T>, CallbackFailure> {
        self.erased_value_at(index)
    }
    /// Erased raw storage read for no-garbage consumers. Typed casts remain at
    /// the declaring consumer; this method never invents a target class.
    pub fn value_at(&self, index: i32) -> Result<SparseValue<T>, CallbackFailure> {
        self.check_upper(index)?;
        self.raw_value(index)
    }
    /// Original setValueAt with its pre-compaction bounds check; return old handle for lock-free retirement.
    pub fn set_value_at(
        &mut self,
        index: i32,
        value: Option<T>,
    ) -> Result<Option<T>, CallbackFailure> {
        self.check_upper(index)?;
        self.compact();
        self.replace(index, SparseValue::from_nullable(value))
    }

    fn find(&self, key: K) -> Result<usize, usize> {
        let index = K::binary_search(&self.keys, self.size, key);
        if index >= 0 {
            Ok(index as usize)
        } else {
            Err((!index) as usize)
        }
    }
    /// Original get never compacts. Returned handles retain the SAME nullable object.
    pub fn get(&self, key: K) -> Option<T> {
        self.find(key).ok().and_then(|i| {
            self.raw_value(i as i32)
                .expect("valid SparseArray search prefix")
                .into_value()
        })
    }
    /// Live null is distinct from missing/DELETED, which returns the retained default.
    pub fn get_or(&self, key: K, default: Option<&T>) -> Option<T> {
        match self.find(key) {
            Ok(i) => match self
                .raw_value(i as i32)
                .expect("valid SparseArray search prefix")
            {
                SparseValue::Deleted => default.cloned(),
                value => value.into_value(),
            },
            Err(_) => default.cloned(),
        }
    }
    /// Native membership including a live null mapping, without gc.
    pub fn has_live_key(&self, key: K) -> bool {
        self.find(key).ok().is_some_and(|i| {
            !matches!(
                self.raw_value(i as i32).expect("valid prefix"),
                SparseValue::Deleted
            )
        })
    }
    /// Original nonnull put, returning any replaced object for retirement outside caller guards.
    pub fn put(&mut self, key: K, value: T) -> Result<Option<T>, CallbackFailure> {
        self.put_nullable(key, Some(value))
    }
    /// Original nullable put preserves reusable DELETED, full-array gc and key-before-value failure prefixes.
    pub fn put_nullable(&mut self, key: K, value: Option<T>) -> Result<Option<T>, CallbackFailure> {
        let mut index = match self.find(key) {
            Ok(i) => return self.replace(i as i32, SparseValue::from_nullable(value)),
            Err(i) => i,
        };
        if index < self.size() && matches!(self.raw_value(index as i32)?, SparseValue::Deleted) {
            self.keys[index] = key;
            return self.replace(index as i32, SparseValue::from_nullable(value));
        }
        if self.garbage && self.size() >= self.keys.len() {
            self.compact();
            index = self.find(key).unwrap_or_else(|i| i);
        }
        // The key field assignment commits before object allocation can fail.
        K::insert(&mut self.keys, self.size, index as i32, key)?;
        let retired = self.insert_value(index, SparseValue::from_nullable(value))?;
        self.size = self.size.wrapping_add(1);
        Ok(retired)
    }
    fn insert_value(
        &mut self,
        index: usize,
        value: SparseValue<T>,
    ) -> Result<Option<T>, CallbackFailure> {
        let size = self.size();
        let old = self.values.clone();
        let len = lock(&old).len();
        if size < len {
            if index > size {
                return Err(array_bounds(len, index as i32));
            }
            let mut values = lock(&old);
            values.rotate_right(index, size);
            Ok(values.replace(index as i32, value)?.into_value())
        } else {
            let mut next = lock(&old).allocate_like(grown_size(size)? as i32)?;
            {
                let source = lock(&old);
                next.copy_from(0, &source, 0, index);
                next.replace(index as i32, value)?;
                next.copy_from(index + 1, &source, index, len - index);
            }
            self.values = backing(next);
            Ok(None)
        }
    }
    /// Original nonnull append, including put fallback for unsorted/duplicate keys.
    pub fn append(&mut self, key: K, value: T) -> Result<Option<T>, CallbackFailure> {
        self.append_nullable(key, Some(value))
    }
    /// Original nullable append commits key growth before value growth, then increments size.
    pub fn append_nullable(
        &mut self,
        key: K,
        value: Option<T>,
    ) -> Result<Option<T>, CallbackFailure> {
        if self.size != 0 && key <= self.raw_key(self.size.wrapping_sub(1))? {
            return self.put_nullable(key, value);
        }
        if self.garbage && self.size() >= self.keys.len() {
            self.compact();
        }
        K::append(&mut self.keys, self.size, key)?;
        let size = self.size();
        let old = self.values.clone();
        let len = lock(&old).len();
        let retired = if size < len {
            self.replace(size as i32, SparseValue::from_nullable(value))?
        } else {
            let mut next = lock(&old).allocate_like(grown_size(size)? as i32)?;
            {
                let source = lock(&old);
                next.copy_from(0, &source, 0, size);
            }
            next.replace(size as i32, SparseValue::from_nullable(value))?;
            self.values = backing(next);
            None
        };
        self.size = self.size.wrapping_add(1);
        Ok(retired)
    }
    /// Original delete marks DELETED and mGarbage without changing mSize; return removed handle.
    pub fn delete(&mut self, key: K) -> Option<T> {
        let i = self.find(key).ok()?;
        if matches!(
            self.raw_value(i as i32).expect("valid prefix"),
            SparseValue::Deleted
        ) {
            return None;
        }
        let old = self
            .replace(i as i32, SparseValue::Deleted)
            .expect("valid Object[] slot");
        self.garbage = true;
        old
    }
    /// Original alias for delete.
    pub fn remove(&mut self, key: K) -> Option<T> {
        self.delete(key)
    }
    /// Original removeAt checks old size and marks the physical slot without triggering gc.
    pub fn remove_at(&mut self, index: i32) -> Result<Option<T>, CallbackFailure> {
        self.check_upper(index)?;
        if matches!(self.raw_value(index)?, SparseValue::Deleted) {
            return Ok(None);
        }
        let old = self.replace(index, SparseValue::Deleted)?;
        self.garbage = true;
        Ok(old)
    }
    /// Stable original move/null loop. Only Null/DELETED targets are overwritten.
    pub fn compact(&mut self) {
        if !self.garbage {
            return;
        }
        let mut output = 0;
        let mut values = lock(&self.values);
        for index in 0..self.size() {
            if !matches!(
                values.get(index).expect("valid prefix"),
                SparseValue::Deleted
            ) {
                if index != output {
                    self.keys[output] = self.keys[index];
                    let moved = values
                        .replace(index as i32, SparseValue::Null)
                        .expect("valid source");
                    let prior = values
                        .replace(output as i32, moved)
                        .expect("valid destination");
                    debug_assert!(
                        !matches!(prior, SparseValue::Value(_)),
                        "gc only overwrites null/DELETED"
                    );
                }
                output += 1;
            }
        }
        self.garbage = false;
        self.size = output as i32;
    }
    /// Original indexOfKey compacts then returns binary-search index or complemented insertion position.
    pub fn index_of_key(&mut self, key: K) -> i32 {
        self.compact();
        match self.find(key) {
            Ok(i) => i as i32,
            Err(i) => !(i as i32),
        }
    }
    /// Identity predicate is an allocation comparison, never equals or a value comparison.
    pub fn index_of_value(
        &mut self,
        value: Option<&T>,
        mut same: impl FnMut(&T, &T) -> bool,
    ) -> i32 {
        self.compact();
        for i in 0..self.size() {
            let matches = match (value, &self.raw_value(i as i32).expect("valid prefix")) {
                (None, SparseValue::Null) => true,
                (Some(a), SparseValue::Value(b)) => same(a, b),
                _ => false,
            };
            if matches {
                return i as i32;
            }
        }
        -1
    }
    /// Original left-directed equals search, rereading live mSize and array after each callback.
    pub fn index_of_value_by_value_shared(
        array: &Arc<Mutex<Self>>,
        value: Option<&T>,
        mut equals: impl FnMut(&T, &SparseValue<T>) -> Result<bool, CallbackFailure>,
    ) -> Result<i32, CallbackFailure>
    where
        T: Clone,
    {
        lock(array).compact();
        let mut index = 0;
        loop {
            if index >= lock(array).size {
                return Ok(-1);
            }
            let candidate = lock(array).raw_value(index)?;
            let found = match value {
                None => matches!(candidate, SparseValue::Null),
                Some(v) => equals(v, &candidate)?,
            };
            if found {
                return Ok(index);
            }
            index += 1;
        }
    }
    /// Iterates the SAME physical backing without gc, snapshots or object copies.
    /// Each result is only a cheap retained object handle; no data loan escapes.
    pub fn resident_values(&self) -> impl Iterator<Item = T> {
        let values = self.values.clone();
        (0..self.size())
            .filter_map(move |index| lock(&values).get(index).and_then(SparseValue::into_value))
    }
    /// Original shallow clone copies keys before values; handles retain identity, container identity is new.
    pub fn try_clone(&self) -> Result<Self, CallbackFailure>
    where
        T: Clone,
    {
        let mut keys = Vec::new();
        keys.try_reserve_exact(self.keys.len())
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        keys.extend_from_slice(&self.keys);
        let old = self.values.clone();
        let len = lock(&old).len();
        let mut values = lock(&old).allocate_like(len as i32)?;
        values.copy_from(0, &lock(&old), 0, len);
        Ok(Self {
            keys,
            values: backing(values),
            size: self.size,
            garbage: self.garbage,
            identity_hash: AtomicI32::new(0),
        })
    }
    /// Original allocation-free clear for an exclusively owned direct instance.
    /// Shared owners use clear_shared/clear_with to end their field guard before Drop.
    pub fn clear(&mut self) -> Result<(), CallbackFailure> {
        let old = self.values.clone();
        super::object_values::clear(&old, self.size)?;
        self.size = 0;
        self.garbage = false;
        Ok(())
    }
    /// Original clear with short owner loans and lock-free per-slot final retirement.
    pub fn clear_shared(array: &Mutex<Self>) -> Result<(), CallbackFailure> {
        Self::clear_with(|operation| operation(&mut lock(array)))
    }
    /// Accesses one fixed original instance through its enclosing native fields.
    /// access invokes its operation exactly once, ends its field guard before
    /// RETURN and never replaces the instance. Capture old Object[]/n, null in
    /// order with no allocation/guard across Drop, then commit size/garbage LAST.
    pub fn clear_with(
        mut access: impl FnMut(&mut dyn FnMut(&mut Self)),
    ) -> Result<(), CallbackFailure> {
        let mut captured = None;
        access(&mut |fields| captured = Some((fields.values.clone(), fields.size)));
        let (old, n) = captured.expect("same fixed original instance accessor");
        super::object_values::clear(&old, n)?;
        access(&mut |fields| {
            fields.size = 0;
            fields.garbage = false;
        });
        Ok(())
    }
    /// Original range captures its wrapping end once, then removes each current
    /// index in order and retires it outside the existing owner field lock.
    pub fn remove_at_range_shared(
        array: &Mutex<Self>,
        index: i32,
        size: i32,
    ) -> Result<(), CallbackFailure> {
        let end = lock(array).size.min(index.wrapping_add(size));
        for i in index..end {
            let removed = lock(array).remove_at(i)?;
            drop(removed);
        }
        Ok(())
    }
    /// Full toString. is_self compares the value's same-live-container handle, avoiding
    /// recursion without adding an owning self edge. Callbacks run with no storage guard.
    pub fn to_string_shared(
        array: &Arc<Mutex<Self>>,
        is_self: impl FnMut(&T) -> bool,
        mut element: impl FnMut(&T) -> Result<Vec<u16>, CallbackFailure>,
    ) -> Result<Vec<u16>, CallbackFailure>
    where
        T: Clone,
    {
        Self::to_string_nullable_shared(array, is_self, |value| element(value).map(Some))
    }
    /// Original virtual toString may return null; each same object loan stays
    /// alive through append while the original array fields remain reentrant.
    pub fn to_string_nullable_shared(
        array: &Arc<Mutex<Self>>,
        mut is_self: impl FnMut(&T) -> bool,
        mut element: impl FnMut(&T) -> Result<Option<Vec<u16>>, CallbackFailure>,
    ) -> Result<Vec<u16>, CallbackFailure> {
        if lock(array).api_size() <= 0 {
            return Ok(vec![123, 125]);
        }
        let size = lock(array).size;
        let builder = native_core_oj::native_string_builder::StringBuilder::with_capacity(
            size.wrapping_mul(28),
        )
        .map_err(builder_failure)?;
        builder.append_char(123).map_err(builder_failure)?;
        let mut index = 0;
        loop {
            if index >= lock(array).size {
                break;
            }
            if index > 0 {
                builder
                    .append_utf16(Some(&[44, 32]))
                    .map_err(builder_failure)?;
            }
            let key = lock(array).key_at_compacted(index)?;
            let key = native_core_oj::native_long_sdk_owner::decimal_string(key.as_long())?;
            builder.append_utf16(Some(&key)).map_err(builder_failure)?;
            builder.append_char(61).map_err(builder_failure)?;
            let value = {
                let mut fields = lock(array);
                fields.check_upper(index)?;
                fields.compact();
                fields.raw_value(index)?
            };
            let text = match &value {
                SparseValue::Null => None,
                SparseValue::Deleted => Some(
                    native_core_oj::native_java_lang_object::default_to_string(
                        "java.lang.Object",
                        K::deleted_hash(),
                    )
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?,
                ),
                SparseValue::Value(v) if is_self(v) => Some("(this Map)".encode_utf16().collect()),
                SparseValue::Value(v) => element(v)?,
            };
            builder
                .append_utf16(text.as_deref())
                .map_err(builder_failure)?;
            index += 1;
        }
        builder.append_char(125).map_err(builder_failure)?;
        let text = builder.string_value().map_err(builder_failure)?;
        Ok(Arc::try_unwrap(text).expect("fresh nonempty unpublished StringBuilder result"))
    }
    /// Existing consumers' statically non-self element path.
    pub fn object_to_string_shared(
        array: &Arc<Mutex<Self>>,
        element: impl FnMut(&T) -> Result<Vec<u16>, CallbackFailure>,
    ) -> Result<Vec<u16>, CallbackFailure>
    where
        T: Clone,
    {
        Self::to_string_shared(array, |_| false, element)
    }
}
impl<T> Default for SparseValue<T> {
    fn default() -> Self {
        Self::Null
    }
}
pub(super) fn allocate<T: Default>(capacity: i32) -> Result<Vec<T>, CallbackFailure> {
    if capacity < 0 {
        return Err(native_throwable_sdk::negative_array_size_message(Some(
            &capacity.to_string().encode_utf16().collect::<Vec<_>>(),
        )));
    }
    let mut values = Vec::new();
    values
        .try_reserve_exact(capacity as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    values.resize_with(capacity as usize, T::default);
    Ok(values)
}
fn lock<T>(array: &Mutex<T>) -> MutexGuard<'_, T> {
    array
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Only LongSparseArray.StringParcelling's original Parcel calls. Implemented by
/// the Parcel owner using its real BorrowedParcel; no new wire format or registry.
/// Int/scalar and array calls keep original Parcel exceptions and read positions.
pub trait StringParcel {
    /// Original Parcel.writeInt, preserving write errors and committed prefix.
    fn write_int(&mut self, value: i32) -> Result<(), CallbackFailure>;
    /// Writes the FULL physical key array, including unused capacity.
    fn write_long_array(&mut self, values: &[i64]) -> Result<(), CallbackFailure>;
    /// Original Parcel.writeStringArray of nullable UTF-16 String handles in order.
    fn write_string_array(
        &mut self,
        values: &[Option<Arc<Vec<u16>>>],
    ) -> Result<(), CallbackFailure>;
    /// Original Parcel.readInt, preserving native defaults and cursor movement.
    fn read_int(&mut self) -> Result<i32, CallbackFailure>;
    /// Original Parcel.createLongArray: malformed length returns null after length only.
    fn create_long_array(&mut self) -> Result<Option<Vec<i64>>, CallbackFailure>;
    /// Original Parcel.createStringArray with nullable UTF-16 strings and allocation/read failures.
    fn create_string_array(
        &mut self,
    ) -> Result<Option<Vec<Option<Arc<Vec<u16>>>>>, CallbackFailure>;
}
