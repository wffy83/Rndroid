// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package's narrow local projection for DevicePolicy managed-profile manifest broadcasts.
//!
//! This module is deliberately unaware of DevicePolicy types.  It preserves the exact
//! PackageManager / PackageManagerInternal observations used by API-34
//! `DevicePolicyManagerInternal.broadcastIntentToManifestReceivers`; the final SystemServer host
//! owns the one-directional trait adaptation to DevicePolicy.

use super::{PackageSnapshot, PackageSnapshotAuthority};
use crate::native_activity_manager_runtime::user_controller::UserControllerAuthority;
use native_framework::native_binder_process::BinderTransactionContext;
use native_framework::native_intent::{ComponentName, Intent};
use crate::native_package_state::component_resolver::{
    ComponentQuery, ComponentResolver, MATCH_DIRECT_BOOT_AWARE, MATCH_DIRECT_BOOT_UNAWARE,
    MATCH_DISABLED_UNTIL_USED_COMPONENTS, MATCH_INSTANT,
};
use crate::native_package_state::manifest::ComponentKind;
use crate::native_package_state::package_list::PER_USER_RANGE;
use crate::native_package_state::visibility::PackageVisibility;
use std::sync::Arc;

/// `ActivityManagerService.STOCK_PM_FLAGS` passed directly to
/// `IPackageManager.queryIntentReceivers` by API-34 DevicePolicy.
pub const DEVICE_POLICY_STOCK_PM_FLAGS: u32 =
    MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE | MATCH_DISABLED_UNTIL_USED_COMPONENTS;

/// `PackageManager.GET_RECEIVERS`, passed through ApplicationPackageManager's
/// `queryBroadcastReceiversAsUser` role-holder path.  It selects PackageInfo receiver detail,
/// not an additional component match condition, so the resolver deliberately does not treat it
/// as a disabled-component flag.
pub const PACKAGE_MANAGER_GET_RECEIVERS: u32 = 0x0000_0002;

const SYSTEM_UID: i32 = 1_000;

/// Package's direct local source for the DevicePolicy profile-broadcast adapter.
///
/// The only non-Package reference is the existing UserController direct-Boot state used by the
/// public `PackageManager.queryBroadcastReceiversAsUser` path when its flags do not state a
/// direct-Boot preference.  It owns no copied Package/User state, thread, Binder endpoint, or
/// delivery queue.
#[derive(Clone)]
pub struct NativeDevicePolicyProfileBroadcastPackageAdapter {
    package: PackageSnapshotAuthority,
    users: Arc<UserControllerAuthority>,
}

impl NativeDevicePolicyProfileBroadcastPackageAdapter {
    pub(crate) fn new(
        package: PackageSnapshotAuthority,
        users: Arc<UserControllerAuthority>,
    ) -> Self {
        Self { package, users }
    }

    /// Fails closed until Package's active manifest, AppsFilter, and per-user restriction graph
    /// are all present.  This is a read-only publication check; it neither takes ownership of a
    /// DevicePolicy lifecycle edge nor creates a second readiness state.
    pub fn ensure_device_policy_profile_broadcast_package_ready(&self) -> Result<(), String> {
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if snapshot.manifests.is_none() {
            return Err(
                "Package manifest authority is not complete for DevicePolicy profile broadcasts"
                    .to_owned(),
            );
        }
        if snapshot.apps_filter.is_none() {
            return Err(
                "Package AppsFilter authority is not complete for DevicePolicy profile broadcasts"
                    .to_owned(),
            );
        }
        if !snapshot.user_states.contains_user(0) {
            return Err(
                "Package per-user restrictions omit mandatory system user for DevicePolicy profile broadcasts"
                    .to_owned(),
            );
        }
        Ok(())
    }

    /// Mirrors the initial API-34 `IPackageManager.queryIntentReceivers(intent, null,
    /// STOCK_PM_FLAGS, userId)` call.  The Binder identity is captured at the immediate call
    /// boundary, before DevicePolicy clears it for the later enabled-package check.
    pub fn query_manifest_receivers_for_current_identity(
        &self,
        intent: &Intent,
        user_id: i32,
    ) -> Result<Vec<ComponentName>, String> {
        let transaction = BinderTransactionContext::capture();
        self.query_receivers_for_calling_uid(
            intent,
            user_id,
            transaction.calling_uid(),
            DEVICE_POLICY_STOCK_PM_FLAGS,
        )
    }

