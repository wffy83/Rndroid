// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/CompatibilityInfo.java
// Copyright (C) 2006 The Android Open Source Project

//! Borrowed C value exchange for CompatibilityInfo operations; never a retained metrics owner.

/// Scalar DisplayMetrics fields in their C ABI representation.
#[repr(C)]
pub struct MetricsValues {
    /// Width in pixels.
    pub width: i32,
    /// Height in pixels.
    pub height: i32,
    /// Density in DPI.
    pub density_dpi: i32,
    /// Logical density.
    pub density: f32,
    /// Font-scaled logical density.
    pub scaled_density: f32,
    /// Physical horizontal DPI.
    pub xdpi: f32,
    /// Physical vertical DPI.
    pub ydpi: f32,
}

/// Current and original noncompat metrics, borrowed only for one synchronous operation.
#[repr(C)]
pub struct MetricsExchange {
    /// Mutable current values.
    pub current: MetricsValues,
    /// Original values, which compatibility scaling must not modify.
    pub noncompat: MetricsValues,
}
