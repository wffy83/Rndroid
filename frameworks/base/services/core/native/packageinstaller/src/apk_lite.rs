// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageInstaller-owned APK-lite package-name parsing for sealed session stages.

use binder::ParcelFileDescriptor;
use std::ffi::{c_char, CStr};
use std::os::fd::AsRawFd;

const PACKAGE_BUFFER_SIZE: usize = 512;
const ERROR_BUFFER_SIZE: usize = 512;
const REMOVE_MARKER_EXTENSION: &str = ".removed";
const APP_METADATA_FILE_NAME: &str = "app.metadata";

extern "C" {
    fn native_package_installer_apk_lite_package_name(
        fd: i32,
        package_buffer: *mut c_char,
        package_buffer_size: usize,
        error_buffer: *mut c_char,
        error_buffer_size: usize,
    ) -> i32;
}

pub(crate) fn package_name(apk: &ParcelFileDescriptor) -> Result<String, String> {
    let mut package = [0 as c_char; PACKAGE_BUFFER_SIZE];
    let mut error = [0 as c_char; ERROR_BUFFER_SIZE];
    // The bridge borrows the descriptor and opens the ZIP without taking ownership.
    let status = unsafe {
        native_package_installer_apk_lite_package_name(
            apk.as_raw_fd(),
            package.as_mut_ptr(),
            package.len(),
            error.as_mut_ptr(),
            error.len(),
        )
    };
    if status != 0 {
        let detail = unsafe { CStr::from_ptr(error.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        return Err(if detail.is_empty() {
            "APK-lite package-name parsing failed".to_owned()
        } else {
            detail
        });
    }
    let package = unsafe { CStr::from_ptr(package.as_ptr()) }
        .to_str()
        .map_err(|_| "staged APK package name is not UTF-8".to_owned())?
        .to_owned();
    validate_package_name(&package)?;
    Ok(package)
}

/// Mirrors `PackageInstallerSession.sAddedApkFilter`.
///
/// API 34 deliberately accepts an arbitrary regular staging-file name here.  The full
/// descriptor-bound APK/APEX validation later derives and applies the canonical split file
/// name; requiring an `.apk` or `.apex` suffix before that point rejects valid installer input.
pub(crate) fn is_added_apk_candidate(name: &str) -> bool {
    !is_removed_split_marker(name)
        && !is_app_metadata_sidecar(name)
        && !name.ends_with(".dm")
        && !name.ends_with(".fsv_sig")
        && !name.ends_with(".digests")
        && !name.ends_with(".signature")
}

/// Mirrors `PackageInstallerSession.sRemovedFilter` for one regular stage entry.
pub(crate) fn is_removed_split_marker(name: &str) -> bool {
    name.ends_with(REMOVE_MARKER_EXTENSION)
}

/// Mirrors the exact-file check in `PackageInstallerSession.getStagedAppMetadataFile()`.
pub(crate) fn is_staged_app_metadata(name: &str) -> bool {
    name == APP_METADATA_FILE_NAME
}

/// Mirrors `PackageInstallerSession.isAppMetadata(String)` for `sAddedApkFilter`.
fn is_app_metadata_sidecar(name: &str) -> bool {
    name.ends_with(APP_METADATA_FILE_NAME)
}

fn validate_package_name(package: &str) -> Result<(), String> {
    // ApkLiteParseUtils.parsePackageSplitNames delegates to
    // FrameworkParsingPackageUtils.validateName(name, true, true), except for `android`.
    if package.is_empty() || package.len() > 223 {
        return Err(format!("staged APK has invalid package name {package:?}"));
    }
    if package == "android" {
        return Ok(());
    }
    let mut segments = package.split('.');
    let Some(first) = segments.next() else {
        return Err(format!("staged APK has invalid package name {package:?}"));
    };
    if !valid_package_segment(first)
        || !segments.all(valid_package_segment)
        || !package.contains('.')
    {
        return Err(format!("staged APK has invalid package name {package:?}"));
    }
    Ok(())
}

fn valid_package_segment(segment: &str) -> bool {
    let mut bytes = segment.bytes();
    matches!(bytes.next(), Some(byte) if byte.is_ascii_alphabetic())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}
