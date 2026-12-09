// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/Environment.java
//   Copyright (C) 2007 The Android Open Source Project

//! API-34 `android.os.Environment` facts used by `UserDataPreparer`.
//!
//! StorageManager/vold owns mounted-volume state and storage preparation, installd owns app-data
//! creation, and User owns lifecycle sequencing. This module is only the process Environment and
//! filesystem authority: it resolves the five directories scanned by `reconcileUsers`, enforces
//! the `user.serial` inode attribute, and mirrors the ignored-return deletion behavior of
//! `FileUtils` used while destroying internal user data.

#[cfg(native_framework_libcore)]
use crate::native_environment_root;
use std::ffi::CString;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::ptr;
use std::sync::Arc;
use once_cell::sync::OnceCell;

// Environment.getDataDirectory(String) uses this mount root directly for non-null UUIDs; its
// separately configurable getExpandDirectory() is not on UserDataPreparer's call path.
const ADOPTED_PRIVATE_DATA_ROOT: &str = "/mnt/expand";
const XATTR_SERIAL: &[u8] = b"user.serial\0";

/// The five directory roots scanned by API-34 `UserDataPreparer.reconcileUsers`, in scan order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserStorageDirectoryRoots {
    data_user_de: PathBuf,
    data_user_ce: PathBuf,
    data_system_de: PathBuf,
    data_system_ce: PathBuf,
    data_misc_ce: PathBuf,
}

impl UserStorageDirectoryRoots {
    /// Device-encrypted application-user root for the selected private volume.
    pub fn data_user_de(&self) -> &Path {
        &self.data_user_de
    }

    /// Credential-encrypted application-user root for the selected private volume.
    pub fn data_user_ce(&self) -> &Path {
        &self.data_user_ce
    }

    /// Internal device-encrypted system-user root.
    pub fn data_system_de(&self) -> &Path {
        &self.data_system_de
    }

    /// Internal credential-encrypted system-user root.
    pub fn data_system_ce(&self) -> &Path {
        &self.data_system_ce
    }

    /// Internal credential-encrypted miscellaneous-user root.
    pub fn data_misc_ce(&self) -> &Path {
        &self.data_misc_ce
    }

    fn in_scan_order(&self) -> [&Path; 5] {
        [
            &self.data_user_de,
            &self.data_user_ce,
            &self.data_system_de,
            &self.data_system_ce,
            &self.data_misc_ce,
        ]
    }
}

/// One filesystem entry returned from the five `reconcileUsers` directory scans.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserStorageDirectoryEntry {
    /// Full entry path, including the prospective decimal Android user ID.
    pub path: PathBuf,
    /// `File.isDirectory()` result. Symlinks are followed, matching Java `File`.
    pub is_directory: bool,
}

/// Process-static Environment roots and UserDataPreparer filesystem operations.
///
/// Construction mirrors `Environment`'s static initialization: each root is read once from the
/// process environment, using the same AOSP default when the variable is absent. This value is
/// immutable facts, not a mounted-volume registry or readiness cache.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AndroidUserStorageEnvironment {
    data_root: PathBuf,
    system_roots: Arc<[PathBuf; 6]>,
}

impl AndroidUserStorageEnvironment {
    /// Environment.getRootDirectory(), captured with the other process-static roots.
    pub fn root_directory(&self) -> &Path { &self.system_roots[0] }
    /// Environment.getVendorDirectory().
    pub fn vendor_directory(&self) -> &Path { &self.system_roots[1] }
    /// Environment.getOdmDirectory().
    pub fn odm_directory(&self) -> &Path { &self.system_roots[2] }
    /// Environment.getProductDirectory().
    pub fn product_directory(&self) -> &Path { &self.system_roots[3] }
    /// Environment.getSystemExtDirectory().
    pub fn system_ext_directory(&self) -> &Path { &self.system_roots[4] }
    /// Environment.getOemDirectory(); the consumer decides whether this partition is relevant.
    pub fn oem_directory(&self) -> &Path { &self.system_roots[5] }

