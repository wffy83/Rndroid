// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! DisplayPolicy-owned RefreshRatePolicy constructor and retained display modes.

use native_framework::native_display_info::DisplayInfo;
use native_framework::native_display_mode::{float_bits, Mode};
use crate::window_manager::high_refresh_rate_denylist::HighRefreshRateDenylist;
use native_framework::native_handler_runtime::CallbackFailure;
use crate::window_manager::display_content::DisplayContent;
use crate::window_manager::window_state::WindowState;
use std::sync::{Arc, Weak};

/// Per-display state; WMS remains the owner of later package/window votes.
#[allow(dead_code)]
pub(in crate::window_manager) struct RefreshRatePolicy {
    // Original mDisplayInfo aliases DisplayContent.mDisplayInfo. Only the fixed
    // default/low Mode references below are constructor snapshots.
    display: Weak<DisplayContent>,
    default_mode: Arc<Mode>,
    low_refresh_rate_mode: Option<Arc<Mode>>,
    min_supported_refresh_rate: f32,
    max_supported_refresh_rate: f32,
    non_high_refresh_rate_packages: Vec<(String, f32, f32)>,
    high_refresh_rate_denylist: Arc<HighRefreshRateDenylist>,
}

#[allow(dead_code)]
impl RefreshRatePolicy {
    /// Java `DisplayInfo.getDefaultMode()` throws before the denylist/WMS fields
    /// are assigned if `defaultModeId` is missing. The low-rate lookup retains the
    /// first original Mode identity with matching default resolution and rate.
    pub(in crate::window_manager) fn new(
        display: &Arc<DisplayContent>,
        display_info: DisplayInfo,
        high_refresh_rate_denylist: Arc<HighRefreshRateDenylist>,
    ) -> Result<Self, String> {
        let default_mode = display_info
            .supported_modes
            .iter()
            .find(|mode| mode.id() == display_info.default_mode_id)
            .cloned()
            .ok_or_else(|| {
                format!(
                    "Unable to locate mode id={},supportedModes=[{}]",
                    display_info.default_mode_id,
                    display_info
                        .supported_modes
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?;
        // DisplayInfo.getDefaultRefreshRates uses ArraySet<Float>: Float.hashCode
        // (canonicalized NaN bits) controls iteration order and Float.equals
        // controls deduplication. The policy iterates this order in reverse.
        let mut rates: Vec<(i32, f32)> = Vec::new();
        for mode in &display_info.supported_modes {
            if mode.width() != default_mode.width() || mode.height() != default_mode.height() {
                continue;
            }
            let rate = mode.refresh_rate();
            let hash = float_bits(rate) as i32;
            if !rates.iter().any(|(old_hash, _)| *old_hash == hash) {
                let insertion = rates.partition_point(|(old_hash, _)| *old_hash <= hash);
                rates.insert(insertion, (hash, rate));
            }
        }
        let mut best = default_mode.refresh_rate();
        let mut min = best;
        let mut max = best;
        for (_, rate) in rates.into_iter().rev() {
            // Java Math.min/max propagate NaN and distinguish signed zero.
            min = java_min(min, rate);
            max = java_max(max, rate);
            if rate >= 60.0 && rate < best {
                best = rate;
            }
        }
        let low = display_info
            .supported_modes
            .iter()
            .find(|mode| mode.matches(default_mode.width(), default_mode.height(), best))
            .cloned();
        Ok(Self {
            display: Arc::downgrade(display),
            default_mode,
            low_refresh_rate_mode: low,
            min_supported_refresh_rate: min,
            max_supported_refresh_rate: max,
            non_high_refresh_rate_packages: Vec::new(),
            high_refresh_rate_denylist,
        })
    }

    fn display_info(&self) -> Result<DisplayInfo, CallbackFailure> {
        self.display.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .display_info_for_policy().map_err(crate::window_manager::display_area::ordering_failure)
    }

    pub(in crate::window_manager) fn preferred_mode_id(&self, window: &WindowState) -> Result<i32, CallbackFailure> {
        let mode_id = window.attributes.preferred_display_mode_id
            .load(std::sync::atomic::Ordering::Relaxed);
        if mode_id <= 0 { return Ok(0); }
        if !window.is_animation_running_self_or_parent()? { return Ok(mode_id); }
        let modes = self.display_info()?.supported_modes;
        if let Some(mode) = modes.iter().find(|mode| mode.id() == mode_id) {
            let width = mode.width();
            let height = mode.height();
            if width != self.default_mode.width() || height != self.default_mode.height() {
                let info = self.display_info()?;
                let natural_width = if info.rotation == 1 || info.rotation == 3 {
                    info.logical_height
                } else { info.logical_width };
                if width == natural_width {
                    let info = self.display_info()?;
                    let natural_height = if info.rotation == 1 || info.rotation == 3 {
                        info.logical_width
                    } else { info.logical_height };
                    if height == natural_height { return Ok(mode_id); }
                }
            }
        }
        Ok(0)
    }

    pub(in crate::window_manager) fn preferred_min_refresh_rate(&self, window: &WindowState) -> Result<f32, CallbackFailure> {
        if window.is_animation_running_self_or_parent()? { return Ok(0.0); }
        let requested = *window.attributes.preferred_min_display_refresh_rate.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if requested > 0.0 { return Ok(requested); }
        let package = window.attributes.package_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        Ok(self.non_high_refresh_rate_packages.iter().find(|(name, _, _)|
            package.as_ref().map_or(false, |package| name.encode_utf16().eq(package.iter().copied())))
            .map_or(0.0, |(_, min, _)| *min))
    }
    pub(in crate::window_manager) fn preferred_max_refresh_rate(&self, window: &WindowState) -> Result<f32, CallbackFailure> {
        if window.is_animation_running_self_or_parent()? { return Ok(0.0); }
        let requested = *window.attributes.preferred_max_display_refresh_rate.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if requested > 0.0 { return Ok(requested); }
        let package = window.attributes.package_name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        Ok(self.non_high_refresh_rate_packages.iter().find(|(name, _, _)|
            package.as_ref().map_or(false, |package| name.encode_utf16().eq(package.iter().copied())))
            .map_or(0.0, |(_, _, max)| *max))
    }
    pub(in crate::window_manager) fn calculate_priority(&self, window: &WindowState) -> Result<i32, CallbackFailure> {
        let focused = window.is_focused()?;
        let mode_id = self.preferred_mode_id(window)?;
        Ok(if !focused && mode_id > 0 { 2 }
            else if focused && mode_id == 0 { 1 }
            else if focused && mode_id > 0 { 0 }
            else { -1 })
    }

    pub(in crate::window_manager) fn update_frame_rate_vote(&self, window: &WindowState)
        -> Result<bool, CallbackFailure> {
        let switching_type = window.service_for_surface()?.display_manager_internal()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .refresh_rate_switching_type();
        if switching_type == 0 { return Ok(window.update_frame_rate_vote(0.0, 0)); }
        if window.is_animation_running_self_or_parent()? {
            return Ok(window.update_frame_rate_vote(0.0, 0));
        }
        if switching_type != 3 {
            let mode_id = window.attributes.preferred_display_mode_id
                .load(std::sync::atomic::Ordering::Relaxed);
            if mode_id > 0 {
                let modes = self.display_info()?.supported_modes;
                if let Some(mode) = modes.iter().find(|mode| mode.id() == mode_id) {
                    return Ok(window.update_frame_rate_vote(mode.refresh_rate(), 100));
                }
            }
        }
        let preferred_rate = *window.attributes.preferred_refresh_rate.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if preferred_rate > 0.0 { return Ok(window.update_frame_rate_vote(preferred_rate, 0)); }
        if switching_type != 3 {
            let package = window.attributes.package_name.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if self.high_refresh_rate_denylist.is_denylisted_utf16(package.as_deref()) {
                let mode = self.low_refresh_rate_mode.as_ref()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                return Ok(window.update_frame_rate_vote(mode.refresh_rate(), 100));
            }
        }
        Ok(window.update_frame_rate_vote(0.0, 0))
    }
}

/// Same WindowState-owned FrameRateVote, including Java's +/-0.01f equality
/// and NaN behavior. No DisplayPolicy/WMS shadow vote is retained.
#[derive(Default)]
pub(in crate::window_manager) struct FrameRateVote {
    pub(in crate::window_manager) refresh_rate: f32,
    pub(in crate::window_manager) compatibility: i32,
}
impl FrameRateVote {
    pub(in crate::window_manager) fn update(&mut self, refresh_rate: f32, compatibility: i32) -> bool {
        let rate_equals = self.refresh_rate <= refresh_rate + 0.01
            && self.refresh_rate >= refresh_rate - 0.01;
        if rate_equals && self.compatibility == compatibility { return false; }
        self.refresh_rate = refresh_rate;
        self.compatibility = compatibility;
        true
    }
}

fn java_min(left: f32, right: f32) -> f32 {
    if left.is_nan() || right.is_nan() {
        f32::NAN
    } else if left == 0.0 && right == 0.0 && (left.is_sign_negative() || right.is_sign_negative()) {
        -0.0
    } else {
        left.min(right)
    }
}
fn java_max(left: f32, right: f32) -> f32 {
    if left.is_nan() || right.is_nan() {
        f32::NAN
    } else if left == 0.0 && right == 0.0 && (left.is_sign_positive() || right.is_sign_positive()) {
        0.0
    } else {
        left.max(right)
    }
}
