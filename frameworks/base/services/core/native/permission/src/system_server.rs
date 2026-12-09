// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! Sole production composition path for API-34 Permission in `system_server`.
//!
//! This module is intentionally a composition boundary, not a second Permission authority.  It
//! wires the existing Package, User, ActivityManager, AppOps and shared Runtime owners to the
//! one `PermissionStore`, and refuses ServiceManager publication until every cyclic dependency
//! has reached its real AOSP construction phase.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_permission_manager::checker_service::{
    PermissionCheckerAppOpRequest, PermissionCheckerAppOps, PermissionCheckerFinishRequest,
    PermissionCheckerPackageSource,
};
use crate::native_permission_manager::legacy_service::LegacyPermissionEnvironment;
use crate::native_permission_manager::manager_service::{
    NativePermissionChangeSource, OneTimePermissionUserManagerFactory, PermissionChangeQueue,
    PermissionChangeListeners, PermissionListenerDelivery,
};
use crate::native_permission_manager::owner::{
    PermissionAutoRevokeAppOps, PermissionCallerAuthorizer, PermissionInstallGrantFacts,
    PermissionInstallKind, PermissionInstallParams, PermissionInstallUserFacts,
    PermissionInstallerState,
    PermissionOwnerEffects, PermissionPackageInstallBatchRequest, PermissionPackageInstallRequest,
    PermissionBootSystemPackageRemovalRequest, PermissionRestorePackageFacts,
    PermissionPackageSnapshot, PermissionPackageSource, PermissionPersistenceScheduler,
    PermissionDisabledSystemPackageSnapshot, PermissionPackageUninstallPostRequest,
    PermissionPackageUninstallPreRequest, PermissionPackageUninstallTransaction,
    PermissionPolicyInitialization, PermissionPolicyInitializedCallback,
    PermissionRuntimePermissionPersistenceProjection, PermissionSoftRestrictedPolicy,
    PermissionUserSource,
    PermissionPolicyRuntimePermissionStateNotifier,
    RuntimePermissionControllerManager, validate_package_install_transaction_identity,
};
use crate::native_permission_manager::permission_policy::{
    NativePermissionPolicyService, PermissionPolicyActivityTaskAuthority,
    PermissionPolicyCarrierDefaultGrantAuthority, PermissionPolicyGrantState,
    PermissionPolicyPermissionAuthority, PermissionPolicyPermissionDefinition,
    PermissionPolicyRuntimePermissionListener,
    PermissionPolicySetupCompleteAuthority, PermissionPolicyStorageAuthority,
    PermissionPolicyTelephonyAuthority,
};
use crate::native_permission_manager::{
    PermissionActivityManagerAdapter, PermissionAppOpsAdapter, PermissionPackageAdapter,
    PermissionServiceBinders, PermissionServiceDependencies,
};
use binder::Strong;
use native_framework::native_permission_framework_client::IPermissionChecker;
use crate::native_activity_manager_runtime::permission::{
    ActivityManagerPermissionAuthority, ActivityManagerUidPermissionSource,
};
use native_framework::native_async_task_executor::Executor;
use crate::native_activity_manager_runtime::uid_observer::UidStateAuthority;
use native_framework::native_binder_process::BinderCallingIdentity;
use crate::native_device_policy_service::NativeDevicePolicyPermissionAdapter;
use native_framework::native_handler_runtime::{
    CallbackFailure, Handler, HandlerError, MessageOptions, ObjectToken, TypedEventDispatcher, TypedHandler,
    THREAD_PRIORITY_BACKGROUND,
};
use crate::native_package_service::{
    PackageKnownPackage, PackageKnownPackagesRaw, PackagePermissionRawSnapshot,
    PackagePermissionSnapshot as RawPackagePermissionSnapshot, PackageSigningFacts,
    PackageSnapshotAuthority,
};
use crate::native_package_service::uninstall_activity_manager_consumer::{
    PackageUninstallPermissionEffects, PackageUninstallPermissionPostRemovalProjection,
    PackageUninstallPermissionPreRemovalProjection, PackageUninstallPreparedPermissionEffects,
    PackageBootSystemPackagePermissionEffects, PackageBootSystemPackageRemovalFacts,
};
use native_permission_attribution_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionAttribution::INativePermissionAttribution;
use crate::native_permission_attribution_service::{
    NativeUidPermissionSource, PermissionAttributionEnvironment, UidPermissionIdentitySource,
    UidPermissionDelegate, UidPermissionUserSource,
};
use crate::native_permission_client::RolePermissionPackageSource;
use crate::native_permission_controller_backend::{
    NativePermissionControllerBackendService, PermissionControllerEffects,
    RuntimePermissionWriteScheduler,
};
use crate::native_permission_controller_one_time::controller_manager::NativeOneTimePermissionControllerManager;
use native_framework::native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionControllerBackend::INativePermissionControllerBackend;
use native_framework::native_permission_controller_backend_aidl::aidl::com::android::server::pm::nativepermission::INativePermissionManager::INativePermissionManager;
use crate::native_permission_one_time_runtime::one_time::{
    NativeOneTimeActivitySource, NativeOneTimeKilledDelaySource, OneTimeAlarmSource,
    OneTimeDeviceConfigReader, OneTimeKilledDelaySource, OneTimeMainQueue,
    OneTimePermissionTimeoutSink,
    OneTimePermissionUserManager, SystemOneTimeWallClock,
};
use crate::native_permission_state::state::{
    PermissionDefinition, PermissionGroupDefinition, PermissionPackageIdentity, PermissionStore,
    PermissionType, FLAG_PERMISSION_APPLY_RESTRICTION, FLAG_PERMISSION_REVIEW_REQUIRED,
    FLAG_PERMISSION_REVOKED_COMPAT, FLAGS_PERMISSION_RESTRICTION_ANY_EXEMPT,
};
use crate::native_permission_thread::PermissionThread;
use crate::native_service_thread::ServiceThread;
use crate::native_system_config::{PrivilegedPermissionPartition, SystemConfig};
use crate::native_user_client::UserSnapshotAuthority;
use openssl::sha::sha256;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard, RwLock, Weak};

const WHAT_KILL_UID_FOR_PERMISSION_CHANGE: i32 = 1;
const WHAT_PERMISSIONS_CHANGED: i32 = 1;
const FEATURE_AUTOMOTIVE: &str = "android.hardware.type.automotive";
const CONTROL_PRIVAPP_PERMISSIONS_PROPERTY: &str = "ro.control_privapp_permissions";
const CAR_SERVICE_PACKAGE_PROPERTY: &str = "ro.android.car.carservice.package";
const PLATFORM_PACKAGE_NAME: &str = "android";
const PROTECTION_FLAG_PRIVILEGED: u32 = 0x10;
const SIGNING_CAPABILITY_PERMISSION: u32 = 4;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Permission-owned adapter from one-time session expiry to `PermissionControllerManager`.
///
/// Session state invokes this adapter on system_server main. The manager performs the sole post
/// to `android.perm`, so the AOSP path does not acquire a duplicate intermediate queue hop.
pub struct NativePermissionControllerTimeoutSink {
    manager: Arc<NativeOneTimePermissionControllerManager>,
}

/// The real PermissionController client constructor retained by the system-server host until
/// API-34 `PermissionManagerServiceImpl.onSystemReady` reaches its final construction phase.
///
/// The implementation belongs to the PermissionController app/host integration. It must retain
/// the resolved system-user component and its death-aware AMS binding route, and must fail if that
/// real owner route has not been attached. It must not start a second thread or substitute a local
/// backup implementation; `handler` is the one process-shared `android.perm` Handler.
pub trait RuntimePermissionControllerManagerFactory: Send + Sync + 'static {
    fn create(
        &self,
        handler: Handler,
    ) -> Result<Arc<dyn RuntimePermissionControllerManager>, String>;
}

impl NativePermissionControllerTimeoutSink {
    /// Wraps the process-shared manager client constructed with Package/AMS's real route.
    pub fn new(manager: Arc<NativeOneTimePermissionControllerManager>) -> Self {
        Self { manager }
    }
}

impl OneTimePermissionTimeoutSink for NativePermissionControllerTimeoutSink {
    fn prepare_user(&self, user_id: u32, permission_handler: &Handler) -> Result<(), String> {
        self.manager.prepare_user(user_id, permission_handler)
    }

    fn notify_timeout(&self, user_id: u32, package_name: &str) -> Result<(), String> {
        self.manager
            .notify_one_time_permission_session_timeout(user_id, package_name)
    }
}

/// Reuses PermissionManager's exact FgThread listener and AMS kill effects for private
/// PermissionController mutations.
struct NativePermissionControllerEffects {
    downstream: Arc<dyn PermissionOwnerEffects>,
    policy_runtime_permission_notifier: Arc<dyn PermissionPolicyRuntimePermissionStateNotifier>,
}

impl PermissionControllerEffects for NativePermissionControllerEffects {
    fn ensure_runtime_permission_listener_identity(
        &self,
        package_name: Option<&str>,
        user_id: u32,
        app_id: u32,
    ) -> Result<(), String> {
        match package_name {
            Some(package_name) if !package_name.is_empty() => Ok(()),
            Some(_) => Err(format!(
                "PermissionController supplied an empty package identity for user/appId {user_id}/{app_id}"
            )),
            None => Err(format!(
                "PermissionController one-time mutation for user/appId {user_id}/{app_id} requires its owner-carried package identity before Permission can publish the API-34 runtime-state callback"
            )),
        }
    }

    fn permissions_changed(&self, uid: u32) -> Result<(), String> {
        self.downstream.permissions_changed(uid)
    }

    fn runtime_permission_state_changed(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), String> {
        self.policy_runtime_permission_notifier
            .runtime_permission_state_changed(package_name, user_id)
    }

    fn kill_uid_for_permission_change(
        &self,
        app_id: u32,
        user_id: i32,
        reason: &str,
    ) -> Result<(), String> {
        self.downstream
            .kill_uid_for_permission_change(app_id, user_id, reason)
    }
}

/// DevicePolicy's live owner identity used only by the retail-demo protection flag.
///
/// API-34 asks the `DevicePolicyManagerInternal` local service at decision time. The final host
/// supplies a phase-aware direct adapter; Permission does not call the DevicePolicy Binder and
/// does not turn an unavailable owner into an allow decision.
pub trait PermissionRetailDemoOwnerAuthority: Send + Sync + 'static {
    fn is_active_profile_or_device_owner(&self, uid: u32) -> Result<bool, String>;
}

impl PermissionRetailDemoOwnerAuthority for NativeDevicePolicyPermissionAdapter {
    fn is_active_profile_or_device_owner(&self, uid: u32) -> Result<bool, String> {
        NativeDevicePolicyPermissionAdapter::is_active_profile_or_device_owner(self, uid)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PrivilegedPermissionAllowlistMode {
    Disabled,
    Log,
    Enforce,
}

struct PrivilegedPermissionBootState {
    accepting_boot_violations: bool,
    violations: BTreeSet<String>,
}

#[derive(Clone)]
struct PermissionDeclarationPolicy {
    source_package: String,
    protection_level: u32,
    known_certs: BTreeSet<String>,
}

/// Permission-local conversion of Package facts into the Permission owner model.
///
/// Package returns one raw projection under its live snapshot lock. This adapter performs the
/// AOSP `PermissionManagerServiceImpl` signing, KnownPackages, OEM and privileged-allowlist
/// policy without moving those decisions into Package or retaining a Package snapshot.
pub struct NativePermissionPackageAuthority {
    package: Arc<PackageSnapshotAuthority>,
    system_config: Arc<SystemConfig>,
    retail_demo_owner: Arc<dyn PermissionRetailDemoOwnerAuthority>,
    privileged_allowlist_mode: PrivilegedPermissionAllowlistMode,
    privileged_allowlist_source_packages: BTreeSet<String>,
    privileged_boot: Mutex<PrivilegedPermissionBootState>,
}

/// Package-owned unpublished raw generations plus non-Package transaction context required to
/// construct one Permission install request.
///
/// The raw snapshots are opaque Package values assembled from one authoritative reconciled
/// generation. Package does not decode Permission policy and cannot supply
/// `PermissionInstallGrantFacts`; the builder below derives those facts from signing lineage,
/// KnownPackages and the shared SystemConfig authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionPackageInstallRawRequest {
    pub package_generation: u64,
    pub package_transaction_token: u64,
    pub kind: PermissionInstallKind,
    pub new_package_generation: PackagePermissionRawSnapshot,
    pub previous_package_generation: Option<PackagePermissionRawSnapshot>,
    pub previous_app_id: Option<u32>,
    pub users: Vec<PermissionPackageInstallRawUserFacts>,
    pub install_user_ids: BTreeSet<u32>,
    pub params: PermissionInstallParams,
}

/// Package-owned raw facts for one complete atomic `SessionSetWork` install.
///
/// Every leaf is an unpublished old/new Package generation generated while Package holds its
/// install working state.  Permission validates the shared identity before converting any leaf,
/// so it never combines sequential Package generations into a pretend atomic transaction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionPackageInstallRawBatchRequest {
    /// The single unpublished Package Settings generation for all leaves.
    pub package_generation: u64,
    /// The opaque Package transaction token shared by all leaves.
    pub package_transaction_token: u64,
    /// Exact real-package leaf order captured from the complete `SessionSetWork` before metadata
    /// projection. Permission rejects a prefix or reordered projection before preparing state.
    pub expected_package_names: Vec<String>,
    /// Every leaf in PackageInstaller transaction order.
    pub leaves: Vec<PermissionPackageInstallRawRequest>,
}

/// One Package-owned manifest/user projection participating in a current or surviving shared UID.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionPackageInstallRawUidMemberFacts {
    pub package_name: String,
    pub app_id: u32,
    pub shared_user_name: Option<String>,
    pub target_sdk_version: i32,
    pub instant_app: bool,
    /// Raw manifest requests only. Permission expands split compatibility internally.
    pub requested_permissions: Vec<String>,
}

/// Per-user authoritative Package inputs before Permission split/shared-UID policy expansion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionPackageInstallRawUserFacts {
    pub user_id: u32,
    /// Complete post-install members of the target appId/shared UID for this user.
    pub current_uid_packages: Vec<PermissionPackageInstallRawUidMemberFacts>,
    /// Complete post-install survivors under `previous_app_id`, excluding the moved package.
    pub previous_uid_survivor_packages: Vec<PermissionPackageInstallRawUidMemberFacts>,
    /// Complete post-commit Package identity projection used by runtime XML and packages.list.
    pub post_commit_package_identities: Vec<PermissionPackageIdentity>,
}

/// Permission-owned converter for Package's unpublished install generation.
///
/// This is a pure request builder: it neither invokes prepare/ack nor reads Package live state.
/// It is exposed only after Permission's Package-policy boot source is complete and reads the
/// concrete `PermissionPolicyInternal.isInitialized` edge independently of D05 storage policy.
#[derive(Clone)]
pub struct NativePermissionPackageInstallRequestBuilder {
    package: Arc<NativePermissionPackageAuthority>,
    permission_policy: Arc<PermissionPolicyInitializationBinding>,
}

impl NativePermissionPackageInstallRequestBuilder {
    fn new(
        package: Arc<NativePermissionPackageAuthority>,
        permission_policy: Arc<PermissionPolicyInitializationBinding>,
    ) -> Self {
        Self {
            package,
            permission_policy,
        }
    }

    /// Live PermissionPolicy initialization projection used by install reconciliation.
    pub fn permission_policy_initialization(
        &self,
        user_ids: &[u32],
    ) -> Result<BTreeMap<u32, bool>, String> {
        let mut states = BTreeMap::new();
        for user_id in user_ids {
            if states
                .insert(
                    *user_id,
                    self.permission_policy
                        .permission_policy_initialized(*user_id)?,
                )
                .is_some()
            {
                return Err(format!(
                    "PermissionPolicy readiness request repeats user {user_id}"
                ));
            }
        }
        Ok(states)
    }

    pub fn build_package_install_request(
        &self,
        raw_request: PermissionPackageInstallRawRequest,
    ) -> Result<PermissionPackageInstallRequest, String> {
        let user_ids = raw_request
            .users
            .iter()
            .map(|facts| facts.user_id)
            .collect::<Vec<_>>();
        let policy_initialization = self.permission_policy_initialization(&user_ids)?;
        self.package
            .build_package_install_request(raw_request, &policy_initialization)
    }

