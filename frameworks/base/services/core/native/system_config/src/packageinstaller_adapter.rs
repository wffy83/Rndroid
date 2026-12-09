// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/SystemConfig.java
// Copyright (C) 2022 The Android Open Source Project

//! Process-local projection of the shared SystemConfig owner into PackageInstaller.
//!
//! The retained `Arc<SystemConfig>` is the same immutable boot generation used by every other
//! system-server consumer. The adapter does not copy the allowlist or introduce readiness state.

use crate::native_package_installer::PackageInstallerSystemConfigEnvironmentSource;
#[cfg(target_os = "android")]
use crate::native_system_config::android_system_config;
use crate::native_system_config::SystemConfig;
use std::sync::Arc;

/// PackageInstaller's staged-installer facts backed by the process-wide SystemConfig generation.
pub struct SystemConfigPackageInstallerEnvironmentSource {
    system_config: Arc<SystemConfig>,
}

impl SystemConfigPackageInstallerEnvironmentSource {
    /// Acquires the one ready process SystemConfig generation.
    ///
    /// Construction failures propagate synchronously; an empty allowlist is never substituted.
    #[cfg(target_os = "android")]
    pub fn from_process_system_config() -> Result<Self, String> {
        android_system_config()
            .map(Self::new)
            .map_err(|error| format!("SystemConfig is not ready for PackageInstaller: {error}"))
    }

    fn new(system_config: Arc<SystemConfig>) -> Self {
        Self { system_config }
    }
}

impl PackageInstallerSystemConfigEnvironmentSource
    for SystemConfigPackageInstallerEnvironmentSource
{
    fn ensure_ready(&self) -> Result<(), String> {
        Ok(())
    }

    fn is_staged_installer_allowed(&self, package_name: &str) -> Result<bool, String> {
        Ok(self.system_config.is_staged_installer_allowed(package_name))
    }
}
