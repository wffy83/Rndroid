// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original per-DPC brightness diagnostic value. Formatting/reporting consumers are pending.
#![allow(missing_docs)]
#[derive(Clone)]
pub struct BrightnessEvent {
    pub reason: i32, pub reason_modifier: i32, pub display_id: i32, pub physical_display_id: String,
    pub time: i64, pub lux: f32, pub pre_threshold_lux: f32, pub initial_brightness: f32,
    pub brightness: f32, pub recommended_brightness: f32, pub pre_threshold_brightness: f32,
    pub hbm_mode: i32, pub hbm_max: f32, pub rbc_strength: i32, pub thermal_max: f32,
    pub power_factor: f32, pub short_term_model_active: bool, pub flags: i32,
    pub adjustment_flags: i32, pub automatic_brightness_enabled: bool, pub strategy_name: String,
}
impl BrightnessEvent {
    pub fn new(display_id: i32) -> Self {
        Self { reason: 0, reason_modifier: 0, display_id, physical_display_id: String::new(),
            time: native_framework::native_handler_runtime::uptime_millis() as i64, lux: 0.0, pre_threshold_lux: 0.0,
            initial_brightness: f32::NAN, brightness: f32::NAN, recommended_brightness: f32::NAN,
            pre_threshold_brightness: f32::NAN, hbm_mode: 0, hbm_max: 1.0, rbc_strength: 0,
            thermal_max: 1.0, power_factor: 1.0, short_term_model_active: false, flags: 0,
            adjustment_flags: 0, automatic_brightness_enabled: true, strategy_name: String::new() }
    }
}
