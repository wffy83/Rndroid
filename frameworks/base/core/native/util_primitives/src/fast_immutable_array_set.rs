// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/util/FastImmutableArraySet.java
//   Copyright (C) 2011 The Android Open Source Project

//! Complete android.util.FastImmutableArraySet.java declared members and FastIterator.
//! Holding table: contents / member / original fixed array / last set/iterator/array escape;
//! iterator / cached member / same cursor and array / final set or iterator escape.
//! The iterator has no back-reference to the set. Scalar locks protect Rust array/index
//! accesses only; no callback or payload destruction occurs under those locks. The class's
//! deliberate iterator reuse, nullable constructor and postincrement-on-failure are retained.
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};
/// Original fixed-length mutable reference array; entries retain actual object identities.
pub type Contents<T> = Arc<Mutex<Box<[Option<Arc<T>>]>>>;
/// Original immutable set wrapper (not an immutable copy of its backing array).
pub struct FastImmutableArraySet<T> {
    contents: Option<Contents<T>>,
    iterator: Mutex<Option<Arc<FastIterator<T>>>>,
}
impl<T> FastImmutableArraySet<T> {
    /// Original constructor stores null or the same caller-owned array without checking it.
    pub fn new(contents: Option<Contents<T>>) -> Self {
        Self {
            contents,
            iterator: Mutex::new(None),
        }
    }
    /// Length of the original array; null fails here, not at construction.
    pub fn size(&self) -> Result<i32, CallbackFailure> {
        let contents = self
            .contents
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(contents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len() as i32)
    }
    /// Reuses and resets the exact same iterator, including when another alias is active.
    pub fn iterator(&self) -> Arc<FastIterator<T>> {
        let mut cached = self
            .iterator
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match &*cached {
            Some(iterator) => {
                *iterator
                    .index
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = 0;
                Arc::clone(iterator)
            }
            None => {
                let iterator = Arc::new(FastIterator {
                    contents: self.contents.clone(),
                    index: Mutex::new(0),
                });
                *cached = Some(Arc::clone(&iterator));
                iterator
            }
        }
    }
}
/// Original reusable iterator; exhaustion uses array access errors, not NoSuchElementException.
pub struct FastIterator<T> {
    contents: Option<Contents<T>>,
    index: Mutex<i32>,
}
impl<T> FastIterator<T> {
    /// Original != length (not < length), even after a failed next has incremented the index.
    pub fn has_next(&self) -> Result<bool, CallbackFailure> {
        let index = *self
            .index
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let contents = self
            .contents
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(index
            != contents
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .len() as i32)
    }
    /// Returns the same nullable object, with postincrement committed before null/range failure.
    pub fn next(&self) -> Result<Option<Arc<T>>, CallbackFailure> {
        let index = {
            let mut value = self
                .index
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let old = *value;
            *value = value.wrapping_add(1);
            old
        };
        let contents = self
            .contents
            .as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (value, length) = {
            let values = contents
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (
                usize::try_from(index)
                    .ok()
                    .and_then(|index| values.get(index).cloned()),
                values.len(),
            )
        };
        value.ok_or_else(|| {
            let message: Vec<u16> = format!("length={length}; index={index}")
                .encode_utf16()
                .collect();
            native_throwable_sdk::array_index_out_of_bounds_message(Some(&message))
        })
    }
    /// Original unconditional UnsupportedOperationException, with no message.
    pub fn remove(&self) -> Result<(), CallbackFailure> {
        Err(native_throwable_sdk::unsupported_operation_message(None))
    }
}
