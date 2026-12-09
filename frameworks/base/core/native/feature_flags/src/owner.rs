// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! FeatureFlagUtils.isEnabled's current RKS flag. Settings is read by the actual Context's
//! existing Settings client before entering here; the decision and property lookup remain at
//! this shared Framework owner. No private value cache or copied service-owner default is used.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
use std::ffi::c_void;

/// Original SETTINGS_AUTO_TEXT_WRAPPING decision after the actual Context's
/// Settings.Global.getString. UTF-16 is kept through Boolean.parseBoolean;
/// isolated surrogates are false, not a new UTF-8 conversion failure. Settings
/// failure must propagate before this call, not be supplied as an absent value.
pub fn auto_text_wrapping_enabled(setting: Option<&[u16]>) -> Result<bool, Error> {
    if let Some(setting) = setting.filter(|value| !value.is_empty()) {
        return Ok(setting.len() == 4 && setting.iter().zip([116_u16,114,117,101])
            .all(|(value, expected)| *value == expected || *value == expected - 32));
    }
    let value = native_system_properties::get(
        "persist.sys.fflag.override.settings_auto_text_wrapping")?;
    // Android14 FeatureFlagUtils DEFAULT_FLAGS228 is false and PERSISTENT_FLAGS256
    // contains this actual key. Do not use the nonpersistent override namespace.
    Ok(!value.is_empty() && value.eq_ignore_ascii_case("true"))
}
use native_system_properties::Error;

fn lockscreen_transfer_enabled(setting: Option<&str>) -> Result<bool, Error> {
    if let Some(value) = setting.filter(|value| !value.is_empty()) {
        return Ok(value.eq_ignore_ascii_case("true"));
    }
    // This feature is NOT in FeatureFlagUtils.PERSISTENT_FLAGS. Use get(String), not getBoolean:
    // Boolean.parseBoolean accepts only case-insensitive "true", without trimming or "1" aliases.
    let value = native_system_properties::get(
        "sys.fflag.override.settings_enable_lockscreen_transfer_api")?;
    if !value.is_empty() { return Ok(value.eq_ignore_ascii_case("true")); }
    // Current original DEFAULT_FLAGS entry. The map mutation/getAllFeatureFlags APIs have no
    // admitted Native consumer here; do not construct a separate defaults map in each client.
    Ok(true)
}

// Both keyboard flags are persistent API-34 FeatureFlagUtils entries with a true default.
// The caller has already performed the original Context/Settings.Global read; this shared owner
// performs the subsequent property/default decision without a private Input policy copy.
fn keyboard_feature_enabled(setting: Option<&str>, feature: &str) -> Result<bool, Error> {
    if let Some(value) = setting.filter(|value| !value.is_empty()) {
        return Ok(value.eq_ignore_ascii_case("true"));
    }
    let property = format!("persist.sys.fflag.override.{feature}");
    let value = native_system_properties::get(&property)?;
    Ok(if value.is_empty() { true } else { value.eq_ignore_ascii_case("true") })
}

// SettingsApplication's two reached FeatureFlagUtils keys use different property namespaces
// and defaults. The Context/Settings.Global query stays with its caller and precedes this
// process-shared Framework owner, exactly as in isEnabled.
fn settings_application_feature_enabled(setting: Option<&str>, feature: &str,
    persistent: bool, default: bool) -> Result<bool, Error> {
    if let Some(value) = setting.filter(|value| !value.is_empty()) {
        return Ok(value.eq_ignore_ascii_case("true"));
    }
    let prefix = if persistent { "persist.sys.fflag.override." }
        else { "sys.fflag.override." };
    let property = format!("{prefix}{feature}");
    let value = native_system_properties::get(&property)?;
    Ok(if value.is_empty() { default } else { value.eq_ignore_ascii_case("true") })
}

unsafe fn settings_application_feature_result(setting: *const u8, length: usize, present: bool,
    feature: &str, persistent: bool, default: bool, error: *mut *mut c_void) -> bool {
    *error = std::ptr::null_mut();
    let value = if present {
        let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(setting, length) };
        Some(std::str::from_utf8(bytes).expect("Native Settings UTF-8 contract"))
    } else { None };
    match settings_application_feature_enabled(value, feature, persistent, default) {
        Ok(value) => value,
        Err(failure) => { *error = Box::into_raw(Box::new(failure)).cast(); false },
    }
}

