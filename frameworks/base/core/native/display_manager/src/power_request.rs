// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original DisplayManagerInternal.DisplayPowerRequest value, also used at its narrow C ABI.
#![allow(missing_docs)]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct DisplayPowerRequest {
    pub policy: i32,
    pub use_proximity_sensor: bool,
    pub screen_brightness_override: f32,
    pub screen_auto_brightness_adjustment_override: f32,
    pub low_power_mode: bool,
    pub screen_low_power_brightness_factor: f32,
    pub boost_screen_brightness: bool,
    pub block_screen_on: bool,
    pub doze_screen_state: i32,
    pub doze_screen_brightness: f32,
}
impl Default for DisplayPowerRequest {
    fn default() -> Self { Self { policy: 3, use_proximity_sensor: false,
        screen_brightness_override: f32::NAN, screen_auto_brightness_adjustment_override: f32::NAN,
        low_power_mode: false, screen_low_power_brightness_factor: 0.5,
        boost_screen_brightness: false, block_screen_on: false,
        doze_screen_state: 0, doze_screen_brightness: f32::NAN } }
}
impl PartialEq for DisplayPowerRequest {
    fn eq(&self, other: &Self) -> bool {
        let float_equals = |a: f32, b: f32| a == b || (a.is_nan() && b.is_nan());
        self.policy == other.policy && self.use_proximity_sensor == other.use_proximity_sensor
            && float_equals(self.screen_brightness_override, other.screen_brightness_override)
            && float_equals(self.screen_auto_brightness_adjustment_override, other.screen_auto_brightness_adjustment_override)
            // Unlike the three overrides, the factor uses ordinary Java == (NaN != NaN).
            && self.screen_low_power_brightness_factor == other.screen_low_power_brightness_factor
            && self.block_screen_on == other.block_screen_on && self.low_power_mode == other.low_power_mode
            && self.boost_screen_brightness == other.boost_screen_brightness
            && float_equals(self.doze_screen_brightness, other.doze_screen_brightness)
            && self.doze_screen_state == other.doze_screen_state
    }
}
impl DisplayPowerRequest {
    pub fn is_bright_or_dim(&self) -> bool { self.policy == 3 || self.policy == 2 }
}
