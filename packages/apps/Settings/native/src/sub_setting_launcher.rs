// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/apps/Settings/src/com/android/settings/core/SubSettingLauncher.java
// Copyright (C) 2018 The Android Open Source Project

//! Original com.android.settings.core.SubSettingLauncher: toIntent() then launch(Intent).
use native_activity_client::Activity;
use native_handler_runtime::CallbackFailure;

/// SettingsActivity.EXTRA_SHOW_FRAGMENT.
pub const EXTRA_SHOW_FRAGMENT: &str = ":settings:show_fragment";
const EXTRA_SOURCE_METRICS_CATEGORY: &str = ":settings:source_metrics";
const EXTRA_SHOW_FRAGMENT_TITLE_RES_PACKAGE_NAME: &str = ":settings:show_fragment_title_res_package_name";
const EXTRA_SHOW_FRAGMENT_TITLE_RESID: &str = ":settings:show_fragment_title_resid";
const EXTRA_SHOW_FRAGMENT_TITLE: &str = ":settings:show_fragment_title";
const EXTRA_PAGE_TRANSITION_TYPE: &str = "page_transition_type";
const EXTRA_IS_SECOND_LAYER_PAGE: &str = ":settings:is_second_layer_page";
/// SettingsTransitionHelper.TransitionType.TRANSITION_SHARED_AXIS, the LaunchRequest default.
const TRANSITION_SHARED_AXIS: i32 = 0;

fn utf16(text: &str) -> Vec<u16> { text.encode_utf16().collect() }

/// A launch request with setTitleRes(-1), no arguments, no flags and no result listener,
/// as issued by TopLevelSettings and SettingsActivity.onPreferenceStartFragment.
pub fn launch(activity: &Activity, destination: &str, source_metrics_category: i32,
    is_second_layer_page: bool) -> Result<(), CallbackFailure> {
    if destination.is_empty() {
        return Err(native_throwable_sdk::illegal_argument_message(Some(&utf16("Destination fragment must be set"))));
    }
    if source_metrics_category < 0 {
        return Err(native_throwable_sdk::illegal_argument_message(Some(&utf16("Source metrics category must be set"))));
    }
    let intent = native_intent_sdk::Intent::new_action(Some(&utf16("android.intent.action.MAIN")))?;
    // copyExtras: the request carries no extras. setClass(mContext, SubSettings.class).
    let package = utf16(&activity.package_name()?);
    let component = native_component_name_sdk::ComponentName::new(Some(&package),
        Some(&utf16("com.android.settings.SubSettings")))?;
    intent.set_component(Some(&component))?;
    intent.put_string_extra(EXTRA_SHOW_FRAGMENT, Some(&utf16(destination)))?;
    intent.put_int_extra(EXTRA_SOURCE_METRICS_CATEGORY, source_metrics_category)?;
    // EXTRA_SHOW_FRAGMENT_ARGUMENTS carries Preference.getExtras(), an empty Bundle for these
    // XML preferences; the ported pages read no argument, so the Bundle extra is not written.
    intent.put_string_extra(EXTRA_SHOW_FRAGMENT_TITLE_RES_PACKAGE_NAME, None)?;
    intent.put_int_extra(EXTRA_SHOW_FRAGMENT_TITLE_RESID, -1)?;
    intent.put_string_extra(EXTRA_SHOW_FRAGMENT_TITLE, None)?;
    intent.put_int_extra(EXTRA_PAGE_TRANSITION_TYPE, TRANSITION_SHARED_AXIS)?;
    intent.put_boolean_extra(EXTRA_IS_SECOND_LAYER_PAGE, is_second_layer_page)?;
    activity.start_activity(&intent, None)?;
    Ok(())
}
