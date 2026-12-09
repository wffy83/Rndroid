// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Existing Package boot property consumers, separated from core OverlayConfig.

use std::fmt;
use std::fmt::Write as _;
// Keep this list mechanically aligned with PackagePartitions.getFingerprint(). `digestOf`
// sorts the names before hashing, so do the same below instead of relying on this declaration's
// order.
const PACKAGE_PARTITION_FINGERPRINT_PROPERTIES: [&str; 7] = [
    "ro.system.build.fingerprint",
    "ro.vendor.build.fingerprint",
    "ro.odm.build.fingerprint",
    "ro.oem.build.fingerprint",
    "ro.product.build.fingerprint",
    "ro.system_ext.build.fingerprint",
    "ro.build.fingerprint",
];

/// Failure reading Package boot facts.
#[derive(Debug)]
pub struct PackageBootFactsError(String);
impl fmt::Display for PackageBootFactsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for PackageBootFactsError {}
/// Returns the exact `PackagePartitions.FINGERPRINT` value for the mounted product.
///
/// PackageManager persists this digest in the internal-volume `<version>` record. The Native
/// restore path uses it to refuse publication across an OTA until the full Package reconciliation
/// transaction (including AppData, Permission, and SELinux facts) exists; it never treats a
/// changed image as an existing snapshot.
pub fn current_package_partitions_fingerprint() -> Result<String, PackageBootFactsError> {
    let mut properties = PACKAGE_PARTITION_FINGERPRINT_PROPERTIES;
    properties.sort_unstable();

    let mut input = Vec::new();
    for property in properties {
        input.extend_from_slice(property.as_bytes());
        input.push(b'=');
        input.extend_from_slice(android_property(property)?.as_bytes());
        input.push(b'\n');
    }

    let digest = openssl::sha::sha1(&input);
    let mut fingerprint = String::with_capacity(digest.len() * 2);
    for byte in digest {
        write!(&mut fingerprint, "{byte:02x}")
            .expect("writing hexadecimal bytes into String cannot fail");
    }
    Ok(fingerprint)
}

/// Returns `Build.FINGERPRINT` from bionic's immutable property area.
pub fn current_build_fingerprint() -> Result<String, PackageBootFactsError> {
    android_property("ro.build.fingerprint")
}

/// Mirrors `StorageManager.isFileEncrypted()` for Package's early AppData boot phase.
pub fn is_file_encrypted() -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
    native_framework::native_storage_manager::is_file_encrypted()
}

/// Mirrors the test-only `persist.pm.mock-upgrade` branch in
/// `PackageManagerService.isDeviceUpgrading()`.
///
/// This property is intentionally read at the Role migration decision rather than copied into a
/// boot snapshot: Android's `SystemProperties.getBoolean()` observes the current property on
/// every call.  Invalid spellings retain the Java default (`false`).
pub fn current_mock_package_upgrade() -> Result<bool, PackageBootFactsError> {
    let value = android_property("persist.pm.mock-upgrade")?;
    Ok(matches!(
        value.to_ascii_lowercase().as_str(),
        "1" | "y" | "yes" | "true" | "on"
    ))
}

fn android_property(name: &str) -> Result<String, PackageBootFactsError> {
    // SystemProperties' callback reader supports long read-only build fingerprints. The
    // legacy PROP_VALUE_MAX buffer returns bionic's diagnostic placeholder for these values.
    native_framework::native_system_properties::get(name).map_err(|failure| error(failure.to_string()))
}

fn error(message: impl Into<String>) -> PackageBootFactsError {
    PackageBootFactsError(message.into())
}
