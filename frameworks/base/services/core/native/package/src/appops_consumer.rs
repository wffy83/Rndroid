// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow Package-owner facts consumed by the AppOps Binder authority.
//!
//! AppOps receives typed immutable values, while Package retains manifest parsing, per-user state,
//! UID normalization, and application-visibility policy. Permission and PlatformCompat facts are
//! deliberately not composed here.

use super::{PackageSnapshot, PackageSnapshotAuthority};
use native_framework::native_binder_process::BinderTransactionContext;
use crate::native_package_state::component_resolver::{
    ComponentQuery, ComponentResolver, IntentQuery, MATCH_DIRECT_BOOT_AWARE,
    MATCH_DIRECT_BOOT_UNAWARE, MATCH_DISABLED_UNTIL_USED_COMPONENTS,
};
use crate::native_package_state::manifest::{ComponentKind, ManifestMetaDataValue};
use crate::native_package_state::package_list::PER_USER_RANGE;
use crate::native_package_state::uid_state::{app_id, is_sdk_sandbox_uid};
use crate::native_package_state::visibility::PackageVisibility;
use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

const SYSTEM_USER_ID: u32 = 0;
const SYSTEM_UID: i32 = 1_000;
const ACTION_ACTIVITY_RECOGNIZER: &str = "android.intent.action.ACTIVITY_RECOGNIZER";
const ACTIVITY_RECOGNITION_TAGS_META_DATA: &str = "android:activity_recognition_allow_listed_tags";
const CUR_DEVELOPMENT_TARGET_SDK: i32 = 10_000;

/// One current Package projection for AppOpsPolicy activity-recognition source attribution.
///
/// This comes from API-34's system-user resolveServiceAsUser call for
/// ACTION_ACTIVITY_RECOGNIZER constrained to the queried package. It retains the selected
/// service's string metadata only; the normal package-root attribution declaration validation
/// remains the separate AppOpsService Package fact.
///
/// The projection is assembled under one Package snapshot read lock and is intentionally
/// ephemeral. The synchronous AppOpsPolicy path must use the boolean Package query rather than
/// retain this as a replacement for Java's listener-maintained cache. A consumer that crosses an
/// owner boundary can verify currentness through the Package authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageActivityRecognizerAttributionProjection {
    package_generation: u64,
    app_id: u32,
    package_name: String,
    service_class_name: String,
    metadata_attribution_tags: BTreeSet<String>,
}

/// The exact system-user `resolveServiceAsUser` result consumed when AppOpsPolicy constructs
/// or receives a Role/package change. AppOps owns the later listener-maintained tag cache.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageActivityRecognizerServiceProjection {
    /// ApplicationInfo appId of the selected service.
    pub app_id: u32,
    /// Resolved ServiceInfo package name.
    pub package_name: String,
    /// String value of the selected ServiceInfo metadata; non-string or absent is null.
    pub allow_listed_tags_metadata: Option<String>,
}

impl PackageActivityRecognizerAttributionProjection {
    /// Nonzero Package snapshot generation that produced every field in this projection.
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    /// Android appId used by Java's UserHandle.getAppId(uid) map lookup.
    pub fn app_id(&self) -> u32 {
        self.app_id
    }

    /// Package selected by the package-constrained service resolution.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Fully qualified class name of the one resolved activity-recognizer service.
    pub fn service_class_name(&self) -> &str {
        &self.service_class_name
    }

    /// Whether the selected service metadata explicitly permits this attribution tag.
    ///
    /// Membership follows PackageTagsList.Builder.add(package, Arrays.asList(value.split(";"))):
    /// leading and intermediate empty values remain members while trailing empty values are
    /// removed.
    pub fn allows_attribution_tag(&self, attribution_tag: &str) -> bool {
        self.metadata_attribution_tags.contains(attribution_tag)
    }
}

/// One active API-34 `PackageState` projected for AppOps boot initialization.
///
/// This is deliberately global Package state, not an installed-package or per-user query.
/// `AppOpsService.initializeUidStates` holds one unfiltered Package snapshot while it walks every
/// live User ID, so the caller receives the appId here and derives each full UID in its own
/// User-ordered loop. Package retains the ArrayMap ordering; this path does not read manifests.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackageAppOpsBootPackageState {
    package_name: String,
    app_id: u32,
}

impl PackageAppOpsBootPackageState {
    /// Key from `PackageManagerLocal.UnfilteredSnapshot.getPackageStates()`.
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    /// Non-user-specific PackageState appId.
    pub fn app_id(&self) -> u32 {
        self.app_id
    }
}

/// Reached unfiltered Package view. Retains the shared Computer until the consumer's loop ends.
pub struct PackageAppOpsBootSnapshot {
    _computer: Arc<super::computer::Computer>,
    states: Vec<PackageAppOpsBootPackageState>,
}
impl PackageAppOpsBootSnapshot {
    /// Same immutable package map order for every read of this view.
    pub fn package_states(&self) -> &[PackageAppOpsBootPackageState] {
        &self.states
    }
}

/// A signed `UserHandle` value passed through AppOps' public PackageManager query.
///
/// AppOps' reset flow receives this before PackageManager's public user-existence wrapper.  In
/// particular, special values such as `USER_ALL` remain negative values here; converting them to
/// an unsigned user ID would turn Java's no-UID result into a query for an unrelated user.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct PackageAppOpsSignedUserId(i32);

impl PackageAppOpsSignedUserId {
    /// Preserves the exact signed framework user value.
    pub const fn new(raw: i32) -> Self {
        Self(raw)
    }

    /// Returns the unmodified signed framework user value.
    pub const fn raw(self) -> i32 {
        self.0
    }
}

impl From<i32> for PackageAppOpsSignedUserId {
    fn from(raw: i32) -> Self {
        Self::new(raw)
    }
}

/// Nullable result shape of `ComputerEngine.getPackagesForUid` for AppOps management.
///
/// [`Self::Null`] is Java `null`. [`Self::Packages`] is a non-null Java `String[]` and may be
/// empty for a known shared UID whose members are all unavailable to the caller.  Keeping these
/// shapes separate lets the Package-to-AppOps adapter decide deliberately how its vector-only
/// consumer surface represents Java `null`; Package never uses an empty vector as a cache marker.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageAppOpsPackagesForUid {
    /// No Package or visible non-shared package result exists for the requested UID.
    Null,
    /// The Java non-null result in `SharedUserSetting.mPackages` membership order.
    Packages(Vec<String>),
}

