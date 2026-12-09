// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/policy/ScreenDecorationsUtils.java
// Copyright (C) 2018 The Android Open Source Project

//! Original ScreenDecorationsUtils and RoundedCorners resource queries.
//! No display geometry, default-state cache or APP-local engine is introduced.
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Resources;
mod r {
    include!(concat!(
        env!("OUT_DIR"),
        "/native_screen_decorations_resource_ids.rs"
    ));
}

/// Reads the original support configuration from the caller's same Resources.
pub fn supports_rounded_corners_on_windows(resources: &Resources) -> Result<bool, CallbackFailure> {
    resources
        .boolean(r::CONFIG_SUPPORTSROUNDEDCORNERSONWINDOWS)
        .map_err(|error| error.into_callback_failure())
}

/// Original caller has already obtained this same Context's Resources.
/// The unique-ID getter is evaluated only after the original support gate.
pub fn window_corner_radius(
    resources: &Resources,
    display_unique_id: impl FnOnce() -> Result<Option<String>, CallbackFailure>,
) -> Result<f32, CallbackFailure> {
    if !supports_rounded_corners_on_windows(resources)? {
        return Ok(0.0);
    }
    let id = display_unique_id()?;
    let default = rounded_corner_radius(resources, id.as_deref(), Radius::Default)?.wrapping_sub(
        rounded_corner_radius(resources, id.as_deref(), Radius::DefaultAdjustment)?,
    ) as f32;
    let mut top = rounded_corner_radius(resources, id.as_deref(), Radius::Top)?.wrapping_sub(
        rounded_corner_radius(resources, id.as_deref(), Radius::TopAdjustment)?,
    ) as f32;
    if top == 0.0 {
        top = default;
    }
    let mut bottom = rounded_corner_radius(resources, id.as_deref(), Radius::Bottom)?.wrapping_sub(
        rounded_corner_radius(resources, id.as_deref(), Radius::BottomAdjustment)?,
    ) as f32;
    if bottom == 0.0 {
        bottom = default;
    }
    // Both inputs came from i32 pixel sizes converted to finite f32. The
    // original Math.min therefore has no NaN or signed-zero ambiguity here.
    Ok(if top <= bottom { top } else { bottom })
}

enum Radius {
    Default,
    Top,
    Bottom,
    DefaultAdjustment,
    TopAdjustment,
    BottomAdjustment,
}
fn rounded_corner_radius(
    resources: &Resources,
    id: Option<&str>,
    kind: Radius,
) -> Result<i32, CallbackFailure> {
    // Each original RoundedCorners getter independently calls DisplayUtils;
    // do not cache the index/array across these six original resource reads.
    let index = crate::native_display_utils::display_unique_id_config_index(id,
        |array_id| resources.string_array_classified(array_id))
        .map_err(|error| error.into_callback_failure())?;
    let (array_id, default_id) = match kind {
        Radius::Default => (r::CONFIG_ROUNDEDCORNERRADIUSARRAY, r::ROUNDED_CORNER_RADIUS),
        Radius::Top => (
            r::CONFIG_ROUNDEDCORNERTOPRADIUSARRAY,
            r::ROUNDED_CORNER_RADIUS_TOP,
        ),
        Radius::Bottom => (
            r::CONFIG_ROUNDEDCORNERBOTTOMRADIUSARRAY,
            r::ROUNDED_CORNER_RADIUS_BOTTOM,
        ),
        Radius::DefaultAdjustment => (
            r::CONFIG_ROUNDEDCORNERRADIUSADJUSTMENTARRAY,
            r::ROUNDED_CORNER_RADIUS_ADJUSTMENT,
        ),
        Radius::TopAdjustment => (
            r::CONFIG_ROUNDEDCORNERTOPRADIUSADJUSTMENTARRAY,
            r::ROUNDED_CORNER_RADIUS_TOP_ADJUSTMENT,
        ),
        Radius::BottomAdjustment => (
            r::CONFIG_ROUNDEDCORNERBOTTOMRADIUSADJUSTMENTARRAY,
            r::ROUNDED_CORNER_RADIUS_BOTTOM_ADJUSTMENT,
        ),
    };
    let array = resources
        .typed_array(array_id)
        .map_err(|error| error.into_callback_failure())?;
    let value = if index >= 0
        && index
            < array
                .length()
                .map_err(|error| error.into_callback_failure())?
    {
        array
            .dimension(index, 0)
            .map_err(|error| error.into_callback_failure())?
    } else {
        resources
            .dimension(default_id)
            .map_err(|error| error.into_callback_failure())?
    };
    // This is not a finally: an original getter failure does not call recycle.
    array
        .recycle()
        .map_err(|error| error.into_callback_failure())?;
    Ok(value)
}
