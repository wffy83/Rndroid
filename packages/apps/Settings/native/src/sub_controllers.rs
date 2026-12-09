// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! BasePreferenceController / AbstractPreferenceController availability, state, and click
//! handlers for the ported SubSettings pages (SystemDashboardFragment, DateTimeSettings).
//!
//! Local deviation (BACKLOG): controllers whose summaries or mutations need unported owners
//! (ZoneGetter, TimeManager, Date/Time picker dialogs) keep their persisted read-only state
//! or XML summary; clicks without a ported destination log without faking mutations.
use crate::homepage_resources as r;
use native_activity_client::Activity;
use native_handler_runtime::CallbackFailure;
use native_intent_sdk::Intent;
use native_locale_client::LocaleValue;
use native_settings_app_sdk::NativeAppContextSettingsClient;
use native_simple_date_format_client::SimpleDateFormat;
use native_system_resources_client::Resources;
use native_time_zone_client::TimeZone;
use std::ffi::c_void;

const ACTION_TIME_CHANGED: &str = "android.intent.action.TIME_SET";
const EXTRA_TIME_PREF_24_HOUR_FORMAT: &str = "android.intent.extra.TIME_PREF_24_HOUR_FORMAT";
const EXTRA_TIME_PREF_VALUE_USE_12_HOUR: i32 = 0;
const EXTRA_TIME_PREF_VALUE_USE_24_HOUR: i32 = 1;
const EXTRA_TIME_PREF_VALUE_USE_LOCALE_DEFAULT: i32 = 2;
const FLAG_RECEIVER_INCLUDE_BACKGROUND: i32 = 0x0100_0000;
const FALLBACK_SCREEN_TIMEOUT_VALUE: i64 = 30_000;
const IWINDOW_MANAGER_DESCRIPTOR: &str = "android.view.IWindowManager";
const IWINDOW_MANAGER_FREEZE_ROTATION: u32 = 54;
const IWINDOW_MANAGER_THAW_ROTATION: u32 = 55;
const ROTATION_NATURAL: i32 = 0;
const ROTATION_CURRENT: i32 = -1;

/// The page's Context reads shared by its controllers.
pub struct ControllerContext<'a> {
    /// The hosting SubSettings.
    pub activity: &'a Activity,
    /// Its Resources.
    pub resources: &'a Resources,
    /// Its SettingsProvider client.
    pub settings: Option<&'a NativeAppContextSettingsClient>,
}

/// Bound UI state for a preference row (Preference.setEnabled, TwoStatePreference.setChecked,
/// Preference.setSummary).
pub struct PreferenceState {
    pub enabled: bool,
    pub checked: Option<bool>,
    pub summary: Option<String>,
}

/// FeatureFlagUtils.isEnabled(context, SETTINGS_NEW_KEYBOARD_UI).
fn new_keyboard_ui(ctx: &ControllerContext<'_>) -> Result<bool, CallbackFailure> {
    let setting = match ctx.settings {
        Some(settings) => settings
            .global_string("settings_new_keyboard_ui")
            .map_err(native_content_error::ContentError::into_callback_failure)?,
        None => None,
    };
    native_feature_flag_utils_client::new_keyboard_ui_enabled(setting.as_deref())
        .map_err(CallbackFailure::new)
}

fn config(ctx: &ControllerContext<'_>, id: u32) -> Result<bool, CallbackFailure> {
    ctx.resources
        .boolean(id)
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)
}

fn locale_from_resources(resources: &Resources) -> Result<LocaleValue, CallbackFailure> {
    resources
        .configuration()?
        .locale()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}

fn is_24_hour_format(locale: &LocaleValue, setting: Option<&str>) -> Result<bool, CallbackFailure> {
    extern "C" {
        fn native_date_format_sdk_is_24_hour_format(
            locale: *const c_void,
            preference_present: bool,
            preference_24_hour: bool,
            output: *mut bool,
        ) -> *mut c_void;
    }
    let mut value = false;
    let failure = unsafe {
        native_date_format_sdk_is_24_hour_format(
            locale.as_raw(),
            setting.is_some(),
            setting == Some("24"),
            &mut value,
        )
    };
    if failure.is_null() {
        Ok(value)
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(failure) })
    }
}

