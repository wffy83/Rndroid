// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DisplayManagerInternal value types and callbacks.
#![allow(missing_docs)]
mod group_listener;
mod power_callbacks;
mod power_request;

pub use group_listener::{DisplayGroupListener, DisplayGroupListenerHandle};
pub use power_callbacks::{DisplayPowerCallbacks, DisplayPowerCallbacksHandle};
pub use power_request::DisplayPowerRequest;
pub use crate::native_sensor_manager_reference::SensorManagerReference;

pub struct DisplayProperties {
    pub display_id: i32,
    pub has_content: bool,
    pub requested_refresh_rate: f32,
    pub requested_mode_id: i32,
    pub requested_min_refresh_rate: f32,
    pub requested_max_refresh_rate: f32,
    pub prefer_minimal_post_processing: bool,
    pub disable_hdr_conversion: bool,
    pub in_traversal: bool,
}
/// Original DisplayManagerInternal.RefreshRateLimitation immutable record.
#[derive(Clone)]
pub struct RefreshRateLimitation {
    pub kind: i32,
    pub range: crate::native_display_info::RefreshRateRange,
}
