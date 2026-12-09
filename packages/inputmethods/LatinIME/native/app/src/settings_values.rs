// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/settings/SettingsValues.java
// Copyright (C) 2011 The Android Open Source Project

//! Original SettingsValues preference migrations and typed threshold reader.
use native_handler_runtime::CallbackFailure;
use native_shared_preferences_client::NativeSharedPreferences;
use native_system_resources_client::{Resources, ResourceReadError};
use std::sync::{Arc};
use once_cell::sync::OnceCell;
use super::{async_result::AsyncResultHolder, input_attributes::InputAttributes,
    latin_ime::LatinContext, spacing::SpacingAndPunctuations,
    target_package::{AppWorkarounds, TargetPackageInfoGetterTask}};

pub(crate) struct BuildCompat { pub(crate) sdk: i32, pub(crate) effective_sdk: i32 }
pub(crate) fn build_compat() -> Result<&'static BuildCompat, CallbackFailure> {
    static VALUES: OnceCell<Result<BuildCompat, CallbackFailure>> = OnceCell::new();
    VALUES.get_or_init(|| {
        // Original BuildCompatUtils.IS_RELEASE_BUILD precedes EFFECTIVE_SDK_INT.
        let codename = native_build_version::codename()?;
        let sdk = native_build_version::sdk_int()?;
        let effective_sdk = if codename == "REL".encode_utf16().collect::<Vec<_>>() {
            sdk
        } else { sdk.wrapping_add(1) };
        Ok(BuildCompat { sdk, effective_sdk })
    }).as_ref().map_err(Clone::clone)
}
#[allow(dead_code)] // Preserve every original settings read/field and result root before input/UI readers.
pub(crate) struct SettingsValues {
    pub(crate) locale: Option<native_locale_client::LocaleValue>,
    pub(crate) delay_old_suggestions: i32,
    pub(crate) spacing: SpacingAndPunctuations,
    pub(crate) input_attributes: Arc<InputAttributes>,
    pub(crate) auto_cap: bool,
    pub(crate) vibrate_on: bool,
    pub(crate) sound_on: bool,
    pub(crate) preview_popup_on: bool,
    pub(crate) sliding_preview: bool,
    pub(crate) shows_voice_input: bool,
    pub(crate) includes_other_imes: bool,
    pub(crate) shows_language_switch: bool,
    pub(crate) use_contacts: bool,
    pub(crate) use_personalized: bool,
    pub(crate) double_space_period: bool,
    pub(crate) block_offensive: bool,
    pub(crate) auto_correct_enabled: bool,
    pub(crate) bigram_prediction: bool,
    pub(crate) double_space_timeout: i64,
    pub(crate) has_hardware_keyboard: bool,
    pub(crate) metrics_logging: bool,
    pub(crate) split_keyboard: bool,
    pub(crate) screen_metrics: i32,
    pub(crate) show_lxx_suggestions: bool,
    pub(crate) longpress_timeout: i32,
    pub(crate) vibration_duration: i32,
    pub(crate) sound_volume: f32,
    pub(crate) popup_dismiss_delay: i32,
    pub(crate) emoji_alt_key: bool,
    pub(crate) show_app_icon: bool,
    pub(crate) has_show_app_icon_preference: bool,
    pub(crate) auto_correction_threshold: f32,
    pub(crate) plausibility_threshold: f32,
    pub(crate) gesture_input: bool,
    pub(crate) gesture_trail: bool,
    pub(crate) cloud_sync: bool,
    pub(crate) account: Option<String>,
    pub(crate) floating_preview: bool,
    pub(crate) auto_correction_per_user: bool,
    pub(crate) suggestions_per_user: bool,
    pub(crate) internal: bool,
    pub(crate) custom_preview_animation: bool,
    pub(crate) resize_keyboard: bool,
    pub(crate) keyboard_height: f32,
    pub(crate) preview_show_duration: i32,
    pub(crate) preview_dismiss_duration: i32,
    pub(crate) preview_show_x: f32,
    pub(crate) preview_show_y: f32,
    pub(crate) preview_dismiss_x: f32,
    pub(crate) preview_dismiss_y: f32,
    pub(crate) display_orientation: i32,
    app_workarounds: Arc<AsyncResultHolder<AppWorkarounds>>,
}
impl SettingsValues {
    pub(crate) fn needs_suggestions(&self) -> bool {
        self.input_attributes.should_show_suggestions
            && (self.auto_correction_per_user || self.suggestions_per_user)
    }