fn read_time_12_24(ctx: &ControllerContext<'_>) -> Result<Option<String>, CallbackFailure> {
    match ctx.settings {
        Some(settings) => settings
            .system_string("time_12_24")
            .map_err(native_content_error::ContentError::into_callback_failure),
        None => Ok(None),
    }
}

fn read_system_i64(ctx: &ControllerContext<'_>, key: &str, default: i64) -> i64 {
    ctx.settings
        .and_then(|s| s.system_string(key).ok().flatten())
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(default)
}

fn format_elapsed_time(total_seconds: i64) -> String {
    let secs = total_seconds.max(0);
    let hours = secs / 3600;
    let minutes = (secs % 3600) / 60;
    let rem_secs = secs % 60;
    if hours > 0 {
        format!("{hours}:{minutes:02}:{rem_secs:02}")
    } else {
        format!("{minutes:02}:{rem_secs:02}")
    }
}

fn screen_timeout_summary(ctx: &ControllerContext<'_>) -> Result<String, CallbackFailure> {
    let current = read_system_i64(ctx, "screen_off_timeout", FALLBACK_SCREEN_TIMEOUT_VALUE);
    let entries = ctx
        .resources
        .string_array_classified(r::ARRAY_SCREEN_TIMEOUT_ENTRIES)
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
    let values = ctx
        .resources
        .string_array_classified(r::ARRAY_SCREEN_TIMEOUT_VALUES)
        .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
    let matched = entries
        .iter()
        .zip(values.iter())
        .find_map(|(entry, val)| {
            let parsed = val.as_deref()?.parse::<i64>().ok()?;
            if parsed == current {
                entry.clone()
            } else {
                None
            }
        });
    match matched {
        Some(label) => {
            let template = ctx
                .resources
                .string(r::STR_SCREEN_TIMEOUT_SUMMARY)
                .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
            Ok(template.replace("%1$s", &label))
        }
        None => ctx
            .resources
            .string(r::STR_SCREEN_TIMEOUT_SUMMARY_NOT_SET)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure),
    }
}

/// Original com.android.internal.view.RotationPolicy.setRotationLock(Context, boolean).
fn set_rotation_lock(ctx: &ControllerContext<'_>, locked: bool) -> Result<(), CallbackFailure> {
    if let Some(settings) = ctx.settings {
        settings.system_put_string("hide_rotation_lock_toggle_for_accessibility", Some("0"))?;
    }
    let allow_all = ctx
        .resources
        .boolean(r::ANDROID_BOOL_CONFIG_ALLOW_ALL_ROTATIONS)
        .unwrap_or(false);
    let use_current = ctx
        .resources
        .boolean(r::ANDROID_BOOL_CONFIG_USE_CURRENT_ROTATION_ON_ROTATION_LOCK_CHANGE)
        .unwrap_or(false);
    let rotation = if allow_all || use_current {
        ROTATION_CURRENT
    } else {
        ROTATION_NATURAL
    };
    let wm = binder::get_service("window").ok_or_else(|| {
        CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "IWindowManager service unavailable",
        ))
    })?;
    let descriptor: Vec<u16> = IWINDOW_MANAGER_DESCRIPTOR.encode_utf16().collect();
    let code = if locked {
        IWINDOW_MANAGER_FREEZE_ROTATION
    } else {
        IWINDOW_MANAGER_THAW_ROTATION
    };
    let reply = native_binder_failure_sdk::transact_with_descriptor(
        &wm,
        &descriptor,
        code,
        0,
        true,
        |mut data| {
            if locked {
                native_binder_failure_sdk::write_int(&mut data, rotation)
            } else {
                Ok(())
            }
        },
    )
    .map_err(|failure| failure.failure)?;
    let reply = reply.parcel.ok_or_else(|| {
        CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "IWindowManager synchronous rotation reply absent",
        ))
    })?;
    native_binder_failure_sdk::read_exception(reply.borrowed_ref())
        .map_err(|failure| failure.failure)?;
    Ok(())
}

