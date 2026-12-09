// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/StrictMode.java
// Copyright (C) 2010 The Android Open Source Project

//! ServiceThread's actual StrictMode.initThreadDefaults(null), in the same process owner as
//! Binder callbacks and BlockGuard policy. ServiceThread and its consumers are rlibs in that host.
#[cfg(native_framework_libcore)]
use crate::native_system_properties;
#[cfg(native_framework_libcore)]
use crate::native_build_time;

use super::*;

pub(super) fn initialize() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let kind = match native_build_time::build_type()?.as_str() {
        "user" => NativeStrictModeBuildVariant::User,
        "userdebug" => NativeStrictModeBuildVariant::Userdebug,
        "eng" => NativeStrictModeBuildVariant::Eng,
        _ => NativeStrictModeBuildVariant::Other,
    };
    // Preserve the original short circuit: user never reads disable, and visual is only read
    // in the enabled userdebug bundled-app branch. null ApplicationInfo is a bundled system app.
    let disabled = kind == NativeStrictModeBuildVariant::User
        || native_system_properties::get_boolean("persist.sys.strictmode.disable", false)?;
    let visual = !disabled && kind == NativeStrictModeBuildVariant::Userdebug
        && native_system_properties::get_boolean("persist.sys.strictmode.visual", false)?;
    // ServiceThread is a server-only class. Both null ApplicationInfo and the system_server
    // Zygote argument use CUR_DEVELOPMENT (ZygoteInit.java755). Explicit ART GC is not a Native
    // operation; do not admit its CompatChanges/VM mechanism as another startup dependency.
    let mask = vm::default_thread_mask(10_000, true, kind, disabled, visual, false);
    NativeStrictMode::install_current_thread_policy(
        NativeStrictModeThreadPolicyConfiguration::with_penalty_sink(
            NativeStrictModeThreadPolicy::new(mask),
            Arc::new(NativeStrictModeActivityManagerPenaltySink)))?;
    Ok(())
}

impl NativeStrictMode {
    /// ServiceThread's null-ApplicationInfo defaults, before preparing its Looper.
    pub fn init_service_thread_defaults() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        initialize()
    }
}
