// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/Intent.java
// Copyright (C) 2006 The Android Open Source Project

//! Intent copy's original nullable category field, from the same ArraySet.
impl super::Utf16Categories{
    pub fn try_copy(&self)->Result<Self,native_handler_runtime::CallbackFailure>{
        self.0.as_ref().map(crate::native_array_set::Utf16StringSet::try_copy).transpose().map(Self)
    }
}
