// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow Package facts consumed by the Restrictions owner.
//!
//! Restrictions supplies DevicePolicy's provider package and the User owner's current
//! direct-boot state. Package retains the Settings, SDK-sandbox, manifest, per-user package
//! state, AppsFilter, and component-resolver authorities. This module intentionally contains no
//! Restrictions policy or dependency on the Restrictions crate.

use super::{PackageSnapshot, PackageSnapshotAuthority};
use native_framework::native_intent::ComponentName;
use crate::native_package_state::component_resolver::{
    ComponentQuery, ComponentResolver, IntentQuery, MATCH_DIRECT_BOOT_AWARE,
    MATCH_DIRECT_BOOT_UNAWARE, MATCH_SYSTEM_ONLY,
};
use crate::native_package_state::manifest::ComponentKind;
use crate::native_package_state::package_list::PER_USER_RANGE;
use crate::native_package_state::uid_state::{app_id, is_isolated_uid, is_sdk_sandbox_uid};
#[cfg(target_os = "android")]
use std::sync::atomic::Ordering;

const SYSTEM_UID: i32 = 1_000;
const ACTION_REQUEST_LOCAL_APPROVAL: &str = "android.content.action.REQUEST_LOCAL_APPROVAL";

/// The nullable shape of Android's `ComputerEngine.getPackagesForUid` result.
///
/// [`Self::Null`] is Java `null`, while [`Self::Packages`] is Java's non-null `String[]` and may
/// be empty. A Package readiness or malformed-authority failure is represented by the enclosing
/// `Result`, never by either value shape.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageRestrictionsPackagesForUid {
    /// No `PackageSetting` or `SharedUserSetting` owns the queried appId.
    Null,
    /// The non-null Java array, in Package's preserved authoritative owner order.
    Packages(Vec<String>),
}

/// UserManager's live direct-boot state required by `ComputerEngine.updateFlagsForResolve`.
///
/// Package restrictions files do not own this lifecycle state. The caller must obtain this value
/// from the User owner for the same `user_id`; Package deliberately provides no guessed default.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageRestrictionsResolveUserState {
    /// `UserManagerInternal.isUserUnlockingOrUnlocked(user_id)` is false.
    Locked,
    /// `UserManagerInternal.isUserUnlockingOrUnlocked(user_id)` is true.
    UnlockingOrUnlocked,
}

impl PackageRestrictionsResolveUserState {
    fn direct_boot_flags(self) -> u32 {
        match self {
            Self::Locked => MATCH_DIRECT_BOOT_AWARE,
            Self::UnlockingOrUnlocked => MATCH_DIRECT_BOOT_AWARE | MATCH_DIRECT_BOOT_UNAWARE,
        }
    }
}

/// PackageManagerService's current safe-mode fact for a local-approval resolve.
///
/// `ComputerEngine.updateFlagsForResolve` adds `MATCH_SYSTEM_ONLY` when PackageManager is in
/// safe mode. This is Package runtime state, not a Restrictions policy; its production adapter
/// must bind the value from the one PackageManager boot instance and must not guess `Normal`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageRestrictionsResolveSafeMode {
    /// PackageManager is not in safe mode.
    Normal,
    /// PackageManager is in safe mode and must resolve system activities only.
    SafeMode,
}

impl PackageRestrictionsResolveSafeMode {
    fn resolve_flags(self) -> u32 {
        match self {
            Self::Normal => 0,
            Self::SafeMode => MATCH_SYSTEM_ONLY,
        }
    }
}

/// Live Package half of the production Restrictions adapter.
///
/// The SystemServer host combines this value with User's live
/// `isUserUnlockingOrUnlocked(user_id)` projection when implementing the Restrictions owner
/// trait. Keeping the User state as an explicit argument prevents either owner from caching or
/// inventing the other's lifecycle state.
#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct PackageRestrictionsSource {
    authority: PackageSnapshotAuthority,
}

#[cfg(target_os = "android")]
impl PackageRestrictionsSource {
    pub(super) fn new(authority: PackageSnapshotAuthority) -> Self {
        Self { authority }
    }

    /// Reads PackageManager's current safe-mode state from the same runtime instance.
    pub fn safe_mode(&self) -> PackageRestrictionsResolveSafeMode {
        self.authority.restrictions_safe_mode()
    }

    /// Mirrors the cleared-identity Package UID query used by Restrictions.
    pub fn packages_for_uid_after_identity_clear(
        &self,
        uid: u32,
    ) -> Result<PackageRestrictionsPackagesForUid, String> {
        self.authority
            .restrictions_packages_for_uid_after_identity_clear(uid)
    }

    /// Resolves local approval using Package's live safe mode and an explicit live User fact.
    pub fn resolve_local_approval_activity(
        &self,
        provider_package_name: &str,
        user_id: u32,
        user_state: PackageRestrictionsResolveUserState,
    ) -> Result<Option<PackageRestrictionsResolvedActivity>, String> {
        self.authority.restrictions_resolve_local_approval_activity(
            provider_package_name,
            user_id,
            user_state,
            self.safe_mode(),
        )
    }
}

