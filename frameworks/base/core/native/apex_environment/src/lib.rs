// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/ApexEnvironment.java
// Copyright (C) 2020 The Android Open Source Project

//! android.content.ApexEnvironment's reached non-user DE path. No APEX installation query,
//! environment cache, directory creation or storage authority belongs to this value object.
#[cfg(native_framework_libcore)]
use crate::native_environment_root;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(target_os = "android")]
mod sdk;
use native_environment_root::{data_misc_directory, DirectoryError};
use native_file_path_client::FilePath;

/// Original per-call module-name field, not a singleton or a validated APEX inventory entry.
pub struct ApexEnvironment { module: Vec<u16> }
impl ApexEnvironment {
    /// Reached getApexEnvironment(non-null String). Rust's slice excludes a null argument;
    /// empty/relative/arbitrary UTF-16 names remain accepted, as in the original body.
    pub fn new(module: &[u16]) -> Self { Self { module: module.to_vec() } }

    /// Environment.buildPath(getDataMiscDirectory(), "apexdata", mApexModuleName).
    /// File's original resolver/normalizer decides path semantics; no native PathBuf shortcut.
    pub fn device_protected_data_dir(&self) -> Result<FilePath, DirectoryError> {
        data_misc_directory()?
            .child(Some(&"apexdata".to_utf16_vec()))
            .and_then(|parent| parent.child(Some(&self.module)))
            .map_err(DirectoryError::Path)
    }
}
