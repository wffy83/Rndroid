// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/SparseIntArray.java
//   Copyright (C) 2006 The Android Open Source Project

//! Complete android.util.SparseIntArray.java, distinct from SparseArray DELETED slots.
//! Holding table: keys/values / owned fixed-capacity primitive arrays / final object drop;
//! clone and copyKeys create independent arrays, including clone's unused suffix. No GC,
//! callbacks, monitor, thread or new ABI. Each replacement commits at the original field.
//! Default capacity is zero in this Android 14 tree; the old SDK's capacity ten was wrong.

#[cfg(not(native_framework_libcore))]
extern crate self as native_sparse_int_array;
#[cfg(not(native_framework_libcore))]
extern crate native_container_helpers;
#[cfg(not(native_framework_libcore))]
extern crate native_growing_array_utils;
#[cfg(not(native_framework_libcore))]
extern crate native_util_config;

use native_handler_runtime::CallbackFailure;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod sdk_owner;
/// The original sorted integer keys and integer values with their live size.
pub struct SparseIntArray {
    keys: Vec<i32>,
    values: Vec<i32>,
    size: i32,
}
impl Default for SparseIntArray {
    fn default() -> Self {
        Self::new()
    }
}
impl SparseIntArray {
    /// Creates the existing empty native representation.
    pub fn new() -> Self {
        Self {
            keys: Vec::new(),
            values: Vec::new(),
            size: 0,
        }
    }
    /// Returns the matching value, or `missing` when no key matches.
    pub fn get(&self, key: i32, missing: i32) -> i32 {
        let index = crate::native_container_helpers::binary_search_int(&self.keys, self.size, key);
        if index < 0 {
            missing
        } else {
            self.values[index as usize]
        }
    }
    /// Replaces a value or inserts a key in sorted order, preserving growth errors.
    pub fn put(&mut self, key: i32, value: i32) -> Result<(), CallbackFailure> {
        let index = crate::native_container_helpers::binary_search_int(&self.keys, self.size, key);
        if index >= 0 {
            self.values[index as usize] = value;
        } else {
            let index = !index;
            crate::native_growing_array_utils::insert_int(&mut self.keys, self.size, index, key)?;
            // Actual first assignment survives a later values growth failure.
            crate::native_growing_array_utils::insert_int(&mut self.values, self.size, index, value)?;
            self.size = self.size.wrapping_add(1);
        }
        Ok(())
    }
    /// Original indexOfKey uses the live size, not backing-array capacity.
    pub fn index_of_key(&self, key: i32) -> i32 {
        crate::native_container_helpers::binary_search_int(&self.keys, self.size, key)
    }
    /// Original removeAt shifts keys, then values, then decrements size. The
    /// backing arrays and their uncleared suffix remain the same allocations.
    pub fn remove_at(&mut self, index: i32) -> Result<(), CallbackFailure> {
        fn shift(
            array: &mut [i32],
            source: i32,
            destination: i32,
            count: i32,
        ) -> Result<(), CallbackFailure> {
            let length = array.len() as i32;
            if source < 0
                || destination < 0
                || count < 0
                || source > length.wrapping_sub(count)
                || destination > length.wrapping_sub(count)
            {
                return Err(native_throwable_sdk::array_index_out_of_bounds_message(Some(
                    &format!("src.length={length} srcPos={source} dst.length={length} dstPos={destination} length={count}")
                        .to_utf16_vec())));
            }
            array.copy_within(
                source as usize..source as usize + count as usize,
                destination as usize,
            );
            Ok(())
        }
        let source = index.wrapping_add(1);
        let count = self.size.wrapping_sub(source);
        shift(&mut self.keys, source, index, count)?;
        shift(&mut self.values, source, index, count)?;
        self.size = self.size.wrapping_sub(1);
        Ok(())
    }
    /// Returns the number of live key/value pairs.
    pub fn size(&self) -> i32 {
        self.size
    }
    /// Clears the live size while retaining the original backing arrays.
    pub fn clear(&mut self) {
        self.size = 0;
    }
    /// Returns the indexed key with the original target-dependent bounds check.
    pub fn key_at(&self, index: i32) -> Result<i32, CallbackFailure> {
        if index >= self.size && crate::native_util_config::throw_exception_for_upper_array_out_of_bounds()
        {
            return Err(native_throwable_sdk::array_index_out_of_bounds(index));
        }
        self.keys.get(index as usize).copied().ok_or_else(|| {
            native_throwable_sdk::array_index_out_of_bounds_message(Some(
                &format!("length={}; index={index}", self.keys.len()).to_utf16_vec(),
            ))
        })
    }
    /// Original capacity constructor; keys allocate before values.
    pub fn with_capacity(capacity: i32) -> Result<Self, CallbackFailure> {
        if capacity < 0 {
            return Err(negative_size(capacity));
        }
        let keys = copy_or_zero(None, capacity as usize)?;
        let values = copy_or_zero(None, keys.len())?;
        Ok(Self {
            keys,
            values,
            size: 0,
        })
    }
    /// Full-array clone. CloneNotSupportedException cannot occur for this Cloneable class;
    /// only allocation errors can escape, exactly as outside the original catch.
    pub fn try_clone(&self) -> Result<Self, CallbackFailure> {
        Ok(Self {
            keys: copy_or_zero(Some(&self.keys), self.keys.len())?,
            values: copy_or_zero(Some(&self.values), self.values.len())?,
            size: self.size,
        })
    }
    /// Original get(key) overload.
    pub fn get_default(&self, key: i32) -> i32 {
        self.get(key, 0)
    }
    /// Original delete; the absent-key branch does not touch array storage.
    pub fn delete(&mut self, key: i32) -> Result<(), CallbackFailure> {
        let at = self.index_of_key(key);
        if at >= 0 {
            self.remove_at(at)?;
        }
        Ok(())
    }
    /// Original valueAt with the same target-dependent upper check as keyAt.
    pub fn value_at(&self, index: i32) -> Result<i32, CallbackFailure> {
        self.check_upper(index)?;
        self.values
            .get(index as usize)
            .copied()
            .ok_or_else(|| raw_bounds(self.values.len(), index))
    }
    /// Original direct value mutation, without changing keys or size.
    pub fn set_value_at(&mut self, index: i32, value: i32) -> Result<(), CallbackFailure> {
        self.check_upper(index)?;
        let length = self.values.len();
        *self
            .values
            .get_mut(index as usize)
            .ok_or_else(|| raw_bounds(length, index))? = value;
        Ok(())
    }
    fn check_upper(&self, index: i32) -> Result<(), CallbackFailure> {
        if index >= self.size && crate::native_util_config::throw_exception_for_upper_array_out_of_bounds()
        {
            Err(native_throwable_sdk::array_index_out_of_bounds(index))
        } else {
            Ok(())
        }
    }
    /// Original first matching live value; no key ordering assumption for values.
    pub fn index_of_value(&self, value: i32) -> i32 {
        self.values[..self.size as usize]
            .iter()
            .position(|v| *v == value)
            .map_or(-1, |i| i as i32)
    }
    /// Original append uses the two append operations, retaining key assignment if values fail.
    pub fn append(&mut self, key: i32, value: i32) -> Result<(), CallbackFailure> {
        if self.size != 0 && key <= self.keys[(self.size - 1) as usize] {
            return self.put(key, value);
        }
        crate::native_growing_array_utils::append_int(&mut self.keys, self.size, key)?;
        crate::native_growing_array_utils::append_int(&mut self.values, self.size, value)?;
        self.size = self.size.wrapping_add(1);
        Ok(())
    }
    /// Exact original null result for empty, otherwise an independent live-prefix copy.
    pub fn copy_keys(&self) -> Result<Option<Vec<i32>>, CallbackFailure> {
        if self.size == 0 {
            Ok(None)
        } else {
            copy_or_zero(Some(&self.keys), self.size as usize).map(Some)
        }
    }
    /// Original mapping text and initial StringBuilder capacity overflow.
    pub fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        if self.size <= 0 {
            return Ok(vec![123, 125]);
        }
        let capacity = self.size.wrapping_mul(28);
        if capacity < 0 {
            return Err(negative_size(capacity));
        }
        let mut result = Vec::new();
        result
            .try_reserve_exact(capacity as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        result.push(123);
        for at in 0..self.size {
            if at > 0 {
                result.extend([44, 32]);
            }
            result.extend(self.key_at(at)?.to_string().encode_utf16());
            result.push(61);
            result.extend(self.value_at(at)?.to_string().encode_utf16());
        }
        result.push(125);
        Ok(result)
    }
}

fn negative_size(value: i32) -> CallbackFailure {
    native_throwable_sdk::negative_array_size_message(Some(&value.to_string().to_utf16_vec()))
}
fn raw_bounds(length: usize, index: i32) -> CallbackFailure {
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}").to_utf16_vec(),
    ))
}
fn copy_or_zero(source: Option<&[i32]>, length: usize) -> Result<Vec<i32>, CallbackFailure> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(length)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    result.resize(length, 0);
    if let Some(source) = source {
        result.copy_from_slice(&source[..length]);
    }
    Ok(result)
}
