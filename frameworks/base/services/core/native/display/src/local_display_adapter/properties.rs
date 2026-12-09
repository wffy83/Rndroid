// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! LocalDisplayDevice.updateDisplayPropertiesLocked. Caller holds the same original DMS SyncRoot.
use super::{DeviceModes, NullMode, warn, error};
use native_framework::native_display_mode::hdr::HdrCapabilities;
use native_framework::native_surface_control_client::{StaticDisplayInfo, DynamicDisplayInfo, ModeSpecs};
use native_framework::native_display_event_receiver::FrameRateOverride;
use std::sync::Arc;

#[derive(Default)]
pub struct DeviceProperties {
    pub modes: DeviceModes,
    pub static_info: Option<Arc<StaticDisplayInfo>>,
    pub color_modes: Arc<Vec<i32>>,
    pub active_color_mode: i32,
    pub hdr: Option<Arc<HdrCapabilities>>,
    pub allm_supported: bool,
    pub game_content_supported: bool,
    pub have_pending_changes: bool,
    pub frame_rate_overrides: Arc<Vec<Arc<FrameRateOverride>>>,
}
impl DeviceProperties {
    pub fn update(&mut self, info: Arc<StaticDisplayInfo>, dynamic: &DynamicDisplayInfo,
        specs: Option<&ModeSpecs>, boot_mode_supported: bool, traversal: impl FnMut()) -> Result<bool, NullMode> {
        let fields = dynamic.fields();
        let mut changed = self.modes.update(dynamic.modes(), fields, specs, boot_mode_supported, traversal)?;
        let same_static = self.static_info.as_ref().map_or(false, |old|
            Arc::ptr_eq(old, &info) || **old == *info);
        if !same_static { self.static_info = Some(info); changed = true; }
        // AOSP's activeColorMode parameter is unused here. Do not silently fix that behavior.
        changed |= self.update_color_modes(Some(dynamic.color_modes()));
        let new_hdr = dynamic.hdr_capabilities();
        let same_hdr = self.hdr.as_ref().map_or(false, |old|
            Arc::ptr_eq(old, new_hdr) || **old == **new_hdr);
        if !same_hdr { self.hdr = Some(new_hdr.clone()); changed = true; }
        if self.allm_supported != fields.auto_low_latency_mode_supported {
            self.allm_supported = fields.auto_low_latency_mode_supported; changed = true;
        }
        if self.game_content_supported != fields.game_content_type_supported {
            self.game_content_supported = fields.game_content_type_supported; changed = true;
        }
        if changed { self.have_pending_changes = true; }
        Ok(changed)
    }

    fn update_color_modes(&mut self, modes: Option<&[i32]>) -> bool {
        let Some(modes) = modes else { return false; };
        let added = modes.iter().any(|mode| !self.color_modes.contains(mode));
        if modes.len() == self.color_modes.len() && !added { return false; }
        let mut sorted = modes.to_vec(); sorted.sort_unstable(); self.color_modes = Arc::new(sorted);
        if !self.color_modes.contains(&self.active_color_mode) {
            if self.active_color_mode != 0 {
                warn("Active color mode no longer available, reverting to default mode.");
                self.active_color_mode = 0;
            } else if let Some(first) = self.color_modes.first() {
                error("Default and active color mode is no longer available! Reverting to first available mode.");
                self.active_color_mode = *first;
            } else { error("No color modes available!"); }
        }
        true
    }

    /// Arrays.equals here compares original FrameRateOverride object identities, not uid/rate.
    /// The containing device must invalidate device info and post CHANGED only on true.
    pub fn update_frame_rate_overrides(&mut self, overrides: &[Arc<FrameRateOverride>]) -> bool {
        if self.frame_rate_overrides.len() == overrides.len()
            && self.frame_rate_overrides.iter().zip(overrides).all(|(a, b)| Arc::ptr_eq(a, b)) { return false; }
        self.frame_rate_overrides = Arc::new(overrides.to_vec());
        true
    }
}