/// TimeFormatPreferenceController.updateState dummy 13:00 time format demonstration.
fn format_dummy_time_1300(is_24_hour: bool) -> Result<String, CallbackFailure> {
    let pattern: Vec<u16> = if is_24_hour { "HH:mm" } else { "h:mm a" }
        .encode_utf16()
        .collect();
    let mut sdf = SimpleDateFormat::new(Some(&pattern))?;
    // 1970-12-31 13:00:00 in local TimeZone (matching TimeFormatPreferenceController's Dec 31 13:00).
    let utc_dec31_1300 = (364 * 86_400 + 13 * 3_600) * 1_000i64;
    let offset = TimeZone::get_default()
        .ok()
        .map(|tz| i64::from(tz.offset(utc_dec31_1300)))
        .unwrap_or(0);
    let local_1300 = utc_dec31_1300 - offset;
    let formatted = sdf.format(local_1300)?;
    Ok(String::from_utf16_lossy(&formatted))
}

/// TimeFormatPreferenceController.update24HourFormat: Settings.System.putString(TIME_12_24)
/// followed by ACTION_TIME_CHANGED broadcast with EXTRA_TIME_PREF_24_HOUR_FORMAT.
fn update_24_hour_format(
    ctx: &ControllerContext<'_>,
    is_24_hour: Option<bool>,
) -> Result<(), CallbackFailure> {
    let value = match is_24_hour {
        None => None,
        Some(true) => Some("24"),
        Some(false) => Some("12"),
    };
    if let Some(settings) = ctx.settings {
        settings.system_put_string("time_12_24", value)?;
    }
    let action: Vec<u16> = ACTION_TIME_CHANGED.encode_utf16().collect();
    let intent = Intent::new_action(Some(&action))?;
    intent.add_flags(FLAG_RECEIVER_INCLUDE_BACKGROUND)?;
    let extra = match is_24_hour {
        None => EXTRA_TIME_PREF_VALUE_USE_LOCALE_DEFAULT,
        Some(true) => EXTRA_TIME_PREF_VALUE_USE_24_HOUR,
        Some(false) => EXTRA_TIME_PREF_VALUE_USE_12_HOUR,
    };
    intent.put_int_extra(EXTRA_TIME_PREF_24_HOUR_FORMAT, extra)?;
    ctx.activity.send_broadcast(&intent)
}

