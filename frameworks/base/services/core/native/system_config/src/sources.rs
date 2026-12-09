// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/SystemConfig.java
// Copyright (C) 2022 The Android Open Source Project

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The subset of Android 14 `SystemConfig` partition flags consumed by the Native owners.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SourcePolicy {
    pub(crate) allow_all: bool,
    pub(crate) features: bool,
    pub(crate) libraries: bool,
    pub(crate) permissions: bool,
    pub(crate) app_configs: bool,
    pub(crate) hidden_api_allowlist: bool,
    pub(crate) associations: bool,
    pub(crate) override_app_restrictions: bool,
    pub(crate) privapp_permissions: bool,
    pub(crate) oem_permissions: bool,
}

impl SourcePolicy {
    pub(crate) const ALL: Self = Self {
        allow_all: true,
        features: true,
        libraries: true,
        permissions: true,
        app_configs: true,
        hidden_api_allowlist: true,
        associations: true,
        override_app_restrictions: true,
        privapp_permissions: true,
        oem_permissions: true,
    };

    /// Android's unrestricted system/system_ext policy.
    pub const fn all() -> Self {
        Self::ALL
    }

    pub(crate) const fn selected(
        features: bool,
        libraries: bool,
        permissions: bool,
        app_configs: bool,
        associations: bool,
        override_app_restrictions: bool,
    ) -> Self {
        Self {
            allow_all: false,
            features,
            libraries,
            permissions,
            app_configs,
            hidden_api_allowlist: false,
            associations,
            override_app_restrictions,
            privapp_permissions: false,
            oem_permissions: false,
        }
    }

    const fn with_permission_allowlists(mut self, privapp: bool, oem: bool) -> Self {
        self.privapp_permissions = privapp;
        self.oem_permissions = oem;
        self
    }

    /// Whether top-level global GIDs are accepted from this source.
    pub fn allows_global_gids(self) -> bool {
        self.allow_all
    }

    /// Whether feature declarations are accepted from this source.
    pub fn allows_features(self) -> bool {
        self.features
    }

    /// Whether built-in library declarations are accepted from this source.
    pub fn allows_libraries(self) -> bool {
        self.libraries
    }

    /// Whether permission, assignment, and split declarations are accepted from this source.
    pub fn allows_permissions(self) -> bool {
        self.permissions
    }

    /// Whether application configuration declarations are accepted from this source.
    pub fn allows_app_configs(self) -> bool {
        self.app_configs
    }

    /// Whether package association restrictions are accepted from this source.
    pub fn allows_associations(self) -> bool {
        self.associations
    }
}

/// Partition identity used only for SystemConfig's isolated permission allowlist maps.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum ConfigPartition {
    System,
    Vendor,
    Product,
    SystemExt,
    Oem,
    Apex(String),
}

/// One directory in `SystemConfig.readAllPermissions()` order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfigSource {
    path: PathBuf,
    policy: SourcePolicy,
    partition: ConfigPartition,
}

impl ConfigSource {
    /// Creates an explicit source, primarily for owner conformance tests.
    pub fn new(path: impl Into<PathBuf>, policy: SourcePolicy) -> Self {
        Self {
            path: path.into(),
            policy,
            partition: ConfigPartition::System,
        }
    }

    fn for_partition(
        path: impl Into<PathBuf>,
        policy: SourcePolicy,
        partition: ConfigPartition,
    ) -> Self {
        Self {
            path: path.into(),
            policy,
            partition,
        }
    }

    /// Directory path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Partition allow policy.
    pub fn policy(&self) -> SourcePolicy {
        self.policy
    }

    pub(crate) fn partition(&self) -> &ConfigPartition {
        &self.partition
    }
}

/// Partition roots used by Android's `Environment` helpers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PartitionRoots {
    pub system: PathBuf,
    pub vendor: PathBuf,
    pub odm: PathBuf,
    pub oem: PathBuf,
    pub product: PathBuf,
    pub system_ext: PathBuf,
    pub apex: PathBuf,
}

impl Default for PartitionRoots {
    fn default() -> Self {
        Self {
            system: PathBuf::from("/system"),
            vendor: PathBuf::from("/vendor"),
            odm: PathBuf::from("/odm"),
            oem: PathBuf::from("/oem"),
            product: PathBuf::from("/product"),
            system_ext: PathBuf::from("/system_ext"),
            apex: PathBuf::from("/apex"),
        }
    }
}

/// Inputs that select Android 14 partition compatibility branches.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceEnvironment {
    pub device_initial_sdk: i32,
    pub vendor_sku: String,
    pub hardware_sku: String,
    pub system_process: bool,
}

