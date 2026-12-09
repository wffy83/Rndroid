// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.util.DisplayUtils (core/java/android/util/DisplayUtils.java).
//! Stateless operations; borrowed IDs/Resources reads and Mode arrays are never retained.

#[cfg(not(native_framework_libcore))]
extern crate self as native_display_utils;
#[cfg(not(native_framework_libcore))]
extern crate native_display_mode;

use crate::native_display_mode::Mode;
use std::sync::Arc;
mod r {
    include!(concat!(env!("OUT_DIR"), "/display_utils_resource_ids.rs"));
}

/// Original config_displayUniqueIdArray lookup, including the null/empty early return.
/// The caller synchronously reads its same Resources; original read errors pass through.
/// Native resource/display IDs use lossless UTF-8, whose equality matches their UTF-16 data.
pub fn display_unique_id_config_index<E>(
    display_unique_id: Option<&str>,
    read_ids: impl FnOnce(u32) -> Result<Vec<Option<String>>, E>,
) -> Result<i32, E> {
    let Some(id) = display_unique_id.filter(|id| !id.is_empty()) else { return Ok(-1); };
    let ids = read_ids(r::CONFIG_DISPLAYUNIQUEIDARRAY)?;
    Ok(ids.iter().position(|candidate| candidate.as_deref() == Some(id))
        .map_or(-1, |index| index as i32))
}

/// Returns the same first Mode with strictly maximum positive physical width.
/// Null/empty arrays and arrays with no positive width return None. Rust's typed array
/// carries valid Mode references; no Mode, display configuration or cache is fabricated.
pub fn maximum_resolution_display_mode(modes: Option<&[Arc<Mode>]>) -> Option<Arc<Mode>> {
    let modes = modes?;
    let mut max_width = 0;
    let mut target = None;
    for mode in modes {
        if mode.width() > max_width {
            max_width = mode.width();
            target = Some(Arc::clone(mode));
        }
    }
    target
}

/// Original physical-pixel size ratio, including float division and Math.min behavior.
pub fn physical_pixel_display_size_ratio(
    physical_width: i32, physical_height: i32, current_width: i32, current_height: i32,
) -> f32 {
    if physical_width == current_width && physical_height == current_height { return 1.0; }
    let width_ratio = current_width as f32 / physical_width as f32;
    let height_ratio = current_height as f32 / physical_height as f32;
    // Math.min propagates NaN and selects negative zero rather than f32::min's behavior.
    if width_ratio.is_nan() { width_ratio }
    else if width_ratio == 0.0 && height_ratio == 0.0 && height_ratio.is_sign_negative() {
        height_ratio
    } else if width_ratio <= height_ratio { width_ratio } else { height_ratio }
}
