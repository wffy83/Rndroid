// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! Permission-owned `AttributionSourceRegistry` and its Native Binder facade.
//!
//! Registration remains synchronous on the Binder pool thread and creates no Handler, Looper, or
//! executor. Package/Voice facts arrive through narrow read interfaces, while the cross-UID
//! permission check uses the in-process Package/Permission authorities selected by AMS.

#[cfg(not(native_services_image))]
extern crate self as native_permission_attribution_service;

use binder::{
    BinderFeatures, ExceptionCode, Interface, SpIBinder, Status, Strong, ThreadState,
};
use native_framework::framework_permission_aidl::aidl::android::content::AttributionSourceState::AttributionSourceState;
use crate::native_activity_manager_runtime::permission::{
    ActivityManagerPermissionAuthority, ActivityManagerUidPermissionSource,
};
use crate::native_activity_manager_runtime::broadcast_policy::BroadcastPolicyPermissionSource;
use native_framework::native_binder_process::BinderTransactionContext;
use crate::native_package_service::activity_manager_consumer::ActivityManagerPermissionGidSource;
use crate::native_package_service::PackageSnapshotAuthority;
use crate::native_permission_state::state::{
    PermissionStore, FLAG_PERMISSION_REVIEW_REQUIRED, PERMISSION_GRANTED, PER_USER_RANGE,
    PROTECTION_MASK_BASE, PROTECTION_SIGNATURE,
};
use native_permission_attribution_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionAttribution::{
    BnNativePermissionAttribution, INativePermissionAttribution,
};
use crate::native_user_client::UserSnapshotAuthority;
use std::fmt;
use std::sync::{Arc, Mutex, RwLock};

const SYSTEM_UID: u32 = 1_000;
const UPDATE_APP_OPS_STATS: &str = "android.permission.UPDATE_APP_OPS_STATS";
const ANDROID_M_API_LEVEL: i32 = 23;
const PROTECTION_FLAG_PRIVILEGED: u32 = 0x10;

/// Narrow Package/Voice facts consumed by `PermissionManagerService.AttributionSourceRegistry`.
pub trait PermissionAttributionEnvironment: Send + Sync {
    /// Maps only the active hotword isolated UID to its VoiceInteraction owner UID.
    fn resolve_hotword_uid(&self, uid: u32) -> Result<u32, String>;

    /// Installed package UID returned by PackageManagerInternal's system-identity local query.
    fn package_uid(&self, package_name: &str, user_id: u32) -> Result<Option<u32>, String>;
}

impl PermissionAttributionEnvironment for PackageSnapshotAuthority {
    fn resolve_hotword_uid(&self, uid: u32) -> Result<u32, String> {
        self.permission_attribution_resolve_hotword_uid(uid)
    }

    fn package_uid(&self, package_name: &str, user_id: u32) -> Result<Option<u32>, String> {
        self.permission_attribution_package_uid(package_name, user_id)
    }
}

/// AMS-compatible UID permission check consumed by attribution registration.
pub trait UidPermissionChecker: Send + Sync {
    /// Returns whether the UID holds `UPDATE_APP_OPS_STATS`.
    fn has_update_app_ops_stats(&self, uid: u32) -> Result<bool, String>;
}

/// Package identity needed by `PackageManager.checkUidPermission`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UidPermissionPackageIdentity {
    /// Package/shared-user appId used by Permission state.
    pub app_id: u32,
    /// Whether the installed UID belongs to an instant application.
    pub instant_app: bool,
}

/// Narrow Package owner lookup used by the UID permission path.
pub trait UidPermissionIdentitySource: Send + Sync {
    /// Returns the installed Package identity for this full UID, or `None` for system-config UIDs.
    fn package_identity_for_uid(
        &self,
        uid: u32,
    ) -> Result<Option<UidPermissionPackageIdentity>, String>;
}

impl UidPermissionIdentitySource for PackageSnapshotAuthority {
    fn package_identity_for_uid(
        &self,
        uid: u32,
    ) -> Result<Option<UidPermissionPackageIdentity>, String> {
        self.permission_uid_package_identity(uid).map(|identity| {
            identity.map(|identity| UidPermissionPackageIdentity {
                app_id: identity.app_id,
                instant_app: identity.instant_app,
            })
        })
    }
}

