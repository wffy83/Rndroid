// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/DisplayInfo.java
// Copyright (C) 2012 The Android Open Source Project

//! Original DisplayInfo diagnostic projection, including Process.myUid's visibility boundary.
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

use super::DisplayInfo;
use native_float_client::to_string as number;
use native_display_client::{state_to_string, type_to_string, physical_address_to_string};
extern "C" { fn getuid() -> u32; }
fn nullable<T: std::fmt::Display>(value: &Option<T>) -> String {
    value.as_ref().map_or_else(|| "null".to_owned(), ToString::to_string)
}
impl std::fmt::Display for DisplayInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DisplayInfo{{\"{}\", displayId {}, displayGroupId {}", nullable(&self.name), self.display_id, self.display_group_id)?;
        for (bit, name) in [(1, "SECURE"), (0, "SUPPORTS_PROTECTED_BUFFERS"), (2, "PRIVATE"),
            (3, "PRESENTATION"), (30, "SCALING_DISABLED"), (4, "ROUND"), (5, "CAN_SHOW_WITH_INSECURE_KEYGUARD"),
            (6, "SHOULD_SHOW_SYSTEM_DECORATIONS"), (7, "TRUSTED"), (8, "OWN_DISPLAY_GROUP"),
            (9, "ALWAYS_UNLOCKED"), (10, "TOUCH_FEEDBACK_DISABLED"), (13, "REAR_DISPLAY")] {
            if self.flags & (1 << bit) != 0 { write!(f, ", FLAG_{name}")?; }
        }
        write!(f, ", real {} x {}, largest app {} x {}, smallest app {} x {}, appVsyncOff {}, presDeadline {}, mode {}{}, defaultMode {}, modes [{}], hdrCapabilities {}, userDisabledHdrTypes {:?}, minimalPostProcessingSupported {}, rotation {}, state {}, committedState {}",
            self.logical_width, self.logical_height, self.largest_nominal_app_width, self.largest_nominal_app_height,
            self.smallest_nominal_app_width, self.smallest_nominal_app_height, self.app_vsync_offset,
            self.presentation_deadline, self.mode_id, number(self.render_frame_rate), self.default_mode_id,
            self.supported_modes.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "),
            nullable(&self.hdr), self.user_disabled_hdr_types, self.minimal_post_processing_supported,
            self.rotation, state_to_string(self.state), state_to_string(self.committed_state))?;
        // AOSP's Process.myUid is the actual process UID, not the Binder caller's identity.
        if unsafe { getuid() } != 1000 { return write!(f, "}}"); }
        write!(f, ", type {}, uniqueId \"{}\", app {} x {}, density {} ({} x {}) dpi, layerStack {}, colorMode {}, supportedColorModes {:?}",
            type_to_string(self.kind), nullable(&self.unique_id), self.app_width, self.app_height,
            self.logical_density_dpi, number(self.physical_xdpi), number(self.physical_ydpi),
            self.layer_stack, self.color_mode, self.supported_color_modes)?;
        if let Some(address) = self.physical_address { write!(f, ", address {}", physical_address_to_string(address))?; }
        write!(f, ", deviceProductInfo {}", nullable(&self.product_info))?;
        if self.owner_uid != 0 || self.owner_package.is_some() { write!(f, ", owner {} (uid {})", nullable(&self.owner_package), self.owner_uid)?; }
        let orientation = match self.install_orientation {
            0 => "ROTATION_0".to_owned(), 1 => "ROTATION_90".to_owned(), 2 => "ROTATION_180".to_owned(),
            3 => "ROTATION_270".to_owned(), other => other.to_string(),
        };
        let thermal = self.thermal_refresh_rates.iter().map(|(key, value)| format!("{key}={value}")).collect::<Vec<_>>().join(", ");
        write!(f, ", removeMode {}, refreshRateOverride {}, brightnessMinimum {}, brightnessMaximum {}, brightnessDefault {}, installOrientation {}, layoutLimitedRefreshRate {}, hdrSdrRatio {}, thermalRefreshRateThrottling {{{}}}, thermalBrightnessThrottlingDataId {}}}",
            self.remove_mode, number(self.refresh_rate_override), number(self.brightness_minimum), number(self.brightness_maximum),
            number(self.brightness_default), orientation, nullable(&self.layout_limited_refresh_rate),
            if self.hdr_sdr_ratio.is_nan() { "not_available".to_owned() } else { number(self.hdr_sdr_ratio) },
            thermal, self.thermal_brightness_id.as_ref().map_or_else(|| "null".to_owned(), |v| String::from_utf16_lossy(v)))
    }
}