/// getAvailabilityStatus() is AVAILABLE (or AVAILABLE_UNSEARCHABLE).
pub fn is_available(controller: &str, ctx: &ControllerContext<'_>) -> Result<bool, CallbackFailure> {
    if let Some(available) = crate::firmware_version::is_available(controller, ctx)? {
        return Ok(available);
    }
    if let Some(available) = crate::fuelgauge::is_available(controller, ctx)? {
        return Ok(available);
    }
    Ok(match controller {
        "com.android.settings.language.LanguageAndInputPreferenceController" => {
            !new_keyboard_ui(ctx)?
        }
        // Its setActivityEnabled side effect on the two language entry activities is not ported.
        "com.android.settings.language.LanguagePreferenceController" => new_keyboard_ui(ctx)?,
        "com.android.settings.inputmethod.KeyboardPreferenceController" => new_keyboard_ui(ctx)?,
        // isFeatureOn && NewKeyboardSettingsUtils.isTouchpad(): the InputDevice touchpad scan is
        // not ported, and this phone product declares no touchpad.
        "com.android.settings.inputmethod.TrackpadSettingsController" => false,
        // At least the system navigation gesture controller is available on this phone product.
        "com.android.settings.gestures.GesturesSettingPreferenceController" => true,
        "com.android.settings.datetime.DateTimePreferenceController" => true,
        "com.android.settings.system.AdditionalSystemUpdatePreferenceController" => {
            config(ctx, r::BOOL_CONFIG_ADDITIONAL_SYSTEM_UPDATE_SETTING_ENABLE)?
        }
        // && UserManager.isAdminUser(): the App client has no isAdminUser; Settings runs as the
        // admin system user on this product.
        "com.android.settings.system.SystemUpdatePreferenceController" => {
            config(ctx, r::BOOL_CONFIG_SHOW_SYSTEM_UPDATE_SETTINGS)?
        }
        "com.android.settings.system.ResetPreferenceController" => {
            config(ctx, r::BOOL_CONFIG_SHOW_RESET_DASHBOARD)?
        }
        // TimeManager capabilities are not ported; location time zone detection is not
        // supported on this product, so both entries are removed.
        "com.android.settings.datetime.LocationTimeZoneDetectionPreferenceController" => false,
        "com.android.settings.datetime.LocationProviderStatusPreferenceController" => false,
        // DisplaySettings controllers.
        "com.android.settings.display.AutoBrightnessPreferenceController" => {
            ctx.resources
                .boolean(r::ANDROID_BOOL_CONFIG_AUTOMATIC_BRIGHTNESS_AVAILABLE)
                .unwrap_or(false)
        }
        "com.android.settings.display.ScreenTimeoutPreferenceController" => true,
        "com.android.settings.display.AutoRotatePreferenceController" => {
            ctx.resources
                .boolean(r::ANDROID_BOOL_CONFIG_SUPPORT_AUTO_ROTATION)
                .unwrap_or(true)
        }
        "com.android.settings.display.DeviceStateAutoRotateOverviewController" => false,
        "com.android.settings.display.DisplayWhiteBalancePreferenceController" => false,
        "com.android.settings.display.PeakRefreshRatePreferenceController" => {
            config(ctx, r::BOOL_CONFIG_SHOW_SMOOTH_DISPLAY).unwrap_or(false)
        }
        "com.android.settings.display.ScreenResolutionController" => false,
        "com.android.settings.display.NightDisplayPreferenceController" => {
            ctx.resources
                .boolean(r::ANDROID_BOOL_CONFIG_NIGHT_DISPLAY_AVAILABLE)
                .unwrap_or(false)
        }
        "com.android.settings.display.ColorModePreferenceController" => false,
        // MyDeviceInfoFragment ("About phone") controllers.
        "com.android.settings.deviceinfo.DeviceNamePreferenceController" => {
            config(ctx, r::BOOL_CONFIG_SHOW_DEVICE_NAME).unwrap_or(true)
        }
        "com.android.settings.deviceinfo.BrandedAccountPreferenceController" => false,
        "com.android.settings.deviceinfo.PhoneNumberPreferenceController" => false,
        "com.android.settings.deviceinfo.simstatus.SimStatusPreferenceController" => false,
        "com.android.settings.deviceinfo.simstatus.SimEidPreferenceController" => false,
        "com.android.settings.deviceinfo.imei.ImeiInfoPreferenceController" => false,
        "com.android.settings.deviceinfo.HardwareInfoPreferenceController" => true,
        "com.android.settings.deviceinfo.firmwareversion.FirmwareVersionPreferenceController" => {
            true
        }
        "com.android.settings.deviceinfo.BuildNumberPreferenceController" => true,
        _ => true,
    })
}

/// Availability for XML preferences whose Java controllers attach by key rather than settings:controller.
pub fn is_key_available(key: &str, _ctx: &ControllerContext<'_>) -> Result<bool, CallbackFailure> {
    Ok(match key {
        // DisplaySettings hardware-conditional entries absent on Cuttlefish phone.
        "camera_gesture"
        | "lift_to_wake"
        | "tap_to_wake"
        | "show_operator_name"
        | "vr_display_pref"
        | "theme" => false,
        // MyDeviceInfoFragment entries without backing intent target or hardware on Cuttlefish.
        "regulatory_info"
        | "safety_info"
        | "manual"
        | "device_feedback"
        | "saved_accesspoints_wifi_mac_address" => false,
        "fcc_equipment_id" => !native_system_properties_read_sdk::get("ro.ril.fccid")
            .unwrap_or_default()
            .is_empty(),
        _ => true,
    })
}

/// getSummary() where the controller overrides the XML summary at parse time.
pub fn summary(_controller: &str, _ctx: &ControllerContext<'_>) -> Result<Option<String>, CallbackFailure> {
    Ok(None)
}

