// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package snapshot adapter for Role's Package-owned state fingerprint.

use super::PackageSnapshotAuthority;
use crate::native_package_state::role_state_hash::RolePackageStateHasher;

impl PackageSnapshotAuthority {
    /// Computes the per-user Role package-state fingerprint from one coherent Package snapshot.
    pub fn compute_role_package_state_hash(&self, user_id: u32) -> Result<String, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let user_state = snapshot
            .user_states
            .registry(user_id)
            .ok_or_else(|| format!("Package user-state authority has no Android user {user_id}"))?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for Role state hashing".to_owned()
        })?;

        let mut hasher = RolePackageStateHasher::new();
        for (package_name, setting) in snapshot.settings.packages_in_array_map_order() {
            if snapshot.packages.package(package_name).is_none() {
                return Err(format!(
                    "active setting {package_name:?} has no reconciled package-list record"
                ));
            }
            if !user_state.state(package_name).installed {
                continue;
            }
            let manifest = manifests.package(package_name).ok_or_else(|| {
                format!("active package {package_name:?} has no reconciled Role manifest")
            })?;
            hasher
                .write_package(
                    package_name,
                    manifest.version_code,
                    user_state.enabled_state(package_name),
                    manifest.requested_permissions.names(),
                    user_state.enabled_components(package_name),
                    user_state.disabled_components(package_name),
                    setting.current_signing_certificates(),
                )
                .map_err(|error| {
                    format!("cannot encode Role state for {package_name:?}: {error}")
                })?;
        }
        Ok(hasher.finish())
    }
}