    /// `Environment.getDataDirectory()`, without StorageManager readiness or filesystem I/O.
    pub fn data_directory(&self) -> &Path {
        &self.data_root
    }

    /// `Environment.getDataSystemDirectory`, without checking or preparing the directory.
    pub fn data_system_directory(&self) -> PathBuf {
        self.data_root.join("system")
    }

    /// `Environment.getDataAppDirectory`, without querying mounted-volume readiness.
    pub fn data_app_directory(&self, volume_uuid: Option<&str>) -> Result<PathBuf, String> {
        Ok(self.volume_data_root(volume_uuid)?.join("app"))
    }

    /// `Environment.getDataUserCePackageDirectory` for Package's ApplicationInfo projection.
    pub fn data_user_ce_package_directory(
        &self, volume_uuid: Option<&str>, user_id: u32, package_name: &str,
    ) -> Result<PathBuf, String> {
        Ok(self.volume_data_root(volume_uuid)?.join("user")
            .join(user_id.to_string()).join(package_name))
    }

    /// `Environment.getDataUserDePackageDirectory`; this is not Storage/vold readiness.
    pub fn data_user_de_package_directory(
        &self, volume_uuid: Option<&str>, user_id: u32, package_name: &str,
    ) -> Result<PathBuf, String> {
        Ok(self.volume_data_root(volume_uuid)?.join("user_de")
            .join(user_id.to_string()).join(package_name))
    }

    /// Captures API-34's process `ANDROID_DATA` root.
    pub fn from_process_environment() -> Result<Self, String> {
        static ENVIRONMENT: OnceCell<Result<AndroidUserStorageEnvironment, String>> = OnceCell::new();
        ENVIRONMENT.get_or_init(|| {
            use native_environment_root::{partition_platform_path, Partition};
            let directory = |partition| partition_platform_path(partition).map_err(|error| error.to_string());
            Ok(Self {
                data_root: native_environment_root::data_platform_path().map_err(|error| error.to_string())?,
                system_roots: Arc::new([
                    directory(Partition::Root)?, directory(Partition::Vendor)?,
                    directory(Partition::Odm)?, directory(Partition::Product)?,
                    directory(Partition::SystemExt)?, directory(Partition::Oem)?,
                ]),
            })
        }).clone()
    }

    /// Returns the exact five roots scanned for one internal or adopted private volume.
    ///
    /// `None` is `StorageManager.UUID_PRIVATE_INTERNAL`. A non-null UUID must be the one normal
    /// filesystem component supplied by Storage's mounted private `VolumeInfo`; this owner never
    /// derives or discovers volume identity.
    pub fn user_storage_directory_roots(
        &self,
        volume_uuid: Option<&str>,
    ) -> Result<UserStorageDirectoryRoots, String> {
        let volume_root = self.volume_data_root(volume_uuid)?;
        Ok(UserStorageDirectoryRoots {
            data_user_de: volume_root.join("user_de"),
            data_user_ce: volume_root.join("user"),
            data_system_de: self.data_root.join("system_de"),
            data_system_ce: self.data_root.join("system_ce"),
            data_misc_ce: self.data_root.join("misc_ce"),
        })
    }

