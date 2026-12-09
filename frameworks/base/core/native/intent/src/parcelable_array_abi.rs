// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/Intent.java
// Copyright (C) 2006 The Android Open Source Project

use native_application_abi::Reference;
use native_bundle_object_abi::ParcelableReference;

/// A synchronous loan of an Intent, another Parcelable, or a null array slot.
#[repr(C)]
pub(super) struct ParcelableArrayLoan {
    pub intent: *const Reference,
    pub other: *const ParcelableReference,
}
