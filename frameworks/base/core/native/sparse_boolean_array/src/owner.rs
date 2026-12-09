// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/SparseBooleanArray.java
//   Copyright (C) 2006 The Android Open Source Project

//! Complete android.util.SparseBooleanArray.java declared members.
//! Holding table: keys/values / primitive owned arrays / final object drop. Clone copies
//! the complete arrays, including unused suffix. No GC, callback or new authority.
//! Original methods are unsynchronized; the existing SDK holder serializes its field loan.
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16;
/// Sorted int keys and boolean values, distinct from SparseArray's tombstone representation.
pub struct SparseBooleanArray {
    keys: Vec<i32>,
    values: Vec<bool>,
    size: i32,
}
impl Default for SparseBooleanArray {
    fn default() -> Self {
        Self::new()
    }
}
impl SparseBooleanArray {
    /// This tree's original default is capacity zero.
    pub fn new() -> Self {
        Self {
            keys: Vec::new(),
            values: Vec::new(),
            size: 0,
        }
    }
    /// Allocates keys and then values, using the key allocation's actual length.
    pub fn with_capacity(capacity: i32) -> Result<Self, CallbackFailure> {
        let keys = allocate::<i32>(capacity)?;
        let values = allocate::<bool>(keys.len() as i32)?;
        Ok(Self {
            keys,
            values,
            size: 0,
        })
    }
    /// Independent full-array clone; CloneNotSupported is impossible for this Cloneable class.
    pub fn try_clone(&self) -> Result<Self, CallbackFailure> {
        let mut keys = allocate::<i32>(self.keys.len() as i32)?;
        keys.copy_from_slice(&self.keys);
        let mut values = allocate::<bool>(self.values.len() as i32)?;
        values.copy_from_slice(&self.values);
        Ok(Self {
            keys,
            values,
            size: self.size,
        })
    }
    /// Original get(key), with false on absence.
    pub fn get_default(&self, key: i32) -> bool {
        self.get(key, false)
    }
    /// Original get(key, fallback).
    pub fn get(&self, key: i32, fallback: bool) -> bool {
        let index = self.index_of_key(key);
        if index < 0 {
            fallback
        } else {
            self.values[index as usize]
        }
    }
    /// Original key removal; absence leaves backing arrays untouched.
    pub fn delete(&mut self, key: i32) -> Result<(), CallbackFailure> {
        let index = self.index_of_key(key);
        if index >= 0 {
            self.remove_at(index)?;
        }
        Ok(())
    }
    /// Keys shift before values, then size decrements. Unused suffix is not cleared.
    pub fn remove_at(&mut self, index: i32) -> Result<(), CallbackFailure> {
        let count = self.size.wrapping_sub(index.wrapping_add(1));
        shift(&mut self.keys, index, count)?;
        shift(&mut self.values, index, count)?;
        self.size = self.size.wrapping_sub(1);
        Ok(())
    }
    /// Original sorted insert/replacement; key growth commits before value growth.
    pub fn put(&mut self, key: i32, value: bool) -> Result<(), CallbackFailure> {
        let at = self.index_of_key(key);
        if at >= 0 {
            self.values[at as usize] = value;
        } else {
            crate::native_growing_array_utils::insert_int(&mut self.keys, self.size, !at, key)?;
            crate::native_growing_array_utils::insert_boolean(&mut self.values, self.size, !at, value)?;
            self.size = self.size.wrapping_add(1);
        }
        Ok(())
    }
    /// Original logical number of mappings.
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
    /// Original target-dependent key bounds check.
    pub fn key_at(&self, index: i32) -> Result<i32, CallbackFailure> {
        self.check_upper(index)?;
        self.keys
            .get(index as usize)
            .copied()
            .ok_or_else(|| bounds(self.keys.len(), index))
    }
    /// Original target-dependent value bounds check.
    pub fn value_at(&self, index: i32) -> Result<bool, CallbackFailure> {
        self.check_upper(index)?;
        self.values
            .get(index as usize)
            .copied()
            .ok_or_else(|| bounds(self.values.len(), index))
    }
    /// Direct value write, without key or size changes.
    pub fn set_value_at(&mut self, index: i32, value: bool) -> Result<(), CallbackFailure> {
        self.check_upper(index)?;
        let length = self.values.len();
        *self
            .values
            .get_mut(index as usize)
            .ok_or_else(|| bounds(length, index))? = value;
        Ok(())
    }
    /// Original hidden setter checks upper bounds unconditionally and does not sort the key.
    pub fn set_key_at(&mut self, index: i32, key: i32) -> Result<(), CallbackFailure> {
        if index >= self.size {
            return Err(native_throwable_sdk::array_index_out_of_bounds(index));
        }
        let length = self.keys.len();
        *self
            .keys
            .get_mut(index as usize)
            .ok_or_else(|| bounds(length, index))? = key;
        Ok(())
    }
    /// Exact ContainerHelpers binary search, including midpoint choice after setKeyAt.
    pub fn index_of_key(&self, key: i32) -> i32 {
        crate::native_container_helpers::binary_search_int(&self.keys, self.size, key)
    }
    /// Original first live matching value.
    pub fn index_of_value(&self, value: bool) -> i32 {
        self.values[..self.size as usize]
            .iter()
            .position(|v| *v == value)
            .map_or(-1, |i| i as i32)
    }
    /// Only the logical size is reset; backing arrays and suffix remain.
    pub fn clear(&mut self) {
        self.size = 0;
    }
    /// Original two append calls, with put fallback on a non-increasing key.
    pub fn append(&mut self, key: i32, value: bool) -> Result<(), CallbackFailure> {
        if self.size != 0 && key <= self.keys[(self.size - 1) as usize] {
            return self.put(key, value);
        }
        crate::native_growing_array_utils::append_int(&mut self.keys, self.size, key)?;
        crate::native_growing_array_utils::append_boolean(&mut self.values, self.size, value)?;
        self.size = self.size.wrapping_add(1);
        Ok(())
    }
    /// Original signed wrap, + precedence before bitwise OR, and true contributes bit one.
    pub fn hash_code(&self) -> i32 {
        let mut hash = self.size;
        for i in 0..self.size as usize {
            hash = hash.wrapping_mul(31).wrapping_add(self.keys[i]) | i32::from(self.values[i]);
        }
        hash
    }
    /// Original identity/null/type-compatible comparison; no key-based normalization.
    pub fn equals(&self, other: Option<&Self>) -> bool {
        other.is_some_and(|other| {
            std::ptr::eq(self, other)
                || (self.size == other.size
                    && self.keys[..self.size as usize] == other.keys[..other.size as usize]
                    && self.values[..self.size as usize] == other.values[..other.size as usize])
        })
    }
    /// Original ordered mapping text, nullable-free primitive formatting.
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
            result.extend((if self.value_at(i)? { "true" } else { "false" }).encode_utf16());
        }
        result.push(125);
        Ok(result)
    }
}
fn allocate<T: Default>(length: i32) -> Result<Vec<T>, CallbackFailure> {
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
fn shift<T: Copy>(array: &mut [T], dest: i32, count: i32) -> Result<(), CallbackFailure> {
    let source = dest.wrapping_add(1);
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
