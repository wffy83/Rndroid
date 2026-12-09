// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/CompatibilityInfo.java
// Copyright (C) 2006 The Android Open Source Project

//! CompatibilityInfo's process override and the reached DEFAULT_COMPATIBILITY_INFO operations.
//! Application-specific compatibility construction and coordinate translation are separate paths.

#[cfg(not(native_framework_libcore))]
extern crate self as native_compatibility_info;

use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
#[cfg(native_framework_libcore)]
use crate::native_display_metrics_value;
use std::sync::Once;
pub mod metrics;

// Java's float field has indivisible reads/writes, without an additional synchronization edge.
static OVERRIDE_INVERTED_SCALE: AtomicU32 = AtomicU32::new(0x3f80_0000);

// CompatibilityInfo's class-initialized DEFAULT_COMPATIBILITY_INFO captures
// DENSITY_DEVICE once. Later ConfigurationController writes must not change it.
static CLASS_INITIALIZATION: Once = Once::new();
static DEFAULT_APPLICATION_DENSITY: AtomicI32 = AtomicI32::new(0);

/// Original immutable default density, initialized in this same shared owner.
pub fn default_application_density() -> i32 {
    CLASS_INITIALIZATION.call_once(|| {
        let density = native_display_metrics_value::device_density();
        DEFAULT_APPLICATION_DENSITY.store(density, Ordering::Relaxed);
    });
    DEFAULT_APPLICATION_DENSITY.load(Ordering::Relaxed)
}

/// Reads the single process-level CompatibilityInfo override scale.
#[no_mangle]
pub extern "C" fn native_compatibility_info_get_override_inverted_scale() -> f32 {
    default_application_density();
    f32::from_bits(OVERRIDE_INVERTED_SCALE.load(Ordering::Relaxed))
}

/// Stores the original process override without clamping or adding a notification.
#[cfg_attr(not(native_framework_libcore), no_mangle)]
pub extern "C" fn native_compatibility_info_set_override_inverted_scale(scale: f32) {
    default_application_density();
    OVERRIDE_INVERTED_SCALE.store(scale.to_bits(), Ordering::Relaxed);
}

/// Applies default compatibility to pixel dimensions, unless a process override is active.
/// DEFAULT_COMPATIBILITY_INFO supports screens and never requires application scaling.
///
/// # Safety
/// Width and height are distinct, valid writable i32 pointers for this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn native_compatibility_info_apply_default_metrics(
    width: *mut i32, height: *mut i32, noncompat_width: i32, noncompat_height: i32,
) {
    if native_compatibility_info_get_override_inverted_scale() != 1.0 { return; }
    *width = noncompat_width;
    *height = noncompat_height;
}

/// Applies the default compatibility density without modifying other Configuration fields.
///
/// # Safety
/// Density points to one writable i32 for this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn native_compatibility_info_apply_default_configuration(
    display_density: i32, density: *mut i32,
) {
    if native_compatibility_info_get_override_inverted_scale() != 1.0 { return; }
    *density = display_density;
}

/// Default CompatibilityInfo.applyDisplayMetricsIfNeeded, not applyToDisplayMetrics.
///
/// # Safety
/// Metrics points to one exclusively borrowed C exchange for the synchronous call.
#[no_mangle]
pub unsafe extern "C" fn native_compatibility_info_apply_default_metrics_if_needed(
    metrics: *mut metrics::MetricsExchange, apply_to_size: bool,
) {
    if native_compatibility_info_get_override_inverted_scale() == 1.0 { return; }
    // The original reads the process field again after hasOverrideScale(), without a lock.
    let inverse = native_compatibility_info_get_override_inverted_scale();
    let metrics = &mut *metrics;
    let current = &mut metrics.current;
    let original = &metrics.noncompat;
    current.density = original.density * inverse;
    current.density_dpi = (original.density_dpi as f32 * inverse + 0.5) as i32;
    current.scaled_density = original.scaled_density * inverse;
    current.xdpi = original.xdpi * inverse;
    current.ydpi = original.ydpi * inverse;
    if apply_to_size {
        current.width = (current.width as f32 * inverse + 0.5) as i32;
        current.height = (current.height as f32 * inverse + 0.5) as i32;
    }
}

/// CompatibilityInfo.computeCompatibleScaling, using the caller's noncompat dimensions.
/// This does not read or modify the process default-compatibility override.
///
/// # Safety
/// New width and height point to distinct writable i32 values for this synchronous call.
#[no_mangle]
pub unsafe extern "C" fn native_compatibility_info_compute_compatible_scaling(
    width: i32, height: i32, density: f32, new_width: *mut i32, new_height: *mut i32,
) -> f32 {
    default_application_density();
    let (short_size, long_size) = if width < height { (width, height) } else { (height, width) };
    let new_short_size = (320.0_f32 * density + 0.5_f32) as i32;
    let mut aspect = long_size as f32 / short_size as f32;
    if aspect > 854.0_f32 / 480.0_f32 {
        aspect = 854.0_f32 / 480.0_f32;
    }
    let new_long_size = (new_short_size as f32 * aspect + 0.5_f32) as i32;
    let (compatible_width, compatible_height) = if width < height {
        (new_short_size, new_long_size)
    } else {
        (new_long_size, new_short_size)
    };
    let sw = width as f32 / compatible_width as f32;
    let sh = height as f32 / compatible_height as f32;
    let mut scale = if sw < sh { sw } else { sh };
    if scale < 1.0_f32 { scale = 1.0_f32; }
    *new_width = compatible_width;
    *new_height = compatible_height;
    scale
}
