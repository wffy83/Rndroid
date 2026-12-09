// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Paint.java
// Copyright (C) 2006 The Android Open Source Project

use native_application_abi::Reference;
use std::ffi::c_void;

/// Original Paint handle and the lease that keeps it alive through SDK calls.
#[repr(C)]
pub struct PaintApiReference {
    /// Opaque Paint receiver issued by Framework.
    pub handle: *mut c_void,
    /// The original Paint or TextPaint allocation that owns this receiver.
    pub source: Reference,
}
