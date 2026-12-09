// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package-owned raw facts consumed by the API-34 SettingsProvider image.
//!
//! SettingsProvider retains every setting readability, mutation, AppOps, notification, and
//! moved-setting decision. This module only projects the PackageManager facts that the V2 image
//! callbacks previously obtained from `PackageManager`/`ApplicationInfo`.

use super::{PackageSnapshot, PackageSnapshotAuthority};
use crate::native_package_state::package_list::PER_USER_RANGE;
use crate::native_package_state::uid_state::is_sdk_sandbox_uid;
use std::fmt;
use std::sync::{Arc, RwLock, Weak};

const PLATFORM_PACKAGE_NAME: &str = "android";

#[derive(Clone)]
struct PackageSettingsProviderAuthorityIdentity(Weak<RwLock<PackageSnapshot>>);

impl fmt::Debug for PackageSettingsProviderAuthorityIdentity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PackageSettingsProviderAuthorityIdentity")
    }
}

impl PartialEq for PackageSettingsProviderAuthorityIdentity {
    fn eq(&self, other: &Self) -> bool {
        Weak::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for PackageSettingsProviderAuthorityIdentity {}

/// One generation-bound answer to SettingsProvider's package-to-UID ownership callback.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSettingsProviderUidOwnership {
    authority_identity: PackageSettingsProviderAuthorityIdentity,
    package_generation: u64,
    package_name: String,
    uid: u32,
    belongs_to_uid: bool,
}

impl PackageSettingsProviderUidOwnership {
    /// Nonzero Package generation used for the UID ownership decision.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    /// Exact package identity supplied by SettingsProvider.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Exact full Android UID supplied by SettingsProvider.
    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// `Computer.getPackagesForUid(uid)` membership for the fixed system-server caller.
    pub fn belongs_to_uid(&self) -> bool {
        self.belongs_to_uid
    }
}

/// Raw `PackageInfo`/`ApplicationInfo` facts required by SettingsProvider's V2 image.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageSettingsProviderPackageFacts {
    authority_identity: PackageSettingsProviderAuthorityIdentity,
    package_generation: u64,
    package_name: String,
    user_id: u32,
    uid: u32,
    target_sdk_version: u32,
    system_app: bool,
    signed_with_platform_key: bool,
    test_only: bool,
    instant_app: bool,
    privileged_app: bool,
    persistent: bool,
}

impl PackageSettingsProviderPackageFacts {
    /// Nonzero Package generation shared by every returned fact.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    /// Exact active Package setting name.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Android user used for PackageManager availability and instant-app state.
    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    /// Full per-user UID from Package settings.
    pub fn uid(&self) -> u32 {
        self.uid
    }

    /// Raw manifest target SDK version.
    pub fn target_sdk_version(&self) -> u32 {
        self.target_sdk_version
    }

    /// Raw `ApplicationInfo.isSystemApp()` fact.
    pub fn is_system_app(&self) -> bool {
        self.system_app
    }

    /// Exact current-signer equality with the platform package.
    pub fn is_signed_with_platform_key(&self) -> bool {
        self.signed_with_platform_key
    }

    /// Raw manifest `android:testOnly` fact.
    pub fn is_test_only(&self) -> bool {
        self.test_only
    }

    /// Raw per-user instant-app fact.
    pub fn is_instant_app(&self) -> bool {
        self.instant_app
    }

    /// Raw Package setting privileged-app fact.
    pub fn is_privileged_app(&self) -> bool {
        self.privileged_app
    }

    /// Raw ApplicationInfo persistent flag; classification remains in SettingsState.
    pub fn is_persistent(&self) -> bool {
        self.persistent
    }
}

/// Narrow live source over Package's single immutable snapshot authority.
#[derive(Clone)]
pub struct PackageSettingsProviderFactsSource {
    package: PackageSnapshotAuthority,
}

impl PackageSettingsProviderFactsSource {
    pub(crate) fn new(package: PackageSnapshotAuthority) -> Self {
        Self { package }
    }

    /// SettingsProvider's PackageManager.isDeviceUpgrading query uses the same boot decision.
    pub fn is_device_upgrading(&self) -> Result<bool, String> {
        self.package.is_device_upgrading()
    }

