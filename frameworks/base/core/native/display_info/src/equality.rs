// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/DisplayInfo.java
// Copyright (C) 2012 The Android Open Source Project

//! Original DisplayInfo.equals evaluation order, including the fallible mode lookup.
use super::*;
pub(in crate::native_display_info) fn reference_equal<T: PartialEq>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
    match (a, b) { (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a.as_ref() == b.as_ref(), _ => false }
}
/// Original SparseArray.contentEquals: same array/value identity precedes value equality.
pub fn thermal_rates_equal(a: &ThermalRefreshRates, b: &ThermalRefreshRates) -> bool {
    Arc::ptr_eq(a, b) || (a.len() == b.len() && a.iter().zip(b.iter())
        .all(|((ka, a), (kb, b))| ka == kb && (Arc::ptr_eq(a, b) || a.as_ref() == b.as_ref())))
}
impl DisplayInfo {
    /// Android equality, not Rust PartialEq: malformed mode data may throw in getRefreshRate.
    /// Name is intentionally excluded, and refreshRateOverride is compared through its result.
    pub fn equals(&self, b: &Self) -> binder::Result<bool> {
        let a = self;
        Ok(a.layer_stack == b.layer_stack && a.flags == b.flags && a.kind == b.kind
            && a.display_id == b.display_id && a.display_group_id == b.display_group_id
            && a.physical_address == b.physical_address && reference_equal(&a.product_info, &b.product_info)
            && a.unique_id == b.unique_id && a.app_width == b.app_width && a.app_height == b.app_height
            && a.smallest_nominal_app_width == b.smallest_nominal_app_width
            && a.smallest_nominal_app_height == b.smallest_nominal_app_height
            && a.largest_nominal_app_width == b.largest_nominal_app_width
            && a.largest_nominal_app_height == b.largest_nominal_app_height
            && a.logical_width == b.logical_width && a.logical_height == b.logical_height
            && a.cutout == b.cutout && a.rotation == b.rotation && a.mode_id == b.mode_id
            && a.render_frame_rate == b.render_frame_rate
            && a.supported_modes == b.supported_modes && a.color_mode == b.color_mode
            && a.supported_color_modes == b.supported_color_modes && reference_equal(&a.hdr, &b.hdr)
            && a.user_disabled_hdr_types == b.user_disabled_hdr_types
            && a.minimal_post_processing_supported == b.minimal_post_processing_supported
            && a.logical_density_dpi == b.logical_density_dpi && a.physical_xdpi == b.physical_xdpi
            && a.physical_ydpi == b.physical_ydpi && a.app_vsync_offset == b.app_vsync_offset
            && a.presentation_deadline == b.presentation_deadline && a.state == b.state
            && a.committed_state == b.committed_state && a.owner_uid == b.owner_uid
            && a.owner_package == b.owner_package && a.remove_mode == b.remove_mode
            && a.refresh_rate()? == b.refresh_rate()?
            && a.brightness_minimum == b.brightness_minimum && a.brightness_maximum == b.brightness_maximum
            && a.brightness_default == b.brightness_default && a.rounded_corners == b.rounded_corners
            && a.install_orientation == b.install_orientation && a.shape == b.shape
            && reference_equal(&a.layout_limited_refresh_rate, &b.layout_limited_refresh_rate)
            && crate::native_brightness_conversion_client::float_equals(a.hdr_sdr_ratio, b.hdr_sdr_ratio)
            && thermal_rates_equal(&a.thermal_refresh_rates, &b.thermal_refresh_rates)
            && a.thermal_brightness_id == b.thermal_brightness_id)
    }
}