    /// Mirrors `PackageManagerInternal.getPackage(packageName).isCrossProfile()`.
    ///
    /// The AndroidPackage fact is global rather than user/visibility filtered; an unknown active
    /// package is the ordinary false result, while an active record missing its parsed manifest is
    /// a Package readiness failure.
    pub fn package_declares_cross_profile(&self, package_name: &str) -> Result<bool, String> {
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
        let manifests = manifests_for_profile_broadcast(&snapshot)?;
        manifests
            .package(package_name)
            .map(|manifest| manifest.cross_profile)
            .ok_or_else(|| {
                format!(
                    "active Package {package_name:?} has no reconciled manifest for DevicePolicy cross-profile query"
                )
            })
    }

    /// Mirrors DevicePolicy's `getPackageInfo(packageName,
    /// MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE, originalCallingUid, userId)` inside
    /// its scoped cleared Binder identity.
    ///
    /// `filter_calling_uid` is deliberately explicit and this method never captures the current
    /// identity.  That retains PackageManagerInternal's original-caller visibility filter after
    /// DevicePolicy has become system_server for the privileged lookup.
    pub fn package_enabled_after_identity_clear(
        &self,
        package_name: &str,
        user_id: i32,
        filter_calling_uid: u32,
    ) -> Result<bool, String> {
        let user_id = checked_user_id(user_id)?;
        let filter_calling_uid = checked_calling_uid(filter_calling_uid)?;
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let Some(manifest_enabled) = installed_package_state(
            &snapshot,
            package_name,
            user_id,
            "DevicePolicy enabled-package query",
        )?
        else {
            return Ok(false);
        };
        let visibility = visibility_for_profile_broadcast(&snapshot)?;
        if visibility
            .filter_app_access(package_name, filter_calling_uid, user_id, false)
            .map_err(|error| error.to_string())?
        {
            return Ok(false);
        }
        let user_states = snapshot.user_states.registry(user_id).ok_or_else(|| {
            format!("Package user {user_id} disappeared during DevicePolicy enabled-package query")
        })?;
        if user_states.is_hidden(package_name) {
            return Ok(false);
        }
        // `getPackageInfo` returns disabled packages, with ApplicationInfo.enabled carrying the
        // state.  DevicePolicy applies exactly that field after the visibility result.
        Ok(user_states.is_application_enabled(package_name, manifest_enabled))
    }

    /// Mirrors `PackageManager.getApplicationInfoAsUser(packageName, 0, userId).uid` under the
    /// current Binder identity.  `None` is the caught `NameNotFoundException` outcome.
    pub fn package_uid_for_current_identity(
        &self,
        package_name: &str,
        user_id: i32,
    ) -> Result<Option<u32>, String> {
        let transaction = BinderTransactionContext::capture();
        self.package_uid_for_calling_uid(package_name, user_id, transaction.calling_uid())
    }

    /// Mirrors `queryBroadcastReceiversAsUser(intent.setPackage(roleHolder), GET_RECEIVERS,
    /// userId)` after DevicePolicy has restored its prior Binder identity following Role's
    /// cleared-identity lookup.  Resolver order is returned untouched.
    pub fn query_role_holder_manifest_receivers_for_current_identity(
        &self,
        intent: &Intent,
        role_holder_package: &str,
        user_id: i32,
    ) -> Result<Vec<ComponentName>, String> {
        if role_holder_package.is_empty() {
            return Ok(Vec::new());
        }
        let transaction = BinderTransactionContext::capture();
        let mut package_intent = intent.clone();
        package_intent.package_name = Some(role_holder_package.to_owned());

        // GET_RECEIVERS is retained as the exact public query flag.  Package's component
        // resolver consumes only match flags; this bit requests PackageInfo receiver detail and
        // therefore must not be misread as MATCH_DISABLED_COMPONENTS.
        let _requested_flags = PACKAGE_MANAGER_GET_RECEIVERS;
        let user_id = checked_user_id(user_id)?;
        let direct_boot_flags = if self.users.is_user_unlocking_or_unlocked(user_id)? {
            MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE
        } else {
            MATCH_DIRECT_BOOT_AWARE
        };
        self.query_receivers_for_calling_uid(
            &package_intent,
            i32::try_from(user_id)
                .map_err(|_| format!("Android user ID {user_id} exceeds signed range"))?,
            transaction.calling_uid(),
            direct_boot_flags,
        )
    }

