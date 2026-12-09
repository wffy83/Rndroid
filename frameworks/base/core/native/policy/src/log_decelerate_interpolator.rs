// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/policy/LogDecelerateInterpolator.java
// Copyright (C) 2014 The Android Open Source Project

//! Android 14 com.android.internal.policy.LogDecelerateInterpolator.

/// The original two parameters and constructor-computed scale, not an
/// approximation of the interpolation curve.
pub struct LogDecelerateInterpolator {
    base: i32,
    drift: i32,
    log_scale: f32,
}

impl LogDecelerateInterpolator {
    /// Computes the same float-cast result as the AOSP Java constructor.
    pub fn new(base: i32, drift: i32) -> Self {
        let log_scale = 1.0 / Self::compute_log(1.0, base, drift);
        Self { base, drift, log_scale }
    }

    fn compute_log(t: f32, base: i32, drift: i32) -> f32 {
        (-(base as f64).powf(-(t as f64))) as f32 + 1.0 + (drift as f32 * t)
    }

    /// Original Interpolator.getInterpolation result.
    pub fn get_interpolation(&self, t: f32) -> f32 {
        Self::compute_log(t, self.base, self.drift) * self.log_scale
    }
}
