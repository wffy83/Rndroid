// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/DisplayDeviceInfo.java
// Copyright (C) 2012 The Android Open Source Project

//! Original server-side physical DisplayDeviceInfo, not the public/logical DisplayInfo.
#![allow(missing_docs)]
#[cfg(native_services_image)]
use native_framework::native_floating_decimal as native_float_client;

use native_framework::native_display_mode::{Mode, hdr::HdrCapabilities};
use native_framework::DeviceProductInfo;
use native_framework::native_display_event_receiver::FrameRateOverride;
use native_framework::display_geometry::{Cutout, Geometry};
use std::sync::{Arc, Mutex};

pub type InfoReference = Arc<Mutex<DisplayDeviceInfo>>;
#[derive(Clone)]
pub struct DisplayDeviceInfo {
    pub name: Option<String>, pub unique_id: Option<String>,
    pub width: i32, pub height: i32, pub mode_id: i32, pub render_frame_rate: f32,
    pub default_mode_id: i32, pub supported_modes: Arc<Vec<Arc<Mode>>>,
    pub color_mode: i32, pub supported_color_modes: Arc<Vec<i32>>, pub hdr: Option<Arc<HdrCapabilities>>,
    pub allm_supported: bool, pub game_content_supported: bool,
    pub density_dpi: i32, pub x_dpi: f32, pub y_dpi: f32,
    pub app_vsync_offset: i64, pub presentation_deadline: i64, pub flags: i32,
    pub cutout: Option<Cutout>, pub rounded_corners: Option<Geometry>, pub shape: Option<Geometry>,
    pub touch: i32, pub rotation: i32, pub kind: i32,
    /// DisplayAddress.Physical's full encoded id, retaining its port/model bits.
    pub physical_address: Option<i64>, pub product_info: Option<Arc<DeviceProductInfo>>,
    pub state: i32, pub committed_state: i32, pub owner_uid: i32, pub owner_package: Option<String>,
    pub frame_rate_overrides: Arc<Vec<Arc<FrameRateOverride>>>,
    pub brightness_min: f32, pub brightness_max: f32, pub brightness_default: f32,
    pub hdr_sdr_ratio: f32, pub install_orientation: i32,
}
impl Default for DisplayDeviceInfo {
    fn default() -> Self {
        Self { name: None, unique_id: None, width: 0, height: 0, mode_id: 0, render_frame_rate: 0.0,
            default_mode_id: 0, supported_modes: Arc::new(Vec::new()), color_mode: 0, supported_color_modes: Arc::new(vec![0]),
            hdr: None, allm_supported: false, game_content_supported: false, density_dpi: 0, x_dpi: 0.0, y_dpi: 0.0,
            app_vsync_offset: 0, presentation_deadline: 0, flags: 0, cutout: None, rounded_corners: None, shape: None,
            touch: 0, rotation: 0, kind: 0, physical_address: None, product_info: None, state: 2,
            committed_state: 0, owner_uid: 0, owner_package: None, frame_rate_overrides: Arc::new(Vec::new()),
            brightness_min: 0.0, brightness_max: 0.0, brightness_default: 0.0, hdr_sdr_ratio: f32::NAN,
            install_orientation: 0 }
    }
}
pub const DIFF_STATE: i32 = 1;
pub const DIFF_OTHER: i32 = 2;
pub const DIFF_COLOR_MODE: i32 = 4;
pub const DIFF_HDR_SDR_RATIO: i32 = 8;
fn object_equal<T: PartialEq>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
    match (a, b) { (None, None) => true, (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a.as_ref() == b.as_ref(), _ => false }
}
impl DisplayDeviceInfo {
    /// Same shallow field/reference copy as copyFrom; arrays and immutable values remain shared.
    pub fn copy_from(&mut self, other: &Self) { *self = other.clone(); }
    pub fn diff(&self, other: &Self) -> i32 {
        use native_framework::native_brightness_conversion_client::float_equals;
        let mut diff = 0;
        if self.state != other.state || self.committed_state != other.committed_state { diff |= DIFF_STATE; }
        if self.color_mode != other.color_mode { diff |= DIFF_COLOR_MODE; }
        if !float_equals(self.hdr_sdr_ratio, other.hdr_sdr_ratio) { diff |= DIFF_HDR_SDR_RATIO; }
        if self.name != other.name || self.unique_id != other.unique_id
            || self.width != other.width || self.height != other.height || self.mode_id != other.mode_id
            || self.render_frame_rate != other.render_frame_rate || self.default_mode_id != other.default_mode_id
            || self.supported_modes != other.supported_modes || self.supported_color_modes != other.supported_color_modes
            || !object_equal(&self.hdr, &other.hdr) || self.allm_supported != other.allm_supported
            || self.game_content_supported != other.game_content_supported || self.density_dpi != other.density_dpi
            || self.x_dpi != other.x_dpi || self.y_dpi != other.y_dpi || self.app_vsync_offset != other.app_vsync_offset
            || self.presentation_deadline != other.presentation_deadline || self.flags != other.flags
            || self.cutout != other.cutout || self.touch != other.touch || self.rotation != other.rotation
            || self.kind != other.kind || self.physical_address != other.physical_address
            || !object_equal(&self.product_info, &other.product_info) || self.owner_uid != other.owner_uid
            || self.owner_package != other.owner_package
            // FrameRateOverride does not override Object.equals; equal UID/rate is NOT enough.
            || self.frame_rate_overrides.len() != other.frame_rate_overrides.len()
            || !self.frame_rate_overrides.iter().zip(other.frame_rate_overrides.iter()).all(|(a,b)| Arc::ptr_eq(a,b))
            || !float_equals(self.brightness_min, other.brightness_min)
            || !float_equals(self.brightness_max, other.brightness_max)
            || !float_equals(self.brightness_default, other.brightness_default)
            || self.rounded_corners != other.rounded_corners || self.install_orientation != other.install_orientation
            || self.shape != other.shape { diff |= DIFF_OTHER; }
        diff
    }
}
fn nullable<T: std::fmt::Display>(value: &Option<T>) -> String {
    value.as_ref().map_or_else(|| "null".to_owned(), ToString::to_string)
}
impl std::fmt::Display for DisplayDeviceInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use native_float_client::to_string as number;
        use native_framework::native_display_client::{physical_address_to_string, state_to_string, type_to_string};
        let modes = self.supported_modes.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
        write!(f, "DisplayDeviceInfo{{\"{}\": uniqueId=\"{}\", {} x {}, modeId {}, renderFrameRate {}, defaultModeId {}, supportedModes [{}], colorMode {}, supportedColorModes {:?}, hdrCapabilities {}, allmSupported {}, gameContentTypeSupported {}, density {}, {} x {} dpi, appVsyncOff {}, presDeadline {}",
            nullable(&self.name), nullable(&self.unique_id), self.width, self.height, self.mode_id,
            number(self.render_frame_rate), self.default_mode_id, modes, self.color_mode, self.supported_color_modes,
            nullable(&self.hdr), self.allm_supported, self.game_content_supported, self.density_dpi,
            number(self.x_dpi), number(self.y_dpi), self.app_vsync_offset, self.presentation_deadline)?;
        if let Some(cutout) = &self.cutout {
            let text = cutout.0.diagnostic_text().map_err(|_| std::fmt::Error)?;
            write!(f, ", cutout {}", String::from_utf16_lossy(&text))?;
        }
        let touch = match self.touch { 0 => "NONE", 1 => "INTERNAL", 2 => "EXTERNAL", 3 => "VIRTUAL", _ => "" };
        write!(f, ", touch {}, rotation {}, type {}", if touch.is_empty() { self.touch.to_string() } else { touch.to_owned() },
            self.rotation, type_to_string(self.kind))?;
        if let Some(address) = self.physical_address { write!(f, ", address {}", physical_address_to_string(address))?; }
        write!(f, ", deviceProductInfo {}, state {}, committedState {}", nullable(&self.product_info),
            state_to_string(self.state), state_to_string(self.committed_state))?;
        if self.owner_uid != 0 || self.owner_package.is_some() { write!(f, ", owner {} (uid {})", nullable(&self.owner_package), self.owner_uid)?; }
        write!(f, ", frameRateOverride ")?;
        for entry in self.frame_rate_overrides.iter() { write!(f, "{entry} ")?; }
        write!(f, ", brightnessMinimum {}, brightnessMaximum {}, brightnessDefault {}, hdrSdrRatio {}",
            number(self.brightness_min), number(self.brightness_max), number(self.brightness_default), number(self.hdr_sdr_ratio))?;
        if let Some(corners) = &self.rounded_corners { write!(f, ", roundedCorners {corners}")?; }
        // AOSP deliberately omits DEVICE_DISPLAY_GROUP (bit 18) from this debug string.
        for (bit, name) in [(0, "ALLOWED_TO_BE_DEFAULT_DISPLAY"), (1, "ROTATES_WITH_CONTENT"),
            (2, "SECURE"), (3, "SUPPORTS_PROTECTED_BUFFERS"), (4, "PRIVATE"), (5, "NEVER_BLANK"),
            (6, "PRESENTATION"), (7, "OWN_CONTENT_ONLY"), (8, "ROUND"), (9, "CAN_SHOW_WITH_INSECURE_KEYGUARD"),
            (10, "DESTROY_CONTENT_ON_REMOVAL"), (11, "MASK_DISPLAY_CUTOUT"), (12, "SHOULD_SHOW_SYSTEM_DECORATIONS"),
            (13, "TRUSTED"), (14, "OWN_DISPLAY_GROUP"), (15, "ALWAYS_UNLOCKED"), (16, "TOUCH_FEEDBACK_DISABLED"),
            (17, "OWN_FOCUS"), (19, "STEAL_TOP_FOCUS_DISABLED")] {
            if self.flags & (1 << bit) != 0 { write!(f, ", FLAG_{name}")?; }
        }
        write!(f, ", installOrientation {}", self.install_orientation)?;
        if let Some(shape) = &self.shape { write!(f, ", displayShape {shape}")?; }
        write!(f, "}}")
    }
}