    /// Converts every raw leaf of one PackageInstaller session set without reading a live
    /// Package snapshot or publishing Permission state.
    pub fn build_package_install_batch_request(
        &self,
        raw_batch: PermissionPackageInstallRawBatchRequest,
    ) -> Result<PermissionPackageInstallBatchRequest, String> {
        validate_package_install_transaction_identity(
            raw_batch.package_generation,
            raw_batch.package_transaction_token,
        )
        .map_err(|error| error.to_string())?;
        if raw_batch.leaves.is_empty() {
            return Err("atomic Package install batch has no raw leaves".to_owned());
        }
        if raw_batch.expected_package_names.is_empty() {
            return Err(
                "atomic Package install batch omitted SessionSet package coverage".to_owned(),
            );
        }
        let mut user_ids = BTreeSet::new();
        for leaf in &raw_batch.leaves {
            if leaf.package_generation != raw_batch.package_generation
                || leaf.package_transaction_token != raw_batch.package_transaction_token
            {
                return Err(
                    "atomic Package install raw leaves must share one generation and transaction token"
                        .to_owned(),
                );
            }
            user_ids.extend(leaf.users.iter().map(|facts| facts.user_id));
        }
        let user_ids = user_ids.into_iter().collect::<Vec<_>>();
        let policy_initialization = self.permission_policy_initialization(&user_ids)?;
        let leaves = raw_batch
            .leaves
            .into_iter()
            .map(|leaf| {
                self.package
                    .build_package_install_request(leaf, &policy_initialization)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let actual_package_names = leaves
            .iter()
            .map(|leaf| leaf.package.package_name.clone())
            .collect::<Vec<_>>();
        if actual_package_names != raw_batch.expected_package_names {
            return Err(format!(
                "raw Permission leaves {actual_package_names:?} do not cover SessionSet packages {:?}",
                raw_batch.expected_package_names
            ));
        }
        Ok(PermissionPackageInstallBatchRequest {
            package_generation: raw_batch.package_generation,
            package_transaction_token: raw_batch.package_transaction_token,
            expected_package_names: raw_batch.expected_package_names,
            leaves,
        })
    }
}

impl NativePermissionPackageAuthority {
    pub fn new(
        package: Arc<PackageSnapshotAuthority>,
        system_config: Arc<SystemConfig>,
        retail_demo_owner: Arc<dyn PermissionRetailDemoOwnerAuthority>,
    ) -> Result<Self, String> {
        let mode = rustutils::system_properties::read(CONTROL_PRIVAPP_PERMISSIONS_PROPERTY)
            .map_err(|error| {
                format!("failed to read {CONTROL_PRIVAPP_PERMISSIONS_PROPERTY}: {error}")
            })?
            .unwrap_or_default();
        let privileged_allowlist_mode = if mode.eq_ignore_ascii_case("log") {
            PrivilegedPermissionAllowlistMode::Log
        } else if mode.eq_ignore_ascii_case("enforce") {
            PrivilegedPermissionAllowlistMode::Enforce
        } else {
            PrivilegedPermissionAllowlistMode::Disabled
        };
        let mut privileged_allowlist_source_packages =
            BTreeSet::from([PLATFORM_PACKAGE_NAME.to_owned()]);
        if system_config.features().has(FEATURE_AUTOMOTIVE, 0) {
            let car_service = rustutils::system_properties::read(CAR_SERVICE_PACKAGE_PROPERTY)
                .map_err(|error| {
                    format!("failed to read {CAR_SERVICE_PACKAGE_PROPERTY}: {error}")
                })?;
            if let Some(car_service) = car_service.filter(|value| !value.is_empty()) {
                privileged_allowlist_source_packages.insert(car_service);
            }
        }
        Ok(Self {
            package,
            system_config,
            retail_demo_owner,
            privileged_allowlist_mode,
            privileged_allowlist_source_packages,
            privileged_boot: Mutex::new(PrivilegedPermissionBootState {
                accepting_boot_violations: true,
                violations: BTreeSet::new(),
            }),
        })
    }

    fn boot_packages_in_scan_order(&self) -> Result<Vec<PermissionPackageSnapshot>, String> {
        let raw = self.package.permission_raw_snapshot(None, 0)?;
        let declarations = permission_declaration_policy_index(&raw, &self.system_config);
        raw.boot_packages_in_scan_order()
            .iter()
            .map(|package| self.convert_package(package, &raw, &declarations, true))
            .collect()
    }

    fn packages_in_state_order(&self) -> Result<Vec<PermissionPackageSnapshot>, String> {
        let raw = self.package.permission_raw_snapshot(None, 0)?;
        let declarations = permission_declaration_policy_index(&raw, &self.system_config);
        raw.packages_in_state_order()
            .map(|package| self.convert_package(package, &raw, &declarations, true))
            .collect()
    }

    fn convert_target_package(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<PermissionPackageSnapshot>, String> {
        let raw = self
            .package
            .permission_raw_snapshot(Some(package_name), user_id)?;
        let declarations = permission_declaration_policy_index(&raw, &self.system_config);
        raw.target_package()
            .map(|package| self.convert_package(package, &raw, &declarations, true))
            .transpose()
    }

    fn build_package_install_request(
        &self,
        raw_request: PermissionPackageInstallRawRequest,
        policy_initialization: &BTreeMap<u32, bool>,
    ) -> Result<PermissionPackageInstallRequest, String> {
        validate_package_install_transaction_identity(
            raw_request.package_generation,
            raw_request.package_transaction_token,
        )
        .map_err(|error| error.to_string())?;
        if lock_unpoisoned(&self.privileged_boot).accepting_boot_violations {
            return Err(
                "Permission install request source is not ready before Package-policy boot completion"
                    .to_owned(),
            );
        }
        let replacing = !matches!(raw_request.kind, PermissionInstallKind::NewInstall);
        if replacing != raw_request.previous_package_generation.is_some() {
            return Err(
                "new install must omit an old raw generation; replace/restore must supply one"
                    .to_owned(),
            );
        }
        let new_raw = &raw_request.new_package_generation;
        validate_permission_install_raw_generation(new_raw)?;
        let new_package_raw = new_raw.target_package().ok_or_else(|| {
            "unpublished Package generation omits its target package projection".to_owned()
        })?;
        if new_package_raw.user_id() != new_raw.target_user_id() {
            return Err(
                "unpublished Package target user disagrees with its raw generation".to_owned(),
            );
        }
        let declarations = permission_declaration_policy_index(new_raw, &self.system_config);
        let package = self.convert_package(new_package_raw, new_raw, &declarations, true)?;
        let request_legacy_external_storage = new_package_raw
            .request_legacy_external_storage()
            .unwrap_or(false);

        let (previous_package, previous_request_legacy_external_storage) =
            match &raw_request.previous_package_generation {
                Some(previous_raw) => {
                    validate_permission_install_raw_generation(previous_raw)?;
                    let previous_raw_package = previous_raw.target_package().ok_or_else(|| {
                        "old unpublished Package generation omits its target package projection"
                            .to_owned()
                    })?;
                    if previous_raw_package.user_id() != previous_raw.target_user_id() {
                        return Err(
                            "old Package target user disagrees with its raw generation".to_owned()
                        );
                    }
                    if previous_raw_package.package_name() != new_package_raw.package_name() {
                        return Err(format!(
                            "old/new unpublished Package names differ: {:?} vs {:?}",
                            previous_raw_package.package_name(),
                            new_package_raw.package_name()
                        ));
                    }
                    let previous_declarations =
                        permission_declaration_policy_index(previous_raw, &self.system_config);
                    (
                        Some(self.convert_package(
                            previous_raw_package,
                            previous_raw,
                            &previous_declarations,
                            false,
                        )?),
                        Some(
                            previous_raw_package
                                .request_legacy_external_storage()
                                .unwrap_or(false),
                        ),
                    )
                }
                None => (None, None),
            };
        let users = raw_request
            .users
            .iter()
            .map(|facts| {
                let permission_policy_initialized = policy_initialization
                    .get(&facts.user_id)
                    .copied()
                    .ok_or_else(|| {
                        format!(
                            "PermissionPolicy readiness omitted install user {}",
                            facts.user_id
                        )
                    })?;
                self.build_install_user_facts(
                    facts,
                    new_package_raw,
                    previous_package.as_ref(),
                    raw_request.previous_app_id,
                    permission_policy_initialized,
                    new_raw.target_user_id(),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;

        Ok(PermissionPackageInstallRequest {
            package_generation: raw_request.package_generation,
            package_transaction_token: raw_request.package_transaction_token,
            kind: raw_request.kind,
            previous_package,
            previous_app_id: raw_request.previous_app_id,
            users,
            install_user_ids: raw_request.install_user_ids,
            params: raw_request.params,
            request_legacy_external_storage,
            previous_request_legacy_external_storage,
            package,
        })
    }

    fn build_install_user_facts(
        &self,
        raw: &PermissionPackageInstallRawUserFacts,
        package: &RawPackagePermissionSnapshot,
        previous_package: Option<&PermissionPackageSnapshot>,
        previous_app_id: Option<u32>,
        permission_policy_initialized: bool,
        raw_target_user_id: u32,
    ) -> Result<PermissionInstallUserFacts, String> {
        let identities = raw
            .post_commit_package_identities
            .iter()
            .map(|identity| (identity.package_name().to_owned(), identity))
            .collect::<BTreeMap<_, _>>();
        if identities.len() != raw.post_commit_package_identities.len() {
            return Err(format!(
                "post-commit Package identities repeat a name for user {}",
                raw.user_id
            ));
        }
        let current_names = identities
            .values()
            .filter(|identity| identity.app_id() == package.app_id())
            .map(|identity| identity.package_name().to_owned())
            .collect::<BTreeSet<_>>();
        let current = validate_raw_uid_members(
            raw.user_id,
            "current",
            &raw.current_uid_packages,
            &identities,
            &current_names,
        )?;
        let target = current.get(package.package_name()).ok_or_else(|| {
            format!(
                "current appId facts omit target {:?} for user {}",
                package.package_name(),
                raw.user_id
            )
        })?;
        if target.app_id != package.app_id()
            || target.shared_user_name.as_deref() != package.shared_user_name()
            || target.target_sdk_version != package.target_sdk_version()
            || target.requested_permissions != package.requested_permissions()
            || raw.user_id == raw_target_user_id && target.instant_app != package.instant_app()
        {
            return Err(format!(
                "current target raw facts disagree with reconciled Package {:?} for user {}",
                package.package_name(),
                raw.user_id
            ));
        }

        let survivor_names = match previous_app_id {
            Some(app_id) => identities
                .values()
                .filter(|identity| identity.app_id() == app_id)
                .map(|identity| identity.package_name().to_owned())
                .collect::<BTreeSet<_>>(),
            None => BTreeSet::new(),
        };
        let survivors = validate_raw_uid_members(
            raw.user_id,
            "previous survivor",
            &raw.previous_uid_survivor_packages,
            &identities,
            &survivor_names,
        )?;
        if previous_app_id.is_none() && !survivors.is_empty() {
            return Err(format!(
                "previous UID survivors were supplied without previousAppId for user {}",
                raw.user_id
            ));
        }
        if let (Some(previous), Some(previous_app_id)) = (previous_package, previous_app_id) {
            if previous.app_id != previous_app_id {
                return Err(format!(
                    "previousAppId {previous_app_id} disagrees with old Package appId {}",
                    previous.app_id
                ));
            }
        }

        let mut uid_requested_permissions = BTreeSet::new();
        let mut uid_implicit_permissions = BTreeSet::new();
        let mut uid_target_sdk_version = i32::MAX;
        for member in current.values() {
            let (expanded, implicit) = self.expand_split_permissions(member)?;
            uid_requested_permissions.extend(expanded);
            uid_implicit_permissions.extend(implicit);
            uid_target_sdk_version = uid_target_sdk_version.min(member.target_sdk_version);
        }
        if uid_target_sdk_version == i32::MAX {
            return Err(format!(
                "empty current appId facts for user {}",
                raw.user_id
            ));
        }
        let mut previous_uid_survivor_requests = BTreeSet::new();
        for member in survivors.values() {
            previous_uid_survivor_requests.extend(self.expand_split_permissions(member)?.0);
        }
        Ok(PermissionInstallUserFacts {
            user_id: raw.user_id,
            instant_app: target.instant_app,
            permission_policy_initialized,
            uid_requested_permissions,
            uid_implicit_permissions,
            uid_target_sdk_version,
            previous_uid_survivor_requests,
            post_commit_package_identities: raw.post_commit_package_identities.clone(),
        })
    }

    fn expand_split_permissions(
        &self,
        member: &PermissionPackageInstallRawUidMemberFacts,
    ) -> Result<(BTreeSet<String>, BTreeSet<String>), String> {
        if member.target_sdk_version < 0 {
            return Err(format!(
                "Package {:?} has invalid target SDK {}",
                member.package_name, member.target_sdk_version
            ));
        }
        let explicit = member
            .requested_permissions
            .iter()
            .cloned()
            .collect::<BTreeSet<_>>();
        if explicit.len() != member.requested_permissions.len() {
            return Err(format!(
                "Package {:?} repeats a requested permission",
                member.package_name
            ));
        }
        let mut expanded = explicit.clone();
        let mut implicit = BTreeSet::new();
        for split in self.system_config.permissions().split_permissions() {
            if member.target_sdk_version < split.target_sdk()
                && expanded.contains(split.split_permission())
            {
                for permission in split.new_permissions() {
                    if expanded.insert(permission.clone()) && !explicit.contains(permission) {
                        implicit.insert(permission.clone());
                    }
                }
            }
        }
        Ok((expanded, implicit))
    }

    fn convert_package(
        &self,
        package: &RawPackagePermissionSnapshot,
        raw: &PackagePermissionRawSnapshot,
        declarations: &BTreeMap<String, PermissionDeclarationPolicy>,
        include_install_policy: bool,
    ) -> Result<PermissionPackageSnapshot, String> {
        let mut install_grant_facts = BTreeMap::new();
        if include_install_policy {
            for permission_name in package.requested_permissions() {
                let Some(declaration) = declarations.get(permission_name) else {
                    continue;
                };
                install_grant_facts.insert(
                    permission_name.clone(),
                    self.install_grant_facts(package, permission_name, declaration, raw)?,
                );
            }
        }
        Ok(permission_package_snapshot_from_raw(
            package,
            install_grant_facts,
        ))
    }

    fn install_grant_facts(
        &self,
        package: &RawPackagePermissionSnapshot,
        permission_name: &str,
        declaration: &PermissionDeclarationPolicy,
        raw: &PackagePermissionRawSnapshot,
    ) -> Result<PermissionInstallGrantFacts, String> {
        let target_signing = SigningDetailsRef::from_package(package)?;
        let source_signing = if declaration.source_package == PLATFORM_PACKAGE_NAME {
            Some(SigningDetailsRef::from_signing_facts(
                raw.platform_signing_facts(),
            )?)
        } else {
            raw.boot_packages_in_scan_order()
                .iter()
                .find(|candidate| candidate.package_name() == declaration.source_package)
                .map(SigningDetailsRef::from_package)
                .transpose()?
        };
        let platform_signing = SigningDetailsRef::from_signing_facts(raw.platform_signing_facts())?;
        let signature_or_capability_match = source_signing.as_ref().map_or(false, |source| {
            source.has_common_signer_with_capability(&target_signing, SIGNING_CAPABILITY_PERMISSION)
        }) || target_signing
            .has_ancestor_or_self(&platform_signing)
            || platform_signing.check_capability(&target_signing, SIGNING_CAPABILITY_PERMISSION);
        let known_signer_match =
            target_signing.has_ancestor_or_self_with_digest(&declaration.known_certs);
        let disabled = package.disabled_system_package();
        let known = raw.known_packages();
        let package_name = package.package_name();
        let retail_demo_identity =
            known_package_contains(known, PackageKnownPackage::RetailDemo, package_name)?;
        let retail_demo = if retail_demo_identity {
            self.retail_demo_owner
                .is_active_profile_or_device_owner(package.uid())?
        } else {
            false
        };
        let privileged_allowlisted =
            if declaration.protection_level & PROTECTION_FLAG_PRIVILEGED != 0 {
                self.check_privileged_permission_allowlist(
                    package,
                    permission_name,
                    &declaration.source_package,
                )?
            } else {
                true
            };
        let oem_allowlist = self.system_config.permission_allowlist();
        Ok(PermissionInstallGrantFacts {
            signature_or_capability_match,
            known_signer_match,
            privileged: package.privileged(),
            privileged_allowlisted,
            vendor: package.vendor_package(),
            preinstalled: package.system_package(),
            oem: package.oem_package(),
            oem_allowlist_state: oem_allowlist.oem_state(package_name, permission_name),
            updated_system_app: package.updated_system_app(),
            disabled_system_privileged: disabled.map_or(false, |facts| facts.privileged),
            disabled_system_oem: disabled.map_or(false, |facts| facts.oem_package),
            disabled_system_oem_allowlist_state: disabled
                .and_then(|_| oem_allowlist.oem_state(package_name, permission_name)),
            disabled_system_requested_permission: disabled.map_or(false, |facts| {
                facts
                    .requested_permissions
                    .iter()
                    .any(|requested| requested == permission_name)
            }),
            installer: known_package_contains(known, PackageKnownPackage::Installer, package_name)?
                || known_package_contains(
                    known,
                    PackageKnownPackage::PermissionController,
                    package_name,
                )?,
            verifier: known_package_contains(known, PackageKnownPackage::Verifier, package_name)?,
            setup_wizard: known_package_contains(
                known,
                PackageKnownPackage::SetupWizard,
                package_name,
            )?,
            system_text_classifier: known_package_contains(
                known,
                PackageKnownPackage::SystemTextClassifier,
                package_name,
            )?,
            configurator: known_package_contains(
                known,
                PackageKnownPackage::Configurator,
                package_name,
            )?,
            incident_report_approver: known_package_contains(
                known,
                PackageKnownPackage::IncidentReportApprover,
                package_name,
            )?,
            app_predictor: known_package_contains(
                known,
                PackageKnownPackage::AppPredictor,
                package_name,
            )?,
            module: package.active_apex().is_some(),
            companion: known_package_contains(known, PackageKnownPackage::Companion, package_name)?,
            retail_demo,
            recents: known_package_contains(known, PackageKnownPackage::Recents, package_name)?,
        })
    }

    fn check_privileged_permission_allowlist(
        &self,
        package: &RawPackagePermissionSnapshot,
        permission_name: &str,
        source_package: &str,
    ) -> Result<bool, String> {
        if self.privileged_allowlist_mode == PrivilegedPermissionAllowlistMode::Disabled
            || package.package_name() == PLATFORM_PACKAGE_NAME
            || !(package.system_package() && package.privileged())
            || !self
                .privileged_allowlist_source_packages
                .contains(source_package)
        {
            return Ok(true);
        }
        let allowlist = self.system_config.permission_allowlist();
        let explicit = if package.vendor_package() {
            allowlist.privileged_state(
                PrivilegedPermissionPartition::Vendor,
                package.package_name(),
                permission_name,
            )
        } else if package.product_package() {
            allowlist.privileged_state(
                PrivilegedPermissionPartition::Product,
                package.package_name(),
                permission_name,
            )
        } else if package.system_ext_package() {
            allowlist.privileged_state(
                PrivilegedPermissionPartition::SystemExt,
                package.package_name(),
                permission_name,
            )
        } else if let Some(apex) = package.active_apex() {
            allowlist
                .apex_privileged_state(apex.module_name(), package.package_name(), permission_name)
                .or_else(|| {
                    allowlist.privileged_state(
                        PrivilegedPermissionPartition::System,
                        package.package_name(),
                        permission_name,
                    )
                })
        } else {
            allowlist.privileged_state(
                PrivilegedPermissionPartition::System,
                package.package_name(),
                permission_name,
            )
        };
        if let Some(explicit) = explicit {
            return Ok(explicit);
        }
        if package.updated_system_app() {
            return Ok(true);
        }
        if package.active_apex().map_or(true, |apex| !apex.updated()) {
            let mut boot = lock_unpoisoned(&self.privileged_boot);
            if boot.accepting_boot_violations
                && self.privileged_allowlist_mode == PrivilegedPermissionAllowlistMode::Enforce
            {
                boot.violations
                    .insert(format!("{}: {}", package.package_name(), permission_name));
            }
        }
        Ok(self.privileged_allowlist_mode != PrivilegedPermissionAllowlistMode::Enforce)
    }

    fn finish_privileged_allowlist_boot(&self) -> Result<(), String> {
        let mut boot = lock_unpoisoned(&self.privileged_boot);
        if !boot.accepting_boot_violations {
            return Err("Permission privileged allowlist boot was already finalized".to_owned());
        }
        boot.accepting_boot_violations = false;
        if !boot.violations.is_empty() {
            return Err(format!(
                "Signature|privileged permissions not in privapp-permissions allowlist: {:?}",
                boot.violations
            ));
        }
        Ok(())
    }
}

fn permission_declaration_policy_index(
    raw: &PackagePermissionRawSnapshot,
    system_config: &SystemConfig,
) -> BTreeMap<String, PermissionDeclarationPolicy> {
    let mut declarations = BTreeMap::new();
    for permission in system_config.permissions().permissions() {
        declarations.insert(
            permission.name().to_owned(),
            PermissionDeclarationPolicy {
                source_package: PLATFORM_PACKAGE_NAME.to_owned(),
                protection_level: 2,
                known_certs: BTreeSet::new(),
            },
        );
    }
    for package in raw.boot_packages_in_scan_order() {
        for permission in package.permission_definitions() {
            let policy = PermissionDeclarationPolicy {
                source_package: package.package_name().to_owned(),
                protection_level: permission.protection_level,
                known_certs: permission.known_certs.iter().cloned().collect(),
            };
            match declarations.entry(permission.name.clone()) {
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(policy);
                }
                std::collections::btree_map::Entry::Occupied(mut entry)
                    if entry.get().source_package == package.package_name() =>
                {
                    // The platform manifest enriches the same `android` permission initially
                    // created from SystemConfig's GID entry. Package scan order owns any later
                    // same-owner replacement.
                    entry.insert(policy);
                }
                std::collections::btree_map::Entry::Occupied(_) => {
                    // Keep the first owner. Permission reconciliation rejects the later foreign
                    // declaration at the exact scan point; this index must not pre-authorize it.
                }
            }
        }
    }
    declarations
}

// Permission owns which definitions still exist during ordered boot removal. Scan metadata can
// enrich the same owner's known certificates, but cannot replace a retained owner/protection
// level or invent a definition for an unknown request. Missing source signing remains UNKNOWN
// in install_grant_facts; the real platform signing and protection-flag rules still apply.
fn permission_restore_policy_index(
    scanned: &BTreeMap<String, PermissionDeclarationPolicy>,
    definitions: &[PermissionDefinition],
) -> BTreeMap<String, PermissionDeclarationPolicy> {
    definitions.iter().map(|definition| {
        let known_certs = scanned.get(definition.name())
            .filter(|policy| policy.source_package == definition.package_name())
            .map(|policy| policy.known_certs.clone()).unwrap_or_default();
        (definition.name().to_owned(), PermissionDeclarationPolicy {
            source_package: definition.package_name().to_owned(),
            protection_level: definition.protection_level(),
            known_certs,
        })
    }).collect()
}

fn validate_permission_install_raw_generation(
    raw: &PackagePermissionRawSnapshot,
) -> Result<(), String> {
    let target = raw.target_package().ok_or_else(|| {
        "Permission install raw generation is missing its target package".to_owned()
    })?;
    SigningDetailsRef::from_signing_facts(raw.platform_signing_facts())?;
    let mut package_names = BTreeSet::new();
    let mut target_in_generation = false;
    for package in raw.boot_packages_in_scan_order() {
        if !package_names.insert(package.package_name()) {
            return Err(format!(
                "Permission install raw generation repeats Package {:?}",
                package.package_name()
            ));
        }
        SigningDetailsRef::from_package(package)?;
        if package.active_apex() != raw.active_apex_provenance().get(package.package_name()) {
            return Err(format!(
                "Permission install raw generation has inconsistent APEX provenance for {:?}",
                package.package_name()
            ));
        }
        if package.package_name() == target.package_name() {
            target_in_generation = true;
        }
    }
    if !package_names.contains(PLATFORM_PACKAGE_NAME) {
        return Err(
            "Permission install raw generation omits the platform package from final scan order"
                .to_owned(),
        );
    }
    if !target_in_generation {
        return Err(format!(
            "Permission install raw generation omits target {:?} from final scan order",
            target.package_name()
        ));
    }
    SigningDetailsRef::from_package(target)?;
    for known_package in [
        PackageKnownPackage::System,
        PackageKnownPackage::Installer,
        PackageKnownPackage::PermissionController,
        PackageKnownPackage::Verifier,
        PackageKnownPackage::SetupWizard,
        PackageKnownPackage::SystemTextClassifier,
        PackageKnownPackage::Configurator,
        PackageKnownPackage::IncidentReportApprover,
        PackageKnownPackage::AppPredictor,
        PackageKnownPackage::Companion,
        PackageKnownPackage::RetailDemo,
        PackageKnownPackage::Recents,
    ] {
        raw.known_packages().names(known_package)?;
    }
    Ok(())
}

fn validate_raw_uid_members<'a>(
    user_id: u32,
    label: &str,
    members: &'a [PermissionPackageInstallRawUidMemberFacts],
    identities: &BTreeMap<String, &PermissionPackageIdentity>,
    expected_names: &BTreeSet<String>,
) -> Result<BTreeMap<String, &'a PermissionPackageInstallRawUidMemberFacts>, String> {
    let mut indexed = BTreeMap::new();
    for member in members {
        if member.package_name.is_empty()
            || indexed
                .insert(member.package_name.clone(), member)
                .is_some()
        {
            return Err(format!(
                "{label} UID facts contain an empty or duplicate Package for user {user_id}"
            ));
        }
        let identity = identities.get(&member.package_name).ok_or_else(|| {
            format!(
                "{label} UID member {:?} is absent from post-commit identities for user {user_id}",
                member.package_name
            )
        })?;
        if member.app_id != identity.app_id()
            || member.shared_user_name.as_deref() != identity.shared_user_name()
        {
            return Err(format!(
                "{label} UID member {:?} disagrees with its appId/shared-UID identity for user {user_id}",
                member.package_name
            ));
        }
    }
    if indexed.keys().cloned().collect::<BTreeSet<_>>() != *expected_names {
        return Err(format!(
            "{label} UID facts are incomplete for user {user_id}: expected {expected_names:?}"
        ));
    }
    Ok(indexed)
}

#[cfg(test)]
mod package_install_raw_tests {
    use super::*;

    #[test]
    fn boot_restore_uses_registry_definitions_until_their_source_is_removed() {
        let mut store = PermissionStore::default();
        let mut pending = PermissionDefinition::new("permission.PENDING", "removed.owner",
            PermissionType::Normal, 2, 0, 1_001);
        pending.mark_unreconciled();
        store.registry_mut().add_permission(pending);
        store.registry_mut().add_permission(PermissionDefinition::new("permission.EARLIER", "earlier.owner",
            PermissionType::Normal, 2, 0, 10_000));
        store.registry_mut().add_permission(PermissionDefinition::new("permission.LIVE", "live.owner",
            PermissionType::Normal, 0x12, 0, 10_001));
        let scanned = BTreeMap::from([
            ("permission.LIVE".to_owned(), PermissionDeclarationPolicy {
                source_package: "live.owner".to_owned(), protection_level: 0,
                known_certs: BTreeSet::from(["real-known-certificate".to_owned()]),
            }),
            ("permission.UNKNOWN".to_owned(), PermissionDeclarationPolicy {
                source_package: "not-reconciled.owner".to_owned(), protection_level: 2,
                known_certs: BTreeSet::new(),
            }),
        ]);
        let definitions = store.registry().permissions().cloned().collect::<Vec<_>>();
        let policies = permission_restore_policy_index(&scanned, &definitions);
        let retained = &policies["permission.PENDING"];
        assert_eq!(retained.source_package, "removed.owner");
        assert_eq!(retained.protection_level, 2);
        assert!(retained.known_certs.is_empty());
        assert_eq!(policies["permission.LIVE"].protection_level, 0x12);
        assert_eq!(policies["permission.LIVE"].known_certs,
            BTreeSet::from(["real-known-certificate".to_owned()]));
        assert!(!policies.contains_key("permission.UNKNOWN"));

        // Removing an earlier, different owner must not erase the pending source's facts.
        // Only that source's own ordered callback removes its definition from the next view.
        store.registry_mut().remove_permission("permission.EARLIER");
        let definitions = store.registry().permissions().cloned().collect::<Vec<_>>();
        assert!(permission_restore_policy_index(&scanned, &definitions)
            .contains_key("permission.PENDING"));
        store.registry_mut().remove_permission("permission.PENDING");
        let definitions = store.registry().permissions().cloned().collect::<Vec<_>>();
        let after_removal = permission_restore_policy_index(&scanned, &definitions);
        assert!(!after_removal.contains_key("permission.PENDING"));
        assert!(after_removal.contains_key("permission.LIVE"));

        let foreign = BTreeMap::from([("permission.LIVE".to_owned(), PermissionDeclarationPolicy {
            source_package: "foreign.owner".to_owned(), protection_level: 0,
            known_certs: BTreeSet::from(["foreign-certificate".to_owned()]),
        })]);
        let unchanged = permission_restore_policy_index(&foreign, &definitions);
        assert_eq!(unchanged["permission.LIVE"].source_package, "live.owner");
        assert_eq!(unchanged["permission.LIVE"].protection_level, 0x12);
        assert!(unchanged["permission.LIVE"].known_certs.is_empty());
    }

    #[test]
    fn incomplete_shared_uid_member_projection_fails_closed() {
        let target = PermissionPackageIdentity::shared("target", 10_123, "shared").unwrap();
        let peer = PermissionPackageIdentity::shared("peer", 10_123, "shared").unwrap();
        let identities = BTreeMap::from([
            (target.package_name().to_owned(), &target),
            (peer.package_name().to_owned(), &peer),
        ]);
        let members = vec![PermissionPackageInstallRawUidMemberFacts {
            package_name: "target".to_owned(),
            app_id: 10_123,
            shared_user_name: Some("shared".to_owned()),
            target_sdk_version: 34,
            instant_app: false,
            requested_permissions: vec!["permission.ONE".to_owned()],
        }];
        assert!(validate_raw_uid_members(
            0,
            "current",
            &members,
            &identities,
            &BTreeSet::from(["target".to_owned(), "peer".to_owned()]),
        )
        .is_err());
    }
}

fn permission_package_snapshot_from_raw(
    package: &RawPackagePermissionSnapshot,
    install_grant_facts: BTreeMap<String, PermissionInstallGrantFacts>,
) -> PermissionPackageSnapshot {
    let permissions = package
        .permission_definitions()
        .iter()
        .map(|permission| {
            PermissionDefinition::new(
                permission.name.clone(),
                package.package_name(),
                PermissionType::Manifest,
                permission.protection_level,
                permission.flags,
                package.app_id(),
            )
            .with_group(permission.group.clone())
            .with_background_permission(permission.background_permission.clone())
        })
        .collect();
    let permission_trees = package
        .permission_trees()
        .iter()
        .map(|permission| {
            PermissionDefinition::new(
                permission.name.clone(),
                package.package_name(),
                PermissionType::Manifest,
                permission.protection_level,
                permission.flags,
                package.app_id(),
            )
            .with_group(permission.group.clone())
        })
        .collect();
    let permission_groups = package
        .permission_groups()
        .iter()
        .map(|name| PermissionGroupDefinition::new(name, package.package_name()))
        .collect();
    PermissionPackageSnapshot {
        package_name: package.package_name().to_owned(),
        app_id: package.app_id(),
        target_sdk_version: package.target_sdk_version(),
        instant_app: package.instant_app(),
        system_package: package.system_package(),
        permission_controller: package.permission_controller(),
        shared_user_name: package.shared_user_name().map(str::to_owned),
        installer_uid: package.installer_uid(),
        auto_revoke_policy: package.auto_revoke_policy(),
        install_grant_facts,
        requested_permissions: package.requested_permissions().to_vec(),
        permissions,
        permission_groups,
        permission_trees,
    }
}

fn known_package_contains(
    known: &PackageKnownPackagesRaw,
    kind: PackageKnownPackage,
    package_name: &str,
) -> Result<bool, String> {
    Ok(known
        .names(kind)?
        .iter()
        .any(|candidate| candidate == package_name))
}

#[derive(Clone, Copy)]
struct SigningDetailsRef<'a> {
    current: &'a [std::sync::Arc<Vec<u8>>],
    past: &'a [std::sync::Arc<Vec<u8>>],
    past_flags: &'a [u32],
}

impl<'a> SigningDetailsRef<'a> {
    fn from_package(package: &'a RawPackagePermissionSnapshot) -> Result<Self, String> {
        Self::new(
            package.package_name(),
            package.current_signing_certificates(),
            package.past_signing_certificates(),
            package.past_signing_certificate_flags(),
        )
    }

    fn from_signing_facts(facts: &'a PackageSigningFacts) -> Result<Self, String> {
        Self::new(
            PLATFORM_PACKAGE_NAME,
            facts.current_signing_certificates(),
            facts.past_signing_certificates(),
            facts.past_signing_certificate_flags(),
        )
    }

    fn new(
        owner: &str,
        current: &'a [std::sync::Arc<Vec<u8>>],
        past: &'a [std::sync::Arc<Vec<u8>>],
        past_flags: &'a [u32],
    ) -> Result<Self, String> {
        if past.len() != past_flags.len() {
            return Err(format!(
                "Package signing lineage for {owner:?} has {} certificates but {} capability entries",
                past.len(),
                past_flags.len()
            ));
        }
        if !past.is_empty()
            && (current.len() != 1 || past.last().map(|certificate| certificate.as_slice()) != Some(current[0].as_slice()))
        {
            return Err(format!(
                "Package signing lineage for {owner:?} does not end at its sole current signer"
            ));
        }
        Ok(Self {
            current,
            past,
            past_flags,
        })
    }

    fn signatures_match_exactly(&self, other: &Self) -> bool {
        !self.current.is_empty()
            && self.current.len() == other.current.len()
            && self
                .current
                .iter()
                .all(|signer| other.current.contains(signer))
            && other
                .current
                .iter()
                .all(|signer| self.current.contains(signer))
    }

    fn has_certificate(&self, certificate: &[u8], capability: Option<u32>) -> bool {
        if !self.past.is_empty() {
            for (index, signer) in self.past[..self.past.len() - 1].iter().enumerate() {
                if signer.as_slice() == certificate
                    && capability.map_or(true, |required| {
                        self.past_flags[index] & required == required
                    })
                {
                    return true;
                }
            }
        }
        self.current.len() == 1 && self.current[0].as_slice() == certificate
    }

    fn has_ancestor_or_self(&self, old: &Self) -> bool {
        if self.current.is_empty() || old.current.is_empty() {
            return false;
        }
        if old.current.len() > 1 {
            self.signatures_match_exactly(old)
        } else {
            self.has_certificate(&old.current[0], None)
        }
    }

    fn has_common_signer_with_capability(&self, other: &Self, capability: u32) -> bool {
        if self.current.is_empty() || other.current.is_empty() {
            return false;
        }
        if self.current.len() > 1 || other.current.len() > 1 {
            return self.signatures_match_exactly(other);
        }
        let other_signers = if other.past.is_empty() {
            other.current
        } else {
            other.past
        };
        if other_signers.contains(&self.current[0]) {
            return true;
        }
        self.past[..self.past.len().saturating_sub(1)]
            .iter()
            .enumerate()
            .any(|(index, signer)| {
                other_signers.contains(signer) && self.past_flags[index] & capability == capability
            })
    }

    fn check_capability(&self, old: &Self, capability: u32) -> bool {
        if self.current.is_empty() || old.current.is_empty() {
            return false;
        }
        if old.current.len() > 1 {
            self.signatures_match_exactly(old)
        } else {
            self.has_certificate(&old.current[0], Some(capability))
        }
    }

    fn has_ancestor_or_self_with_digest(&self, trusted: &BTreeSet<String>) -> bool {
        if self.current.is_empty() || trusted.is_empty() {
            return false;
        }
        if self.current.len() > 1 {
            return trusted.len() >= self.current.len()
                && self
                    .current
                    .iter()
                    .all(|certificate| trusted.contains(&certificate_sha256(certificate)));
        }
        if trusted.contains(&certificate_sha256(&self.current[0])) {
            return true;
        }
        self.past[..self.past.len().saturating_sub(1)]
            .iter()
            .any(|certificate| trusted.contains(&certificate_sha256(certificate)))
    }
}

fn certificate_sha256(certificate: &[u8]) -> String {
    let digest = sha256(certificate);
    let mut encoded = String::with_capacity(digest.len() * 2);
    for byte in digest {
        // Writing to a String cannot fail.
        let _ = write!(encoded, "{byte:02X}");
    }
    encoded
}

/// Exact Package-owned facts consumed by `PermissionManagerServiceImpl` and
/// `PermissionCheckerService`.
///
/// Raw reads execute inside `PackageSnapshotAuthority`; Permission-local conversion is performed
/// by [`NativePermissionPackageAuthority`] without caching a Package snapshot or moving a grant
/// decision into Package.
pub trait PermissionPackageAuthority: Send + Sync + 'static {
    /// Settings-backed appId/instant facts for the Permission UID granted-set query.
    fn permission_grant_query_facts(&self, package_name: &str, user_id: u32)
        -> Result<Option<(u32, bool)>, String>;
    /// `PackageManagerInternal` package projection for Permission API calls.
    fn permission_package_snapshot(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<PermissionPackageSnapshot>, String>;

    /// `PackageManagerInternal` UID-to-package projection for Permission API calls.
    fn permission_package_snapshot_for_uid(
        &self,
        uid: u32,
    ) -> Result<Option<PermissionPackageSnapshot>, String>;

    /// All current packages in an appId/shared-UID for one Android user.
    fn permission_packages_for_app_id(
        &self,
        app_id: u32,
        user_id: u32,
    ) -> Result<Vec<PermissionPackageSnapshot>, String>;

    /// Installed packages for runtime-permission restore/backup in one Android user.
    fn permission_installed_packages(
        &self,
        user_id: u32,
    ) -> Result<Vec<PermissionPackageSnapshot>, String>;

    /// `AppsFilter` result for the original Package caller and target user.
    fn permission_filter_app_access(
        &self,
        package_name: &str,
        calling_uid: u32,
        user_id: u32,
    ) -> Result<bool, String>;

    /// PermissionChecker's package-name lookup for an attribution UID.
    fn permission_checker_package_name_for_uid(&self, uid: u32) -> Result<Option<String>, String>;

    /// PermissionChecker/legacy package UID lookup with the corresponding Package visibility
    /// and installation semantics.
    fn permission_package_uid(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<u32>, String>;

    /// Whether this installed UID is an instant application for PermissionChecker.
    fn permission_checker_instant_app_for_uid(&self, uid: u32) -> Result<bool, String>;

    /// LegacyPermissionManager's package manifest target SDK lookup.
    fn permission_package_target_sdk(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<i32>, String>;

    /// Package's scan sequence for registering boot declarations, not the later
    /// PackageManagerInternal.forEachPackage traversal used by updateAllPermissions.
    fn permission_boot_packages_in_scan_order(
        &self,
    ) -> Result<Vec<PermissionPackageSnapshot>, String>;

    /// Package-resolved appId of the installed PermissionController package.
    fn permission_controller_app_id(&self) -> Result<u32, String>;
}

impl PermissionPackageAuthority for NativePermissionPackageAuthority {
    fn permission_grant_query_facts(&self, package_name: &str, user_id: u32)
        -> Result<Option<(u32, bool)>, String>
    {
        self.package.permission_grant_query_facts(package_name, user_id)
    }
    fn permission_package_snapshot(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<PermissionPackageSnapshot>, String> {
        self.convert_target_package(package_name, user_id)
    }

    fn permission_package_snapshot_for_uid(
        &self,
        uid: u32,
    ) -> Result<Option<PermissionPackageSnapshot>, String> {
        Ok(self
            .package
            .permission_package_snapshot_for_uid(uid)?
            .as_ref()
            .map(|package| permission_package_snapshot_from_raw(package, BTreeMap::new())))
    }

    fn permission_packages_for_app_id(
        &self,
        app_id: u32,
        user_id: u32,
    ) -> Result<Vec<PermissionPackageSnapshot>, String> {
        Ok(self
            .package
            .permission_packages_for_app_id(app_id, user_id)?
            .iter()
            .map(|package| permission_package_snapshot_from_raw(package, BTreeMap::new()))
            .collect())
    }

    fn permission_installed_packages(
        &self,
        user_id: u32,
    ) -> Result<Vec<PermissionPackageSnapshot>, String> {
        Ok(self
            .package
            .permission_installed_packages(user_id)?
            .iter()
            .map(|package| permission_package_snapshot_from_raw(package, BTreeMap::new()))
            .collect())
    }

    fn permission_filter_app_access(
        &self,
        package_name: &str,
        calling_uid: u32,
        user_id: u32,
    ) -> Result<bool, String> {
        self.package
            .permission_filter_app_access(package_name, calling_uid, user_id)
    }

    fn permission_checker_package_name_for_uid(&self, uid: u32) -> Result<Option<String>, String> {
        self.package.permission_checker_package_name_for_uid(uid)
    }

    fn permission_package_uid(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<u32>, String> {
        self.package.permission_package_uid(package_name, user_id)
    }

    fn permission_checker_instant_app_for_uid(&self, uid: u32) -> Result<bool, String> {
        self.package.permission_checker_instant_app_for_uid(uid)
    }

    fn permission_package_target_sdk(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<i32>, String> {
        self.package
            .permission_package_target_sdk(package_name, user_id)
    }

    fn permission_boot_packages_in_scan_order(
        &self,
    ) -> Result<Vec<PermissionPackageSnapshot>, String> {
        self.boot_packages_in_scan_order()
    }

    fn permission_controller_app_id(&self) -> Result<u32, String> {
        self.package.permission_controller_app_id()
    }
}

/// Exact AMS/Voice hotword-isolated UID override consumed by PermissionChecker.
///
/// This is deliberately separate from Package facts: the mapping/permission decision remains
/// owned by the AMS/Voice authority which tracks the active hotword isolated UID.
pub trait PermissionHotwordPermissionAuthority: Send + Sync + 'static {
    fn hotword_isolated_uid_has_permission(
        &self,
        uid: u32,
        permission_name: &str,
    ) -> Result<bool, String>;
}

/// Permission's process-local view of the optional VoiceInteraction local service.
///
/// API 34 treats a missing `VoiceInteractionManagerInternal` or a missing active hotword
/// identity as no override.  The binding therefore returns `false` until the real Voice owner is
/// installed, then forwards every query live.  It owns no identity state or fallback cache.
pub struct NativePermissionHotwordBinding {
    owner: Mutex<Option<Arc<dyn PermissionHotwordPermissionAuthority>>>,
}

impl NativePermissionHotwordBinding {
    /// Creates the exact pre-VoiceInteraction `LocalServices.getService(...) == null` state.
    pub fn new_unbound() -> Arc<Self> {
        Arc::new(Self {
            owner: Mutex::new(None),
        })
    }

    /// Installs the real VoiceInteraction local-service projection exactly once.
    pub fn attach_owner(
        &self,
        owner: Arc<dyn PermissionHotwordPermissionAuthority>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.owner);
        if slot.is_some() {
            return Err("Permission VoiceInteraction owner is already attached".to_owned());
        }
        *slot = Some(owner);
        Ok(())
    }
}

impl PermissionHotwordPermissionAuthority for NativePermissionHotwordBinding {
    fn hotword_isolated_uid_has_permission(
        &self,
        uid: u32,
        permission_name: &str,
    ) -> Result<bool, String> {
        let owner = lock_unpoisoned(&self.owner).clone();
        match owner {
            Some(owner) => owner.hotword_isolated_uid_has_permission(uid, permission_name),
            None => Ok(false),
        }
    }
}

/// The one missing User boot enumeration.  `UserSnapshotAuthority::live_user_ids` is not an
/// acceptable substitute because Permission's API-34 boot work includes pre-created users.
pub trait PermissionUserBootAuthority: Send + Sync + 'static {
    fn permission_user_ids_including_pre_created(&self) -> Result<Vec<u32>, String>;
}

impl PermissionUserBootAuthority for UserSnapshotAuthority {
    fn permission_user_ids_including_pre_created(&self) -> Result<Vec<u32>, String> {
        self.user_ids_including_pre_created()
    }
}

/// Package adapters mechanically forwarding Permission's narrow reads to the one Package owner.
#[derive(Clone)]
pub struct NativePermissionPackageAdapters {
    package: Arc<NativePermissionPackageAuthority>,
    hotword: Arc<dyn PermissionHotwordPermissionAuthority>,
    policy_initialization: Arc<PermissionPolicyInitializationBinding>,
}

impl NativePermissionPackageAdapters {
    fn new(
        package: Arc<NativePermissionPackageAuthority>,
        hotword: Arc<dyn PermissionHotwordPermissionAuthority>,
        policy_initialization: Arc<PermissionPolicyInitializationBinding>,
    ) -> Self {
        Self { package, hotword, policy_initialization }
    }

    fn boot_packages_in_scan_order(&self) -> Result<Vec<PermissionPackageSnapshot>, String> {
        self.package.permission_boot_packages_in_scan_order()
    }

    fn packages_in_state_order(&self) -> Result<Vec<PermissionPackageSnapshot>, String> {
        self.package.packages_in_state_order()
    }

    fn permission_controller_app_id(&self) -> Result<u32, String> {
        self.package.permission_controller_app_id()
    }

    fn finish_privileged_allowlist_boot(&self) -> Result<(), String> {
        self.package.finish_privileged_allowlist_boot()
    }
}

impl PermissionPackageSource for NativePermissionPackageAdapters {
    fn grant_query_facts(&self, package_name: &str, user_id: u32)
        -> Result<Option<(u32, bool)>, String>
    {
        self.package.permission_grant_query_facts(package_name, user_id)
    }
    fn permission_policy_package_app_id(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<u32>, String> {
        self.package.package.permission_policy_package_app_id(package_name, user_id)
    }

    fn package_snapshot(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<PermissionPackageSnapshot>, String> {
        self.package
            .permission_package_snapshot(package_name, user_id)
    }

    fn package_snapshot_for_uid(
        &self,
        uid: u32,
    ) -> Result<Option<PermissionPackageSnapshot>, String> {
        self.package.permission_package_snapshot_for_uid(uid)
    }

    fn packages_for_app_id(
        &self,
        app_id: u32,
        user_id: u32,
    ) -> Result<Vec<PermissionPackageSnapshot>, String> {
        self.package.permission_packages_for_app_id(app_id, user_id)
    }

    fn installed_packages(&self, user_id: u32) -> Result<Vec<PermissionPackageSnapshot>, String> {
        self.package.permission_installed_packages(user_id)
    }

    fn installed_packages_in_scan_order(&self) -> Result<Vec<PermissionPackageSnapshot>, String> {
        self.package.permission_boot_packages_in_scan_order()
    }

    fn permission_update_packages(&self) -> Result<Vec<PermissionPackageSnapshot>, String> {
        self.packages_in_state_order()
    }

    fn permission_restore_facts(&self, package_name: &str, users: &[u32],
        definitions: &[PermissionDefinition])
        -> Result<Option<PermissionRestorePackageFacts>, String> {
        let raw = self.package.package.permission_raw_snapshot(None, 0)?;
        let Some(selected) = raw.packages_in_state_order()
            .find(|package| package.package_name() == package_name) else { return Ok(None); };
        let declarations = permission_restore_policy_index(
            &permission_declaration_policy_index(&raw, &self.package.system_config), definitions);
        let package = self.package.convert_package(selected, &raw, &declarations, true)?;
        let mut requested = BTreeSet::new();
        let mut implicit = BTreeSet::new();
        let mut target_sdk = selected.target_sdk_version();
        for member in raw.packages_in_state_order().filter(|member| {
            match selected.shared_user_name() {
                Some(shared) => member.shared_user_name() == Some(shared),
                None => member.package_name() == package_name,
            }
        }) {
            requested.extend(member.requested_permissions().iter().cloned());
            implicit.extend(member.implicit_permissions().iter().cloned());
            target_sdk = target_sdk.min(member.target_sdk_version());
        }
        let policy = lock_unpoisoned(&self.policy_initialization.policy).clone();
        let mut policy_initialized = BTreeMap::new();
        for user in users {
            policy_initialized.insert(*user, match &policy {
                Some(policy) => policy.permission_policy_initialized(*user)?,
                None => false, // Original LocalServices PermissionPolicyInternal == null.
            });
        }
        Ok(Some(PermissionRestorePackageFacts { package,
            uid_requested_permissions: requested, uid_implicit_permissions: implicit,
            uid_target_sdk_version: target_sdk, permission_policy_initialized: policy_initialized,
            package_implicit_permissions: selected.implicit_permissions().iter().cloned().collect(),
            leanback: self.package.system_config.features().has("android.software.leanback", 0) }))
    }

    fn filter_app_access(
        &self,
        package_name: &str,
        calling_uid: u32,
        user_id: u32,
    ) -> Result<bool, String> {
        self.package
            .permission_filter_app_access(package_name, calling_uid, user_id)
    }

}

impl PermissionCheckerPackageSource for NativePermissionPackageAdapters {
    fn package_name_for_uid(&self, uid: u32) -> Result<Option<String>, String> {
        self.package.permission_checker_package_name_for_uid(uid)
    }

    fn package_uid(&self, package_name: &str, user_id: u32) -> Result<Option<u32>, String> {
        self.package.permission_package_uid(package_name, user_id)
    }

    fn instant_app_for_uid(&self, uid: u32) -> Result<bool, String> {
        self.package.permission_checker_instant_app_for_uid(uid)
    }

    fn hotword_isolated_uid_has_permission(
        &self,
        uid: u32,
        permission_name: &str,
    ) -> Result<bool, String> {
        self.hotword
            .hotword_isolated_uid_has_permission(uid, permission_name)
    }
}

/// User adapter combining the live User snapshot with its exact boot enumeration.
#[derive(Clone)]
pub struct NativePermissionUserAdapter {
    snapshot: Arc<UserSnapshotAuthority>,
    boot: Arc<dyn PermissionUserBootAuthority>,
}

impl NativePermissionUserAdapter {
    pub fn new(
        snapshot: Arc<UserSnapshotAuthority>,
        boot: Arc<dyn PermissionUserBootAuthority>,
    ) -> Self {
        Self { snapshot, boot }
    }
}

impl PermissionUserSource for NativePermissionUserAdapter {
    fn user_exists(&self, user_id: u32) -> Result<bool, String> {
        self.snapshot.exists(user_id)
    }

    fn user_ids(&self) -> Result<Vec<u32>, String> {
        self.snapshot.get_user_ids()
    }

    fn user_ids_including_pre_created(&self) -> Result<Vec<u32>, String> {
        self.boot.permission_user_ids_including_pre_created()
    }

    fn has_restriction(&self, user_id: u32, restriction: &str) -> Result<bool, String> {
        self.snapshot.has_user_restriction(user_id, restriction)
    }
}

/// Permission uses AMS's actual component-permission authority for Binder caller authorization.
impl PermissionCallerAuthorizer for ActivityManagerPermissionAuthority {
    fn uid_has_permission(&self, uid: u32, permission_name: &str) -> Result<bool, String> {
        let uid = i32::try_from(uid)
            .map_err(|_| format!("Android UID {uid} exceeds the signed Binder range"))?;
        self.check_permission(Some(permission_name), -1, uid)
    }
}

/// AppOps-owned legacy note operation needed by `LegacyPermissionManagerService`.
///
/// The production AppOps owner must implement this beside its existing
/// `NativeAppOpsPermissionAdapter`; Permission does not convert it into a Binder fallback or a
/// local mode table.
pub trait PermissionLegacyAppOps: Send + Sync + 'static {
    fn note_op(
        &self,
        op_name: &str,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        message: Option<&str>,
    ) -> Result<i32, String>;
}

/// The complete, owner-specific AppOps capability required by Permission after AppOps exists.
pub trait PermissionAppOpsCapability:
    PermissionCheckerAppOps + PermissionAutoRevokeAppOps + PermissionLegacyAppOps
{
}

impl<T> PermissionAppOpsCapability for T where
    T: PermissionCheckerAppOps + PermissionAutoRevokeAppOps + PermissionLegacyAppOps
{
}

/// Exactly-once pre-publication edge resolving the real Permission <-> AppOps construction loop.
///
/// It is not a permanent proxy: its only use before binding is wiring the unpublished Permission
/// endpoints into AppOps composition.  Calls before binding fail closed, and
/// [`NativePermissionSystemServerComposition::published_binders`] rejects publication until it
/// has been supplied exactly once by the completed AppOps owner.
pub struct PermissionAppOpsBinding {
    authority: Mutex<Option<Arc<dyn PermissionAppOpsCapability>>>,
}

/// Exact `PermissionPolicyInternal` initialization edge into PermissionManager.
///
/// It intentionally has no Storage authority. `isInitialized` and the initialized callback are
/// owned by the real PermissionPolicy service, and therefore remain available independently of
/// D05's later StorageManager attachment.
struct PermissionPolicyInitializationBinding {
    policy: Mutex<Option<Arc<NativePermissionPolicyService>>>,
}

impl PermissionPolicyInitializationBinding {
    fn new_unbound() -> Self {
        Self {
            policy: Mutex::new(None),
        }
    }

    fn bind_once(&self, policy: Arc<NativePermissionPolicyService>) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.policy);
        if slot.is_some() {
            return Err("PermissionPolicy initialization authority is already attached".to_owned());
        }
        *slot = Some(policy);
        Ok(())
    }

    fn policy(&self) -> Result<Arc<NativePermissionPolicyService>, String> {
        lock_unpoisoned(&self.policy)
            .clone()
            .ok_or_else(|| "PermissionPolicy initialization authority is not attached".to_owned())
    }

    fn ensure_bound(&self) -> Result<(), String> {
        self.policy().map(|_| ())
    }
}

impl PermissionPolicyInitialization for PermissionPolicyInitializationBinding {
    fn permission_policy_initialized(&self, user_id: u32) -> Result<bool, String> {
        self.policy()?.permission_policy_initialized(user_id)
    }

    fn set_on_initialized_callback(
        &self,
        callback: Arc<dyn PermissionPolicyInitializedCallback>,
    ) -> Result<(), String> {
        self.policy()?.set_on_initialized_callback(callback)
    }
}

/// Dynamic soft-restriction edge used only by Permission grant/reset paths.
///
/// The attached object is the same concrete PermissionPolicy owner, but this interface exposes
/// only D05-dependent grant evaluation. A missing Storage authority therefore fails at the
/// specific soft-restriction operation instead of satisfying the unrelated system-ready
/// initialized-callback edge.
struct PermissionSoftRestrictedPolicyBinding {
    policy: Mutex<Option<Arc<NativePermissionPolicyService>>>,
}

impl PermissionSoftRestrictedPolicyBinding {
    fn new_unbound() -> Self {
        Self {
            policy: Mutex::new(None),
        }
    }

    fn bind_once(&self, policy: Arc<NativePermissionPolicyService>) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.policy);
        if slot.is_some() {
            return Err("Permission soft-restricted policy is already attached".to_owned());
        }
        *slot = Some(policy);
        Ok(())
    }
}

impl PermissionSoftRestrictedPolicy for PermissionSoftRestrictedPolicyBinding {
    fn may_grant_permission(
        &self,
        package_name: &str,
        app_id: u32,
        user_id: u32,
        permission_name: &str,
    ) -> Result<bool, String> {
        lock_unpoisoned(&self.policy)
            .clone()
            .ok_or_else(|| "PermissionPolicy soft-restricted policy is not attached".to_owned())?
            .may_grant_permission(package_name, app_id, user_id, permission_name)
    }
}

impl PermissionAppOpsBinding {
    fn new_unbound() -> Self {
        Self {
            authority: Mutex::new(None),
        }
    }

