// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/animation/Animation.java
// Copyright (C) 2006 The Android Open Source Project

//! Original AlphaAnimation API used by ProgressBar, sharing Animation's one base body.
use super::{Animation, Transformation};
use native_handler_runtime::CallbackFailure;
use native_interpolator_client::Interpolator;

/// Actual ProgressBar field object; no second timing state or interpolator engine.
pub struct AlphaAnimation(Animation);
impl AlphaAnimation {
    /// Original default superclass initialization before the two alpha fields.
    pub fn new(from: f32, to: f32) -> Self { Self(Animation::alpha_value(from, to)) }
    /// Transfers this AlphaAnimation through its original Animation superclass.
    pub fn into_animation(self) -> Animation { self.0 }
    /// Same original reset, including its intentionally retained start/end flags.
    pub fn reset(&self) { self.0.reset(); }
    /// Same repeat mode field.
    pub fn set_repeat_mode(&self, mode: i32) { self.0.set_repeat_mode(mode); }
    /// Same normalization of negative repeat count to INFINITE.
    pub fn set_repeat_count(&self, count: i32) { self.0.set_repeat_count(count); }
    /// Same negative-duration failure before duration mutation.
    pub fn set_duration(&self, duration: i64) -> Result<(), CallbackFailure> { self.0.set_duration(duration) }
    /// Transfer the existing shared interpolator into its platform owner reference;
    /// no new internal C retain/evaluate/release path is introduced.
    pub fn set_interpolator(&self, interpolator: Interpolator) {
        self.0.set_interpolator(crate::native_interpolator_owner::SharedInterpolator::from_api_owned(interpolator));
    }
    /// Same cycle restart, without resetting oneMoreTime or closing CloseGuard.
    pub fn set_start_time(&self, time: i64) { self.0.set_start_time(time); }
    /// Same superclass time/cycle path and AlphaAnimation.applyTransformation.
    pub fn get_transformation(&self, time: i64, output: &Transformation) -> Result<bool, CallbackFailure> {
        self.0.get_transformation(time, output)
    }
}
