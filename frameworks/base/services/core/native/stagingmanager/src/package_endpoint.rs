// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/StagingManager.java
// Copyright (C) 2018 The Android Open Source Project

//! Production Package/User endpoint for Android 14's `StagingManager`.
//!
//! Package retains the boot-scan result and all package-state facts; User retains the current
//! cached user-ID projection.  This endpoint holds only cloneable authority handles and forwards
//! every operation live, without a Package/User cache or a second snapshot.

use native_package_service::{PackageSnapshotAuthority, PackageStagingManagerDataIdentity};
use native_staging_manager::{PackageDataIdentity, StagingManagerPackageEndpoint};
use native_user_client::UserSnapshotAuthority;
use std::sync::Arc;

/// Thin internal seam over the two existing owner authorities.
///
/// The production implementation below retains authority handles only. The seam exists solely to
/// exercise forwarding, signed conversions, and freshness without manufacturing Package/User
/// state in StagingManager tests.
trait PackageUserBackend: Send + Sync {
    fn ensure_ready(&self) -> Result<(), String>;
    fn user_ids(&self) -> Result<Vec<u32>, String>;
    fn apk_in_apex_install_error(&self, apex_package_name: &str) -> Result<Option<String>, String>;
    fn apks_in_apex(&self, apex_package_name: &str) -> Result<Vec<String>, String>;
    fn package_data_identity(
        &self,
        package_name: &str,
        all_user_ids: &[u32],
    ) -> Result<Option<PackageStagingManagerDataIdentity>, String>;
}

struct NativePackageUserBackend {
    package: PackageSnapshotAuthority,
    users: UserSnapshotAuthority,
}

impl PackageUserBackend for NativePackageUserBackend {
    fn ensure_ready(&self) -> Result<(), String> {
        self.package.staging_manager_ensure_ready()
    }

    fn user_ids(&self) -> Result<Vec<u32>, String> {
        self.users.get_user_ids()
    }

    fn apk_in_apex_install_error(&self, apex_package_name: &str) -> Result<Option<String>, String> {
        self.package
            .staging_manager_apk_in_apex_install_error(apex_package_name)
    }

    fn apks_in_apex(&self, apex_package_name: &str) -> Result<Vec<String>, String> {
        self.package.staging_manager_apks_in_apex(apex_package_name)
    }

    fn package_data_identity(
        &self,
        package_name: &str,
        all_user_ids: &[u32],
    ) -> Result<Option<PackageStagingManagerDataIdentity>, String> {
        self.package
            .staging_manager_package_data_identity(package_name, all_user_ids)
    }
}

/// Production `StagingManagerPackageEndpoint` over the one Package and User authority pair.
///
/// Construct this from the published `PackageSnapshotAuthority` and `UserSnapshotAuthority` in
/// system-server composition. The endpoint retains neither results nor a generation token: every
/// method synchronously reaches the owner that holds the relevant lock and current generation.
pub struct NativeStagingManagerPackageEndpoint {
    backend: Arc<dyn PackageUserBackend>,
}

impl NativeStagingManagerPackageEndpoint {
    /// Creates the endpoint over the existing Package and User local authorities.
    pub fn new(package: PackageSnapshotAuthority, users: UserSnapshotAuthority) -> Self {
        Self {
            backend: Arc::new(NativePackageUserBackend { package, users }),
        }
    }

    #[cfg(test)]
    fn with_backend(backend: Arc<dyn PackageUserBackend>) -> Self {
        Self { backend }
    }
}

impl StagingManagerPackageEndpoint for NativeStagingManagerPackageEndpoint {
    fn ensure_ready(&self) -> Result<(), String> {
        self.backend
            .ensure_ready()
            .map_err(|error| format!("Package staging authority is not ready: {error}"))?;
        self.all_user_ids().map(|_| ())
    }

    fn all_user_ids(&self) -> Result<Vec<i32>, String> {
        self.backend
            .user_ids()
            .map_err(|error| format!("User getUserIds failed: {error}"))?
            .into_iter()
            .map(staging_user_id)
            .collect()
    }

    fn apk_in_apex_install_error(&self, apex_package_name: &str) -> Result<Option<String>, String> {
        self.backend
            .apk_in_apex_install_error(apex_package_name)
            .map_err(|error| {
                format!("Package getApkInApexInstallError({apex_package_name:?}) failed: {error}")
            })
    }

