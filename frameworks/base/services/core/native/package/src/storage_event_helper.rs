// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/StorageEventHelper.java
// Copyright (C) 2021 The Android Open Source Project

//! Package's StorageEventHelper reached listener branches. Storage owns registration/dispatch;
//! Package owns these decisions. Mount/eject/forget mutations remain explicitly unclosed.

use native_framework::native_storage_listener_client::{StorageEventListener, StorageVolumeEvent};
use std::path::{Path, PathBuf};

pub(super) struct PackageStorageEventHelper;

impl PackageStorageEventHelper {
    /// Original reconcileApps selection. Snapshot paths are captured before the directory scan;
    /// String.startsWith intentionally is not Rust Path's component-prefix comparison.
    pub(super) fn orphaned_code_paths(
        directory: &Path,
        code_paths: &[String],
        is_stage_name: fn(&str) -> bool,
    ) -> Result<Vec<PathBuf>, String> {
        // FileUtils.listFilesOrEmpty returns an empty array if File.listFiles fails.
        let entries = match std::fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(_) => return Ok(Vec::new()),
        };
        let mut files = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => files.push(entry.path()),
                Err(_) => return Ok(Vec::new()),
            }
        }
        let mut orphaned = Vec::new();
        for path in files {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| "Package code directory name is not UTF-8".to_owned())?;
            if !(name.ends_with(".apk") || path.is_dir()) || is_stage_name(name) {
                continue;
            }
            let absolute_path = path
                .to_str()
                .ok_or_else(|| "Package code path is not UTF-8".to_owned())?;
            if !code_paths
                .iter()
                .any(|code_path| code_path.starts_with(absolute_path))
            {
                orphaned.push(path);
            }
        }
        Ok(orphaned)
    }
}

impl StorageEventListener for PackageStorageEventHelper {
    fn on_volume_state_changed(&self, volume: Option<StorageVolumeEvent>) -> Result<(), String> {
        let volume = volume
            .ok_or_else(|| "Package StorageEventHelper received null VolumeInfo".to_owned())?;
        if volume.volume_type != 1 {
            return Ok(());
        }
        match volume.state {
            2 => Err("Package StorageEventHelper reached private-volume mount before User reconciliation, app reconciliation, PackageInstaller and loadPrivatePackages are closed".to_owned()),
            5 => Err("Package StorageEventHelper reached private-volume eject before unloadPrivatePackages is closed".to_owned()),
            _ => Ok(()),
        }
    }

    fn on_volume_forgotten(&self, fs_uuid: Option<String>) -> Result<(), String> {
        if fs_uuid.as_deref().map_or(true, str::is_empty) {
            log::error!("Forgetting internal storage is probably a mistake; ignoring");
            return Ok(());
        }
        Err("Package StorageEventHelper reached volume forgetting before Package deletion, AttributeCache and Settings persistence are closed".to_owned())
    }
}
