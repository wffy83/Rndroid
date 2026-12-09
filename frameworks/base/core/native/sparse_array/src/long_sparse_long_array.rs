// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/LongSparseLongArray.java
//   Copyright (C) 2007 The Android Open Source Project

//! Complete android.util.LongSparseLongArray.java, including its nested Parcelling.
//!
//! Holding table: keys/values / owned primitive arrays / successful replacement
//! or final container drop. Vec length is the original physical array length,
//! independently of signed mSize and allocator capacity. Clone copies both full
//! arrays, including spare/stale slots. No payload handles, callbacks, monitors,
//! GC sentinel, owner/authority or duplicated numeric formatter are introduced.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use super::scalar_long_array::{allocate, shift};
use super::{array_bounds, builder_failure, StringParcel};
use native_handler_runtime::CallbackFailure;
/// Original long-key/long-value sparse primitive array. Callers retain their
/// existing owner/thread/short field locks; the class adds no synchronization.
pub struct LongSparseLongArray {
    keys: Vec<i64>,
    values: Vec<i64>,
    size: i32,
}
impl LongSparseLongArray {
    /// Original default constructor delegates to initial capacity ten.
    pub fn new() -> Result<Self, CallbackFailure> {
        Self::with_capacity(10)
    }
    /// Original keys-before-values allocation; zero requires no array allocation.
    pub fn with_capacity(capacity: i32) -> Result<Self, CallbackFailure> {
        let keys = allocate::<i64>(capacity)?;
        let values = allocate::<i64>(keys.len() as i32)?;
        Ok(Self {
            keys,
            values,
            size: 0,
        })
    }
    /// Original full keys-before-values clone; successful output has independent arrays.
    pub fn try_clone(&self) -> Result<Self, CallbackFailure> {
        let mut keys = allocate::<i64>(self.keys.len() as i32)?;
        keys.copy_from_slice(&self.keys);
        let mut values = allocate::<i64>(self.values.len() as i32)?;
        values.copy_from_slice(&self.values);
        Ok(Self {
            keys,
            values,
            size: self.size,
        })
    }
    /// Original get(key) zero fallback.
    pub fn get_default(&self, key: i64) -> Result<i64, CallbackFailure> {
        self.get(key, 0)
    }
    /// Original search then value access, preserving a full-width missing-key fallback.
    pub fn get(&self, key: i64, fallback: i64) -> Result<i64, CallbackFailure> {
        let at = self.index_of_key(key)?;
        if at < 0 {
            Ok(fallback)
        } else {
            self.values
                .get(at as usize)
                .copied()
                .ok_or_else(|| array_bounds(self.values.len(), at))
        }
    }
    /// Original delete only shifts when binary search finds a live key.
    pub fn delete(&mut self, key: i64) -> Result<(), CallbackFailure> {
        let at = self.index_of_key(key)?;
        if at >= 0 {
            self.remove_at(at)?;
        }
        Ok(())
    }
    /// Original checked overlapping copies, keys before values, then size--.
    /// Physical spare slots are not cleared, including the old final mapping.
    pub fn remove_at(&mut self, index: i32) -> Result<(), CallbackFailure> {
        let source = index.wrapping_add(1);
        let count = self.size.wrapping_sub(source);
        shift(&mut self.keys, source, index, count)?;
        shift(&mut self.values, source, index, count)?;
        self.size = self.size.wrapping_sub(1);
        Ok(())
    }
    /// Original replacement or two independently committed GrowingArrayUtils inserts.
    pub fn put(&mut self, key: i64, value: i64) -> Result<(), CallbackFailure> {
        let at = self.index_of_key(key)?;
        if at >= 0 {
            let length = self.values.len();
            *self
                .values
                .get_mut(at as usize)
                .ok_or_else(|| array_bounds(length, at))? = value;
        } else {
            crate::native_growing_array_utils::insert_long(&mut self.keys, self.size, !at, key)?;
            crate::native_growing_array_utils::insert_long(&mut self.values, self.size, !at, value)?;
            self.size = self.size.wrapping_add(1);
        }
        Ok(())
    }
    /// Original signed mSize, including negative values admitted by Parcelling.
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
    /// Original target-SDK upper check followed by the actual physical key access.
    pub fn key_at(&self, index: i32) -> Result<i64, CallbackFailure> {
        self.check_upper(index)?;
        self.keys
            .get(index as usize)
            .copied()
            .ok_or_else(|| array_bounds(self.keys.len(), index))
    }
    /// Original target-SDK upper check followed by the actual physical value access.
    pub fn value_at(&self, index: i32) -> Result<i64, CallbackFailure> {
        self.check_upper(index)?;
        self.values
            .get(index as usize)
            .copied()
            .ok_or_else(|| array_bounds(self.values.len(), index))
    }
    /// Original ContainerHelpers result, retaining its complemented insertion point.
    /// Malformed MIN_VALUE mSize overflows the original high=size-1; checked
    /// physical reads below keep its Java AIOOBE instead of a Rust panic.
    pub fn index_of_key(&self, key: i64) -> Result<i32, CallbackFailure> {
        super::checked_binary_search(&self.keys, self.size, key)
    }
    /// Original linear first match over the active signed size, with no spare reads.
    pub fn index_of_value(&self, value: i64) -> Result<i32, CallbackFailure> {
        for i in 0..self.size {
            if *self
                .values
                .get(i as usize)
                .ok_or_else(|| array_bounds(self.values.len(), i))?
                == value
            {
                return Ok(i);
            }
        }
        Ok(-1)
    }
    /// Original clear changes mSize alone, retaining full backing and stale slots.
    pub fn clear(&mut self) {
        self.size = 0;
    }
    /// Original append fast path; equal/decreasing keys delegate to put.
    pub fn append(&mut self, key: i64, value: i64) -> Result<(), CallbackFailure> {
        if self.size != 0 {
            let at = self.size.wrapping_sub(1);
            if key
                <= *self
                    .keys
                    .get(at as usize)
                    .ok_or_else(|| array_bounds(self.keys.len(), at))?
            {
                return self.put(key, value);
            }
        }
        crate::native_growing_array_utils::append_long(&mut self.keys, self.size, key)?;
        crate::native_growing_array_utils::append_long(&mut self.values, self.size, value)?;
        self.size = self.size.wrapping_add(1);
        Ok(())
    }
    /// Original ascending mapping text. The existing Core StringBuilder and
    /// Long decimal owner supply allocation/errors and exact numeric spelling.
    pub fn to_string_utf16(&self) -> Result<std::sync::Arc<Vec<u16>>, CallbackFailure> {
        if self.size <= 0 {
            return Ok(std::sync::Arc::new(vec![123, 125]));
        }
        let buffer = native_core_oj::native_string_builder::StringBuilder::with_capacity(
            self.size.wrapping_mul(28),
        )
        .map_err(builder_failure)?;
        buffer.append_char(123).map_err(builder_failure)?;
        for i in 0..self.size {
            if i > 0 {
                buffer
                    .append_utf16(Some(&[44, 32]))
                    .map_err(builder_failure)?;
            }
            let key = native_core_oj::native_long_sdk_owner::decimal_string(self.key_at(i)?)?;
            buffer.append_utf16(Some(&key)).map_err(builder_failure)?;
            buffer.append_char(61).map_err(builder_failure)?;
            let value = native_core_oj::native_long_sdk_owner::decimal_string(self.value_at(i)?)?;
            buffer.append_utf16(Some(&value)).map_err(builder_failure)?;
        }
        buffer.append_char(125).map_err(builder_failure)?;
        buffer.string_value().map_err(builder_failure)
    }
}
/// Original static nested Parcelling; no persistent fields or new wire protocol.
/// The existing real ParcelStringParcel implements these same int/long-array
/// calls in the Parcel owner. String-specific methods are not used here.
pub struct LongSparseLongParcelling;
impl LongSparseLongParcelling {
    /// Original null -1 or mSize followed by BOTH full physical primitive arrays.
    /// The primitive Parcel methods are final, not arbitrary virtual callbacks.
    pub fn parcel<P: StringParcel>(
        array: Option<&LongSparseLongArray>,
        dest: &mut P,
        _flags: i32,
    ) -> Result<(), CallbackFailure> {
        let Some(array) = array else {
            return dest.write_int(-1);
        };
        dest.write_int(array.size)?;
        dest.write_long_array(&array.keys)?;
        dest.write_long_array(&array.values)
    }
    /// Original read order and exact validation: read BOTH arrays first, keys
    /// null/length before values null/length, then every later key > FIRST key.
    /// In particular this source never updates last inside that loop, and
    /// negative sizes other than -1 are admitted rather than normalized away.
    pub fn unparcel<P: StringParcel>(
        source: &mut P,
    ) -> Result<Option<LongSparseLongArray>, CallbackFailure> {
        let size = source.read_int()?;
        if size == -1 {
            return Ok(None);
        }
        let keys = source.create_long_array()?;
        let values = source.create_long_array()?;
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
        Ok(Some(LongSparseLongArray { keys, values, size }))
    }
}