/// Raw `ResolveInfo.activityInfo` facts selected by Package for local approval.
///
/// `exported` is intentionally not filtered here. `RestrictionsManagerService` performs that
/// final check after `resolveIntent`, so a selected non-exported first result remains observable
/// as a null local-approval intent instead of Package selecting a later exported activity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageRestrictionsResolvedActivity {
    component: ComponentName,
    exported: bool,
}

impl PackageRestrictionsResolvedActivity {
    /// Exact `ActivityInfo.packageName` and `ActivityInfo.name` selected by Package.
    pub fn component(&self) -> &ComponentName {
        &self.component
    }

    /// Exact `ActivityInfo.exported` manifest fact.
    pub fn exported(&self) -> bool {
        self.exported
    }
}

impl PackageSnapshotAuthority {
    /// Returns PackageManager's live safe-mode projection from this boot/runtime instance.
    #[cfg(target_os = "android")]
    pub fn restrictions_safe_mode(&self) -> PackageRestrictionsResolveSafeMode {
        if self.safe_mode.load(Ordering::Acquire) {
            PackageRestrictionsResolveSafeMode::SafeMode
        } else {
            PackageRestrictionsResolveSafeMode::Normal
        }
    }

    /// Applies PackageManager's one-way pre-system-ready `enterSafeMode` transition.
    #[cfg(target_os = "android")]
    pub(crate) fn enter_restrictions_safe_mode(&self) {
        self.safe_mode.store(true, Ordering::Release);
    }

    /// Mirrors `ComputerEngine.getPackagesForUid` after Restrictions clears Binder identity.
    ///
    /// The query therefore has system visibility, never inherits an instant-app caller, and uses
    /// the original UID's user. SDK sandbox UIDs are rewritten only to Package's base SDK sandbox
    /// service appId; ordinary isolated UIDs remain unresolvable. This is intentionally separate
    /// from `UidOwnerRegistry::normalize_name_query_uid`, whose active-hotword behavior belongs
    /// to `getNamesForUids`, not this AOSP method.
    pub fn restrictions_packages_for_uid_after_identity_clear(
        &self,
        uid: u32,
    ) -> Result<PackageRestrictionsPackagesForUid, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed Binder range"))?;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        restrictions_packages_for_uid_after_identity_clear(&snapshot, uid)
    }

    /// Resolves the exact fixed query issued by
    /// `RestrictionsManagerService.createLocalApprovalIntent` after identity clear:
    /// `ACTION_REQUEST_LOCAL_APPROVAL`, `Intent.setPackage(provider)`, null resolved type, and
    /// PackageManager flags `0` for the supplied user.
    ///
    /// `user_state` is a required raw User-owner input because Android's flags-zero resolve calls
    /// `UserManagerInternal.isUserUnlockingOrUnlocked`; `safe_mode` is the corresponding required
    /// Package-owner fact. `Ok(None)` is the ordinary Java null resolve result (including an
    /// unknown user); missing Package manifest/AppsFilter authority is an error rather than a
    /// fabricated no-match.
    pub fn restrictions_resolve_local_approval_activity(
        &self,
        provider_package_name: &str,
        user_id: u32,
        user_state: PackageRestrictionsResolveUserState,
        safe_mode: PackageRestrictionsResolveSafeMode,
    ) -> Result<Option<PackageRestrictionsResolvedActivity>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if !snapshot.user_states.contains_user(user_id) {
            // ComputerEngine.resolveIntent returns null after UserManager rejects a non-existent
            // user. Package's only user-existence evidence is the validated attached registry.
            return Ok(None);
        }
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for Restrictions local approval".to_owned()
        })?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
            "Package AppsFilter authority is not complete for Restrictions local approval"
                .to_owned()
        })?;
        let components = ComponentResolver::new(
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            apps_filter,
        )
        .query(&ComponentQuery {
            intent: IntentQuery {
                action: Some(ACTION_REQUEST_LOCAL_APPROVAL.to_owned()),
                package_name: Some(provider_package_name.to_owned()),
                // `new Intent(action).setPackage(provider)` has no component, categories, data,
                // resolved type, or stopped-package flag.
                ..IntentQuery::default()
            },
            kind: ComponentKind::Activity,
            // `resolveIntent(..., 0, user)` reaches updateFlagsForResolve after the identity is
            // cleared. The only resulting flags for this non-instant system caller are the
            // UserManager-derived direct-boot bits and PackageManager's safe-mode bit.
            flags: user_state.direct_boot_flags() | safe_mode.resolve_flags(),
            user_id,
            calling_uid: SYSTEM_UID,
        });
        let component = match components.as_slice() {
            [] => None,
            [component] => Some(component),
            // The package restriction makes every current-profile candidate belong to the same
            // PackageSetting, so their Java preferredOrder is identical. When either preceding
            // ResolveInfo discriminator differs, ResolveIntentHelper returns its first result.
            [first, second, ..]
                if first.priority != second.priority || first.is_default != second.is_default =>
            {
                Some(first)
            }
            // A tied activity list requires Package's PreferredActivity/ResolverActivity and
            // possibly D03 cross-profile selection. Picking ComponentResolver's lexical
            // tie-breaker would turn an AOSP resolver result into a different approval target.
            _ => {
                return Err(
                    "Package local-approval resolution is ambiguous; Native PreferredActivity/ResolverActivity and cross-profile resolution are not attached"
                        .to_owned(),
                )
            }
        };
        Ok(
            component.map(|component| PackageRestrictionsResolvedActivity {
                component: ComponentName::new(
                    component.package_name.clone(),
                    component.class_name.clone(),
                ),
                exported: component.exported,
            }),
        )
    }
}

