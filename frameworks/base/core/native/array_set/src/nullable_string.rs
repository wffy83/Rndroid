// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/ArraySet.java
// Copyright (C) 2013 The Android Open Source Project

//! AMS nullable String value projection, using the same ArraySet algorithms.
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;
/// array / external hold / immutable source supplying this same native String value / member removal.
struct SourceString {
    array: Arc<Vec<Option<String>>>,
    index: usize,
}
fn hash(value: &SourceString) -> Result<i32, CallbackFailure> {
    super::text_hash(value.array[value.index].as_ref().unwrap())
}
fn equal(a: &SourceString, b: Option<&SourceString>) -> Result<bool, CallbackFailure> {
    Ok(b.map_or(false, |b| a.array[a.index] == b.array[b.index]))
}
/// values / member / original nullable String Set physical arrays / owner end.
pub struct NullableStringSet {
    values: super::ArraySet<SourceString>,
}
impl NullableStringSet {
    /// Original empty constructor.
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            values: super::ArraySet::new(hash, equal),
        })
    }
    /// Original capacity-before-iteration addAll of nullable values. This legacy
    /// immutable source loan remains retained only by its surviving members.
    pub fn add_all(&self, values: &Arc<Vec<Option<String>>>) -> Result<(), CallbackFailure> {
        self.values
            .ensure_capacity(self.values.size().wrapping_add(values.len() as i32))?;
        for index in 0..values.len() {
            self.values.add(values[index].as_ref().map(|_| {
                Arc::new(SourceString {
                    array: values.clone(),
                    index,
                })
            }))?;
        }
        Ok(())
    }
}
impl super::IntegerSet {
    /// Same primitive projection into this actual Set, reserving before traversal.
    pub fn add_all(&self, values: &[i32]) -> Result<(), CallbackFailure> {
        self.elements
            .ensure_capacity(self.size().wrapping_add(values.len() as i32))?;
        for value in values {
            self.try_add(Some(*value))?;
        }
        Ok(())
    }
}