    fn package_uid_for_calling_uid(
        &self,
        package_name: &str,
        user_id: i32,
        calling_uid: u32,
    ) -> Result<Option<u32>, String> {
        let user_id = checked_user_id(user_id)?;
        let calling_uid = checked_calling_uid(calling_uid)?;
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let Some(_manifest_enabled) = installed_package_state(
            &snapshot,
            package_name,
            user_id,
            "DevicePolicy application-info query",
        )?
        else {
            return Ok(None);
        };
        let user_states = snapshot.user_states.registry(user_id).ok_or_else(|| {
            format!("Package user {user_id} disappeared during DevicePolicy application-info query")
        })?;
        if user_states.is_hidden(package_name) {
            return Ok(None);
        }
        let visibility = visibility_for_profile_broadcast(&snapshot)?;
        if visibility
            .filter_app_access(package_name, calling_uid, user_id, false)
            .map_err(|error| error.to_string())?
        {
            return Ok(None);
        }
        let setting = snapshot.settings.package(package_name).ok_or_else(|| {
            format!(
                "active Package {package_name:?} lost its setting during application-info query"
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

    fn query_receivers_for_calling_uid(
        &self,
        intent: &Intent,
        user_id: i32,
        calling_uid: u32,
        flags: u32,
    ) -> Result<Vec<ComponentName>, String> {
        let user_id = checked_user_id(user_id)?;
        let calling_uid = checked_calling_uid(calling_uid)?;
        let snapshot = self
            .package
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let manifests = manifests_for_profile_broadcast(&snapshot)?;
        let apps_filter = apps_filter_for_profile_broadcast(&snapshot)?;
        let visibility = visibility_for_profile_broadcast(&snapshot)?;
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
            kind: ComponentKind::Receiver,
            flags,
            user_id,
            // Resolve all structurally eligible receivers first.  The final PackageVisibility
            // pass below applies the original Binder caller's full AppsFilter/instant/SDK
            // sandbox policy; using that caller here would otherwise discard instant-visible
            // candidates before its component-level visibility rule can run.
            calling_uid: SYSTEM_UID,
        });

        // ComponentResolver retains Android ResolveInfo ordering.  This final PackageVisibility
        // pass supplies the complete current-identity/instant/SDK-sandbox wrapper used by the
        // IPackageManager and public PackageManager entry points without reordering candidates.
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
                        Some(Ok(ComponentName::new(
                            component.package_name,
                            component.class_name,
                        )))
                    }
                    Ok(false) => None,
                    Err(error) => Some(Err(error.to_string())),
                }
            })
            .collect()
    }
}

fn checked_user_id(user_id: i32) -> Result<u32, String> {
    u32::try_from(user_id).map_err(|_| format!("negative Android user ID {user_id}"))
}

fn checked_calling_uid(calling_uid: u32) -> Result<i32, String> {
    i32::try_from(calling_uid)
        .map_err(|_| format!("Binder calling UID {calling_uid} exceeds Android signed range"))
}

fn manifests_for_profile_broadcast(
    snapshot: &PackageSnapshot,
) -> Result<&crate::native_package_state::manifest::PackageManifestRegistry, String> {
    snapshot.manifests.as_ref().ok_or_else(|| {
        "Package manifest authority is not complete for DevicePolicy profile broadcasts".to_owned()
    })
}

fn apps_filter_for_profile_broadcast(
    snapshot: &PackageSnapshot,
) -> Result<&crate::native_package_state::apps_filter::AppsFilterState, String> {
    snapshot.apps_filter.as_deref().ok_or_else(|| {
        "Package AppsFilter authority is not complete for DevicePolicy profile broadcasts"
            .to_owned()
    })
}

fn visibility_for_profile_broadcast(
    snapshot: &PackageSnapshot,
) -> Result<PackageVisibility<'_>, String> {
    Ok(PackageVisibility::new(
        &snapshot.packages,
        &snapshot.settings,
        manifests_for_profile_broadcast(snapshot)?,
        &snapshot.user_states,
        &snapshot.uid_owners,
        apps_filter_for_profile_broadcast(snapshot)?,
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
    let manifests = manifests_for_profile_broadcast(snapshot)?;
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
