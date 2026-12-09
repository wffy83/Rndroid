// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageManager's original `getInstalledPackages` projection for AppHibernationService.
//!
//! This is a live, single-Computer query, not an AppHibernation-owned package cache. The
//! system-server caller supplies UserManager's contemporaneous system-user profile fact so
//! `updateFlagsForPackage` retains its original cross-user flag promotion.

use super::{activity_manager_consumer::application_info_flags, PackageSnapshotAuthority};
use crate::native_package_state::android_collections::insert_array_order;

const SYSTEM_UID: i32 = 1000;

/// One ordered PackageInfo row consumed by AppHibernation's CE/global state restore.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppHibernationPackageInfo {
    /// `PackageInfo.packageName`, including static-library external-name projection.
    pub package_name: String,
    /// Nullable `PackageInfo.applicationInfo.flags`; no stopped-state value is invented.
    pub application_info_flags: Option<u32>,
    /// Generation of the one Package Computer snapshot used for this complete result list.
    pub package_generation: u64,
}

impl PackageSnapshotAuthority {
    /// PackageManagerInternal.canQueryPackage at AppHibernation's original live lookup point.
    /// Unlike PackageInstaller's captured Computer, each invocation selects the current
    /// Package generation; neither the caller UID nor the result is cached in AppHibernation.
    #[cfg(target_os = "android")]
    pub fn app_hibernation_can_query_package(
        &self,
        calling_uid: i32,
        target_package_name: &str,
    ) -> Result<bool, String> {
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for AppHibernation visibility".to_owned()
        })?;
        super::can_query_package_snapshot(
            &snapshot,
            calling_uid,
            target_package_name,
            "AppHibernation",
        )
    }

    /// Executes AppHibernation's exact installed-package query against one Package snapshot.
    ///
    /// The caller requests `MATCH_ANY_USER` only for global restore. A system-user profile
    /// additionally promotes the user-level `MATCH_UNINSTALLED_PACKAGES` query in the original
    /// `ComputerEngine.updateFlagsForPackage`, switching enumeration from active APKs to all
    /// known Settings records. Both branches keep Package's ArrayMap order and visibility.
    pub fn app_hibernation_installed_packages(
        &self,
        user_id: u32,
        match_any_user: bool,
        system_user_has_profile: bool,
    ) -> Result<Vec<AppHibernationPackageInfo>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for AppHibernation".to_owned())?;
        let user = snapshot.user_states.registry(user_id).ok_or_else(|| {
            format!("AppHibernation Package query has no user {user_id} restrictions")
        })?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "AppHibernation Package query has no active manifest authority".to_owned()
        })?;
        let include_known = match_any_user || system_user_has_profile;
        let visibility = snapshot.visibility().map_err(|error| error.to_string())?;
        let ordered_names = if include_known {
            snapshot
                .settings
                .packages_in_array_map_order()
                .map(|(name, _)| name.to_owned())
                .collect::<Vec<_>>()
        } else {
            // `mPackages` is a different ArrayMap from Settings. Its hash-collision
            // insertion sequence follows accepted scan/install order, not packages.xml.
            let scan_order = snapshot
                .permission_boot_scan_order
                .as_ref()
                .ok_or_else(|| {
                    "AppHibernation Package query has no accepted scan order".to_owned()
                })?;
            let mut order = Vec::with_capacity(scan_order.len());
            for name in scan_order {
                if snapshot.packages.package(name).is_some() {
                    insert_array_order(&mut order, name.clone());
                }
            }
            if order.len() != snapshot.packages.packages().count() {
                return Err("AppHibernation Package query lost active mPackages order".to_owned());
            }
            order
        };
        let mut rows = Vec::new();
        for name in &ordered_names {
            let name = name.as_str();
            let setting = snapshot
                .settings
                .package(name)
                .ok_or_else(|| format!("AppHibernation Package query lost Setting {name:?}"))?;
            let active = snapshot.packages.package(name).is_some();
            if !include_known && !active {
                continue;
            }
            let manifest = active.then(|| manifests.package(name)).flatten();
            if active && manifest.is_none() {
                return Err(format!("active Package {name:?} lost its parsed manifest"));
            }
            // ComputerEngine.getInstalledPackagesBody excludes APEX containers unless
            // MATCH_APEX is requested. They are stored in a separate manifest authority.
            if active && snapshot.filter_shared_library_metadata(name, SYSTEM_UID, user_id)? {
                continue;
            }
            if visibility
                .filter_app_access(name, SYSTEM_UID, user_id, false)
                .map_err(|error| error.to_string())?
            {
                continue;
            }
            let state = user.state(name);
            let available = include_known || state.installed && !user.is_hidden(name);
            let system_fallback = setting.is_system();
            if manifest.is_some() {
                // These fixed flags include MATCH_HIDDEN_UNTIL_INSTALLED_COMPONENTS and
                // MATCH_UNINSTALLED_PACKAGES. PackageInfoUtils therefore permits a system
                // package's uninstalled/hidden state without claiming it is installed.
                if !available && !system_fallback {
                    continue;
                }
            } else {
                // generatePackageInfo's Settings-only branch uses isAvailable directly;
                // the system-package fallback applies only to parsed APKs.
                if !available {
                    continue;
                }
            }
            let external_name = manifest
                .and_then(|manifest| {
                    manifest
                        .static_shared_library_name
                        .as_ref()
                        .map(|_| manifest.manifest_package_name.as_str())
                })
                .unwrap_or(name);
            rows.push(AppHibernationPackageInfo {
                package_name: external_name.to_owned(),
                application_info_flags: Some(
                    application_info_flags(&snapshot, setting, user, name).public,
                ),
                package_generation: snapshot.generation,
            });
        }
        Ok(rows)
    }
}
