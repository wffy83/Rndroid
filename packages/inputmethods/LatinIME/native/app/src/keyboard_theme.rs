// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/keyboard/KeyboardTheme.java
// Copyright (C) 2014 The Android Open Source Project

//! Original KeyboardTheme preference selection at initializeInterface. The
//! process APP owns its theme table; preferences/resources remain Framework SDKs.
use native_handler_runtime::CallbackFailure;
use native_shared_preferences_client::NativeSharedPreferences;
use once_cell::sync::OnceCell;
use std::sync::Arc;
use super::latin_ime::LatinIME;

const OLD_KEY: &str = "pref_keyboard_layout_20110916";
const KEY: &str = "pref_keyboard_theme_20140509";
#[derive(Clone, Copy)]
pub(crate) struct KeyboardTheme { pub(crate) id: i32, pub(crate) style: u32, minimum: i32 }
fn all() -> [KeyboardTheme; 4] {
    // Arrays.sort is stable; equal BASE entries keep their declaration order.
    [KeyboardTheme { id: 3, style: super::resource_ids::KEYBOARDTHEME_LXX_LIGHT, minimum: 21 },
     KeyboardTheme { id: 2, style: super::resource_ids::KEYBOARDTHEME_KLP, minimum: 14 },
     KeyboardTheme { id: 0, style: super::resource_ids::KEYBOARDTHEME_ICS, minimum: 1 },
     KeyboardTheme { id: 4, style: super::resource_ids::KEYBOARDTHEME_LXX_DARK, minimum: 1 }]
}
fn available(context: &LatinIME) -> Result<&'static [KeyboardTheme], CallbackFailure> {
    static AVAILABLE: OnceCell<Vec<KeyboardTheme>> = OnceCell::new();
    AVAILABLE.get_or_try_init(|| {
        let resources = context.base()?.resources()?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let ids = resources.int_array(super::resource_ids::KEYBOARD_THEME_IDS)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        let mut values: Vec<_> = ids.into_iter()
            .filter_map(|id| all().into_iter().find(|theme| theme.id == id)).collect();
        values.sort_by(|left, right| right.minimum.cmp(&left.minimum));
        Ok(values)
    }).map(Vec::as_slice)
}
pub(crate) fn get(context: &Arc<LatinIME>) -> Result<Option<KeyboardTheme>, CallbackFailure> {
    let preferences = context.base()?.default_shared_preferences()?;
    let themes = available(context)?;
    let sdk = super::settings_values::build_compat()?.effective_sdk;
    let Some(value) = preferences.get_string_optional(KEY)? else {
        return default(&preferences, sdk, themes);
    };
    if let Some(theme) = parse_selected(&value, "LXX", themes)? { return Ok(Some(theme)); }
    let editor = preferences.edit()?;
    editor.remove(KEY)?;
    editor.apply()?;
    default(&preferences, sdk, themes)
}
fn parse_selected(value: &str, generation: &str, themes: &[KeyboardTheme])
    -> Result<Option<KeyboardTheme>, CallbackFailure> {
    let tag: Vec<u16> = "KeyboardTheme".encode_utf16().collect();
    let units: Vec<u16> = value.encode_utf16().collect();
    match native_integer_client::parse_int(Some(&units)) {
        Ok(id) => {
            let selected = themes.iter().find(|theme| theme.id == id).copied();
            if selected.is_some() { return Ok(selected); }
            let message: Vec<u16> = format!("Unknown keyboard theme in {generation} preference: {value}")
                .encode_utf16().collect();
            let _ = native_log_output::warning_nullable(native_log_output::MAIN,
                Some(&tag), Some(&message))?;
        }
        Err(error) => {
            if !native_throwable_sdk::has_catch_membership(&error,
                native_throwable_sdk::CatchMembership::NumberFormat) { return Err(error); }
            let message: Vec<u16> = format!("Illegal keyboard theme in {generation} preference: {value}")
                .encode_utf16().collect();
            let original = native_throwable_sdk::failure_throwable(&error)
                .ok_or_else(|| error.clone())?;
            native_log_output::write_failure_throwable(native_log_output::MAIN, 5, &tag, &message, &original)?;
        }
    }
    Ok(None)
}
fn default(preferences: &NativeSharedPreferences, sdk: i32, themes: &[KeyboardTheme])
    -> Result<Option<KeyboardTheme>, CallbackFailure> {
    if let Some(value) = preferences.get_string_optional(OLD_KEY)? {
        if sdk <= 19 {
            if let Some(theme) = parse_selected(&value, "KLP", themes)? { return Ok(Some(theme)); }
        }
        let message: Vec<u16> = format!("Remove KLP keyboard theme preference: {value}")
            .encode_utf16().collect();
        let _ = native_log_output::info_nullable(native_log_output::MAIN,
            Some(&"KeyboardTheme".encode_utf16().collect::<Vec<_>>()), Some(&message))?;
        let editor = preferences.edit()?;
        editor.remove(OLD_KEY)?;
        editor.apply()?;
    }
    Ok(themes.iter().find(|theme| sdk >= theme.minimum)
        .or_else(|| themes.iter().find(|theme| theme.id == 2)).copied())
}