/// User authority lookup performed before Package/Permission checks a UID.
pub trait UidPermissionUserSource: Send + Sync {
    /// Mirrors `UserManagerInternal.exists` for one Android user ID.
    fn user_exists(&self, user_id: u32) -> Result<bool, String>;
}

/// PermissionManagerService's process-global check delegate.
///
/// The implementation lives with PermissionManagerService; this narrow callback lets the raw
/// Package/User/Permission UID source retained by AMS observe the same delegated UID without
/// moving shell-instrumentation state into AMS or this projection.
pub trait UidPermissionDelegate: Send + Sync {
    /// Returns the effective UID whose Permission grant state must be checked for this request.
    /// An inactive or non-matching delegation returns `uid` unchanged.
    fn delegated_uid(&self, uid: u32, permission: &str) -> u32;

    /// Returns whether API-34's shell delegate requires a cleared Binder identity around the
    /// underlying Package/User/Permission lookup. Non-shell implementations retain identity.
    fn delegated_uid_with_identity_clear(&self, uid: u32, permission: &str) -> (u32, bool) {
        (self.delegated_uid(uid, permission), false)
    }
}

impl UidPermissionUserSource for UserSnapshotAuthority {
    fn user_exists(&self, user_id: u32) -> Result<bool, String> {
        self.exists(user_id)
    }
}

/// Permission's implementation of PackageManager's final `checkUidPermission` step.
pub struct NativeUidPermissionSource {
    store: Arc<RwLock<PermissionStore>>,
    identities: Arc<dyn UidPermissionIdentitySource>,
    users: Arc<dyn UidPermissionUserSource>,
    delegate: Arc<dyn UidPermissionDelegate>,
}

impl NativeUidPermissionSource {
    /// Creates the in-process Package/User/Permission UID lookup.
    pub fn new(
        store: Arc<RwLock<PermissionStore>>,
        identities: Arc<dyn UidPermissionIdentitySource>,
        users: Arc<dyn UidPermissionUserSource>,
        delegate: Arc<dyn UidPermissionDelegate>,
    ) -> Self {
        Self {
            store,
            identities,
            users,
            delegate,
        }
    }
}

impl ActivityManagerUidPermissionSource for NativeUidPermissionSource {
    fn check_uid_permission(&self, permission: &str, uid: i32) -> Result<bool, String> {
        let Ok(uid) = u32::try_from(uid) else {
            return Ok(false);
        };
        let (uid, delegated) = self
            .delegate
            .delegated_uid_with_identity_clear(uid, permission);
        let _identity = delegated.then(native_framework::native_binder_process::BinderCallingIdentity::clear);
        if !self.users.user_exists(uid / PER_USER_RANGE)? {
            return Ok(false);
        }
        let identity = self.identities.package_identity_for_uid(uid)?;
        let store = self
            .store
            .read()
            .map_err(|_| "Permission state lock poisoned".to_owned())?;
        Ok(store.check_uid_permission(
            uid,
            identity.map(|identity| identity.app_id),
            identity
                .map(|identity| identity.instant_app)
                .unwrap_or(false),
            permission,
        ) == PERMISSION_GRANTED)
    }
}

impl ActivityManagerPermissionGidSource for NativeUidPermissionSource {
    fn permission_gids_for_uid(&self, uid: u32) -> Result<Vec<u32>, String> {
        if !self.users.user_exists(uid / PER_USER_RANGE)? {
            return Ok(Vec::new());
        }
        self.store
            .read()
            .map_err(|_| "Permission state lock poisoned".to_owned())?
            .gids_for_uid(uid)
            .into_iter()
            .map(|gid| {
                u32::try_from(gid)
                    .map_err(|_| format!("Permission owner returned invalid Android GID {gid}"))
            })
            .collect()
    }

    fn permission_gids(&self, permission: &str, user_id: u32) -> Result<Vec<u32>, String> {
        self.store
            .read()
            .map_err(|_| "Permission state lock poisoned".to_owned())?
            .gids_for_permission(permission, user_id)
            .into_iter()
            .map(|gid| {
                u32::try_from(gid)
                    .map_err(|_| format!("Permission owner returned invalid Android GID {gid}"))
            })
            .collect()
    }
}

