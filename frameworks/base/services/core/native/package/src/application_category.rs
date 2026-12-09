// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageInfoUtils category resolution and the PMS constructor's FallbackCategoryProvider.

use super::PackageSnapshot;
use crate::native_package_state::{manifest::PackageManifest, settings::{CATEGORY_UNDEFINED, PackageSettingRecord}};

impl PackageSnapshot {
    pub(super) fn fallback_application_category(&self, package: &str) -> i32 {
        self.fallback_application_categories.get(package).copied().unwrap_or(CATEGORY_UNDEFINED)
    }

    pub(super) fn application_category(&self, manifest: &PackageManifest,
        setting: &PackageSettingRecord) -> i32 {
        if let Some(category) = manifest.application_category.filter(|&value| value != CATEGORY_UNDEFINED) {
            return category;
        }
        // updateApplicationInfo runs before the category hint from PackageSetting. The name
        // here precedes Computer's resolveExternalPackageName for static library packages.
        let fallback = self.fallback_application_category(&manifest.package_name);
        if fallback == CATEGORY_UNDEFINED { setting.category_override() } else { fallback }
    }
}

#[cfg(target_os = "android")]
pub(super) fn load_fallbacks() -> Result<std::collections::BTreeMap<String, i32>,
    native_framework::native_handler_runtime::CallbackFailure> {
    use native_framework::{native_log_output::{self as log, SYSTEM}, native_system_properties,
        native_system_resources::reference_open_raw_resource,
        native_throwable_sdk::{self as failure, CatchMembership}};
    use std::collections::BTreeMap;

    const TAG: &str = "FallbackCategoryProvider";
    let mut categories = BTreeMap::new();
    if native_system_properties::get_boolean("fw.ignore_fb_categories", false)
        .map_err(native_framework::native_handler_runtime::CallbackFailure::new)? {
        log::debug(SYSTEM, TAG, "Ignoring fallback categories");
        return Ok(categories);
    }

    // Null is the original system Resources reference. Its manager already includes the shared
    // framework-res ApkAssets. The original addAssetPath on this path reuses that APK.
    let stream = unsafe { reference_open_raw_resource(std::ptr::null(), super::resource_ids::FALLBACK_CATEGORIES) }?;
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 4096];
    let read_failure = loop {
        match stream.read(Some(&mut buffer)) {
            Ok(-1) => break None,
            Ok(count) => bytes.extend_from_slice(&buffer[..count as usize]),
            Err(error) => break Some(error),
        }
    };
    stream.close();
    if read_failure.is_some() {
        // A failed readLine leaves only the previously returned complete lines in the map.
        let complete = bytes.iter().rposition(|byte| matches!(byte, b'\r' | b'\n'));
        bytes.truncate(complete.map_or(0, |position| position + 1));
    }
    let decoded = String::from_utf8_lossy(&bytes).replace("\r\n", "\n").replace('\r', "\n");
    for line in decoded.split_terminator('\n') {
        if line.starts_with('#') { continue; }
        if line.is_empty() {
            let message: Vec<u16> = "String index out of range: 0".encode_utf16().collect();
            return Err(failure::string_index_out_of_bounds_message(Some(&message)));
        }
        // Java String.split discards all trailing empty values. A malformed number aborts the
        // load while retaining the already read mappings, just like the original catch.
        let mut columns = line.trim_end_matches(',').split(',');
        let Some(package) = columns.next() else { continue; };
        let Some(value) = columns.next() else { continue; };
        if columns.next().is_some() { continue; }
        match value.parse::<i32>() {
            Ok(category) => { categories.insert(package.to_owned(), category); }
            Err(error) => {
                log::warning_record(SYSTEM, TAG, &format!("Failed to read fallback categories: {error}"));
                return Ok(categories);
            }
        }
    }
    if let Some(error) = read_failure {
        if !failure::has_catch_membership(&error, CatchMembership::IOException) {
            return Err(error);
        }
        log::warning_record(SYSTEM, TAG, &format!("Failed to read fallback categories: {error}"));
    } else {
        log::debug(SYSTEM, TAG, &format!("Found {} fallback categories", categories.len()));
    }
    Ok(categories)
}
