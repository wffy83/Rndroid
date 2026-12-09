// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/AppBatteryTracker.java
// Copyright (C) 2022 The Android Open Source Project

//! AppBatteryTracker.AppBatteryPolicy's construction-time resource inputs.
//! These values stay with this policy, not ActiveServices' exemption checker or a new cache.
#![allow(missing_docs)]

#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub(crate) mod ids { include!(concat!(env!("OUT_DIR"), "/app_battery_policy_resource_ids.rs")); }

pub(crate) fn window_resource_id() -> u32 { ids::CONFIG_BG_CURRENT_DRAIN_WINDOW }

/// The original Context Resources and ActivityManager.isLowRamDeviceStatic operations.
pub trait AppBatteryPolicyResources: Send + Sync {
    fn boolean(&self, id: u32) -> Result<bool, String>;
    fn integer(&self, id: u32) -> Result<i32, String>;
    fn float_array(&self, id: u32) -> Result<Vec<f32>, String>;
    fn is_low_ram_device_static(&self) -> Result<bool, String>;
}

/// The original tracker and its policy, before onSystemReady enables polling.
pub struct AppBatteryTracker {
    pub base: super::app_state_tracker::BaseAppStateTracker,
    pub policy: super::app_state_tracker::BaseAppStatePolicy,
    pub defaults: AppBatteryPolicyDefaults,
    pub polling_interval_ms: i64,
    pub polling_min_interval_ms: i64,
}
impl AppBatteryTracker {
    pub fn new(base: super::app_state_tracker::BaseAppStateTracker) -> Result<Self, String> {
        let defaults = AppBatteryPolicyDefaults::read(base.context.as_ref())?;
        let policy = super::app_state_tracker::BaseAppStatePolicy::new(
            "bg_current_drain_monitor_enabled", defaults.monitor_enabled);
        Ok(Self { base, policy, defaults,
            polling_interval_ms: 30 * 60_000, polling_min_interval_ms: 5 * 60_000 })
    }
}

/// Immutable constructor defaults. Live DeviceConfig state and tracker events are separate
/// AppBatteryPolicy work; reading defaults does not enable a tracker or mark it ready.
pub struct AppBatteryPolicyDefaults {
    pub monitor_enabled: bool,
    pub restricted_bucket_thresholds: [f32; 2],
    pub bg_restricted_thresholds: [f32; 2],
    pub window_ms: i64,
    pub interaction_grace_period_ms: i64,
    pub media_playback_min_duration_ms: i64,
    pub location_min_duration_ms: i64,
    pub event_duration_based_threshold_enabled: bool,
    pub auto_restrict_abusive_apps_enabled: bool,
    pub types_to_restricted_bucket: i32,
    pub types_to_bg_restricted: i32,
    pub power_components: i32,
    pub exempted_types: i32,
    pub high_threshold_by_bg_location: bool,
}

impl AppBatteryPolicyDefaults {
    pub fn read(context: &(impl AppBatteryPolicyResources + ?Sized)) -> Result<Self, String> {
        // Keep AOSP's read order and four separate low-RAM selections, including a failed
        // resource read before any later read. Do not clamp, normalize NaN or invent a value
        // when a configuration supplies an undersized array.
        let monitor_enabled = context.boolean(ids::CONFIG_BG_CURRENT_DRAIN_MONITOR_ENABLED)?;
        let restricted = threshold(context, ids::CONFIG_BG_CURRENT_DRAIN_THRESHOLD_TO_RESTRICTED_BUCKET)?;
        let bg_restricted = threshold(context, ids::CONFIG_BG_CURRENT_DRAIN_THRESHOLD_TO_BG_RESTRICTED)?;
        let window_ms = millis(context.integer(ids::CONFIG_BG_CURRENT_DRAIN_WINDOW)?);
        let restricted_high = threshold(context, ids::CONFIG_BG_CURRENT_DRAIN_HIGH_THRESHOLD_TO_RESTRICTED_BUCKET)?;
        let bg_restricted_high = threshold(context, ids::CONFIG_BG_CURRENT_DRAIN_HIGH_THRESHOLD_TO_BG_RESTRICTED)?;
        let media_playback_min_duration_ms = millis(context.integer(ids::CONFIG_BG_CURRENT_DRAIN_MEDIA_PLAYBACK_MIN_DURATION)?);
        let location_min_duration_ms = millis(context.integer(ids::CONFIG_BG_CURRENT_DRAIN_LOCATION_MIN_DURATION)?);
        let event_duration_based_threshold_enabled = context.boolean(ids::CONFIG_BG_CURRENT_DRAIN_EVENT_DURATION_BASED_THRESHOLD_ENABLED)?;
        let auto_restrict_abusive_apps_enabled = context.boolean(ids::CONFIG_BG_CURRENT_DRAIN_AUTO_RESTRICT_ABUSIVE_APPS)?;
        let types_to_restricted_bucket = context.integer(ids::CONFIG_BG_CURRENT_DRAIN_TYPES_TO_RESTRICTED_BUCKET)?;
        let types_to_bg_restricted = context.integer(ids::CONFIG_BG_CURRENT_DRAIN_TYPES_TO_BG_RESTRICTED)?;
        let power_components = context.integer(ids::CONFIG_BG_CURRENT_DRAIN_POWER_COMPONENTS)?;
        let exempted_types = context.integer(ids::CONFIG_BG_CURRENT_DRAIN_EXEMPTED_TYPES)?;
        let high_threshold_by_bg_location = context.boolean(ids::CONFIG_BG_CURRENT_DRAIN_HIGH_THRESHOLD_BY_BG_LOCATION)?;
        Ok(Self {
            monitor_enabled,
            restricted_bucket_thresholds: [restricted, restricted_high],
            bg_restricted_thresholds: [bg_restricted, bg_restricted_high],
            window_ms, interaction_grace_period_ms: window_ms,
            media_playback_min_duration_ms, location_min_duration_ms,
            event_duration_based_threshold_enabled, auto_restrict_abusive_apps_enabled,
            types_to_restricted_bucket, types_to_bg_restricted, power_components, exempted_types,
            high_threshold_by_bg_location,
        })
    }
}

fn millis(seconds: i32) -> i64 {
    // In Java both operands are int; overflow precedes widening into the long field.
    i64::from(seconds.wrapping_mul(1000))
}

fn threshold(context: &(impl AppBatteryPolicyResources + ?Sized), id: u32) -> Result<f32, String> {
    let values = context.float_array(id)?;
    let index = usize::from(context.is_low_ram_device_static()?);
    values.get(index).copied().ok_or_else(|| format!(
        "AppBatteryPolicy threshold index {index} out of bounds for length {}", values.len()))
}
