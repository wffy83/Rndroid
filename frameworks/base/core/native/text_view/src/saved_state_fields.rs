// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! Pure actual TextView.SavedState field facet. Compiled once as its same-Frame
//! package leaf so View/AbsSavedState do not depend on the TextView widget.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_text_view_saved_state_fields;
#[cfg(not(native_framework_libcore))]
extern crate native_parcelable_parcel;
#[cfg(not(native_framework_libcore))]
extern crate native_spannable;

use crate::native_spannable::TextRef;
use std::sync::Arc;

/// Original TextView.SavedState fields on the actual inherited allocation.
/// These are field metadata, not virtual widget callbacks or a class registry.
pub trait TextViewSavedStateFields: Send + Sync {
    /// Original selStart and selEnd, including malformed negative endpoints.
    fn selection(&self) -> [i32; 2];
    /// Original nullable resident text; the enclosing SavedStateLease roots it.
    fn text(&self) -> Option<&TextRef>;
    /// Original focus restoration bit.
    fn frozen_with_focus(&self) -> bool;
    /// Original nullable error, with no String flattening.
    fn error(&self) -> Option<&TextRef>;
    /// Original optional raw-Parcel editor state, retaining its SAME Parcel.
    fn editor_state(&self) -> Option<&Arc<crate::native_parcelable_parcel::ParcelableParcel>>;
}