impl BroadcastPolicyPermissionSource for NativeUidPermissionSource {
    fn is_permissions_review_required(
        &self,
        receiving_uid: u32,
        target_sdk_version: i32,
    ) -> Result<bool, String> {
        if target_sdk_version >= ANDROID_M_API_LEVEL {
            return Ok(false);
        }
        let store = self
            .store
            .read()
            .map_err(|_| "Permission state lock poisoned".to_owned())?;
        Ok(store
            .user_state(receiving_uid / PER_USER_RANGE)
            .and_then(|user| user.uid_state(receiving_uid % PER_USER_RANGE))
            .map(|uid| {
                uid.permission_states()
                    .any(|(_, permission)| permission.flags() & FLAG_PERMISSION_REVIEW_REQUIRED != 0)
            })
            .unwrap_or(false))
    }

    fn are_signature_only_permissions(&self, permissions: &[String]) -> Result<bool, String> {
        if permissions.is_empty() {
            return Ok(false);
        }
        let store = self
            .store
            .read()
            .map_err(|_| "Permission state lock poisoned".to_owned())?;
        Ok(permissions.iter().all(|permission| {
            store
                .registry()
                .permission(permission)
                .map_or(false, |definition| {
                    definition.protection_level()
                        & (PROTECTION_MASK_BASE | PROTECTION_FLAG_PRIVILEGED)
                        == PROTECTION_SIGNATURE
                })
        }))
    }
}

impl UidPermissionChecker for ActivityManagerPermissionAuthority {
    fn has_update_app_ops_stats(&self, uid: u32) -> Result<bool, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed Binder range"))?;
        self.check_permission(Some(UPDATE_APP_OPS_STATS), -1, uid)
    }
}

struct RegisteredAttribution {
    token: Option<SpIBinder>,
    source: AttributionSourceState,
}

/// Permission owner's in-memory attribution source authority.
pub struct PermissionAttributionRegistry {
    environment: Arc<dyn PermissionAttributionEnvironment>,
    permission_checker: Arc<dyn UidPermissionChecker>,
    registrations: Mutex<Vec<RegisteredAttribution>>,
}

impl PermissionAttributionRegistry {
    /// Attaches to the Package/Voice and in-process UID-permission authorities.
    pub fn new(
        environment: Arc<dyn PermissionAttributionEnvironment>,
        permission_checker: Arc<dyn UidPermissionChecker>,
    ) -> Self {
        Self {
            environment,
            permission_checker,
            registrations: Mutex::new(Vec::new()),
        }
    }

    #[cfg(test)]
    fn with_permission_checker(
        environment: Arc<dyn PermissionAttributionEnvironment>,
        permission_checker: Arc<dyn UidPermissionChecker>,
    ) -> Self {
        Self {
            environment,
            permission_checker,
            registrations: Mutex::new(Vec::new()),
        }
    }

