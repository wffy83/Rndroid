// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/PooledStringWriter.java
//   Copyright (C) 2015 The Android Open Source Project

//! Complete core/java/android/os/PooledStringWriter.java.
//! Holding table: output / external exclusive loan / caller's same Parcel and
//! ReadWriteHelper / writer Drop; pool / member original Core HashMap / nullable
//! immutable UTF-16 keys and integer indices / writer Drop. Clones
//! retain the same text data; no query copies it or has a separate
//! null-entry table. HashMap.put owns its original allocation/commit prefix.
//! Writer Drop frees this cache, never calls finish or recycles the caller's Parcel.
//! Local ownership constraint/P2: pool operations require an exclusive Rust
//! borrow. Safe aliases of this pool and helper-driven reentry into this same
//! pool are excluded; ordinary Parcel reborrows remain supported. There is no
//! current Native AssistStructure consumer, and Java pool reentry equivalence
//! is not claimed. No new shared Parcel access mechanism is introduced.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use crate::native_parcel_owner::parcel::Parcel;
use native_core_oj::{
    native_integer_hash_map::{HashMap, Key as HashKey},
    native_java_lang_string::value::SharedUtf16,
};
use native_handler_runtime::CallbackFailure;
use std::cmp::Ordering;

#[derive(Clone)]
struct StringKey(Option<SharedUtf16>);
impl PartialEq for StringKey {
    fn eq(&self, other: &Self) -> bool {
        self.0.as_ref().map(|value| value.as_slice()) == other.0.as_ref().map(|value| value.as_slice())
    }
}
impl Eq for StringKey {}
impl HashKey for StringKey {
    fn class_hash(&self) -> i32 {
        self.0.as_ref().map_or(0, |value| {
            value.as_slice().iter().fold(0i32, |hash, unit| {
                hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
            })
        })
    }
    fn compare(&self, other: &Self) -> Ordering {
        // String's Comparable order over UTF-16. The private map exposes no
        // iteration or node identities; null's stable position needs no invented
        // Object identity hash, and does not change allocation/put commit steps.
        self.0
            .as_ref()
            .map(|value| value.as_slice())
            .cmp(&other.0.as_ref().map(|value| value.as_slice()))
    }
    fn comparable_order(&self,other:&Self)->Option<Ordering>{if self.0.is_some()&&other.0.is_some(){Some(self.compare(other))}else{None}}
}

/// Original temporary pool encoder on one real Parcel. finish is explicit.
pub struct PooledStringWriter<'a, 'source> {
    output: &'a mut Parcel<'source>,
    pool: HashMap<StringKey, i32>,
    start: i32,
    next: i32,
}
impl<'a, 'source> PooledStringWriter<'a, 'source> {
    /// Original mOut/map initialization, dataPosition snapshot, then writeInt(0).
    pub fn new(output: Option<&'a mut Parcel<'source>>) -> Result<Self, CallbackFailure> {
        let output = output.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let writer = Self {
            start: output.data_position(),
            output,
            // V is the original primitive pool index, with data-only Clone.
            pool: unsafe { HashMap::new() },
            next: 0,
        };
        writer.output.write_int(0)?;
        Ok(writer)
    }
    /// Original map.size, which may exceed mNext after a failed new-string write.
    pub fn string_count(&self) -> i32 {
        self.pool.len() as i32
    }
    /// Short reborrow of the original mOut for legal ordinary-field interleaving.
    pub fn parcel(&mut self) -> &mut Parcel<'source> {
        self.output
    }
    /// Original nullable String lookup. A new mapping is committed before either
    /// wire write; mNext increments only after writeString returns successfully.
    pub fn write_string(&mut self, value: Option<&SharedUtf16>) -> Result<(), CallbackFailure> {
        let key = StringKey(value.cloned());
        if let Some(current) = self.pool.get_key(&key) {
            return self.output.write_int(current);
        }
        // Core put preserves first-table/node failures and, separately, an
        // entry already committed before a failing resize. Never pre-reserve
        // here: even a put error can have changed getStringCount/next lookup.
        self.pool
            .put(key, self.next)?;
        self.output
            .write_int(self.next.wrapping_add(1).wrapping_neg())?;
        self.output.write_string(value.map(|value| value.as_slice()))?;
        self.next = self.next.wrapping_add(1);
        Ok(())
    }
    /// Original snapshot/rewind/write/restore, without a finally guard. If the
    /// original int writer fails, the cursor remains at that native failure prefix.
    /// Repeated finish and subsequent writes use the same original map/mNext.
    pub fn finish(&mut self) -> Result<(), CallbackFailure> {
        let position = self.output.data_position();
        self.output.set_data_position(self.start);
        self.output.write_int(self.next)?;
        self.output.set_data_position(position);
        Ok(())
    }
}
