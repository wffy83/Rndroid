// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/SystemConfig.java
// Copyright (C) 2022 The Android Open Source Project

//! Process-local adapter from SystemConfig's singleton to Package/Backup's frozen allowlist edge.
//!
//! This is a separate composition crate so the shared SystemConfig owner does not depend on
//! Package or Backup. Its retained `Arc<SystemConfig>` is the same immutable boot generation used
//! for features, libraries, and permission configuration; there is no reload or stale cache.

use crate::native_package_backup_restore_facts::BackupTransportAllowlistSource;
use crate::native_package_service::backup_projection::PackageBackupComponentName;
#[cfg(target_os = "android")]
use crate::native_system_config::android_system_config;
use crate::native_system_config::SystemConfig;
use std::sync::Arc;

/// Frozen Backup transport allowlist source backed by the process-wide SystemConfig generation.
pub struct SystemConfigBackupTransportAllowlistSource {
    system_config: Arc<SystemConfig>,
}

impl SystemConfigBackupTransportAllowlistSource {
    /// Acquires the ready process singleton. Construction errors propagate and no empty snapshot
    /// is substituted; the OnceCell allocation remains the sole production generation.
    #[cfg(target_os = "android")]
    pub fn from_process_system_config() -> Result<Self, String> {
        android_system_config()
            .map(Self::new)
            .map_err(|error| format!("SystemConfig is not ready for Backup transport: {error}"))
    }

    fn new(system_config: Arc<SystemConfig>) -> Self {
        Self { system_config }
    }
}

impl BackupTransportAllowlistSource for SystemConfigBackupTransportAllowlistSource {
    fn is_backup_transport_allowlisted(
        &self,
        component: &PackageBackupComponentName,
    ) -> Result<bool, String> {
        Ok(self
            .system_config
            .is_backup_transport_allowlisted(&component.package_name, &component.class_name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native_system_config::{IdResolver, SourcePolicy};

    struct Resolver;

    impl IdResolver for Resolver {
        fn uid_for_name(&self, _name: &str) -> i32 {
            -1
        }

        fn gid_for_name(&self, _name: &str) -> i32 {
            -1
        }
    }

    #[test]
    fn adapter_queries_the_retained_owner_snapshot() {
        let mut config = SystemConfig::new(34);
        config
            .parse_document(
                br#"<permissions>
                    <backup-transport-whitelisted-service service="com.example/.Transport"/>
                </permissions>"#
                    .as_slice(),
                SourcePolicy::all(),
                false,
                &Resolver,
                |_| true,
            )
            .unwrap();
        let config = Arc::new(config);
        let source = SystemConfigBackupTransportAllowlistSource::new(Arc::clone(&config));
        let component =
            PackageBackupComponentName::new("com.example", "com.example.Transport").unwrap();
        assert!(source.is_backup_transport_allowlisted(&component).unwrap());
        assert!(Arc::ptr_eq(&source.system_config, &config));
    }
}