    pub(crate) fn new(context: LatinContext, prefs: &NativeSharedPreferences,
        resources: &Resources, input_attributes: Arc<InputAttributes>)
        -> Result<Arc<Self>, CallbackFailure> {
        use super::resource_ids as r;
        // Settings class constants have already read this original APP-derived snapshot.
        let build = build_compat()?;
        let locale = resources.configuration()?.locale();
        let delay_old_suggestions = resources.integer(r::CONFIG_DELAY_IN_MILLISECONDS_TO_UPDATE_OLD_SUGGESTIONS)
            .map_err(ResourceReadError::into_callback_failure)?;
        let spacing = SpacingAndPunctuations::new(resources)?;
        let auto_cap = prefs.get_boolean("auto_cap", true)?;
        let vibrate_on = super::audio_feedback::AudioAndHapticFeedbackManager::get_instance().has_vibrator()?
            && prefs.get_boolean("vibrate_on", resources.boolean(r::CONFIG_DEFAULT_VIBRATION_ENABLED)
                .map_err(ResourceReadError::into_callback_failure)?)?;
        let sound_on = prefs.get_boolean("sound_on", resources.boolean(r::CONFIG_DEFAULT_SOUND_ENABLED)
            .map_err(ResourceReadError::into_callback_failure)?)?;
        let default_popup = resources.boolean(r::CONFIG_DEFAULT_KEY_PREVIEW_POPUP)
            .map_err(ResourceReadError::into_callback_failure)?;
        let preview_popup_on = if resources.boolean(r::CONFIG_ENABLE_SHOW_KEY_PREVIEW_POPUP_OPTION)
            .map_err(ResourceReadError::into_callback_failure)? {
            prefs.get_boolean("popup_on", default_popup)?
        } else { default_popup };
        let sliding_preview = prefs.get_boolean("pref_sliding_key_input_preview", true)?;
        let shows_voice_input = needs_voice_input_key(prefs, resources)?
            && input_attributes.should_show_voice_input_key && build.sdk >= 16;
        let includes_other_imes = if build.effective_sdk <= 19 {
            prefs.get_boolean("pref_include_other_imes_in_language_switch_list", false)?
        } else { true };
        let shows_language_switch = if build.effective_sdk <= 19 {
            read_shows_language_switch_key(prefs)?
        } else { true };
        let use_contacts = prefs.get_boolean("pref_key_use_contacts_dict", true)?;
        let use_personalized = prefs.get_boolean("pref_key_use_personalized_dicts", true)?;
        let double_space_period = prefs.get_boolean("pref_key_use_double_space_period", true)?
            && input_attributes.is_general_text_input;
        let block_offensive = prefs.get_boolean("pref_key_block_potentially_offensive",
            resources.boolean(r::CONFIG_BLOCK_POTENTIALLY_OFFENSIVE)
                .map_err(ResourceReadError::into_callback_failure)?)?;
        let auto_correct_enabled = prefs.get_boolean("pref_key_auto_correction", true)?;
        let threshold = resources.string(if auto_correct_enabled {
            r::AUTO_CORRECTION_THRESHOLD_MODE_INDEX_MODEST
        } else { r::AUTO_CORRECTION_THRESHOLD_MODE_INDEX_OFF })
            .map_err(ResourceReadError::into_callback_failure)?;
        let bigram_prediction = prefs.get_boolean("next_word_prediction",
            resources.boolean(r::CONFIG_DEFAULT_NEXT_WORD_PREDICTION)
                .map_err(ResourceReadError::into_callback_failure)?)?;
        let double_space_timeout = i64::from(resources.integer(r::CONFIG_DOUBLE_SPACE_PERIOD_TIMEOUT)
            .map_err(ResourceReadError::into_callback_failure)?);
        let conf = resources.configuration()?;
        let has_hardware_keyboard = conf.keyboard() != 1 && conf.hard_keyboard_hidden() != 2;
        let metrics_logging = prefs.get_boolean("pref_enable_metrics_logging", true)?;
        let split_keyboard = prefs.get_boolean("pref_split_keyboard", false)?;
        let screen_metrics = resources.integer(r::CONFIG_SCREEN_METRICS)
            .map_err(ResourceReadError::into_callback_failure)?;
        let show_lxx_suggestions = build.effective_sdk >= 21
            && prefs.get_boolean("pref_should_show_lxx_suggestion_ui", true)?;
        let raw_longpress = prefs.get_int("pref_key_longpress_timeout", -1)?;
        let longpress_timeout = if raw_longpress != -1 { raw_longpress } else {
            resources.integer(r::CONFIG_DEFAULT_LONGPRESS_KEY_TIMEOUT)
                .map_err(ResourceReadError::into_callback_failure)?
        };
        let raw_vibration = prefs.get_int("pref_vibration_duration_settings", -1)?;
        let vibration_duration = if raw_vibration != -1 { raw_vibration } else {
            let value = super::resource_utils::device_override_value(resources,
                r::KEYPRESS_VIBRATION_DURATIONS, Some("-1"))?;
            native_integer_client::parse_int(value.map(|value| value.encode_utf16().collect::<Vec<_>>()).as_deref())?
        };
        let raw_volume = prefs.get_float("pref_keypress_sound_volume", -1.0)?;
        let sound_volume = if raw_volume != -1.0 { raw_volume } else {
            let value = super::resource_utils::device_override_value(resources,
                r::KEYPRESS_VOLUMES, Some("-1.0"))?;
            native_float_parse_client::parse_float(value.map(|value| value.encode_utf16().collect::<Vec<_>>()).as_deref())?
        };
        // Java evaluates the integer resource default before getString, even if the key exists.
        let popup_default = resources.integer(r::CONFIG_KEY_PREVIEW_LINGER_TIMEOUT)
            .map_err(ResourceReadError::into_callback_failure)?.to_string();
        let popup = prefs.get_string("pref_key_preview_popup_dismiss_delay", &popup_default)?;
        let popup_dismiss_delay = native_integer_client::parse_int(Some(&popup.encode_utf16().collect::<Vec<_>>()))?;
        let emoji_alt_key = prefs.get_boolean("pref_enable_emoji_alt_physical_key", true)?;
        let show_app_icon = if !prefs.contains("pref_show_setup_wizard_icon")? {
            context.object.base()?.application_flags()? & 1 == 0
        } else { prefs.get_boolean("pref_show_setup_wizard_icon", false)? };
        let has_show_app_icon_preference = prefs.contains("pref_show_setup_wizard_icon")?;
        let auto_correction_threshold = read_auto_correction_threshold(resources,
            Some(&threshold.encode_utf16().collect::<Vec<_>>()))?;
        let raw_plausibility = resources.string(r::PLAUSIBILITY_THRESHOLD)
            .map_err(ResourceReadError::into_callback_failure)?;
        let plausibility_threshold = native_float_parse_client::parse_float(Some(
            &raw_plausibility.encode_utf16().collect::<Vec<_>>()))?;
        let gesture_input = resources.boolean(r::CONFIG_GESTURE_INPUT_ENABLED_BY_BUILD_CONFIG)
            .map_err(ResourceReadError::into_callback_failure)? && prefs.get_boolean("gesture_input", true)?;
        let gesture_trail = prefs.get_boolean("pref_gesture_preview_trail", true)?;
        let cloud_sync = prefs.get_boolean("pref_enable_cloud_sync", false)?;
        let account = prefs.get_string_optional("pref_account_name")?;
        let floating_preview = !input_attributes.disable_gesture_floating_preview_text
            && prefs.get_boolean("pref_gesture_floating_preview_text", true)?;
        let auto_correction_per_user = auto_correct_enabled && !input_attributes.input_type_no_auto_correct;
        let suggestions_per_user = read_suggestions_enabled(prefs)?;
        let internal = prefs.get_boolean("pref_key_is_internal", false)?;
        let custom_preview_animation = prefs.get_boolean("pref_has_custom_key_preview_animation_params", false)?;
        let resize_keyboard = prefs.get_boolean("pref_resize_keyboard", false)?;
        let keyboard_height = preference_float(prefs, "pref_keyboard_height_scale", 1.0)?;
        let preview_show_default = resources.integer(r::CONFIG_KEY_PREVIEW_SHOW_UP_DURATION)
            .map_err(ResourceReadError::into_callback_failure)?;
        let preview_show_duration = preference_int(prefs, "pref_key_preview_show_up_duration", preview_show_default)?;
        let preview_dismiss_default = resources.integer(r::CONFIG_KEY_PREVIEW_DISMISS_DURATION)
            .map_err(ResourceReadError::into_callback_failure)?;
        let preview_dismiss_duration = preference_int(prefs, "pref_key_preview_dismiss_duration", preview_dismiss_default)?;
        let preview_show_default = resources.fraction(r::CONFIG_KEY_PREVIEW_SHOW_UP_START_SCALE, 1, 1)
            .map_err(ResourceReadError::into_callback_failure)?;
        let preview_dismiss_default = resources.fraction(r::CONFIG_KEY_PREVIEW_DISMISS_END_SCALE, 1, 1)
            .map_err(ResourceReadError::into_callback_failure)?;
        let preview_show_x = preference_float(prefs, "pref_key_preview_show_up_start_x_scale", preview_show_default)?;
        let preview_show_y = preference_float(prefs, "pref_key_preview_show_up_start_y_scale", preview_show_default)?;
        let preview_dismiss_x = preference_float(prefs, "pref_key_preview_dismiss_end_x_scale", preview_dismiss_default)?;
        let preview_dismiss_y = preference_float(prefs, "pref_key_preview_dismiss_end_y_scale", preview_dismiss_default)?;
        let display_orientation = resources.configuration()?.orientation();
        let app_workarounds = AsyncResultHolder::new("AppWorkarounds")?;
        if let Some(info) = super::target_package::cached_package_info(
            input_attributes.target_application_package_name.as_deref()) {
            app_workarounds.set(Some(AppWorkarounds::new(Some(info))));
        } else {
            TargetPackageInfoGetterTask::new(context, app_workarounds.clone())?
                .execute(input_attributes.target_application_package_name.clone())?;
        }
        Ok(Arc::new(Self { locale, delay_old_suggestions, spacing, input_attributes,
            auto_cap, vibrate_on, sound_on, preview_popup_on, sliding_preview, shows_voice_input,
            includes_other_imes, shows_language_switch, use_contacts, use_personalized,
            double_space_period, block_offensive, auto_correct_enabled, bigram_prediction,
            double_space_timeout, has_hardware_keyboard, metrics_logging, split_keyboard,
            screen_metrics, show_lxx_suggestions, longpress_timeout, vibration_duration,
            sound_volume, popup_dismiss_delay, emoji_alt_key, show_app_icon, has_show_app_icon_preference,
            auto_correction_threshold, plausibility_threshold, gesture_input, gesture_trail,
            cloud_sync, account, floating_preview, auto_correction_per_user, suggestions_per_user,
            internal, custom_preview_animation, resize_keyboard, keyboard_height,
            preview_show_duration, preview_dismiss_duration, preview_show_x, preview_show_y,
            preview_dismiss_x, preview_dismiss_y, display_orientation, app_workarounds }))
    }
    #[allow(dead_code)] // Original same-result/5ms consumer remains before input callers are paired.
    pub(crate) fn is_before_jelly_bean(&self) -> Result<bool, CallbackFailure> {
        // Despite the original constant's comment "seconds", AsyncResultHolder.get
        // passes 5 to MILLISECONDS. Do not silently multiply this original timeout.
        self.app_workarounds.get(None, 5).map_or(Ok(false), |work| work.is_before_jelly_bean())
    }
    #[allow(dead_code)] // Original same-result/5ms consumer remains before input callers are paired.
    pub(crate) fn is_broken_by_recorrection(&self) -> bool {
        self.app_workarounds.get(None, 5).map_or(false, |work| work.is_broken_by_recorrection())
    }
}
fn preference_float(prefs: &NativeSharedPreferences, key: &str, default: f32) -> Result<f32, CallbackFailure> {
    let value = prefs.get_float(key, -1.0)?;
    Ok(if value != -1.0 { value } else { default })
}
fn preference_int(prefs: &NativeSharedPreferences, key: &str, default: i32) -> Result<i32, CallbackFailure> {
    let value = prefs.get_int(key, -1)?;
    Ok(if value != -1 { value } else { default })
}
fn read_shows_language_switch_key(prefs: &NativeSharedPreferences) -> Result<bool, CallbackFailure> {
    if prefs.contains("pref_suppress_language_switch_key")? {
        let suppress = prefs.get_boolean("pref_suppress_language_switch_key", false)?;
        let editor = prefs.edit()?;
        editor.remove("pref_suppress_language_switch_key")?;
        editor.put_boolean("pref_show_language_switch_key", !suppress)?;
        editor.apply()?;
    }
    prefs.get_boolean("pref_show_language_switch_key", true)
}

