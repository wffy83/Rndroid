// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original deviceinfo.firmwareversion controllers of FirmwareVersionSettings ("Android version"),
//! with SettingsLib DeviceInfoUtils.getSecurityPatch/getFormattedKernelVersion.
//!
//! Local deviation (BACKLOG): FirmwareVersionDetailPreferenceController's three-tap
//! PlatLogoActivity easter egg is consumed without starting an activity;
//! SecurityPatchLevelPreferenceController's bulletin ACTION_VIEW is consumed without the
//! queryIntentActivities probe; MainlineModuleVersionPreferenceController shows a date-form
//! versionName unformatted and its row is not selectable (no MODULE_UPDATE resolver query).
use crate::homepage_resources as r;
use crate::sub_controllers::{ControllerContext, PreferenceState};
use native_handler_runtime::CallbackFailure;
use native_locale_client::LocaleValue;
use native_simple_date_format_client::SimpleDateFormat;
use native_time_zone_client::TimeZone;
use std::ffi::c_void;

fn property(name: &str) -> Option<String> {
    native_system_properties_read_sdk::get(name).ok().filter(|value| !value.is_empty())
}

fn failure(message: String) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}

/// DateFormat.getBestDateTimePattern(locale, skeleton).
fn best_date_time_pattern(locale: &LocaleValue, skeleton: &str) -> Result<Vec<u16>, CallbackFailure> {
    extern "C" {
        fn native_date_format_sdk_get_best_date_time_pattern(locale: *const c_void,
            skeleton: *const u16, length: usize,
            receiver: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
            context: *mut c_void) -> *mut c_void;
    }
    // API: M:android.text.format.DateFormat#getBestDateTimePattern(java.util.Locale,String)
    unsafe extern "C" fn receive(context: *mut c_void, text: *const u16, length: usize) -> bool {
        let value = unsafe { &mut *context.cast::<Vec<u16>>() };
        if value.try_reserve(length).is_err() { return false; }
        if length != 0 { value.extend_from_slice(unsafe { std::slice::from_raw_parts(text, length) }); }
        true
    }
    let skeleton: Vec<u16> = skeleton.encode_utf16().collect();
    let mut pattern = Vec::new();
    let original = unsafe { native_date_format_sdk_get_best_date_time_pattern(locale.as_raw(),
        skeleton.as_ptr(), skeleton.len(), receive, (&mut pattern as *mut Vec<u16>).cast()) };
    if original.is_null() { Ok(pattern) } else { Err(unsafe { CallbackFailure::from_owned_handle(original) }) }
}

/// Days since 1970-01-01 for a proleptic Gregorian date.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = if year >= 0 { year } else { year - 399 } / 400;
    let yoe = year - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// SimpleDateFormat("yyyy-MM-dd").parse: local midnight of that date.
fn parse_patch_date(patch: &str) -> Option<i64> {
    let mut parts = patch.splitn(3, '-');
    let year = parts.next()?.parse::<i64>().ok()?;
    let month = parts.next()?.parse::<i64>().ok()?;
    let day = parts.next()?.parse::<i64>().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let utc = days_from_civil(year, month, day) * 86_400_000;
    let offset = TimeZone::get_default().ok().map_or(0, |zone| i64::from(zone.offset(utc)));
    Some(utc - offset)
}

/// DeviceInfoUtils.getSecurityPatch: Build.VERSION.SECURITY_PATCH formatted with the best
/// "dMMMMyyyy" pattern of the default Locale; a broken parse keeps the raw string.
fn security_patch() -> Result<Option<String>, CallbackFailure> {
    let Some(patch) = property("ro.build.version.security_patch") else { return Ok(None) };
    let Some(millis) = parse_patch_date(&patch) else { return Ok(Some(patch)) };
    let locale = LocaleValue::default_value().map_err(|error| failure(format!("Locale.getDefault: {error:?}")))?;
    let pattern = best_date_time_pattern(&locale, "dMMMMyyyy")?;
    let mut format = SimpleDateFormat::new(Some(&pattern))?;
    Ok(Some(String::from_utf16_lossy(&format.format(millis)?)))
}