    fn bind_once(&self, authority: Arc<dyn PermissionAppOpsCapability>) -> Result<(), String> {
        let mut bound = lock_unpoisoned(&self.authority);
        if bound.is_some() {
            return Err("Permission AppOps capability was already bound".to_owned());
        }
        *bound = Some(authority);
        Ok(())
    }

    fn ensure_bound(&self) -> Result<(), String> {
        if lock_unpoisoned(&self.authority).is_some() {
            Ok(())
        } else {
            Err("Permission AppOps capability is not bound; publication is forbidden".to_owned())
        }
    }

    fn authority(&self) -> Result<Arc<dyn PermissionAppOpsCapability>, String> {
        lock_unpoisoned(&self.authority).clone().ok_or_else(|| {
            "Permission AppOps capability is not bound; denying operation fail-closed".to_owned()
        })
    }
}

impl PermissionCheckerAppOps for PermissionAppOpsBinding {
    fn permission_to_op(&self, permission_name: &str) -> Result<Option<i32>, native_framework::native_handler_runtime::CallbackFailure> {
        self.authority().map_err(crate::native_permission_manager::checker_service::environment)?.permission_to_op(permission_name)
    }

    fn perform_op(&self, request: &PermissionCheckerAppOpRequest<'_>) -> Result<i32, native_framework::native_handler_runtime::CallbackFailure> {
        self.authority().map_err(crate::native_permission_manager::checker_service::environment)?.perform_op(request)
    }

