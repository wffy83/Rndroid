// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Configuration's value Binder carrier reuses its original existing-object
//! reader; constructor failure keeps the same owned Throwable, not StatusCode.
use crate::native_configuration::Configuration;
use binder::binder_impl::BorrowedParcel;
use binder::StatusCode;
use native_handler_runtime::CallbackFailure;
use native_binder_death::proxy;

impl Configuration {
    /// Writes the body after its caller's typed-object presence word.
    pub fn write_to_parcel(&self, out: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        out.write(&self.font_scale)?;
        out.write(&self.mcc)?;
        out.write(&self.mnc)?;
        out.write(&1i32)?;
        let tags = crate::native_locale_list::cached_language_tags(&self.locales);
        proxy::write_string8_utf16(out, Some(&tags))
            .map_err(|status| match status.transaction_error() {
                StatusCode::OK => StatusCode::UNKNOWN_ERROR,
                code => code,
            })?;
        out.write(&i32::from(self.user_set_locale))?;
        for value in [self.touchscreen, self.keyboard, self.keyboard_hidden,
            self.hard_keyboard_hidden, self.navigation, self.navigation_hidden,
            self.orientation, self.screen_layout, self.color_mode, self.ui_mode,
            self.screen_width_dp, self.screen_height_dp, self.smallest_screen_width_dp,
            self.density_dpi, self.compat_screen_width_dp, self.compat_screen_height_dp,
            self.compat_smallest_screen_width_dp] {
            out.write(&value)?;
        }
        self.window.write_to_parcel(out)?;
        for value in [self.assets_seq, self.seq, self.font_weight_adjustment,
            self.grammatical_gender] {
            out.write(&value)?;
        }
        Ok(())
    }

    /// Original creator calls readFromParcel on the new Configuration. Reuse
    /// that same reader's primitive defaults, prefix writes and locale factory.
    pub fn read_from_parcel(input: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        let mut value = Self::default();
        value.read_from_parcel_original(input)?;
        Ok(value)
    }
}