/// FeatureFlagUtils.SETTINGS_ENABLE_SPA_METRICS: Global, nonpersistent property, false default.
/// # Safety
/// `setting` is readable UTF-8 when present and `error` is one writable output slot.
#[no_mangle]
pub unsafe extern "C" fn native_feature_flag_settings_enable_spa_metrics(
    setting: *const u8, length: usize, present: bool, error: *mut *mut c_void) -> bool {
    settings_application_feature_result(setting, length, present,
        "settings_enable_spa_metrics", false, false, error)
}

/// FeatureFlagUtils.SETTINGS_SUPPORT_LARGE_SCREEN: Global, persistent property, true default.
/// # Safety
/// `setting` is readable UTF-8 when present and `error` is one writable output slot.
#[no_mangle]
pub unsafe extern "C" fn native_feature_flag_settings_support_large_screen(
    setting: *const u8, length: usize, present: bool, error: *mut *mut c_void) -> bool {
    settings_application_feature_result(setting, length, present,
        "settings_support_large_screen", true, true, error)
}

/// FeatureFlagUtils.SETTINGS_SEARCH_ALWAYS_EXPAND: nonpersistent override, true default.
/// # Safety
/// `setting` is readable UTF-8 when present and `error` is one writable output slot.
// API: M:android.util.FeatureFlagUtils#isEnabled(android.content.Context,java.lang.String)
#[no_mangle]
pub unsafe extern "C" fn native_feature_flag_settings_search_always_expand(
    setting: *const u8, length: usize, present: bool, error: *mut *mut c_void) -> bool {
    settings_application_feature_result(setting, length, present,
        "settings_search_always_expand", false, true, error)
}

unsafe fn keyboard_feature_result(setting: *const u8, length: usize, present: bool,
    feature: &str, error: *mut *mut c_void) -> bool {
    *error = std::ptr::null_mut();
    let value = if present {
        let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(setting, length) };
        Some(std::str::from_utf8(bytes).expect("Native Settings UTF-8 contract"))
    } else { None };
    match keyboard_feature_enabled(value, feature) {
        Ok(value) => value,
        Err(failure) => { *error = Box::into_raw(Box::new(failure)).cast(); false },
    }
}

/// # Safety
/// `setting` is a readable UTF-8 span when present; `error` is a valid output slot.
#[no_mangle]
pub unsafe extern "C" fn native_feature_flag_new_keyboard_ui(setting: *const u8,
    length: usize, present: bool, error: *mut *mut c_void) -> bool {
    keyboard_feature_result(setting, length, present, "settings_new_keyboard_ui", error)
}

/// # Safety
/// `setting` is a readable UTF-8 span when present; `error` is a valid output slot.
#[no_mangle]
pub unsafe extern "C" fn native_feature_flag_new_keyboard_modifier_key(setting: *const u8,
    length: usize, present: bool, error: *mut *mut c_void) -> bool {
    keyboard_feature_result(setting, length, present,
        "settings_new_keyboard_modifier_key", error)
}

/// # Safety
/// setting is a readable UTF-8 span when present; empty spans need not have a readable pointer.
/// error is a valid output slot. Non-null output transfers one failure to its matching release.
#[no_mangle]
pub unsafe extern "C" fn native_feature_flag_lockscreen_transfer(setting: *const u8,
    length: usize, present: bool, error: *mut *mut c_void) -> bool {
    *error = std::ptr::null_mut();
    let value = if present {
        let bytes = if length == 0 { &[] } else { std::slice::from_raw_parts(setting, length) };
        Some(std::str::from_utf8(bytes).expect("Native Settings UTF-8 contract"))
    } else { None };
    match lockscreen_transfer_enabled(value) {
        Ok(value) => value,
        Err(failure) => { *error = Box::into_raw(Box::new(failure)).cast(); false },
    }
}
/// # Safety
/// Borrow a live error and non-unwinding synchronous sink. No ownership crosses the callback.
#[no_mangle]
pub unsafe extern "C" fn native_feature_flag_error_message(error: *const c_void,
    context: *mut c_void, emit: unsafe extern "C" fn(*mut c_void, *const u8, usize)) {
    let message = (*error.cast::<Error>()).to_string();
    emit(context, message.as_ptr(), message.len());
}
/// # Safety
/// Consume one owned non-null property failure; no other call may still borrow it.
#[no_mangle]
pub unsafe extern "C" fn native_feature_flag_error_release(error: *mut c_void) {
    drop(Box::from_raw(error.cast::<Error>()));
}
