// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original shared Launcher testing ResourceUtils value operations used by IDP.
//! Resources, TypedValue and Math stay in their original shared SDK owners.
use native_display_metrics_object_client::DisplayMetrics;
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::Resources;

pub const NAVBAR_HEIGHT: &str = "navigation_bar_height";
pub const NAVBAR_HEIGHT_LANDSCAPE: &str = "navigation_bar_height_landscape";
pub const NAVBAR_LANDSCAPE_LEFT_RIGHT_SIZE: &str = "navigation_bar_width";
pub const NAVBAR_BOTTOM_GESTURE_SIZE:&str="navigation_bar_gesture_height";
pub const NAVBAR_BOTTOM_GESTURE_LARGER_SIZE:&str="navigation_bar_gesture_larger_height";
pub const DEFAULT_NAVBAR_VALUE:i32=48;
pub const STATUS_BAR_HEIGHT: &str = "status_bar_height";
pub const STATUS_BAR_HEIGHT_LANDSCAPE: &str = "status_bar_height_landscape";
pub const STATUS_BAR_HEIGHT_PORTRAIT: &str = "status_bar_height_portrait";
pub const NAV_BAR_INTERACTION_MODE_RES_NAME: &str = "config_navBarInteractionMode";
pub fn get_navbar_size(name:&str,resources:&Resources)->Result<i32,CallbackFailure>{
    get_dimen_by_name(name,resources,DEFAULT_NAVBAR_VALUE)
}

/// Original name-based framework lookup (not a substitute for compiled APP R).
/// A missing dimension still evaluates getDisplayMetrics before pxFromDp even
/// for a negative fallback value, preserving its original failure point.
pub fn get_dimen_by_name(name: &str, resources: &Resources, default: i32)
    -> Result<i32, CallbackFailure> {
    let id = resources.named_identifier(name, "dimen", "android")
        .map_err(|error| error.into_callback_failure())?;
    if id != 0 {
        resources.dimension(id).map_err(|error| error.into_callback_failure())
    } else { Ok(px_from_dp(default as f32, &resources.display_metrics()?)) }
}

pub fn get_integer_by_name(name: &str, resources: &Resources, default: i32)
    -> Result<i32, CallbackFailure> {
    let id = resources.named_identifier(name, "integer", "android")
        .map_err(|error| error.into_callback_failure())?;
    if id == 0 { Ok(default) }
    else { resources.integer(id).map_err(|error| error.into_callback_failure()) }
}

pub fn px_from_dp(size: f32, metrics: &DisplayMetrics) -> i32 {
    // applyDimension(DIP) reads the same mutable DisplayMetrics.density only
    // once. Its DIP branch is exactly this primitive multiplication.
    let value = 1.0 * (size * metrics.density());
    if size < 0.0 { -1 } else { round_px_value_from_float(value) }
}
pub fn round_px_value_from_float(mut value: f32) -> i32 {
    let fraction = (f64::from(value) - native_java_math_sdk::floor(f64::from(value))) as f32;
    if native_java_math_sdk::abs_float(0.5 - fraction) < 0.0001 {
        value += 0.0001;
    }
    native_java_math_sdk::round_float(value)
}
