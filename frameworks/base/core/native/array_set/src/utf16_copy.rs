// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/ArraySet.java
// Copyright (C) 2013 The Android Open Source Project

//! Actual ArraySet copy constructor retains immutable String members.
use super::Utf16StringSet;
use native_handler_runtime::CallbackFailure;
impl Utf16StringSet {
    /// Original ArraySet(ArraySet) copy; allocation failure leaves the source intact.
    pub fn try_copy(&self) -> Result<Self, CallbackFailure> {
        Ok(Self {
            elements: super::ArraySet::copy_of(
                Some(&self.elements),
                super::units_hash,
                super::units_equals,
            )?,
        })
    }
}
