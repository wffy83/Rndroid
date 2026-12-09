// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/PooledStringReader.java
//   Copyright (C) 2015 The Android Open Source Project

//! Complete core/java/android/os/PooledStringReader.java.
//! Holding table: input / external exclusive loan / caller's same Parcel and
//! ReadWriteHelper / reader Drop; pool / member nullable immutable UTF-16 values /
//! indexed reuse / overwrite or reader Drop; returned values / escaped shared
//! immutable UTF-16 data / caller retention / last holder Drop. Reader Drop never
//! recycles the caller's Parcel. There is no Java String wrapper, intern table
//! or identity API.
//! Local ownership constraint/P2: this pool retains an exclusive Parcel loan.
//! Ordinary fields interleave through parcel(), but aliased pool handles and
//! helper-driven reentry into this same pool are excluded by Rust borrowing.
//! There is no current Native AssistStructure consumer; Java pool reentry
//! equivalence is not claimed, and no shared access protocol is added.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use crate::native_parcel_owner::parcel::Parcel;
use native_core_oj::native_java_lang_string::value::SharedUtf16;
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

/// Original pool decoder, retaining only this stream's pool and same Parcel loan.
pub struct PooledStringReader<'a, 'source> {
    input: &'a mut Parcel<'source>,
    pool: Vec<Option<SharedUtf16>>,
}
fn bounds(length: usize, index: i32) -> CallbackFailure {
    // Original ART implicit array check: common_throws.cc, not the distinct
    // explicit ArrayIndexOutOfBoundsException(int) constructor message.
    native_throwable_sdk::array_index_out_of_bounds_message(Some(
        &format!("length={length}; index={index}")
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}
impl<'a, 'source> PooledStringReader<'a, 'source> {
    /// Original mIn assignment, readInt, then nullable-slot String[] allocation.
    /// A negative size fails after consuming its marker, with the original CF.
    pub fn new(input: Option<&'a mut Parcel<'source>>) -> Result<Self, CallbackFailure> {
        let input = input.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let size = input.read_int();
        if size < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &size.to_string().encode_utf16().collect::<Vec<_>>(),
            )));
        }
        let mut pool = Vec::new();
        pool.try_reserve_exact(size as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        pool.resize_with(size as usize, || None);
        Ok(Self { input, pool })
    }
    /// Original getStringCount returns the declared pool length, not populated slots.
    pub fn string_count(&self) -> i32 {
        self.pool.len() as i32
    }
    /// Short reborrow of the same original mIn. AssistStructure legally reads
    /// ordinary fields between pooled strings. No second safe holder or cursor exists.
    pub fn parcel(&mut self) -> &mut Parcel<'source> {
        self.input
    }
    /// Original index record. Positive slots may be null before a definition.
    /// Negative definitions read String (and its helper) BEFORE checking the slot;
    /// MIN_VALUE's negation/subtraction uses the same Java wrapping arithmetic.
    pub fn read_string(&mut self) -> Result<Option<SharedUtf16>, CallbackFailure> {
        let index = self.input.read_int();
        if index >= 0 {
            return self
                .pool
                .get(index as usize)
                .cloned()
                .ok_or_else(|| bounds(self.pool.len(), index));
        }
        let index = index.wrapping_neg().wrapping_sub(1);
        // Arc metadata uses Rust's standard allocation contract; the real
        // Parcel String allocation/CF comes from read_string. No Arc OOM injection
        // is claimed. Repeated indexed results never clone the UTF-16 buffer.
        let value = self
            .input
            .read_string()?
            .map(|units| Arc::new(units));
        let length = self.pool.len();
        let slot = self
            .pool
            .get_mut(index as usize)
            .ok_or_else(|| bounds(length, index))?;
        *slot = value.clone();
        Ok(value)
    }
}
