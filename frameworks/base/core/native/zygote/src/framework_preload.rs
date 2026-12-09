// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/com/android/internal/os/ZygoteInit.java
//   Copyright (C) 2007 The Android Open Source Project
// frameworks/base/core/jni/com_android_internal_os_ZygoteInit.cpp
//   Copyright (C) 2017 The Android Open Source Project

//! Current Native members of ZygoteInit.preloadClasses, before preloadResources/fork.
//! This is not a completion claim for the remaining original preload inventory.

fn initialize() -> Result<(), String> {
    // Original config/preloaded-classes order. Calling isLowRamDeviceStatic would
    // initialize extra classes early; only run ActivityManager's own static initializer.
    crate::native_activity_manager_framework_client::initialize();
    // Android 14 shares the font file and locale caches before fork. The system font map
    // still comes from FontManager and is installed by ActivityThread at bind time.
    crate::native_graphics_typeface::preload_system_fonts().map_err(|error| error.to_string())?;
    crate::native_runtime_abi::boot_runtime_abi_facts().map_err(|error| error.to_string())?;
    crate::native_framework_service_manager::initialize();
    // UserHandle.java deliberately creates the fixed eight handles before fork
    // (config/preloaded-classes), rather than first allocating one cache per APP.
    // of(SYSTEM) enters that same original owner through its existing API; the
    // temporary lifetime reference retires here without touching identity hash.
    native_user_handle_sdk::UserHandle::of(0).map_err(|error|error.to_string())?;
    // The compiled Patterns are immutable; consumers create their own Matcher after fork.
    crate::native_patterns::shared().map_err(|error| error.to_string())?;
    crate::native_ro_system_properties::fields().map_err(|error| error.to_string())?;
    Ok(())
}

/// Preloads the current Framework statics with original temporary credentials and restoration.
/// Failure is fatal to the caller's Zygote startup, not a published readiness state.
#[no_mangle]
pub extern "C" fn native_zygote_preload_framework() -> bool {
    let dropped = unsafe { libc::getuid() == 0 && libc::getgid() == 0 };
    if dropped && unsafe { libc::setregid(0, 9999) != 0 || libc::setreuid(0, 9999) != 0 } {
        super::log(6, &format!("Failed to drop root for Framework preload: {}",
            std::io::Error::last_os_error()));
        return false;
    }
    let result = initialize();
    // Original finally restores UID before GID, including on initialization failure.
    if dropped && unsafe { libc::setreuid(0, 0) != 0 || libc::setregid(0, 0) != 0 } {
        super::log(6, &format!("Failed to restore root after Framework preload: {}",
            std::io::Error::last_os_error()));
        return false;
    }
    if let Err(error) = result {
        super::log(6, &format!("Error preloading Framework statics: {error}"));
        return false;
    }
    true
}
