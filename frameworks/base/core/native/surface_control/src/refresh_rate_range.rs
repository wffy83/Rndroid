// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/SurfaceControl.java
// Copyright (C) 2013 The Android Open Source Project

//! Original SurfaceControl.RefreshRateRange value and normalization; no display authority.
#![allow(missing_docs)]

#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[cfg(not(native_framework_libcore))]
extern crate self as native_surface_control_range;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RefreshRateRange { pub min: f32, pub max: f32 }
impl RefreshRateRange {
    pub fn new(mut min: f32, mut max: f32) -> Self {
        if min < 0.0 || max < 0.0 || min > max + 0.01_f32 {
            crate::native_log_output::error(crate::native_log_output::SYSTEM, "RefreshRateRange",
                &format!("Wrong values for min and max when initializing RefreshRateRange : {} {}",
                    native_float_client::to_string(min), native_float_client::to_string(max)));
            return Self { min: 0.0, max: 0.0 };
        }
        if min > max { std::mem::swap(&mut min, &mut max); }
        Self { min, max }
    }
}
impl std::fmt::Display for RefreshRateRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "({} {})", native_float_client::to_string(self.min), native_float_client::to_string(self.max))
    }
}
