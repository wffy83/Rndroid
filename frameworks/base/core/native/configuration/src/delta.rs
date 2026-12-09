// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

use crate::native_configuration::Configuration;

impl Configuration {
    /// API-34 Configuration.generateDelta, including its deliberately omitted fields and
    /// independent bit masks. Locale assignment does not recompute layout direction.
    pub fn generate_delta(base: &Self, change: &Self) -> Self {
        let mut delta = Self::default();
        macro_rules! changed {
            ($($field:ident),+ $(,)?) => { $(
                if base.$field != change.$field { delta.$field = change.$field; }
            )+ };
        }
        changed!(font_scale, mcc, mnc);
        // Internal value algorithm: the original object caller must already have
        // applied generateDelta's two source fixUpLocaleList calls at their read
        // point. A changed list copies both it and the independent locale field.
        if base.locales != change.locales {
            delta.locales = change.locales.clone();
            delta.locale = change.locale.clone();
        }
        changed!(grammatical_gender, touchscreen, keyboard, keyboard_hidden,
            navigation, navigation_hidden, orientation);
        for mask in [0x0f, 0xc0, 0x30, 0x300] {
            if base.screen_layout & mask != change.screen_layout & mask {
                delta.screen_layout |= change.screen_layout & mask;
            }
        }
        for mask in [0x3, 0xc] {
            if base.color_mode & mask != change.color_mode & mask {
                delta.color_mode |= change.color_mode & mask;
            }
        }
        for mask in [0x0f, 0x30] {
            if base.ui_mode & mask != change.ui_mode & mask {
                delta.ui_mode |= change.ui_mode & mask;
            }
        }
        changed!(screen_width_dp, screen_height_dp, smallest_screen_width_dp,
            density_dpi, assets_seq);
        if base.window != change.window { delta.window = change.window.clone(); }
        changed!(font_weight_adjustment);
        delta
    }
}
