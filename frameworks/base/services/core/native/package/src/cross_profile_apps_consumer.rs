// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow Package facts consumed by the Native CrossProfileApps authority.
//!
//! This module intentionally has no dependency on CrossProfileApps, User, Permission, AppOps,
//! ActivityManager, or DevicePolicy.  It exposes only live PackageManager/PackageManagerInternal
//! observations, leaving SystemServer to combine the receiver query's required User direct-Boot
//! fact and the Permission-owned app-op-permission index in its thin consumer adapter.

use super::{PackageSnapshot, PackageSnapshotAuthority};
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_intent::{ComponentName, Intent};
use crate::native_package_state::component_resolver::{
    ComponentQuery, ComponentResolver, ResolvedComponent, MATCH_DIRECT_BOOT_AWARE,
    MATCH_DIRECT_BOOT_UNAWARE, MATCH_INSTANT,
};
use crate::native_package_state::manifest::ComponentKind;
use crate::native_package_state::package_list::PER_USER_RANGE;
use crate::native_package_state::visibility::PackageVisibility;

const SYSTEM_UID: i32 = 1_000;

/// User-owned direct-Boot result required by the flags-zero public receiver query.
///
/// `ApplicationPackageManager.queryBroadcastReceiversAsUser(..., 0, user)` reaches
/// `ComputerEngine.updateFlagsForComponent`, which chooses one of these values from
/// `UserManagerInternal.isUserUnlockingOrUnlocked`.  Package accepts the already-live result;
/// it does not cache or infer User unlock state.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageCrossProfileDirectBootMatch {
    /// The target user is locked, so only direct-Boot-aware receivers match.
    AwareOnly,
    /// The target user is unlocking or unlocked, so both receiver classes match.
    AwareAndUnaware,
}

impl PackageCrossProfileDirectBootMatch {
    fn flags(self) -> u32 {
        match self {
            Self::AwareOnly => MATCH_DIRECT_BOOT_AWARE,
            Self::AwareAndUnaware => MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE,
        }
    }
}

/// One Package-resolved activity, in the original `ResolveInfo` ordering.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageCrossProfileResolvedActivity {
    component: ComponentName,
    exported: bool,
}

impl PackageCrossProfileResolvedActivity {
    /// Exact resolved component identity.
    pub fn component(&self) -> &ComponentName {
        &self.component
    }

    /// Manifest exportability observed by CrossProfileApps before a component launch.
    pub fn exported(&self) -> bool {
        self.exported
    }
}

/// One Package-resolved manifest broadcast receiver, in `ResolveInfo` ordering.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageCrossProfileBroadcastReceiver {
    component: ComponentName,
}

impl PackageCrossProfileBroadcastReceiver {
    /// Exact resolved manifest receiver component.
    pub fn component(&self) -> &ComponentName {
        &self.component
    }
}

/// Package's local live projection for CrossProfileApps.
///
/// The handle contains only Package's existing snapshot/mutation authority.  It neither owns a
/// CrossProfileApps trait object nor copies Package/user/session state, and every operation takes
/// a fresh read of the current Package snapshot.
#[derive(Clone)]
pub struct NativeCrossProfileAppsPackageAdapter {
    package: PackageSnapshotAuthority,
}

impl NativeCrossProfileAppsPackageAdapter {
    pub(crate) fn new(package: PackageSnapshotAuthority) -> Self {
        Self { package }
    }

    /// Fails closed until the complete Package visibility graph and system-user restrictions are
    /// available.  This is a read-only publication check, not a second lifecycle bit.
    pub fn ensure_cross_profile_apps_package_ready(&self) -> Result<(), String> {
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if snapshot.manifests.is_none() {
            return Err(
                "Package manifest authority is not complete for CrossProfileApps".to_owned(),
            );
        }
        if snapshot.apps_filter.is_none() {
            return Err(
                "Package AppsFilter authority is not complete for CrossProfileApps".to_owned(),
            );
        }
        if !snapshot.user_states.contains_user(0) {
            return Err(
                "Package per-user restrictions omit mandatory system user for CrossProfileApps"
                    .to_owned(),
            );
        }
        Ok(())
    }