fn restrictions_packages_for_uid_after_identity_clear(
    snapshot: &PackageSnapshot,
    requested_uid: i32,
) -> Result<PackageRestrictionsPackagesForUid, String> {
    // UserHandle.getUserId runs before ComputerEngine replaces an SDK sandbox UID.
    let requested_uid_u32 = u32::try_from(requested_uid)
        .map_err(|_| format!("Android UID {requested_uid} has a negative user ID"))?;
    let user_id = requested_uid_u32 / PER_USER_RANGE;
    if is_isolated_uid(requested_uid) {
        // `getPackagesForUid` does not call the hotword isolated-owner rewrite. Its raw isolated
        // appId has no Settings owner, so preserve Java null even if AMS tracks a process owner.
        return Ok(PackageRestrictionsPackagesForUid::Null);
    }
    let app_id = if is_sdk_sandbox_uid(requested_uid) {
        let base_uid = snapshot
            .uid_owners
            .base_sdk_sandbox_uid()
            .map_err(|error| format!("Package SDK sandbox identity is unavailable: {error}"))?;
        u32::try_from(app_id(base_uid)).map_err(|_| {
            format!("Package SDK sandbox base UID {base_uid} has an invalid negative appId")
        })?
    } else {
        u32::try_from(app_id(requested_uid))
            .map_err(|_| format!("Android UID {requested_uid} has a negative appId"))?
    };

    if let Some(shared_user_name) = snapshot.settings.shared_user_name(app_id) {
        let shared_user = snapshot
            .settings
            .shared_user(shared_user_name)
            .ok_or_else(|| {
                format!(
                    "Package shared-user mapping for appId {app_id} refers to missing record {shared_user_name:?}"
                )
            })?;
        if shared_user.app_id() != app_id {
            return Err(format!(
                "Package shared-user record {shared_user_name:?} owns appId {}, not {app_id}",
                shared_user.app_id()
            ));
        }
        let mut packages = Vec::new();
        for (package_name, setting) in snapshot.settings.packages_in_array_map_order() {
            if setting.app_id() != app_id {
                continue;
            }
            if !setting.has_shared_user() {
                return Err(format!(
                    "Package setting {package_name:?} uses shared appId {app_id} without a shared-user binding"
                ));
            }
            // `PackageStateInternal.getUserStateOrDefault` is installed when the individual
            // per-user record is absent. Do not turn an absent package-restrictions entry into a
            // false uninstalled result.
            if snapshot
                .user_states
                .state(user_id, package_name)
                .unwrap_or_default()
                .installed
            {
                packages.push(package_name.to_owned());
            }
        }
        // System identity is neither instant nor AppsFilter-filtered. AOSP returns a non-null
        // empty array for a known shared UID with no installed member.
        return Ok(PackageRestrictionsPackagesForUid::Packages(packages));
    }

    let mut setting_name = None;
    for (package_name, setting) in snapshot.settings.packages_in_array_map_order() {
        if setting.app_id() != app_id {
            continue;
        }
        if setting.has_shared_user() {
            return Err(format!(
                "Package setting {package_name:?} has a shared-user binding but appId {app_id} has no shared-user record"
            ));
        }
        if let Some(previous) = setting_name.replace(package_name) {
            return Err(format!(
                "Package Settings has multiple non-shared records for appId {app_id}: {previous:?} and {package_name:?}"
            ));
        }
    }
    let Some(package_name) = setting_name else {
        return Ok(PackageRestrictionsPackagesForUid::Null);
    };
    if snapshot
        .user_states
        .state(user_id, package_name)
        .unwrap_or_default()
        .installed
    {
        Ok(PackageRestrictionsPackagesForUid::Packages(vec![
            package_name.to_owned(),
        ]))
    } else {
        Ok(PackageRestrictionsPackagesForUid::Null)
    }
}