pub(crate) fn read_auto_correction_threshold(resources: &Resources,
    current: Option<&[u16]>) -> Result<f32, CallbackFailure> {
    // Original getStringArray is outside the NumberFormatException catch.
    let values = resources.string_array_classified(super::resource_ids::AUTO_CORRECTION_THRESHOLD_VALUES)
        .map_err(ResourceReadError::into_callback_failure)?;
    let result = (|| {
        let index = native_integer_client::parse_int(current)?;
        if index < 0 || index as usize >= values.len() { return Ok(f32::MAX); }
        let value = values[index as usize].as_deref();
        match value {
            Some("floatMaxValue") => Ok(f32::MAX),
            Some("floatNegativeInfinity") => Ok(f32::NEG_INFINITY),
            _ => native_float_parse_client::parse_float(
                value.map(|value| value.encode_utf16().collect::<Vec<_>>()).as_deref()),
        }
    })();
    match result {
        Ok(value) => Ok(value),
        Err(failure) => {
            if !native_throwable_sdk::has_catch_membership(&failure,
                native_throwable_sdk::CatchMembership::NumberFormat) { return Err(failure); }
            // Original concatenation/Arrays.toString preserve nullable entries;
            // this message is diagnostic, never used to classify the exception.
            let mut message: Vec<u16> = "Cannot load auto correction threshold setting. currentAutoCorrectionSetting: "
                .encode_utf16().collect();
            match current { Some(value) => message.extend_from_slice(value),
                None => message.extend("null".encode_utf16()) }
            message.extend(", autoCorrectionThresholdValues: [".encode_utf16());
            for (index, value) in values.iter().enumerate() {
                if index != 0 { message.extend(", ".encode_utf16()); }
                message.extend(value.as_deref().unwrap_or("null").encode_utf16());
            }
            message.push(']' as u16);
            let readout = native_throwable_sdk::failure_throwable(&failure)
                .ok_or_else(|| failure.clone())?;
            // Same caught Throwable/cause remains rooted until this synchronous
            // priority-WARN call completes, including original printing errors.
            native_log_output::write_failure_throwable(native_log_output::MAIN, 5, &"SettingsValues".encode_utf16().collect::<Vec<_>>(), &message, &readout)?;
            Ok(f32::MAX)
        }
    }
}

pub(crate) fn read_suggestions_enabled(preferences: &NativeSharedPreferences)
    -> Result<bool, CallbackFailure> {
    if preferences.contains("show_suggestions_setting")? {
        let hidden = preferences.get_string_optional("show_suggestions_setting")?
            .as_deref() == Some("2");
        let editor = preferences.edit()?;
        editor.remove("show_suggestions_setting")?;
        editor.put_boolean("show_suggestions", !hidden)?;
        editor.apply()?;
    }
    preferences.get_boolean("show_suggestions", true)
}

pub(crate) fn needs_voice_input_key(preferences: &NativeSharedPreferences, resources: &Resources)
    -> Result<bool, CallbackFailure> {
    if preferences.contains("voice_mode")? {
        let main = resources.string(super::resource_ids::VOICE_MODE_MAIN)
            .map_err(ResourceReadError::into_callback_failure)?;
        let voice = preferences.get_string("voice_mode", &main)?;
        let editor = preferences.edit()?;
        editor.put_boolean("pref_voice_input_key", main == voice)?;
        editor.remove("voice_mode")?;
        editor.apply()?;
    }
    preferences.get_boolean("pref_voice_input_key", true)
}