    fn finish_op(&self, request: &PermissionCheckerFinishRequest<'_>) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.authority().map_err(crate::native_permission_manager::checker_service::environment)?.finish_op(request)
    }
}

impl PermissionAutoRevokeAppOps for PermissionAppOpsBinding {
    fn check_mode(&self, op: u32, uid: u32, package_name: &str) -> Result<i32, String> {
        self.authority()?.check_mode(op, uid, package_name)
    }

    fn set_mode(&self, op: u32, uid: u32, package_name: &str, mode: i32) -> Result<(), String> {
        self.authority()?.set_mode(op, uid, package_name, mode)
    }
}

impl PermissionLegacyAppOps for PermissionAppOpsBinding {
    fn note_op(
        &self,
        op_name: &str,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        message: Option<&str>,
    ) -> Result<i32, String> {
        self.authority()?
            .note_op(op_name, uid, package_name, attribution_tag, message)
    }
}

/// DevicePolicy's exact device-identifier access decision.  Permission never substitutes an
/// allow/deny default while DevicePolicy remains a separate owner.
pub trait PermissionDeviceIdentifierAccess: Send + Sync + 'static {
    fn has_device_identifier_access(
        &self,
        package_name: &str,
        pid: i32,
        uid: u32,
    ) -> Result<bool, String>;
}

/// Permission's two API-34 optional DevicePolicy local-service lookups.
///
/// Permission and Package recovery precede DevicePolicy construction.  Both Java call sites
/// return `false` while the DPM local service is absent; after DPMS recovery the host attaches its
/// one direct adapter and failures from that real owner remain observable.
pub struct NativePermissionDevicePolicyBinding {
    owner: Mutex<Option<Arc<NativeDevicePolicyPermissionAdapter>>>,
}

impl NativePermissionDevicePolicyBinding {
    /// Creates the pre-DevicePolicy local-service state used during Package permission scan.
    pub fn new_unbound() -> Arc<Self> {
        Arc::new(Self {
            owner: Mutex::new(None),
        })
    }

    /// Installs DPMS's recovered local-service adapter exactly once.
    pub fn attach_owner(
        &self,
        owner: Arc<NativeDevicePolicyPermissionAdapter>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.owner);
        if slot.is_some() {
            return Err("Permission DevicePolicy owner is already attached".to_owned());
        }
        *slot = Some(owner);
        Ok(())
    }
}

impl PermissionRetailDemoOwnerAuthority for NativePermissionDevicePolicyBinding {
    fn is_active_profile_or_device_owner(&self, uid: u32) -> Result<bool, String> {
        let owner = lock_unpoisoned(&self.owner).clone();
        match owner {
            Some(owner) => owner.is_active_profile_or_device_owner(uid),
            None => Ok(false),
        }
    }
}

impl PermissionDeviceIdentifierAccess for NativePermissionDevicePolicyBinding {
    fn has_device_identifier_access(
        &self,
        package_name: &str,
        pid: i32,
        uid: u32,
    ) -> Result<bool, String> {
        let owner = lock_unpoisoned(&self.owner).clone();
        match owner {
            Some(owner) => owner.has_device_identifier_access(package_name, pid, uid),
            None => Ok(false),
        }
    }
}

impl PermissionDeviceIdentifierAccess for NativeDevicePolicyPermissionAdapter {
    fn has_device_identifier_access(
        &self,
        package_name: &str,
        pid: i32,
        uid: u32,
    ) -> Result<bool, String> {
        NativeDevicePolicyPermissionAdapter::has_device_identifier_access(
            self,
            package_name,
            pid,
            uid,
        )
    }
}

/// AMS ProcessList endpoint for `IActivityManager.killUidForPermissionChange`.
///
/// Permission clears the incoming Binder identity at this boundary.  AMS retains process
/// selection, normal death cleanup, persistent-process restart and OOM hooks.
pub trait PermissionKillUidAuthority: Send + Sync + 'static {
    fn kill_uid_for_permission_change(
        &self,
        app_id: u32,
        user_id: i32,
        reason: &str,
    ) -> Result<(), CallbackFailure>;
}

/// PackageManager's exact settings-write endpoint used after permission-definition changes.
///
/// Package chooses its own persistence queue and write ordering.  This is intentionally not a
/// Permission-owned file write or a new background worker.
pub trait PermissionSettingsWriteAuthority: Send + Sync + 'static {
    fn write_permission_settings(&self, async_write: bool) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

impl PermissionSettingsWriteAuthority for PackageSnapshotAuthority {
    fn write_permission_settings(&self, async_write: bool) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        PackageSnapshotAuthority::write_permission_settings(self, async_write)
    }
}

/// Narrow adapter used by the private PermissionController backend. It delegates every accepted
/// mutation to the same Package Settings scheduler as PermissionManager and retains no queue,
/// Handler, file path, grant snapshot, or acknowledgement of its own.
struct PermissionControllerPackagePersistence(Arc<dyn PermissionPersistenceScheduler>);

impl RuntimePermissionWriteScheduler for PermissionControllerPackagePersistence {
    fn schedule_write(&self, user_id: u32) -> Result<(), String> {
        self.0.schedule_write(user_id)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum PermissionManagerThreadEvent {
    KillUidForPermissionChange {
        app_id: u32,
        user_id: i32,
        reason: String,
    },
}

/// A failed asynchronous effect retained for product-host diagnostics.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PermissionManagerThreadDiagnostic {
    KillUidForPermissionChangeFailed {
        app_id: u32,
        user_id: i32,
        reason: String,
        error: String,
    },
}

struct PermissionManagerThreadShared {
    activity_manager: Arc<dyn PermissionKillUidAuthority>,
    package: Arc<dyn PermissionSettingsWriteAuthority>,
    diagnostics: Mutex<Vec<PermissionManagerThreadDiagnostic>>,
}

struct PermissionManagerThreadDispatcher {
    shared: Weak<PermissionManagerThreadShared>,
}

impl TypedEventDispatcher<PermissionManagerThreadEvent> for PermissionManagerThreadDispatcher {
    fn dispatch(&self, event: PermissionManagerThreadEvent) {
        self.try_dispatch(event).expect("PermissionManager callback failed");
    }

    fn try_dispatch(&self, event: PermissionManagerThreadEvent) -> Result<(), CallbackFailure> {
        let Some(shared) = self.shared.upgrade() else {
            return Ok(());
        };
        match event {
            PermissionManagerThreadEvent::KillUidForPermissionChange {
                app_id,
                user_id,
                reason,
            } => {
                // PermissionManagerServiceImpl.clearCallingIdentity() surrounds this exact
                // process-local AMS call.  Do not let an application's Binder identity reach
                // ProcessList selection/death logic.
                let _identity = BinderCallingIdentity::clear();
                if let Err(error) = shared
                    .activity_manager
                    .kill_uid_for_permission_change(app_id, user_id, &reason)
                {
                    lock_unpoisoned(&shared.diagnostics).push(
                        PermissionManagerThreadDiagnostic::KillUidForPermissionChangeFailed {
                            app_id,
                            user_id,
                            reason,
                            error: error.to_string(),
                        },
                    );
                    // This local AMS endpoint does not produce a RemoteException. In
                    // particular a real ATMS RuntimeException must escape the Handler.
                    return Err(error);
                }
            }
        }
        Ok(())
    }
}

/// Permission's typed producer on its AOSP-owned
/// `ServiceThread("PermissionManager", THREAD_PRIORITY_BACKGROUND, true)`.
///
/// The thread is created exactly once by the Permission composition owner.  It is not a shared
/// Runtime queue and is distinct from the process-shared `android.perm` thread.
pub struct PermissionManagerThreadEffects {
    shared: Arc<PermissionManagerThreadShared>,
    handler: TypedHandler<PermissionManagerThreadEvent>,
    owner_token: ObjectToken,
}

impl PermissionManagerThreadEffects {
    fn post(&self, event: PermissionManagerThreadEvent, what: i32) -> Result<(), String> {
        self.post_typed(event, what).map_err(|error| error.to_string())
    }

    fn post_typed(&self, event: PermissionManagerThreadEvent, what: i32)
        -> Result<(), crate::native_permission_manager::owner::PermissionOwnerError> {
        self.handler
            .send(
                event,
                MessageOptions {
                    what,
                    object_token: Some(self.owner_token),
                    ..MessageOptions::default()
                },
            )
            .or_else(|error| match error {
                // Handler.post returns false when the Looper is exiting. AOSP ignores it.
                HandlerError::QueueClosed => Ok(()),
                error => Err(error),
            })
            .map_err(|error| crate::native_permission_manager::owner::PermissionOwnerError::Callback(match error {
                HandlerError::CallbackFailed(original) => original,
                other => CallbackFailure::new(other),
            }))
    }

    pub fn drain_diagnostics(&self) -> Vec<PermissionManagerThreadDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.shared.diagnostics))
    }
}

impl PermissionOwnerEffects for PermissionManagerThreadEffects {
    fn kill_uid_for_permission_change_typed(&self, app_id: u32, user_id: i32,
        reason: &str) -> Result<(), crate::native_permission_manager::owner::PermissionOwnerError> {
        self.post_typed(PermissionManagerThreadEvent::KillUidForPermissionChange {
            app_id, user_id, reason: reason.to_owned(),
        }, WHAT_KILL_UID_FOR_PERMISSION_CHANGE)
    }
    fn kill_uid_for_permission_change(
        &self,
        app_id: u32,
        user_id: i32,
        reason: &str,
    ) -> Result<(), String> {
        self.post(
            PermissionManagerThreadEvent::KillUidForPermissionChange {
                app_id,
                user_id,
                reason: reason.to_owned(),
            },
            WHAT_KILL_UID_FOR_PERMISSION_CHANGE,
        )
    }

    fn permissions_changed(&self, _uid: u32) -> Result<(), String> {
        // `NativePermissionManagerEffects` owns this path and moves it to the real FgThread
        // Handler.  Returning an error here prevents a future direct use from silently dropping
        // an observable callback.
        Err("Permission listener delivery must use the injected FgThread queue".to_owned())
    }

    fn permission_definitions_changed(&self, async_write: bool) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // PackageManagerInternal.writeSettings()/writePermissionSettings() is invoked directly
        // by API-34 PermissionManagerServiceImpl.  Package owns whether an asynchronous request
        // is merged onto its existing android.bg Handler; a synchronous revoke must finish the
        // critical settings write before Permission posts the later UID kill.
        self.shared.package.write_permission_settings(async_write)
    }
}

/// AOSP PermissionManager's dedicated service-thread owner.
pub struct PermissionManagerServiceThread {
    thread: ServiceThread,
    effects: Arc<PermissionManagerThreadEffects>,
}

impl PermissionManagerServiceThread {
    fn start(
        activity_manager: Arc<dyn PermissionKillUidAuthority>,
        package: Arc<dyn PermissionSettingsWriteAuthority>,
    ) -> Result<Self, String> {
        let thread = ServiceThread::start("PermissionManager", THREAD_PRIORITY_BACKGROUND, true)
            .map_err(|error| format!("PermissionManager ServiceThread start failed: {error}"))?;
        let shared = Arc::new(PermissionManagerThreadShared {
            activity_manager,
            package,
            diagnostics: Mutex::new(Vec::new()),
        });
        let dispatcher: Arc<dyn TypedEventDispatcher<PermissionManagerThreadEvent>> =
            Arc::new(PermissionManagerThreadDispatcher {
                shared: Arc::downgrade(&shared),
            });
        let effects = Arc::new(PermissionManagerThreadEffects {
            shared,
            handler: thread.create_handler(false).typed(dispatcher),
            owner_token: ObjectToken::new(),
        });
        Ok(Self { thread, effects })
    }

    fn effects(&self) -> Arc<dyn PermissionOwnerEffects> {
        self.effects.clone()
    }

    pub fn thread_id(&self) -> i32 {
        self.thread.thread_id()
    }

    pub fn drain_diagnostics(&self) -> Vec<PermissionManagerThreadDiagnostic> {
        self.effects.drain_diagnostics()
    }
}

enum PermissionChangeEvent {
    PermissionsChanged {
        uid: u32,
        listeners: PermissionChangeListeners,
    },
    RuntimePermissionStateChanged {
        package_name: String,
        user_id: u32,
        listener: Arc<dyn PermissionPolicyRuntimePermissionListener>,
    },
}

/// One retained failed FgThread callback delivery.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PermissionChangeDiagnostic {
    InvalidUid {
        uid: u32,
    },
    ListenerNotificationFailed {
        uid: u32,
        error: String,
    },
    RuntimePermissionListenerNotificationFailed {
        package_name: String,
        user_id: u32,
        error: String,
    },
}

struct PermissionChangeShared {
    diagnostics: Mutex<Vec<PermissionChangeDiagnostic>>,
    quitting: Mutex<bool>,
}

struct PermissionChangeDispatcher {
    shared: Weak<PermissionChangeShared>,
}

impl TypedEventDispatcher<PermissionChangeEvent> for PermissionChangeDispatcher {
    fn dispatch(&self, event: PermissionChangeEvent) {
        self.try_dispatch(event).expect("Permission FgThread callback failed");
    }

    fn try_dispatch(&self, event: PermissionChangeEvent) -> Result<(), CallbackFailure> {
        let Some(shared) = self.shared.upgrade() else {
            return Ok(());
        };
        match event {
            PermissionChangeEvent::PermissionsChanged { uid, listeners } => {
                let Ok(uid) = i32::try_from(uid) else {
                    lock_unpoisoned(&shared.diagnostics)
                        .push(PermissionChangeDiagnostic::InvalidUid { uid });
                    return Ok(());
                };
                // Original beginBroadcast occurs here on FgThread. The shared class preserves
                // callback hash order, deaths, replacements and the same captured cookie lease.
                // Its snapshot Drop is the original finally/finishBroadcast on all exits.
                let snapshot = listeners.0.begin_broadcast().map_err(|diagnostic|
                    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, diagnostic)))?;
                for index in 0..snapshot.callbacks().len() {
                    let delivery = snapshot.cookie(index)
                        .and_then(|cookie| cookie.downcast_ref::<PermissionListenerDelivery>())
                        .expect("Permission's original callback cookie");
                    let result = if let Some(observer) = &delivery.observer {
                        observer.permissions_changed(uid as u32).map_err(|failure| {
                            let status = native_framework::native_binder_death::failure::callback_failure_to_status(failure.clone());
                            let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
                            (failure, remote)
                        })
                    } else {
                        delivery.listener.r#onPermissionsChanged(uid)
                            .map_err(|status| {
                                let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
                                (native_framework::native_binder_death::failure::status_to_callback_failure(status), remote)
                            })
                    };
                    if let Err((failure, remote)) = result {
                        if !remote { return Err(failure); }
                        // catch(RemoteException) Log.e retains the original cause/readout.
                        if let Some(lease) = failure.uncaught() {
                            let tag: Vec<u16> = "PermissionManager".to_utf16_vec();
                            let message: Vec<u16> = "Permission listener is dead".to_utf16_vec();
                            let logged = unsafe { native_framework::native_log_output::write_exception_utf16(
                                native_framework::native_log_output::MAIN, 6, &tag, &message, lease.readout) };
                            unsafe { lease.error.destroy.expect("permission callback cause lease")(lease.error.payload); }
                            logged.map_err(|result| CallbackFailure::new(
                                native_framework::native_log_wtf::LogPrintFailure::from(result)))?;
                        } else {
                            native_framework::native_log_output::error_record(native_framework::native_log_output::MAIN,
                                "PermissionManager", &format!("Permission listener is dead: {failure}"));
                        }
                    }
                }
            }
            PermissionChangeEvent::RuntimePermissionStateChanged {
                package_name,
                user_id,
                listener,
            } => {
                if let Err(error) =
                    listener.on_runtime_permission_state_changed(&package_name, user_id)
                {
                    lock_unpoisoned(&shared.diagnostics).push(
                        PermissionChangeDiagnostic::RuntimePermissionListenerNotificationFailed {
                            package_name,
                            user_id,
                            error,
                        },
                    );
                }
            }
        }
        Ok(())
    }
}

/// Permission's typed listener adapter on the already-created AOSP `FgThread` Handler.
///
/// The host must pass FgThread's actual Handler identity; AMS MainHandler and `android.bg` are
/// not substitutes.  This object owns no thread and removes only its own messages on teardown.
pub struct NativePermissionChangeQueue {
    shared: Arc<PermissionChangeShared>,
    handler: TypedHandler<PermissionChangeEvent>,
    owner_token: ObjectToken,
}

impl NativePermissionChangeQueue {
    fn attach_handler(foreground_handler: Handler) -> Self {
        let shared = Arc::new(PermissionChangeShared {
            diagnostics: Mutex::new(Vec::new()),
            quitting: Mutex::new(false),
        });
        let dispatcher: Arc<dyn TypedEventDispatcher<PermissionChangeEvent>> =
            Arc::new(PermissionChangeDispatcher {
                shared: Arc::downgrade(&shared),
            });
        Self {
            shared,
            handler: foreground_handler
                .create_handler(false, false)
                .typed(dispatcher),
            owner_token: ObjectToken::new(),
        }
    }

    pub fn drain_diagnostics(&self) -> Vec<PermissionChangeDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.shared.diagnostics))
    }

    pub fn quit(&self) {
        let mut quitting = lock_unpoisoned(&self.shared.quitting);
        if *quitting {
            return;
        }
        *quitting = true;
        drop(quitting);
        let _ = self
            .handler
            .handler()
            .remove_callbacks_and_messages(Some(self.owner_token));
    }
}

impl PermissionChangeQueue for NativePermissionChangeQueue {
    fn enqueue_permissions_changed(
        &self,
        uid: u32,
        listeners: PermissionChangeListeners,
    ) -> Result<(), String> {
        if *lock_unpoisoned(&self.shared.quitting) {
            // OnPermissionChangeListeners ignores sendToTarget's rejected-queue boolean.
            return Ok(());
        }
        match self.handler.send(
                PermissionChangeEvent::PermissionsChanged { uid, listeners },
                MessageOptions {
                    what: WHAT_PERMISSIONS_CHANGED,
                    object_token: Some(self.owner_token),
                    ..MessageOptions::default()
                },
            ) {
            Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(format!("Permission FgThread Handler send failed: {error}")),
        }
    }

    fn enqueue_runtime_permission_state_changed(
        &self,
        package_name: String,
        user_id: u32,
        listener: Arc<dyn PermissionPolicyRuntimePermissionListener>,
    ) -> Result<(), String> {
        if *lock_unpoisoned(&self.shared.quitting) {
            return Err("Permission FgThread adapter has quit".to_owned());
        }
        self.handler
            .send(
                PermissionChangeEvent::RuntimePermissionStateChanged {
                    package_name,
                    user_id,
                    listener,
                },
                MessageOptions {
                    what: WHAT_PERMISSIONS_CHANGED,
                    object_token: Some(self.owner_token),
                    ..MessageOptions::default()
                },
            )
            .map_err(|_| "Permission FgThread Handler has quit".to_owned())
    }
}

impl Drop for NativePermissionChangeQueue {
    fn drop(&mut self) {
        self.quit();
    }
}

/// Production lazy factory for one-time permission sessions.
///
/// `PermissionThread.getHandler()` is process-shared and lazy in API 34. PermissionPolicy may
/// have already started it in its `onStart`; otherwise this factory acquires that same singleton
/// for the first user session and never quits it. `PermissionControllerManager` owns the sole
/// connector adapter on that Handler; each user manager owns a separate adapter on the existing
/// system-server main Handler.
struct NativePermissionOneTimeFactory {
    package_snapshot: Arc<PackageSnapshotAuthority>,
    uid_state: Arc<UidStateAuthority>,
    system_server_main_handler: Handler,
    alarms: Arc<dyn OneTimeAlarmSource>,
    timeout_sink: Arc<dyn OneTimePermissionTimeoutSink>,
    killed_delay_source: Arc<dyn OneTimeKilledDelaySource>,
}

