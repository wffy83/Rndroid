// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned facts for API-34 rollback health logging attribution.
//!
//! `WatchdogRollbackLogger` performs two PackageManager queries: the failed package with
//! `MATCH_APEX | GET_META_DATA`, followed by its declared logging parent with ordinary flags.
//! This module projects exactly those Package-owned results from one immutable snapshot. It owns
//! no Rollback policy, state, thread, or cache.

use super::{PackageSnapshot, PackageSnapshotAuthority};
use crate::native_package_state::manifest::{ManifestMetaDataValue, PackageManifest};
use crate::native_package_state::visibility::PackageVisibility;
use std::fmt;
use std::sync::{Arc, RwLock, Weak};

const LOGGING_PARENT_KEY: &str = "android.content.pm.LOGGING_PARENT";
const SYSTEM_UID: i32 = 1_000;
const SYSTEM_USER_ID: u32 = 0;

#[derive(Clone)]
struct PackageRollbackAuthorityIdentity(Weak<RwLock<PackageSnapshot>>);

impl fmt::Debug for PackageRollbackAuthorityIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PackageRollbackAuthorityIdentity")
    }
}

impl PartialEq for PackageRollbackAuthorityIdentity {
    fn eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for PackageRollbackAuthorityIdentity {}

/// The parent package identity returned by WatchdogRollbackLogger's second PackageManager query.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageRollbackLoggingParent {
    package_name: String,
    long_version_code: i64,
}

impl PackageRollbackLoggingParent {
    /// Exact package name stored in the failed package's `LOGGING_PARENT` metadata.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Parent package long version code resolved with ordinary PackageManager flags.
    pub fn long_version_code(&self) -> i64 {
        self.long_version_code
    }
}

/// One generation-bound result of API-34's complete logging-parent lookup.
///
/// `None` retains the observable null result for an unknown failed package, absent/non-string
/// metadata, or a parent which ordinary `getPackageInfo(..., 0)` cannot resolve.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageRollbackLoggingParentProjection {
    authority_identity: PackageRollbackAuthorityIdentity,
    package_generation: u64,
    failed_package_name: String,
    logging_parent: Option<PackageRollbackLoggingParent>,
}

impl PackageRollbackLoggingParentProjection {
    /// Nonzero Package generation which supplied both PackageManager query results.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    /// Exact failed package name supplied by Rollback.
    pub fn failed_package_name(&self) -> &str {
        &self.failed_package_name
    }

    /// Logging parent, or the API-34 null attribution result.
    pub fn logging_parent(&self) -> Option<&PackageRollbackLoggingParent> {
        self.logging_parent.as_ref()
    }
}

/// Stateless live source over PackageManager's single snapshot authority.
#[derive(Clone)]
pub struct PackageRollbackLoggingParentFactsSource {
    package: PackageSnapshotAuthority,
}

impl PackageRollbackLoggingParentFactsSource {
    pub(crate) fn new(package: PackageSnapshotAuthority) -> Self {
        Self { package }
    }

    /// Mirrors `WatchdogRollbackLogger.getLogPackage` for the system-server/system-user caller.
    ///
    /// The first lookup includes active APEX packages and application metadata. The parent lookup
    /// uses flags zero and therefore excludes APEX packages. Both reads occur under one Package
    /// snapshot lock. PackageManager not-found and metadata-shape failures become `Ok` with a
    /// null parent; incomplete owner state or inconsistent indices fail closed as `Err`.
    pub fn health_logging_package(
        &self,
        failed_package_name: &str,
    ) -> Result<PackageRollbackLoggingParentProjection, String> {
        let snapshot = self.package.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for rollback logging parent".to_owned()
        })?;
        let logging_parent = logging_parent_from_snapshot(&snapshot, failed_package_name)?;
        Ok(PackageRollbackLoggingParentProjection {
            authority_identity: PackageRollbackAuthorityIdentity(Arc::downgrade(
                &self.package.snapshot,
            )),
            package_generation: snapshot.generation,
            failed_package_name: failed_package_name.to_owned(),
            logging_parent,
        })
    }

    /// Revalidates a result against the same Package boot instance and current generation.
    pub fn projection_is_current(
        &self,
        projection: &PackageRollbackLoggingParentProjection,
    ) -> Result<bool, String> {
        if projection.package_generation == 0
            || !Weak::ptr_eq(
                &projection.authority_identity.0,
                &Arc::downgrade(&self.package.snapshot),
            )
        {
            return Ok(false);
        }
        Ok(self
            .package
            .snapshot
            .read()
            .map_err(|_| {
                "Package snapshot read lock poisoned for rollback logging-parent revalidation"
                    .to_owned()
            })?
            .generation
            == projection.package_generation)
    }
}

