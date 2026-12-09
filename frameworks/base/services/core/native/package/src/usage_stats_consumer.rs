// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ComputerEngine.getInstalledPackagesBody for UsageStatsService's unlock-time query.
//!
//! This projects only the PackageInfo fields the original consumer reads. It still selects one
//! Package Computer, keeps Settings ArrayMap order, and applies the original Package visibility
//! and PackageInfo generation gates. UsageStats owns the reverse iteration and HashMap.

use super::PackageSnapshot;
use native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
    NativeUsageInstalledPackageInfo::NativeUsageInstalledPackageInfo;

impl PackageSnapshot {
    pub(super) fn usage_installed_packages_body(
        &self,
        user_id: u32,
        calling_uid: i32,
        match_any_user: bool,
    ) -> Result<Vec<NativeUsageInstalledPackageInfo>, String> {
        let manifests = self.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority unavailable for UsageStats query".to_owned()
        })?;
        let active_apex = self.active_apex_manifests.as_ref().ok_or_else(|| {
            "Package APEX scan authority unavailable for UsageStats query".to_owned()
        })?;
        let user = self.user_states.registry(user_id).ok_or_else(|| {
            format!("Package user {user_id} restrictions unavailable for UsageStats query")
        })?;
        let visibility = self.visibility().map_err(|error| error.to_string())?;
        let mut rows = Vec::new();
        // MATCH_UNINSTALLED_PACKAGES selects mSettings.mPackages, not the active mPackages map.
        for (name, setting) in self.settings.packages_in_array_map_order() {
            let manifest = manifests.package(name);
            if active_apex.package(name).is_some() {
                continue;
            }
            if manifest.is_none() && self.packages.package(name).is_some() {
                return Err(format!("Active Package {name:?} lost its parsed manifest"));
            }
            if self.filter_shared_library_metadata(name, calling_uid, user_id)?
                || visibility
                    .filter_app_access(name, calling_uid, user_id, false)
                    .map_err(|error| error.to_string())?
            {
                continue;
            }
            // generatePackageInfo repeats this check after getInstalledPackagesBody's filter.
            if visibility
                .filter_app_access(name, calling_uid, user_id, false)
                .map_err(|error| error.to_string())?
            {
                continue;
            }
            let state = user.state(name);
            let available = match_any_user || state.installed;
            if manifest.is_some()
                && !state.installed
                && self.visibility_state.is_hidden_until_installed(name)
            {
                // No MATCH_HIDDEN_UNTIL_INSTALLED_COMPONENTS on this query.
                continue;
            }
            // generatePackageInfo promotes MATCH_ANY_USER for system packages. For a
            // Settings-only package, its own isAvailable check sees the same promoted flag.
            if !available && !setting.is_system() {
                continue;
            }
            let package_name = manifest
                .map(|manifest| {
                    if manifest.static_shared_library_name.is_some() {
                        manifest.manifest_package_name.clone()
                    } else {
                        manifest.package_name.clone()
                    }
                })
                .unwrap_or_else(|| name.to_owned());
            rows.push(NativeUsageInstalledPackageInfo {
                packageName: package_name,
                firstInstallTimeMillis: state.first_install_time_millis,
            });
        }
        Ok(rows)
    }
}