    /// API-34 registration validation and token replacement ordering.
    pub fn register(
        &self,
        binder_calling_uid: u32,
        source: &AttributionSourceState,
    ) -> Result<(), PermissionAttributionError> {
        let calling_uid = self
            .environment
            .resolve_hotword_uid(binder_calling_uid)
            .map_err(PermissionAttributionError::Environment)?;
        let source_uid = source_uid(source).and_then(|uid| {
            self.environment
                .resolve_hotword_uid(uid)
                .map_err(PermissionAttributionError::Environment)
        })?;

        if source_uid != calling_uid && !self.has_update_app_ops_stats(calling_uid)? {
            return Err(PermissionAttributionError::Security(format!(
                "Cannot register attribution source for uid:{source_uid} from uid:{calling_uid}"
            )));
        }

        let user_id = if calling_uid == SYSTEM_UID {
            source_uid / PER_USER_RANGE
        } else {
            calling_uid / PER_USER_RANGE
        };
        let package_name = source.r#packageName.as_deref().ok_or_else(|| {
            PermissionAttributionError::Security(format!(
                "Cannot register attribution source without package from uid:{calling_uid}"
            ))
        })?;
        let package_uid = self
            .environment
            .package_uid(package_name, user_id)
            .map_err(PermissionAttributionError::Environment)?;
        if package_uid != Some(source_uid) {
            return Err(PermissionAttributionError::Security(format!(
                "Cannot register attribution source for package:{package_name} from uid:{calling_uid}"
            )));
        }

        if let Some(next) = next_source(source) {
            if next_source(next).is_some() && !self.is_registered(next)? {
                return Err(PermissionAttributionError::Security(
                    "Cannot register forged attribution source chain".to_owned(),
                ));
            }
        }

        let mut registrations = self.registrations.lock().map_err(|_| {
            PermissionAttributionError::Environment(
                "Permission attribution registry lock poisoned".to_owned(),
            )
        })?;
        if let Some(existing) = registrations
            .iter_mut()
            .find(|registered| registered.token == source.r#token)
        {
            existing.source = copy_source(source);
        } else {
            registrations.push(RegisteredAttribution {
                token: source.r#token.clone(),
                source: copy_source(source),
            });
        }
        Ok(())
    }

    /// Exact `AttributionSource.equals` lookup by the first source token.
    pub fn is_registered(
        &self,
        source: &AttributionSourceState,
    ) -> Result<bool, PermissionAttributionError> {
        let registrations = self.registrations.lock().map_err(|_| {
            PermissionAttributionError::Environment(
                "Permission attribution registry lock poisoned".to_owned(),
            )
        })?;
        Ok(registrations
            .iter()
            .find(|registered| registered.token == source.r#token)
            .map_or(false, |registered| {
                attribution_sources_equal(&registered.source, source)
            }))
    }

    fn has_update_app_ops_stats(&self, uid: u32) -> Result<bool, PermissionAttributionError> {
        self.permission_checker
            .has_update_app_ops_stats(uid)
            .map_err(PermissionAttributionError::Environment)
    }
}

fn source_uid(source: &AttributionSourceState) -> Result<u32, PermissionAttributionError> {
    u32::try_from(source.r#uid).map_err(|_| {
        PermissionAttributionError::Security(format!(
            "Cannot register attribution source for negative uid:{}",
            source.r#uid
        ))
    })
}

fn next_source(source: &AttributionSourceState) -> Option<&AttributionSourceState> {
    source.r#next.first()
}

fn copy_source(source: &AttributionSourceState) -> AttributionSourceState {
    AttributionSourceState {
        r#pid: source.r#pid,
        r#uid: source.r#uid,
        r#packageName: source.r#packageName.clone(),
        r#attributionTag: source.r#attributionTag.clone(),
        token: source.r#token.clone(),
        r#renouncedPermissions: source.r#renouncedPermissions.clone(),
        r#next: source.r#next.iter().map(copy_source).collect(),
    }
}

fn attribution_sources_equal(
    left: &AttributionSourceState,
    right: &AttributionSourceState,
) -> bool {
    left.r#uid == right.r#uid
        && left.r#packageName == right.r#packageName
        && left.r#attributionTag == right.r#attributionTag
        && left.r#token == right.r#token
        && left.r#renouncedPermissions == right.r#renouncedPermissions
        && match (next_source(left), next_source(right)) {
            (Some(left), Some(right)) => attribution_sources_equal(left, right),
            (None, None) => true,
            _ => false,
        }
}

/// Attribution registration failure. Only caller/source violations become SecurityException.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PermissionAttributionError {
    /// Forged UID/package/chain or missing cross-UID permission.
    Security(String),
    /// Required Package/Voice/Permission authority was unavailable.
    Environment(String),
}

