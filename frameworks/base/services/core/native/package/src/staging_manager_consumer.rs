// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow Package facts consumed by StagingManager's APK-in-APEX recovery path.
//!
//! This module intentionally has no dependency on StagingManager's crate or session graph.  It
//! exposes only Package's one read-only boot-scan result, while Package retains the sole snapshot
//! lock, APEX container mapping, APK parse errors, and publication lifecycle.

use super::{PackageSnapshot, PackageSnapshotAuthority};
use crate::native_package_state::package_list::PER_USER_RANGE;

/// One coherent Package snapshot projection consumed by StagingManager when it snapshots an APK
/// embedded in an APEX.
///
/// `ce_data_inode` is always the system-user (`user 0`) inode, matching API 34.  The installed
/// user vector is selected from the supplied User-owned ID sequence; its order and duplicate
/// entries are preserved exactly.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageStagingManagerDataIdentity {
    /// Exact active package name from the Package snapshot.
    pub package_name: String,
    /// Supplied Android users whose Package state is installed, in supplied order.
    pub installed_user_ids: Vec<u32>,
    /// Package/shared-user appId before the per-user UID offset.
    pub app_id: u32,
    /// Persisted credential-encrypted data inode for Android system user 0.
    pub ce_data_inode: i64,
    /// Exact Package SELinux `seInfo`, including target-SDK suffix.
    pub se_info: String,
}

impl PackageSnapshotAuthority {
    /// Verifies that Package's StagingManager projection is complete.
    ///
    /// Both readiness facts are checked while one immutable Package snapshot read lock is held:
    /// the final APK-in-APEX boot-scan result and the reconciled active-manifest authority used by
    /// package-data identity. This method returns no Package data, retains no readiness state, and
    /// never probes a synthetic package name.
    pub fn staging_manager_ensure_ready(&self) -> Result<(), String> {
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for StagingManager readiness".to_owned()
        })?;
        ensure_staging_manager_ready(&snapshot).map(|_| ())
    }

    /// Mirrors `ApexManager.getApkInApexInstallError(apexPackageName)` for StagingManager.
    ///
    /// The APEX container package-name -> module-name lookup and the module -> last APK scan
    /// error lookup both execute while one immutable Package snapshot read lock is held.  The
    /// returned value therefore belongs to one Package generation; this method retains no
    /// apexd-derived cache and never reopens a package path.  An unknown container package, or a
    /// container whose APK-in-APEX scan had no error, returns `Ok(None)`, just as AOSP returns
    /// `null`.  A snapshot built without the complete boot scan result fails closed instead.
    pub fn staging_manager_apk_in_apex_install_error(
        &self,
        apex_package_name: &str,
    ) -> Result<Option<String>, String> {
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for StagingManager APK-in-APEX query".to_owned()
        })?;
        let result = snapshot.apk_in_apex_scan_result.as_ref().ok_or_else(|| {
            "Package APK-in-APEX boot scan result is incomplete; StagingManager readiness is blocked"
                .to_owned()
        })?;
        Ok(result.install_error(apex_package_name))
    }

    /// Mirrors `ApexManager.getApksInApex(apexPackageName)` for StagingManager.
    ///
    /// The APEX container package-name -> module-name lookup and the registered APK member
    /// vector lookup execute while one immutable Package snapshot read lock is held. The returned
    /// vector therefore belongs to one Package generation and retains AOSP's candidate/register
    /// append order, including duplicates. This method neither queries apexd nor reopens a path,
    /// and it retains no cache. An unknown container package, or a container with no registered
    /// APK members, returns `Ok(Vec::new())`; a snapshot without the complete boot scan result
    /// fails closed instead.
    pub fn staging_manager_apks_in_apex(
        &self,
        apex_package_name: &str,
    ) -> Result<Vec<String>, String> {
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for StagingManager APK-in-APEX query".to_owned()
        })?;
        let result = snapshot.apk_in_apex_scan_result.as_ref().ok_or_else(|| {
            "Package APK-in-APEX boot scan result is incomplete; StagingManager readiness is blocked"
                .to_owned()
        })?;
        Ok(result.apks_in_apex(apex_package_name))
    }

    /// Mirrors the PackageManagerInternal state reads in
    /// `StagingManager.snapshotAndRestoreApkInApexUserData`.
    ///
    /// All Package facts are copied while one immutable snapshot read lock is held: the complete
    /// APK-in-APEX boot scan gate, active parsed package, PackageState appId, system-user CE
    /// inode, SELinux `seInfo`, and the per-user installed predicates.  The supplied user IDs
    /// retain their order and duplicates, exactly as API-34
    /// `PackageStateUtils.queryInstalledUsers(ps, users, true)` does.  This authority caches no
    /// prior result and never derives data from an APK path or Storage.
    ///
    /// An unknown package returns `Ok(None)`.  A partial Package snapshot or a disagreement among
    /// the active Package indices is an error rather than a fabricated identity.
    pub fn staging_manager_package_data_identity(
        &self,
        package_name: &str,
        all_user_ids: &[u32],
    ) -> Result<Option<PackageStagingManagerDataIdentity>, String> {
        let snapshot = self.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for StagingManager package-data identity"
                .to_owned()
        })?;
        staging_manager_package_data_identity(&snapshot, package_name, all_user_ids)
    }
}

