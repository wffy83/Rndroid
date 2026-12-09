// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original FrameworkStatsLog configuration atom on the shared generated stats writer.
use crate::native_configuration::Configuration;

extern "C" {
    fn native_framework_stats_log_configuration(fields: *const i32, font_scale: f32);
}

/// Emits precisely the API-34 ATMS values argument, retaining FrameworkStatsLog's void result.
pub fn report(values: &Configuration) {
    let fields = [values.color_mode, values.density_dpi, values.hard_keyboard_hidden,
        values.keyboard, values.keyboard_hidden, values.mcc, values.mnc,
        values.navigation, values.navigation_hidden, values.orientation, values.screen_height_dp,
        values.screen_layout, values.screen_width_dp, values.smallest_screen_width_dp,
        values.touchscreen, values.ui_mode];
    unsafe { native_framework_stats_log_configuration(fields.as_ptr(), values.font_scale); }
}
