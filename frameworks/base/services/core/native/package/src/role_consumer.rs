// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow Package facts consumed by the Native RoleService Binder policy.
//!
//! Role does not cache package identity or visibility. Each decision executes under one Package
//! snapshot read lock and retains PackageManager's installed/instant/AppsFilter ownership.

use super::PackageSnapshotAuthority;
use native_framework::native_intent::Intent;
use crate::native_package_state::component_resolver::{
    ComponentQuery, ComponentResolver, MATCH_DEFAULT_ONLY, MATCH_DIRECT_BOOT_AWARE,
    MATCH_DIRECT_BOOT_UNAWARE,
};
use crate::native_package_state::manifest::ComponentKind;
#[cfg(target_os = "android")]
use crate::native_package_state::package_boot_facts::current_mock_package_upgrade;
use crate::native_package_state::package_list::PER_USER_RANGE;
use crate::native_package_state::visibility::PackageVisibility;

const SYSTEM_UID: i32 = 1_000;
const ACTION_MAIN: &str = "android.intent.action.MAIN";
const CATEGORY_HOME: &str = "android.intent.category.HOME";
const ACTION_SETTINGS: &str = "android.settings.SETTINGS";

impl PackageSnapshotAuthority {
    /// Original PMS upgrade decision, shared by the controller Binder and local Role adapter.
    pub fn is_device_upgrading(&self) -> Result<bool, String> {
        let upgrading = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for upgrade query".to_owned())?
            .device_upgrading
            .ok_or_else(|| "Package boot upgrade classification is not complete".to_owned())?;
        if upgrading {
            return Ok(true);
        }
        #[cfg(target_os = "android")]
        let mock_upgrade = current_mock_package_upgrade().unwrap_or(false);
        #[cfg(not(target_os = "android"))]
        let mock_upgrade = false;
        Ok(mock_upgrade)
    }
}

/// Package's narrow live source for RoleService's legacy migration facts.
///
/// This handle owns no Role state or cache.  Every call enters the same Package snapshot or
/// mutation authority used by the PMS Binder surface, so Integration can implement
/// `RoleLegacyPackageSource` without importing Role into this crate.
#[derive(Clone)]
pub struct NativeRoleLegacyPackageAdapter {
    package: PackageSnapshotAuthority,
}

impl NativeRoleLegacyPackageAdapter {
    pub(crate) fn new(package: PackageSnapshotAuthority) -> Self {
        Self { package }
    }

    /// Mirrors `PackageManagerService.isDeviceUpgrading()`.
    ///
    /// The partition-fingerprint result is captured by Package's completed boot transaction;
    /// the documented test property remains a current bionic-property read, just as AOSP's
    /// `SystemProperties.getBoolean("persist.pm.mock-upgrade", false)` is not a boot cache.
    pub fn is_device_upgrading(&self) -> Result<bool, String> {
        self.package.is_device_upgrading()
    }

    /// Mirrors the one-shot `PackageManagerInternal.removeLegacyDefaultBrowserPackageName`.
    ///
    /// The Java method only changes PMS's in-memory Settings map under `mLock`; it does not
    /// schedule a new writer.  Native likewise changes only the preserved live snapshot under
    /// Package's mutation lock.  Existing normal settings/restrictions write or shutdown paths
    /// later serialize that same snapshot, without creating a Role-owned persistence queue.
    pub fn remove_legacy_default_browser_package_name(
        &self,
        user_id: u32,
    ) -> Result<Option<String>, String> {
        self.package.mutation_lock.with_lock(|| {
            let mut snapshot = self.package.snapshot.write().map_err(|_| {
                "Package snapshot write lock poisoned for Role legacy browser migration".to_owned()
            })?;

            // `Settings.readLPw()` applies the old system-user schema before
            // `readPackageRestrictionsLPr()`, so a per-user record (including a malformed null
            // value) overrides the old global value.  Removing both physical sources is needed
            // because Java subsequently writes only its current map, never the old schema.
            let per_user = snapshot
                .user_states
                .registry_mut(user_id)
                .and_then(|state| state.take_legacy_default_browser_package_name());
            let old_system_user = (user_id == 0)
                .then(|| snapshot.settings.take_legacy_default_browser_package_name())
                .flatten();
            let changed = per_user.is_some() || old_system_user.is_some();
            if changed {
                snapshot.generation = snapshot
                    .generation
                    .checked_add(1)
                    .ok_or_else(|| "Package snapshot generation overflow".to_owned())?;
                snapshot.on_computer_state_changed();
            }
            Ok(per_user.or(old_system_user).flatten())
        })
    }

