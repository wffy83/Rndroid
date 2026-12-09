// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/inputmethod/InputMethodSubtypeHandle.java
// Copyright (C) 2022 The Android Open Source Project

//! The original InputMethodSubtypeHandle value used by IMMS and KeyboardLayoutManager.
//! Parsing external handles and Parcelable transport are outside this in-process call path.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::sync::Arc;

/// Original immutable encoded handle. Equality/hash use its String, not the allocation.
#[derive(Debug, PartialEq, Eq)]
pub struct InputMethodSubtypeHandle { handle: Vec<u16> }

impl InputMethodSubtypeHandle {
    /// Original of(imi, subtype): the caller reads the same Info ID and optional same
    /// subtype hash at the original invocation point. No PM query or normalization occurs here.
    pub fn of(ime_id: &str, subtype_hash: Option<i32>) -> Arc<Self> {
        Arc::new(Self { handle: format!("{ime_id}:subtype:{}", subtype_hash.unwrap_or(0))
            .to_utf16_vec() })
    }

    /// Original immutable toStringHandle value.
    pub fn string_handle(&self) -> &[u16] { &self.handle }

    /// Original Java String hash, including wrapping signed 32-bit arithmetic.
    pub fn hash_code(&self) -> i32 {
        self.handle.iter().fold(0i32, |hash, unit|
            hash.wrapping_mul(31).wrapping_add(i32::from(*unit)))
    }
}
