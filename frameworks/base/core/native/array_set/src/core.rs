// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/ArraySet.java
//   Copyright (C) 2013 The Android Open Source Project

//! Complete ArraySet algorithm. The element's original owner supplies class
//! virtuals; identity mode takes its actual identity-hash operation explicitly.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::storage::{self, Fields};
use super::{lock, CallbackFailure};
use crate::native_map_collections::{self as collections, Collection, Cursor, Set, TypedArray};
use std::sync::{atomic::AtomicI32, Arc, Mutex};
pub type Result<T> = std::result::Result<T, CallbackFailure>;
/// Actual nonnull key.hashCode (or the real owner System.identityHashCode).
pub type Hash<T> = fn(&T) -> Result<i32>;
/// Actual receiver-directed key.equals, including a nullable argument.
pub type Equals<T> = fn(&T, Option<&T>) -> Result<bool>;
fn bounds(length: usize, index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}")
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}
fn cme() -> CallbackFailure {
    native_throwable_sdk::concurrent_modification_failure()
}
fn npe() -> CallbackFailure {
    native_throwable_sdk::null_pointer_failure()
}
fn upper(size: i32, index: i32) -> Result<()> {
    if index >= size && crate::native_util_config::throw_exception_for_upper_array_out_of_bounds() {
        Err(native_throwable_sdk::array_index_out_of_bounds(index))
    } else {
        Ok(())
    }
}
/// fields / members / this original Set's physical arrays and nullable elements / mutation or owner end.
/// class_hash / external call declaration / actual element hashCode in its resident owner image / Set end.
/// identity_hash / external call declaration / actual identity hash in the same owner / Set end.
/// equals / external call declaration / receiver-directed actual equals / Set end.
/// identity / scalar / this actual ArraySet Object's lazy identity hash slot / Set end.
///
/// No Send bound is imposed on T. Only physically cleared allocations enter the
/// original class's 4/8 caches. Native element handles are Arc<T>, not value copies.
pub struct ArraySet<T> {
    fields: Mutex<Fields<T>>,
    class_hash: Hash<T>,
    identity_hash: Option<Hash<T>>,
    equals: Equals<T>,
    identity: AtomicI32,
}
impl<T: 'static> ArraySet<T> {
    /// Original default zero-capacity, non-identity constructor.
    pub fn new(hash: Hash<T>, equals: Equals<T>) -> Self {
        Self {
            fields: Mutex::new(Fields::empty()),
            class_hash: hash,
            identity_hash: None,
            equals,
            identity: AtomicI32::new(0),
        }
    }
    /// Original capacity constructor; negative capacity is NegativeArraySizeException.
    pub fn with_capacity(capacity: i32, hash: Hash<T>, equals: Equals<T>) -> Result<Self> {
        let set = Self::new(hash, equals);
        if capacity != 0 {
            set.ensure_allocation(capacity)?;
        }
        Ok(set)
    }
    /// Original hidden identity constructor. The real element owner provides
    /// identity_hash; no pointer truncation, per-put identity or String runtime.
    pub fn with_identity_hash(
        capacity: i32,
        class_hash: Hash<T>,
        identity_hash: Hash<T>,
        equals: Equals<T>,
    ) -> Result<Self> {
        let mut set = Self::with_capacity(capacity, class_hash, equals)?;
        set.identity_hash = Some(identity_hash);
        Ok(set)
    }
    /// Original ArraySet(ArraySet), retaining the same elements and cached hashes.
    pub fn copy_of(source: Option<&Self>, hash: Hash<T>, equals: Equals<T>) -> Result<Self> {
        let result = Self::new(hash, equals);
        if let Some(source) = source {
            result.add_all_set(source)?;
        }
        Ok(result)
    }
    /// Original nullable array constructor, adding each same original object.
    pub fn from_array(
        values: Option<&[Option<Arc<T>>]>,
        hash: Hash<T>,
        equals: Equals<T>,
    ) -> Result<Self> {
        let result = Self::new(hash, equals);
        if let Some(values) = values {
            for value in values {
                result.add(value.clone())?;
            }
        }
        Ok(result)
    }
    /// Original nullable Collection constructor.
    pub fn from_collection(
        values: Option<&dyn Collection<Arc<T>>>,
        hash: Hash<T>,
        equals: Equals<T>,
    ) -> Result<Self> {
        let result = Self::new(hash, equals);
        if let Some(values) = values {
            result.add_all_collection(Some(values))?;
        }
        Ok(result)
    }
    /// Original mSize.
    pub fn size(&self) -> i32 {
        lock(&self.fields).size
    }
    /// Original size <= 0, including a failed reentrant compaction prefix.
    pub fn is_empty(&self) -> bool {
        self.size() <= 0
    }
    /// Original physical capacity, independent of size.
    pub fn capacity(&self) -> usize {
        lock(&self.fields).hashes.len()
    }
    /// Actual same live Set allocation token, not Object.hashCode.
    pub fn identity_token(&self) -> usize {
        self as *const Self as usize
    }
    /// Original Object identity for this same Set instance.
    pub fn original_identity_hash_code(&self) -> i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.identity)
    }
    fn ensure_allocation(&self, n: i32) -> Result<()> {
        let mut old = None;
        let result = lock(&self.fields).alloc(n, &mut old);
        storage::retire(old);
        result
    }
    /// Original clear resets fields before cache insertion/final element release.
    pub fn clear(&self) -> Result<()> {
        let old = {
            let mut fields = lock(&self.fields);
            if fields.size != 0 {
                Some(std::mem::replace(&mut *fields, Fields::empty()))
            } else {
                None
            }
        };
        storage::retire(old);
        if self.size() != 0 {
            Err(cme())
        } else {
            Ok(())
        }
    }
    /// Original ensureCapacity, including its final size check.
    pub fn ensure_capacity(&self, minimum: i32) -> Result<()> {
        let size = self.size();
        let mut old = None;
        let result = (|| {
            let mut fields = lock(&self.fields);
            if fields.hashes.len() < (minimum as i64).max(0) as usize {
                fields.alloc(minimum, &mut old)?;
                if fields.size > 0 {
                    let before = old.as_ref().unwrap();
                    let count = fields.size;
                    copy_hashes(&before.hashes, 0, &mut fields.hashes, 0, count)?;
                    copy_slots(&before.slots, 0, &mut fields.slots, 0, count)?;
                }
            }
            if fields.size != size {
                return Err(cme());
            }
            Ok(())
        })();
        storage::retire(old);
        result
    }
    fn hash(&self, value: Option<&Arc<T>>) -> Result<i32> {
        value.map_or(Ok(0), |v| {
            (self.identity_hash.unwrap_or(self.class_hash))(v)
        })
    }
    fn raw(&self, index: i32) -> Result<Option<Arc<T>>> {
        let fields = lock(&self.fields);
        fields
            .slots
            .get(index as usize)
            .cloned()
            .ok_or_else(|| bounds(fields.slots.len(), index))
    }
    fn hash_at(&self, index: i32) -> Result<i32> {
        let fields = lock(&self.fields);
        fields
            .hashes
            .get(index as usize)
            .copied()
            .ok_or_else(|| bounds(fields.hashes.len(), index))
    }
    fn equal(&self, key: Option<&Arc<T>>, candidate: Option<&Arc<T>>) -> Result<bool> {
        match key {
            None => Ok(candidate.is_none()),
            Some(key) => (self.equals)(key, candidate.map(Arc::as_ref)),
        }
    }
    fn index_with_hash(&self, key: Option<&Arc<T>>, hash: i32) -> Result<i32> {
        self.index_by(hash, |candidate| self.equal(key, candidate))
    }
    // Borrowed native-value queries use the same original algorithm without
    // manufacturing another boxed Integer/String object just to look it up.
    pub(super) fn index_by(
        &self,
        hash: i32,
        mut equal: impl FnMut(Option<&Arc<T>>) -> Result<bool>,
    ) -> Result<i32> {
        let n = self.size();
        if n == 0 {
            return Ok(!0);
        }
        let index = {
            let fields = lock(&self.fields);
            let mut lo = 0_i32;
            let mut hi = n.wrapping_sub(1);
            let mut found = None;
            while lo <= hi {
                let mid = ((lo.wrapping_add(hi) as u32) >> 1) as i32;
                let Some(value) = fields.hashes.get(mid as usize) else {
                    return Err(cme());
                };
                if *value < hash {
                    lo = mid.wrapping_add(1);
                } else if *value > hash {
                    hi = mid.wrapping_sub(1);
                } else {
                    found = Some(mid);
                    break;
                }
            }
            found.unwrap_or(!lo)
        };
        if index < 0 {
            return Ok(index);
        }
        if equal(self.raw(index)?.as_ref())? {
            return Ok(index);
        }
        let mut end = index.wrapping_add(1);
        while end < n && self.hash_at(end)? == hash {
            if equal(self.raw(end)?.as_ref())? {
                return Ok(end);
            }
            end = end.wrapping_add(1);
        }
        let mut i = index.wrapping_sub(1);
        while i >= 0 && self.hash_at(i)? == hash {
            if equal(self.raw(i)?.as_ref())? {
                return Ok(i);
            }
            i = i.wrapping_sub(1);
        }
        Ok(!end)
    }
    /// Original indexOf/null path; query hash runs once before lookup.
    pub fn index_of(&self, key: Option<&Arc<T>>) -> Result<i32> {
        let hash = self.hash(key)?;
        self.index_with_hash(key, hash)
    }
    /// Original contains.
    pub fn contains(&self, key: Option<&Arc<T>>) -> Result<bool> {
        Ok(self.index_of(key)? >= 0)
    }
    /// Original valueAt, using the one process UtilConfig target policy.
    pub fn value_at(&self, index: i32) -> Result<Option<Arc<T>>> {
        upper(self.size(), index)?;
        self.raw(index)
    }
    /// Original valueAtUnchecked still performs the real physical array access.
    pub fn value_at_unchecked(&self, index: i32) -> Result<Option<Arc<T>>> {
        self.raw(index)
    }
    /// Original add retains the first equal resident, and uses cached hash order.
    pub fn add(&self, value: Option<Arc<T>>) -> Result<bool> {
        let size = self.size();
        let hash = self.hash(value.as_ref())?;
        let index = self.index_with_hash(value.as_ref(), hash)?;
        if index >= 0 {
            return Ok(false);
        }
        let index = !index;
        let mut old = None;
        let result = (|| {
            let mut fields = lock(&self.fields);
            if i64::from(size) >= fields.hashes.len() as i64 {
                let n = if size >= 8 {
                    size.wrapping_add(size >> 1)
                } else if size >= 4 {
                    8
                } else {
                    4
                };
                fields.alloc(n, &mut old)?;
                if fields.size != size {
                    return Err(cme());
                }
                let before = old.as_ref().unwrap();
                let hn = before.hashes.len() as i32;
                let an = before.slots.len() as i32;
                copy_hashes(&before.hashes, 0, &mut fields.hashes, 0, hn)?;
                copy_slots(&before.slots, 0, &mut fields.slots, 0, an)?;
            }
            if index < size {
                copy_hashes_same(&mut fields.hashes, index, index + 1, size - index)?;
                copy_slots_same(&mut fields.slots, index, index + 1, size - index)?;
            }
            if fields.size != size || index as usize >= fields.hashes.len() {
                return Err(cme());
            }
            fields.hashes[index as usize] = hash;
            let length = fields.slots.len();
            let target = fields
                .slots
                .get_mut(index as usize)
                .ok_or_else(|| bounds(length, index))?;
            debug_assert!(target.is_none());
            *target = value;
            fields.size = fields.size.wrapping_add(1);
            Ok(true)
        })();
        storage::retire(old);
        result
    }
    /// Original append. Descending hashes use add; DEBUG=false emits no warning.
    pub fn append(&self, value: Option<Arc<T>>) -> Result<()> {
        let index = self.size();
        let hash = self.hash(value.as_ref())?;
        if i64::from(index) >= self.capacity() as i64 {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Array is full".encode_utf16().collect::<Vec<_>>(),
            )));
        }
        if index > 0 && self.hash_at(index - 1)? > hash {
            self.add(value)?;
            return Ok(());
        }
        let retired;
        {
            let mut fields = lock(&self.fields);
            if fields.size != index {
                return Err(cme());
            }
            fields.size = index.wrapping_add(1);
            let n = fields.hashes.len();
            *fields
                .hashes
                .get_mut(index as usize)
                .ok_or_else(|| bounds(n, index))? = hash;
            let n = fields.slots.len();
            retired = std::mem::replace(
                fields
                    .slots
                    .get_mut(index as usize)
                    .ok_or_else(|| bounds(n, index))?,
                value,
            );
        }
        drop(retired);
        Ok(())
    }
    /// Original addAll(ArraySet) fast-copies cached hashes into an empty target.
    pub fn add_all_set(&self, source: &Self) -> Result<()> {
        let n = source.size();
        self.ensure_capacity(self.size().wrapping_add(n))?;
        if self.size() == 0 {
            if n > 0 {
                if std::ptr::eq(self, source) {
                    return Ok(());
                }
                let copy = |target: &mut Fields<T>, source: &Fields<T>| -> Result<()> {
                    if target.size != 0 {
                        return Err(cme());
                    }
                    copy_hashes(&source.hashes, 0, &mut target.hashes, 0, n)?;
                    copy_slots(&source.slots, 0, &mut target.slots, 0, n)?;
                    target.size = n;
                    Ok(())
                };
                if self.identity_token() < source.identity_token() {
                    let mut target = lock(&self.fields);
                    let source = lock(&source.fields);
                    copy(&mut target, &source)?;
                } else {
                    let source = lock(&source.fields);
                    let mut target = lock(&self.fields);
                    copy(&mut target, &source)?;
                }
            }
        } else {
            for i in 0..n {
                self.add(source.value_at(i)?)?;
            }
        }
        Ok(())
    }
    /// Original remove(Object).
    pub fn remove(&self, value: Option<&Arc<T>>) -> Result<bool> {
        let index = self.index_of(value)?;
        if index < 0 {
            return Ok(false);
        }
        drop(self.remove_at(index)?);
        Ok(true)
    }
    /// Original removeAt, including old-target spare-slot behavior.
    pub fn remove_at(&self, index: i32) -> Result<Option<Arc<T>>> {
        upper(self.size(), index)?;
        let size = self.size();
        let value = self.raw(index)?;
        if size <= 1 {
            self.clear()?;
            return Ok(value);
        }
        let nsize = size.wrapping_sub(1);
        let mut old = None;
        let mut removed = None;
        let result = (|| {
            let mut fields = lock(&self.fields);
            if should_shrink(fields.size, fields.hashes.len()) {
                let n = shrunken(fields.size);
                fields.alloc(n, &mut old)?;
                let before = old.as_ref().unwrap();
                if index > 0 {
                    copy_hashes(&before.hashes, 0, &mut fields.hashes, 0, index)?;
                    copy_slots(&before.slots, 0, &mut fields.slots, 0, index)?;
                }
                if index < nsize {
                    copy_hashes(
                        &before.hashes,
                        index + 1,
                        &mut fields.hashes,
                        index,
                        nsize - index,
                    )?;
                    copy_slots(
                        &before.slots,
                        index + 1,
                        &mut fields.slots,
                        index,
                        nsize - index,
                    )?;
                }
            } else {
                if index < nsize {
                    removed = fields.slots[index as usize].take();
                    copy_hashes_same(&mut fields.hashes, index + 1, index, nsize - index)?;
                    copy_slots_same(&mut fields.slots, index + 1, index, nsize - index)?;
                }
                let n = fields.slots.len();
                let tail = fields
                    .slots
                    .get_mut(nsize as usize)
                    .ok_or_else(|| bounds(n, nsize))?
                    .take();
                if removed.is_none() {
                    removed = tail;
                }
            }
            if fields.size != size {
                return Err(cme());
            }
            fields.size = nsize;
            Ok(())
        })();
        storage::retire(old);
        drop(removed);
        result.map(|()| value)
    }
    /// Original removeAll(ArraySet) compares size, not individual remove results.
    pub fn remove_all_set(&self, source: &Self) -> Result<bool> {
        let n = source.size();
        let size = self.size();
        for i in 0..n {
            self.remove(source.value_at(i)?.as_ref())?;
        }
        Ok(size != self.size())
    }
    /// Original live-size in-place predicate compaction; failures keep its prefix.
    pub fn remove_if(
        &self,
        mut predicate: Option<&mut dyn FnMut(Option<&Arc<T>>) -> Result<bool>>,
    ) -> Result<bool> {
        if self.size() == 0 {
            return Ok(false);
        }
        let mut replace = 0_i32;
        let mut removed = 0_i32;
        let mut i = 0_i32;
        while i < self.size() {
            let value = self.raw(i)?;
            if predicate.as_mut().ok_or_else(npe)?(value.as_ref())? {
                removed = removed.wrapping_add(1);
            } else {
                if replace != i {
                    let value = self.raw(i)?;
                    let old = {
                        let mut fields = lock(&self.fields);
                        let n = fields.slots.len();
                        std::mem::replace(
                            fields
                                .slots
                                .get_mut(replace as usize)
                                .ok_or_else(|| bounds(n, replace))?,
                            value,
                        )
                    };
                    drop(old);
                    let hash = self.hash_at(i)?;
                    let mut fields = lock(&self.fields);
                    let n = fields.hashes.len();
                    *fields
                        .hashes
                        .get_mut(replace as usize)
                        .ok_or_else(|| bounds(n, replace))? = hash;
                }
                replace = replace.wrapping_add(1);
            }
            i = i.wrapping_add(1);
        }
        if removed == 0 {
            return Ok(false);
        }
        if removed == self.size() {
            self.clear()?;
            return Ok(true);
        }
        {
            let mut fields = lock(&self.fields);
            fields.size = fields.size.wrapping_sub(removed);
        }
        let shrink = {
            let fields = lock(&self.fields);
            should_shrink(fields.size, fields.hashes.len())
        };
        if shrink {
            let mut old = None;
            let result = (|| {
                let mut fields = lock(&self.fields);
                let n = shrunken(fields.size);
                fields.alloc(n, &mut old)?;
                let before = old.as_ref().unwrap();
                let size = fields.size;
                copy_hashes(&before.hashes, 0, &mut fields.hashes, 0, size)?;
                copy_slots(&before.slots, 0, &mut fields.slots, 0, size)?;
                Ok(())
            })();
            drop(old);
            result?;
        } else {
            let mut i = self.size();
            loop {
                let old = {
                    let mut fields = lock(&self.fields);
                    if i64::from(i) >= fields.slots.len() as i64 {
                        break;
                    }
                    let length = fields.slots.len();
                    fields
                        .slots
                        .get_mut(i as usize)
                        .ok_or_else(|| bounds(length, i))?
                        .take()
                };
                drop(old);
                i = i.wrapping_add(1);
            }
        }
        Ok(true)
    }
    /// Original live-size forEach; null always throws before iteration.
    pub fn for_each(
        &self,
        action: Option<&mut dyn FnMut(Option<Arc<T>>) -> Result<()>>,
    ) -> Result<()> {
        let action = action.ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(
                &"action must not be null".encode_utf16().collect::<Vec<_>>(),
            ))
        })?;
        let mut i = 0;
        while i < self.size() {
            action(self.value_at(i)?)?;
            i += 1;
        }
        Ok(())
    }
    /// Original synchronous toArray membership copy, retaining the same objects.
    pub fn snapshot(&self) -> Result<Vec<Option<Arc<T>>>> {
        let fields = lock(&self.fields);
        if fields.size < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &fields.size.to_string().encode_utf16().collect::<Vec<_>>(),
            )));
        }
        let count = fields.size as usize;
        let mut values = Vec::new();
        values
            .try_reserve_exact(count)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let range = range(fields.slots.len(), 0, fields.size)?;
        values.extend(fields.slots[range].iter().cloned());
        Ok(values)
    }
    /// Original Object[] copy, always a new independent element array.
    pub fn to_array(&self) -> Result<collections::ObjectArray<Arc<T>>> {
        let result = collections::ObjectArray::new(self.size())?;
        {
            // The actual Object[] store cannot invoke a user virtual. As with
            // one arraycopy, both bounds are checked before any element copy.
            let fields = lock(&self.fields);
            let source = range(fields.slots.len(), 0, fields.size)?;
            range(result.len() as usize, 0, fields.size)?;
            for (i, value) in fields.slots[source].iter().enumerate() {
                result.store(i as i32, value.clone())?;
            }
        }
        Ok(result)
    }
    /// Original covariant typed arraycopy; stores enforce the actual component type.
    pub fn to_array_into<A: TypedArray<Arc<T>>>(&self, array: Option<&A>) -> Result<A> {
        let array = array.ok_or_else(npe)?;
        let result = if array.len() < self.size() {
            array.new_same_component(self.size())?
        } else {
            array.clone()
        };
        let destination_length = result.len();
        let source = {
            // This is the one explicit arraycopy operation, not a collection
            // iterator/lookup snapshot. Pin its fixed source and count before
            // replacing ANY target member: a target's final native Drop can
            // reenter clear/grow and retire this Set's original physical array.
            let fields = lock(&self.fields);
            let source_range = range(fields.slots.len(), 0, fields.size)?;
            range(destination_length as usize, 0, fields.size)?;
            let mut source = Vec::new();
            source
                .try_reserve_exact(source_range.len())
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            source.extend(fields.slots[source_range].iter().cloned());
            source
        };
        for (i, value) in source.iter().enumerate() {
            result.store(i as i32, value.clone())?;
        }
        if result.len() > self.size() {
            result.store(self.size(), None)?;
        }
        Ok(result)
    }
    /// Original Set.equals: size is OUTSIDE its selected catch block.
    pub fn equals_set(&self, other: Option<&dyn Set<Arc<T>>>) -> Result<bool> {
        let Some(other) = other else {
            return Ok(false);
        };
        self.equals_with(
            self.identity_token() == other.set_identity(),
            || other.size(),
            |value| other.contains(value),
        )
    }
    /// Original Set comparison with a synchronous actual Set interface loan.
    /// The other size call remains outside the selected catch block.
    pub fn equals_with(
        &self,
        same: bool,
        other_size: impl FnOnce() -> Result<i32>,
        mut contains: impl FnMut(Option<&Arc<T>>) -> Result<bool>,
    ) -> Result<bool> {
        if same {
            return Ok(true);
        }
        if self.size() != other_size()? {
            return Ok(false);
        }
        let result = (|| {
            let mut i = 0;
            while i < self.size() {
                let value = self.value_at(i)?;
                if !contains(value.as_ref())? {
                    return Ok(false);
                }
                i += 1;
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
    /// Original sum of CACHED hashes, never re-invokes element hashCode.
    pub fn hash_code(&self) -> Result<i32> {
        let fields = lock(&self.fields);
        let mut result = 0_i32;
        for i in 0..fields.size {
            result = result.wrapping_add(
                *fields
                    .hashes
                    .get(i as usize)
                    .ok_or_else(|| bounds(fields.hashes.len(), i))?,
            );
        }
        Ok(result)
    }
    /// Original toString; the allocating element owner supplies its actual
    /// virtual formatter and self-reference projection, without a class registry.
    pub fn to_string_with(
        &self,
        mut is_self: impl FnMut(&T) -> bool,
        mut text: impl FnMut(Option<&Arc<T>>) -> Result<Option<Vec<u16>>>,
    ) -> Result<Arc<Vec<u16>>> {
        use native_core_oj::native_string_builder::StringBuilder;
        if self.is_empty() {
            return Ok(Arc::new(vec![123, 125]));
        }
        let buffer = StringBuilder::with_capacity(self.size().wrapping_mul(14))
            .map_err(super::objects::builder_failure)?;
        buffer
            .append_char(123)
            .map_err(super::objects::builder_failure)?;
        let mut i = 0;
        while i < self.size() {
            if i > 0 {
                buffer
                    .append_utf16(Some(&[44, 32]))
                    .map_err(super::objects::builder_failure)?;
            }
            let value = self.value_at(i)?;
            if value.as_ref().map_or(false, |v| is_self(v)) {
                buffer
                    .append_utf16(Some(&"(this Set)".encode_utf16().collect::<Vec<_>>()))
                    .map_err(super::objects::builder_failure)?;
            } else {
                let units = text(value.as_ref())?;
                buffer
                    .append_utf16(units.as_deref())
                    .map_err(super::objects::builder_failure)?;
            }
            i += 1;
        }
        buffer
            .append_char(125)
            .map_err(super::objects::builder_failure)?;
        buffer
            .string_value()
            .map_err(super::objects::builder_failure)
    }
    /// Same original ArrayIterator; no second iterator algorithm or unused Map view.
    pub fn iterator(self: &Arc<Self>) -> collections::ArrayIterator<Arc<T>, Self> {
        collections::ArrayIterator::from_accessors(
            self.clone(),
            0,
            Self::size,
            |owner, index, _| owner.raw(index),
            |owner, index| owner.remove_at(index).map(drop),
        )
    }
    /// Collection/Set interface loan to this same original instance.
    pub fn collection(self: &Arc<Self>) -> CollectionRef<T> {
        CollectionRef(self.clone())
    }
    /// Original containsAll(Collection).
    pub fn contains_all(&self, values: Option<&dyn Collection<Arc<T>>>) -> Result<bool> {
        let iterator = values.ok_or_else(npe)?.iterator()?;
        while iterator.has_next()? {
            let value = iterator.next()?;
            if !self.contains(value.as_ref())? {
                return Ok(false);
            }
        }
        Ok(true)
    }
    /// Original addAll(Collection), reserving BEFORE iterator construction.
    pub fn add_all_collection(&self, values: Option<&dyn Collection<Arc<T>>>) -> Result<bool> {
        let size = self.size();
        let values = values.ok_or_else(npe)?;
        self.ensure_capacity(size.wrapping_add(values.size()?))?;
        let iterator = values.iterator()?;
        let mut changed = false;
        while iterator.has_next()? {
            changed |= self.add(iterator.next()?)?;
        }
        Ok(changed)
    }
    /// Original removeAll(Collection), retaining each completed removal on failure.
    pub fn remove_all_collection(&self, values: Option<&dyn Collection<Arc<T>>>) -> Result<bool> {
        let iterator = values.ok_or_else(npe)?.iterator()?;
        let mut changed = false;
        while iterator.has_next()? {
            let value = iterator.next()?;
            changed |= self.remove(value.as_ref())?;
        }
        Ok(changed)
    }
    /// Original reverse-index retainAll(Collection).
    pub fn retain_all(&self, values: Option<&dyn Collection<Arc<T>>>) -> Result<bool> {
        let mut changed = false;
        let mut i = self.size().wrapping_sub(1);
        while i >= 0 {
            let value = self.raw(i)?;
            if !values.ok_or_else(npe)?.contains(value.as_ref())? {
                drop(self.remove_at(i)?);
                changed = true;
            }
            i = i.wrapping_sub(1);
        }
        Ok(changed)
    }
    /// Borrow from a private exclusive native value facade.
    /// # Safety
    /// The facade prevents every mutation for the complete returned borrow.
    pub(super) unsafe fn element_ref(&self, index: usize) -> &T {
        let pointer = {
            let fields = lock(&self.fields);
            Arc::as_ptr(fields.slots[index].as_ref().unwrap())
        };
        &*pointer
    }
}
/// 0 / external hold / same Set and its original elements / last interface loan.
pub struct CollectionRef<T>(Arc<ArraySet<T>>);
impl<T> Clone for CollectionRef<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<T: 'static> Collection<Arc<T>> for CollectionRef<T> {
    fn size(&self) -> Result<i32> {
        Ok(self.0.size())
    }
    fn contains(&self, value: Option<&Arc<T>>) -> Result<bool> {
        self.0.contains(value)
    }
    fn iterator(&self) -> Result<Box<dyn Cursor<Arc<T>>>> {
        Ok(Box::new(self.0.iterator()))
    }
}
impl<T: 'static> Set<Arc<T>> for CollectionRef<T> {
    fn set_identity(&self) -> usize {
        self.0.identity_token()
    }
}
fn should_shrink(size: i32, capacity: usize) -> bool {
    capacity > 8 && (size as i64) < (capacity / 3) as i64
}
fn shrunken(size: i32) -> i32 {
    if size > 8 {
        size.wrapping_add(size >> 1)
    } else {
        8
    }
}
fn range(length: usize, start: i32, count: i32) -> Result<std::ops::Range<usize>> {
    if start < 0 || count < 0 || i64::from(start) + i64::from(count) > length as i64 {
        Err(bounds(length, start.wrapping_add(count)))
    } else {
        Ok(start as usize..(start + count) as usize)
    }
}
fn copy_hashes(source: &[i32], from: i32, target: &mut [i32], to: i32, count: i32) -> Result<()> {
    let from = range(source.len(), from, count)?;
    let to = range(target.len(), to, count)?;
    target[to].copy_from_slice(&source[from]);
    Ok(())
}
fn copy_slots<T>(
    source: &[Option<Arc<T>>],
    from: i32,
    target: &mut [Option<Arc<T>>],
    to: i32,
    count: i32,
) -> Result<()> {
    let from = range(source.len(), from, count)?;
    let to = range(target.len(), to, count)?;
    for (a, b) in target[to].iter_mut().zip(&source[from]) {
        *a = b.clone();
    }
    Ok(())
}
fn copy_hashes_same(values: &mut [i32], from: i32, to: i32, count: i32) -> Result<()> {
    let source = range(values.len(), from, count)?;
    range(values.len(), to, count)?;
    values.copy_within(source, to as usize);
    Ok(())
}
fn copy_slots_same<T>(values: &mut [Option<Arc<T>>], from: i32, to: i32, count: i32) -> Result<()> {
    range(values.len(), from, count)?;
    range(values.len(), to, count)?;
    if to > from {
        for i in (0..count).rev() {
            values[(to + i) as usize] = values[(from + i) as usize].take();
        }
    } else {
        for i in 0..count {
            values[(to + i) as usize] = values[(from + i) as usize].take();
        }
    }
    Ok(())
}