    /// Mirrors Role's `resolveActivityAsUser(ACTION_MAIN + CATEGORY_HOME,`
    /// `MATCH_DEFAULT_ONLY | MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE, userId)`.
    pub fn resolve_default_home_package(&self, user_id: u32) -> Result<Option<String>, String> {
        self.resolve_default_activity_package(ACTION_MAIN, Some(CATEGORY_HOME), user_id, "Home")
    }

    /// Mirrors Role's `resolveActivityAsUser(Settings.ACTION_SETTINGS,`
    /// `MATCH_DEFAULT_ONLY | MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE, userId)`.
    pub fn resolve_settings_package(&self, user_id: u32) -> Result<Option<String>, String> {
        self.resolve_default_activity_package(ACTION_SETTINGS, None, user_id, "Settings")
    }

    fn resolve_default_activity_package(
        &self,
        action: &str,
        category: Option<&str>,
        user_id: u32,
        label: &str,
    ) -> Result<Option<String>, String> {
        let snapshot = self.package.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for Role legacy activity resolution".to_owned()
        })?;
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for Role legacy activity resolution"
                .to_owned()
        })?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
            "Package AppsFilter authority is not complete for Role legacy activity resolution"
                .to_owned()
        })?;
        let mut intent = Intent::with_action(action);
        if let Some(category) = category {
            intent.add_category(category);
        }
        let components = ComponentResolver::new(
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            apps_filter,
        )
        .query(&ComponentQuery {
            intent: intent.query(),
            kind: ComponentKind::Activity,
            flags: MATCH_DEFAULT_ONLY | MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE,
            user_id,
            calling_uid: SYSTEM_UID,
        });
        role_legacy_resolved_package(&components, label)
    }
}

/// Returns only a Package resolver result that is independent of absent preferred-activity and
/// ResolverActivity authority.  Picking the lexical component-resolver tie breaker would change
/// `ResolveIntentHelper.chooseBestActivity()` semantics, so an unresolved equal-precedence list
/// is a fail-closed Package readiness error rather than a fabricated legacy holder.
fn role_legacy_resolved_package(
    components: &[crate::native_package_state::component_resolver::ResolvedComponent],
    label: &str,
) -> Result<Option<String>, String> {
    super::resolve_intent_helper::choose_direct_activity(components, label)
        .map(|component| component.map(|component| component.package_name.clone()))
}

impl PackageSnapshotAuthority {
    /// Returns the narrow Role legacy source over this exact live Package authority.
    pub fn role_legacy_package_adapter(&self) -> NativeRoleLegacyPackageAdapter {
        NativeRoleLegacyPackageAdapter::new(self.clone())
    }

    /// Mirrors RoleService's `getPackagesForUid` first package plus `isInstantApp` check.
    pub fn role_uid_is_instant_app(&self, uid: u32) -> Result<bool, String> {
        let user_id = uid / PER_USER_RANGE;
        let app_id = uid % PER_USER_RANGE;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let Some(package_name) = snapshot
            .packages
            .packages_for_app_id(app_id)
            .iter()
            .find(|package_name| {
                snapshot.packages.package(package_name).is_some()
                    && snapshot.settings.package(package_name).is_some()
                    && snapshot
                        .user_states
                        .state(user_id, package_name)
                        .map(|state| state.installed)
                        .unwrap_or(false)
            })
        else {
            return Ok(false);
        };
        Ok(snapshot
            .user_states
            .state(user_id, package_name)
            .map(|state| state.instant_app)
            .unwrap_or(false))
    }

