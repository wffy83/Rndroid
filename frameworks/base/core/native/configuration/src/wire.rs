// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Borrowed C value exchange for the internal ResourcesManager/ResourcesImpl boundary.
use crate::native_configuration::Configuration;
use native_locale_list_client::LocaleList;
use crate::native_window_configuration::WindowConfiguration;
use std::ffi::c_void;

/// Synchronous configuration snapshot. The locale pointer borrows the original immutable owner.
/// Scalars and window coordinates retain integer precision; this is not a public SDK ABI.
#[repr(C)]
pub struct ConfigurationWire {
    font_scale: f32,
    scalars: [i32; 23],
    user_set_locale: bool,
    locales: *const c_void,
    locale: *const c_void,
    window: [i32; 19],
}
impl ConfigurationWire {
    /// Borrows the locale retention in `value`; do not use this wire after `value` is dropped.
    pub fn borrow(value: &Configuration) -> Self {
        let w = &value.window;
        let app = w.app_bounds.as_ref();
        Self {
            font_scale: value.font_scale,
            scalars: [
                value.mcc,
                value.mnc,
                value.touchscreen,
                value.keyboard,
                value.keyboard_hidden,
                value.hard_keyboard_hidden,
                value.navigation,
                value.navigation_hidden,
                value.orientation,
                value.screen_layout,
                value.color_mode,
                value.ui_mode,
                value.screen_width_dp,
                value.screen_height_dp,
                value.smallest_screen_width_dp,
                value.compat_screen_width_dp,
                value.compat_screen_height_dp,
                value.compat_smallest_screen_width_dp,
                value.density_dpi,
                value.assets_seq,
                value.seq,
                value.font_weight_adjustment,
                value.grammatical_gender,
            ],
            user_set_locale: value.user_set_locale,
            locales: if value.locale_list_is_null { std::ptr::null() } else { value.locales.borrow_owner() },
            locale: value.locale.as_ref().map_or(std::ptr::null(), native_locale_client::LocaleValue::as_raw),
            window: [
                w.bounds.left,
                w.bounds.top,
                w.bounds.right,
                w.bounds.bottom,
                i32::from(app.is_some()),
                app.map_or(0, |r| r.left),
                app.map_or(0, |r| r.top),
                app.map_or(0, |r| r.right),
                app.map_or(0, |r| r.bottom),
                w.max_bounds.left,
                w.max_bounds.top,
                w.max_bounds.right,
                w.max_bounds.bottom,
                w.windowing_mode,
                w.activity_type,
                w.always_on_top,
                w.rotation,
                w.display_windowing_mode,
                w.display_rotation,
            ],
        }
    }

    /// Copies all fields and retains the same locale values, without locale re-parsing.
    /// # Safety
    /// This wire must originate from `borrow` and its source must remain live for this call.
    pub unsafe fn copy_value(&self) -> Configuration {
        let v = &self.window;
        let mut window = WindowConfiguration::default();
        window.bounds.left = v[0];
        window.bounds.top = v[1];
        window.bounds.right = v[2];
        window.bounds.bottom = v[3];
        if v[4] != 0 {
            let mut app = window.bounds;
            app.left = v[5];
            app.top = v[6];
            app.right = v[7];
            app.bottom = v[8];
            window.app_bounds = Some(app);
        }
        window.max_bounds.left = v[9];
        window.max_bounds.top = v[10];
        window.max_bounds.right = v[11];
        window.max_bounds.bottom = v[12];
        window.windowing_mode = v[13];
        window.activity_type = v[14];
        window.always_on_top = v[15];
        window.rotation = v[16];
        window.display_windowing_mode = v[17];
        window.display_rotation = v[18];
        Configuration {
            font_scale: self.font_scale,
            mcc: self.scalars[0],
            mnc: self.scalars[1],
            touchscreen: self.scalars[2],
            keyboard: self.scalars[3],
            keyboard_hidden: self.scalars[4],
            hard_keyboard_hidden: self.scalars[5],
            navigation: self.scalars[6],
            navigation_hidden: self.scalars[7],
            orientation: self.scalars[8],
            screen_layout: self.scalars[9],
            color_mode: self.scalars[10],
            ui_mode: self.scalars[11],
            screen_width_dp: self.scalars[12],
            screen_height_dp: self.scalars[13],
            smallest_screen_width_dp: self.scalars[14],
            compat_screen_width_dp: self.scalars[15],
            compat_screen_height_dp: self.scalars[16],
            compat_smallest_screen_width_dp: self.scalars[17],
            density_dpi: self.scalars[18],
            assets_seq: self.scalars[19],
            seq: self.scalars[20],
            font_weight_adjustment: self.scalars[21],
            grammatical_gender: self.scalars[22],
            user_set_locale: self.user_set_locale,
            locales: if self.locales.is_null() { LocaleList::empty() } else { LocaleList::retain_owner(self.locales) },
            locale_list_is_null: self.locales.is_null(),
            locale: if self.locale.is_null() { None } else {
                Some(native_locale_client::LocaleValue::clone_borrowed(self.locale))
            },
            window,
        }
    }
}