fn staging_manager_package_data_identity(
    snapshot: &PackageSnapshot,
    package_name: &str,
    all_user_ids: &[u32],
) -> Result<Option<PackageStagingManagerDataIdentity>, String> {
    let manifests = ensure_staging_manager_ready(snapshot)?;

    let record = snapshot.packages.package(package_name);
    let setting = snapshot.settings.package(package_name);
    let manifest = manifests.package(package_name);
    if record.is_none() && setting.is_none() && manifest.is_none() {
        return Ok(None);
    }

    let record = record.ok_or_else(|| {
        format!(
            "Package staging data identity is incomplete: {package_name:?} has no packages.list record"
        )
    })?;
    let setting = setting.ok_or_else(|| {
        format!(
            "Package staging data identity is incomplete: {package_name:?} has no Package setting"
        )
    })?;
    let manifest = manifest.ok_or_else(|| {
        format!(
            "Package staging data identity is incomplete: {package_name:?} has no active manifest"
        )
    })?;
    if record.name != package_name || manifest.package_name != package_name {
        return Err(format!(
            "Package staging data identity has inconsistent package names for {package_name:?}"
        ));
    }
    if setting.app_id() >= PER_USER_RANGE || record.app_id() != setting.app_id() {
        return Err(format!(
            "Package staging data identity has inconsistent appId for {package_name:?}"
        ));
    }
    if record.seinfo.is_empty() {
        return Err(format!(
            "Package staging data identity has no SELinux seInfo for {package_name:?}"
        ));
    }

    // API 34 always reads this one inode from UserHandle.USER_SYSTEM, even when that user is
    // absent from the caller's all-users array.
    let system_user_state = snapshot.user_states.registry(0).ok_or_else(|| {
        "Package user-state authority is incomplete: missing system-user restrictions for StagingManager package-data identity"
            .to_owned()
    })?;
    let ce_data_inode = system_user_state.state(package_name).ce_data_inode;

    // `PackageStateUtils.queryInstalledUsers` scans its input array twice but returns precisely
    // this predicate-selected sequence.  One pass is sufficient for the immutable Rust vector
    // and intentionally does not sort, deduplicate, or infer users that User did not supply.
    let mut installed_user_ids = Vec::with_capacity(all_user_ids.len());
    for &user_id in all_user_ids {
        let user_state = snapshot.user_states.registry(user_id).ok_or_else(|| {
            format!(
                "Package user-state authority is incomplete: missing restrictions for Android user {user_id}"
            )
        })?;
        if user_state.state(package_name).installed {
            installed_user_ids.push(user_id);
        }
    }

    Ok(Some(PackageStagingManagerDataIdentity {
        package_name: package_name.to_owned(),
        installed_user_ids,
        app_id: setting.app_id(),
        ce_data_inode,
        se_info: record.seinfo.clone(),
    }))
}