    /// Mirrors `PackageUtils.canCallingOrSelfPackageQuery` for a target user context.
    pub fn role_can_query_package(
        &self,
        calling_uid: u32,
        package_name: &str,
        target_user_id: u32,
    ) -> Result<bool, String> {
        let calling_uid = i32::try_from(calling_uid)
            .map_err(|_| format!("Binder calling UID {calling_uid} exceeds Android range"))?;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if snapshot.packages.package(package_name).is_none()
            || snapshot.settings.package(package_name).is_none()
            || !snapshot
                .user_states
                .state(target_user_id, package_name)
                .map(|state| state.installed)
                .unwrap_or(false)
        {
            return Ok(false);
        }
        let manifests = snapshot
            .manifests
            .as_ref()
            .ok_or_else(|| "Package manifest authority is not complete for Role".to_owned())?;
        let apps_filter = snapshot
            .apps_filter
            .as_ref()
            .ok_or_else(|| "Package AppsFilter authority is not complete for Role".to_owned())?;
        let visibility = PackageVisibility::new(
            &snapshot.packages,
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            &snapshot.uid_owners,
            apps_filter,
            &snapshot.visibility_state,
        );
        visibility
            .filter_app_access(package_name, calling_uid, target_user_id, true)
            .map(|filtered| !filtered)
            .map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{PackageManagerNativeService, PackageSnapshot};
    use crate::native_package_state::apps_filter::{AppsFilterConfig, AppsFilterState};
    use crate::native_package_state::features::FeatureRegistry;
    use crate::native_package_state::manifest::{PackageManifest, PackageManifestRegistry};
    use crate::native_package_state::package_list::PackageRegistry;
    use crate::native_package_state::settings::PackageSettingsRegistry;
    use crate::native_package_state::uid_state::UidOwnerRegistry;
    use crate::native_package_state::user_state::{PackageUserStateRegistry, PackageUserStates};
    use crate::native_package_state::visibility::PackageVisibilityState;

    fn authority() -> PackageSnapshotAuthority {
        let packages = PackageRegistry::parse(
            concat!(
                "com.example.caller 10043 0 /data/caller default:targetSdkVersion=34 none 0 1 0 @system\n",
                "com.example.sms 10044 0 /data/sms default:targetSdkVersion=34 none 0 1 0 @system\n",
                "com.example.instant 10045 0 /data/instant default:targetSdkVersion=34 none 0 1 0 @system\n",
            )
            .as_bytes(),
        )
        .unwrap();
        let settings = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.example.caller" codePath="/data/caller"
                    publicFlags="0" privateFlags="0" userId="10043"/>
                <package name="com.example.sms" codePath="/data/sms"
                    publicFlags="0" privateFlags="0" userId="10044"/>
                <package name="com.example.instant" codePath="/data/instant"
                    publicFlags="0" privateFlags="0" userId="10045"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        let mut manifests = PackageManifestRegistry::default();
        let caller = PackageManifest {
            package_name: "com.example.caller".to_owned(),
            ..PackageManifest::default()
        };
        manifests.insert(caller).unwrap();
        manifests
            .insert(PackageManifest {
                package_name: "com.example.sms".to_owned(),
                ..PackageManifest::default()
            })
            .unwrap();
        manifests
            .insert(PackageManifest {
                package_name: "com.example.instant".to_owned(),
                ..PackageManifest::default()
            })
            .unwrap();
        let apps_filter = AppsFilterState::build(
            &packages,
            &settings,
            &manifests,
            AppsFilterConfig::default(),
        )
        .unwrap();
        let mut users = PackageUserStates::default();
        users.insert(
            0,
            PackageUserStateRegistry::parse(
                br#"<package-restrictions>
                    <pkg name="com.example.caller"/>
                    <pkg name="com.example.sms"/>
                    <pkg name="com.example.instant" instant-app="true"/>
                </package-restrictions>"#
                    .as_slice(),
            )
            .unwrap(),
        );
        PackageManagerNativeService::new(
            PackageSnapshot::with_settings(packages, settings, FeatureRegistry::default())
                .with_runtime_state(users, UidOwnerRegistry::default())
                .with_visibility_policy(manifests, apps_filter, PackageVisibilityState::default()),
        )
        .snapshot_authority()
    }

    #[test]
    fn instant_uid_and_sms_visibility_stay_package_owned() {
        let authority = authority();
        assert!(authority.role_uid_is_instant_app(10_045).unwrap());
        assert!(!authority.role_uid_is_instant_app(10_043).unwrap());
        assert!(!authority.role_uid_is_instant_app(10_099).unwrap());

        assert!(!authority
            .role_can_query_package(10_043, "com.example.sms", 0)
            .unwrap());
        assert!(authority
            .role_can_query_package(10_044, "com.example.sms", 0)
            .unwrap());
        assert!(!authority
            .role_can_query_package(10_043, "missing", 0)
            .unwrap());
    }
}
