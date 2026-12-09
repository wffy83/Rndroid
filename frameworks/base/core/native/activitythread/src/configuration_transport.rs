// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Complete values for the original ApplicationThread configuration transaction.
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::{
    NativeConfigurationData::NativeConfigurationData as WireConfiguration,
    NativeCompatibilityInfoData::NativeCompatibilityInfoData as WireCompatibility,
};
use crate::native_configuration::Configuration;
use crate::native_default_compatibility_info_client::CompatibilityInfo;

/// Copies the Configuration at its original Binder serialization point.
pub fn configuration_to_aidl(value: &Configuration) -> Result<WireConfiguration, String> {
    // Configuration.writeToParcel calls fixUpLocaleList before writeTypedObject.
    // A null mLocaleList throws there; the existing native AIDL's nonnull tags
    // cannot represent it as a successful empty-list Configuration. Its original
    // owned exception encoding is not implemented by this legacy String transport.
    if value.locale_list_is_null {
        return Err("Configuration null LocaleList serialization is not implemented".to_owned());
    }
    let app = value.window.app_bounds.as_ref();
    Ok(WireConfiguration {
        fontScale: value.font_scale,
        mcc: value.mcc,
        mnc: value.mnc,
        localeTags: String::from_utf16(&crate::native_locale_list::cached_language_tags(&value.locales))
            .expect("original cached LocaleList language tags are canonical ASCII"),
        userSetLocale: value.user_set_locale,
        touchscreen: value.touchscreen,
        keyboard: value.keyboard,
        keyboardHidden: value.keyboard_hidden,
        hardKeyboardHidden: value.hard_keyboard_hidden,
        navigation: value.navigation,
        navigationHidden: value.navigation_hidden,
        orientation: value.orientation,
        screenLayout: value.screen_layout,
        colorMode: value.color_mode,
        uiMode: value.ui_mode,
        screenWidthDp: value.screen_width_dp,
        screenHeightDp: value.screen_height_dp,
        smallestScreenWidthDp: value.smallest_screen_width_dp,
        densityDpi: value.density_dpi,
        compatScreenWidthDp: value.compat_screen_width_dp,
        compatScreenHeightDp: value.compat_screen_height_dp,
        compatSmallestScreenWidthDp: value.compat_smallest_screen_width_dp,
        assetsSeq: value.assets_seq,
        seq: value.seq,
        fontWeightAdjustment: value.font_weight_adjustment,
        grammaticalGender: value.grammatical_gender,
        boundsLeft: value.window.bounds.left,
        boundsTop: value.window.bounds.top,
        boundsRight: value.window.bounds.right,
        boundsBottom: value.window.bounds.bottom,
        maxBoundsLeft: value.window.max_bounds.left,
        maxBoundsTop: value.window.max_bounds.top,
        maxBoundsRight: value.window.max_bounds.right,
        maxBoundsBottom: value.window.max_bounds.bottom,
        windowingMode: value.window.windowing_mode,
        activityType: value.window.activity_type,
        alwaysOnTop: value.window.always_on_top,
        rotation: value.window.rotation,
        displayWindowingMode: value.window.display_windowing_mode,
        displayRotation: value.window.display_rotation,
        appBoundsPresent: app.is_some(),
        appBoundsLeft: app.map_or(0, |v| v.left),
        appBoundsTop: app.map_or(0, |v| v.top),
        appBoundsRight: app.map_or(0, |v| v.right),
        appBoundsBottom: app.map_or(0, |v| v.bottom),
    })
}