/// AbstractPreferenceController.updateState for a preference row (by controller or key).
pub fn state(
    _controller: Option<&str>,
    key: &str,
    default_summary: Option<&str>,
    is_switch: bool,
    ctx: &ControllerContext<'_>,
) -> Result<PreferenceState, CallbackFailure> {
    if let Some(state) = crate::firmware_version::state(key, ctx)? {
        return Ok(state);
    }
    if let Some(state) = crate::fuelgauge::state(key, default_summary, ctx)? {
        return Ok(state);
    }
    match key {
        "auto_24hour" => {
            let is_auto = read_time_12_24(ctx)?.is_none();
            Ok(PreferenceState {
                enabled: true,
                checked: Some(is_auto),
                summary: default_summary.map(str::to_owned),
            })
        }
        "24 hour" => {
            let pref = read_time_12_24(ctx)?;
            let is_auto = pref.is_none();
            let locale = locale_from_resources(ctx.resources)?;
            let is_24h = is_24_hour_format(&locale, pref.as_deref())?;
            let demo = format_dummy_time_1300(is_24h)?;
            Ok(PreferenceState {
                enabled: !is_auto,
                checked: Some(is_24h),
                summary: Some(demo),
            })
        }
        "auto_time" => {
            let auto_time = ctx
                .settings
                .and_then(|s| s.global_int("auto_time", 1).ok())
                .map_or(true, |v| v != 0);
            Ok(PreferenceState {
                enabled: true,
                checked: Some(auto_time),
                summary: default_summary.map(str::to_owned),
            })
        }
        "auto_zone" => {
            let auto_zone = ctx
                .settings
                .and_then(|s| s.global_int("auto_time_zone", 1).ok())
                .map_or(true, |v| v != 0);
            Ok(PreferenceState {
                enabled: true,
                checked: Some(auto_zone),
                summary: default_summary.map(str::to_owned),
            })
        }
        "date" | "time" => {
            let auto_time = ctx
                .settings
                .and_then(|s| s.global_int("auto_time", 1).ok())
                .map_or(true, |v| v != 0);
            Ok(PreferenceState {
                enabled: !auto_time,
                checked: None,
                summary: default_summary.map(str::to_owned),
            })
        }
        "timezone" => {
            let auto_zone = ctx
                .settings
                .and_then(|s| s.global_int("auto_time_zone", 1).ok())
                .map_or(true, |v| v != 0);
            Ok(PreferenceState {
                enabled: !auto_zone,
                checked: None,
                summary: default_summary.map(str::to_owned),
            })
        }
        // DisplaySettings controllers.
        "auto_rotate" => {
            let auto_rotate = read_system_i64(ctx, "accelerometer_rotation", 0) != 0;
            Ok(PreferenceState {
                enabled: true,
                checked: Some(auto_rotate),
                summary: default_summary.map(str::to_owned),
            })
        }
        "screen_timeout" => Ok(PreferenceState {
            enabled: true,
            checked: None,
            summary: Some(screen_timeout_summary(ctx)?),
        }),
        "auto_brightness_entry" => {
            let mode = read_system_i64(ctx, "screen_brightness_mode", 0);
            let on = mode != 0;
            let summary = ctx
                .resources
                .string(if on {
                    r::STR_AUTO_BRIGHTNESS_SUMMARY_ON
                } else {
                    r::STR_AUTO_BRIGHTNESS_SUMMARY_OFF
                })
                .ok();
            Ok(PreferenceState {
                enabled: true,
                checked: Some(on),
                summary,
            })
        }
        // ScreenTimeoutSettings radio candidates ("timeout:<ms>").
        key if key.starts_with("timeout:") => {
            let candidate = key.trim_start_matches("timeout:").parse::<i64>().unwrap_or(-1);
            let current = read_system_i64(ctx, "screen_off_timeout", FALLBACK_SCREEN_TIMEOUT_VALUE);
            Ok(PreferenceState {
                enabled: true,
                checked: Some(candidate == current),
                summary: None,
            })
        }
        // MyDeviceInfoFragment ("About phone") read-only items.
        "device_name" => {
            let name = ctx
                .settings
                .and_then(|s| s.global_string("device_name").ok().flatten())
                .filter(|v| !v.is_empty())
                .or_else(|| {
                    native_system_properties_read_sdk::get("ro.product.model")
                        .ok()
                        .filter(|v| !v.is_empty())
                });
            Ok(PreferenceState {
                enabled: true,
                checked: None,
                summary: name,
            })
        }
        "device_model" => Ok(PreferenceState {
            enabled: true,
            checked: None,
            summary: native_system_properties_read_sdk::get("ro.product.model")
                .ok()
                .filter(|v| !v.is_empty()),
        }),
        "firmware_version" => {
            let version = native_system_properties_read_sdk::get("ro.build.version.release_or_preview_display")
                .ok()
                .filter(|v| !v.is_empty())
                .or_else(|| {
                    native_system_properties_read_sdk::get("ro.build.version.release")
                        .ok()
                        .filter(|v| !v.is_empty())
                });
            Ok(PreferenceState {
                enabled: true,
                checked: None,
                summary: version,
            })
        }
        "build_number" => Ok(PreferenceState {
            enabled: true,
            checked: None,
            summary: native_system_properties_read_sdk::get("ro.build.display.id")
                .ok()
                .filter(|v| !v.is_empty()),
        }),
        "up_time" => {
            let elapsed_secs = native_system_clock_client::elapsed_realtime() / 1000;
            Ok(PreferenceState {
                enabled: true,
                checked: None,
                summary: Some(format_elapsed_time(elapsed_secs)),
            })
        }
        "wifi_ip_address" | "wifi_mac_address" | "bt_address" => Ok(PreferenceState {
            enabled: true,
            checked: None,
            summary: ctx.resources.string(r::STR_STATUS_UNAVAILABLE).ok(),
        }),
        "fcc_equipment_id" => Ok(PreferenceState {
            enabled: true,
            checked: None,
            summary: native_system_properties_read_sdk::get("ro.ril.fccid")
                .ok()
                .filter(|v| !v.is_empty()),
        }),
        _ => Ok(PreferenceState {
            enabled: true,
            checked: if is_switch { Some(false) } else { None },
            summary: default_summary.map(str::to_owned),
        }),
    }
}

