// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Configuration.java
// Copyright (C) 2008 The Android Open Source Project

//! Original existing-object Configuration Parcel operations for Window/Session.
//! Primitive reads retain Parcel's readInt/readFloat defaults, not NDK pruning.
use crate::native_configuration::Configuration;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use native_locale_list_client::LocaleList;

fn original<T>(value: binder::Result<T>) -> Result<T, CallbackFailure> {
    value.map_err(native_binder_failure_sdk::status_to_callback_failure)
}

impl Configuration {
    /// Original readFromParcel mutates fields individually, including assigning
    /// a null mLocaleList before locale = mLocaleList.get(0) throws.
    pub fn read_from_parcel_original(&mut self, parcel: &BorrowedParcel<'_>)
        -> Result<(), CallbackFailure> {
        self.font_scale = proxy::read_float(parcel);
        self.mcc = proxy::read_int(parcel);
        self.mnc = proxy::read_int(parcel);
        if proxy::read_int(parcel) == 0 {
            self.locale_list_is_null = true;
            self.locales = LocaleList::empty(); // inactive payload; release the former list
            return Err(native_throwable_sdk::null_pointer_failure());
        }
        // LocaleList.CREATOR itself delegates its String8 tags to forLanguageTags;
        // a null tag string creates the original empty list, not a null list.
        let tags = proxy::read_string8_original(parcel)?;
        self.locales = LocaleList::for_language_tags_utf16(tags.as_deref())?;
        self.locale_list_is_null = false;
        self.locale = self.locales.get(0);
        self.user_set_locale = proxy::read_int(parcel) == 1;
        macro_rules! read { ($($field:ident),+ $(,)?) => { $(self.$field = proxy::read_int(parcel);)+ }; }
        read!(touchscreen, keyboard, keyboard_hidden, hard_keyboard_hidden,
            navigation, navigation_hidden, orientation, screen_layout, color_mode,
            ui_mode, screen_width_dp, screen_height_dp, smallest_screen_width_dp,
            density_dpi, compat_screen_width_dp, compat_screen_height_dp,
            compat_smallest_screen_width_dp);
        self.window.read_from_parcel_original(parcel)?;
        read!(assets_seq, seq, font_weight_adjustment, grammatical_gender);
        Ok(())
    }

    /// Original writeToParcel forwards flags to its two Parcelable values. The
    /// legacy field reconciliation remains with Configuration, never the proxy.
    pub fn write_to_parcel_original(&self, parcel: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        original(proxy::write_float(parcel, self.font_scale))?;
        original(proxy::write_int(parcel, self.mcc))?;
        original(proxy::write_int(parcel, self.mnc))?;
        // Original fixUpLocaleList dereferences mLocaleList before writeTypedObject.
        if self.locale_list_is_null { return Err(native_throwable_sdk::null_pointer_failure()); }
        original(proxy::write_int(parcel, 1))?;
        let units = crate::native_locale_list::cached_language_tags(&self.locales);
        original(proxy::write_string8_utf16(parcel, Some(&units)))?;
        original(proxy::write_int(parcel, i32::from(self.user_set_locale)))?;
        for value in [self.touchscreen, self.keyboard, self.keyboard_hidden,
            self.hard_keyboard_hidden, self.navigation, self.navigation_hidden,
            self.orientation, self.screen_layout, self.color_mode, self.ui_mode,
            self.screen_width_dp, self.screen_height_dp, self.smallest_screen_width_dp,
            self.density_dpi, self.compat_screen_width_dp, self.compat_screen_height_dp,
            self.compat_smallest_screen_width_dp] {
            original(proxy::write_int(parcel, value))?;
        }
        self.window.write_to_parcel_original(parcel, flags)?;
        for value in [self.assets_seq, self.seq, self.font_weight_adjustment, self.grammatical_gender] {
            original(proxy::write_int(parcel, value))?;
        }
        Ok(())
    }
}