/// Builds the non-APEX portion of `SystemConfig.readAllPermissions()` in exact call order.
pub fn partition_sources(
    roots: &PartitionRoots,
    environment: &SourceEnvironment,
) -> Vec<ConfigSource> {
    let vendor_legacy_app_configs = environment.device_initial_sdk <= 27;
    let vendor_policy = SourcePolicy::selected(
        true,
        true,
        vendor_legacy_app_configs,
        vendor_legacy_app_configs,
        true,
        false,
    )
    .with_permission_allowlists(true, false);
    let product_policy = if environment.device_initial_sdk <= 30 {
        SourcePolicy::ALL
    } else {
        let mut policy = SourcePolicy::selected(true, true, true, true, true, true)
            .with_permission_allowlists(true, false);
        policy.hidden_api_allowlist = true;
        policy
    };
    let oem_policy = SourcePolicy::selected(true, false, false, false, true, false)
        .with_permission_allowlists(false, true);
    let mut sources = Vec::new();

    append_pair(
        &mut sources,
        &roots.system,
        SourcePolicy::ALL,
        ConfigPartition::System,
    );
    append_pair(
        &mut sources,
        &roots.vendor,
        vendor_policy,
        ConfigPartition::Vendor,
    );
    if !environment.vendor_sku.is_empty() {
        let sku = format!("sku_{}", environment.vendor_sku);
        append_sku_pair(
            &mut sources,
            &roots.vendor,
            &sku,
            vendor_policy,
            ConfigPartition::Vendor,
        );
    }
    append_pair(
        &mut sources,
        &roots.odm,
        vendor_policy,
        ConfigPartition::Vendor,
    );
    if !environment.hardware_sku.is_empty() {
        let sku = format!("sku_{}", environment.hardware_sku);
        append_sku_pair(
            &mut sources,
            &roots.odm,
            &sku,
            vendor_policy,
            ConfigPartition::Vendor,
        );
    }
    append_pair(&mut sources, &roots.oem, oem_policy, ConfigPartition::Oem);
    append_pair(
        &mut sources,
        &roots.product,
        product_policy,
        ConfigPartition::Product,
    );
    append_pair(
        &mut sources,
        &roots.system_ext,
        SourcePolicy::ALL,
        ConfigPartition::SystemExt,
    );
    sources
}

/// Appends active APEX permission directories in the order returned by `/apex`, as AOSP does.
pub fn append_active_apex_sources(
    sources: &mut Vec<ConfigSource>,
    apex_root: &Path,
    system_process: bool,
) -> Result<(), io::Error> {
    if !system_process {
        return Ok(());
    }
    let entries = match fs::read_dir(apex_root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let apex_policy = SourcePolicy::selected(true, true, false, false, false, false)
        .with_permission_allowlists(true, false);
    for entry in entries {
        let path = entry?.path();
        if path.is_file() || path.to_string_lossy().contains('@') {
            continue;
        }
        let Some(module_name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        sources.push(ConfigSource::for_partition(
            path.join("etc/permissions"),
            apex_policy,
            ConfigPartition::Apex(module_name.to_owned()),
        ));
    }
    Ok(())
}

fn append_pair(
    sources: &mut Vec<ConfigSource>,
    root: &Path,
    policy: SourcePolicy,
    partition: ConfigPartition,
) {
    sources.push(ConfigSource::for_partition(
        root.join("etc/sysconfig"),
        policy,
        partition.clone(),
    ));
    sources.push(ConfigSource::for_partition(
        root.join("etc/permissions"),
        policy,
        partition,
    ));
}

fn append_sku_pair(
    sources: &mut Vec<ConfigSource>,
    root: &Path,
    sku: &str,
    policy: SourcePolicy,
    partition: ConfigPartition,
) {
    sources.push(ConfigSource::for_partition(
        root.join("etc/sysconfig").join(sku),
        policy,
        partition.clone(),
    ));
    sources.push(ConfigSource::for_partition(
        root.join("etc/permissions").join(sku),
        policy,
        partition,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots() -> PartitionRoots {
        PartitionRoots {
            system: PathBuf::from("/s"),
            vendor: PathBuf::from("/v"),
            odm: PathBuf::from("/d"),
            oem: PathBuf::from("/o"),
            product: PathBuf::from("/p"),
            system_ext: PathBuf::from("/e"),
            apex: PathBuf::from("/a"),
        }
    }

    #[test]
    fn preserves_partition_sku_order_and_android_14_permission_policy() {
        let sources = partition_sources(
            &roots(),
            &SourceEnvironment {
                device_initial_sdk: 34,
                vendor_sku: "vendor".to_owned(),
                hardware_sku: "hardware".to_owned(),
                system_process: true,
            },
        );
        let paths = sources
            .iter()
            .map(|source| source.path().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            &paths[..4],
            [
                "/s/etc/sysconfig",
                "/s/etc/permissions",
                "/v/etc/sysconfig",
                "/v/etc/permissions",
            ]
        );
        assert_eq!(paths[4], "/v/etc/sysconfig/sku_vendor");
        assert_eq!(paths[8], "/d/etc/sysconfig/sku_hardware");
        assert!(sources[0].policy().allows_global_gids());
        assert!(!sources[2].policy().allows_permissions());
        assert!(!sources[10].policy().allows_libraries());
        assert!(sources[12].policy().allows_permissions());
        assert!(sources[14].policy().allows_global_gids());
    }

    #[test]
    fn legacy_vendor_and_odm_accept_permissions() {
        let sources = partition_sources(
            &roots(),
            &SourceEnvironment {
                device_initial_sdk: 27,
                vendor_sku: String::new(),
                hardware_sku: String::new(),
                system_process: true,
            },
        );
        assert!(sources[2].policy().allows_permissions());
        assert!(sources[4].policy().allows_permissions());
        assert!(!sources[6].policy().allows_permissions());
    }

    #[test]
    fn legacy_product_uses_allow_all_including_global_gids() {
        let sources = partition_sources(
            &roots(),
            &SourceEnvironment {
                device_initial_sdk: 30,
                vendor_sku: String::new(),
                hardware_sku: String::new(),
                system_process: true,
            },
        );
        assert!(sources[8].policy().allows_global_gids());
    }
}