impl PackageAppOpsPackagesForUid {
    /// Converts the nullable Java shape only when a consumer's ABI cannot express null.
    pub fn into_packages_or_empty(self) -> Vec<String> {
        match self {
            Self::Null => Vec::new(),
            Self::Packages(packages) => packages,
        }
    }
}

/// A typed Package-owner failure for the live AppOps management projections.
///
/// Ordinary no-package/no-UID outcomes use `Option` or [`PackageAppOpsPackagesForUid::Null`].
/// These errors instead mean the current Package snapshot cannot faithfully answer the query and
/// must not be hidden as an ordinary AppOps management miss.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackageAppOpsManagementError {
    /// An unsigned Rust UID cannot be represented by Android's signed Binder UID domain.
    InvalidUid(u32),
    /// An unsigned Rust caller UID cannot be represented by Android's signed Binder UID domain.
    InvalidCallingUid(u32),
    /// An unsigned Rust user ID cannot be represented by Android's signed framework user domain.
    InvalidUserId(u32),
    /// Package's immutable snapshot read lock was poisoned.
    SnapshotPoisoned,
    /// A required Package-owned sub-authority has not been attached to this snapshot.
    SnapshotUnavailable(&'static str),
    /// Settings, package registry, manifest, or UID-owner facts disagree within one snapshot.
    InconsistentState(String),
    /// AppsFilter/instant-app visibility could not be evaluated for the real Binder caller.
    Visibility(String),
}

impl fmt::Display for PackageAppOpsManagementError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUid(uid) => write!(
                formatter,
                "Android UID {uid} exceeds the signed Binder range"
            ),
            Self::InvalidCallingUid(uid) => {
                write!(
                    formatter,
                    "Binder calling UID {uid} exceeds the signed Android range"
                )
            }
            Self::InvalidUserId(user_id) => {
                write!(
                    formatter,
                    "Android user ID {user_id} exceeds the signed framework range"
                )
            }
            Self::SnapshotPoisoned => write!(formatter, "Package snapshot read lock poisoned"),
            Self::SnapshotUnavailable(authority) => {
                write!(
                    formatter,
                    "Package {authority} authority is not complete for AppOps management"
                )
            }
            Self::InconsistentState(error) => write!(
                formatter,
                "inconsistent Package AppOps management state: {error}"
            ),
            Self::Visibility(error) => write!(
                formatter,
                "Package AppOps management visibility failed: {error}"
            ),
        }
    }
}

impl std::error::Error for PackageAppOpsManagementError {}

