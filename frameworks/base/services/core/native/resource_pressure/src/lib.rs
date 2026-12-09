// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 com.android.server.ResourcePressureUtil, shared by Watchdog and AMS.
//! File order, partial output on read failure, and the caller's StrictMode policy are retained.

#[cfg(not(native_services_image))]
extern crate self as native_resource_pressure_util;

use native_framework::native_strictmode_runtime::{NativeStrictMode, NativeStrictModeError};
use std::{fs, path::Path};

const TAG: &str = "ResourcePressureUtil";
const PSI_FILES: [&str; 3] = ["/proc/pressure/memory", "/proc/pressure/cpu", "/proc/pressure/io"];

/// AOSP currentPsiState. The caller's policy is restored even if a read fails.
pub fn current_psi_state() -> Result<String, NativeStrictModeError> {
    let _disk_reads = NativeStrictMode::allow_thread_disk_reads()?;

    let mut output = String::new();
    for path in PSI_FILES {
        if !Path::new(path).exists() {
            continue;
        }
        output.push_str("----- Output from ");
        output.push_str(path);
        output.push_str(" -----\n");
        match fs::read(path) {
            Ok(bytes) => {
                output.push_str(&String::from_utf8_lossy(&bytes));
                output.push_str("----- End output from ");
                output.push_str(path);
                output.push_str(" -----\n");
            }
            Err(error) => {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, TAG,
                    &format!(" could not read {path}: {error}"));
            }
        }
    }
    if !output.is_empty() {
        output.push('\n');
    }
    Ok(output)
}