/// Rebuilds the original typed Configuration value after crossing Binder, without RM defaults.
pub fn configuration_from_aidl(value: &WireConfiguration)
    -> Result<Configuration, native_handler_runtime::CallbackFailure> {
    let mut window = crate::native_window_configuration::WindowConfiguration::default();
    window.bounds.left = value.boundsLeft;
    window.bounds.top = value.boundsTop;
    window.bounds.right = value.boundsRight;
    window.bounds.bottom = value.boundsBottom;
    window.max_bounds.left = value.maxBoundsLeft;
    window.max_bounds.top = value.maxBoundsTop;
    window.max_bounds.right = value.maxBoundsRight;
    window.max_bounds.bottom = value.maxBoundsBottom;
    window.windowing_mode = value.windowingMode;
    window.activity_type = value.activityType;
    window.always_on_top = value.alwaysOnTop;
    window.rotation = value.rotation;
    window.display_windowing_mode = value.displayWindowingMode;
    window.display_rotation = value.displayRotation;
    if value.appBoundsPresent {
        let mut bounds = window.bounds;
        bounds.left = value.appBoundsLeft;
        bounds.top = value.appBoundsTop;
        bounds.right = value.appBoundsRight;
        bounds.bottom = value.appBoundsBottom;
        window.app_bounds = Some(bounds);
    }
    let locales = native_locale_list_client::LocaleList::for_language_tags(Some(&value.localeTags))?;
    let locale = locales.get(0);
    Ok(Configuration {
        font_scale: value.fontScale,
        mcc: value.mcc,
        mnc: value.mnc,
        locales,
        locale,
        // This wire field is nonnull. forLanguageTags constructs the actual
        // LocaleList (including a nonnull empty list for an empty tag string).
        locale_list_is_null: false,
        user_set_locale: value.userSetLocale,
        touchscreen: value.touchscreen,
        keyboard: value.keyboard,
        keyboard_hidden: value.keyboardHidden,
        hard_keyboard_hidden: value.hardKeyboardHidden,
        navigation: value.navigation,
        navigation_hidden: value.navigationHidden,
        orientation: value.orientation,
        screen_layout: value.screenLayout,
        color_mode: value.colorMode,
        ui_mode: value.uiMode,
        screen_width_dp: value.screenWidthDp,
        screen_height_dp: value.screenHeightDp,
        smallest_screen_width_dp: value.smallestScreenWidthDp,
        density_dpi: value.densityDpi,
        compat_screen_width_dp: value.compatScreenWidthDp,
        compat_screen_height_dp: value.compatScreenHeightDp,
        compat_smallest_screen_width_dp: value.compatSmallestScreenWidthDp,
        assets_seq: value.assetsSeq,
        seq: value.seq,
        font_weight_adjustment: value.fontWeightAdjustment,
        grammatical_gender: value.grammaticalGender,
        window,
    })
}

/// Transfers the original four CompatibilityInfo Parcel fields, not a reconstructed default.
pub fn compatibility_to_aidl(value: &CompatibilityInfo) -> WireCompatibility {
    WireCompatibility { compatibilityFlags: value.compatibility_flags,
        applicationDensity: value.application_density, applicationScale: value.application_scale,
        applicationInvertedScale: value.application_inverted_scale }
}

/// Receives exactly the sender's CompatibilityInfo fields.
pub fn compatibility_from_aidl(value: &WireCompatibility) -> CompatibilityInfo {
    CompatibilityInfo { compatibility_flags: value.compatibilityFlags,
        application_density: value.applicationDensity, application_scale: value.applicationScale,
        application_inverted_scale: value.applicationInvertedScale }
}

/// Original bindApplication's configuration and compatibility values.
#[derive(Clone, Debug)]
pub struct BindConfiguration {
    /// New Configuration copied from the ProcessRecord-retained WPC.
    pub configuration: Configuration,
    /// CompatibilityInfo selected for the retained ApplicationInfo by ATMS.
    pub compatibility: CompatibilityInfo,
}
impl PartialEq for BindConfiguration {
    fn eq(&self, other: &Self) -> bool {
        let a = &self.compatibility;
        let b = &other.compatibility;
        self.configuration.equals_exact(&other.configuration)
            && a.compatibility_flags == b.compatibility_flags
            && a.application_density == b.application_density
            && a.application_scale.to_bits() == b.application_scale.to_bits()
            && a.application_inverted_scale.to_bits() == b.application_inverted_scale.to_bits()
    }
}
impl Eq for BindConfiguration {}
