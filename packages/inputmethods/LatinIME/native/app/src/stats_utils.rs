// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/utils/StatsUtils.java
// Copyright (C) 2014 The Android Open Source Project

//! The selected original StatsUtils callback has an empty AOSP body.
pub(crate) fn on_load_settings(_values: &super::settings_values::SettingsValues) {}

// This tree's original StatsUtils.onCreate is genuinely empty. Both arguments
// are still read at its original call point after all receiver registrations.
pub(crate) fn on_create(_values: Option<&super::settings_values::SettingsValues>,
    _rich: Option<&super::rich_imm::RichIMM>) {}
