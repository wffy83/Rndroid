// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/com/android/internal/inputmethod/InputMethodDebug.java
// Copyright (C) 2018 The Android Open Source Project

//! Original com.android.internal.inputmethod.InputMethodDebug's stateless reason labels.
//! Reflection/Java shape is absent; integer values and unknown formatting are unchanged.
/// Original soft-input reason label, with the original numeric unknown format.
pub fn soft_input_display_reason_to_string(reason: i32) -> String {
    let label = match reason {
        1 => "SHOW_SOFT_INPUT",
        2 => "ATTACH_NEW_INPUT",
        3 => "SHOW_SOFT_INPUT_FROM_IME",
        4 => "HIDE_SOFT_INPUT",
        5 => "HIDE_SOFT_INPUT_FROM_IME",
        6 => "SHOW_AUTO_EDITOR_FORWARD_NAV",
        7 => "SHOW_STATE_VISIBLE_FORWARD_NAV",
        8 => "SHOW_STATE_ALWAYS_VISIBLE",
        9 => "SHOW_SETTINGS_ON_CHANGE",
        10 => "HIDE_SWITCH_USER",
        11 => "HIDE_INVALID_USER",
        12 => "HIDE_UNSPECIFIED_WINDOW",
        13 => "HIDE_STATE_HIDDEN_FORWARD_NAV",
        14 => "HIDE_ALWAYS_HIDDEN_STATE",
        15 => "HIDE_RESET_SHELL_COMMAND",
        16 => "HIDE_SETTINGS_ON_CHANGE",
        17 => "HIDE_POWER_BUTTON_GO_HOME",
        18 => "HIDE_DOCKED_STACK_ATTACHED",
        19 => "HIDE_RECENTS_ANIMATION",
        20 => "HIDE_BUBBLES",
        21 => "HIDE_SAME_WINDOW_FOCUSED_WITHOUT_EDITOR",
        22 => "HIDE_REMOVE_CLIENT",
        23 => "SHOW_RESTORE_IME_VISIBILITY",
        24 => "SHOW_TOGGLE_SOFT_INPUT",
        25 => "HIDE_TOGGLE_SOFT_INPUT",
        26 => "SHOW_SOFT_INPUT_BY_INSETS_API",
        27 => "HIDE_DISPLAY_IME_POLICY_HIDE",
        28 => "HIDE_SOFT_INPUT_BY_INSETS_API",
        29 => "HIDE_SOFT_INPUT_BY_BACK_KEY",
        30 => "HIDE_SOFT_INPUT_IME_TOGGLE_SOFT_INPUT",
        31 => "HIDE_SOFT_INPUT_EXTRACT_INPUT_CHANGED",
        32 => "HIDE_SOFT_INPUT_IMM_DEPRECATION",
        33 => "HIDE_WINDOW_GAINED_FOCUS_WITHOUT_EDITOR",
        34 => "SHOW_IME_SCREENSHOT_FROM_IMMS",
        35 => "REMOVE_IME_SCREENSHOT_FROM_IMMS",
        37 => "HIDE_WHEN_INPUT_TARGET_INVISIBLE",
        _ => return format!("Unknown={reason}"),
    };
    label.to_owned()
}