impl NativePermissionOneTimeFactory {
    fn new(
        package_snapshot: Arc<PackageSnapshotAuthority>,
        uid_state: Arc<UidStateAuthority>,
        system_server_main_handler: Handler,
        alarms: Arc<dyn OneTimeAlarmSource>,
        timeout_sink: Arc<dyn OneTimePermissionTimeoutSink>,
        killed_delay_source: Arc<dyn OneTimeKilledDelaySource>,
    ) -> Self {
        Self {
            package_snapshot,
            uid_state,
            system_server_main_handler,
            alarms,
            timeout_sink,
            killed_delay_source,
        }
    }

    fn permission_thread_handler(&self) -> Result<Handler, String> {
        PermissionThread::process_shared()
            .map(|thread| thread.handler())
            .map_err(|error| format!("android.perm start failed: {error}"))
    }
}

impl OneTimePermissionUserManagerFactory for NativePermissionOneTimeFactory {
    fn create(&self, user_id: u32) -> Result<OneTimePermissionUserManager, String> {
        // Java evaluates PermissionThread.getHandler() before PermissionControllerManager's
        // constructor resolves the component. Reuse the policy-started singleton when present;
        // otherwise preserve the same lazy acquisition and failure order.
        let permission_handler = self.permission_thread_handler()?;
        self.timeout_sink
            .prepare_user(user_id, &permission_handler)?;
        let packages: Arc<dyn crate::native_permission_client::OneTimePackageUidSource> =
            self.package_snapshot.clone();
        let activity = Arc::new(NativeOneTimeActivitySource::new(Arc::clone(
            &self.uid_state,
        )));
        // A candidate manager owns this adapter.  If NativeOneTimePermissionSessions loses a
        // concurrent candidate race, dropping that candidate removes only its own callbacks.
        let main_queue = OneTimeMainQueue::attach_handler(
            self.system_server_main_handler.create_handler(false, false),
        );
        Ok(
            OneTimePermissionUserManager::new_with_owned_main_queue_and_killed_delay_source(
                user_id,
                Arc::clone(&self.killed_delay_source),
                packages,
                activity,
                Arc::clone(&self.alarms),
                Arc::clone(&self.timeout_sink),
                Arc::new(SystemOneTimeWallClock),
                main_queue,
            ),
        )
    }
}

/// Construction receipts only. Package/User snapshots are local to each original operation;
/// systemReady and policy callbacks must not retain the old scan's manifests or identities.
#[derive(Clone, Debug, Eq, PartialEq)]
enum PermissionBootState {
    NotStarted,
    Restoring,
    LegacyRestored,
    /// Declarations and runtime XML are restored; API-34 system-ready reconciliation remains.
    Restored,
    Finalizing,
    Complete,
    Failed(String),
}

/// One irreversible Package scan/runtime-permission restore and system-ready reconciliation.
///
/// AOSP imports Settings' legacy definitions and UID state before Package scan, then calls
/// Permission for scan declarations. `PermissionManagerServiceImpl.onSystemReady` performs
/// the one final
/// `updateAllPermissions` pass over that same scan input.  This coordinator makes both phases
/// explicit and forbids retry after a partial failure, rather than silently reconciling the same
/// Package graph twice.
pub struct PermissionPackageBootCoordinator {
    package_adapter: PermissionPackageAdapter,
    packages: Arc<NativePermissionPackageAdapters>,
    users: Arc<NativePermissionUserAdapter>,
    state: Mutex<PermissionBootState>,
}

impl PermissionPackageBootCoordinator {
    fn new(
        package_adapter: PermissionPackageAdapter,
        packages: Arc<NativePermissionPackageAdapters>,
        users: Arc<NativePermissionUserAdapter>,
    ) -> Self {
        Self {
            package_adapter,
            packages,
            users,
            state: Mutex::new(PermissionBootState::NotStarted),
        }
    }

    /// Registers the API-34 scan declarations after the pre-scan legacy import.
    ///
    /// This deliberately stops before `updateAllPermissions`: AOSP invokes that final grant
    /// reconciliation from `PermissionManagerServiceImpl.onSystemReady`, after Package reaches
    /// its system-ready path.
    pub fn reconcile_scan_declarations(&self) -> Result<(), String> {
        {
            let mut state = lock_unpoisoned(&self.state);
            match &*state {
                PermissionBootState::LegacyRestored => *state = PermissionBootState::Restoring,
                PermissionBootState::NotStarted => {
                    return Err("Package scan preceded Permission legacy state import".to_owned());
                }
                PermissionBootState::Restoring => {
                    return Err("Permission Package boot restore is already running".to_owned())
                }
                PermissionBootState::Restored | PermissionBootState::Finalizing => {
                    return Err("Permission Package boot restore already completed".to_owned())
                }
                PermissionBootState::Complete => {
                    return Err(
                        "Permission Package system-ready reconciliation already completed"
                            .to_owned(),
                    )
                }
                PermissionBootState::Failed(error) => {
                    return Err(format!(
                        "Permission Package boot restore previously failed: {error}"
                    ))
                }
            }
        }

        let result = self.reconcile_scan_declarations_inner();
        let mut state = lock_unpoisoned(&self.state);
        *state = match &result {
            Ok(()) => PermissionBootState::Restored,
            Err(error) => PermissionBootState::Failed(error.clone()),
        };
        result.map(|_| ())
    }

    fn reconcile_scan_declarations_inner(&self) -> Result<(), String> {
        let user_ids = self.users.user_ids_including_pre_created()?;
        let mut seen_users = BTreeSet::new();
        if user_ids.iter().any(|user_id| !seen_users.insert(*user_id)) {
            return Err("User owner returned duplicate Permission boot user IDs".to_owned());
        }

        let packages = self.packages.boot_packages_in_scan_order()?;
        let mut seen_packages = BTreeSet::new();
        for package in &packages {
            if !seen_packages.insert(package.package_name.clone()) {
                return Err(format!(
                    "Package owner returned duplicate boot Permission snapshot for {}",
                    package.package_name
                ));
            }
            self.package_adapter
                .register_package_declarations(package, false)
                .map_err(|error| {
                    format!(
                        "Permission declaration registration failed for package {}: {error}",
                        package.package_name
                    )
                })?;
        }

        Ok(())
    }

    /// Performs the one API-34 `PermissionManagerServiceImpl.onSystemReady` reconciliation.
    fn finalize_system_ready(
        &self,
        register_policy_callback: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        {
            let mut state = lock_unpoisoned(&self.state);
            match &*state {
                PermissionBootState::Restored => {
                    *state = PermissionBootState::Finalizing;
                }
                PermissionBootState::NotStarted | PermissionBootState::LegacyRestored => {
                    return Err(
                        "Permission systemReady requires Package declaration/runtime restore"
                            .to_owned(),
                    )
                }
                PermissionBootState::Restoring => {
                    return Err(
                        "Permission systemReady raced Package declaration/runtime restore"
                            .to_owned(),
                    )
                }
                PermissionBootState::Finalizing => {
                    return Err(
                        "Permission systemReady reconciliation is already running".to_owned()
                    )
                }
                PermissionBootState::Complete => {
                    return Err("Permission systemReady reconciliation already completed".to_owned())
                }
                PermissionBootState::Failed(error) => {
                    return Err(format!(
                        "Permission systemReady reconciliation previously failed: {error}"
                    ))
                }
            }
        };

        let result = self.finalize_system_ready_inner(register_policy_callback);
        let mut state = lock_unpoisoned(&self.state);
        *state = match &result {
            Ok(()) => PermissionBootState::Complete,
            Err(error) => PermissionBootState::Failed(error.clone()),
        };
        result
    }

    fn finalize_system_ready_inner(
        &self,
        register_policy_callback: impl FnOnce() -> Result<(), String>,
    ) -> Result<(), String> {
        // updateAllPermissions enumerates the current Package snapshot, not retained scan data.
        self.reconcile_current_packages()?;
        // This is deliberately between API-34's first updateAllPermissions pass and its
        // mSystemReady/privapp-violation transition.
        register_policy_callback()?;
        // API-34 defers an enforcing privapp allowlist failure until Permission's system-ready
        // boundary, after all scan decisions and persisted runtime state have been restored.
        self.packages.finish_privileged_allowlist_boot()?;
        self.package_adapter
            .mark_package_reconciliation_complete()
            .map_err(|error| format!("Permission install readiness transition failed: {error}"))
    }

    /// API-34 `PermissionPolicyInternal.OnInitializedCallback` body.
    ///
    /// AOSP ignores the callback user ID and updates all users. Policy releases its lock before
    /// invoking this callback; Permission adds neither a whole-pass lock nor a boot-complete gate.
    fn reconcile_after_permission_policy_initialized(&self, _user_id: u32) -> Result<(), String> {
        self.reconcile_current_packages()
    }

    fn reconcile_current_packages(&self) -> Result<(), String> {
        let packages = self.packages.packages_in_state_order()?;
        let mut seen_packages = BTreeSet::new();
        for package in &packages {
            if !seen_packages.insert(package.package_name.clone()) {
                return Err(format!(
                    "Package owner returned duplicate Permission reconciliation snapshot for {}",
                    package.package_name
                ));
            }
            // restorePermissionState(USER_ALL) queries UserManager for each package invocation.
            let user_ids = self.users.user_ids_including_pre_created()?;
            let mut seen_users = BTreeSet::new();
            if user_ids.iter().any(|user_id| !seen_users.insert(*user_id)) {
                return Err("User owner returned duplicate Permission reconciliation user IDs".to_owned());
            }
            self.package_adapter
                .reconcile_package_state(package, &user_ids)
                .map_err(|error| {
                    format!(
                        "Permission state reconciliation failed for package {}: {error}",
                        package.package_name
                    )
                })?;
        }
        Ok(())
    }

    /// Whether declaration registration and runtime restore made the recovered state usable by
    /// the pre-AppOps construction edges.
    pub fn is_restored(&self) -> bool {
        matches!(
            &*lock_unpoisoned(&self.state),
            PermissionBootState::Restored | PermissionBootState::Finalizing | PermissionBootState::Complete
        )
    }
}

struct NativePermissionPolicyInitializedCallback {
    package_boot: Weak<PermissionPackageBootCoordinator>,
}

impl PermissionPolicyInitializedCallback for NativePermissionPolicyInitializedCallback {
    fn on_initialized(&self, user_id: u32) -> Result<(), String> {
        self.package_boot
            .upgrade()
            .ok_or_else(|| "Permission owner was destroyed before policy callback".to_owned())?
            .reconcile_after_permission_policy_initialized(user_id)
    }
}

/// Exact existing inputs needed to construct the one Native Permission authority.
///
/// The host supplies real owner views, Package Settings persistence, and shared Handler
/// identities. The composer does not create FgThread, system-server main, PackageManagerBg, an
/// Alarm substitute, or a DevicePolicy/AppOps fallback.
pub struct NativePermissionSystemServerDependencies {
    /// Original system Context's createContextAsUser(user, 0)/PackageManager view factory.
    /// Each returned C handle retains that Context; no Framework implementation is copied here.
    pub default_permission_user_package_manager: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionContextFactory>,
    pub default_permission_splits: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionSplitQuery>,
    pub default_permission_packages: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionPackagesQuery>,
    pub default_permission_services: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionServicesQuery>,
    pub default_permission_activity: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionActivityQuery>,
    pub default_permission_controller: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionControllerQuery>,
    pub default_permission_provider: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionProviderQuery>,
    pub default_permission_package: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionPackageQuery>,
    pub default_permission_browser: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionBrowserQuery>,
    pub default_permission_string: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionStringQuery>,
    pub default_permission_boolean: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionBooleanQuery>,
    pub default_permission_feature: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionFeatureQuery>,
    /// The one shared SystemConfig snapshot. Permission consumes its GID/split definitions,
    /// feature gates and partition-isolated privileged/OEM allowlists from the same boot read.
    pub system_config: Arc<SystemConfig>,
    /// Package's existing identity/attribution/one-time/controller authority.
    pub package_snapshot_authority: Arc<PackageSnapshotAuthority>,
    /// User's live snapshot owner.
    pub user_snapshot_authority: Arc<UserSnapshotAuthority>,
    /// User's pre-created-inclusive boot enumeration.
    pub user_boot_authority: Arc<dyn PermissionUserBootAuthority>,
    /// AMS's one component/UID permission authority.
    pub activity_manager_permission_authority: Arc<ActivityManagerPermissionAuthority>,
    /// AMS UID state/observer authority for one-time sessions.
    pub activity_manager_uid_state: Arc<UidStateAuthority>,
    /// AMS ProcessOwner's `killUidForPermissionChange` projection.
    pub activity_manager_kill_uid_authority: Arc<dyn PermissionKillUidAuthority>,
    /// PackageManager's permission-settings writer.
    pub package_permission_settings_authority: Arc<dyn PermissionSettingsWriteAuthority>,
    /// Package Settings' sole runtime-permission persistence scheduler/recovery receipt.
    /// It owns both Handler identities, all paths, AtomicFile recovery, metadata and physical
    /// writes. Permission supplies grants only through its callback projection.
    pub runtime_permission_persistence: Arc<dyn PermissionPersistenceScheduler>,
    /// The actual FgThread Handler used by API-34 listener callbacks.
    pub foreground_permission_change_handler: Handler,
    /// The existing system-server process-main Handler used by one-time sessions.
    pub system_server_main_handler: Handler,
    /// AlarmManager's exact RTC_WAKEUP listener endpoint.
    pub one_time_alarm_source: Arc<dyn OneTimeAlarmSource>,
    /// Native PermissionController's timeout consumer on `android.perm`.
    pub one_time_timeout_sink: Arc<dyn OneTimePermissionTimeoutSink>,
}

/// Early private endpoint injection for AppOps. This handoff deliberately excludes the
/// PermissionController backend: the app image cannot receive Permission capabilities before the
/// public `permissionmgr` Binder has actually been registered.
#[derive(Clone)]
pub struct NativePermissionPrivateBinders {
    /// Permission's attribution registry consumed by AppOps trust validation during construction.
    pub attribution: Strong<dyn INativePermissionAttribution>,
}

/// Permission-owned dependencies injected into the real PermissionController app image.
///
/// The backend remains a private Binder with no ServiceManager name. `permission_manager` is the
/// exact Binder already published as `permissionmgr`, rather than a second service or a lookup
/// which could observe a different authority generation.
#[derive(Clone)]
pub struct NativePermissionControllerProcessBinders {
    pub permission_controller_backend: Strong<dyn INativePermissionControllerBackend>,
    pub permission_manager: Strong<dyn INativePermissionManager>,
}

type PermissionControllerBinderFactory = Box<dyn FnOnce()
    -> Result<NativePermissionControllerProcessBinders, String> + Send>;

/// PermissionManagerService.create's two public endpoints; Legacy publishes separately.
#[derive(Clone)]
pub struct NativePermissionPublishedBinders {
    pub permission_manager: Strong<dyn INativePermissionManager>,
    pub permission_checker: Strong<dyn IPermissionChecker>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
enum PermissionAmsAttachmentState {
    #[default]
    NotStarted,
    InProgress,
    Complete,
    Failed(String),
}

/// One-way `PermissionManagerServiceImpl.onSystemReady` state.
///
/// API 34 has one system-ready pass.  Recording a failed or out-of-order attempt therefore
/// prevents a later attachment from making a failed boot look ready.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
enum PermissionSystemReadyState {
    #[default]
    NotStarted,
    InProgress,
    Complete,
    Failed(String),
}

/// One-way attachment of the concrete API-34 PermissionPolicy owner.
///
/// A failed onStart/register sequence cannot be retried as a new local policy because AOSP has
/// already observed part of the real observer-registration sequence. Record that failure and
/// keep subsequent Permission readiness fail-closed.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
enum PermissionPolicyAttachmentState {
    #[default]
    NotStarted,
    InProgress,
    Complete,
    Failed(String),
}

#[derive(Default)]
struct PermissionPublicationState {
    ams_uid_source: PermissionAmsAttachmentState,
    appops_binding_started: bool,
    appops_bound: bool,
    private_binders_released: bool,
    public_binders_released: bool,
    public_binders_published: bool,
    permission_controller_process_binders_released: bool,
    permission_policy: PermissionPolicyAttachmentState,
    permission_policy_permission_projection_released: bool,
    system_ready: PermissionSystemReadyState,
}

/// The one process-local listener slot corresponding to PermissionPolicyService's single
/// API-34 registration. Delivery is queued on the same FgThread adapter as PermissionManager's
/// public listener notifications, but remains a distinct package/user callback contract.
struct PermissionPolicyRuntimePermissionBinding {
    foreground_queue: Arc<dyn PermissionChangeQueue>,
    listener: Mutex<Option<Arc<dyn PermissionPolicyRuntimePermissionListener>>>,
}

impl PermissionPolicyRuntimePermissionBinding {
    fn new(foreground_queue: Arc<dyn PermissionChangeQueue>) -> Arc<Self> {
        Arc::new(Self {
            foreground_queue,
            listener: Mutex::new(None),
        })
    }

    fn register_once(
        &self,
        listener: Arc<dyn PermissionPolicyRuntimePermissionListener>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.listener);
        if slot.is_some() {
            return Err(
                "PermissionPolicy runtime-permission listener was registered more than once"
                    .to_owned(),
            );
        }
        *slot = Some(listener);
        Ok(())
    }
}

impl PermissionPolicyRuntimePermissionStateNotifier for PermissionPolicyRuntimePermissionBinding {
    fn runtime_permission_state_changed(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), String> {
        // Before PermissionPolicy.onStart the original listener list is empty, so mutations have
        // no policy callback. Once registered, retain the strong process-local listener exactly
        // as PermissionManagerServiceImpl's ArrayList does.
        let Some(listener) = lock_unpoisoned(&self.listener).clone() else {
            return Ok(());
        };
        self.foreground_queue
            .enqueue_runtime_permission_state_changed(package_name.to_owned(), user_id, listener)
    }
}

/// Concrete live Permission-side projection consumed by PermissionPolicyService.
///
/// It retains the one composed owner, never a PermissionStore snapshot. Package appId lookup is
/// performed by that owner before every grant-state read. Carrier policy is the concrete
/// LegacyPermission adapter built beside that same owner.
pub struct NativePermissionPolicyPermissionProjection {
    owner: Arc<crate::native_permission_manager::owner::PermissionManagerOwner>,
    runtime_listener: Arc<PermissionPolicyRuntimePermissionBinding>,
    carrier_default_grants: Arc<dyn PermissionPolicyCarrierDefaultGrantAuthority>,
    package_boot: Arc<PermissionPackageBootCoordinator>,
    publication: Arc<Mutex<PermissionPublicationState>>,
}

impl NativePermissionPolicyPermissionProjection {
    fn ensure_released(&self) -> Result<(), String> {
        ensure_permission_boot_and_ams_ready(&self.package_boot, &self.publication)?;
        let publication = lock_unpoisoned(&self.publication);
        if !publication.public_binders_published {
            return Err(
                "PermissionPolicy Permission projection requires published Permission Binders"
                    .to_owned(),
            );
        }
        if !publication.permission_policy_permission_projection_released {
            return Err("PermissionPolicy Permission projection was not released".to_owned());
        }
        match &publication.permission_policy {
            PermissionPolicyAttachmentState::Failed(error) => Err(format!(
                "PermissionPolicy Permission projection is unavailable after attachment failure: {error}"
            )),
            PermissionPolicyAttachmentState::NotStarted
            | PermissionPolicyAttachmentState::InProgress
            | PermissionPolicyAttachmentState::Complete => Ok(()),
        }
    }

    fn ensure_system_ready(&self) -> Result<(), String> {
        self.ensure_released()?;
        match &lock_unpoisoned(&self.publication).system_ready {
            PermissionSystemReadyState::Complete => Ok(()),
            PermissionSystemReadyState::Failed(error) => Err(format!(
                "PermissionPolicy carrier default grant blocked by failed Permission systemReady: {error}"
            )),
            PermissionSystemReadyState::NotStarted | PermissionSystemReadyState::InProgress => {
                Err("PermissionPolicy carrier default grant requires completed Permission systemReady".to_owned())
            }
        }
    }
}

fn permission_policy_definition(
    definition: &PermissionDefinition,
) -> PermissionPolicyPermissionDefinition {
    PermissionPolicyPermissionDefinition {
        name: definition.name().to_owned(),
        dangerous: definition.is_runtime(),
        runtime: definition.is_runtime(),
        app_op_permission: definition.is_app_op(),
        soft_restricted: definition.is_soft_restricted(),
    }
}

impl PermissionPolicyPermissionAuthority for NativePermissionPolicyPermissionProjection {
    fn register_permission_policy_runtime_permission_listener(
        &self,
        listener: Arc<dyn PermissionPolicyRuntimePermissionListener>,
    ) -> Result<(), String> {
        self.ensure_released()?;
        self.runtime_listener.register_once(listener)
    }

    fn permission_policy_definitions(
        &self,
    ) -> Result<Vec<PermissionPolicyPermissionDefinition>, String> {
        self.ensure_released()?;
        let store = self
            .owner
            .store()
            .read()
            .map_err(|_| "PermissionPolicy definition registry lock was poisoned".to_owned())?;
        Ok(store
            .registry()
            .permissions()
            .filter(|definition| definition.is_runtime() || definition.is_app_op())
            .map(permission_policy_definition)
            .collect())
    }

    fn permission_definition_snapshot(&self)
        -> Result<crate::native_permission_state::state::PermissionDefinitionSnapshot, String> {
        self.ensure_released()?;
        let store = self
            .owner
            .store()
            .read()
            .map_err(|_| "PermissionPolicy definition registry lock was poisoned".to_owned())?;
        Ok(store.registry().definition_snapshot())
    }

    fn permission_state(
        &self,
        package_name: &str,
        user_id: u32,
        permission_name: &str,
    ) -> Result<PermissionPolicyGrantState, String> {
        self.ensure_released()?;
        let (granted, flags) = self
            .owner
            .permission_policy_grant_state(package_name, user_id, permission_name)
            .map_err(|error| error.to_string())?;
        Ok(PermissionPolicyGrantState {
            granted,
            review_required: flags & FLAG_PERMISSION_REVIEW_REQUIRED != 0,
            revoked_compat: flags & FLAG_PERMISSION_REVOKED_COMPAT != 0,
            apply_restriction: flags & FLAG_PERMISSION_APPLY_RESTRICTION != 0,
            restriction_exempt: flags & FLAGS_PERMISSION_RESTRICTION_ANY_EXEMPT != 0,
        })
    }

    fn grant_default_permissions_to_carrier_service_app(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), String> {
        self.ensure_system_ready()?;
        self.carrier_default_grants
            .grant_default_permissions_to_carrier_service_app(package_name, user_id)
    }
}

/// Verifies the restored Permission state and the one AMS UID-source attachment shared by every
/// live Permission projection.
///
/// The caller retains no snapshot of grants or Package identities.  This gate deliberately uses
/// the same irreversible boot/publication state as the primary Permission composition so a
/// consumer cannot turn an incomplete construction edge into a synthetic denial or allow.
fn ensure_permission_boot_and_ams_ready(
    package_boot: &PermissionPackageBootCoordinator,
    publication: &Mutex<PermissionPublicationState>,
) -> Result<(), String> {
    if !package_boot.is_restored() {
        return Err("Permission Package declaration/runtime restore has not completed".to_owned());
    }
    match &lock_unpoisoned(publication).ams_uid_source {
        PermissionAmsAttachmentState::Complete => {}
        PermissionAmsAttachmentState::Failed(error) => {
            return Err(format!(
                "Permission UID-source attachment to ActivityManager failed: {error}"
            ))
        }
        PermissionAmsAttachmentState::NotStarted | PermissionAmsAttachmentState::InProgress => {
            return Err("Permission UID source is not attached to ActivityManager".to_owned())
        }
    }
    Ok(())
}

