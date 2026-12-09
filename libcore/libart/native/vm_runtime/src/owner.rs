// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! VMRuntime's original synchronized target SDK metadata. No VM execution state.
#[cfg(native_framework_libcore)]
use crate::native_monitor_client::Monitor;
#[cfg(not(native_framework_libcore))]
use native_monitor_client::Monitor;
use once_cell::sync::Lazy;
use std::sync::atomic::{AtomicI32, Ordering};

static MONITOR: Lazy<Monitor> = Lazy::new(Monitor::new);
// VMRuntime.SDK_VERSION_CUR_DEVELOPMENT, not the installed platform API level.
static TARGET_SDK: AtomicI32 = AtomicI32::new(10000);

/// Original Java field value; do not read back libc's normalized mirror.
pub fn target_sdk_version() -> i32 {
    let _guard = MONITOR.enter();
    TARGET_SDK.load(Ordering::Relaxed)
}

/// Preserve synchronized Java assignment before the original Native libc notification.
pub fn set_target_sdk_version(value: i32) {
    let _guard = MONITOR.enter();
    TARGET_SDK.store(value, Ordering::Relaxed);
    // ART's separate execution-engine field is no longer needed. The Android linker/libc
    // compatibility side effect remains, with the original <=0 -> SdkVersion::kUnset map.
    #[cfg(target_os = "android")]
    unsafe {
        extern "C" { fn android_set_application_target_sdk_version(value: u32); }
        android_set_application_target_sdk_version(if value <= 0 { 0 } else { value as u32 });
    }
}

/// Legacy reference provider's target-SDK read.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub extern "C" fn native_vm_runtime_get_target_sdk() -> i32 {
    target_sdk_version()
}

/// Legacy reference provider's target-SDK assignment.
#[cfg(not(native_framework_libcore))]
#[no_mangle]
pub extern "C" fn native_vm_runtime_set_target_sdk(value: i32) {
    set_target_sdk_version(value);
}