/// DeviceInfoUtils.formatKernelVersion's VERSION_REGEX
/// "(#\d+) (?:.*?)?((Sun|Mon|Tue|Wed|Thu|Fri|Sat).+)" matched over the whole uname version.
fn match_kernel_version(version: &str) -> Option<(&str, &str)> {
    let rest = version.strip_prefix('#')?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || rest.as_bytes().get(digits) != Some(&b' ') {
        return None;
    }
    let number = &version[..1 + digits];
    let tail = &rest[digits + 1..];
    const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    // The lazy prefix selects the earliest weekday that still leaves one more character.
    let start = (0..tail.len()).filter(|&index| tail.is_char_boundary(index)).find(|&index| {
        DAYS.iter().any(|day| tail[index..].starts_with(day) && tail.len() > index + day.len())
    })?;
    Some((number, &tail[start..]))
}

/// DeviceInfoUtils.getFormattedKernelVersion(context) over Os.uname().
fn formatted_kernel_version(ctx: &ControllerContext<'_>) -> Option<String> {
    let unavailable = || ctx.resources.string(r::STR_STATUS_UNAVAILABLE).ok();
    let mut uname: libc::utsname = unsafe { std::mem::zeroed() };
    if unsafe { libc::uname(&mut uname) } != 0 {
        return unavailable();
    }
    let field = |raw: &[libc::c_char]| {
        let bytes: Vec<u8> = raw.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let release = field(&uname.release);
    let version = field(&uname.version);
    match match_kernel_version(&version) {
        Some((number, date)) => Some(format!("{release}\n{number} {date}")),
        None => unavailable(),
    }
}

/// MainlineModuleVersionPreferenceController.initModules: the module provider's versionName.
fn module_version(ctx: &ControllerContext<'_>) -> Result<Option<String>, CallbackFailure> {
    let provider = ctx.resources.string(r::ANDROID_STRING_CONFIG_DEFAULT_MODULE_METADATA_PROVIDER)
        .unwrap_or_default();
    if provider.is_empty() {
        return Ok(None);
    }
    let Some(manager) = ctx.activity.package_manager()? else { return Ok(None) };
    match manager.package_info_match_apex(&provider) {
        Ok(info) => Ok(info.versionName.filter(|value| !value.is_empty())),
        Err(native_context_sdk::Error::NameNotFound(_)) => Ok(None),
        Err(error) => Err(error.into_callback_failure()),
    }
}

/// getAvailabilityStatus of the firmware version controllers; None for other controllers.
pub(crate) fn is_available(controller: &str, ctx: &ControllerContext<'_>)
    -> Result<Option<bool>, CallbackFailure> {
    const PACKAGE: &str = "com.android.settings.deviceinfo.firmwareversion.";
    let Some(name) = controller.strip_prefix(PACKAGE) else { return Ok(None) };
    Ok(Some(match name {
        "SecurityPatchLevelPreferenceController" => security_patch()?.is_some(),
        "MainlineModuleVersionPreferenceController" => module_version(ctx)?.is_some(),
        // BasebandVersionPreferenceController: !Utils.isWifiOnly; this product is not Wi-Fi only.
        _ => true,
    }))
}

/// getSummary of the firmware version rows; None for other keys.
pub(crate) fn state(key: &str, ctx: &ControllerContext<'_>) -> Result<Option<PreferenceState>, CallbackFailure> {
    let summary = match key {
        // Build.VERSION.RELEASE_OR_PREVIEW_DISPLAY.
        "os_firmware_version" => property("ro.build.version.release_or_preview_display"),
        "security_key" => security_patch()?,
        "module_version" => module_version(ctx)?,
        "base_band" => Some(property("gsm.version.baseband")
            .or_else(|| ctx.resources.string(r::STR_DEVICE_INFO_DEFAULT).ok()).unwrap_or_default()),
        "kernel_version" => formatted_kernel_version(ctx),
        // BidiFormatter.unicodeWrap(Build.DISPLAY): LTR text in an LTR context is unchanged.
        "os_build_number" => property("ro.build.display.id"),
        _ => return Ok(None),
    };
    Ok(Some(PreferenceState { enabled: true, checked: None, summary }))
}

/// Selectable overrides from updateState.
pub(crate) fn selectable(key: &str) -> Option<bool> {
    match key {
        // MainlineModuleVersionPreferenceController.updateState: no update intent resolves.
        "module_version" => Some(false),
        _ => None,
    }
}

/// handlePreferenceTreeClick: both selectable firmware rows consume their click.
pub(crate) fn handle_click(key: &str) -> Option<bool> {
    match key {
        "os_firmware_version" | "security_key" => Some(true),
        _ => None,
    }
}