    /// System-user installed PackageInfo facts used by SettingsState's boot cache.
    /// Returns owned raw facts from one snapshot; no Settings policy or cache is retained here.
    pub fn boot_package_facts(
        &self,
    ) -> Result<(Option<String>, Vec<PackageSettingsProviderPackageFacts>), String> {
        let snapshot = self.package.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for Settings boot cache".to_owned()
        })?;
        let setup = super::permission_known_package_names(
            &snapshot,
            super::PackageKnownPackage::SetupWizard,
        )?
        .into_iter()
        .next();
        let user = snapshot
            .user_states
            .registry(0)
            .ok_or_else(|| "Settings boot cache has no system-user Package state".to_owned())?;
        let manifests = snapshot
            .manifests
            .as_ref()
            .ok_or_else(|| "Settings boot cache has no active Package manifests".to_owned())?;
        let mut packages = Vec::new();
        // getInstalledPackages(0) walks active APKs, not settings-only retained records.
        // The manifest index contains APKs only (no MATCH_APEX), like mPackages here.
        for (name, manifest) in manifests.packages() {
            if user.state(name).installed
                && !user.is_hidden(name)
                && !filter_settings_shared_library(&snapshot, name, manifest, 0)?
            {
                packages.push(package_facts(
                    &snapshot,
                    name,
                    0,
                    PackageSettingsProviderAuthorityIdentity(Arc::downgrade(
                        &self.package.snapshot,
                    )),
                )?);
            }
        }
        Ok((setup, packages))
    }

    /// ApplicationInfo UIDs from getInstalledPackages(MATCH_UNINSTALLED_PACKAGES, user).
    /// Retained settings-only packages also contribute their real appId, as in ComputerEngine.
    pub fn ssaid_package_uids(&self, user_id: u32) -> Result<Vec<u32>, String> {
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned for SSAID sync".to_owned())?;
        if snapshot.user_states.registry(user_id).is_none() {
            return Ok(Vec::new());
        }
        let manifests = snapshot
            .manifests
            .as_ref()
            .ok_or_else(|| "SSAID Package query has no manifest authority".to_owned())?;
        let mut uids = Vec::new();
        for (name, setting) in snapshot.settings.packages_in_array_map_order() {
            if let Some(manifest) = manifests.package(name) {
                if filter_settings_shared_library(&snapshot, name, manifest, user_id)? {
                    continue;
                }
            }
            let uid = user_id
                .checked_mul(PER_USER_RANGE)
                .and_then(|base| base.checked_add(setting.app_id()))
                .filter(|uid| *uid <= i32::MAX as u32 && setting.app_id() < PER_USER_RANGE)
                .ok_or_else(|| "SSAID package UID exceeds Android range".to_owned())?;
            uids.push(uid);
        }
        Ok(uids)
    }

    /// Resolves API-34 `getPackagesForUid` membership for SettingsProvider's system caller.
    ///
    /// Shared-UID members are checked independently for installation in the UID's user. Unknown,
    /// filtered, or unavailable packages return a generation-bound `false` rather than a guessed
    /// ownership relationship.
    pub fn package_belongs_to_uid(
        &self,
        package_name: &str,
        uid: u32,
    ) -> Result<PackageSettingsProviderUidOwnership, String> {
        validate_package_name(package_name)?;
        let snapshot = self.package.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for SettingsProvider UID ownership".to_owned()
        })?;
        if snapshot.generation == 0 {
            return Err("Package generation is zero for SettingsProvider UID ownership".to_owned());
        }
        let belongs_to_uid = package_belongs_to_uid(&snapshot, package_name, uid)?;
        Ok(PackageSettingsProviderUidOwnership {
            authority_identity: PackageSettingsProviderAuthorityIdentity(Arc::downgrade(
                &self.package.snapshot,
            )),
            package_generation: snapshot.generation,
            package_name: package_name.to_owned(),
            uid,
            belongs_to_uid,
        })
    }

    /// Resolves one installed and visible-to-system package's raw SettingsProvider V2 fields.
    /// Normal ApplicationInfo absence is distinct from an unavailable/inconsistent authority.
    pub fn package_facts(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<PackageSettingsProviderPackageFacts>, String> {
        validate_package_name(package_name)?;
        let snapshot = self.package.snapshot.read().map_err(|_| {
            "Package snapshot read lock poisoned for SettingsProvider package facts".to_owned()
        })?;
        if snapshot.generation == 0 {
            return Err("Package generation is zero for SettingsProvider facts".to_owned());
        }
        let Some(user) = snapshot.user_states.registry(user_id) else { return Ok(None); };
        if snapshot.settings.package(package_name).is_none()
            || !user.state(package_name).installed
            || user.is_hidden(package_name)
        {
            return Ok(None);
        }
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is unavailable for SettingsProvider facts".to_owned()
        })?;
        if snapshot.packages.package(package_name).is_none()
            && manifests.package(package_name).is_none()
        {
            return Ok(None);
        }
        package_facts(
            &snapshot,
            package_name,
            user_id,
            PackageSettingsProviderAuthorityIdentity(Arc::downgrade(&self.package.snapshot)),
        )
        .map(Some)
    }

    /// Revalidates a UID ownership answer against the same boot instance and live generation.
    pub fn uid_ownership_is_current(
        &self,
        projection: &PackageSettingsProviderUidOwnership,
    ) -> Result<bool, String> {
        self.generation_is_current(
            &projection.authority_identity,
            projection.package_generation,
        )
    }

    /// Revalidates package facts against the same boot instance and live Package generation.
    pub fn package_facts_are_current(
        &self,
        projection: &PackageSettingsProviderPackageFacts,
    ) -> Result<bool, String> {
        self.generation_is_current(
            &projection.authority_identity,
            projection.package_generation,
        )
    }

    fn generation_is_current(
        &self,
        identity: &PackageSettingsProviderAuthorityIdentity,
        generation: u64,
    ) -> Result<bool, String> {
        if generation == 0 || !Weak::ptr_eq(&identity.0, &Arc::downgrade(&self.package.snapshot)) {
            return Ok(false);
        }
        Ok(self
            .package
            .snapshot
            .read()
            .map_err(|_| {
                "Package snapshot read lock poisoned for SettingsProvider revalidation".to_owned()
            })?
            .generation
            == generation)
    }
}