impl fmt::Display for PermissionAttributionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Security(message) | Self::Environment(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for PermissionAttributionError {}

/// Synchronous Permission Binder facade for Native Framework and applications.
pub struct NativePermissionAttributionService {
    registry: Arc<PermissionAttributionRegistry>,
}

impl NativePermissionAttributionService {
    /// Creates an unpublished facade over the existing Permission authority.
    pub fn new(registry: Arc<PermissionAttributionRegistry>) -> Self {
        Self { registry }
    }

    /// Wraps the service without publishing a service name; publication remains host-owned.
    pub fn into_binder(self) -> Strong<dyn INativePermissionAttribution> {
        BnNativePermissionAttribution::new_binder(self, BinderFeatures::default())
    }
}

impl Interface for NativePermissionAttributionService {}

impl INativePermissionAttribution for NativePermissionAttributionService {
    fn r#registerAttributionSource(
        &self,
        attribution_source: &AttributionSourceState,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.registry
            .register(ThreadState::get_calling_uid(), attribution_source)
            .map_err(attribution_status)
    }

    fn r#isRegisteredAttributionSource(
        &self,
        attribution_source: &AttributionSourceState,
    ) -> binder::Result<bool> {
        let _transaction = BinderTransactionContext::capture();
        self.registry
            .is_registered(attribution_source)
            .map_err(attribution_status)
    }
}