/// Permission's live API-34 projection for DomainVerification and Package's verifier selection.
///
/// Integration adapts this narrow type to its DomainVerification- and Package-owned traits.  It
/// retains only handles to the already-composed Permission/AMS authorities and their existing
/// lifecycle state; grant state, Package identity, PID-denied permissions, and Binder identity
/// remain in their original owners.
#[derive(Clone)]
pub struct PermissionDomainVerificationProjection {
    uid_permissions: Arc<NativeUidPermissionSource>,
    component_permissions: Arc<ActivityManagerPermissionAuthority>,
    package_boot: Arc<PermissionPackageBootCoordinator>,
    publication: Arc<Mutex<PermissionPublicationState>>,
}

impl PermissionDomainVerificationProjection {
    /// Fails closed until Permission's Package restore and the one AMS UID-source attachment
    /// have completed.
    pub fn ensure_domain_verification_permission_ready(&self) -> Result<(), String> {
        ensure_permission_boot_and_ams_ready(&self.package_boot, &self.publication)
    }

    /// Mirrors PackageManager's final `checkUidPermission` lookup for a verifier receiver whose
    /// complete system-user UID has already been resolved and validated by Package.
    pub fn check_uid_permission(&self, uid: i32, permission: &str) -> Result<bool, String> {
        self.ensure_domain_verification_permission_ready()?;
        if uid < 0 {
            return Err(format!(
                "DomainVerification supplied negative Android UID {uid}"
            ));
        }
        self.uid_permissions.check_uid_permission(permission, uid)
    }

    /// Mirrors DomainVerification's system-context `Context.checkPermission` call.
    ///
    /// This deliberately enters AMS's single component-permission authority rather than reading
    /// a grant bit directly, preserving the original Binder PID's denied-permission projection,
    /// shared-UID handling, isolated-UID rule, and root/system exceptions.
    pub fn has_permission(&self, uid: i32, pid: i32, permission: &str) -> Result<bool, String> {
        self.ensure_domain_verification_permission_ready()?;
        self.component_permissions
            .check_permission(Some(permission), pid, uid)
    }
}

/// Permission's live raw grant projection for the system-process SettingsProvider image.
///
/// The image supplies the exact PID and full UID captured at its ContentProvider boundary.
/// This projection intentionally does not infer a package from Settings metadata or apply any
/// Settings/AppOps policy.  AMS first applies its PID-denied, root/system, and isolated-process
/// rules; the attached Permission source then derives the Android user and resolves the current
/// Package/shared-UID identity against the one restored grant store.
///
/// Calling Binder identity is neither captured nor cleared here.  Integration must invoke this
/// synchronously from the V2 `check_permission` callback with the explicit PID/UID supplied by
/// the image, preserving the caller's existing transaction/cleared-identity scope.
#[derive(Clone)]
pub struct PermissionSettingsProviderProjection {
    component_permissions: Arc<ActivityManagerPermissionAuthority>,
    package_boot: Arc<PermissionPackageBootCoordinator>,
    publication: Arc<Mutex<PermissionPublicationState>>,
}

/// Permission's live ordinary-package-install readiness and permission-to-AppOp projection.
///
/// It retains the same boot/publication lifecycle and exact AppOps reverse binding as the sole
/// Permission composition. It owns no grant state, mode map, fallback, or retry queue.
#[derive(Clone)]
pub struct PermissionPackageInstallProjection {
    package_boot: Arc<PermissionPackageBootCoordinator>,
    publication: Arc<Mutex<PermissionPublicationState>>,
    appops_binding: Arc<PermissionAppOpsBinding>,
}

impl PermissionPackageInstallProjection {
    /// Requires completed Permission systemReady and the real reverse AppOps capability.
    pub fn ensure_ready(&self) -> Result<(), String> {
        ensure_permission_boot_and_ams_ready(&self.package_boot, &self.publication)?;
        self.appops_binding.ensure_bound()?;
        match &lock_unpoisoned(&self.publication).system_ready {
            PermissionSystemReadyState::Complete => Ok(()),
            PermissionSystemReadyState::Failed(error) => Err(format!(
                "Package install blocked by failed Permission systemReady: {error}"
            )),
            PermissionSystemReadyState::NotStarted | PermissionSystemReadyState::InProgress => {
                Err("Package install requires completed Permission systemReady".to_owned())
            }
        }
    }

    /// Resolves current AppOps IDs for exactly the supplied installer-controlled permissions.
    pub fn installer_changeable_app_ops(
        &self,
        permission_states: &BTreeMap<String, PermissionInstallerState>,
    ) -> Result<BTreeMap<String, u32>, native_framework::native_handler_runtime::CallbackFailure> {
        self.ensure_ready()
            .map_err(crate::native_permission_manager::checker_service::environment)?;
        let mut mappings = BTreeMap::new();
        for (permission_name, state) in permission_states {
            if *state == PermissionInstallerState::Default {
                continue;
            }
            let Some(op) = self.appops_binding.permission_to_op(permission_name)? else {
                continue;
            };
            let op = u32::try_from(op).map_err(|_| {
                crate::native_permission_manager::checker_service::environment(format!(
                    "AppOps returned negative op {op} for {permission_name:?}"
                ))
            })?;
            mappings.insert(permission_name.clone(), op);
        }
        Ok(mappings)
    }
}

impl PermissionSettingsProviderProjection {
    /// Fails closed until the shared Package/Permission restore and AMS attachment are complete.
    pub fn ensure_settings_provider_permission_ready(&self) -> Result<(), String> {
        ensure_permission_boot_and_ams_ready(&self.package_boot, &self.publication)
    }

    /// Mirrors `Context.checkPermission(permission, pid, uid)` for one non-null permission name.
    ///
    /// An empty name remains a normal unknown permission and therefore denies through the live
    /// owner. Values outside Android's signed UID range are owner failures, never grants.
    pub fn check_permission(&self, permission: &str, pid: i32, uid: u32) -> Result<bool, String> {
        self.ensure_settings_provider_permission_ready()?;
        let uid = i32::try_from(uid)
            .map_err(|_| format!("SettingsProvider UID {uid} exceeds the signed Android range"))?;
        self.component_permissions
            .check_permission(Some(permission), pid, uid)
    }
}

/// Permission's live API-34 projection for CrossProfileApps permission decisions.
///
/// Integration adapts this narrow type to `CrossProfileAppsPermissionSource`.  It owns no
/// profile, Package, AppOps, or grant snapshot: every call crosses the same live Permission,
/// AMS, and AppOps paths used by `CrossProfileAppsServiceImpl`.
#[derive(Clone)]
pub struct PermissionCrossProfileAppsProjection {
    component_permissions: Arc<ActivityManagerPermissionAuthority>,
    appops_binding: Arc<PermissionAppOpsBinding>,
    package_boot: Arc<PermissionPackageBootCoordinator>,
    publication: Arc<Mutex<PermissionPublicationState>>,
    appops: PermissionAppOpsAdapter,
}

impl PermissionCrossProfileAppsProjection {
    /// Fails closed until CrossProfileApps can reach the restored Permission authority through
    /// the same completed AMS, AppOps, and public `permission_checker` lifecycle edges.
    ///
    /// API-34 starts CrossProfileApps before Permission's later `systemReady` reconciliation,
    /// so `NotStarted` remains usable.  A reconciliation in progress or a failed one is not a
    /// stable authorization state and is rejected instead of being represented as a grant.
    pub fn ensure_cross_profile_apps_permission_ready(&self) -> Result<(), String> {
        ensure_permission_boot_and_ams_ready(&self.package_boot, &self.publication)?;
        self.appops_binding.ensure_bound()?;
        let publication = lock_unpoisoned(&self.publication);
        if !publication.appops_bound {
            return Err(
                "CrossProfileApps Permission projection requires AppOps reverse capability"
                    .to_owned(),
            );
        }
        if !publication.public_binders_published {
            return Err(
                "CrossProfileApps Permission projection requires published permission_checker Binder"
                    .to_owned(),
            );
        }
        match &publication.system_ready {
            PermissionSystemReadyState::NotStarted | PermissionSystemReadyState::Complete => {}
            PermissionSystemReadyState::InProgress => {
                return Err(
                    "CrossProfileApps Permission projection raced Permission systemReady"
                        .to_owned(),
                )
            }
            PermissionSystemReadyState::Failed(error) => {
                return Err(format!(
                    "CrossProfileApps Permission projection followed failed Permission systemReady: {error}"
                ))
            }
        }
        Ok(())
    }

    /// Mirrors `CrossProfileAppsServiceImpl.isPermissionGranted` through AMS's static
    /// `checkComponentPermission(permission, uid, -1, true)` route.
    pub fn check_component_permission(&self, permission: &str, uid: u32) -> Result<bool, String> {
        self.ensure_cross_profile_apps_permission_ready()?;
        let uid = i32::try_from(uid)
            .map_err(|_| format!("CrossProfileApps UID {uid} exceeds the signed Android range"))?;
        self.component_permissions
            .check_component_permission(Some(permission), -1, uid, -1, true)
    }


    /// PermissionManager's live app-op-permission package index used by CrossProfileApps.
    pub fn app_op_permission_packages(&self, permission_name: &str) -> Result<Vec<String>, String> {
        self.ensure_cross_profile_apps_permission_ready()?;
        self.appops
            .app_op_permission_packages(permission_name)
            .map_err(|error| error.to_string())
    }
}

/// Permission's sole two-phase PackageInstaller ordinary-uninstall endpoint.
#[derive(Clone)]
pub struct PermissionPackageUninstallProjection {
    package: PermissionPackageAdapter,
    package_boot: Arc<PermissionPackageBootCoordinator>,
    publication: Arc<Mutex<PermissionPublicationState>>,
}

struct PermissionBootSystemPackageRemovalProjection(PermissionPackageAdapter);

impl PackageBootSystemPackagePermissionEffects for PermissionBootSystemPackageRemovalProjection {
    fn on_package_uninstalled(&self, facts: PackageBootSystemPackageRemovalFacts)
        -> Result<(), CallbackFailure> {
        self.0.on_boot_system_package_removed(PermissionBootSystemPackageRemovalRequest {
            package_name: facts.package_name, app_id: facts.app_id,
            system_package: facts.system_package, user_id: facts.user_id,
            deleted_package: facts.deleted_package.as_ref()
                .map(|package| permission_package_snapshot_from_raw(package, BTreeMap::new())),
            shared_uid_packages: facts.shared_uid_packages.iter()
                .map(|package| permission_package_snapshot_from_raw(package, BTreeMap::new())).collect(),
        }).map_err(crate::native_permission_manager::owner::PermissionOwnerError::into_callback_failure)
    }
}

struct PreparedPermissionPackageUninstall {
    package: PermissionPackageAdapter,
    transaction: PermissionPackageUninstallTransaction,
}

impl PackageUninstallPermissionEffects for PermissionPackageUninstallProjection {
    fn ensure_ready(&self) -> Result<(), String> {
        ensure_permission_boot_and_ams_ready(&self.package_boot, &self.publication)
    }

    fn begin_package_uninstall(
        &self,
        projection: PackageUninstallPermissionPreRemovalProjection,
    ) -> Result<Box<dyn PackageUninstallPreparedPermissionEffects>, String> {
        self.ensure_ready()?;
        let disabled_system_package =
            projection
                .removed_package
                .disabled_system_package()
                .map(|disabled| PermissionDisabledSystemPackageSnapshot {
                    requested_permissions: disabled.requested_permissions.clone(),
                    permission_definitions: disabled
                        .permission_definitions
                        .iter()
                        .map(|definition| (definition.name.clone(), definition.protection_level))
                        .collect(),
                });
        let request = PermissionPackageUninstallPreRequest {
            removed_package: permission_package_snapshot_from_raw(
                &projection.removed_package,
                BTreeMap::new(),
            ),
            disabled_system_package,
            shared_uid_survivors: projection
                .shared_uid_survivors
                .iter()
                .map(|package| permission_package_snapshot_from_raw(package, BTreeMap::new()))
                .collect(),
            user_id: projection.user_id,
            affected_user_ids: projection.affected_user_ids,
            removes_active_android_package: projection.removes_active_android_package,
        };
        let transaction = self
            .package
            .begin_package_uninstall(request)
            .map_err(|error| error.to_string())?;
        Ok(Box::new(PreparedPermissionPackageUninstall {
            package: self.package.clone(),
            transaction,
        }))
    }
}

fn permission_uninstall_post_request(
    projection: PackageUninstallPermissionPostRemovalProjection,
) -> PermissionPackageUninstallPostRequest {
    PermissionPackageUninstallPostRequest {
        package_name: projection.package_name,
        app_id: projection.app_id,
        active_package_after_removal: projection
            .active_package_after_removal
            .as_ref()
            .map(|package| permission_package_snapshot_from_raw(package, BTreeMap::new())),
        shared_uid_survivors: projection
            .shared_uid_survivors
            .iter()
            .map(|package| permission_package_snapshot_from_raw(package, BTreeMap::new()))
            .collect(),
        user_id: projection.user_id,
        affected_user_ids: projection.affected_user_ids,
    }
}

impl PackageUninstallPreparedPermissionEffects for PreparedPermissionPackageUninstall {
    fn keep_committed_prefix(
        self: Box<Self>, projection: PackageUninstallPermissionPostRemovalProjection,
    ) -> Result<(), String> {
        self.package.keep_package_uninstall_prefix(self.transaction,
            permission_uninstall_post_request(projection)).map_err(|error| error.to_string())
    }

    fn on_package_uninstalled(
        self: Box<Self>, projection: PackageUninstallPermissionPostRemovalProjection,
    ) -> Result<(), crate::native_package_service::JournalFailure> {
        self.package.finish_package_uninstall(self.transaction,
            permission_uninstall_post_request(projection)).map_err(|error| match error {
                crate::native_permission_manager::owner::PermissionOwnerError::Callback(original) =>
                    crate::native_package_service::JournalFailure::Original(original),
                error => crate::native_package_service::JournalFailure::Diagnostic(error.to_string()),
            })
    }
}

/// Complete Native Permission owner set retained by the system-server host.
///
/// `PermissionServiceBinders` stays private so no caller can publish one service before the
/// Package boot restore, AMS UID source, and AppOps cycle have all completed.
pub struct NativePermissionSystemServerComposition {
    binders: PermissionServiceBinders,
    private_binders: NativePermissionPrivateBinders,
    permission_controller_process_binders_factory: Mutex<Option<PermissionControllerBinderFactory>>,
    appops_binding: Arc<PermissionAppOpsBinding>,
    permission_policy_initialization: Arc<PermissionPolicyInitializationBinding>,
    policy_runtime_permission_binding: Arc<PermissionPolicyRuntimePermissionBinding>,
    soft_restricted_policy: Arc<PermissionSoftRestrictedPolicyBinding>,
    ams_permission_authority: Arc<ActivityManagerPermissionAuthority>,
    uid_permission_source: Arc<NativeUidPermissionSource>,
    package_boot: Arc<PermissionPackageBootCoordinator>,
    publication: Arc<Mutex<PermissionPublicationState>>,
    permission_manager_thread: PermissionManagerServiceThread,
    /// Taken exactly once by Package Settings so its physical reader/writer can call back into
    /// the one live Permission grant store without retaining a second store.
    runtime_persistence_projection: Mutex<Option<PermissionRuntimePermissionPersistenceProjection>>,
    permission_change_queue: Arc<NativePermissionChangeQueue>,
    /// API-34 SettingsProvider phase edge. It retains only the shared live client, never a
    /// DeviceConfig property value, generation, listener, thread or executor.
    one_time_device_config: Arc<NativeOneTimeKilledDelaySource>,
    /// Pre-attached real PermissionController constructor, consumed logically at the final
    /// `onSystemReady` phase to create the manager on the process-shared `android.perm` Handler.
    runtime_permission_controller_factory:
        Mutex<Option<Arc<dyn RuntimePermissionControllerManagerFactory>>>,
    /// API-34 optional LocalServices edge; absence before DPMS starts is a real false result.
    device_policy: Arc<NativePermissionDevicePolicyBinding>,
    /// API-34 optional VoiceInteraction local-service edge; absence means no UID override.
    hotword: Arc<NativePermissionHotwordBinding>,
    /// Package's lifecycle edge into the shared Permission owner, held private until boot state
    /// is reconciled by `PermissionPackageBootCoordinator`.
    package: PermissionPackageAdapter,
    /// Permission-owned conversion of authoritative unpublished Package install facts.
    package_install_request_builder: NativePermissionPackageInstallRequestBuilder,
    /// AppOps's local Permission facts; exposed only through the pre-publication bootstrap.
    appops: PermissionAppOpsAdapter,
    /// AMS's Permission/UID lifecycle edge, unavailable until the UID source has been attached.
    activity_manager: PermissionActivityManagerAdapter,
}