// ComputerEngine.filterSharedLibPackage for getInstalledPackages(0), system UID/user zero.
// Keep both the library registry lookup and shared-UID dependency check in Package authority.
fn filter_settings_shared_library(
    snapshot: &PackageSnapshot,
    name: &str,
    manifest: &crate::native_package_state::manifest::PackageManifest,
    user_id: u32,
) -> Result<bool, String> {
    let declarations = [
        (
            manifest.static_shared_library_name.as_deref(),
            manifest.static_shared_library_version,
            false,
        ),
        (
            manifest.sdk_library_name.as_deref(),
            manifest.sdk_library_version_major,
            true,
        ),
    ];
    for (library, version, sdk) in declarations {
        let Some(library) = library else { continue; };
        let registry = snapshot.shared_libraries.as_ref().ok_or_else(|| {
            "Settings boot Package query has no shared-library authority".to_owned()
        })?;
        if registry.versioned(library, version).is_none() {
            continue;
        }
        let manifests = snapshot
            .manifests
            .as_ref()
            .ok_or_else(|| "Settings boot Package query has no manifest authority".to_owned())?;
        let mut visible = false;
        for (caller, caller_manifest) in manifests.packages() {
            let caller_uid = user_id
                .checked_mul(PER_USER_RANGE)
                .and_then(|base| base.checked_add(1000))
                .ok_or_else(|| "Settings Package caller UID overflow".to_owned())?;
            if !package_belongs_to_uid(snapshot, caller, caller_uid)? {
                continue;
            }
            let dependencies = if sdk {
                &caller_manifest.uses_sdk_libraries
            } else {
                &caller_manifest.uses_static_libraries
            };
            if caller == name
                || dependencies
                    .iter()
                    .any(|item| item.name == library && item.version == version)
            {
                visible = true;
                break;
            }
        }
        if !visible {
            return Ok(true);
        }
    }
    Ok(false)
}

