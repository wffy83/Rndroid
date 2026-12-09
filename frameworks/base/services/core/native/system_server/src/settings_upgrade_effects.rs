// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-manager call sites used by its real SettingsProvider startup consumer.
use super::{callback, dependency_context, ErrorBuffer, Utf8View};
use native_framework::{native_intent::Intent, native_package_client::NativePackageClient};
use std::ffi::c_void;

pub(super) type IsDeviceUpgrading =
    unsafe extern "C" fn(*mut c_void, *mut u8, *mut ErrorBuffer) -> i32;
pub(super) type PackageReceiver = unsafe extern "C" fn(*mut c_void, u32, Utf8View);
pub(super) type LegacySsaidPackages =
    unsafe extern "C" fn(*mut c_void, i32, *mut c_void, PackageReceiver, *mut ErrorBuffer) -> i32;
pub(super) type ComponentReceiver = unsafe extern "C" fn(*mut c_void, Utf8View, Utf8View);
pub(super) type QueryAccessibilityServices =
    unsafe extern "C" fn(*mut c_void, i32, *mut c_void, ComponentReceiver, *mut ErrorBuffer) -> i32;

// API: M:android.content.pm.PackageManager#isDeviceUpgrading()
pub(super) unsafe extern "C" fn is_device_upgrading(
    raw: *mut c_void,
    output: *mut u8,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        let output =
            unsafe { output.as_mut() }.ok_or_else(|| "null Package upgrade output".to_owned())?;
        let source = &unsafe { dependency_context(raw)? }.sources.packages;
        *output = u8::from(source.is_device_upgrading()?);
        Ok(())
    })
}

fn package_manager() -> Result<NativePackageClient, String> {
    NativePackageClient::connect()
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "Package manager not available".to_owned())
}

// API: M:android.content.pm.PackageManager#getInstalledPackagesAsUser(int,int)
pub(super) unsafe extern "C" fn legacy_ssaid_packages(
    _raw: *mut c_void,
    user: i32,
    output: *mut c_void,
    receive: PackageReceiver,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        const MATCH_UNINSTALLED_PACKAGES: i64 = 0x0000_2000;
        for info in package_manager()?
            .installed_package_infos(MATCH_UNINSTALLED_PACKAGES, user)
            .map_err(|error| error.to_string())?
        {
            let uid = info
                .applicationInfo
                .ok_or_else(|| "Settings upgrade PackageInfo has no ApplicationInfo".to_owned())?
                .uid;
            let uid = u32::try_from(uid).map_err(|error| error.to_string())?;
            unsafe { receive(output, uid, Utf8View::new(&info.packageName)) };
        }
        Ok(())
    })
}

// API: M:android.content.pm.PackageManager#queryIntentServicesAsUser(android.content.Intent,android.content.pm.PackageManager.ResolveInfoFlags,android.os.UserHandle)
pub(super) unsafe extern "C" fn query_accessibility_services(
    _raw: *mut c_void,
    user: i32,
    output: *mut c_void,
    receive: ComponentReceiver,
    error: *mut ErrorBuffer,
) -> i32 {
    callback(error, || {
        const MATCH_DISABLED_COMPONENTS: i64 = 0x0000_0200;
        const MATCH_DIRECT_BOOT_AWARE: i64 = 0x0008_0000;
        const MATCH_DIRECT_BOOT_UNAWARE: i64 = 0x0004_0000;
        let intent = Intent::with_action("android.accessibilityservice.AccessibilityService");
        let flags = MATCH_DISABLED_COMPONENTS | MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE;
        let services = package_manager()?
            .query_intent_services(&intent, None, flags, user)
            .map_err(|error| error.to_string())?;
        for entry in services {
            unsafe {
                receive(
                    output,
                    Utf8View::new(&entry.service.packageName),
                    Utf8View::new(&entry.service.className),
                )
            };
        }
        Ok(())
    })
}
