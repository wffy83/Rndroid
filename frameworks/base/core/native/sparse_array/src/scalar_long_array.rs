// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/SparseLongArray.java
//   Copyright (C) 2011 The Android Open Source Project

//! Complete android.util.SparseLongArray.java.
//! Holding table: keys/values / primitive owned arrays / final object release. Clone copies
//! each full array independently; no GC, callbacks, identity authority or new monitor.
//! Every paired growth/shift commits keys before values; the capacity constructor allocates
//! values before keys, as in this source (unlike SparseIntArray).
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16;
/// Original int-to-long sparse primitive container.
pub struct SparseLongArray {
    keys: Vec<i32>,
    values: Vec<i64>,
    size: i32,
}
impl Default for SparseLongArray {
    fn default() -> Self {
        Self::new()
    }
}
impl SparseLongArray {
    /// Original capacity-zero constructor.
    pub fn new() -> Self {
        Self {
            keys: Vec::new(),
            values: Vec::new(),
            size: 0,
        }
    }
    /// Original values-before-keys allocation order.
    pub fn with_capacity(capacity: i32) -> Result<Self, CallbackFailure> {
        let values = allocate::<i64>(capacity)?;
        let keys = allocate::<i32>(values.len() as i32)?;
        Ok(Self {
            keys,
            values,
            size: 0,
        })
    }
    /// Original keys-before-values full clone, including a previous failed-growth prefix.
    pub fn try_clone(&self) -> Result<Self, CallbackFailure> {
        let mut keys = allocate::<i32>(self.keys.len() as i32)?;
        keys.copy_from_slice(&self.keys);
        let mut values = allocate::<i64>(self.values.len() as i32)?;
        values.copy_from_slice(&self.values);
        Ok(Self {
            keys,
            values,
            size: self.size,
        })
    }
    /// Original nullable-free get(key), defaulting to zero.
    pub fn get_default(&self, key: i32) -> i64 {
        self.get(key, 0)
    }
    /// Original get with a full-width fallback.
    pub fn get(&self, key: i32, fallback: i64) -> i64 {
        let i = self.index_of_key(key);
        if i < 0 {
            fallback
        } else {
            self.values[i as usize]
        }
    }
    /// Original delete, without touching absent keys.
    pub fn delete(&mut self, key: i32) -> Result<(), CallbackFailure> {
        let i = self.index_of_key(key);
        if i >= 0 {
            self.remove_at(i)?;
        }
        Ok(())
    }
    /// Original range truncation and copy order; negative/overflow inputs keep checked-copy errors.
    pub fn remove_at_range(&mut self, index: i32, count: i32) -> Result<(), CallbackFailure> {
        let count = count.min(self.size.wrapping_sub(index));
        let source = index.wrapping_add(count);
        let remaining = self.size.wrapping_sub(source);
        shift(&mut self.keys, source, index, remaining)?;
        shift(&mut self.values, source, index, remaining)?;
        self.size = self.size.wrapping_sub(count);
        Ok(())
    }
    /// Original single removal, with no eager suffix clearing.
    pub fn remove_at(&mut self, index: i32) -> Result<(), CallbackFailure> {
        let source = index.wrapping_add(1);
        let count = self.size.wrapping_sub(source);
        shift(&mut self.keys, source, index, count)?;
        shift(&mut self.values, source, index, count)?;
        self.size = self.size.wrapping_sub(1);
        Ok(())
    }
    /// Original separate field assignments and final size increment.
    pub fn put(&mut self, key: i32, value: i64) -> Result<(), CallbackFailure> {
        let at = self.index_of_key(key);
        if at >= 0 {
            self.values[at as usize] = value;
        } else {
            crate::native_growing_array_utils::insert_int(&mut self.keys, self.size, !at, key)?;
            crate::native_growing_array_utils::insert_long(&mut self.values, self.size, !at, value)?;
            self.size = self.size.wrapping_add(1);
        }
        Ok(())
    }
    /// Original numeric addition (not bitwise or saturating), including absent-key insertion.
    pub fn increment_value(&mut self, key: i32, summand: i64) -> Result<(), CallbackFailure> {
        let at = self.index_of_key(key);
        if at >= 0 {
            self.values[at as usize] = self.values[at as usize].wrapping_add(summand);
            Ok(())
        } else {
            self.put(key, summand)
        }
    }
    /// Original mapping count.
    pub fn size(&self) -> i32 {
        self.size
    }
    fn check_upper(&self, index: i32) -> Result<(), CallbackFailure> {
        if index >= self.size && crate::native_util_config::throw_exception_for_upper_array_out_of_bounds()
        {
            Err(native_throwable_sdk::array_index_out_of_bounds(index))
        } else {
            Ok(())
        }
    }
    /// Original target-dependent key bounds.
    pub fn key_at(&self, index: i32) -> Result<i32, CallbackFailure> {
        self.check_upper(index)?;
        self.keys
            .get(index as usize)
            .copied()
            .ok_or_else(|| bounds(self.keys.len(), index))
    }
    /// Original target-dependent value bounds.
    pub fn value_at(&self, index: i32) -> Result<i64, CallbackFailure> {
        self.check_upper(index)?;
        self.values
            .get(index as usize)
            .copied()
            .ok_or_else(|| bounds(self.values.len(), index))
    }
    /// Original direct setter, without changing size.
    pub fn set_value_at(&mut self, index: i32, value: i64) -> Result<(), CallbackFailure> {
        self.check_upper(index)?;
        let len = self.values.len();
        *self
            .values
            .get_mut(index as usize)
            .ok_or_else(|| bounds(len, index))? = value;
        Ok(())
    }
    /// Original ContainerHelpers search and complemented insertion point.
    pub fn index_of_key(&self, key: i32) -> i32 {
        crate::native_container_helpers::binary_search_int(&self.keys, self.size, key)
    }
    /// Original first live matching value.
    pub fn index_of_value(&self, value: i64) -> i32 {
        self.values[..self.size as usize]
            .iter()
            .position(|v| *v == value)
            .map_or(-1, |i| i as i32)
    }
    /// Original clear retains both backing allocations and suffixes.
    pub fn clear(&mut self) {
        self.size = 0;
    }
    /// Original append fast path and put fallback.
    pub fn append(&mut self, key: i32, value: i64) -> Result<(), CallbackFailure> {
        if self.size != 0 && key <= self.keys[(self.size - 1) as usize] {
            return self.put(key, value);
        }
        crate::native_growing_array_utils::append_int(&mut self.keys, self.size, key)?;
        crate::native_growing_array_utils::append_long(&mut self.values, self.size, value)?;
        self.size = self.size.wrapping_add(1);
        Ok(())
    }
    /// Original ordered numeric mapping text.
    pub fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        if self.size <= 0 {
            return Ok(vec![123, 125]);
        }
        let mut result = allocate::<u16>(self.size.wrapping_mul(28))?;
        result.clear();
        result.push(123);
        for i in 0..self.size {
            if i > 0 {
                result.extend([44, 32]);
            }
            result.extend(self.key_at(i)?.to_string().encode_utf16());
            result.push(61);
            result.extend(self.value_at(i)?.to_string().encode_utf16());
        }
        result.push(125);
        Ok(result)
    }
}
pub(super) fn allocate<T: Default>(length: i32) -> Result<Vec<T>, CallbackFailure> {
    if length < 0 {
        return Err(native_throwable_sdk::negative_array_size_message(Some(
            &length.to_string().to_utf16_vec(),
        )));
    }
    let mut result = Vec::new();
    result
        .try_reserve_exact(length as usize)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    result.resize_with(length as usize, T::default);
    Ok(result)
}
fn bounds(length: usize, index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}").to_utf16_vec(),
    ))
}
pub(super) fn shift<T: Copy>(
    array: &mut [T],
    source: i32,
    dest: i32,
    count: i32,
) -> Result<(), CallbackFailure> {
    let length = array.len();
    if source < 0
        || dest < 0
        || count < 0
        || i64::from(source) + i64::from(count) > length as i64
        || i64::from(dest) + i64::from(count) > length as i64
    {
        return Err(native_throwable_sdk::array_index_out_of_bounds_message(Some(&format!("src.length={length} srcPos={source} dst.length={length} dstPos={dest} length={count}").to_utf16_vec())));
    }
    array.copy_within(
        source as usize..source as usize + count as usize,
        dest as usize,
    );
    Ok(())
}