impl PackageSnapshotAuthority {
    /// Mirrors `ComputerEngine.getPackagesForUid` for AppOps management under the current Binder
    /// identity.
    ///
    /// The returned [`PackageAppOpsPackagesForUid`] preserves Java null versus a known shared
    /// UID's non-null empty array, the original UID's user before SDK-sandbox remapping, shared
    /// UID membership order, installed state, instant-app behavior, and AppsFilter visibility.
    /// It takes a fresh Package snapshot on every call and retains no result cache.
    pub fn appops_management_packages_for_uid(
        &self,
        uid: u32,
    ) -> Result<PackageAppOpsPackagesForUid, PackageAppOpsManagementError> {
        let requested_uid =
            i32::try_from(uid).map_err(|_| PackageAppOpsManagementError::InvalidUid(uid))?;
        // AppOps deliberately chooses whether to clear identity around each call. Capture inside
        // this Package API so the active choice, rather than an adapter's earlier caller, drives
        // PackageManager visibility exactly as it does through Binder.
        let transaction = BinderTransactionContext::capture();
        let calling_uid = i32::try_from(transaction.calling_uid()).map_err(|_| {
            PackageAppOpsManagementError::InvalidCallingUid(transaction.calling_uid())
        })?;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| PackageAppOpsManagementError::SnapshotPoisoned)?;
        Self::appops_management_packages_for_uid_locked(&snapshot, requested_uid, calling_uid)
    }

    /// Mirrors the local `PackageManagerInternal.getPackageUid(package, 0, user)` query used by
    /// AppOps management.
    ///
    /// `PackageManagerInternalBase` supplies `Process.SYSTEM_UID` as the filter identity and
    /// does not invoke the public UserManager-existence or cross-user wrapper.  An absent
    /// per-user restriction therefore remains PackageUserState's installed-by-default state.
    /// This is a live snapshot query, not a Permission attribution projection or cache.
    pub fn appops_management_package_uid(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<Option<u32>, PackageAppOpsManagementError> {
        ensure_appops_management_unsigned_user_id(user_id)?;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| PackageAppOpsManagementError::SnapshotPoisoned)?;
        Self::appops_management_package_uid_locked(&snapshot, user_id, package_name)
    }

    /// Mirrors AppOps' public PackageManager UID lookup with
    /// `MATCH_UNINSTALLED_PACKAGES` under the current Binder identity.
    ///
    /// The signed user is intentionally not normalized. AppOps must first retain its existing
    /// ActivityManager `handleIncomingUser` boundary; this narrow Package fact then preserves the
    /// public PackageManager user-existence result for special/unknown users and its real caller
    /// visibility for an installed or uninstalled package.
    pub fn appops_management_package_uid_including_uninstalled(
        &self,
        user_id: PackageAppOpsSignedUserId,
        package_name: &str,
    ) -> Result<Option<u32>, PackageAppOpsManagementError> {
        let transaction = BinderTransactionContext::capture();
        let calling_uid = i32::try_from(transaction.calling_uid()).map_err(|_| {
            PackageAppOpsManagementError::InvalidCallingUid(transaction.calling_uid())
        })?;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| PackageAppOpsManagementError::SnapshotPoisoned)?;
        Self::appops_management_package_uid_including_uninstalled_locked(
            &snapshot,
            user_id,
            package_name,
            calling_uid,
        )
    }

    /// Mirrors `PackageManagerInternal.getUidTargetSdkVersion` for one full UID.
    ///
    /// SDK-sandbox UIDs are remapped through Package's live sandbox-service owner, a shared UID
    /// reports the minimum target SDK of its active members, and an unknown appId returns
    /// API-34's `Build.VERSION_CODES.CUR_DEVELOPMENT` (`10000`).
    pub fn appops_management_uid_target_sdk_version(
        &self,
        uid: u32,
    ) -> Result<i32, PackageAppOpsManagementError> {
        let uid = i32::try_from(uid).map_err(|_| PackageAppOpsManagementError::InvalidUid(uid))?;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| PackageAppOpsManagementError::SnapshotPoisoned)?;
        Self::appops_management_uid_target_sdk_version_locked(&snapshot, uid)
    }

    pub(super) fn appops_management_packages_for_uid_locked(
        snapshot: &PackageSnapshot,
        requested_uid: i32,
        calling_uid: i32,
    ) -> Result<PackageAppOpsPackagesForUid, PackageAppOpsManagementError> {
        let requested_uid_u32 = u32::try_from(requested_uid).map_err(|_| {
            PackageAppOpsManagementError::InconsistentState(
                "negative UID reached AppOps management package query".to_owned(),
            )
        })?;
        // Java derives the target user before replacing an SDK-sandbox UID's appId.
        let user_id = requested_uid_u32 / PER_USER_RANGE;
        let app_id = appops_management_query_app_id(snapshot, requested_uid)?;
        match appops_management_uid_owner(snapshot, app_id)? {
            AppOpsManagementUidOwner::Unknown => Ok(PackageAppOpsPackagesForUid::Null),
            AppOpsManagementUidOwner::Shared(package_names) => {
                let visibility = appops_management_visibility(snapshot)?;
                if visibility
                    .caller(calling_uid)
                    .map_err(|error| PackageAppOpsManagementError::Visibility(error.to_string()))?
                    .is_instant_app()
                {
                    // `getPackagesForUidInternalBody` rejects all shared UID members for an
                    // instant caller before walking `SharedUserSetting.mPackages`.
                    return Ok(PackageAppOpsPackagesForUid::Null);
                }
                let mut packages = Vec::new();
                for package_name in package_names {
                    let Some((member_app_id, _)) =
                        appops_management_package_facts(snapshot, &package_name, true)?
                    else {
                        return Err(PackageAppOpsManagementError::InconsistentState(format!(
                            "shared UID appId {app_id} member {package_name:?} has no active Package setting"
                        )));
                    };
                    if member_app_id != app_id {
                        return Err(PackageAppOpsManagementError::InconsistentState(format!(
                            "shared UID appId {app_id} member {package_name:?} has appId {member_app_id}"
                        )));
                    }
                    // `getUserStateOrDefault` is installed if this known package has no explicit
                    // restriction record for the queried user.
                    if snapshot
                        .user_states
                        .state(user_id, &package_name)
                        .unwrap_or_default()
                        .installed
                        && !visibility
                            .filter_app_access(&package_name, calling_uid, user_id, false)
                            .map_err(|error| {
                                PackageAppOpsManagementError::Visibility(error.to_string())
                            })?
                    {
                        packages.push(package_name);
                    }
                }
                // A known shared UID retains Java's non-null empty-array result when every
                // member is uninstalled or hidden from this caller.
                Ok(PackageAppOpsPackagesForUid::Packages(packages))
            }
            AppOpsManagementUidOwner::Package(package_name) => {
                let Some((package_app_id, _)) =
                    appops_management_package_facts(snapshot, &package_name, true)?
                else {
                    return Err(PackageAppOpsManagementError::InconsistentState(format!(
                        "non-shared appId {app_id} owner {package_name:?} has no active Package setting"
                    )));
                };
                if package_app_id != app_id {
                    return Err(PackageAppOpsManagementError::InconsistentState(format!(
                        "non-shared appId {app_id} owner {package_name:?} has appId {package_app_id}"
                    )));
                }
                if !snapshot
                    .user_states
                    .state(user_id, &package_name)
                    .unwrap_or_default()
                    .installed
                {
                    return Ok(PackageAppOpsPackagesForUid::Null);
                }
                let visibility = appops_management_visibility(snapshot)?;
                if visibility
                    .filter_app_access(&package_name, calling_uid, user_id, false)
                    .map_err(|error| PackageAppOpsManagementError::Visibility(error.to_string()))?
                {
                    Ok(PackageAppOpsPackagesForUid::Null)
                } else {
                    Ok(PackageAppOpsPackagesForUid::Packages(vec![package_name]))
                }
            }
        }
    }

    fn appops_management_package_uid_locked(
        snapshot: &PackageSnapshot,
        user_id: u32,
        package_name: &str,
    ) -> Result<Option<u32>, PackageAppOpsManagementError> {
        let Some((app_id, _)) = appops_management_package_facts(snapshot, package_name, true)?
        else {
            return Ok(None);
        };
        if !snapshot
            .user_states
            .state(user_id, package_name)
            .unwrap_or_default()
            .installed
        {
            return Ok(None);
        }
        let visibility = appops_management_visibility(snapshot)?;
        if visibility
            .filter_app_access(package_name, SYSTEM_UID, user_id, false)
            .map_err(|error| PackageAppOpsManagementError::Visibility(error.to_string()))?
        {
            return Ok(None);
        }
        appops_management_uid_for_user(user_id, app_id).map(Some)
    }

    fn appops_management_package_uid_including_uninstalled_locked(
        snapshot: &PackageSnapshot,
        signed_user_id: PackageAppOpsSignedUserId,
        package_name: &str,
        calling_uid: i32,
    ) -> Result<Option<u32>, PackageAppOpsManagementError> {
        // The public PackageManager wrapper asks UserManager whether this exact signed value
        // exists. Special values (for example USER_ALL) are not rewritten into an unsigned ID.
        let user_id = match u32::try_from(signed_user_id.raw()) {
            Ok(user_id) if snapshot.user_states.contains_user(user_id) => user_id,
            Ok(_) | Err(_) => return Ok(None),
        };
        let Some((app_id, _)) = appops_management_package_facts(snapshot, package_name, true)?
        else {
            return Ok(None);
        };
        let visibility = appops_management_visibility(snapshot)?;
        // MATCH_UNINSTALLED_PACKAGES changes the PackageState match, not the caller's AppsFilter
        // policy. Passing `filter_uninstalled=false` retains the matching uninstalled package.
        if visibility
            .filter_app_access(package_name, calling_uid, user_id, false)
            .map_err(|error| PackageAppOpsManagementError::Visibility(error.to_string()))?
        {
            return Ok(None);
        }
        appops_management_uid_for_user(user_id, app_id).map(Some)
    }

    fn appops_management_uid_target_sdk_version_locked(
        snapshot: &PackageSnapshot,
        requested_uid: i32,
    ) -> Result<i32, PackageAppOpsManagementError> {
        let app_id = appops_management_query_app_id(snapshot, requested_uid)?;
        match appops_management_uid_owner(snapshot, app_id)? {
            AppOpsManagementUidOwner::Unknown => Ok(CUR_DEVELOPMENT_TARGET_SDK),
            AppOpsManagementUidOwner::Shared(package_names) => {
                let mut target_sdk_version = CUR_DEVELOPMENT_TARGET_SDK;
                for package_name in package_names {
                    let Some((member_app_id, member_target_sdk_version)) =
                        appops_management_package_facts(snapshot, &package_name, false)?
                    else {
                        return Err(PackageAppOpsManagementError::InconsistentState(format!(
                            "shared UID appId {app_id} member {package_name:?} has no active Package setting"
                        )));
                    };
                    if member_app_id != app_id {
                        return Err(PackageAppOpsManagementError::InconsistentState(format!(
                            "shared UID appId {app_id} member {package_name:?} has appId {member_app_id}"
                        )));
                    }
                    target_sdk_version = target_sdk_version.min(member_target_sdk_version);
                }
                Ok(target_sdk_version)
            }
            AppOpsManagementUidOwner::Package(package_name) => {
                let Some((package_app_id, target_sdk_version)) =
                    appops_management_package_facts(snapshot, &package_name, false)?
                else {
                    return Err(PackageAppOpsManagementError::InconsistentState(format!(
                        "non-shared appId {app_id} owner {package_name:?} has no active Package setting"
                    )));
                };
                if package_app_id != app_id {
                    return Err(PackageAppOpsManagementError::InconsistentState(format!(
                        "non-shared appId {app_id} owner {package_name:?} has appId {package_app_id}"
                    )));
                }
                Ok(target_sdk_version)
            }
        }
    }

    fn appops_activity_recognizer_service_locked(
        snapshot: &super::PackageSnapshot,
        package_name: &str,
    ) -> Result<Option<(String, PackageActivityRecognizerServiceProjection)>, String> {
        if snapshot.generation == 0 {
            return Err(
                "Package snapshot generation is zero for AppOpsPolicy activity-recognizer query"
                    .to_owned(),
            );
        }
        let manifests = snapshot.manifests.as_ref().ok_or_else(|| {
            "Package manifest authority is not complete for AppOpsPolicy activity-recognizer query"
                .to_owned()
        })?;
        let apps_filter = snapshot.apps_filter.as_ref().ok_or_else(|| {
            "Package AppsFilter authority is not complete for AppOpsPolicy activity-recognizer query"
                .to_owned()
        })?;
        if snapshot.user_states.registry(SYSTEM_USER_ID).is_none() {
            return Err(
                "Package system-user state is not complete for AppOpsPolicy activity-recognizer query"
                    .to_owned(),
            );
        }

        // packages.xml is authoritative. A missing setting is the same no-package result that a
        // package-constrained PackageManager resolution returns; a setting without its reconciled
        // manifest is incomplete owner state and must not become a false membership answer.
        let Some(setting) = snapshot.settings.package(package_name) else {
            return Ok(None);
        };
        if setting.app_id() >= PER_USER_RANGE {
            return Err(format!(
                "Package setting {package_name:?} has invalid AppOps activity-recognizer appId {}",
                setting.app_id()
            ));
        }
        let manifest = manifests.package(package_name).ok_or_else(|| {
            format!(
                "active Package setting {package_name:?} has no reconciled manifest for AppOpsPolicy activity-recognizer query"
            )
        })?;

        // This is AppOpsPolicy.updateActivityRecognizerTags' system-server resolution: package
        // constrained, system user, both direct-Boot classes, and disabled-until-used components.
        // Do not add MATCH_SYSTEM_ONLY; Role owns the independent system-role qualification.
        let resolved = ComponentResolver::new(
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            apps_filter,
        )
        .query(&ComponentQuery {
            intent: IntentQuery {
                action: Some(ACTION_ACTIVITY_RECOGNIZER.to_owned()),
                package_name: Some(package_name.to_owned()),
                ..IntentQuery::default()
            },
            kind: ComponentKind::Service,
            flags: MATCH_DISABLED_UNTIL_USED_COMPONENTS
                | MATCH_DIRECT_BOOT_AWARE
                | MATCH_DIRECT_BOOT_UNAWARE,
            user_id: SYSTEM_USER_ID,
            calling_uid: SYSTEM_UID,
        })
        // resolveServiceAsUser takes the first ResolveInfo in PackageManager resolver order. It
        // does not merge metadata from lower-ranked matching services.
        .into_iter()
        .next();
        let Some(resolved) = resolved else {
            return Ok(None);
        };
        if resolved.package_name != package_name {
            return Err(format!(
                "Package activity-recognizer resolution for {package_name:?} escaped to {:?}",
                resolved.package_name
            ));
        }
        if resolved.uid != setting.app_id() {
            return Err(format!(
                "resolved activity-recognizer service {package_name:?}/{} has UID {} inconsistent with Package appId {}",
                resolved.class_name,
                resolved.uid,
                setting.app_id()
            ));
        }
        let component = manifest
            .components
            .iter()
            .find(|component| {
                component.kind == ComponentKind::Service
                    && component.class_name == resolved.class_name
            })
            .ok_or_else(|| {
                format!(
                    "resolved activity-recognizer service {package_name:?}/{} has no matching manifest component",
                    resolved.class_name
                )
            })?;
        let allow_listed_tags_metadata =
            match component.meta_data.get(ACTIVITY_RECOGNITION_TAGS_META_DATA) {
                Some(ManifestMetaDataValue::String(value)) => Some(value.clone()),
                _ => None,
            };
        Ok(Some((
            resolved.class_name,
            PackageActivityRecognizerServiceProjection {
                app_id: setting.app_id(),
                package_name: package_name.to_owned(),
                allow_listed_tags_metadata,
            },
        )))
    }

    /// Resolves the original system-user AppOpsPolicy service once at a constructor or callback
    /// boundary. It uses both direct-boot classes and MATCH_DISABLED_UNTIL_USED_COMPONENTS;
    /// generic system-service candidate queries have different flags and are not substituted.
    pub fn appops_resolve_activity_recognizer_service(
        &self,
        package_name: &str,
    ) -> Result<Option<PackageActivityRecognizerServiceProjection>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        Self::appops_activity_recognizer_service_locked(&snapshot, package_name)
            .map(|result| result.map(|(_, service)| service))
    }

    fn appops_activity_recognizer_attribution_projection_locked(
        snapshot: &super::PackageSnapshot,
        app_id: u32,
        package_name: &str,
    ) -> Result<Option<PackageActivityRecognizerAttributionProjection>, String> {
        let Some((service_class_name, service)) =
            Self::appops_activity_recognizer_service_locked(snapshot, package_name)?
        else { return Ok(None); };
        // The old synchronous membership projection remains for existing callers, but AppOpsPolicy
        // now stores this result only at its original constructor/listener boundaries.
        if service.app_id != app_id {
            return Ok(None);
        }
        let metadata_attribution_tags = service
            .allow_listed_tags_metadata
            .as_deref()
            .filter(|value| !value.is_empty())
            .map(|value| java_split_drop_trailing(value, ';').into_iter().collect())
            .unwrap_or_default();
        Ok(Some(PackageActivityRecognizerAttributionProjection {
            package_generation: snapshot.generation,
            app_id,
            package_name: service.package_name,
            service_class_name,
            metadata_attribution_tags,
        }))
    }

    /// Resolves the current system-user activity-recognizer service for one package.
    ///
    /// The AppOps appId must be a nonnegative Android appId. Ok(None) means the package is absent
    /// for this resolution, unavailable to the system-user query, or has no matching service. A
    /// resolved service with absent, non-string, or empty allow-list metadata returns Some with no
    /// permitted tags, matching Bundle.getString plus TextUtils.isEmpty in API 34.
    pub fn appops_activity_recognizer_attribution_projection(
        &self,
        app_id: i32,
        package_name: &str,
    ) -> Result<Option<PackageActivityRecognizerAttributionProjection>, String> {
        let app_id = u32::try_from(app_id).map_err(|_| {
            format!(
                "AppOpsPolicy activity-recognizer appId {app_id} is outside Android's nonnegative range"
            )
        })?;
        if app_id >= PER_USER_RANGE {
            return Err(format!(
                "AppOpsPolicy activity-recognizer appId {app_id} is outside Android's appId range"
            ));
        }
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        Self::appops_activity_recognizer_attribution_projection_locked(
            &snapshot,
            app_id,
            package_name,
        )
    }

    /// Returns whether a previously returned activity-recognizer projection is still current.
    ///
    /// This takes a fresh Package read and resolves the selected service again. A replaced
    /// snapshot generation or a changed resolution/metadata result returns false. AppOpsPolicy's
    /// synchronous path uses the boolean helper below and therefore keeps no cross-call cache.
    pub fn appops_activity_recognizer_attribution_is_current(
        &self,
        projection: &PackageActivityRecognizerAttributionProjection,
    ) -> Result<bool, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        if projection.package_generation == 0
            || projection.package_generation != snapshot.generation
        {
            return Ok(false);
        }
        let current = Self::appops_activity_recognizer_attribution_projection_locked(
            &snapshot,
            projection.app_id,
            &projection.package_name,
        )?;
        Ok(current.as_ref() == Some(projection))
    }

    /// AppOpsPolicy's live, zero-cache activity-recognizer metadata membership query.
    ///
    /// This exposes only the Package fact needed after Role independently confirms
    /// ROLE_SYSTEM_ACTIVITY_RECOGNIZER. Package does not query or retain Role, Location, Voice,
    /// or AppOps state.
    pub fn appops_has_activity_recognizer_attribution_tag(
        &self,
        app_id: i32,
        package_name: &str,
        attribution_tag: &str,
    ) -> Result<bool, String> {
        Ok(self
            .appops_activity_recognizer_attribution_projection(app_id, package_name)?
            .map(|projection| projection.allows_attribution_tag(attribution_tag))
            .unwrap_or(false))
    }

    /// Projects the complete active PackageState map used by API-34
    /// `AppOpsService.initializeUidStates`.
    ///
    /// This intentionally does not inspect `PackageUserState.installed`: AOSP obtains its map
    /// from `Computer.getPackageStates()` and then initializes every map entry for every User.
    /// The resulting vector is ephemeral and preserves the source ArrayMap order; it is not a
    /// Package or AppOps cache.
    pub fn appops_boot_snapshot(&self) -> Result<PackageAppOpsBootSnapshot, String> {
        let computer = self.computer_snapshots.unfiltered(self)?;
        let states = computer
            .state
            .settings
            .packages_in_array_map_order()
            .map(|(package_name, setting)| PackageAppOpsBootPackageState {
                package_name: package_name.to_owned(),
                app_id: setting.app_id(),
            })
            .collect();
        Ok(PackageAppOpsBootSnapshot {
            _computer: computer,
            states,
        })
    }

    /// Mirrors the three-argument `PackageManagerInternal.filterAppAccess`, including its
    /// `filterUninstalled=true` default and independently supplied target user.
    pub fn appops_filter_app_access(
        &self,
        package_name: &str,
        calling_uid: u32,
        target_user_id: u32,
    ) -> Result<bool, String> {
        let calling_uid = i32::try_from(calling_uid)
            .map_err(|_| format!("Binder calling UID {calling_uid} exceeds Android range"))?;
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        let manifests = snapshot
            .manifests
            .as_ref()
            .ok_or_else(|| "Package manifest authority is not complete for AppOps".to_owned())?;
        let apps_filter = snapshot
            .apps_filter
            .as_ref()
            .ok_or_else(|| "Package AppsFilter authority is not complete for AppOps".to_owned())?;
        PackageVisibility::new(
            &snapshot.packages,
            &snapshot.settings,
            manifests,
            &snapshot.user_states,
            &snapshot.uid_owners,
            apps_filter,
            &snapshot.visibility_state,
        )
        .filter_app_access(package_name, calling_uid, target_user_id, true)
        .map_err(|error| error.to_string())
    }

    /// Exact Package-selected supplemental SDK sandbox service package.
    pub fn appops_sdk_sandbox_package_name(&self) -> Result<Option<String>, String> {
        let snapshot = self
            .snapshot
            .read()
            .map_err(|_| "Package snapshot read lock poisoned".to_owned())?;
        Ok(snapshot
            .uid_owners
            .sdk_sandbox_package_name()
            .map(str::to_owned))
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum AppOpsManagementUidOwner {
    Unknown,
    Shared(Vec<String>),
    Package(String),
}

fn ensure_appops_management_unsigned_user_id(
    user_id: u32,
) -> Result<(), PackageAppOpsManagementError> {
    i32::try_from(user_id)
        .map(|_| ())
        .map_err(|_| PackageAppOpsManagementError::InvalidUserId(user_id))
}

/// Applies the one SDK-sandbox remap shared by `getPackagesForUid` and
/// `getUidTargetSdkVersion`.
fn appops_management_query_app_id(
    snapshot: &PackageSnapshot,
    requested_uid: i32,
) -> Result<u32, PackageAppOpsManagementError> {
    let queried_uid = if is_sdk_sandbox_uid(requested_uid) {
        snapshot
            .uid_owners
            .base_sdk_sandbox_uid()
            .map_err(|error| {
                PackageAppOpsManagementError::InconsistentState(format!(
                    "SDK sandbox Package owner is unavailable: {error}"
                ))
            })?
    } else {
        requested_uid
    };
    let app_id = u32::try_from(app_id(queried_uid)).map_err(|_| {
        PackageAppOpsManagementError::InconsistentState(format!(
            "Android UID {queried_uid} has a negative Package appId"
        ))
    })?;
    if app_id >= PER_USER_RANGE {
        return Err(PackageAppOpsManagementError::InconsistentState(format!(
            "Android UID {queried_uid} has Package appId {app_id} outside the per-user range"
        )));
    }
    Ok(app_id)
}

/// Resolves Settings' one PackageState or SharedUserSetting owner for an appId.
///
/// The package vector is intentionally reconstructed from the preserved settings document on
/// every query.  It is the source order used to populate `SharedUserSetting.mPackages`, not the
/// unrelated `ArrayMap` order used by `Computer.getPackageStates()`.
fn appops_management_uid_owner(
    snapshot: &PackageSnapshot,
    app_id: u32,
) -> Result<AppOpsManagementUidOwner, PackageAppOpsManagementError> {
    if app_id >= PER_USER_RANGE {
        return Err(PackageAppOpsManagementError::InconsistentState(format!(
            "AppOps management requested invalid Package appId {app_id}"
        )));
    }
    let package_names = snapshot
        .settings
        .package_names_in_persisted_order()
        .map_err(PackageAppOpsManagementError::InconsistentState)?;
    if let Some(shared_user_name) = snapshot
        .settings
        .shared_user_name(app_id)
        .map(str::to_owned)
    {
        let shared_user = snapshot
            .settings
            .shared_user(&shared_user_name)
            .ok_or_else(|| {
                PackageAppOpsManagementError::InconsistentState(format!(
                    "shared-user mapping for appId {app_id} refers to missing record {shared_user_name:?}"
                ))
            })?;
        if shared_user.app_id() != app_id {
            return Err(PackageAppOpsManagementError::InconsistentState(format!(
                "shared-user record {shared_user_name:?} owns appId {}, not {app_id}",
                shared_user.app_id()
            )));
        }
        let mut members = Vec::new();
        for package_name in package_names {
            let setting = snapshot.settings.package(&package_name).ok_or_else(|| {
                PackageAppOpsManagementError::InconsistentState(format!(
                    "persisted Package order refers to missing setting {package_name:?}"
                ))
            })?;
            if setting.app_id() != app_id {
                continue;
            }
            if !setting.has_shared_user() {
                return Err(PackageAppOpsManagementError::InconsistentState(format!(
                    "Package setting {package_name:?} uses shared appId {app_id} without a shared-user binding"
                )));
            }
            members.push(package_name);
        }
        return Ok(AppOpsManagementUidOwner::Shared(members));
    }

    let mut owner = None;
    for package_name in package_names {
        let setting = snapshot.settings.package(&package_name).ok_or_else(|| {
            PackageAppOpsManagementError::InconsistentState(format!(
                "persisted Package order refers to missing setting {package_name:?}"
            ))
        })?;
        if setting.app_id() != app_id {
            continue;
        }
        if setting.has_shared_user() {
            return Err(PackageAppOpsManagementError::InconsistentState(format!(
                "Package setting {package_name:?} has a shared-user binding but appId {app_id} has no shared-user record"
            )));
        }
        if let Some(previous) = owner.replace(package_name.clone()) {
            return Err(PackageAppOpsManagementError::InconsistentState(format!(
                "Package Settings has multiple non-shared records for appId {app_id}: {previous:?} and {package_name:?}"
            )));
        }
    }
    Ok(owner.map_or(
        AppOpsManagementUidOwner::Unknown,
        AppOpsManagementUidOwner::Package,
    ))
}

/// Returns one active Package setting's appId and manifest target SDK.
///
/// A missing setting is an ordinary no-package result.  A setting without its reconciled manifest
/// is an incomplete Package authority, never an invented unknown UID or target-SDK fallback.
/// Visibility queries additionally require the matching live Package registry record because
/// AppsFilter and instant-app resolution use that same snapshot graph.
fn appops_management_package_facts(
    snapshot: &PackageSnapshot,
    package_name: &str,
    require_package_registry: bool,
) -> Result<Option<(u32, i32)>, PackageAppOpsManagementError> {
    let Some(setting) = snapshot.settings.package(package_name) else {
        return Ok(None);
    };
    let app_id = setting.app_id();
    if app_id >= PER_USER_RANGE {
        return Err(PackageAppOpsManagementError::InconsistentState(format!(
            "Package setting {package_name:?} has invalid appId {app_id}"
        )));
    }
    let manifests =
        snapshot
            .manifests
            .as_ref()
            .ok_or(PackageAppOpsManagementError::SnapshotUnavailable(
                "manifest",
            ))?;
    let manifest = manifests.package(package_name).ok_or_else(|| {
        PackageAppOpsManagementError::InconsistentState(format!(
            "active Package setting {package_name:?} has no reconciled manifest"
        ))
    })?;
    if require_package_registry {
        let record = snapshot.packages.package(package_name).ok_or_else(|| {
            PackageAppOpsManagementError::InconsistentState(format!(
                "active Package setting {package_name:?} has no Package registry record for visibility"
            ))
        })?;
        if record.uid != app_id {
            return Err(PackageAppOpsManagementError::InconsistentState(format!(
                "Package registry record {package_name:?} UID {} disagrees with settings appId {app_id}",
                record.uid
            )));
        }
    }
    Ok(Some((app_id, manifest.target_sdk_version)))
}

fn appops_management_visibility(
    snapshot: &PackageSnapshot,
) -> Result<PackageVisibility<'_>, PackageAppOpsManagementError> {
    let manifests =
        snapshot
            .manifests
            .as_ref()
            .ok_or(PackageAppOpsManagementError::SnapshotUnavailable(
                "manifest",
            ))?;
    let apps_filter =
        snapshot
            .apps_filter
            .as_ref()
            .ok_or(PackageAppOpsManagementError::SnapshotUnavailable(
                "AppsFilter",
            ))?;
    Ok(PackageVisibility::new(
        &snapshot.packages,
        &snapshot.settings,
        manifests,
        &snapshot.user_states,
        &snapshot.uid_owners,
        apps_filter,
        &snapshot.visibility_state,
    ))
}

