// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/LinearLayout.java
// Copyright (C) 2006 The Android Open Source Project

//! LinearLayout's original field access, baseline and requestLayout boundaries.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;

impl LayoutParams {
    /// Original size-and-weight constructor.
    pub fn with_weight(width: i32, height: i32, weight: f32) -> Arc<Self> {
        Arc::new(Self { margins: crate::native_view::MarginLayoutParams::new(width, height),
            values: Mutex::new((weight, -1)) })
    }
    /// Writes the original public layout_weight field on this same parameter.
    pub fn set_weight(&self, weight: f32) {
        self.values.lock().unwrap_or_else(|e| e.into_inner()).0 = weight;
    }
    /// Writes the original public layout_gravity field.
    pub fn set_layout_gravity(&self, gravity: i32) {
        self.values.lock().unwrap_or_else(|e| e.into_inner()).1 = gravity;
    }
}

impl LinearLayout {
    /// Original getOrientation field.
    pub fn orientation(&self) -> i32 { self.fields.lock().unwrap_or_else(|e| e.into_inner()).orientation }
    /// Original getGravity field.
    pub fn gravity(&self) -> i32 { self.fields.lock().unwrap_or_else(|e| e.into_inner()).gravity }
    /// Original baseline-alignment field.
    pub fn baseline_aligned(&self) -> bool { self.fields.lock().unwrap_or_else(|e| e.into_inner()).baseline_aligned }
    /// Original setBaselineAligned has no requestLayout suffix.
    pub fn set_baseline_aligned(&self, aligned: bool) {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).baseline_aligned = aligned;
    }
    /// Original largest-child flag.
    pub fn measure_with_largest_child(&self) -> bool { self.fields.lock().unwrap_or_else(|e| e.into_inner()).use_largest_child }
    /// Original largest-child assignment, without an extra invalidation.
    pub fn set_measure_with_largest_child(&self, enabled: bool) {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).use_largest_child = enabled;
    }
    /// Original selected baseline child index.
    pub fn baseline_aligned_child_index(&self) -> i32 {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).baseline_aligned_child_index
    }
    /// Validates against the live child count before committing the index.
    pub fn set_baseline_aligned_child_index(&self, index: i32) -> Result<(), CallbackFailure> {
        if index < 0 || index as usize >= self.group.child_count() {
            let message = format!("base aligned child index out of range (0, {})", self.group.child_count());
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &message.to_utf16_vec())));
        }
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).baseline_aligned_child_index = index;
        Ok(())
    }
    /// Original configured weight sum.
    pub fn weight_sum(&self) -> f32 { self.fields.lock().unwrap_or_else(|e| e.into_inner()).weight_sum }
    /// Math.max(0, weightSum), retaining Java's NaN result.
    pub fn set_weight_sum(&self, weight: f32) {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).weight_sum =
            if weight.is_nan() || weight > 0.0 { weight } else { 0.0 };
    }
    /// Replaces only the relative-horizontal gravity bits.
    pub fn set_horizontal_gravity(&self, gravity: i32) -> Result<(), CallbackFailure> {
        let gravity = gravity & 0x0080_0007;
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.gravity & 0x0080_0007 == gravity { return Ok(()); }
            fields.gravity = (fields.gravity & !0x0080_0007) | gravity;
        }
        self.group.view().request_layout()
    }
    /// Replaces only the vertical gravity bits.
    pub fn set_vertical_gravity(&self, gravity: i32) -> Result<(), CallbackFailure> {
        let gravity = gravity & 0x70;
        {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            if fields.gravity & 0x70 == gravity { return Ok(()); }
            fields.gravity = (fields.gravity & !0x70) | gravity;
        }
        self.group.view().request_layout()
    }
    /// Original generateDefaultLayoutParams, including null for an unknown orientation.
    pub fn default_layout_params(&self) -> Option<Arc<LayoutParams>> {
        match self.orientation() {
            0 => Some(LayoutParams::new(-2, -2)),
            1 => Some(LayoutParams::new(-1, -2)),
            _ => None,
        }
    }
    pub(super) fn baseline(&self) -> Result<i32, CallbackFailure> {
        if self.baseline_aligned_child_index() < 0 { return Ok(-1); }
        if self.group.child_count() as i32 <= self.baseline_aligned_child_index() {
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &"mBaselineAlignedChildIndex of LinearLayout set to an index that is out of bounds."
                    .to_utf16_vec())));
        }
        let child = self.measure_child(self.baseline_aligned_child_index() as usize)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let baseline = child.get_baseline()?;
        if baseline == -1 {
            if self.baseline_aligned_child_index() == 0 { return Ok(-1); }
            return Err(native_throwable_sdk::runtime_exception_message(Some(
                &"mBaselineAlignedChildIndex of LinearLayout points to a View that doesn't know how to get its baseline."
                    .to_utf16_vec())));
        }
        let mut top = self.fields.lock().unwrap_or_else(|e| e.into_inner()).baseline_child_top;
        if self.orientation() == 1 {
            match self.gravity() & 0x70 {
                0x50 => top = self.group.view().height()
                    .wrapping_sub(self.group.view().padding()[3])
                    .wrapping_sub(self.fields.lock().unwrap_or_else(|e| e.into_inner()).total_length),
                0x10 => top = top.wrapping_add(self.group.view().height()
                    .wrapping_sub(self.group.view().padding()[1])
                    .wrapping_sub(self.group.view().padding()[3])
                    .wrapping_sub(self.fields.lock().unwrap_or_else(|e| e.into_inner()).total_length) / 2),
                _ => {}
            }
        }
        let parameters = super::measurement::params(&child)?;
        Ok(top.wrapping_add(super::measurement::margins(parameters.as_ref())?[1])
            .wrapping_add(baseline))
    }
}
