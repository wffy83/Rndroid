// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Native `dalvik.system.AppSpecializationHooks` delegation boundary.

/// Runs the original RuntimeI18n operation while the app compat delegate is current.
pub(crate) fn handle_compat_changes_before_binding_application(
    is_change_enabled: fn(i64) -> bool,
) -> Result<(), i32> {
    crate::native_i18n_app_specialization::handle_compat_changes_before_binding_application(
        is_change_enabled,
    )
}
