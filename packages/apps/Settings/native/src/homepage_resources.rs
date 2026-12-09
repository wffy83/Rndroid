// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Named R constants for SettingsHomepageActivity and TopLevelSettings, generated from
//! the exact Settings APK and framework-res Soong R sources.
mod settings {
    include!(concat!(env!("OUT_DIR"), "/native_homepage_settings_ids.rs"));
}

pub use settings::*;

/// Standard public Android framework resource ID for `android.R.id.checkbox`.
pub const ANDROID_ID_CHECKBOX: i32 = 0x0102_0001;
/// Standard public Android framework resource ID for `android.R.id.content`.
pub const ANDROID_ID_CONTENT: i32 = 0x0102_0002;
/// Standard public Android framework resource ID for `android.R.id.icon`.
pub const ANDROID_ID_ICON: i32 = 0x0102_0006;
/// Standard public Android framework resource ID for `android.R.id.summary`.
pub const ANDROID_ID_SUMMARY: i32 = 0x0102_0010;
/// Standard public Android framework resource ID for `android.R.id.widget_frame`.
pub const ANDROID_ID_WIDGET_FRAME: i32 = 0x0102_0018;
/// Standard public Android framework resource ID for `android.R.id.title`.
pub const ANDROID_ID_TITLE: i32 = 0x0102_0016;
/// Standard public Android framework resource ID for `android.R.id.switch_widget`.
pub const ANDROID_ID_SWITCH_WIDGET: i32 = 0x0102_0040;

/// Standard public Android framework attr ID for `android.R.attr.colorBackground`.
pub const ANDROID_ATTR_COLOR_BACKGROUND: u32 = 0x0101_0031;
/// Standard public Android framework attr ID for `android.R.attr.textColorPrimary`.
pub const ANDROID_ATTR_TEXT_COLOR_PRIMARY: u32 = 0x0101_0036;
/// Standard public Android framework attr ID for `android.R.attr.textColorSecondary`.
pub const ANDROID_ATTR_TEXT_COLOR_SECONDARY: u32 = 0x0101_0038;

/// Framework config bool `com.android.internal.R.bool.config_allowAllRotations`.
pub const ANDROID_BOOL_CONFIG_ALLOW_ALL_ROTATIONS: u32 = 0x0111_0015;
/// Framework config bool `com.android.internal.R.bool.config_automatic_brightness_available`.
pub const ANDROID_BOOL_CONFIG_AUTOMATIC_BRIGHTNESS_AVAILABLE: u32 = 0x0111_0037;
/// Framework config bool `com.android.internal.R.bool.config_nightDisplayAvailable`.
pub const ANDROID_BOOL_CONFIG_NIGHT_DISPLAY_AVAILABLE: u32 = 0x0111_01b2;
/// Framework config bool `com.android.internal.R.bool.config_supportAutoRotation`.
pub const ANDROID_BOOL_CONFIG_SUPPORT_AUTO_ROTATION: u32 = 0x0111_01f8;
/// Framework config bool `com.android.internal.R.bool.config_useCurrentRotationOnRotationLockChange`.
pub const ANDROID_BOOL_CONFIG_USE_CURRENT_ROTATION_ON_ROTATION_LOCK_CHANGE: u32 = 0x0111_0220;

/// Standard public Android framework resource ID for `android.R.id.progress`.
pub const ANDROID_ID_PROGRESS: i32 = 0x0102_000d;
/// Framework config bool `com.android.internal.R.bool.config_battery_percentage_setting_available`.
pub const ANDROID_BOOL_CONFIG_BATTERY_PERCENTAGE_SETTING_AVAILABLE: u32 = 0x0111_003e;
/// Framework config string `com.android.internal.R.string.config_defaultModuleMetadataProvider`.
pub const ANDROID_STRING_CONFIG_DEFAULT_MODULE_METADATA_PROVIDER: u32 = 0x0104_0214;
