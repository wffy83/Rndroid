// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/TimeSparseArray.java
//   Copyright (C) 2014 The Android Open Source Project

//! android.util.TimeSparseArray.java. Original LongSparseArray fields remain
//! the base component; this subclass adds its own once-only WTF flag and uses
//! the original shared Log/RuntimeInit owners. No field guard crosses a virtual
//! value.toString, logging/handler call or final removed-value retirement.
//! T::clone is the same cheap, nonvirtual retained-handle operation as the base.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use crate::native_sparse_array::{builder_failure, LongSparseArray, SparseValue};
use native_handler_runtime::CallbackFailure;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
type Result<T> = std::result::Result<T, CallbackFailure>;
type ValueText<T> = fn(&T) -> Result<Option<Vec<u16>>>;
const TAG: &[u16] = &[
    84, 105, 109, 101, 83, 112, 97, 114, 115, 101, 65, 114, 114, 97, 121,
];
const PREFIX: &[u16] = &[
    79, 118, 101, 114, 119, 114, 105, 116, 105, 110, 103, 32, 118, 97, 108, 117, 101, 32,
];
/// Time-indexed original sparse array.
/// Holding table:
/// base / member / same inherited LongSparseArray fields and fixed values array / owner end.
/// value_text / external method declaration / actual element owner's virtual toString / owner end.
/// Returned elements independently retain the SAME objects. Clone copies the
/// inherited arrays and WTF flag; it does not clone object payloads or class code.
pub struct TimeSparseArray<T> {
    base: Arc<Mutex<LongSparseArray<T>>>,
    wtf_reported: AtomicBool,
    value_text: ValueText<T>,
}
impl<T: Clone> TimeSparseArray<T> {
    /// Implicit original constructor invokes LongSparseArray's capacity-ten constructor.
    /// value_text is the actual element virtual, including a nullable toString result.
    pub fn new(value_text: ValueText<T>) -> Result<Self> {
        Ok(Self {
            base: Arc::new(Mutex::new(LongSparseArray::new()?)),
            wtf_reported: AtomicBool::new(false),
            value_text,
        })
    }
    /// Original lower-bound search captures size once, using the live inherited keyAt.
    pub fn closest_index_on_or_after(&self, time: i64) -> Result<i32> {
        let size = self.size();
        let (mut result, mut low, mut high) = (size, 0_i32, size.wrapping_sub(1));
        while low <= high {
            let mid = low.wrapping_add(high.wrapping_sub(low) / 2);
            let key = self.key_at(mid)?;
            if time > key {
                low = mid.wrapping_add(1);
            } else if time < key {
                high = mid.wrapping_sub(1);
                result = mid;
            } else {
                return Ok(mid);
            }
        }
        Ok(result)
    }
    /// Original upper-side query rereads size/key after the lower-bound call.
    pub fn closest_index_on_or_before(&self, time: i64) -> Result<i32> {
        let index = self.closest_index_on_or_after(time)?;
        if index < self.size() && self.key_at(index)? == time {
            return Ok(index);
        }
        Ok(index.wrapping_sub(1))
    }
    /// Original put override, with an independent incoming hold through RETURN.
    pub fn put(&self, key: i64, value: T) -> Result<Option<T>> {
        self.put_nullable(key, Some(value))
    }
    /// indexOfKey always runs first (and may gc). Old/new virtual text and the
    /// original SYSTEM WTF complete before flag=true, followed by super.put.
    pub fn put_nullable(&self, key: i64, value: Option<T>) -> Result<Option<T>> {
        let index = self.index_of_key(key)?;
        if index >= 0 && !self.wtf_reported.load(Ordering::Relaxed) {
            let builder = native_core_oj::native_string_builder::StringBuilder::new()
                .map_err(builder_failure)?;
            builder
                .append_utf16(Some(PREFIX))
                .map_err(builder_failure)?;
            let old = self.get(key)?;
            self.append_text(&builder, old.as_ref())?;
            builder
                .append_utf16(Some(&[32, 98, 121, 32]))
                .map_err(builder_failure)?;
            self.append_text(&builder, value.as_ref())?;
            let message = builder.string_value().map_err(builder_failure)?;
            let cause = crate::native_log_wtf::Cause {
                context: std::ptr::null_mut(),
                release: None,
                describe: None,
                print_stack: None,
                readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
            };
            unsafe {
                crate::native_log_wtf::wtf_nullable(
                    crate::native_log_wtf::SYSTEM,
                    Some(TAG),
                    Some(&message),
                    cause,
                    false,
                    true,
                )
            }
            .map_err(crate::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            self.wtf_reported.store(true, Ordering::Relaxed);
        }
        let result = lock(&self.base).put_nullable(key, value.clone());
        result
    }
    fn append_text(
        &self,
        builder: &native_core_oj::native_string_builder::StringBuilder,
        value: Option<&T>,
    ) -> Result<()> {
        let text = match value {
            None => None,
            Some(value) => (self.value_text)(value)?,
        };
        builder
            .append_utf16(text.as_deref())
            .map_err(builder_failure)
    }
    /// Inherited append dispatches its out-of-order/duplicate fallback through
    /// THIS put override, rather than bypassing the subclass via a base call.
    pub fn append(&self, key: i64, value: T) -> Result<Option<T>> {
        self.append_nullable(key, Some(value))
    }
    /// Same nullable inherited append and its virtual put fallback.
    pub fn append_nullable(&self, key: i64, value: Option<T>) -> Result<Option<T>> {
        let fast = {
            let mut base = lock(&self.base);
            let size = base.size();
            if size != 0 && key <= base.key_at(size as i32 - 1)? {
                None
            } else {
                Some(base.append_nullable(key, value.clone()))
            }
        };
        match fast {
            Some(result) => result,
            None => self.put_nullable(key, value),
        }
    }
    /// Inherited clone retains the actual subclass flag in the shallow object copy.
    pub fn try_clone(&self) -> Result<Self> {
        let reported = self.wtf_reported.load(Ordering::Relaxed);
        let base = lock(&self.base).try_clone()?;
        Ok(Self {
            base: Arc::new(Mutex::new(base)),
            wtf_reported: AtomicBool::new(reported),
            value_text: self.value_text,
        })
    }
    /// Same inherited identity equality of this one original object allocation.
    pub fn object_equals(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.base, &other.base)
    }
    /// Inherited shared Core Object identity slot, fresh in a clone.
    pub fn object_hash_code(&self) -> i32 {
        lock(&self.base).object_hash_code()
    }
    /// Original inherited size(), with deferred garbage compaction.
    pub fn size(&self) -> i32 {
        lock(&self.base).api_size()
    }
    /// Inherited get, without garbage compaction.
    pub fn get(&self, key: i64) -> Result<Option<T>> {
        lock(&self.base).get(key)
    }
    /// Inherited get with a nullable default and live-null distinction.
    pub fn get_or(&self, key: i64, default: Option<&T>) -> Result<Option<T>> {
        lock(&self.base).get_or(key, default)
    }
    /// Inherited indexOfKey and its compaction gate.
    pub fn index_of_key(&self, key: i64) -> Result<i32> {
        lock(&self.base).index_of_key(key)
    }
    /// Inherited keyAt checks old size before gc, then reads actual backing.
    pub fn key_at(&self, index: i32) -> Result<i64> {
        lock(&self.base).key_at_compacted(index)
    }
    /// Inherited erased valueAt, preserving actual null/DELETED and retained object identity.
    pub fn value_at(&self, index: i32) -> Result<SparseValue<T>> {
        lock(&self.base).erased_value_at(index)
    }
    /// Inherited setValueAt; final retirement remains outside this short field guard.
    pub fn set_value_at(&self, index: i32, value: Option<T>) -> Result<Option<T>> {
        let incoming = value;
        let result = lock(&self.base).set_value_at(index, incoming.clone());
        result
    }
    /// Inherited delete keeps deferred gc and returns the old outside-lock hold.
    pub fn delete(&self, key: i64) -> Result<Option<T>> {
        lock(&self.base).delete(key)
    }
    /// Original inherited delete alias.
    pub fn remove(&self, key: i64) -> Result<Option<T>> {
        self.delete(key)
    }
    /// Inherited removeAt with its pre-gc upper-bound policy.
    pub fn remove_at(&self, index: i32) -> Result<Option<T>> {
        lock(&self.base).remove_at(index)
    }
    /// Inherited allocation-free clear leaves this subclass's WTF flag unchanged.
    pub fn clear(&self) -> Result<()> {
        LongSparseArray::clear_shared(&self.base)
    }
    /// Inherited identity search. same is the original nonvirtual object comparison.
    pub fn index_of_value(&self, value: Option<&T>, same: impl FnMut(&T, &T) -> bool) -> i32 {
        lock(&self.base).index_of_value(value, same)
    }
    /// Inherited left-directed equals search, with all virtuals outside field guards.
    pub fn index_of_value_by_value(
        &self,
        value: Option<&T>,
        equals: impl FnMut(&T, &SparseValue<T>) -> Result<bool>,
    ) -> Result<i32> {
        LongSparseArray::index_of_value_by_value_shared(&self.base, value, equals)
    }
    /// Inherited removeIf, preserving the actual current-slot/reentrant failure rules.
    pub fn remove_if<F>(&self, filter: Option<&mut F>) -> Result<()>
    where
        F: FnMut(i64, &SparseValue<T>) -> Result<bool>,
    {
        LongSparseArray::remove_if_shared(&self.base, filter)
    }
    /// Inherited live toString. is_self is the real declaring element-owner
    /// comparison against this receiver; nullable virtual text remains nullable.
    pub fn to_string_native(&self, is_self: impl FnMut(&T) -> bool) -> Result<Vec<u16>> {
        LongSparseArray::to_string_nullable_shared(&self.base, is_self, self.value_text)
    }
}
fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