    /// Lists the union of the five `reconcileUsers` roots in API-34 order.
    ///
    /// `FileUtils.listFilesOrEmpty` treats an unreadable or absent root as empty. Individual
    /// directory-entry failures are likewise logged and skipped so a scan cannot manufacture a
    /// stale user from an unreadable name.
    pub fn list_user_directories(
        &self,
        volume_uuid: Option<&str>,
    ) -> Result<Vec<UserStorageDirectoryEntry>, String> {
        let roots = self.user_storage_directory_roots(volume_uuid)?;
        let mut entries = Vec::new();
        for root in roots.in_scan_order() {
            let directory = match fs::read_dir(root) {
                Ok(directory) => directory,
                Err(_) => continue,
            };
            for entry in directory {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(error) => {
                        log::warn!(
                            "UserDataPreparer failed to read an entry under {}: {error}",
                            root.display()
                        );
                        continue;
                    }
                };
                let path = entry.path();
                entries.push(UserStorageDirectoryEntry {
                    is_directory: path.is_dir(),
                    path,
                });
            }
        }
        Ok(entries)
    }

    /// Enforces `user.serial` on API-34's DE/CE paths after Storage preparation.
    ///
    /// Application-user paths belong to the selected private volume. The two system-user paths
    /// are included only for internal storage, matching `UUID_PRIVATE_INTERNAL` handling.
    pub fn enforce_user_serial_numbers(
        &self,
        volume_uuid: Option<&str>,
        user_id: i32,
        serial_number: i32,
        include_de: bool,
        include_ce: bool,
    ) -> Result<(), String> {
        ensure_user_id(user_id)?;
        let roots = self.user_storage_directory_roots(volume_uuid)?;
        let user = user_id.to_string();
        if include_de {
            self.enforce_serial_number(&roots.data_user_de.join(&user), serial_number)?;
            if volume_uuid.is_none() {
                self.enforce_serial_number(&roots.data_system_de.join(&user), serial_number)?;
            }
        }
        if include_ce {
            self.enforce_serial_number(&roots.data_user_ce.join(&user), serial_number)?;
            if volume_uuid.is_none() {
                self.enforce_serial_number(&roots.data_system_ce.join(&user), serial_number)?;
            }
        }
        Ok(())
    }

    /// Enforces one directory's `user.serial` xattr exactly like API-34 `UserDataPreparer`.
    ///
    /// A missing xattr is initialized with `XATTR_CREATE`; failure to perform that first write is
    /// warning-only because AOSP assumes the current directory is valid. Read, parse and mismatch
    /// failures remain errors and cause the UserDataPreparer recovery path.
    pub fn enforce_serial_number(
        &self,
        directory: &Path,
        serial_number: i32,
    ) -> Result<(), String> {
        match read_serial_number(directory)? {
            None => {
                if let Err(error) = create_serial_number(directory, serial_number) {
                    log::warn!(
                        "UserDataPreparer failed to set serial number on {}: {error}",
                        directory.display()
                    );
                }
                Ok(())
            }
            Some(found) if found == serial_number => Ok(()),
            Some(found) => Err(format!(
                "found serial number {found} on {} which does not match expected {serial_number}",
                directory.display()
            )),
        }
    }

    /// Deletes UserManager-owned internal system data before vold removes its storage roots.
    ///
    /// This deliberately returns success after filesystem deletion failures. API-34 ignores the
    /// boolean return from `FileUtils.deleteContents[AndDir]` and must still call
    /// `StorageManager.destroyUserStorage`; each failed entry deletion remains observable as a
    /// warning. The legacy `/data/system/users/<id>` directory itself is removed, while the DE/CE
    /// roots are emptied but retained for vold.
    pub fn destroy_internal_user_system_data(
        &self,
        user_id: i32,
        include_de: bool,
        include_ce: bool,
    ) -> Result<(), String> {
        ensure_user_id(user_id)?;
        let user = user_id.to_string();
        if include_de {
            let legacy = self.data_root.join("system").join("users").join(&user);
            let _ = delete_contents_and_dir(&legacy);
            let system_de = self.data_root.join("system_de").join(&user);
            let _ = delete_contents(&system_de);
        }
        if include_ce {
            let system_ce = self.data_root.join("system_ce").join(&user);
            let _ = delete_contents(&system_ce);
        }
        Ok(())
    }

    fn volume_data_root(&self, volume_uuid: Option<&str>) -> Result<PathBuf, String> {
        let Some(volume_uuid) = volume_uuid.filter(|uuid| !uuid.is_empty()) else {
            return Ok(self.data_root.clone());
        };
        validate_volume_uuid(volume_uuid)?;
        Ok(Path::new(ADOPTED_PRIVATE_DATA_ROOT).join(volume_uuid))
    }
}

