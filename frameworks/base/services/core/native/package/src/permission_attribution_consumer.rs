// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow Package/Voice snapshot facts consumed by Permission attribution registration.
//!
//! Package retains active-package, appId, install-state, and UID composition semantics. The
//! hotword mapping is a typed snapshot published by VoiceInteraction/ActivityManager; Permission
//! does not substitute Package's broader isolated-caller normalization for that exact mapping.

use super::PackageSnapshotAuthority;
use crate::native_package_state::package_list::PER_USER_RANGE;

/// Package facts consumed by Permission's `checkUidPermission` implementation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PermissionUidPackageIdentity {
    /// Package/shared-user appId.
    pub app_id: u32,
    /// Whether this full UID is installed as an instant application for its user.
    pub instant_app: bool,
}

impl PackageSnapshotAuthority {
    /// Mirrors `PackageManagerInternal.getPackage(uid)` plus instant-app lookup for Permission.
    pub fn permission_uid_package_identity(
        &self,
        uid: u32,
    ) -> Result<Option<PermissionUidPackageIdentity>, String> {
        let user_id = uid / PER_USER_RANGE;
        let app_id = uid % PER_USER_RANGE;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let package_names = snapshot.packages.packages_for_app_id(app_id);
        if !package_names.iter().any(|name| {
            snapshot.packages.package(name).is_some() && snapshot.settings.package(name).is_some()
        }) {
            return Ok(None);
        }
        let instant_app = package_names.iter().any(|name| {
            snapshot
                .user_states
                .state(user_id, name)
                .map(|state| state.installed && state.instant_app)
                .unwrap_or(false)
        });
        Ok(Some(PermissionUidPackageIdentity {
            app_id,
            instant_app,
        }))
    }

    /// Mirrors the local `PackageManagerInternal.getPackageUid(name, 0, user)` call made by
    /// `PermissionManagerService.AttributionSourceRegistry`.
    ///
    /// The local-service implementation uses `SYSTEM_UID` as its filter identity and does not run
    /// the public cross-user or user-existence wrapper. Consequently, an absent explicit user
    /// restriction observes PackageUserState's installed-by-default value, just as AOSP does.
    pub fn permission_attribution_package_uid(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<u32>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let Some(setting) = snapshot.settings.package(package_name) else {
            return Ok(None);
        };
        if snapshot.packages.package(package_name).is_none()
            || !snapshot
                .user_states
                .state(user_id, package_name)
                .unwrap_or_default()
                .installed
        {
            return Ok(None);
        }
        user_id
            .checked_mul(PER_USER_RANGE)
            .and_then(|base| base.checked_add(setting.app_id()))
            .map(Some)
            .ok_or_else(|| format!("UID overflow for user {user_id} package {package_name:?}"))
    }

    /// Mirrors AttributionSourceRegistry's VoiceInteraction `resolveUid` special case.
    pub fn permission_attribution_resolve_hotword_uid(&self, uid: u32) -> Result<u32, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed Binder range"))?;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        u32::try_from(snapshot.uid_owners.resolve_hotword_uid(uid))
            .map_err(|_| format!("resolved hotword UID for {uid} is negative"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{PackageManagerNativeService, PackageSnapshot};
    use crate::native_package_state::features::FeatureRegistry;
    use crate::native_package_state::package_list::PackageRegistry;
    use crate::native_package_state::settings::PackageSettingsRegistry;
    use crate::native_package_state::uid_state::UidOwnerRegistry;
    use crate::native_package_state::user_state::{PackageUserStateRegistry, PackageUserStates};

    fn authority() -> PackageSnapshotAuthority {
        let packages = PackageRegistry::parse(
            concat!(
                "com.example.source 10043 0 /data/source default:targetSdkVersion=34 none 0 1 0 @system\n",
                "com.example.other 10044 0 /data/other default:targetSdkVersion=34 none 0 1 0 @system\n",
            )
            .as_bytes(),
        )
        .unwrap();
        let settings = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.example.source" codePath="/data/source"
                    publicFlags="0" privateFlags="0" userId="10043"/>
                <package name="com.example.other" codePath="/data/other"
                    publicFlags="0" privateFlags="0" userId="10044"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        let mut users = PackageUserStates::default();
        users.insert(0, PackageUserStateRegistry::default());
        users.insert(
            10,
            PackageUserStateRegistry::parse(
                br#"<package-restrictions><pkg name="com.example.source" inst="false"/></package-restrictions>"#
                    .as_slice(),
            )
            .unwrap(),
        );
        let mut owners = UidOwnerRegistry::default();
        owners.add_isolated_uid(99_123, 10_043).unwrap();
        owners.set_hotword_detection_uid(Some(99_123)).unwrap();
        PackageManagerNativeService::new(
            PackageSnapshot::with_settings(packages, settings, FeatureRegistry::default())
                .with_runtime_state(users, owners),
        )
        .snapshot_authority()
    }

    #[test]
    fn package_uid_uses_system_local_service_install_semantics() {
        let authority = authority();
        assert_eq!(
            authority.permission_uid_package_identity(10_043).unwrap(),
            Some(PermissionUidPackageIdentity {
                app_id: 10_043,
                instant_app: false,
            })
        );
        assert_eq!(
            authority.permission_uid_package_identity(10_099).unwrap(),
            None
        );
        assert_eq!(
            authority
                .permission_attribution_package_uid("com.example.source", 0)
                .unwrap(),
            Some(10_043)
        );
        assert_eq!(
            authority
                .permission_attribution_package_uid("com.example.source", 10)
                .unwrap(),
            None
        );
        assert_eq!(
            authority
                .permission_attribution_package_uid("com.example.source", 20)
                .unwrap(),
            Some(2_010_043)
        );
        assert_eq!(
            authority
                .permission_attribution_package_uid("missing", 0)
                .unwrap(),
            None
        );
    }

    #[test]
    fn only_the_active_hotword_isolated_uid_resolves() {
        let authority = authority();
        assert_eq!(
            authority
                .permission_attribution_resolve_hotword_uid(99_123)
                .unwrap(),
            10_043
        );
        assert_eq!(
            authority
                .permission_attribution_resolve_hotword_uid(99_124)
                .unwrap(),
            99_124
        );
    }
}
