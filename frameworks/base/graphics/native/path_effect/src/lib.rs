// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/PathEffect.java
// Copyright (C) 2006 The Android Open Source Project

//! Per-instance PathEffect ownership backed by the original shared HWUI/Skia owner.
#![deny(warnings)]
#![deny(missing_docs)]

use std::ffi::c_void;

extern "C" {
    fn native_hwui_dash_path_effect_create(
        intervals: *const f32,
        count: i32,
        phase: f32,
    ) -> *mut c_void;
    fn native_hwui_path_effect_destroy(effect: *mut c_void);
}

/// An effect object; a null native effect is valid and distinct from no object.
#[derive(Debug)]
pub struct PathEffect(*mut c_void);

impl PathEffect {
    /// Constructs DashPathEffect, including the original odd-length truncation.
    pub fn dash(intervals: &[f32], phase: f32) -> Result<Self, String> {
        let count = i32::try_from(intervals.len())
            .map_err(|_| "DashPathEffect interval count exceeds Android array limit".to_owned())?;
        if count < 2 {
            return Err("DashPathEffect requires at least two intervals".to_owned());
        }
        // SAFETY: The original constructor copies the intervals synchronously.
        Ok(Self(unsafe {
            native_hwui_dash_path_effect_create(intervals.as_ptr(), count, phase)
        }))
    }

    /// Borrows the nullable native handle; consumers must retain before this object drops.
    pub fn as_native_ptr(&self) -> *mut c_void {
        self.0
    }
}

impl Drop for PathEffect {
    fn drop(&mut self) {
        // SAFETY: Releases this object's one reference, or safely ignores null.
        unsafe { native_hwui_path_effect_destroy(self.0) };
    }
}