/// handlePreferenceTreeClick: true when the controller consumed the click.
/// For SwitchPreference, `new_checked` is the toggled state (after TwoStatePreference.onClick).
pub fn handle_click(
    _controller: Option<&str>,
    key: &str,
    new_checked: Option<bool>,
    ctx: &ControllerContext<'_>,
) -> Result<bool, CallbackFailure> {
    if let Some(consumed) = crate::firmware_version::handle_click(key) {
        return Ok(consumed);
    }
    if let Some(consumed) = crate::fuelgauge::handle_click(key, new_checked, ctx)? {
        return Ok(consumed);
    }
    match key {
        "auto_24hour" => {
            let Some(auto_enabled) = new_checked else {
                return Ok(false);
            };
            let is_24_hour = if auto_enabled {
                None
            } else {
                let locale = locale_from_resources(ctx.resources)?;
                Some(is_24_hour_format(&locale, None)?)
            };
            update_24_hour_format(ctx, is_24_hour)?;
            Ok(true)
        }
        "24 hour" => {
            let Some(is_24_hour) = new_checked else {
                return Ok(false);
            };
            update_24_hour_format(ctx, Some(is_24_hour))?;
            Ok(true)
        }
        "auto_rotate" => {
            let Some(auto_rotate) = new_checked else {
                return Ok(false);
            };
            set_rotation_lock(ctx, !auto_rotate)?;
            Ok(true)
        }
        key if key.starts_with("timeout:") => {
            let ms = key.trim_start_matches("timeout:");
            if ms.parse::<i64>().is_err() {
                return Ok(false);
            }
            if let Some(settings) = ctx.settings {
                settings.system_put_string("screen_off_timeout", Some(ms))?;
            }
            Ok(true)
        }
        _ => Ok(false),
    }
}