    fn apks_in_apex(&self, apex_package_name: &str) -> Result<Vec<String>, String> {
        self.backend
            .apks_in_apex(apex_package_name)
            .map_err(|error| {
                format!("Package getApksInApex({apex_package_name:?}) failed: {error}")
            })
    }

    fn package_data_identity(
        &self,
        package_name: &str,
        all_user_ids: &[i32],
    ) -> Result<Option<PackageDataIdentity>, String> {
        let package_user_ids = all_user_ids
            .iter()
            .copied()
            .map(package_user_id)
            .collect::<Result<Vec<_>, _>>()?;
        let identity = self
            .backend
            .package_data_identity(package_name, &package_user_ids)
            .map_err(|error| {
                format!("Package data identity for {package_name:?} failed: {error}")
            })?;
        identity
            .map(|identity| staging_data_identity(package_name, identity))
            .transpose()
    }
}

fn staging_user_id(user_id: u32) -> Result<i32, String> {
    i32::try_from(user_id)
        .map_err(|_| format!("Android user ID {user_id} exceeds StagingManager's signed range"))
}

fn package_user_id(user_id: i32) -> Result<u32, String> {
    u32::try_from(user_id)
        .map_err(|_| format!("StagingManager received negative Android user ID {user_id}"))
}

fn staging_data_identity(
    requested_package_name: &str,
    identity: PackageStagingManagerDataIdentity,
) -> Result<PackageDataIdentity, String> {
    if identity.package_name != requested_package_name {
        return Err(format!(
            "Package data identity name mismatch: requested {requested_package_name:?}, received {:?}",
            identity.package_name
        ));
    }
    if identity.se_info.is_empty() {
        return Err(format!(
            "Package data identity for {requested_package_name:?} has an empty seInfo"
        ));
    }
    let installed_user_ids = identity
        .installed_user_ids
        .into_iter()
        .map(staging_user_id)
        .collect::<Result<Vec<_>, _>>()?;
    let app_id = i32::try_from(identity.app_id).map_err(|_| {
        format!(
            "Package appId {} for {requested_package_name:?} exceeds StagingManager's signed range",
            identity.app_id
        )
    })?;
    Ok(PackageDataIdentity {
        package_name: identity.package_name,
        installed_user_ids,
        app_id,
        ce_data_inode: identity.ce_data_inode,
        se_info: identity.se_info,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct FakePackageUser {
        user_ids: Mutex<Vec<u32>>,
        readiness: Mutex<VecDeque<Result<(), String>>>,
        identities: Mutex<VecDeque<Result<Option<PackageStagingManagerDataIdentity>, String>>>,
        calls: Mutex<Vec<String>>,
        identity_user_ids: Mutex<Vec<Vec<u32>>>,
    }

    impl PackageUserBackend for FakePackageUser {
        fn ensure_ready(&self) -> Result<(), String> {
            self.calls.lock().unwrap().push("package_ready".to_owned());
            self.readiness.lock().unwrap().pop_front().unwrap_or(Ok(()))
        }

        fn user_ids(&self) -> Result<Vec<u32>, String> {
            self.calls.lock().unwrap().push("users".to_owned());
            Ok(self.user_ids.lock().unwrap().clone())
        }

        fn apk_in_apex_install_error(
            &self,
            _apex_package_name: &str,
        ) -> Result<Option<String>, String> {
            Ok(None)
        }

        fn apks_in_apex(&self, apex_package_name: &str) -> Result<Vec<String>, String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("apks:{apex_package_name}"));
            Ok(Vec::new())
        }

        fn package_data_identity(
            &self,
            package_name: &str,
            all_user_ids: &[u32],
        ) -> Result<Option<PackageStagingManagerDataIdentity>, String> {
            self.calls
                .lock()
                .unwrap()
                .push(format!("identity:{package_name}"));
            self.identity_user_ids
                .lock()
                .unwrap()
                .push(all_user_ids.to_vec());
            self.identities
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or(Ok(None))
        }
    }

    fn identity(
        package_name: &str,
        installed_user_ids: Vec<u32>,
        app_id: u32,
        ce_data_inode: i64,
        se_info: &str,
    ) -> PackageStagingManagerDataIdentity {
        PackageStagingManagerDataIdentity {
            package_name: package_name.to_owned(),
            installed_user_ids,
            app_id,
            ce_data_inode,
            se_info: se_info.to_owned(),
        }
    }

    #[test]
    fn package_data_identity_does_not_cache_a_previous_package_generation() {
        let backend = Arc::new(FakePackageUser::default());
        backend.identities.lock().unwrap().extend([
            Ok(Some(identity(
                "com.example.first",
                vec![0],
                10_042,
                321,
                "default:targetSdkVersion=34",
            ))),
            Ok(Some(identity(
                "com.example.first",
                vec![0],
                10_043,
                654,
                "platform:targetSdkVersion=34",
            ))),
        ]);
        let endpoint = NativeStagingManagerPackageEndpoint::with_backend(backend.clone());

        assert_eq!(
            endpoint
                .package_data_identity("com.example.first", &[0])
                .unwrap(),
            Some(PackageDataIdentity {
                package_name: "com.example.first".to_owned(),
                installed_user_ids: vec![0],
                app_id: 10_042,
                ce_data_inode: 321,
                se_info: "default:targetSdkVersion=34".to_owned(),
            })
        );
        assert_eq!(
            endpoint
                .package_data_identity("com.example.first", &[0])
                .unwrap()
                .unwrap()
                .app_id,
            10_043
        );
        assert_eq!(
            backend.identity_user_ids.lock().unwrap().clone(),
            vec![vec![0], vec![0]]
        );
    }

    #[test]
    fn readiness_checks_user_only_after_explicit_package_readiness() {
        let backend = Arc::new(FakePackageUser::default());
        backend
            .readiness
            .lock()
            .unwrap()
            .push_back(Err("APK-in-APEX boot scan result is incomplete".to_owned()));
        let endpoint = NativeStagingManagerPackageEndpoint::with_backend(backend.clone());

        assert!(endpoint
            .ensure_ready()
            .unwrap_err()
            .contains("Package staging authority is not ready"));
        assert_eq!(
            backend.calls.lock().unwrap().clone(),
            vec!["package_ready".to_owned()]
        );

        let backend = Arc::new(FakePackageUser::default());
        backend
            .readiness
            .lock()
            .unwrap()
            .push_back(Err("Package manifest authority is incomplete".to_owned()));
        let endpoint = NativeStagingManagerPackageEndpoint::with_backend(backend.clone());

        assert!(endpoint
            .ensure_ready()
            .unwrap_err()
            .contains("Package staging authority is not ready"));
        assert_eq!(
            backend.calls.lock().unwrap().clone(),
            vec!["package_ready".to_owned()]
        );

        let backend = Arc::new(FakePackageUser::default());
        *backend.user_ids.lock().unwrap() = vec![u32::MAX];
        let endpoint = NativeStagingManagerPackageEndpoint::with_backend(backend.clone());

        assert!(endpoint
            .ensure_ready()
            .unwrap_err()
            .contains("exceeds StagingManager's signed range"));
        assert_eq!(
            backend.calls.lock().unwrap().clone(),
            vec!["package_ready".to_owned(), "users".to_owned()]
        );
    }

    #[test]
    fn fails_closed_on_signed_identity_conversion_or_inconsistent_package_response() {
        let backend = Arc::new(FakePackageUser::default());
        *backend.user_ids.lock().unwrap() = vec![u32::MAX];
        let endpoint = NativeStagingManagerPackageEndpoint::with_backend(backend.clone());
        assert!(endpoint
            .all_user_ids()
            .unwrap_err()
            .contains("exceeds StagingManager's signed range"));
        assert!(endpoint
            .package_data_identity("com.example.package", &[-1])
            .unwrap_err()
            .contains("negative Android user ID"));
        assert!(backend.identity_user_ids.lock().unwrap().is_empty());

        *backend.user_ids.lock().unwrap() = vec![0];
        backend
            .identities
            .lock()
            .unwrap()
            .push_back(Ok(Some(identity(
                "com.example.other",
                vec![0],
                10_042,
                1,
                "default:targetSdkVersion=34",
            ))));
        assert!(endpoint
            .package_data_identity("com.example.package", &[0])
            .unwrap_err()
            .contains("name mismatch"));
    }
}