fn ensure_staging_manager_ready(
    snapshot: &PackageSnapshot,
) -> Result<&crate::native_package_state::manifest::PackageManifestRegistry, String> {
    snapshot.apk_in_apex_scan_result.as_ref().ok_or_else(|| {
        "Package APK-in-APEX boot scan result is incomplete; StagingManager readiness is blocked"
            .to_owned()
    })?;
    snapshot.manifests.as_ref().ok_or_else(|| {
        "Package manifest authority is not complete for StagingManager package-data identity"
            .to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{PackageApkInApexScanResult, PackageManagerNativeService, PackageSnapshot};
    use crate::native_package_state::features::FeatureRegistry;
    use crate::native_package_state::manifest::{PackageManifest, PackageManifestRegistry};
    use crate::native_package_state::package_list::PackageRegistry;
    use crate::native_package_state::settings::PackageSettingsRegistry;
    use crate::native_package_state::user_state::{PackageUserStateRegistry, PackageUserStates};
    use std::collections::BTreeMap;

    const APK_IN_APEX_PACKAGE: &str = "com.example.apkinapex";

    fn scan_result(
        package_name: &str,
        module_name: &str,
        error: Option<&str>,
    ) -> PackageApkInApexScanResult {
        scan_result_with_members(package_name, module_name, &[package_name], error)
    }

    fn scan_result_with_members(
        package_name: &str,
        module_name: &str,
        members: &[&str],
        error: Option<&str>,
    ) -> PackageApkInApexScanResult {
        let mut packages = BTreeMap::new();
        packages.insert(package_name.to_owned(), module_name.to_owned());
        let mut apks = BTreeMap::new();
        apks.insert(
            module_name.to_owned(),
            members.iter().map(|member| (*member).to_owned()).collect(),
        );
        let mut errors = BTreeMap::new();
        if let Some(error) = error {
            errors.insert(module_name.to_owned(), error.to_owned());
        }
        PackageApkInApexScanResult::complete(packages, apks, errors).unwrap()
    }

    fn authority_with_scan(
        package_name: &str,
        module_name: &str,
        error: Option<&str>,
    ) -> PackageSnapshotAuthority {
        PackageManagerNativeService::new(
            PackageSnapshot::new(PackageRegistry::default(), FeatureRegistry::default())
                .with_apk_in_apex_scan_result(scan_result(package_name, module_name, error)),
        )
        .snapshot_authority()
    }

    fn identity_packages(app_id: u32, se_info: &str) -> PackageRegistry {
        let rows = format!(
            "{APK_IN_APEX_PACKAGE} {app_id} 0 /data/{APK_IN_APEX_PACKAGE} {se_info} none 0 1 0 @null\n"
        );
        PackageRegistry::parse(rows.as_bytes()).unwrap()
    }

    fn identity_settings(app_id: u32) -> PackageSettingsRegistry {
        let xml = format!(
            "<packages><package name=\"{APK_IN_APEX_PACKAGE}\" \
                codePath=\"/data/{APK_IN_APEX_PACKAGE}\" publicFlags=\"0\" \
                privateFlags=\"0\" userId=\"{app_id}\"/></packages>"
        );
        PackageSettingsRegistry::parse(xml.as_bytes()).unwrap()
    }

    fn identity_manifests() -> PackageManifestRegistry {
        let mut manifests = PackageManifestRegistry::default();
        manifests
            .insert(PackageManifest {
                package_name: APK_IN_APEX_PACKAGE.to_owned(),
                manifest_package_name: APK_IN_APEX_PACKAGE.to_owned(),
                target_sdk_version: 34,
                ..PackageManifest::default()
            })
            .unwrap();
        manifests
    }

    fn identity_user_states(system_user_ce_data_inode: i64) -> PackageUserStates {
        let mut users = PackageUserStates::default();
        let system_user = format!(
            "<package-restrictions><pkg name=\"{APK_IN_APEX_PACKAGE}\" \
                ceDataInode=\"{system_user_ce_data_inode}\"/></package-restrictions>"
        );
        users.insert(
            0,
            PackageUserStateRegistry::parse(system_user.as_bytes()).unwrap(),
        );
        users.insert(
            10,
            PackageUserStateRegistry::parse(
                format!(
                    "<package-restrictions><pkg name=\"{APK_IN_APEX_PACKAGE}\" \
                        inst=\"false\"/></package-restrictions>"
                )
                .as_bytes(),
            )
            .unwrap(),
        );
        // No `<pkg>` entry for user 11 deliberately exercises PackageState's default installed
        // user state, matching `getUserStateOrDefault` in PackageStateUtils.
        users.insert(11, PackageUserStateRegistry::default());
        users
    }

    fn identity_snapshot(
        app_id: u32,
        se_info: &str,
        system_user_ce_data_inode: i64,
        complete_scan: bool,
    ) -> PackageSnapshot {
        let mut snapshot = PackageSnapshot::with_settings(
            identity_packages(app_id, se_info),
            identity_settings(app_id),
            FeatureRegistry::default(),
        );
        snapshot.manifests = Some(identity_manifests());
        snapshot.user_states = identity_user_states(system_user_ce_data_inode);
        if complete_scan {
            snapshot.apk_in_apex_scan_result = Some(scan_result_with_members(
                "com.example.container",
                "com.example.module",
                &[APK_IN_APEX_PACKAGE],
                None,
            ));
        }
        snapshot
    }

    #[test]
    fn staging_manager_rejects_a_snapshot_without_complete_apk_in_apex_scan() {
        let authority = PackageManagerNativeService::new(PackageSnapshot::new(
            PackageRegistry::default(),
            FeatureRegistry::default(),
        ))
        .snapshot_authority();

        let error = authority
            .staging_manager_apk_in_apex_install_error("com.example.apex.container")
            .unwrap_err();
        assert!(error.contains("APK-in-APEX boot scan result is incomplete"));
        let error = authority
            .staging_manager_apks_in_apex("com.example.apex.container")
            .unwrap_err();
        assert!(error.contains("APK-in-APEX boot scan result is incomplete"));
    }

    #[test]
    fn staging_manager_resolves_container_package_through_module_error_map() {
        let authority = authority_with_scan(
            "com.example.container",
            "com.example.module",
            Some("Failed to parse /apex/com.example.module/app/Broken.apk: invalid manifest"),
        );

        assert_eq!(
            authority
                .staging_manager_apk_in_apex_install_error("com.example.container")
                .unwrap(),
            Some(
                "Failed to parse /apex/com.example.module/app/Broken.apk: invalid manifest"
                    .to_owned()
            )
        );
        assert_eq!(
            authority
                .staging_manager_apk_in_apex_install_error("com.example.unknown")
                .unwrap(),
            None
        );

        let clean = authority_with_scan("com.example.container", "com.example.module", None);
        assert_eq!(
            clean
                .staging_manager_apk_in_apex_install_error("com.example.container")
                .unwrap(),
            None
        );
    }

    #[test]
    fn staging_manager_returns_apks_in_apex_in_register_order_without_deduplication() {
        let authority = PackageManagerNativeService::new(
            PackageSnapshot::new(PackageRegistry::default(), FeatureRegistry::default())
                .with_apk_in_apex_scan_result(scan_result_with_members(
                    "com.example.container",
                    "com.example.module",
                    &[
                        "com.example.first",
                        "com.example.second",
                        "com.example.first",
                    ],
                    None,
                )),
        )
        .snapshot_authority();

        assert_eq!(
            authority
                .staging_manager_apks_in_apex("com.example.container")
                .unwrap(),
            vec![
                "com.example.first".to_owned(),
                "com.example.second".to_owned(),
                "com.example.first".to_owned(),
            ]
        );
        assert_eq!(
            authority
                .staging_manager_apks_in_apex("com.example.unknown")
                .unwrap(),
            Vec::<String>::new()
        );

        let no_members = PackageManagerNativeService::new(
            PackageSnapshot::new(PackageRegistry::default(), FeatureRegistry::default())
                .with_apk_in_apex_scan_result(scan_result_with_members(
                    "com.example.container",
                    "com.example.module",
                    &[],
                    None,
                )),
        )
        .snapshot_authority();
        assert_eq!(
            no_members
                .staging_manager_apks_in_apex("com.example.container")
                .unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn staging_manager_query_does_not_cache_a_previous_package_generation() {
        let service = PackageManagerNativeService::new(
            PackageSnapshot::new(PackageRegistry::default(), FeatureRegistry::default())
                .with_apk_in_apex_scan_result(scan_result(
                    "com.example.container",
                    "com.example.module",
                    Some("first error"),
                )),
        );
        let authority = service.snapshot_authority();
        assert_eq!(
            authority
                .staging_manager_apk_in_apex_install_error("com.example.container")
                .unwrap(),
            Some("first error".to_owned())
        );
        assert_eq!(
            authority
                .staging_manager_apks_in_apex("com.example.container")
                .unwrap(),
            vec!["com.example.container".to_owned()]
        );

        {
            let mut snapshot = service.snapshot.write().unwrap();
            snapshot.generation += 1;
            snapshot.apk_in_apex_scan_result = Some(scan_result_with_members(
                "com.example.container",
                "com.example.replaced.module",
                &["com.example.second", "com.example.first"],
                Some("second error"),
            ));
        }

        assert_eq!(
            authority
                .staging_manager_apk_in_apex_install_error("com.example.container")
                .unwrap(),
            Some("second error".to_owned())
        );
        assert_eq!(
            authority
                .staging_manager_apks_in_apex("com.example.container")
                .unwrap(),
            vec![
                "com.example.second".to_owned(),
                "com.example.first".to_owned(),
            ]
        );
    }

    #[test]
    fn staging_manager_package_data_identity_preserves_aosp_installed_user_order_and_duplicates() {
        let authority = PackageManagerNativeService::new(identity_snapshot(
            10_042,
            "default:targetSdkVersion=34",
            321,
            true,
        ))
        .snapshot_authority();

        assert_eq!(
            authority
                .staging_manager_package_data_identity(APK_IN_APEX_PACKAGE, &[11, 10, 0, 11, 10],)
                .unwrap(),
            Some(PackageStagingManagerDataIdentity {
                package_name: APK_IN_APEX_PACKAGE.to_owned(),
                installed_user_ids: vec![11, 0, 11],
                app_id: 10_042,
                ce_data_inode: 321,
                se_info: "default:targetSdkVersion=34".to_owned(),
            })
        );
    }

    #[test]
    fn staging_manager_package_data_identity_fails_closed_for_partial_snapshot_fields() {
        let authority = PackageManagerNativeService::new(identity_snapshot(
            10_042,
            "default:targetSdkVersion=34",
            321,
            true,
        ))
        .snapshot_authority();
        assert_eq!(
            authority
                .staging_manager_package_data_identity("com.example.missing", &[0])
                .unwrap(),
            None
        );
        assert!(authority
            .staging_manager_package_data_identity(APK_IN_APEX_PACKAGE, &[0, 99])
            .unwrap_err()
            .contains("missing restrictions for Android user 99"));

        let no_scan = PackageManagerNativeService::new(identity_snapshot(
            10_042,
            "default:targetSdkVersion=34",
            321,
            false,
        ))
        .snapshot_authority();
        assert!(no_scan
            .staging_manager_package_data_identity(APK_IN_APEX_PACKAGE, &[0])
            .unwrap_err()
            .contains("APK-in-APEX boot scan result is incomplete"));

        let mut missing_manifest =
            identity_snapshot(10_042, "default:targetSdkVersion=34", 321, true);
        missing_manifest.manifests = None;
        let missing_manifest =
            PackageManagerNativeService::new(missing_manifest).snapshot_authority();
        assert!(missing_manifest
            .staging_manager_package_data_identity(APK_IN_APEX_PACKAGE, &[0])
            .unwrap_err()
            .contains("manifest authority is not complete"));

        let mut missing_system_user =
            identity_snapshot(10_042, "default:targetSdkVersion=34", 321, true);
        let mut users = PackageUserStates::default();
        users.insert(10, PackageUserStateRegistry::default());
        missing_system_user.user_states = users;
        let missing_system_user =
            PackageManagerNativeService::new(missing_system_user).snapshot_authority();
        assert!(missing_system_user
            .staging_manager_package_data_identity(APK_IN_APEX_PACKAGE, &[10])
            .unwrap_err()
            .contains("missing system-user restrictions"));
    }

    #[test]
    fn staging_manager_package_data_identity_does_not_cache_previous_generation() {
        let service = PackageManagerNativeService::new(identity_snapshot(
            10_042,
            "default:targetSdkVersion=34",
            321,
            true,
        ));
        let authority = service.snapshot_authority();
        assert_eq!(
            authority
                .staging_manager_package_data_identity(APK_IN_APEX_PACKAGE, &[0, 11])
                .unwrap()
                .unwrap(),
            PackageStagingManagerDataIdentity {
                package_name: APK_IN_APEX_PACKAGE.to_owned(),
                installed_user_ids: vec![0, 11],
                app_id: 10_042,
                ce_data_inode: 321,
                se_info: "default:targetSdkVersion=34".to_owned(),
            }
        );

        {
            let mut snapshot = service.snapshot.write().unwrap();
            snapshot.generation += 1;
            snapshot.packages = identity_packages(10_043, "platform:targetSdkVersion=34");
            snapshot.settings = identity_settings(10_043);
            snapshot.user_states = identity_user_states(654);
        }

        assert_eq!(
            authority
                .staging_manager_package_data_identity(APK_IN_APEX_PACKAGE, &[0, 11])
                .unwrap()
                .unwrap(),
            PackageStagingManagerDataIdentity {
                package_name: APK_IN_APEX_PACKAGE.to_owned(),
                installed_user_ids: vec![0, 11],
                app_id: 10_043,
                ce_data_inode: 654,
                se_info: "platform:targetSdkVersion=34".to_owned(),
            }
        );
    }
}
