// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/WindowInsetsAnimation.java
// Copyright (C) 2020 The Android Open Source Project

//! Original WindowInsetsAnimation identity and its nested Bounds/Callback.
//! Controller and View share these exact animation objects. The selected system
//! interpolators remain references to the original shared interpolation owner.
use crate::native_graphics_insets::Insets;
use native_handler_runtime::CallbackFailure;
use native_interpolator_client::Interpolator;
use crate::native_window_insets::WindowInsets;
use std::sync::{Arc, atomic::{AtomicU32, Ordering}};

/// One original animation, including the mutable raw fraction and alpha.
/// Relaxed scalar storage does not authorize View/APP callbacks off main.
pub struct WindowInsetsAnimation {
    type_mask: i32,
    fraction: AtomicU32,
    interpolator: Option<Interpolator>,
    duration_millis: i64,
    alpha: AtomicU32,
}
impl WindowInsetsAnimation {
    /// Original constructor: no fraction/alpha clamping or duration validation.
    pub fn new(type_mask: i32, interpolator: Option<Interpolator>, duration_millis: i64)
        -> Arc<Self> {
        Arc::new(Self { type_mask, fraction: AtomicU32::new(0.0_f32.to_bits()),
            interpolator, duration_millis, alpha: AtomicU32::new(0.0_f32.to_bits()) })
    }
    /// Original getTypeMask.
    pub fn type_mask(&self) -> i32 { self.type_mask }
    /// Original raw fraction, not a second animation clock.
    pub fn fraction(&self) -> f32 { f32::from_bits(self.fraction.load(Ordering::Relaxed)) }
    /// Original nullable interpolator branch; never clamp its result.
    pub fn interpolated_fraction(&self) -> f32 {
        match &self.interpolator {
            Some(interpolator) => interpolator.get_interpolation(self.fraction()),
            None => self.fraction(),
        }
    }
    /// Borrows the same original interpolation object.
    pub fn interpolator(&self) -> Option<&Interpolator> { self.interpolator.as_ref() }
    /// Original getDurationMillis.
    pub fn duration_millis(&self) -> i64 { self.duration_millis }
    /// Original assignment, including NaN and out-of-range values.
    pub fn set_fraction(&self, fraction: f32) {
        self.fraction.store(fraction.to_bits(), Ordering::Relaxed);
    }
    /// Original getAlpha.
    pub fn alpha(&self) -> f32 { f32::from_bits(self.alpha.load(Ordering::Relaxed)) }
    /// Original assignment, without an added range check.
    pub fn set_alpha(&self, alpha: f32) { self.alpha.store(alpha.to_bits(), Ordering::Relaxed); }
}

/// The original immutable Bounds, retaining the actual two Insets references.
/// Annotation non-null does not add a constructor check absent in Java.
pub struct Bounds {
    lower: Option<Arc<Insets>>,
    upper: Option<Arc<Insets>>,
}
impl Bounds {
    /// Original two field assignments, with no copying or sorting.
    pub fn new(lower: Option<Arc<Insets>>, upper: Option<Arc<Insets>>) -> Arc<Self> {
        Arc::new(Self { lower, upper })
    }
    /// Same original lower-bound object.
    pub fn lower_bound(&self) -> Option<Arc<Insets>> { self.lower.clone() }
    /// Same original upper-bound object.
    pub fn upper_bound(&self) -> Option<Arc<Insets>> { self.upper.clone() }
    /// Original lower calculation precedes upper calculation, preserving the
    /// first null dereference and WindowInsets.insetInsets' same-object rule.
    pub fn inset(&self, insets: Option<&Insets>) -> Result<Arc<Self>, CallbackFailure> {
        let insets = insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?.values();
        let lower = self.lower.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let lower = crate::native_window_insets::inset_insets(lower, insets);
        let upper = self.upper.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let upper = crate::native_window_insets::inset_insets(upper, insets);
        Ok(Self::new(Some(lower), Some(upper)))
    }
}

/// Original nested Callback, not a controller or a replacement View authority.
/// Implementations retain their own component/code roots through virtual calls
/// and final release; private system callbacks keep inward links to their owner.
pub trait Callback: Send + Sync {
    /// Original final getDispatchMode; preserve even values outside the annotation.
    fn dispatch_mode(&self) -> i32;
    /// Original default onPrepare is empty.
    /// # Safety
    /// Same actual View/main owner and complete callback/component/image lease.
    unsafe fn on_prepare(&self, _animation: &Arc<WindowInsetsAnimation>)
        -> Result<(), CallbackFailure> { Ok(()) }
    /// Original default onStart returns the same nullable reference. Annotation
    /// non-null is not a Native validation or permission to replace null.
    /// # Safety
    /// Same actual main callback owner and complete source as onPrepare.
    unsafe fn on_start(&self, _animation: &Arc<WindowInsetsAnimation>, bounds: Option<Arc<Bounds>>)
        -> Result<Option<Arc<Bounds>>, CallbackFailure> { Ok(bounds) }
    /// Original abstract onProgress receives the one read-only running list.
    /// # Safety
    /// The View hierarchy, callback and its APP code remain rooted on main.
    unsafe fn on_progress(&self, insets: Option<Arc<WindowInsets>>,
        running_animations: &Arc<Vec<Arc<WindowInsetsAnimation>>>)
        -> Result<Option<Arc<WindowInsets>>, CallbackFailure>;
    /// Original default onEnd is empty.
    /// # Safety
    /// Same actual main callback owner and complete source as onProgress.
    unsafe fn on_end(&self, _animation: &Arc<WindowInsetsAnimation>)
        -> Result<(), CallbackFailure> { Ok(()) }
}