fn logging_parent_from_snapshot(
    snapshot: &PackageSnapshot,
    failed_package_name: &str,
) -> Result<Option<PackageRollbackLoggingParent>, String> {
    if snapshot.generation == 0 {
        return Err("Package generation is zero for rollback logging parent".to_owned());
    }
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
        "Package manifest authority is incomplete for rollback logging parent".to_owned()
    })?;
    let active_apex_manifests = snapshot.active_apex_manifests.as_ref().ok_or_else(|| {
        "Package active-APEX manifest authority is incomplete for rollback logging parent"
            .to_owned()
    })?;
    let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
        "Package visibility authority is incomplete for rollback logging parent".to_owned()
    })?;
    let system_user = snapshot
        .user_states
        .registry(SYSTEM_USER_ID)
        .ok_or_else(|| {
            "Package system-user state is incomplete for rollback logging parent".to_owned()
        })?;
    let visibility = PackageVisibility::new(
        &snapshot.packages,
        &snapshot.settings,
        manifests,
        &snapshot.user_states,
        &snapshot.uid_owners,
        apps_filter,
        &snapshot.visibility_state,
    );
    let system_caller = visibility
        .caller(SYSTEM_UID)
        .map_err(|error| format!("Package system-server visibility identity failed: {error}"))?;

    let ordinary_failed = ordinary_package_manifest(
        snapshot,
        manifests,
        system_user,
        &visibility,
        &system_caller,
        failed_package_name,
    )?;
    let apex_failed = active_apex_manifests.package(failed_package_name);
    if ordinary_failed.is_some() && apex_failed.is_some() {
        return Err(format!(
            "Package rollback lookup has duplicate active APK/APEX identity {failed_package_name:?}"
        ));
    }
    let Some(failed_manifest) = ordinary_failed.or(apex_failed) else {
        return Ok(None);
    };
    let Some(ManifestMetaDataValue::String(parent_name)) = failed_manifest
        .application_meta_data
        .get(LOGGING_PARENT_KEY)
    else {
        return Ok(None);
    };

    let Some(parent_manifest) = ordinary_package_manifest(
        snapshot,
        manifests,
        system_user,
        &visibility,
        &system_caller,
        parent_name,
    )? else {
        return Ok(None);
    };
    Ok(Some(PackageRollbackLoggingParent {
        package_name: parent_name.clone(),
        long_version_code: parent_manifest.version_code,
    }))
}

fn ordinary_package_manifest<'a>(
    snapshot: &PackageSnapshot,
    manifests: &'a crate::native_package_state::manifest::PackageManifestRegistry,
    system_user: &crate::native_package_state::user_state::PackageUserStateRegistry,
    visibility: &PackageVisibility<'_>,
    system_caller: &crate::native_package_state::visibility::PackageQueryCaller,
    package_name: &str,
) -> Result<Option<&'a PackageManifest>, String> {
    let package = snapshot.packages.package(package_name);
    let setting = snapshot.settings.package(package_name);
    let manifest = manifests.package(package_name);
    if package.is_none() && setting.is_none() && manifest.is_none() {
        return Ok(None);
    }
    let (Some(package), Some(setting), Some(manifest)) = (package, setting, manifest) else {
        return Err(format!(
            "Package rollback lookup has incomplete active facts for {package_name:?}"
        ));
    };
    if package.name != package_name
        || manifest.package_name != package_name
        || package.app_id() != setting.app_id()
        || package.version_code != setting.version_code()
        || setting.version_code() != manifest.version_code
    {
        return Err(format!(
            "Package rollback lookup has inconsistent identity or version for {package_name:?}"
        ));
    }
    if system_user.is_hidden(package_name)
        || !visibility.application_visible(package_name, system_caller)
    {
        return Ok(None);
    }
    Ok(Some(manifest))
}
