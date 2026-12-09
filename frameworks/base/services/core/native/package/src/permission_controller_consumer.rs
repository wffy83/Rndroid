// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned component and runtime-permission backup facts consumed by PermissionController.

use super::PackageSnapshotAuthority;
use crate::native_package_state::package_list::PER_USER_RANGE;
use openssl::sha::sha256;
use std::collections::BTreeSet;

/// One Package-owned immutable row needed by API-34 PermissionController `BackupHelper`.
///
/// Certificate values are SHA-256 digests of PackageManager's persisted `Signature` bytes. The
/// current list retains Package signing order; history retains oldest-to-current lineage order.
/// Permission grant/AppOps state is intentionally absent and remains in those owners.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageRuntimePermissionBackupPackageFacts {
    package_name: String,
    uid: u32,
    target_sdk_version: i32,
    system: bool,
    requested_permissions: Vec<String>,
    current_certificate_digests: Vec<Vec<u8>>,
    past_certificate_digests: Vec<Vec<u8>>,
}

impl PackageRuntimePermissionBackupPackageFacts {
    /// Installed package name.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Full Android UID for the queried user.
    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// Reconciled manifest target SDK.
    pub fn target_sdk_version(&self) -> i32 {
        self.target_sdk_version
    }

    /// Exact `ApplicationInfo.FLAG_SYSTEM` Package setting fact.
    pub fn system(&self) -> bool {
        self.system
    }

    /// Requested permissions in manifest declaration order.
    pub fn requested_permissions(&self) -> &[String] {
        &self.requested_permissions
    }

    /// Current signing-certificate SHA-256 digests in persisted Package signing order.
    pub fn current_certificate_digests(&self) -> &[Vec<u8>] {
        &self.current_certificate_digests
    }

    /// Oldest-to-current signing-history SHA-256 digests.
    pub fn past_certificate_digests(&self) -> &[Vec<u8>] {
        &self.past_certificate_digests
    }
}

/// Coherent live installed-package input for one runtime-permission backup operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageRuntimePermissionBackupSnapshot {
    package_generation: u64,
    user_id: u32,
    packages: Vec<PackageRuntimePermissionBackupPackageFacts>,
}

impl PackageRuntimePermissionBackupSnapshot {
    /// Nonzero Package generation covering every row and their iteration order.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    /// Android user whose installed package rows were selected.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// Installed packages in the live PMS `mPackages`/`ArrayMap` order.
    pub fn packages(&self) -> &[PackageRuntimePermissionBackupPackageFacts] {
        &self.packages
    }
}

/// Fresh one-package query used by initial and delayed runtime-permission restore.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageRuntimePermissionBackupRequery {
    package_generation: u64,
    user_id: u32,
    package: Option<PackageRuntimePermissionBackupPackageFacts>,
}

impl PackageRuntimePermissionBackupRequery {
    /// Nonzero live Package generation under which absence or the returned row was decided.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    /// Android user queried for installed state.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// Fresh installed row, or authoritative absent/uninstalled result.
    pub fn package(&self) -> Option<&PackageRuntimePermissionBackupPackageFacts> {
        self.package.as_ref()
    }
}

fn signing_digests(certificates: &[crate::native_package_state::settings::CertificateBytes]) -> Vec<Vec<u8>> {
    let mut seen = BTreeSet::new();
    let mut digests = Vec::with_capacity(certificates.len());
    for certificate in certificates {
        let digest = sha256(certificate).to_vec();
        if seen.insert(digest.clone()) {
            digests.push(digest);
        }
    }
    digests
}

fn runtime_permission_backup_package_facts(
    snapshot: &super::PackageSnapshot,
    package_name: &str,
    user_id: u32,
) -> Result<Option<PackageRuntimePermissionBackupPackageFacts>, String> {
    let Some(package) = snapshot.settings.package(package_name) else {
        return Ok(None);
    };
    if snapshot.packages.package(package_name).is_none()
        || !snapshot
            .user_states
            .state(user_id, package_name)
            .map(|state| state.installed)
            .unwrap_or(false)
    {
        return Ok(None);
    }
    if package.app_id() >= PER_USER_RANGE {
        return Err(format!(
            "runtime-permission backup package {package_name:?} has invalid appId {}",
            package.app_id()
        ));
    }
    let manifest = snapshot
        .manifests
        .as_ref()
        .ok_or_else(|| {
            "Package manifest authority is unavailable for runtime-permission backup".to_owned()
        })?
        .package(package_name)
        .ok_or_else(|| {
            format!("runtime-permission backup package {package_name:?} has no reconciled manifest")
        })?;
    if manifest.version_code != package.version_code() {
        return Err(format!(
            "runtime-permission backup package {package_name:?} has stale manifest/version facts"
        ));
    }
    if package.past_signing_certificates().len() != package.past_signing_certificate_flags().len() {
        return Err(format!(
            "runtime-permission backup package {package_name:?} has incomplete signing lineage"
        ));
    }
    let uid = user_id
        .checked_mul(PER_USER_RANGE)
        .and_then(|base| base.checked_add(package.app_id()))
        .ok_or_else(|| {
            format!("runtime-permission backup UID overflow for package {package_name:?}")
        })?;
    Ok(Some(PackageRuntimePermissionBackupPackageFacts {
        package_name: package_name.to_owned(),
        uid,
        target_sdk_version: manifest.target_sdk_version,
        system: package.is_system(),
        requested_permissions: manifest.requested_permissions.names().to_vec(),
        current_certificate_digests: signing_digests(package.current_signing_certificates()),
        past_certificate_digests: signing_digests(package.past_signing_certificates()),
    }))
}

impl PackageSnapshotAuthority {
    /// Returns one coherent live `getInstalledPackages(GET_PERMISSIONS |
    /// GET_SIGNING_CERTIFICATES)` Package projection for PermissionController backup.
    pub fn runtime_permission_backup_installed_packages(
        &self,
        user_id: u32,
    ) -> Result<PackageRuntimePermissionBackupSnapshot, String> {
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for runtime-permission backup".to_owned()
        })?;
        if snapshot.generation == 0 {
            return Err("runtime-permission backup has no published Package generation".to_owned());
        }
        if !snapshot.user_states.contains_user(user_id) {
            return Err(format!(
                "runtime-permission backup user {user_id} does not exist"
            ));
        }
        let mut packages = Vec::new();
        for (package_name, _) in snapshot.settings.packages_in_array_map_order() {
            if let Some(package) =
                runtime_permission_backup_package_facts(&snapshot, package_name, user_id)?
            {
                packages.push(package);
            }
        }
        Ok(PackageRuntimePermissionBackupSnapshot {
            package_generation: snapshot.generation,
            user_id,
            packages,
        })
    }

    /// Freshly requeries one installed package for initial or delayed staged restore.
    pub fn runtime_permission_backup_package(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<PackageRuntimePermissionBackupRequery, String> {
        if package_name.is_empty() {
            return Err("runtime-permission backup requery has an empty package name".to_owned());
        }
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for runtime-permission restore".to_owned()
        })?;
        if snapshot.generation == 0 {
            return Err(
                "runtime-permission restore has no published Package generation".to_owned(),
            );
        }
        if !snapshot.user_states.contains_user(user_id) {
            return Err(format!(
                "runtime-permission restore user {user_id} does not exist"
            ));
        }
        let package = runtime_permission_backup_package_facts(&snapshot, package_name, user_id)?;
        Ok(PackageRuntimePermissionBackupRequery {
            package_generation: snapshot.generation,
            user_id,
            package,
        })
    }
}