fn attribution_status(error: PermissionAttributionError) -> Status {
    let message = error.to_string();
    match error {
        PermissionAttributionError::Security(_) => {
            Status::new_exception_str(ExceptionCode::SECURITY, Some(message))
        }
        PermissionAttributionError::Environment(_) => {
            Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    #[derive(Default)]
    struct TestEnvironment {
        package_uids: BTreeMap<(String, u32), u32>,
        hotword: Option<(u32, u32)>,
    }

    impl PermissionAttributionEnvironment for TestEnvironment {
        fn resolve_hotword_uid(&self, uid: u32) -> Result<u32, String> {
            Ok(self
                .hotword
                .filter(|(isolated, _)| *isolated == uid)
                .map_or(uid, |(_, owner)| owner))
        }

        fn package_uid(&self, package_name: &str, user_id: u32) -> Result<Option<u32>, String> {
            Ok(self
                .package_uids
                .get(&(package_name.to_owned(), user_id))
                .copied())
        }
    }

    struct TestPermissionChecker(bool);

    impl UidPermissionChecker for TestPermissionChecker {
        fn has_update_app_ops_stats(&self, _uid: u32) -> Result<bool, String> {
            Ok(self.0)
        }
    }

    struct TestUidIdentitySource;

    impl UidPermissionIdentitySource for TestUidIdentitySource {
        fn package_identity_for_uid(
            &self,
            _uid: u32,
        ) -> Result<Option<UidPermissionPackageIdentity>, String> {
            Ok(None)
        }
    }

    struct TestUserSource(BTreeSet<u32>);

    impl UidPermissionUserSource for TestUserSource {
        fn user_exists(&self, user_id: u32) -> Result<bool, String> {
            Ok(self.0.contains(&user_id))
        }
    }

    struct IdentityPermissionDelegate;

    impl UidPermissionDelegate for IdentityPermissionDelegate {
        fn delegated_uid(&self, uid: u32, _permission: &str) -> u32 {
            uid
        }
    }

    fn source(
        uid: u32,
        package_name: &str,
        token: Option<SpIBinder>,
        next: Vec<AttributionSourceState>,
    ) -> AttributionSourceState {
        AttributionSourceState {
            r#pid: -1,
            r#uid: i32::try_from(uid).unwrap(),
            r#packageName: Some(package_name.to_owned()),
            r#attributionTag: Some("tag".to_owned()),
            token,
            r#renouncedPermissions: Some(vec![Some("android.permission.CAMERA".to_owned())]),
            next,
        }
    }

    fn registry_for(uid: u32) -> Arc<PermissionAttributionRegistry> {
        let mut environment = TestEnvironment::default();
        environment
            .package_uids
            .insert(("com.test.source".to_owned(), uid / PER_USER_RANGE), uid);
        Arc::new(PermissionAttributionRegistry::with_permission_checker(
            Arc::new(environment),
            Arc::new(TestPermissionChecker(false)),
        ))
    }

    fn registry_with_cross_uid_permission(
        package_user_id: u32,
        source_uid: u32,
        allowed: bool,
    ) -> PermissionAttributionRegistry {
        let mut environment = TestEnvironment::default();
        environment
            .package_uids
            .insert(("com.test.source".to_owned(), package_user_id), source_uid);
        PermissionAttributionRegistry::with_permission_checker(
            Arc::new(environment),
            Arc::new(TestPermissionChecker(allowed)),
        )
    }

    #[test]
    fn binder_registry_uses_complete_source_equality_but_ignores_pid() {
        let uid = ThreadState::get_calling_uid();
        let registry = registry_for(uid);
        let binder = NativePermissionAttributionService::new(registry).into_binder();
        let token = binder.as_binder();
        let registered = source(uid, "com.test.source", Some(token), Vec::new());
        binder.r#registerAttributionSource(&registered).unwrap();
        assert!(binder.r#isRegisteredAttributionSource(&registered).unwrap());

        let mut different_pid = copy_source(&registered);
        different_pid.r#pid = 1234;
        assert!(binder
            .r#isRegisteredAttributionSource(&different_pid)
            .unwrap());
        different_pid.r#renouncedPermissions = None;
        assert!(!binder
            .r#isRegisteredAttributionSource(&different_pid)
            .unwrap());
    }

    #[test]
    fn forged_recursive_chain_must_have_registered_predecessor() {
        let uid = ThreadState::get_calling_uid();
        let registry = registry_for(uid);
        let binder = NativePermissionAttributionService::new(registry).into_binder();
        let token = binder.as_binder();
        let tail = source(uid, "com.test.source", Some(token.clone()), Vec::new());
        let middle = source(uid, "com.test.source", Some(token.clone()), vec![tail]);
        let root = source(
            uid,
            "com.test.source",
            Some(token),
            vec![copy_source(&middle)],
        );

        assert_eq!(
            binder
                .r#registerAttributionSource(&root)
                .unwrap_err()
                .exception_code(),
            ExceptionCode::SECURITY
        );
        binder.r#registerAttributionSource(&middle).unwrap();
        binder.r#registerAttributionSource(&root).unwrap();
        assert!(binder.r#isRegisteredAttributionSource(&root).unwrap());
    }

    #[test]
    fn cross_uid_registration_uses_activity_manager_permission_result() {
        let calling_uid = 10_042;
        let source_uid = 10_043;
        let source = source(source_uid, "com.test.source", None, Vec::new());

        let denied = registry_with_cross_uid_permission(0, source_uid, false);
        assert!(matches!(
            denied.register(calling_uid, &source),
            Err(PermissionAttributionError::Security(_))
        ));

        let allowed = registry_with_cross_uid_permission(0, source_uid, true);
        allowed.register(calling_uid, &source).unwrap();
    }

    #[test]
    fn system_registration_selects_the_resolved_source_user() {
        let source_uid = 1_010_043;
        let registry = registry_with_cross_uid_permission(10, source_uid, true);
        registry
            .register(
                SYSTEM_UID,
                &source(source_uid, "com.test.source", None, Vec::new()),
            )
            .unwrap();
    }

    #[test]
    fn activity_manager_and_permission_preserve_uid_and_user_checks() {
        let store = PermissionStore::new(
            Default::default(),
            BTreeMap::from([
                (2_000, BTreeSet::from([UPDATE_APP_OPS_STATS.to_owned()])),
                (1_002_000, BTreeSet::from([UPDATE_APP_OPS_STATS.to_owned()])),
            ]),
            Vec::new(),
        );
        let source = NativeUidPermissionSource::new(
            Arc::new(RwLock::new(store)),
            Arc::new(TestUidIdentitySource),
            Arc::new(TestUserSource(BTreeSet::from([0]))),
            Arc::new(IdentityPermissionDelegate),
        );
        let activity_manager = ActivityManagerPermissionAuthority::new(42);
        activity_manager
            .attach_uid_permission_source(Arc::new(source))
            .unwrap();
        assert!(activity_manager.has_update_app_ops_stats(0).unwrap());
        assert!(activity_manager.has_update_app_ops_stats(1_000).unwrap());
        assert!(activity_manager.has_update_app_ops_stats(2_000).unwrap());
        assert!(!activity_manager.has_update_app_ops_stats(99_123).unwrap());
        assert!(!activity_manager
            .has_update_app_ops_stats(1_002_000)
            .unwrap());
    }
}