fn package_belongs_to_uid(
    snapshot: &PackageSnapshot,
    package_name: &str,
    supplied_uid: u32,
) -> Result<bool, String> {
    let signed_uid = i32::try_from(supplied_uid)
        .map_err(|_| format!("Android UID {supplied_uid} exceeds the signed range"))?;
    let normalized_uid = if is_sdk_sandbox_uid(signed_uid) {
        snapshot
            .uid_owners
            .normalize_calling_uid(signed_uid)
            .map_err(|error| error.to_string())?
    } else {
        signed_uid
    };
    let normalized_uid = u32::try_from(normalized_uid)
        .map_err(|_| "Package UID normalization returned a negative UID".to_owned())?;
    let user_id = normalized_uid / PER_USER_RANGE;
    let app_id = normalized_uid % PER_USER_RANGE;
    let Some(user) = snapshot.user_states.registry(user_id) else {
        return Ok(false);
    };
    let (Some(setting), Some(package)) = (
        snapshot.settings.package(package_name),
        snapshot.packages.package(package_name),
    ) else {
        return Ok(false);
    };
    if setting.app_id() >= PER_USER_RANGE || package.app_id() != setting.app_id() {
        return Err(format!(
            "Package UID authority is inconsistent for {package_name:?}"
        ));
    }
    Ok(setting.app_id() == app_id && user.state(package_name).installed)
}

fn package_facts(
    snapshot: &PackageSnapshot,
    package_name: &str,
    user_id: u32,
    authority_identity: PackageSettingsProviderAuthorityIdentity,
) -> Result<PackageSettingsProviderPackageFacts, String> {
    if snapshot.generation == 0 {
        return Err("Package generation is zero for SettingsProvider facts".to_owned());
    }
    let user = snapshot
        .user_states
        .registry(user_id)
        .ok_or_else(|| format!("Android user {user_id} has no Package state"))?;
    let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
        "Package manifest authority is unavailable for SettingsProvider facts".to_owned()
    })?;
    let setting = snapshot
        .settings
        .package(package_name)
        .ok_or_else(|| format!("SettingsProvider package {package_name:?} is absent"))?;
    let package = snapshot.packages.package(package_name).ok_or_else(|| {
        format!("SettingsProvider package {package_name:?} has no runtime record")
    })?;
    let manifest = manifests.package(package_name).ok_or_else(|| {
        format!("SettingsProvider package {package_name:?} has no active manifest")
    })?;
    let state = user.state(package_name);
    if !state.installed || user.is_hidden(package_name) {
        return Err(format!(
            "SettingsProvider package {package_name:?} is unavailable for user {user_id}"
        ));
    }
    if setting.app_id() >= PER_USER_RANGE
        || package.app_id() != setting.app_id()
        || package.version_code != setting.version_code()
        || setting.version_code() != manifest.version_code
    {
        return Err(format!(
            "SettingsProvider package {package_name:?} has inconsistent identity or version facts"
        ));
    }
    let uid = user_id
        .checked_mul(PER_USER_RANGE)
        .and_then(|base| base.checked_add(setting.app_id()))
        .ok_or_else(|| "SettingsProvider package UID overflow".to_owned())?;
    let target_sdk_version = u32::try_from(manifest.target_sdk_version)
        .map_err(|_| format!("package {package_name:?} has a negative target SDK"))?;
    let platform = snapshot
        .settings
        .package(PLATFORM_PACKAGE_NAME)
        .ok_or_else(|| {
            "Package platform signing authority is unavailable for SettingsProvider facts"
                .to_owned()
        })?;
    let signed_with_platform_key =
        package_name == PLATFORM_PACKAGE_NAME || platform.signatures_match_exactly(setting);
    let system_app = setting.is_system();
    Ok(PackageSettingsProviderPackageFacts {
        authority_identity,
        package_generation: snapshot.generation,
        package_name: package_name.to_owned(),
        user_id,
        uid,
        target_sdk_version,
        system_app,
        signed_with_platform_key,
        test_only: manifest.test_only,
        instant_app: state.instant_app,
        privileged_app: setting.is_privileged(),
        persistent: manifest.persistent,
    })
}

fn validate_package_name(package_name: &str) -> Result<(), String> {
    if package_name.is_empty() || package_name.as_bytes().contains(&0) {
        Err("SettingsProvider Package query has invalid package identity".to_owned())
    } else {
        Ok(())
    }
}
