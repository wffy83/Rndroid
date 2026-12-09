// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Environment.java
// Copyright (C) 2007 The Android Open Source Project

//! Paths derived from Environment's original process-owned File values.
use super::{Failure, data_path, partition_path};
use native_file_path_client::{FilePath, PathError};
use native_utf16::EncodeUtf16 as _;
use std::{os::unix::ffi::OsStringExt, path::PathBuf};

extern "C" {
    fn native_platform_string_encode(input: *const u16, length: usize, output: *mut std::ffi::c_char) -> usize;
}

/// Environment.getLegacyExternalStorageDirectory's call-time process environment input.
/// The caller constructs the original File; absent EXTERNAL_STORAGE is a null pathname/NPE,
/// never an implicit `/sdcard`, and this getter adds no process-shared root cache.
pub fn legacy_external_storage_directory() -> Result<Option<String>, String> {
    match std::env::var("EXTERNAL_STORAGE") {
        Ok(path) => Ok(Some(path)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) =>
            Err("EXTERNAL_STORAGE is not representable as an Android String".to_owned()),
    }
}
/// Existing Environment partition getters, not a second consumer-local getenv snapshot.
#[derive(Clone, Copy)]
#[repr(u32)]
pub enum Partition {
    /// ANDROID_ROOT, /system by default.
    Root = 0,
    /// VENDOR_ROOT, /vendor by default.
    Vendor = 1,
    /// ODM_ROOT, /odm by default.
    Odm = 2,
    /// PRODUCT_ROOT, /product by default.
    Product = 3,
    /// SYSTEM_EXT_ROOT, /system_ext by default.
    SystemExt = 4,
    /// OEM_ROOT, /oem by default.
    Oem = 5,
}
/// Existing PathBuf consumers use the same original platform String encoding.
pub fn partition_platform_path(partition: Partition) -> Result<PathBuf, Failure> { Ok(platform_units(partition_path(partition)?)) }
/// Original filesystem encoding, without a second getenv/cache in the consumer.
pub fn data_platform_path() -> Result<PathBuf, Failure> { Ok(platform_units(data_path()?)) }
fn platform_units(units: &[u16]) -> PathBuf {
    let mut bytes = vec![0u8; units.len().checked_mul(3).and_then(|n| n.checked_add(1)).expect("platform path capacity")];
    let count = unsafe { native_platform_string_encode(units.as_ptr(), units.len(), bytes.as_mut_ptr().cast()) };
    bytes.truncate(count);
    PathBuf::from(std::ffi::OsString::from_vec(bytes))
}
/// Failure constructing Environment.getUserConfigDirectory, retaining the original cause.
#[derive(Debug)]
pub enum DirectoryError {
    /// Shared Environment root initialization failed.
    Environment(Failure),
    /// Original File pathname allocation failed.
    Path(PathError),
}
impl std::fmt::Display for DirectoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Environment(e) => e.fmt(f), Self::Path(e) => e.fmt(f) }
    }
}
impl std::error::Error for DirectoryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(match self { Self::Environment(e) => e, Self::Path(e) => e })
    }
}
/// Environment.getDataSystemDirectory's File(parent, child), with original platform encoding.
pub fn data_system_platform_path() -> Result<PathBuf, DirectoryError> {
    Ok(platform_units(data_system_directory()?.as_utf16()))
}
/// Original getDataSystemDirectory File value, without a lossy platform round trip.
pub fn data_system_directory() -> Result<FilePath, DirectoryError> {
    let root = data_path().map_err(DirectoryError::Environment)?;
    let parent = FilePath::new(Some(root)).map_err(DirectoryError::Path)?;
    parent.child(Some(&"system".to_utf16_vec()))
        .map_err(DirectoryError::Path)
}
/// Original getUserSystemDirectory: getDataSystemDirectory, then the same two
/// File(parent, child) constructors. This is a pathname query, not mkdir/stat.
pub fn user_system_directory(user_id: i32) -> Result<FilePath, DirectoryError> {
    let root = data_system_directory()?;
    let users = root.child(Some(&"users".to_utf16_vec()))
        .map_err(DirectoryError::Path)?;
    users.child(Some(&user_id.to_string().to_utf16_vec()))
        .map_err(DirectoryError::Path)
}
/// Original Environment.getDataMiscDirectory, over the same process data root.
pub fn data_misc_directory() -> Result<FilePath, DirectoryError> {
    let root = data_path().map_err(DirectoryError::Environment)?;
    let parent = FilePath::new(Some(root)).map_err(DirectoryError::Path)?;
    parent.child(Some(&"misc".to_utf16_vec()))
        .map_err(DirectoryError::Path)
}
/// Environment.java getUserConfigDirectory: three nested File(parent, child) calls, no I/O.
pub fn user_config_directory(user_id: i32) -> Result<FilePath, DirectoryError> {
    let root = data_path().map_err(DirectoryError::Environment)?;
    let mut file = FilePath::new(Some(root)).map_err(DirectoryError::Path)?;
    for child in ["misc".to_owned(), "user".to_owned(), user_id.to_string()] {
        file = file.child(Some(&child.to_utf16_vec()))
            .map_err(DirectoryError::Path)?;
    }
    Ok(file)
}
