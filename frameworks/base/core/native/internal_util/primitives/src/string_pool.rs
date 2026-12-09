// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/util/StringPool.java
//   Copyright (C) 2010 The Android Open Source Project

//! frameworks/base/core/java/com/android/internal/util/StringPool.java.
//! Cache hits retain the same immutable UTF-16 allocation. There is no Java
//! String object or identity slot in this allocation-saving pool.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use native_handler_runtime::CallbackFailure;
use native_utf16::EncodeUtf16;
use native_core_oj::native_java_lang_string::value::SharedUtf16;
use std::sync::Arc;
/// Original per-instance, unsynchronized 512-slot cache. A Rust exclusive borrow
/// replaces only the Java unsynchronized field access; no global pool is added.
/// Holding table: pool[*] / member / cached immutable strings / collision or pool drop.
/// The private non-escaping reference array is inline, with no separate VM array object.
pub struct StringPool {
    pool: [Option<SharedUtf16>; 512],
}
impl StringPool {
    /// Original empty constructor; no entries are precomputed.
    pub fn new() -> Self {
        Self {
            pool: std::array::from_fn(|_| None),
        }
    }
    /// Original hash/secondaryHash/cache probe before String's range constructor.
    /// In particular an existing empty entry can be returned without touching a
    /// null array or an invalid zero-length offset, exactly as contentEquals does.
    pub fn get(
        &mut self,
        array: Option<&[u16]>,
        start: i32,
        length: i32,
    ) -> Result<SharedUtf16, CallbackFailure> {
        let mut hash = 0u32;
        let mut index = start;
        let end = start.wrapping_add(length);
        while index < end {
            hash = hash
                .wrapping_mul(31)
                .wrapping_add(u32::from(at(array, index)?));
            index = index.wrapping_add(1);
        }
        hash ^= (hash >> 20) ^ (hash >> 12);
        hash ^= (hash >> 7) ^ (hash >> 4);
        let slot = (hash & 511) as usize;
        if let Some(pooled) = &self.pool[slot] {
            if content_equals(pooled, array, start, length)? {
                return Ok(pooled.clone());
            }
        }
        // StringFactory.newStringFromChars checks/mentions data.length even in
        // the negative-argument exception path, so null still throws NPE here.
        let array = array.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if start < 0 || length < 0 || i64::from(length) > array.len() as i64 - i64::from(start) {
            return Err(native_throwable_sdk::string_index_out_of_bounds_message(
                Some(
                    &format!(
                        "length={}; regionStart={start}; regionLength={length}",
                        array.len()
                    )
                    .to_utf16_vec(),
                ),
            ));
        }
        let mut units = Vec::new();
        units
            .try_reserve_exact(length as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        units.extend_from_slice(&array[start as usize..start as usize + length as usize]);
        let value = Arc::new(units);
        self.pool[slot] = Some(value.clone());
        Ok(value)
    }
}
fn content_equals(
    s: &SharedUtf16,
    array: Option<&[u16]>,
    start: i32,
    length: i32,
) -> Result<bool, CallbackFailure> {
    if s.as_slice().len() as i64 != i64::from(length) {
        return Ok(false);
    }
    for i in 0..length {
        if at(array, start.wrapping_add(i))? != s.as_slice()[i as usize] {
            return Ok(false);
        }
    }
    Ok(true)
}
fn at(array: Option<&[u16]>, index: i32) -> Result<u16, CallbackFailure> {
    let array = array.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    array.get(index as usize).copied().ok_or_else(|| {
        native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("length={}; index={index}", array.len()).to_utf16_vec(),
        ))
    })
}