    /// Evaluates enabled state with the ambient current Binder identity as Package's visibility
    /// filter caller.
    ///
    /// This is the narrow form for an AOSP call site that intentionally reads `getCallingUid()`
    /// after clearing identity. API-34's CrossProfileApps enabled-package path instead captures
    /// its filter caller before clearing identity; Integration must use
    /// [`Self::package_enabled_for_filter_calling_uid`] for that exact path.
    pub fn package_enabled_after_identity_clear(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, String> {
        let transaction = BinderTransactionContext::capture();
        self.package_enabled_for_calling_uid(package_name, user_id, transaction.calling_uid())
    }

    /// Mirrors API-34 CrossProfileApps' `isPackageEnabled()` PackageManagerInternal query.
    ///
    /// Java saves `Binder.getCallingUid()` before entering `withCleanCallingIdentity`, then
    /// supplies that saved UID to `getPackageInfo`. The Package query therefore takes the
    /// original visibility filter caller explicitly rather than trying to recover it after a
    /// Binder identity clear.
    pub fn package_enabled_for_filter_calling_uid(
        &self,
        package_name: &str,
        user_id: u32,
        filter_calling_uid: u32,
    ) -> Result<bool, String> {
        self.package_enabled_for_calling_uid(package_name, user_id, filter_calling_uid)
    }

    /// Mirrors CrossProfileApps' `isPackageInstalled()` PackageManagerInternal query.
    pub fn package_installed_after_identity_clear(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, String> {
        let transaction = BinderTransactionContext::capture();
        self.package_installed_for_calling_uid(package_name, user_id, transaction.calling_uid())
    }

    /// Mirrors `PackageManager.getPackageUidAsUser(packageName, 0, userId)` under the current
    /// Binder identity.  `None` is the public `NameNotFoundException`/`INVALID_UID` outcome.
    pub fn package_uid_for_current_identity(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<u32>, String> {
        let transaction = BinderTransactionContext::capture();
        self.package_uid_for_calling_uid(package_name, user_id, transaction.calling_uid())
    }

    /// Mirrors `PackageManagerInternal.queryIntentActivities()` after CrossProfileApps clears
    /// identity while deliberately retaining its original filter caller.
    pub fn query_activities_for_original_caller(
        &self,
        intent: &Intent,
        filter_calling_uid: u32,
        user_id: u32,
    ) -> Result<Vec<PackageCrossProfileResolvedActivity>, String> {
        self.query_components_for_calling_uid(
            intent,
            filter_calling_uid,
            user_id,
            ComponentKind::Activity,
            MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE,
        )
        .map(|components| {
            components
                .into_iter()
                .map(|component| PackageCrossProfileResolvedActivity {
                    component: ComponentName::new(component.package_name, component.class_name),
                    exported: component.exported,
                })
                .collect()
        })
    }

    /// Mirrors CrossProfileApps' public `queryBroadcastReceiversAsUser(intent, 0, user)` call.
    ///
    /// The caller supplies the User owner's live direct-Boot result because flags-zero component
    /// lookup is where AOSP crosses from PackageManager into UserManagerInternal.  Identity is
    /// captured at this boundary, before Package resolves and visibility-filters receivers.
    pub fn query_broadcast_receivers_for_current_identity(
        &self,
        intent: &Intent,
        user_id: u32,
        direct_boot_match: PackageCrossProfileDirectBootMatch,
    ) -> Result<Vec<PackageCrossProfileBroadcastReceiver>, String> {
        let transaction = BinderTransactionContext::capture();
        self.query_components_for_calling_uid(
            intent,
            transaction.calling_uid(),
            user_id,
            ComponentKind::Receiver,
            direct_boot_match.flags(),
        )
        .map(|components| {
            components
                .into_iter()
                .map(|component| PackageCrossProfileBroadcastReceiver {
                    component: ComponentName::new(component.package_name, component.class_name),
                })
                .collect()
        })
    }

    /// Mirrors `PackageManagerInternal.getPackage(packageName).isCrossProfile()`.
    ///
    /// This global manifest fact is deliberately not visibility-filtered.  Unknown inactive
    /// packages return the ordinary false result; an active Package without a reconciled manifest
    /// is a readiness failure rather than a fabricated false attribute.
    pub fn app_declares_cross_profile(&self, package_name: &str) -> Result<bool, String> {
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if snapshot.packages.package(package_name).is_none()
            || snapshot.settings.package(package_name).is_none()
        {
            return Ok(false);
        }
        let manifests = manifests_for_cross_profile_apps(&snapshot)?;
        manifests
            .package(package_name)
            .map(|manifest| manifest.cross_profile)
            .ok_or_else(|| {
                format!(
                    "active Package {package_name:?} has no reconciled manifest for CrossProfileApps cross-profile attribute"
                )
            })
    }

    /// Mirrors `PackageManagerInternal.getInstalledApplications(0, userId, callingUid)` used by
    /// CrossProfileApps' clear-app-op loop.  The order is PackageSettings' live ArrayMap order.
    pub fn installed_application_package_names_for_current_caller(
        &self,
        calling_uid: u32,
        user_id: u32,
    ) -> Result<Vec<String>, String> {
        let calling_uid = checked_calling_uid(calling_uid)?;
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if !snapshot.user_states.contains_user(user_id) {
            return Ok(Vec::new());
        }
        let manifests = manifests_for_cross_profile_apps(&snapshot)?;
        let visibility = visibility_for_cross_profile_apps(&snapshot)?;
        let caller = visibility
            .caller(calling_uid)
            .map_err(|error| error.to_string())?;
        if caller.is_instant_app() {
            return Ok(Vec::new());
        }

        let user_state = snapshot.user_states.registry(user_id).ok_or_else(|| {
            format!("Package user {user_id} disappeared during CrossProfileApps enumeration")
        })?;
        snapshot
            .settings
            .packages_in_array_map_order()
            .filter_map(|(package_name, _setting)| {
                let result = (|| {
                    let manifest = manifests.package(package_name).ok_or_else(|| {
                        format!(
                            "active Package setting {package_name:?} has no reconciled manifest for CrossProfileApps enumeration"
                        )
                    })?;
                    if snapshot.packages.package(package_name).is_none() {
                        return Err(format!(
                            "active Package setting {package_name:?} has no packages.list record for CrossProfileApps enumeration"
                        ));
                    }
                    if !user_state.state(package_name).installed
                        || user_state.is_hidden(package_name)
                        || shared_library_filtered(
                            &snapshot,
                            package_name,
                            manifest,
                            calling_uid,
                            user_id,
                            &visibility,
                        )?
                        || visibility
                            .filter_app_access(package_name, calling_uid, user_id, false)
                            .map_err(|error| error.to_string())?
                    {
                        return Ok(None);
                    }
                    Ok(Some(package_name.to_owned()))
                })();
                match result {
                    Ok(Some(package_name)) => Some(Ok(package_name)),
                    Ok(None) => None,
                    Err(error) => Some(Err(error)),
                }
            })
            .collect()
    }

    fn package_enabled_for_calling_uid(
        &self,
        package_name: &str,
        user_id: u32,
        calling_uid: u32,
    ) -> Result<bool, String> {
        let calling_uid = checked_calling_uid(calling_uid)?;
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let Some(manifest_enabled) = installed_package_state(
            &snapshot,
            package_name,
            user_id,
            "CrossProfileApps enabled-package query",
        )?
        else {
            return Ok(false);
        };
        if shared_library_filtered_for_package(&snapshot, package_name, calling_uid, user_id)? {
            return Ok(false);
        }
        let user_state = snapshot.user_states.registry(user_id).ok_or_else(|| {
            format!(
                "Package user {user_id} disappeared during CrossProfileApps enabled-package query"
            )
        })?;
        if user_state.is_hidden(package_name) {
            return Ok(false);
        }
        let visibility = visibility_for_cross_profile_apps(&snapshot)?;
        if visibility
            .filter_app_access(package_name, calling_uid, user_id, false)
            .map_err(|error| error.to_string())?
        {
            return Ok(false);
        }
        Ok(user_state.is_application_enabled(package_name, manifest_enabled))
    }

    fn package_installed_for_calling_uid(
        &self,
        package_name: &str,
        user_id: u32,
        calling_uid: u32,
    ) -> Result<bool, String> {
        let calling_uid = checked_calling_uid(calling_uid)?;
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if installed_package_state(
            &snapshot,
            package_name,
            user_id,
            "CrossProfileApps installed-package query",
        )?
        .is_none()
            || shared_library_filtered_for_package(&snapshot, package_name, calling_uid, user_id)?
        {
            return Ok(false);
        }
        let user_state = snapshot.user_states.registry(user_id).ok_or_else(|| {
            format!(
                "Package user {user_id} disappeared during CrossProfileApps installed-package query"
            )
        })?;
        if user_state.is_hidden(package_name) {
            return Ok(false);
        }
        let visibility = visibility_for_cross_profile_apps(&snapshot)?;
        visibility
            .filter_app_access(package_name, calling_uid, user_id, false)
            .map(|filtered| !filtered)
            .map_err(|error| error.to_string())
    }

    fn package_uid_for_calling_uid(
        &self,
        package_name: &str,
        user_id: u32,
        calling_uid: u32,
    ) -> Result<Option<u32>, String> {
        let calling_uid = checked_calling_uid(calling_uid)?;
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if installed_package_state(
            &snapshot,
            package_name,
            user_id,
            "CrossProfileApps package-UID query",
        )?
        .is_none()
        {
            return Ok(None);
        }
        let user_state = snapshot.user_states.registry(user_id).ok_or_else(|| {
            format!("Package user {user_id} disappeared during CrossProfileApps package-UID query")
        })?;
        if user_state.is_hidden(package_name) {
            return Ok(None);
        }
        let visibility = visibility_for_cross_profile_apps(&snapshot)?;
        if visibility
            .filter_app_access(package_name, calling_uid, user_id, false)
            .map_err(|error| error.to_string())?
        {
            return Ok(None);
        }
        let setting = snapshot.settings.package(package_name).ok_or_else(|| {
            format!(
                "active Package {package_name:?} lost its setting during CrossProfileApps package-UID query"
            )
        })?;
        user_id
            .checked_mul(PER_USER_RANGE)
            .and_then(|base| base.checked_add(setting.app_id()))
            .map(Some)
            .ok_or_else(|| {
                format!("Android UID overflow for user {user_id} package {package_name:?}")
            })
    }

    fn query_components_for_calling_uid(
        &self,
        intent: &Intent,
        calling_uid: u32,
        user_id: u32,
        kind: ComponentKind,
        flags: u32,
    ) -> Result<Vec<ResolvedComponent>, String> {
        let calling_uid = checked_calling_uid(calling_uid)?;
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if !snapshot.user_states.contains_user(user_id) {
            return Ok(Vec::new());
        }
        let manifests = manifests_for_cross_profile_apps(&snapshot)?;
        let apps_filter = apps_filter_for_cross_profile_apps(&snapshot)?;
        let visibility = visibility_for_cross_profile_apps(&snapshot)?;
        let caller = visibility
            .caller(calling_uid)
            .map_err(|error| error.to_string())?;
        let normalized_uid = snapshot
            .uid_owners
            .normalize_calling_uid(calling_uid)
            .map_err(|error| error.to_string())?;
        let caller_app_id = u32::try_from(normalized_uid)
            .map_err(|_| "Package normalized a Binder caller to a negative UID".to_owned())?
            % PER_USER_RANGE;
        let flags = if caller.is_instant_app() {
            flags | MATCH_INSTANT
        } else {
            flags & !MATCH_INSTANT
        };
        let components = ComponentResolver::new(
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            apps_filter,
        )
        .query(&ComponentQuery {
            intent: intent.query(),
            kind,
            flags,
            user_id,
            // Resolve structurally eligible components first, then apply the original caller's
            // complete AppsFilter/instant/SDK-sandbox wrapper without perturbing ResolveInfo
            // ordering.  Passing that caller directly would discard an instant-visible result
            // before its component-level visibility rule runs.
            calling_uid: SYSTEM_UID,
        });

        components
            .into_iter()
            .filter_map(|component| {
                match visibility.filter_app_access(
                    &component.package_name,
                    calling_uid,
                    user_id,
                    false,
                ) {
                    Ok(true) => None,
                    Ok(false)
                        if !caller.is_instant_app()
                            || component.uid % PER_USER_RANGE == caller_app_id
                            || component.visible_to_instant_apps =>
                    {
                        Some(Ok(component))
                    }
                    Ok(false) => None,
                    Err(error) => Some(Err(error.to_string())),
                }
            })
            .collect()
    }
}

impl PackageSnapshotAuthority {
    /// Returns the narrow CrossProfileApps Package source over this exact live snapshot authority.
    pub fn cross_profile_apps_package_adapter(&self) -> NativeCrossProfileAppsPackageAdapter {
        NativeCrossProfileAppsPackageAdapter::new(self.clone())
    }
}

fn checked_calling_uid(calling_uid: u32) -> Result<i32, String> {
    i32::try_from(calling_uid)
        .map_err(|_| format!("Binder calling UID {calling_uid} exceeds Android signed range"))
}

fn manifests_for_cross_profile_apps(
    snapshot: &PackageSnapshot,
) -> Result<&crate::native_package_state::manifest::PackageManifestRegistry, String> {
    snapshot
        .manifests
        .as_ref()
        .ok_or_else(|| "Package manifest authority is not complete for CrossProfileApps".to_owned())
}

fn apps_filter_for_cross_profile_apps(
    snapshot: &PackageSnapshot,
) -> Result<&crate::native_package_state::apps_filter::AppsFilterState, String> {
    snapshot.apps_filter.as_deref().ok_or_else(|| {
        "Package AppsFilter authority is not complete for CrossProfileApps".to_owned()
    })
}

fn visibility_for_cross_profile_apps(
    snapshot: &PackageSnapshot,
) -> Result<PackageVisibility<'_>, String> {
    Ok(PackageVisibility::new(
        &snapshot.packages,
        &snapshot.settings,
        manifests_for_cross_profile_apps(snapshot)?,
        &snapshot.user_states,
        &snapshot.uid_owners,
        apps_filter_for_cross_profile_apps(snapshot)?,
        &snapshot.visibility_state,
    ))
}

fn installed_package_state(
    snapshot: &PackageSnapshot,
    package_name: &str,
    user_id: u32,
    operation: &str,
) -> Result<Option<bool>, String> {
    if !snapshot.user_states.contains_user(user_id)
        || snapshot.settings.package(package_name).is_none()
        || snapshot.packages.package(package_name).is_none()
    {
        return Ok(None);
    }
    let manifests = manifests_for_cross_profile_apps(snapshot)?;
    let manifest = manifests.package(package_name).ok_or_else(|| {
        format!("active Package {package_name:?} has no reconciled manifest for {operation}")
    })?;
    let user_state = snapshot
        .user_states
        .state(user_id, package_name)
        .ok_or_else(|| format!("Package user {user_id} disappeared during {operation}"))?;
    if !user_state.installed {
        return Ok(None);
    }
    Ok(Some(manifest.application_enabled.unwrap_or(true)))
}

/// `ComputerEngine.filterSharedLibPackage(..., flags = 0)` for a package-info/application-info
/// observation.  Package owns both dependency records and parsed library declarations, so this
/// stays local rather than asking Permission or a host cache to infer it.
fn shared_library_filtered_for_package(
    snapshot: &PackageSnapshot,
    package_name: &str,
    calling_uid: i32,
    user_id: u32,
) -> Result<bool, String> {
    let manifests = manifests_for_cross_profile_apps(snapshot)?;
    let manifest = manifests.package(package_name).ok_or_else(|| {
        format!(
            "active Package {package_name:?} has no reconciled manifest for CrossProfileApps shared-library filtering"
        )
    })?;
    let visibility = visibility_for_cross_profile_apps(snapshot)?;
    shared_library_filtered(
        snapshot,
        package_name,
        manifest,
        calling_uid,
        user_id,
        &visibility,
    )
}

fn shared_library_filtered(
    snapshot: &PackageSnapshot,
    package_name: &str,
    manifest: &crate::native_package_state::manifest::PackageManifest,
    calling_uid: i32,
    user_id: u32,
    visibility: &PackageVisibility<'_>,
) -> Result<bool, String> {
    let library = if manifest.static_shared_library {
        manifest
            .static_shared_library_name
            .as_deref()
            .map(|name| (name, manifest.static_shared_library_version, true))
    } else {
        manifest
            .sdk_library_name
            .as_deref()
            .map(|name| (name, manifest.sdk_library_version_major, false))
    };
    let Some((library_name, library_version, static_library)) = library else {
        return Ok(false);
    };

    // `getPackagesForUid(UserHandle.getUid(userId, getAppId(uid)))` returns only installed,
    // caller-visible packages.  This uses the same live Package visibility source rather than a
    // private package-name cache.
    let app_id = u32::try_from(calling_uid)
        .map_err(|_| "CrossProfileApps shared-library caller UID is negative".to_owned())?
        % PER_USER_RANGE;
    let mut caller_packages = Vec::new();
    for candidate in snapshot.packages.packages_for_app_id(app_id) {
        if !snapshot
            .user_states
            .state(user_id, candidate)
            .map(|state| state.installed)
            .unwrap_or(false)
        {
            continue;
        }
        if !visibility
            .filter_app_access(candidate, calling_uid, user_id, false)
            .map_err(|error| error.to_string())?
        {
            caller_packages.push(candidate);
        }
    }
    if caller_packages.is_empty() {
        return Ok(true);
    }
    for candidate in caller_packages {
        if candidate == package_name {
            return Ok(false);
        }
        let Some(setting) = snapshot.settings.package(candidate) else {
            return Err(format!(
                "Package caller package {candidate:?} lost its setting during CrossProfileApps shared-library filtering"
            ));
        };
        let dependencies = if static_library {
            setting.uses_static_libraries()
        } else {
            setting.uses_sdk_libraries()
        };
        if dependencies.iter().any(|dependency| {
            dependency.name() == library_name && dependency.version() == library_version
        }) {
            return Ok(false);
        }
    }
    Ok(true)
}
