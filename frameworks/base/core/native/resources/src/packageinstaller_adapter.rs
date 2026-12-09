// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! Resources-owned adapter for PackageInstaller's install-volume policy input.
//!
//! The caller supplies the exact `Arc<FrameworkResources>` released by Package's unpublished
//! owner. This adapter retains that Arc only; every query delegates to the resource generation's
//! live stale/idmap check, so it cannot cache, reload, or substitute an RRO-derived boolean.

use native_framework_resources::FrameworkResources;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use native_package_installer::PackageInstallerInstallVolumeResourcesSource;
use std::sync::Arc;

/// PackageInstaller's live view of `config_allow3rdPartyAppOnInternal`.
///
/// This contains the same immutable native asset graph that Package already loaded. It owns no
/// AssetManager reload, idmap selection, Package snapshot, or policy result cache.
pub struct NativeFrameworkResourcesPackageInstallerInstallVolumeSource {
    resources: Arc<FrameworkResources>,
}

impl NativeFrameworkResourcesPackageInstallerInstallVolumeSource {
    /// Retains Package's exact released framework/idmap generation.
    pub fn new(resources: Arc<FrameworkResources>) -> Self {
        Self { resources }
    }

    /// Resolves the placement-policy boolean from the retained, still-live resource generation.
    ///
    /// `FrameworkResources` performs the AssetManager/idmap currentness check on each call. Its
    /// stale, bridge, and resource errors remain failures rather than becoming a default value.
    pub fn allow_3rd_party_on_internal(&self) -> Result<bool, String> {
        self.resources
            .allow_3rd_party_app_on_internal()
            .map_err(|error| {
                format!(
                    "read framework config_allow3rdPartyAppOnInternal for PackageInstaller: {error}"
                )
            })
    }
}

impl PackageInstallerInstallVolumeResourcesSource
    for NativeFrameworkResourcesPackageInstallerInstallVolumeSource
{
    fn ensure_ready(&self) -> Result<(), String> {
        // Probe through the same live method rather than treating construction or the retained Arc
        // as readiness. This preserves stale AssetManager/idmap failure semantics.
        self.allow_3rd_party_on_internal().map(|_| ())
    }

    fn allow_3rd_party_on_internal(&self) -> Result<bool, String> {
        NativeFrameworkResourcesPackageInstallerInstallVolumeSource::allow_3rd_party_on_internal(
            self,
        )
    }
}