impl NativePermissionSystemServerComposition {
    /// PMS.readLegacyPermissionsTEMP/readLegacyPermissionStateTEMP, inside its original
    /// constructor installLock/mLock and before any scan cleanup runnable can acquire them.
    pub fn restore_package_permissions_before_scan<E: From<String> + std::fmt::Display>(
        &self,
        permissions: &[crate::native_package_service::PackageLegacyPermissionRecord],
        trees: &[crate::native_package_service::PackageLegacyPermissionRecord],
        restore_package_state: impl FnOnce()
            -> Result<Vec<crate::native_package_service::PackageLegacyUidPermissionState>, E>,
    ) -> Result<(), E> {
        {
            let mut state = lock_unpoisoned(&self.package_boot.state);
            if *state != PermissionBootState::NotStarted {
                return Err(E::from("Permission legacy boot state was already imported or import failed".to_owned()));
            }
            *state = PermissionBootState::Restoring;
        }
        let result = (|| {
            let convert = |records: &[crate::native_package_service::PackageLegacyPermissionRecord]| {
                records.iter().filter_map(|record| {
                    let Some(package_name) = &record.package_name else {
                        // LegacyPermission.read rejects a persisted entry lacking its owner.
                        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PermissionManager",
                            "Error in package manager settings: permissions has no name");
                        return None;
                    };
                    Some(PermissionDefinition::new(&record.name, package_name,
                        if record.dynamic { PermissionType::Dynamic } else { PermissionType::Manifest },
                        record.protection_level, 0, 0)
                        .with_icon(record.icon).with_non_localized_text(record.label.clone(), None))
                }).collect::<Vec<_>>()
            };
            self.binders.owner.read_legacy_permissions_before_scan(convert(permissions), convert(trees))
                .map_err(|error| E::from(error.to_string()))?;
            let legacy = restore_package_state()?.into_iter().map(|state| {
                crate::native_permission_manager::owner::PermissionBootLegacyUidPermissionState {
                    package_name: state.package_name, app_id: state.app_id, user_id: state.user_id,
                    install_permissions_fixed: state.install_permissions_fixed,
                    missing: state.missing, permissions: state.permissions,
                }
            }).collect();
            self.binders.owner.read_legacy_uid_states_before_scan(legacy)
                .map_err(|error| E::from(error.to_string()))
        })();
        *lock_unpoisoned(&self.package_boot.state) = match &result {
            Ok(()) => PermissionBootState::LegacyRestored,
            Err(error) => PermissionBootState::Failed(error.to_string()),
        };
        result
    }

    pub fn package_boot_system_package_permission_projection(&self)
        -> Arc<dyn PackageBootSystemPackagePermissionEffects> {
        Arc::new(PermissionBootSystemPackageRemovalProjection(self.binders.package_adapter.clone()))
    }
    /// Returns PermissionManager's existing listener registry and `FgThread` dispatch path for
    /// one process-local consumer.  The projection carries no permission state or executor.
    pub fn permission_change_source(&self) -> NativePermissionChangeSource {
        self.binders.permission_change_source.clone()
    }

    /// Constructs the one unpublished Permission owner set.
    ///
    /// Construction creates only PermissionManager's AOSP-owned service thread. It attaches
    /// typed adapters to FgThread and the process-main Handler, consumes Package's existing
    /// `android.bg` persistence projection, and lazily creates the one process-shared
    /// `android.perm` thread only if one-time sessions are used.
    /// The returned Legacy constructor only retains inputs; PMS invokes it separately after
    /// Settings. No Legacy policy, thread or Binder is created by this entry.
    pub fn compose_for_system_server(
        dependencies: NativePermissionSystemServerDependencies,
    ) -> Result<(Self, crate::native_permission_manager::LegacyPermissionServiceConstructor), String> {
        let NativePermissionSystemServerDependencies {
            default_permission_user_package_manager,
            default_permission_splits,
            default_permission_packages,
            default_permission_services,
            default_permission_activity,
            default_permission_controller,
            default_permission_provider,
            default_permission_package,
            default_permission_browser,
            default_permission_string,
            default_permission_boolean,
            default_permission_feature,
            system_config,
            package_snapshot_authority,
            user_snapshot_authority,
            user_boot_authority,
            activity_manager_permission_authority,
            activity_manager_uid_state,
            activity_manager_kill_uid_authority,
            package_permission_settings_authority,
            runtime_permission_persistence,
            foreground_permission_change_handler,
            system_server_main_handler,
            one_time_alarm_source,
            one_time_timeout_sink,
        } = dependencies;

        // PermissionManagerService constructor: real shared effects, before authority setup.
        crate::native_permission_manager::manager_service::prepare_permission_manager_caches()
            .map_err(|error| {
                format!("Permission framework cache initialization failed: {error}")
            })?;

        let device_policy = NativePermissionDevicePolicyBinding::new_unbound();
        let hotword = NativePermissionHotwordBinding::new_unbound();
        let retail_demo_owner_authority: Arc<dyn PermissionRetailDemoOwnerAuthority> =
            device_policy.clone();
        let hotword_permission_authority: Arc<dyn PermissionHotwordPermissionAuthority> =
            hotword.clone();
        let device_identifier_access: Arc<dyn PermissionDeviceIdentifierAccess> =
            device_policy.clone();

        let package_permission_authority = Arc::new(NativePermissionPackageAuthority::new(
            Arc::clone(&package_snapshot_authority),
            Arc::clone(&system_config),
            retail_demo_owner_authority,
        )?);
        let permission_policy_initialization =
            Arc::new(PermissionPolicyInitializationBinding::new_unbound());
        let package_adapters = Arc::new(NativePermissionPackageAdapters::new(
            Arc::clone(&package_permission_authority),
            hotword_permission_authority,
            Arc::clone(&permission_policy_initialization),
        ));
        let user_adapter = Arc::new(NativePermissionUserAdapter::new(
            Arc::clone(&user_snapshot_authority),
            user_boot_authority,
        ));
        let store = Arc::new(RwLock::new(PermissionStore::from_system_config(
            system_config.permissions(),
        )));
        // Settings.RuntimePermissionPersistence is Package-owned. This mandatory attachment is
        // the only scheduling/recovery authority accepted by Permission; no path, AtomicFile,
        // Handler, queue or fallback writer is constructed here.
        let persistence = runtime_permission_persistence;

        let appops_binding = Arc::new(PermissionAppOpsBinding::new_unbound());
        let soft_restricted_policy = Arc::new(PermissionSoftRestrictedPolicyBinding::new_unbound());
        let package_install_request_builder = NativePermissionPackageInstallRequestBuilder::new(
            package_permission_authority,
            Arc::clone(&permission_policy_initialization),
        );
        let legacy_environment: Arc<dyn LegacyPermissionEnvironment> =
            Arc::new(NativeLegacyPermissionEnvironment {
                user_package_manager: default_permission_user_package_manager,
                splits: default_permission_splits,
                packages: default_permission_packages,
                services: default_permission_services,
                activity: default_permission_activity,
                controller: default_permission_controller,
                provider: default_permission_provider,
                package_info: default_permission_package,
                browser: default_permission_browser,
                string: default_permission_string,
                boolean: default_permission_boolean,
                feature: default_permission_feature,
                package: package_adapters.package.clone(),
                default_packages: package_snapshot_authority.clone(),
                appops: Arc::clone(&appops_binding),
                device_policy: device_identifier_access,
            });

        let permission_change_queue = Arc::new(NativePermissionChangeQueue::attach_handler(
            foreground_permission_change_handler,
        ));
        let policy_runtime_permission_binding =
            PermissionPolicyRuntimePermissionBinding::new(permission_change_queue.clone());
        // PermissionManager is constructed before SystemServer's InstallSystemProviders phase.
        // API-34 registers no listener for this key: each `-1` session request reads DeviceConfig
        // synchronously. Keep its exact 5000 ms constant until the real shared client is attached,
        // then read it live on every request.
        let one_time_device_config = Arc::new(NativeOneTimeKilledDelaySource::new_unattached());
        let killed_delay_source: Arc<dyn OneTimeKilledDelaySource> = one_time_device_config.clone();
        let one_time_factory = Arc::new(NativePermissionOneTimeFactory::new(
            Arc::clone(&package_snapshot_authority),
            activity_manager_uid_state,
            system_server_main_handler,
            one_time_alarm_source,
            one_time_timeout_sink,
            killed_delay_source,
        ));

        let uid_identity_source: Arc<dyn UidPermissionIdentitySource> =
            package_snapshot_authority.clone();
        let uid_user_source: Arc<dyn UidPermissionUserSource> = user_snapshot_authority;
        let check_delegate =
            crate::native_permission_manager::manager_service::PermissionCheckDelegateState::new();
        let uid_permission_delegate: Arc<dyn UidPermissionDelegate> = check_delegate.clone();
        let uid_permission_source = Arc::new(NativeUidPermissionSource::new(
            Arc::clone(&store),
            uid_identity_source,
            uid_user_source,
            uid_permission_delegate,
        ));

        let role_packages: Arc<dyn RolePermissionPackageSource> =
            package_snapshot_authority.clone();
        // All fallible configuration validation is complete before starting Permission's owned
        // ServiceThread.  A start failure therefore cannot leave a half-composed authority.
        let permission_manager_thread = PermissionManagerServiceThread::start(
            activity_manager_kill_uid_authority,
            package_permission_settings_authority,
        )?;
        let authorizer: Arc<dyn PermissionCallerAuthorizer> =
            activity_manager_permission_authority.clone();
        let packages: Arc<dyn PermissionPackageSource> = package_adapters.clone();
        let users: Arc<dyn PermissionUserSource> = user_adapter.clone();
        let auto_revoke_appops: Arc<dyn PermissionAutoRevokeAppOps> = appops_binding.clone();
        let foreground_queue: Arc<dyn PermissionChangeQueue> = permission_change_queue.clone();
        let one_time_factory_for_service: Arc<dyn OneTimePermissionUserManagerFactory> =
            one_time_factory;
        let attribution_environment: Arc<dyn PermissionAttributionEnvironment> =
            package_snapshot_authority;
        let checker_packages: Arc<dyn PermissionCheckerPackageSource> = package_adapters.clone();
        let checker_appops: Arc<dyn PermissionCheckerAppOps> = appops_binding.clone();
        let binders =
            PermissionServiceBinders::compose_unpublished(PermissionServiceDependencies {
                store: Arc::clone(&store),
                packages,
                users,
                authorizer,
                persistence: Arc::clone(&persistence),
                auto_revoke_appops,
                soft_restricted_policy: soft_restricted_policy.clone(),
                permission_manager_effects: permission_manager_thread.effects(),
                policy_runtime_permission_notifier: policy_runtime_permission_binding.clone(),
                foreground_permission_change_queue: foreground_queue,
                one_time_factory: one_time_factory_for_service,
                attribution_environment,
                checker_packages,
                checker_appops,
                check_delegate: Arc::clone(&check_delegate),
            })?;
        let controller_effects: Arc<dyn PermissionControllerEffects> =
            Arc::new(NativePermissionControllerEffects {
                downstream: Arc::clone(&binders.controller_effects),
                policy_runtime_permission_notifier: policy_runtime_permission_binding.clone(),
            });
        let controller_persistence: Arc<dyn RuntimePermissionWriteScheduler> = Arc::new(
            PermissionControllerPackagePersistence(Arc::clone(&persistence)),
        );
        // This private image adapter is not an AOSP PermissionManager constructor dependency.
        // Resolve the scanned identity only at the real app-image Binder handoff;
        // keep the same Permission store, effects and Package-owned persistence references.
        let controller_packages = package_adapters.clone();
        let controller_permission_manager = binders.permission_manager.clone();
        let permission_controller_process_binders_factory: PermissionControllerBinderFactory = Box::new(move || {
            let permission_controller_app_id = controller_packages.permission_controller_app_id()?;
            let permission_controller_backend =
                NativePermissionControllerBackendService::with_scheduler(
                    store,
                    controller_persistence,
                    role_packages,
                    controller_effects,
                    permission_controller_app_id,
                )
                .map_err(|error| format!("PermissionController backend composition failed: {error}"))?
                .into_binder();
            Ok(NativePermissionControllerProcessBinders {
                permission_controller_backend,
                permission_manager: controller_permission_manager,
            })
        });
        let package = binders.package_adapter.clone();
        let appops = binders.appops_adapter.clone();
        let activity_manager = binders.activity_manager_adapter.clone();
        let private_binders = NativePermissionPrivateBinders {
            attribution: binders.attribution.clone(),
        };
        let package_boot = Arc::new(PermissionPackageBootCoordinator::new(
            package.clone(),
            package_adapters,
            user_adapter,
        ));
        let publication = Arc::new(Mutex::new(PermissionPublicationState::default()));
        let legacy_constructor = crate::native_permission_manager::LegacyPermissionServiceConstructor {
            owner: Arc::clone(&binders.owner),
            environment: legacy_environment,
            check_delegate,
        };
        let runtime_persistence_projection =
            binders.owner.runtime_permission_persistence_projection();

        Ok((Self {
            binders,
            private_binders,
            permission_controller_process_binders_factory: Mutex::new(Some(permission_controller_process_binders_factory)),
            appops_binding,
            permission_policy_initialization,
            policy_runtime_permission_binding,
            soft_restricted_policy,
            ams_permission_authority: activity_manager_permission_authority,
            uid_permission_source,
            package_boot,
            publication,
            permission_manager_thread,
            runtime_persistence_projection: Mutex::new(Some(runtime_persistence_projection)),
            permission_change_queue,
            one_time_device_config,
            runtime_permission_controller_factory: Mutex::new(None),
            device_policy,
            hotword,
            package,
            package_install_request_builder,
            appops,
            activity_manager,
        }, legacy_constructor))
    }

    /// Settings' legacy serialization source, retaining the same Permission registry. Acquiring
    /// it does not require Settings to exist during the earlier Permission constructor.
    pub fn legacy_permission_settings_source(
        &self,
    ) -> Arc<dyn crate::native_package_service::PackageLegacyPermissionsSource> {
        Arc::new(NativeLegacyPermissionSettingsSource(Arc::clone(self.binders.owner.store())))
    }

    /// Settings retains the original live Permission data provider after Permission construction.
    /// Acquiring this reference neither queries grants nor requires any Settings writer to exist.
    pub fn settings_permission_gids_source(
        &self,
    ) -> Arc<dyn crate::native_package_service::activity_manager_consumer::ActivityManagerPermissionGidSource> {
        self.uid_permission_source.clone()
    }

    /// Transfers Permission's zero-state grant callback to Package Settings exactly once.
    /// Package must attach it to the same runtime-permission persistence object supplied in
    /// [`NativePermissionSystemServerDependencies`] before boot recovery/publication proceeds.
    pub fn take_runtime_permission_persistence_projection(
        &self,
    ) -> Result<PermissionRuntimePermissionPersistenceProjection, String> {
        self.runtime_persistence_projection
            .lock()
            .map_err(|_| {
                "Permission runtime-permission persistence projection lock poisoned".to_owned()
            })?
            .take()
            .ok_or_else(|| {
                "Permission runtime-permission persistence projection was already taken".to_owned()
            })
    }

    /// Binds the process-shared ConfigInfrastructure read client after SettingsProvider is ready.
    ///
    /// API-34 constructs PermissionManager before `InstallSystemProviders`, so this edge cannot be
    /// a composition prerequisite. The reader itself must be the shared lazy/death-aware client;
    /// Permission does not retain a value, register a listener, or create an executor.
    pub fn attach_one_time_device_config_reader(
        &self,
        reader: Arc<dyn OneTimeDeviceConfigReader>,
    ) -> Result<(), String> {
        self.one_time_device_config.attach_device_config(reader)
    }

    /// Attaches the real PermissionControllerManager constructor before Permission systemReady.
    ///
    /// API 34 constructs the manager at the end of `PermissionManagerServiceImpl.onSystemReady`,
    /// not when PermissionManager itself is composed. The host may therefore attach only this
    /// inert owner-specific constructor beforehand; this method neither starts `android.perm` nor
    /// binds the PermissionController process.
    pub fn attach_runtime_permission_controller_manager_factory(
        &self,
        factory: Arc<dyn RuntimePermissionControllerManagerFactory>,
    ) -> Result<(), String> {
        let publication = lock_unpoisoned(&self.publication);
        if publication.system_ready != PermissionSystemReadyState::NotStarted {
            return Err(
                "PermissionControllerManager factory attachment must precede Permission systemReady"
                    .to_owned(),
            );
        }
        let mut slot = lock_unpoisoned(&self.runtime_permission_controller_factory);
        if slot.is_some() {
            return Err(
                "PermissionControllerManager factory was attached more than once".to_owned(),
            );
        }
        *slot = Some(factory);
        drop(slot);
        drop(publication);
        Ok(())
    }

    /// Attaches DevicePolicy's recovered LocalServices projection exactly once.
    ///
    /// Before this API-34 phase, both DevicePolicy-dependent Permission decisions observe the
    /// real `LocalServices.getService(...) == null` result and return false.
    pub fn attach_device_policy_local_service(
        &self,
        owner: Arc<NativeDevicePolicyPermissionAdapter>,
    ) -> Result<(), String> {
        self.device_policy.attach_owner(owner)
    }

    /// Attaches VoiceInteraction's live hotword isolated-UID projection exactly once.
    /// A missing pre-Voice local service remains the API-34 no-override result.
    pub fn attach_voice_interaction_local_service(
        &self,
        owner: Arc<dyn PermissionHotwordPermissionAuthority>,
    ) -> Result<(), String> {
        self.hotword.attach_owner(owner)
    }

    /// Installs the completed scan's declarations before PMS releases its constructor locks.
    /// The original cleanup runnable can acquire installLock/mLock immediately afterwards.
    pub fn register_package_scan_declarations(&self) -> Result<(), String> {
        self.package_boot.reconcile_scan_declarations()
    }

    /// Attaches the one
    /// recovered Permission UID source to AMS. This is the only path which makes the source
    /// eligible for the pre-AppOps construction handoff and later Binder publication.
    ///
    /// API-34 final grant reconciliation remains in [`Self::system_ready`].
    pub fn complete_package_boot(&self) -> Result<(), String> {
        if !self.package_boot.is_restored() {
            return Err("Package constructor has not installed Permission scan declarations".to_owned());
        }
        {
            let mut publication = lock_unpoisoned(&self.publication);
            match &publication.ams_uid_source {
                PermissionAmsAttachmentState::NotStarted => {
                    publication.ams_uid_source = PermissionAmsAttachmentState::InProgress;
                }
                PermissionAmsAttachmentState::InProgress => {
                    return Err(
                        "Permission UID-source attachment to ActivityManager is in progress"
                            .to_owned(),
                    )
                }
                PermissionAmsAttachmentState::Complete => {
                    return Err(
                        "Permission UID source was already attached to ActivityManager".to_owned(),
                    )
                }
                PermissionAmsAttachmentState::Failed(error) => {
                    return Err(format!(
                        "Permission UID-source attachment to ActivityManager previously failed: {error}"
                    ))
                }
            }
        }
        let source: Arc<dyn ActivityManagerUidPermissionSource> =
            self.uid_permission_source.clone();
        let result = self
            .ams_permission_authority
            .attach_uid_permission_source(source)
            .map_err(|error| {
                format!("ActivityManager Permission UID-source attachment failed: {error}")
            });
        lock_unpoisoned(&self.publication).ams_uid_source = match &result {
            Ok(()) => PermissionAmsAttachmentState::Complete,
            Err(error) => PermissionAmsAttachmentState::Failed(error.clone()),
        };
        result
    }

    /// Accepts the completed AppOps owner's exact Permission capability once.
    ///
    /// Rebinding is rejected, and the two public Permission Binders remain inaccessible until
    /// this succeeds. Acquiring an unrelated management projection is not a prerequisite.
    pub fn bind_appops_permission_capability(
        &self,
        capability: Arc<dyn PermissionAppOpsCapability>,
    ) -> Result<(), String> {
        self.boot_and_ams_ready()?;
        {
            let mut publication = lock_unpoisoned(&self.publication);
            if publication.appops_binding_started {
                return Err("Permission AppOps capability binding was already attempted".to_owned());
            }
            publication.appops_binding_started = true;
        }
        let result = self.appops_binding.bind_once(capability);
        if result.is_ok() {
            lock_unpoisoned(&self.publication).appops_bound = true;
        }
        result
    }

    /// Starts and attaches the one concrete API-34 `PermissionPolicyService` owner.
    ///
    /// This belongs after Package recovery and AppOps's reverse capability, and immediately
    /// before `PermissionManagerServiceImpl.onSystemReady`. It deliberately does not turn Binder
    /// publication into a new lifecycle authority. The method accepts the concrete owner instead
    /// of an arbitrary policy trait: no caller may substitute a local readiness result or a D05
    /// storage-only implementation.
    pub fn attach_permission_policy(
        &self,
        policy: Arc<NativePermissionPolicyService>,
    ) -> Result<(), String> {
        self.boot_and_ams_ready()?;
        self.appops_binding.ensure_bound()?;
        {
            let mut publication = lock_unpoisoned(&self.publication);
            if !publication.appops_bound {
                return Err(
                    "PermissionPolicy attachment requires the completed AppOps reverse capability"
                        .to_owned(),
                );
            }
            if !publication.permission_policy_permission_projection_released {
                return Err(
                    "PermissionPolicy attachment requires the concrete Permission-side authority handoff"
                        .to_owned(),
                );
            }
            match &publication.system_ready {
                PermissionSystemReadyState::NotStarted => {}
                PermissionSystemReadyState::InProgress => {
                    return Err(
                        "PermissionPolicy attachment raced Permission systemReady".to_owned()
                    )
                }
                PermissionSystemReadyState::Complete => {
                    return Err(
                        "PermissionPolicy attachment followed Permission systemReady".to_owned(),
                    )
                }
                PermissionSystemReadyState::Failed(error) => {
                    return Err(format!(
                    "PermissionPolicy attachment followed failed Permission systemReady: {error}"
                ))
                }
            }
            match &publication.permission_policy {
                PermissionPolicyAttachmentState::NotStarted => {
                    publication.permission_policy = PermissionPolicyAttachmentState::InProgress;
                }
                PermissionPolicyAttachmentState::InProgress => {
                    return Err("PermissionPolicy attachment is already running".to_owned())
                }
                PermissionPolicyAttachmentState::Complete => {
                    return Err("PermissionPolicy was already attached".to_owned())
                }
                PermissionPolicyAttachmentState::Failed(error) => {
                    return Err(format!(
                        "PermissionPolicy attachment previously failed: {error}"
                    ))
                }
            }
        }

        let result = (|| {
            self.permission_policy_initialization
                .bind_once(Arc::clone(&policy))?;
            // The Java constructor publishes PermissionPolicyInternal before SystemService
            // dispatches onStart. Preserve that visibility: callers can observe only the real
            // not-yet-initialized state while registration is in progress, never a substitute.
            policy.on_start()?;
            self.soft_restricted_policy.bind_once(policy)
        })();
        lock_unpoisoned(&self.publication).permission_policy = match &result {
            Ok(()) => PermissionPolicyAttachmentState::Complete,
            Err(error) => PermissionPolicyAttachmentState::Failed(error.clone()),
        };
        result
    }

    /// One-shot local-service handoff for PermissionPolicyService construction.
    ///
    /// API 34 starts PermissionPolicy only after Permission's public service set has been
    /// published, but before PermissionManager's final `onSystemReady` reconciliation. The
    /// returned adapter therefore permits onStart reads/listener registration in that interval;
    /// its carrier default-grant effect remains gated on completed Permission systemReady.
    pub fn permission_policy_permission_authority(
        &self,
        legacy: &crate::native_permission_manager::LegacyPermissionServices,
    ) -> Result<Arc<dyn PermissionPolicyPermissionAuthority>, String> {
        self.boot_and_ams_ready()?;
        self.appops_binding.ensure_bound()?;
        let mut publication = lock_unpoisoned(&self.publication);
        if !publication.appops_bound || !publication.public_binders_published {
            return Err(
                "PermissionPolicy Permission authority requires AppOps binding and published Permission Binders"
                    .to_owned(),
            );
        }
        if publication.permission_policy_permission_projection_released {
            return Err(
                "PermissionPolicy Permission authority was released more than once".to_owned(),
            );
        }
        if publication.system_ready != PermissionSystemReadyState::NotStarted {
            return Err(
                "PermissionPolicy Permission authority must be released before Permission systemReady"
                    .to_owned(),
            );
        }
        if !matches!(
            publication.permission_policy,
            PermissionPolicyAttachmentState::NotStarted
        ) {
            return Err(
                "PermissionPolicy Permission authority must precede PermissionPolicy attachment"
                    .to_owned(),
            );
        }
        publication.permission_policy_permission_projection_released = true;
        drop(publication);
        Ok(Arc::new(NativePermissionPolicyPermissionProjection {
            owner: Arc::clone(&self.binders.owner),
            runtime_listener: Arc::clone(&self.policy_runtime_permission_binding),
            carrier_default_grants: legacy.policy.clone(),
            package_boot: Arc::clone(&self.package_boot),
            publication: Arc::clone(&self.publication),
        }))
    }

    fn attached_permission_policy(&self) -> Result<Arc<NativePermissionPolicyService>, String> {
        let attachment = lock_unpoisoned(&self.publication).permission_policy.clone();
        match attachment {
            PermissionPolicyAttachmentState::Complete => {
                self.permission_policy_initialization.policy()
            }
            PermissionPolicyAttachmentState::NotStarted
            | PermissionPolicyAttachmentState::InProgress => {
                Err("PermissionPolicy attachment has not completed".to_owned())
            }
            PermissionPolicyAttachmentState::Failed(error) => {
                Err(format!("PermissionPolicy attachment failed: {error}"))
            }
        }
    }

    /// D05 Storage attachment. It is intentionally independent of `system_ready`: only live
    /// soft-restricted evaluation needs it, and absence there fails closed in the concrete owner.
    pub fn attach_permission_policy_storage_authority(
        &self,
        authority: Arc<dyn PermissionPolicyStorageAuthority>,
    ) -> Result<(), String> {
        self.attached_permission_policy()?
            .attach_storage_authority(authority)
    }

    /// D05 Settings attachment for the package receiver's USER_SETUP_COMPLETE read.
    pub fn attach_permission_policy_setup_complete_authority(
        &self,
        authority: Arc<dyn PermissionPolicySetupCompleteAuthority>,
    ) -> Result<(), String> {
        self.attached_permission_policy()?
            .attach_setup_complete_authority(authority)
    }

    /// D04 late ATMS attachment; the service has no local activity-interceptor substitute.
    pub fn attach_permission_policy_activity_task_authority(
        &self,
        authority: Arc<dyn PermissionPolicyActivityTaskAuthority>,
    ) -> Result<(), String> {
        self.attached_permission_policy()?
            .attach_activity_task_authority(authority)
    }

    /// D06 late Telephony attachment; carrier and multi-SIM callbacks remain with Telephony.
    pub fn attach_permission_policy_telephony_authority(
        &self,
        authority: Arc<dyn PermissionPolicyTelephonyAuthority>,
    ) -> Result<(), String> {
        self.attached_permission_policy()?
            .attach_telephony_authority(authority)
    }

    /// SystemService user lifecycle delivery for the attached PermissionPolicy owner.
    pub fn permission_policy_on_user_starting(&self, user_id: u32) -> Result<(), String> {
        self.attached_permission_policy()?.on_user_starting(user_id)
    }

    /// SystemService user lifecycle delivery for the attached PermissionPolicy owner.
    pub fn permission_policy_on_user_stopping(&self, user_id: u32) -> Result<(), String> {
        self.attached_permission_policy()?.on_user_stopping(user_id)
    }

    /// API-34 `PHASE_ACTIVITY_MANAGER_READY` delivery. Missing D04 authority remains explicit.
    pub fn permission_policy_on_activity_manager_ready(&self) -> Result<(), String> {
        self.attached_permission_policy()?
            .on_activity_manager_ready()
    }

    /// API-34 `PHASE_DEVICE_SPECIFIC_SERVICES_READY` delivery. Missing D06 authority is explicit.
    pub fn permission_policy_on_device_specific_services_ready(&self) -> Result<(), String> {
        self.attached_permission_policy()?
            .on_device_specific_services_ready()
    }

    /// API-34 `PHASE_BOOT_COMPLETED` delivery.
    pub fn permission_policy_on_boot_completed(&self) -> Result<(), String> {
        self.attached_permission_policy()?.on_boot_completed()
    }

    /// Retains the existing Permission owner for later AppOps management queries. This does
    /// not read metadata, publish a service, complete readiness, or bind the reverse edge.
    /// The remaining management adapter must still follow each original call-time lookup.
    pub fn appops_management_projection(&self) -> PermissionAppOpsAdapter {
        self.appops.clone()
    }

    /// Returns private injection endpoints after restored Package/Permission state is visible to
    /// AMS. They are deliberately not ServiceManager services. AppOps trust queries use the
    /// original Context PermissionManager, not these private injection endpoints.
    pub fn private_binders(&self) -> Result<NativePermissionPrivateBinders, String> {
        self.boot_and_ams_ready()?;
        let mut publication = lock_unpoisoned(&self.publication);
        if !publication.appops_bound {
            return Err(
                "Permission private Binders require the completed AppOps reverse capability"
                    .to_owned(),
            );
        }
        if publication.private_binders_released {
            return Err("Permission private Binders were already released".to_owned());
        }
        if publication.public_binders_released {
            return Err(
                "Permission private Binders cannot follow public Binder release".to_owned(),
            );
        }
        publication.private_binders_released = true;
        drop(publication);
        Ok(self.private_binders.clone())
    }

    /// Releases the exact Permission dependencies for the real PermissionController app image.
    ///
    /// This is a one-shot construction handoff, not ServiceManager publication. It follows the
    /// early AppOps attribution handoff and successful registration of all public Permission
    /// services, so the image cannot receive a live-looking private backend paired with an
    /// unpublished or different `permissionmgr` authority. A concurrent or failed
    /// `systemReady` attempt is also rejected; D05's later policy attachment is not made a D03
    /// app-image construction prerequisite.
    pub fn permission_controller_process_binders(
        &self,
    ) -> Result<NativePermissionControllerProcessBinders, String> {
        self.boot_and_ams_ready()?;
        self.appops_binding.ensure_bound()?;
        let mut publication = lock_unpoisoned(&self.publication);
        if !publication.appops_bound {
            return Err(
                "PermissionController handoff requires the completed AppOps reverse capability"
                    .to_owned(),
            );
        }
        if !publication.private_binders_released {
            return Err(
                "PermissionController handoff requires the early private Binder handoff".to_owned(),
            );
        }
        if !publication.public_binders_published {
            return Err(
                "PermissionController handoff requires published Permission Binders".to_owned(),
            );
        }
        match &publication.system_ready {
            PermissionSystemReadyState::NotStarted | PermissionSystemReadyState::Complete => {}
            PermissionSystemReadyState::InProgress => {
                return Err("PermissionController handoff raced Permission systemReady".to_owned())
            }
            PermissionSystemReadyState::Failed(error) => {
                return Err(format!(
                    "PermissionController handoff followed failed Permission systemReady: {error}"
                ))
            }
        }
        if publication.permission_controller_process_binders_released {
            return Err("PermissionController process Binders were already released".to_owned());
        }
        publication.permission_controller_process_binders_released = true;
        drop(publication);
        // No publication lock crosses Package identity lookup or Binder allocation. A failed
        // one-shot handoff remains an error; no partially initialized endpoint is returned.
        let factory = lock_unpoisoned(&self.permission_controller_process_binders_factory)
            .take().ok_or_else(|| "PermissionController Binder factory was already consumed".to_owned())?;
        factory()
    }

    /// PMS's constructor queries the same PermissionManager while resolving its instant
    /// installer, after legacy/runtime recovery and scan declarations but before AMS's
    /// UID-source attachment. This is only the existing query surface, not a second owner or
    /// a live install/uninstall capability; the later lifecycle/publication gates are unchanged.
    pub fn package_constructor_permission_source(
        &self,
    ) -> Result<Arc<dyn crate::native_permission_client::PackageInfoPermissionSource>, String> {
        if !self.package_boot.is_restored() {
            return Err("Permission Package declaration/runtime restore has not completed".to_owned());
        }
        Ok(Arc::new(self.package.clone()))
    }

    /// Returns Package's lifecycle adapter only after Package scan/recovery and AMS attachment.
    pub fn package_lifecycle_adapter(&self) -> Result<PermissionPackageAdapter, String> {
        self.boot_and_ams_ready()?;
        Ok(self.package.clone())
    }

    /// Returns the narrow two-phase Permission endpoint attached to Package's ordinary-uninstall
    /// transaction. Every begin call rechecks the irreversible boot/AMS lifecycle gate.
    pub fn package_uninstall_permission_projection(
        &self,
    ) -> Arc<dyn PackageUninstallPermissionEffects> {
        Arc::new(PermissionPackageUninstallProjection {
            package: self.package.clone(),
            package_boot: Arc::clone(&self.package_boot),
            publication: Arc::clone(&self.publication),
        })
    }

    /// Returns Permission's raw install-request converter only after Package-policy boot facts,
    /// restored Permission state, and the AMS source edge are ready.
    pub fn package_install_request_builder(
        &self,
    ) -> Result<NativePermissionPackageInstallRequestBuilder, String> {
        self.boot_and_ams_ready()?;
        Ok(self.package_install_request_builder.clone())
    }

    /// Returns the one live Permission/AppOps lifecycle projection used by Package installs.
    pub fn package_install_projection(&self) -> PermissionPackageInstallProjection {
        PermissionPackageInstallProjection {
            package_boot: Arc::clone(&self.package_boot),
            publication: Arc::clone(&self.publication),
            appops_binding: Arc::clone(&self.appops_binding),
        }
    }

    /// Returns AMS's lifecycle adapter only after its UID source observes restored state.
    pub fn activity_manager_lifecycle_adapter(
        &self,
    ) -> Result<PermissionActivityManagerAdapter, String> {
        self.boot_and_ams_ready()?;
        Ok(self.activity_manager.clone())
    }

    /// Returns the restored Permission state consumed by AMS broadcast policy.
    ///
    /// `complete_package_boot` has already attached this exact object to AMS's component-
    /// permission authority.  The component-owner phase only retains the same state for its
    /// remaining Permission-owned broadcast decisions and must not attach a second source.
    pub fn activity_manager_broadcast_permission_source(
        &self,
    ) -> Result<Arc<NativeUidPermissionSource>, String> {
        self.boot_and_ams_ready()?;
        Ok(Arc::clone(&self.uid_permission_source))
    }

    /// Returns a live Permission projection for DomainVerification and Package's domain verifier
    /// selection path.
    ///
    /// The returned handle can be retained across later lifecycle phases, but every operation
    /// performs the shared restore/AMS gate itself.  Integration must adapt it at the existing
    /// DomainVerification and Package trait boundaries; Permission intentionally does not depend
    /// on either consumer crate or publish a second Binder service.
    pub fn domain_verification_permission_projection(
        &self,
    ) -> PermissionDomainVerificationProjection {
        PermissionDomainVerificationProjection {
            uid_permissions: Arc::clone(&self.uid_permission_source),
            component_permissions: Arc::clone(&self.ams_permission_authority),
            package_boot: Arc::clone(&self.package_boot),
            publication: Arc::clone(&self.publication),
        }
    }

    /// Returns the live raw Permission projection consumed by SettingsProvider's V2 host table.
    ///
    /// The handle may be retained for the provider lifetime, but every operation rechecks the
    /// same irreversible restore/AMS attachment state and reads the current Package/Permission
    /// authorities. Integration must not wrap it in another cache or permission policy layer.
    pub fn settings_provider_permission_projection(&self) -> PermissionSettingsProviderProjection {
        PermissionSettingsProviderProjection {
            component_permissions: Arc::clone(&self.ams_permission_authority),
            package_boot: Arc::clone(&self.package_boot),
            publication: Arc::clone(&self.publication),
        }
    }

    /// Returns the live Permission/AppOps projection retained by CrossProfileApps.
    /// PermissionChecker preflight now goes through its original Context-owned manager.
    ///
    /// The returned handle shares the existing Permission/AppOps lifecycle state and performs
    /// its own fail-closed check on every operation.  Integration adapts it to
    /// `CrossProfileAppsPermissionSource`; no profile policy, Package fact, AppOps mode, or
    /// second Permission state is introduced here.
    pub fn cross_profile_apps_permission_projection(&self) -> PermissionCrossProfileAppsProjection {
        PermissionCrossProfileAppsProjection {
            component_permissions: Arc::clone(&self.ams_permission_authority),
            appops_binding: Arc::clone(&self.appops_binding),
            package_boot: Arc::clone(&self.package_boot),
            publication: Arc::clone(&self.publication),
            appops: self.appops.clone(),
        }
    }

    fn boot_and_ams_ready(&self) -> Result<(), String> {
        ensure_permission_boot_and_ams_ready(&self.package_boot, &self.publication)
    }

    /// Checks prerequisites for releasing the two public Binder objects without changing phase
    /// state. Actual ServiceManager publication remains a separate host action.
    pub fn publication_readiness(&self) -> Result<(), String> {
        self.boot_and_ams_ready()?;
        if self
            .runtime_persistence_projection
            .lock()
            .map_err(|_| {
                "Permission runtime-permission persistence projection lock poisoned".to_owned()
            })?
            .is_some()
        {
            return Err(
                "Permission publication is blocked until Package Settings consumes the sole runtime-permission grant projection"
                    .to_owned(),
            );
        }
        self.appops_binding.ensure_bound()?;
        let publication = lock_unpoisoned(&self.publication);
        if !publication.appops_bound {
            return Err("Permission AppOps reverse capability is not complete".to_owned());
        }
        if !publication.private_binders_released {
            return Err("Permission private Binders have not been released".to_owned());
        }
        Ok(())
    }

    /// Releases the only Binder set which the system-server host may register, after all
    /// construction dependencies are complete.
    ///
    /// The host must register these exactly in `PERMISSION_SERVICE_PUBLICATION_ORDER`, then call
    /// [`Self::mark_public_binders_published`] only after both `add_service` calls succeed.
    /// Releasing the Binder objects alone never satisfies Permission's system-ready gate.
    pub fn published_binders(&self) -> Result<NativePermissionPublishedBinders, String> {
        self.publication_readiness()?;
        let mut publication = lock_unpoisoned(&self.publication);
        match &publication.system_ready {
            PermissionSystemReadyState::NotStarted => {}
            PermissionSystemReadyState::InProgress => {
                return Err("Permission public Binder release raced systemReady".to_owned())
            }
            PermissionSystemReadyState::Complete => {
                return Err("Permission public Binder release followed systemReady".to_owned())
            }
            PermissionSystemReadyState::Failed(error) => {
                return Err(format!(
                    "Permission public Binder release followed failed systemReady: {error}"
                ))
            }
        }
        if publication.public_binders_released {
            return Err("Permission public Binders were already released".to_owned());
        }
        publication.public_binders_released = true;
        drop(publication);
        Ok(NativePermissionPublishedBinders {
            permission_manager: self.binders.permission_manager.clone(),
            permission_checker: self.binders.permission_checker.clone(),
        })
    }

    /// Records successful publication of PermissionManagerService.create's two Binders.
    ///
    /// The system-server host must invoke this immediately after registering `permissionmgr`
    /// and `permission_checker` in
    /// `PERMISSION_SERVICE_PUBLICATION_ORDER`. Permission deliberately does not look them up
    /// again: doing so would create a second authority path. Omitting this acknowledgement leaves
    /// [`Self::system_ready`] fail-closed.
    pub fn mark_public_binders_published(&self) -> Result<(), String> {
        let mut publication = lock_unpoisoned(&self.publication);
        match &publication.system_ready {
            PermissionSystemReadyState::NotStarted => {}
            PermissionSystemReadyState::InProgress => {
                return Err("Permission Binder publication raced systemReady".to_owned())
            }
            PermissionSystemReadyState::Complete => {
                return Err("Permission Binder publication followed systemReady".to_owned())
            }
            PermissionSystemReadyState::Failed(error) => {
                return Err(format!(
                    "Permission Binder publication followed failed systemReady: {error}"
                ))
            }
        }
        if !publication.public_binders_released {
            return Err(
                "Permission Binder publication requires released public Binder objects".to_owned(),
            );
        }
        if publication.public_binders_published {
            return Err("Permission Binder publication was marked more than once".to_owned());
        }
        publication.public_binders_published = true;
        Ok(())
    }

    /// Performs API-34 `PermissionManagerServiceImpl.onSystemReady` once.
    ///
    /// SystemServer calls Package's `systemReady` after `PermissionPolicyService` starts. That
    /// path has already finished the Package boot scan and UserManager's boot restoration; it has
    /// published the three Permission services, attached the real AppOps capability, and started
    /// the real PermissionPolicy initialization owner. D05 Storage remains a separate live
    /// soft-restriction gate. It must *not* wait for AMS/AppOps
    /// `systemReady`: AOSP reaches this Permission phase before `UserController.onSystemReady`
    /// and `AppOpsService.systemReady`.
    ///
    /// This constructs the PermissionControllerManager at the end of the pass. Its connector
    /// remains lazy, matching API 34; the real app-process Binder route must already have been
    /// attached through the owner-specific factory and cannot be replaced with a local default.
    pub fn system_ready(&self) -> Result<(), String> {
        {
            let mut publication = lock_unpoisoned(&self.publication);
            match &publication.system_ready {
                PermissionSystemReadyState::NotStarted => {
                    publication.system_ready = PermissionSystemReadyState::InProgress;
                }
                PermissionSystemReadyState::InProgress => {
                    return Err("Permission systemReady is already running".to_owned())
                }
                PermissionSystemReadyState::Complete => {
                    return Err("Permission systemReady was invoked more than once".to_owned())
                }
                PermissionSystemReadyState::Failed(error) => {
                    return Err(format!("Permission systemReady previously failed: {error}"))
                }
            }
        }

        let result = self.system_ready_inner();
        let mut publication = lock_unpoisoned(&self.publication);
        publication.system_ready = match &result {
            Ok(()) => PermissionSystemReadyState::Complete,
            Err(error) => PermissionSystemReadyState::Failed(error.clone()),
        };
        result
    }

    fn system_ready_inner(&self) -> Result<(), String> {
        self.boot_and_ams_ready()?;
        self.appops_binding.ensure_bound()?;
        {
            let publication = lock_unpoisoned(&self.publication);
            if !publication.appops_bound {
                return Err("Permission systemReady requires AppOps reverse capability".to_owned());
            }
            if !publication.public_binders_published {
                return Err(
                    "Permission systemReady requires successful public Binder publication"
                        .to_owned(),
                );
            }
            match &publication.permission_policy {
                PermissionPolicyAttachmentState::Complete => {}
                PermissionPolicyAttachmentState::NotStarted
                | PermissionPolicyAttachmentState::InProgress => {
                    return Err(
                        "Permission systemReady requires the started real PermissionPolicy owner"
                            .to_owned(),
                    )
                }
                PermissionPolicyAttachmentState::Failed(error) => {
                    return Err(format!(
                        "Permission systemReady requires PermissionPolicy whose attachment failed: {error}"
                    ))
                }
            }
        }
        // PermissionPolicyService starts immediately before PackageManagerService.systemReady in
        // API 34. Its initialized callback is therefore a required real edge, not a default.
        // Do not use the D05 soft-restriction binding here: Storage is not a replacement for
        // PermissionPolicyInternal and a missing Storage attachment must not fabricate a
        // different system-ready order.
        self.permission_policy_initialization.ensure_bound()?;
        self.package_boot.finalize_system_ready(|| {
            self.permission_policy_initialization
                .set_on_initialized_callback(Arc::new(NativePermissionPolicyInitializedCallback {
                    package_boot: Arc::downgrade(&self.package_boot),
                }))
                .map_err(|error| {
                    format!("PermissionPolicy initialized callback registration failed: {error}")
                })
        })?;

        // PermissionManagerServiceImpl constructs this client last in onSystemReady, after the
        // final updateAllPermissions pass. PermissionPolicyService has already acquired the
        // one process-shared `android.perm` Handler in onStart; this deliberately reuses that
        // singleton and never creates, quits, or replaces a second thread.
        let factory = lock_unpoisoned(&self.runtime_permission_controller_factory)
            .clone()
            .ok_or_else(|| {
                "Permission systemReady requires the real PermissionControllerManager factory"
                    .to_owned()
            })?;
        let permission_thread = PermissionThread::process_shared().map_err(|error| {
            format!("android.perm start failed at Permission systemReady: {error}")
        })?;
        let manager = factory
            .create(permission_thread.handler())
            .map_err(|error| format!("PermissionControllerManager construction failed: {error}"))?;
        let callback_executor: Arc<dyn Executor> = Arc::new(permission_thread.executor());
        self.package
            .attach_runtime_permission_controller_manager(manager, callback_executor)
            .map_err(|error| {
                format!("PermissionControllerManager owner attachment failed: {error}")
            })
    }

    /// Exposes the dedicated PermissionManager thread only for topology inspection.
    pub fn permission_manager_thread_id(&self) -> i32 {
        self.permission_manager_thread.thread_id()
    }

    /// Drains PermissionManager's asynchronous AMS/Package effect diagnostics.
    pub fn drain_permission_manager_diagnostics(&self) -> Vec<PermissionManagerThreadDiagnostic> {
        self.permission_manager_thread.drain_diagnostics()
    }

    /// Drains failures from the actual FgThread listener adapter.
    pub fn drain_permission_change_diagnostics(&self) -> Vec<PermissionChangeDiagnostic> {
        self.permission_change_queue.drain_diagnostics()
    }

    /// Stops only Permission-owned Handler adapters during orderly process teardown. It never
    /// quits Package's `android.bg` persistence handlers, FgThread, process-main, or
    /// `android.perm`; the owned
    /// PermissionManager ServiceThread remains process-lifetime, as in AOSP system_server.
    pub fn detach_shared_queues(&self) {
        self.permission_change_queue.quit();
        if let Ok(policy) = self.permission_policy_initialization.policy() {
            policy.detach_shared_queues();
        }
    }
}