fn appops_management_uid_for_user(
    user_id: u32,
    app_id: u32,
) -> Result<u32, PackageAppOpsManagementError> {
    ensure_appops_management_unsigned_user_id(user_id)?;
    if app_id >= PER_USER_RANGE {
        return Err(PackageAppOpsManagementError::InconsistentState(format!(
            "cannot compose UID from invalid Package appId {app_id}"
        )));
    }
    let uid = user_id
        .checked_mul(PER_USER_RANGE)
        .and_then(|base| base.checked_add(app_id))
        .ok_or(PackageAppOpsManagementError::InvalidUserId(user_id))?;
    i32::try_from(uid)
        .map(|_| uid)
        .map_err(|_| PackageAppOpsManagementError::InvalidUserId(user_id))
}

/// Java String.split with a one-character literal delimiter and default limit zero.
///
/// AppOpsPolicy uses tagsList.split(";"). TextUtils.isEmpty handles the empty source before this
/// helper; nonempty values retain leading/intermediate empties and remove every trailing empty
/// element.
fn java_split_drop_trailing(value: &str, delimiter: char) -> Vec<String> {
    let mut values = value
        .split(delimiter)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    while values.last().map(String::is_empty).unwrap_or(false) {
        values.pop();
    }
    values
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{PackageManagerNativeService, PackageSnapshot};
    use native_intent::IntentFilter;
    use crate::native_package_state::apps_filter::{AppsFilterConfig, AppsFilterState};
    use crate::native_package_state::features::FeatureRegistry;
    use crate::native_package_state::manifest::{
        ManifestComponent, ManifestMetaDataValue, PackageManifest, PackageManifestRegistry,
    };
    use crate::native_package_state::package_list::PackageRegistry;
    use crate::native_package_state::settings::PackageSettingsRegistry;
    use crate::native_package_state::uid_state::UidOwnerRegistry;
    use crate::native_package_state::user_state::{PackageUserStateRegistry, PackageUserStates};
    use crate::native_package_state::visibility::PackageVisibilityState;
    use std::collections::BTreeMap;

    fn activity_recognizer_service(
        class_name: &str,
        priority: i32,
        direct_boot_aware: bool,
        metadata_tags: Option<&str>,
    ) -> ManifestComponent {
        let mut filter = IntentFilter {
            priority,
            ..IntentFilter::default()
        };
        filter.actions.insert(ACTION_ACTIVITY_RECOGNIZER.to_owned());
        let mut meta_data = BTreeMap::new();
        if let Some(metadata_tags) = metadata_tags {
            meta_data.insert(
                ACTIVITY_RECOGNITION_TAGS_META_DATA.to_owned(),
                ManifestMetaDataValue::String(metadata_tags.to_owned()),
            );
        }
        ManifestComponent {
            kind: ComponentKind::Service,
            class_name: class_name.to_owned(),
            process_name: "com.example.recognizer".into(),
            enabled: true,
            direct_boot_aware,
            flags: 0,
            activity_theme_resource_id: 0,
            activity_launch_mode: 0,
            activity_soft_input_mode: 0,
            activity_config_changes: 0,
            activity_color_mode: 0,
            activity_ui_options: 0,
            activity_required_display_category: None,
            activity_document_launch_mode: 0,
            activity_max_recents: 8,
            activity_persistable_mode: 0,
            activity_screen_orientation: -1,
            activity_resize_mode: 4,
            activity_lock_task_launch_mode: 0,
            activity_requested_vr_component: None,
            activity_task_affinity: None,
            activity_target_activity: None,
            activity_rotation_animation: -1,
            activity_private_flags: 0,
            activity_icon_resource_id: 0,
            activity_window_layout: None, activity_max_aspect_ratio_bits: 0,
            activity_supports_size_changes: false,
            activity_min_aspect_ratio_bits: 0, activity_parent_activity_name: None,
            foreground_service_type: 0,
            service_presentation: None,
            permission: None,

            meta_data: meta_data.into(),
            label_resource_id: 0,
            non_localized_label: None,
            exported: true,
            visible_to_instant_apps: false,
            authorities: Box::default(),
            provider: None,
            split_name: None,
            attribution_tags: Box::default(),
            intent_filters: vec![filter].into(),
            intent_filter_presentation: vec![Default::default()].into(),
        }
    }

    fn authority() -> PackageSnapshotAuthority {
        let packages = PackageRegistry::parse(
            concat!(
                "com.example.target 10043 0 /data/target default:targetSdkVersion=34 none 0 1 0 @system\n",
                "com.example.caller 10044 0 /data/caller default:targetSdkVersion=34 none 0 1 0 @system\n",
            )
            .as_bytes(),
        )
        .unwrap();
        let settings = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.example.target" codePath="/data/target"
                    publicFlags="0" privateFlags="8" userId="10043"/>
                <package name="com.example.caller" codePath="/data/caller"
                    publicFlags="0" privateFlags="0" userId="10044"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        let mut manifests = PackageManifestRegistry::default();
        let mut target = PackageManifest {
            package_name: "com.example.target".to_owned(),
            ..PackageManifest::default()
        };
        target.attribution_tags.insert("camera".to_owned());
        manifests.insert(target).unwrap();
        let mut caller = PackageManifest {
            package_name: "com.example.caller".to_owned(),
            ..PackageManifest::default()
        };
        caller
            .queries_packages
            .insert("com.example.target".to_owned());
        manifests.insert(caller).unwrap();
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
                    <pkg name="com.example.target"><suspend-params suspending-package="android"/></pkg>
                    <pkg name="com.example.caller"/>
                </package-restrictions>"#
                    .as_slice(),
            )
            .unwrap(),
        );
        users.insert(
            10,
            PackageUserStateRegistry::parse(
                br#"<package-restrictions><pkg name="com.example.target" inst="false"/></package-restrictions>"#
                    .as_slice(),
            )
            .unwrap(),
        );
        let mut uid_owners = UidOwnerRegistry::default();
        uid_owners
            .set_sdk_sandbox_package("com.android.sdksandbox", 10_080)
            .unwrap();
        PackageManagerNativeService::new(
            PackageSnapshot::with_settings(packages, settings, FeatureRegistry::default())
                .with_runtime_state(users, uid_owners)
                .with_visibility_policy(manifests, apps_filter, PackageVisibilityState::default()),
        )
        .snapshot_authority()
    }

    fn activity_recognizer_authority() -> PackageSnapshotAuthority {
        let packages = PackageRegistry::parse(
            "com.example.recognizer 10043 0 /data/recognizer default:targetSdkVersion=34 none 0 1 0 @system\n"
                .as_bytes(),
        )
        .unwrap();
        let settings = PackageSettingsRegistry::parse(
            br#"<packages>
                <package name="com.example.recognizer" codePath="/data/recognizer"
                    publicFlags="0" privateFlags="0" userId="10043"/>
            </packages>"#
                .as_slice(),
        )
        .unwrap();
        let mut manifests = PackageManifestRegistry::default();
        manifests
            .insert(PackageManifest {
                package_name: "com.example.recognizer".to_owned(),
                components: vec![
                    // The high-priority result must win over this package's other matching
                    // service, exactly as resolveServiceAsUser takes the first result.
                    activity_recognizer_service(
                        "com.example.recognizer.High",
                        10,
                        true,
                        Some("high;;shared;"),
                    ),
                    activity_recognizer_service(
                        "com.example.recognizer.Low",
                        1,
                        false,
                        Some("low"),
                    ),
                ],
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
            SYSTEM_USER_ID,
            PackageUserStateRegistry::parse(
                br#"<package-restrictions>
                    <pkg name="com.example.recognizer"/>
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
    fn appops_projection_keeps_package_owner_semantics() {
        let authority = authority();
        assert!(!authority
            .appops_filter_app_access("com.example.target", 10_044, 0)
            .unwrap());
        assert!(authority
            .appops_filter_app_access("com.example.target", 10_044, 10)
            .unwrap());

        assert_eq!(
            authority.appops_sdk_sandbox_package_name().unwrap(),
            Some("com.android.sdksandbox".to_owned())
        );
        let inventory = authority.appops_boot_snapshot().unwrap();
        assert_eq!(inventory.package_states().len(), 2);
        let again = authority.appops_boot_snapshot().unwrap();
        assert!(Arc::ptr_eq(&inventory._computer, &again._computer));
        // initializeUidStates reads PackageState name/appId, never a parsed manifest.
        {
            let mut live = authority.snapshot.write().unwrap();
            live.manifests = None;
            live.on_computer_state_changed();
        }
        let next = authority
            .mutation_lock
            .with_lock(|| authority.appops_boot_snapshot().unwrap());
        assert_eq!(next.package_states(), inventory.package_states());
        assert!(!Arc::ptr_eq(&inventory._computer, &next._computer));
        assert!(inventory._computer.state.manifests.is_some());
        assert!(next._computer.state.manifests.is_none());
    }

    #[test]
    fn activity_recognizer_projection_uses_first_resolved_service_metadata_only() {
        let authority = activity_recognizer_authority();
        let projection = authority
            .appops_activity_recognizer_attribution_projection(10_043, "com.example.recognizer")
            .unwrap()
            .unwrap();

        assert_eq!(projection.package_generation(), 1);
        assert_eq!(projection.app_id(), 10_043);
        assert_eq!(projection.package_name(), "com.example.recognizer");
        assert_eq!(
            projection.service_class_name(),
            "com.example.recognizer.High"
        );
        assert!(projection.allows_attribution_tag("high"));
        // Java split retains this intermediate empty member but removes the trailing empty member
        // after shared.
        assert!(projection.allows_attribution_tag(""));
        assert!(projection.allows_attribution_tag("shared"));
        assert!(!projection.allows_attribution_tag("low"));
        assert!(authority
            .appops_has_activity_recognizer_attribution_tag(
                10_043,
                "com.example.recognizer",
                "high"
            )
            .unwrap());
        assert!(!authority
            .appops_has_activity_recognizer_attribution_tag(10_043, "com.example.recognizer", "low")
            .unwrap());
        assert!(authority
            .appops_activity_recognizer_attribution_projection(10_044, "com.example.recognizer")
            .unwrap()
            .is_none());
        assert!(authority
            .appops_activity_recognizer_attribution_projection(10_043, "missing.package")
            .unwrap()
            .is_none());
        assert!(authority
            .appops_activity_recognizer_attribution_projection(-1, "com.example.recognizer")
            .unwrap_err()
            .contains("nonnegative"));
    }

    #[test]
    fn activity_recognizer_projection_is_live_and_generation_current() {
        let authority = activity_recognizer_authority();
        let stale = authority
            .appops_activity_recognizer_attribution_projection(10_043, "com.example.recognizer")
            .unwrap()
            .unwrap();
        assert!(authority
            .appops_activity_recognizer_attribution_is_current(&stale)
            .unwrap());

        {
            let mut snapshot = authority.snapshot.write().unwrap();
            let manifests = snapshot.manifests.as_mut().unwrap();
            let mut manifest = manifests.package("com.example.recognizer").unwrap().clone();
            let component = &mut manifest.components[0];
            let mut metadata: BTreeMap<_, _> = component.meta_data.iter()
                .map(|(name, value)| (name.clone(), value.clone())).collect();
            metadata.insert(
                ACTIVITY_RECOGNITION_TAGS_META_DATA.to_owned(),
                ManifestMetaDataValue::String("replacement".to_owned()),
            );
            component.meta_data = metadata.into();
            manifests.upsert_reconciled(manifest).unwrap();
            snapshot.generation = 2;
        }

        assert!(!authority
            .appops_activity_recognizer_attribution_is_current(&stale)
            .unwrap());
        assert!(!authority
            .appops_has_activity_recognizer_attribution_tag(
                10_043,
                "com.example.recognizer",
                "high"
            )
            .unwrap());
        assert!(authority
            .appops_has_activity_recognizer_attribution_tag(
                10_043,
                "com.example.recognizer",
                "replacement"
            )
            .unwrap());
        let current = authority
            .appops_activity_recognizer_attribution_projection(10_043, "com.example.recognizer")
            .unwrap()
            .unwrap();
        assert_eq!(current.package_generation(), 2);
        assert!(authority
            .appops_activity_recognizer_attribution_is_current(&current)
            .unwrap());
    }
}