fn validate_volume_uuid(volume_uuid: &str) -> Result<(), String> {
    let mut components = Path::new(volume_uuid).components();
    match (components.next(), components.next()) {
        (Some(Component::Normal(component)), None) if !component.is_empty() => Ok(()),
        _ => Err(format!(
            "private volume UUID is not one filesystem component: {volume_uuid:?}"
        )),
    }
}

fn ensure_user_id(user_id: i32) -> Result<(), String> {
    if user_id < 0 {
        return Err(format!("negative Android user ID {user_id}"));
    }
    Ok(())
}

fn read_serial_number(path: &Path) -> Result<Option<i32>, String> {
    let path_c = path_c_string(path)?;
    let size = unsafe {
        libc::getxattr(
            path_c.as_ptr(),
            XATTR_SERIAL.as_ptr().cast(),
            ptr::null_mut(),
            0,
        )
    };
    if size < 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ENODATA) {
            return Ok(None);
        }
        return Err(format!("read user.serial from {}: {error}", path.display()));
    }
    let mut value = vec![0_u8; size as usize];
    let read = unsafe {
        libc::getxattr(
            path_c.as_ptr(),
            XATTR_SERIAL.as_ptr().cast(),
            value.as_mut_ptr().cast(),
            value.len(),
        )
    };
    if read < 0 {
        return Err(format!(
            "read user.serial from {}: {}",
            path.display(),
            io::Error::last_os_error()
        ));
    }
    value.truncate(read as usize);
    let text = std::str::from_utf8(&value).map_err(|error| {
        format!(
            "bad serial number on {}: invalid UTF-8: {error}",
            path.display()
        )
    })?;
    text.parse::<i32>()
        .map(Some)
        .map_err(|error| format!("bad serial number on {}: {text:?}: {error}", path.display()))
}

fn create_serial_number(path: &Path, serial_number: i32) -> Result<(), String> {
    let path_c = path_c_string(path)?;
    let value = serial_number.to_string();
    let result = unsafe {
        libc::setxattr(
            path_c.as_ptr(),
            XATTR_SERIAL.as_ptr().cast(),
            value.as_ptr().cast(),
            value.len(),
            libc::XATTR_CREATE,
        )
    };
    if result != 0 {
        return Err(format!(
            "create user.serial on {}: {}",
            path.display(),
            io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn path_c_string(path: &Path) -> Result<CString, String> {
    CString::new(path.as_os_str().as_bytes()).map_err(|_| {
        format!(
            "UserDataPreparer path contains an embedded NUL: {}",
            path.display()
        )
    })
}

fn delete_contents_and_dir(directory: &Path) -> bool {
    if !delete_contents(directory) {
        return false;
    }
    delete_entry(directory, false)
}

fn delete_contents(directory: &Path) -> bool {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        // File.listFiles() returns null for absent/unreadable/non-directory roots, and
        // FileUtils.deleteContents treats that as an empty successful listing.
        Err(_) => return true,
    };
    let mut success = true;
    for entry in entries {
        let path = match entry {
            Ok(entry) => entry.path(),
            Err(error) => {
                log::warn!(
                    "UserDataPreparer failed to enumerate {}: {error}",
                    directory.display()
                );
                success = false;
                continue;
            }
        };
        if path.is_dir() {
            success &= delete_contents(&path);
        }
        // Java uses boolean `&=` and always attempts this delete even after a child failed.
        success &= delete_entry(&path, true);
    }
    success
}

fn delete_entry(path: &Path, warn: bool) -> bool {
    let result = match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
            fs::remove_file(path)
        }
        Ok(_) => fs::remove_dir(path),
        Err(_) => fs::remove_file(path),
    };
    match result {
        Ok(()) => true,
        Err(error) => {
            if warn {
                log::warn!(
                    "UserDataPreparer failed to delete {}: {error}",
                    path.display()
                );
            }
            false
        }
    }
}
