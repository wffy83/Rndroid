// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/ArraySet.java
// Copyright (C) 2013 The Android Open Source Project

//! Cold typed constructor projection. It has the same zero-capacity physical
//! ArraySet fields; no second map or element algorithm is instantiated here.
/// fields / member / original empty ArraySet arrays / constructor owner end.
pub struct ArraySet<T> {
    _fields: super::storage::Fields<T>,
}
impl<T> Default for ArraySet<T> {
    fn default() -> Self {
        Self::new()
    }
}
impl<T> ArraySet<T> {
    /// Original zero-capacity constructor.
    pub fn new() -> Self {
        Self {
            _fields: super::storage::Fields::empty(),
        }
    }
}
