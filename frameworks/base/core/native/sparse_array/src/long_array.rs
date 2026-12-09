// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/LongSparseArray.java
//   Copyright (C) 2009 The Android Open Source Project

//! android.util.LongSparseArray.java. T is a nonvirtual, cheap retained object
//! handle: Clone keeps the SAME object/code, never clones a payload or invokes
//! application code. No Send/Sync bound or unsafe implementation is added.
//!
//! Holding table:
//! keys / member / original primitive array / field replacement or owner end.
//! values / member / one actual fixed Object[] / replacement or owner end.
//! old_values / synchronous strong array loan / that same allocation / callback
//! traversal RETURN. Growth copies handles to a NEW array and leaves pinned
//! old slots observable. clear captures one original array/n and nulls it in
//! order without allocation, ending all owner/data loans before final release.
//! Returned object handles are independent holds. Instance hash is a fresh
//! lazy Core Object slot; clone copies arrays/handles and resets that slot.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::{array_bounds, builder_failure, SparseValue, StringParcel};
use native_handler_runtime::CallbackFailure;
use std::sync::{atomic::AtomicI32, Arc, Mutex, MutexGuard};
type Result<T> = std::result::Result<T, CallbackFailure>;
use super::object_values::{backing, Slots, Values};
/// Original long-key Object sparse array, with one independently pinnable
/// actual Object[] for original clear/growth/reentrant release semantics.
pub struct LongSparseArray<T> {
    keys: Vec<i64>,
    values: Values<T>,
    size: i32,
    garbage: bool,
    identity_hash: AtomicI32,
}
fn lock<T>(v: &Mutex<T>) -> MutexGuard<'_, T> {
    v.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
