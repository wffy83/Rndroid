// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SettingsProvider-owned adapter for PackageInstaller's install-volume policy input.
//!
//! The adapter retains the exact projection released by the one published SettingsProvider
//! endpoint. Every query re-enters that authority for an atomic value/generation read; no setting
//! value, generation, Binder identity, or readiness state is copied here. PackageInstaller's
//! boolean trait boundary intentionally does not retain the observed generation: the projection
//! validates endpoint currentness and obtains a fresh per-name generation for every read.

use native_package_installer::PackageInstallerInstallVolumeSettingsSource;
use native_settings_provider::NativePackageInstallerInstallVolumeSettingsProjection;

/// PackageInstaller's live view of `Settings.Global.FORCE_ALLOW_ON_EXTERNAL`.
pub struct NativeSettingsProviderPackageInstallerInstallVolumeSource {
    projection: NativePackageInstallerInstallVolumeSettingsProjection,
}

impl NativeSettingsProviderPackageInstallerInstallVolumeSource {
    /// Retains the projection released after the real SettingsProvider endpoint was published.
    pub fn new(projection: NativePackageInstallerInstallVolumeSettingsProjection) -> Self {
        Self { projection }
    }
}

impl PackageInstallerInstallVolumeSettingsSource
    for NativeSettingsProviderPackageInstallerInstallVolumeSource
{
    fn ensure_ready(&self) -> Result<(), String> {
        self.projection.ensure_ready().map_err(|error| {
            format!("PackageInstaller SettingsProvider input is not ready: {error}")
        })
    }

    fn force_allow_on_external(&self) -> Result<bool, String> {
        self.projection
            .force_allow_on_external()
            .map(|snapshot| snapshot.enabled())
            .map_err(|error| {
                format!(
                    "read Settings.Global force_allow_on_external for PackageInstaller: {error}"
                )
            })
    }
}