// This projection retains only the existing Permission store. It has no Package back-reference,
// independent registry, writer, queue or thread, and is installed before boot reconciliation.
struct NativeLegacyPermissionSettingsSource(Arc<RwLock<PermissionStore>>);

impl crate::native_package_service::PackageLegacyPermissionsSource for NativeLegacyPermissionSettingsSource {
    fn legacy_permissions(
        &self, trees: bool,
    ) -> Result<Vec<crate::native_package_service::PackageLegacyPermissionRecord>, String> {
        let store = self.0.read().map_err(|_| "Permission legacy registry lock poisoned".to_owned())?;
        let project = |definition: &crate::native_permission_state::state::PermissionDefinition| {
            crate::native_package_service::PackageLegacyPermissionRecord {
                name: definition.name().to_owned(),
                package_name: Some(definition.package_name().to_owned()),
                protection_level: definition.protection_level(),
                dynamic: definition.permission_type() == crate::native_permission_state::state::PermissionType::Dynamic,
                icon: definition.icon(),
                label: definition.non_localized_label().map(str::to_owned),
            }
        };
        Ok(if trees { store.registry().permission_trees().map(project).collect() }
            else { store.registry().permissions().map(project).collect() })
    }
}

mod default_permission_resource_ids {
    include!(concat!(env!("OUT_DIR"), "/default_permission_resource_ids.rs"));
}

struct NativeLegacyPermissionEnvironment {
    feature: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionFeatureQuery>,
    string: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionStringQuery>,
    boolean: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionBooleanQuery>,
    browser: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionBrowserQuery>,
    package_info: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionPackageQuery>,
    packages: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionPackagesQuery>,
    services: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionServicesQuery>,
    activity: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionActivityQuery>,
    controller: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionControllerQuery>,
    provider: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionProviderQuery>,
    user_package_manager: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionContextFactory>,
    splits: Arc<crate::native_permission_manager::legacy_service::DefaultPermissionSplitQuery>,
    package: Arc<dyn PermissionPackageAuthority>,
    default_packages: Arc<PackageSnapshotAuthority>,
    appops: Arc<PermissionAppOpsBinding>,
    device_policy: Arc<dyn PermissionDeviceIdentifierAccess>,
}

fn project_default_permission_package(package: native_framework::native_package_client::DefaultPermissionPackage)
    -> binder::Result<(String, crate::native_permission_client::DefaultPermissionPackageFacts)> {
            let app_id = u32::try_from(package.appId).map_err(|_| binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_ARGUMENT, Some("Negative Package appId")))?;
            Ok((package.packageName, crate::native_permission_client::DefaultPermissionPackageFacts {
                app_id, target_sdk_version: package.targetSdkVersion,
                requested_permissions: package.requestedPermissions.unwrap_or_default().into_iter().flatten().collect(),
                updated_system_app: package.updatedSystemApp, system: package.system,
                privileged: package.privileged, persistent: package.persistent,
                platform_signed: package.platformSigned,
            }))
}

impl LegacyPermissionEnvironment for NativeLegacyPermissionEnvironment {
    fn default_permission_controller_package(&self) -> binder::Result<String> {
        (self.controller)()
    }
    fn default_permission_provider_package(&self, authority: &str, user: u32)
        -> binder::Result<Option<String>> {
        (self.provider)(authority, user)
    }

    fn default_permission_activity_component(&self, action: &str, categories: &[String],
        data_uri: Option<&str>, mime_type: Option<&str>, package_name: Option<&str>, user: u32)
        -> binder::Result<Option<String>> {
        (self.activity)(action, categories, data_uri, mime_type, package_name, user)
    }

    fn default_permission_service_packages(&self, action: &str, default_category: bool, user: u32)
        -> binder::Result<Vec<String>> {
        (self.services)(action, default_category, user)
    }

    fn default_permission_configured_package(
        &self, kind: crate::native_permission_manager::legacy_service::DefaultPermissionConfiguredPackage,
    ) -> Result<String, String> {
        use crate::native_permission_manager::legacy_service::DefaultPermissionConfiguredPackage::*;
        let id = match kind {
            SearchSelector => default_permission_resource_ids::CONFIG_DEFAULTSEARCHSELECTORPACKAGENAME,
            CaptivePortalLogin => default_permission_resource_ids::CONFIG_DEFAULTCAPTIVEPORTALLOGINPACKAGENAME,
            DockManager => default_permission_resource_ids::CONFIG_DEFAULTDOCKMANAGERPACKAGENAME,
        };
        (self.string)(id)
    }

    fn default_permission_tracker_needs_permissions(&self) -> Result<bool, String> {
        (self.boolean)(default_permission_resource_ids::CONFIG_TRACKERAPPNEEDSPERMISSIONS)
    }

    fn default_permission_is_low_ram_device(&self) -> Result<bool, String> {
        native_framework::native_activity_manager_framework_client::is_low_ram_device_static()
    }

    fn default_permission_known_packages(
        &self, kind: crate::native_package_service::PackageKnownPackage,
    ) -> Result<Vec<String>, String> {
        // Do not reuse the protection-flags reconciliation snapshot: each original policy
        // query reads the current Computer and keeps its configured-name order/duplicates.
        self.default_packages.permission_known_package_names(kind)
    }

    fn default_permission_browser_package(&self, user_id: u32) -> binder::Result<Option<String>> {
        (self.browser)(user_id)
    }

    fn default_permission_packages(&self)
        -> binder::Result<Vec<(String, crate::native_permission_client::DefaultPermissionPackageFacts)>> {
        (self.packages)()?.into_iter().map(project_default_permission_package).collect()
    }

    fn default_permission_is_platform_signed(&self, package_name: &str) -> Result<bool, String> {
        self.default_packages.default_permission_is_platform_signed(package_name)
    }

    fn default_permission_is_resolve_activity_component(&self, package_name: &str, class_name: &str)
        -> Result<bool, String> {
        self.default_packages.default_permission_is_resolve_activity_component(package_name, class_name)
    }

    fn default_permission_splits(&self) -> binder::Result<Vec<(String, Vec<String>, i32)>> {
        (self.splits)()
    }

    fn default_permission_user_package_manager(&self, user_id: u32)
        -> binder::Result<Option<native_framework::native_context_abi::PackageManagerRef>>
    {
        (self.user_package_manager)(user_id)
    }

    fn default_permission_disabled_system_package_name(&self, package_name: &str) -> Result<Option<String>, String> {
        self.default_packages.default_permission_disabled_system_package_name(package_name)
    }

    fn default_permission_has_system_feature(&self, name: &str, version: i32) -> binder::Result<bool> {
        (self.feature)(name, version)
    }

    fn default_permission_package_facts(
        &self,
        package_name: &str,
    ) -> binder::Result<Option<(String, crate::native_permission_client::DefaultPermissionPackageFacts)>> {
        (self.package_info)(package_name)?.map(project_default_permission_package).transpose()
    }

    fn package_uid(&self, package_name: &str, user_id: u32) -> Result<Option<u32>, String> {
        self.package.permission_package_uid(package_name, user_id)
    }

    fn package_target_sdk(&self, package_name: &str, user_id: u32) -> Result<Option<i32>, String> {
        self.package
            .permission_package_target_sdk(package_name, user_id)
    }

    fn note_op(
        &self,
        op_name: &str,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        message: Option<&str>,
    ) -> Result<i32, String> {
        self.appops
            .note_op(op_name, uid, package_name, attribution_tag, message)
    }

    fn has_device_identifier_access(
        &self,
        package_name: &str,
        pid: i32,
        uid: u32,
    ) -> Result<bool, String> {
        self.device_policy
            .has_device_identifier_access(package_name, pid, uid)
    }
}
