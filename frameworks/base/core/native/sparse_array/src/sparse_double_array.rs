// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/SparseDoubleArray.java
//   Copyright (C) 2021 The Android Open Source Project

//! Complete android.util.SparseDoubleArray.java. Holding table: values / member /
//! original SparseLongArray carrying raw double bits / final wrapper drop. Clone copies
//! that same member; formatting uses CoreOj's one FloatingDecimal implementation.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::SparseLongArray;
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16;
/// Original int-to-double wrapper; no duplicated array algorithm or floating-point engine.
pub struct SparseDoubleArray {
    values: SparseLongArray,
}
impl Default for SparseDoubleArray {
    fn default() -> Self {
        Self::new()
    }
}
impl SparseDoubleArray {
    /// Original capacity-zero default.
    pub fn new() -> Self {
        Self {
            values: SparseLongArray::new(),
        }
    }
    /// Original delegation to the same long-array owner.
    pub fn with_capacity(capacity: i32) -> Result<Self, CallbackFailure> {
        Ok(Self {
            values: SparseLongArray::with_capacity(capacity)?,
        })
    }
    /// Original deep member clone (no alias to the source arrays).
    pub fn try_clone(&self) -> Result<Self, CallbackFailure> {
        Ok(Self {
            values: self.values.try_clone()?,
        })
    }
    /// Original positive-zero fallback.
    pub fn get_default(&self, key: i32) -> Result<f64, CallbackFailure> {
        self.get(key, 0.0)
    }
    /// Original index lookup followed by valueAt, retaining raw NaN payload and signed zero.
    pub fn get(&self, key: i32, fallback: f64) -> Result<f64, CallbackFailure> {
        let i = self.values.index_of_key(key);
        if i < 0 {
            Ok(fallback)
        } else {
            self.value_at(i)
        }
    }
    /// Original raw-bits store, not canonicalized doubleToLongBits.
    pub fn put(&mut self, key: i32, value: f64) -> Result<(), CallbackFailure> {
        self.values.put(key, value.to_bits() as i64)
    }
    /// Original get/add/put sequence; an absent key starts with +0.0.
    pub fn increment_value(&mut self, key: i32, summand: f64) -> Result<(), CallbackFailure> {
        let old = self.get_default(key)?;
        self.put(key, old + summand)
    }
    /// Original member's logical size.
    pub fn size(&self) -> i32 {
        self.values.size()
    }
    /// Original complemented insertion point.
    pub fn index_of_key(&self, key: i32) -> i32 {
        self.values.index_of_key(key)
    }
    /// Same original key read and error.
    pub fn key_at(&self, index: i32) -> Result<i32, CallbackFailure> {
        self.values.key_at(index)
    }
    /// Original longBitsToDouble; every stored bit is retained.
    pub fn value_at(&self, index: i32) -> Result<f64, CallbackFailure> {
        self.values
            .value_at(index)
            .map(|bits| f64::from_bits(bits as u64))
    }
    /// Original raw-bits member write.
    pub fn set_value_at(&mut self, index: i32, value: f64) -> Result<(), CallbackFailure> {
        self.values.set_value_at(index, value.to_bits() as i64)
    }
    /// Same original indexed deletion.
    pub fn remove_at(&mut self, index: i32) -> Result<(), CallbackFailure> {
        self.values.remove_at(index)
    }
    /// Same original keyed deletion.
    pub fn delete(&mut self, key: i32) -> Result<(), CallbackFailure> {
        self.values.delete(key)
    }
    /// Original member clear.
    pub fn clear(&mut self) {
        self.values.clear();
    }
    /// Original StringBuilder size*34 and Double's shared decimal spelling.
    pub fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        if self.size() <= 0 {
            return Ok(vec![123, 125]);
        }
        let capacity = self.size().wrapping_mul(34);
        if capacity < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &capacity.to_string().to_utf16_vec(),
            )));
        }
        let mut result = Vec::new();
        result
            .try_reserve_exact(capacity as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        result.push(123);
        for i in 0..self.size() {
            if i > 0 {
                result.extend([44, 32]);
            }
            result.extend(self.key_at(i)?.to_string().encode_utf16());
            result.push(61);
            let text = native_core_oj::native_floating_decimal::double_to_string(
                self.value_at(i)?.to_bits(),
            );
            result.extend(text.encode_utf16());
        }
        result.push(125);
        Ok(result)
    }
}