fn slots<T>(length: i32) -> Result<Vec<SparseValue<T>>> {
    super::object_array::allocate(length)
}
fn value<T>(value: Option<T>) -> SparseValue<T> {
    value.map_or(SparseValue::Null, SparseValue::Value)
}
fn retired<T>(value: SparseValue<T>) -> Option<T> {
    if let SparseValue::Value(value) = value {
        Some(value)
    } else {
        None
    }
}
impl<T: Clone> LongSparseArray<T> {
    /// Original default constructor delegates to capacity ten.
    pub fn new() -> Result<Self> {
        Self::try_with_capacity(10)
    }
    /// Original long[] allocation, then Object[], with zero-capacity no element allocation.
    pub fn try_with_capacity(capacity: i32) -> Result<Self> {
        let keys = super::scalar_long_array::allocate(capacity)?;
        let values = slots(capacity)?;
        Ok(Self {
            keys,
            values: backing(Slots::Object(values)),
            size: 0,
            garbage: false,
            identity_hash: AtomicI32::new(0),
        })
    }
    /// Original inherited identity equality, never content equality/hash equality.
    pub fn object_equals(&self, other: &Self) -> bool {
        std::ptr::eq(self, other)
    }
    /// Same original lazy shared Core Object identity hash.
    pub fn object_hash_code(&self) -> i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.identity_hash)
    }
    /// Native raw nonnegative count projection; original size() is api_size().
    pub fn size(&self) -> usize {
        self.size.max(0) as usize
    }
    /// Original size with its exact garbage-collection gate and signed result.
    pub fn api_size(&mut self) -> i32 {
        self.compact();
        self.size
    }
    /// Native nonnegative index projection after the original gc gate.
    pub fn size_compacted(&mut self) -> usize {
        self.api_size().max(0) as usize
    }
    /// Original deferred deletion flag, without invoking gc.
    pub fn has_garbage(&self) -> bool {
        self.garbage
    }
    /// Both original physical lengths, independent of logical mSize.
    pub fn backing_capacity(&self) -> (usize, usize) {
        (self.keys.len(), lock(&self.values).len())
    }
    fn upper(&self, index: i32) -> Result<()> {
        if index >= self.size && crate::native_util_config::throw_exception_for_upper_array_out_of_bounds()
        {
            Err(native_throwable_sdk::array_index_out_of_bounds(index))
        } else {
            Ok(())
        }
    }
    fn raw_key(&self, index: i32) -> Result<i64> {
        self.keys
            .get(index as usize)
            .copied()
            .ok_or_else(|| array_bounds(self.keys.len(), index))
    }
    fn raw_value(&self, index: i32) -> Result<SparseValue<T>> {
        let values = lock(&self.values);
        values
            .get(index as usize)
            .ok_or_else(|| array_bounds(values.len(), index))
    }
    fn replace(&mut self, index: i32, value: SparseValue<T>) -> Result<Option<T>> {
        Ok(retired(lock(&self.values).replace(index, value)?))
    }
    /// Original raw key projection for callers already known free of garbage.
    pub fn key_at(&self, index: i32) -> Result<i64> {
        self.upper(index)?;
        self.raw_key(index)
    }
    /// Original keyAt checks OLD size, gc, then actual backing without a second size check.
    pub fn key_at_compacted(&mut self, index: i32) -> Result<i64> {
        self.upper(index)?;
        self.compact();
        self.raw_key(index)
    }
    /// Original erased valueAt returns the SAME object handle, null, or real DELETED.
    pub fn erased_value_at(&mut self, index: i32) -> Result<SparseValue<T>> {
        self.upper(index)?;
        self.compact();
        self.raw_value(index)
    }
    /// Same original valueAt; typed consumers perform their actual cast afterward.
    pub fn value_at_compacted(&mut self, index: i32) -> Result<SparseValue<T>> {
        self.erased_value_at(index)
    }
    /// Raw physical value projection for callers already known free of garbage.
    pub fn value_at(&self, index: i32) -> Result<SparseValue<T>> {
        self.upper(index)?;
        self.raw_value(index)
    }
    /// Original setValueAt pre-gc upper check. Retire the returned old handle after
    /// releasing the caller's owner loan, just as put/delete/removeAt.
    pub fn set_value_at(&mut self, index: i32, value: Option<T>) -> Result<Option<T>> {
        self.upper(index)?;
        self.compact();
        self.replace(index, crate::native_sparse_array::long_array::value(value))
    }
    /// Original get never gc's; malformed MIN mSize keeps its physical AIOOBE.
    pub fn get(&self, key: i64) -> Result<Option<T>> {
        self.get_or(key, None)
    }
    /// Only absent/DELETED returns the retained default; live null returns null.
    pub fn get_or(&self, key: i64, default: Option<&T>) -> Result<Option<T>> {
        let index = super::checked_binary_search(&self.keys, self.size, key)?;
        if index < 0 {
            return Ok(default.cloned());
        }
        Ok(match self.raw_value(index)? {
            SparseValue::Deleted => default.cloned(),
            other => retired(other),
        })
    }
    /// Native live-null membership projection, with the same search failure.
    pub fn has_live_key(&self, key: i64) -> Result<bool> {
        let index = super::checked_binary_search(&self.keys, self.size, key)?;
        Ok(index >= 0 && !matches!(self.raw_value(index)?, SparseValue::Deleted))
    }
    /// Original nonnull put, preserving object identity; returns retired old handle.
    pub fn put(&mut self, key: i64, value: T) -> Result<Option<T>> {
        self.put_nullable(key, Some(value))
    }
    /// Original put: reuse DELETED or gc only when full, commit keys before values.
    /// Caller keeps its independent input handle through operation/retirement RETURN.
    pub fn put_nullable(&mut self, key: i64, incoming: Option<T>) -> Result<Option<T>> {
        let found = super::checked_binary_search(&self.keys, self.size, key)?;
        if found >= 0 {
            return self.replace(found, value(incoming));
        }
        let mut index = !found;
        if index < self.size && matches!(self.raw_value(index)?, SparseValue::Deleted) {
            self.keys[index as usize] = key;
            return self.replace(index, value(incoming));
        }
        if self.garbage && self.size >= self.keys.len() as i32 {
            self.compact();
            index = !super::checked_binary_search(&self.keys, self.size, key)?;
        }
        crate::native_growing_array_utils::insert_long(&mut self.keys, self.size, index, key)?;
        let old = self.insert_value(index, value(incoming))?;
        self.size = self.size.wrapping_add(1);
        Ok(old)
    }
    fn insert_value(&mut self, index: i32, incoming: SparseValue<T>) -> Result<Option<T>> {
        let old = self.values.clone();
        let len = lock(&old).len();
        if self.size.wrapping_add(1) <= len as i32 {
            if index < 0 || self.size < index || self.size < 0 || self.size as usize >= len {
                return Err(array_bounds(len, index));
            }
            let mut values = lock(&old);
            values.rotate_right(index as usize, self.size as usize);
            return Ok(retired(values.replace(index, incoming)?));
        }
        let mut next =
            lock(&old).allocate_like(crate::native_growing_array_utils::grow_size(self.size))?;
        if index < 0 || index as usize > len || index as usize >= next.len() || len + 1 > next.len()
        {
            return Err(array_bounds(len, index));
        }
        {
            let values = lock(&old);
            next.copy_from(0, &values, 0, index as usize);
            next.replace(index, incoming)?;
            next.copy_from(
                index as usize + 1,
                &values,
                index as usize,
                len - index as usize,
            );
        }
        self.values = backing(next);
        Ok(None)
    }
    /// Original append fast path and put fallback. Old pinned arrays remain intact at growth.
    pub fn append(&mut self, key: i64, value: T) -> Result<Option<T>> {
        self.append_nullable(key, Some(value))
    }
    /// Same original nullable append, key field assignment before Object[] growth.
    pub fn append_nullable(&mut self, key: i64, incoming: Option<T>) -> Result<Option<T>> {
        if self.size != 0 && key <= self.raw_key(self.size.wrapping_sub(1))? {
            return self.put_nullable(key, incoming);
        }
        if self.garbage && self.size >= self.keys.len() as i32 {
            self.compact();
        }
        crate::native_growing_array_utils::append_long(&mut self.keys, self.size, key)?;
        let old = self.values.clone();
        let len = lock(&old).len();
        let old_value;
        if self.size.wrapping_add(1) > len as i32 {
            let mut next =
                lock(&old).allocate_like(crate::native_growing_array_utils::grow_size(self.size))?;
            if self.size < 0 || self.size as usize > len || self.size as usize >= next.len() {
                return Err(array_bounds(len, self.size));
            }
            {
                let values = lock(&old);
                next.copy_from(0, &values, 0, self.size as usize);
            }
            next.replace(self.size, value(incoming))?;
            self.values = backing(next);
            old_value = None;
        } else {
            old_value = self.replace(self.size, value(incoming))?;
        }
        self.size = self.size.wrapping_add(1);
        Ok(old_value)
    }
    /// Original delete marks DELETED/garbage without gc; final retirement is external.
    pub fn delete(&mut self, key: i64) -> Result<Option<T>> {
        let index = super::checked_binary_search(&self.keys, self.size, key)?;
        if index < 0 || matches!(self.raw_value(index)?, SparseValue::Deleted) {
            return Ok(None);
        }
        let old = self.replace(index, SparseValue::Deleted)?;
        self.garbage = true;
        Ok(old)
    }
    /// Original exact delete alias.
    pub fn remove(&mut self, key: i64) -> Result<Option<T>> {
        self.delete(key)
    }
    /// Original removeAt checks old upper bound, then marks actual physical slot.
    pub fn remove_at(&mut self, index: i32) -> Result<Option<T>> {
        self.upper(index)?;
        if matches!(self.raw_value(index)?, SparseValue::Deleted) {
            return Ok(None);
        }
        let old = self.replace(index, SparseValue::Deleted)?;
        self.garbage = true;
        Ok(old)
    }
    /// Original stable move/null gc, with no foreign drop while arrays are borrowed.
    pub fn compact(&mut self) {
        if !self.garbage {
            return;
        }
        let mut output = 0;
        let mut values = lock(&self.values);
        for index in 0..self.size.max(0) as usize {
            if !matches!(
                values.get(index).expect("validated LongSparseArray prefix"),
                SparseValue::Deleted
            ) {
                if index != output {
                    self.keys[output] = self.keys[index];
                    let moved = values
                        .replace(index as i32, SparseValue::Null)
                        .expect("gc stores null in a validated slot");
                    let old = values
                        .replace(output as i32, moved)
                        .expect("gc keeps the original component");
                    debug_assert!(
                        !matches!(old, SparseValue::Value(_)),
                        "gc only overwrites null/DELETED"
                    );
                }
                output += 1;
            }
        }
        self.garbage = false;
        self.size = output as i32;
    }
    /// Original indexOfKey compacts then performs its fallible physical search.
    pub fn index_of_key(&mut self, key: i64) -> Result<i32> {
        self.compact();
        super::checked_binary_search(&self.keys, self.size, key)
    }
    /// Original identity search, with null distinguished from missing/DELETED.
    /// same is a pure nonvirtual original-allocation comparison, never equals.
    pub fn index_of_value(
        &mut self,
        value: Option<&T>,
        mut same: impl FnMut(&T, &T) -> bool,
    ) -> i32 {
        self.compact();
        for i in 0..self.size {
            let candidate = self.raw_value(i).expect("validated LongSparseArray prefix");
            if match (value, &candidate) {
                (None, SparseValue::Null) => true,
                (Some(a), SparseValue::Value(b)) => same(a, b),
                _ => false,
            } {
                return i;
            }
        }
        -1
    }
    /// Original left-directed virtual equals, rereading live size/slots after callbacks.
    pub fn index_of_value_by_value_shared(
        array: &Arc<Mutex<Self>>,
        value: Option<&T>,
        mut equals: impl FnMut(&T, &SparseValue<T>) -> Result<bool>,
    ) -> Result<i32> {
        lock(array).compact();
        let mut i = 0;
        loop {
            if i >= lock(array).size {
                return Ok(-1);
            }
            let candidate = lock(array).raw_value(i)?;
            let found = match value {
                None => matches!(candidate, SparseValue::Null),
                Some(value) => equals(value, &candidate)?,
            };
            if found {
                return Ok(i);
            }
            i += 1;
        }
    }
    /// Original removeIf validates filter before reading size, then marks the SAME
    /// current slot after callback reentry. All callback arguments remain retained.
    pub fn remove_if_shared<F>(array: &Arc<Mutex<Self>>, filter: Option<&mut F>) -> Result<()>
    where
        F: FnMut(i64, &SparseValue<T>) -> Result<bool>,
    {
        let filter = filter.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut i = 0;
        loop {
            if i >= lock(array).size {
                break;
            }
            let candidate = lock(array).raw_value(i)?;
            if !matches!(candidate, SparseValue::Deleted) {
                let key = lock(array).raw_key(i)?;
                if filter(key, &candidate)? {
                    let old = {
                        let mut fields = lock(array);
                        let old = fields.replace(i, SparseValue::Deleted)?;
                        fields.garbage = true;
                        old
                    };
                    drop(old);
                }
            }
            i += 1;
        }
        Ok(())
    }
    /// Original clone copies FULL keys before FULL values; payload handles retain identity.
    pub fn try_clone(&self) -> Result<Self> {
        let mut keys = super::scalar_long_array::allocate(self.keys.len() as i32)?;
        keys.copy_from_slice(&self.keys);
        let old = self.values.clone();
        let len = lock(&old).len();
        let mut values = lock(&old).allocate_like(len as i32)?;
        {
            let old = lock(&old);
            values.copy_from(0, &old, 0, len);
        }
        Ok(Self {
            keys,
            values: backing(values),
            size: self.size,
            garbage: self.garbage,
            identity_hash: AtomicI32::new(0),
        })
    }
    /// Original clear for an exclusively owned direct instance. Callers with an
    /// enclosing owner/data guard use clear_shared so final drops can reenter it.
    /// This allocates nothing and captures its actual original Object[]/n.
    pub fn clear(&mut self) -> Result<()> {
        let old = self.values.clone();
        let n = self.size;
        super::object_values::clear(&old, n)?;
        self.size = 0;
        self.garbage = false;
        Ok(())
    }
    /// Original clear on a shared instance: captured old Object[] survives growth
    /// from a final Drop. Each slot nulls BEFORE its old value retires, with no
    /// array/owner guard held, and size/garbage commit only after the whole loop.
    pub fn clear_shared(array: &Arc<Mutex<Self>>) -> Result<()> {
        let (old, n) = {
            let fields = lock(array);
            (fields.values.clone(), fields.size)
        };
        super::object_values::clear(&old, n)?;
        let mut fields = lock(array);
        fields.size = 0;
        fields.garbage = false;
        drop(fields);
        Ok(())
    }
    /// Same original live renderer; this native convenience accepts nonnull virtual text.
    pub fn to_string_shared(
        array: &Arc<Mutex<Self>>,
        is_self: impl FnMut(&T) -> bool,
        mut element: impl FnMut(&T) -> Result<Vec<u16>>,
    ) -> Result<Vec<u16>> {
        Self::to_string_nullable_shared(array, is_self, |value| element(value).map(Some))
    }
    /// Original virtual toString may return null. No owner/array guard crosses it;
    /// its same actual object stays alive until StringBuilder append completes.
    pub fn to_string_nullable_shared(
        array: &Arc<Mutex<Self>>,
        mut is_self: impl FnMut(&T) -> bool,
        mut element: impl FnMut(&T) -> Result<Option<Vec<u16>>>,
    ) -> Result<Vec<u16>> {
        if lock(array).api_size() <= 0 {
            return Ok(vec![123, 125]);
        }
        let size = lock(array).size;
        let buffer = native_core_oj::native_string_builder::StringBuilder::with_capacity(
            size.wrapping_mul(28),
        )
        .map_err(builder_failure)?;
        buffer.append_char(123).map_err(builder_failure)?;
        let mut i = 0;
        loop {
            if i >= lock(array).size {
                break;
            }
            if i > 0 {
                buffer
                    .append_utf16(Some(&[44, 32]))
                    .map_err(builder_failure)?;
            }
            let key = lock(array).key_at_compacted(i)?;
            let key = native_core_oj::native_long_sdk_owner::decimal_string(key)?;
            buffer.append_utf16(Some(&key)).map_err(builder_failure)?;
            buffer.append_char(61).map_err(builder_failure)?;
            let candidate = lock(array).erased_value_at(i)?;
            let text = match &candidate {
                SparseValue::Null => None,
                SparseValue::Deleted => Some(
                    native_core_oj::native_java_lang_object::default_to_string(
                        "java.lang.Object",
                        <i64 as super::SparseKey>::deleted_hash(),
                    )
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?,
                ),
                SparseValue::Value(value) if is_self(value) => {
                    Some("(this Map)".encode_utf16().collect())
                }
                SparseValue::Value(value) => element(value)?,
            };
            buffer
                .append_utf16(text.as_deref())
                .map_err(builder_failure)?;
            i += 1;
        }
        buffer.append_char(125).map_err(builder_failure)?;
        let text = buffer.string_value().map_err(builder_failure)?;
        Ok(Arc::try_unwrap(text).expect("fresh unpublished nonempty StringBuilder result"))
    }
    /// Same original renderer for declarations known to contain no self reference.
    pub fn object_to_string_shared(
        array: &Arc<Mutex<Self>>,
        element: impl FnMut(&T) -> Result<Vec<u16>>,
    ) -> Result<Vec<u16>> {
        Self::to_string_shared(array, |_| false, element)
    }
}
/// Original nested LongSparseArray.StringParcelling. The real existing Parcel
/// adapter owns wire/cursor/helper policy; this class introduces no protocol.
pub struct StringParcelling;
impl StringParcelling {
    /// Original size/full-key writes before String[] copy/cast and final write.
    pub fn parcel<P: StringParcel>(
        array: Option<&LongSparseArray<Arc<Vec<u16>>>>,
        dest: &mut P,
        _flags: i32,
    ) -> Result<()> {
        let Some(array) = array else {
            return dest.write_int(-1);
        };
        let size = array.size;
        dest.write_int(size)?;
        dest.write_long_array(&array.keys)?;
        if size < 0 {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &format!("0 > {size}").encode_utf16().collect::<Vec<_>>(),
            )));
        }
        let old = array.values.clone();
        let mut values = super::object_array::allocate::<Option<Arc<Vec<u16>>>>(size)?;
        {
            let old = lock(&old);
            for (i, target) in values.iter_mut().enumerate().take(old.len()) {
                *target=match old.get(i).expect("validated copy source"){SparseValue::Null=>None,SparseValue::Value(value)=>Some(value),SparseValue::Deleted=>return Err(native_throwable_sdk::runtime_exception_declared_message("java.lang.ArrayStoreException",Some(&format!("source[{i}] of type java.lang.Object cannot be stored in destination array of type java.lang.String[]").encode_utf16().collect::<Vec<_>>()))),};
            }
        }
        dest.write_string_array(&values)
    }
    /// Original both-array read/nullable priority and first-key-only check; signed
    /// size is preserved, including MIN_VALUE whose later search throws AIOOBE.
    pub fn unparcel<P: StringParcel>(
        source: &mut P,
    ) -> Result<Option<LongSparseArray<Arc<Vec<u16>>>>> {
        let size = source.read_int()?;
        if size == -1 {
            return Ok(None);
        }
        let keys = source.create_long_array()?;
        let values = source.create_string_array()?;
        let keys = keys.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if (keys.len() as i64) < i64::from(size) {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        let values = values.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if (values.len() as i64) < i64::from(size) {
            return Err(native_throwable_sdk::illegal_argument_message(None));
        }
        if size > 0 {
            let last = keys[0];
            for i in 1..size {
                if last >= keys[i as usize] {
                    return Err(native_throwable_sdk::illegal_argument_message(None));
                }
            }
        }
        Ok(Some(LongSparseArray {
            keys,
            values: backing(Slots::Strings(values)),
            size,
            garbage: false,
            identity_hash: AtomicI32::new(0),
        }))
    }
}
