// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PermissionController's Android 14 one-time permission timeout semantics.
//!
//! The planner is synchronous because `PermissionControllerService` dispatches this on a Binder
//! thread. It emits owner-specific Permission, AppOps, stats, location-warning, and one-time
//! session effects; it does not introduce a replacement Handler, executor, or worker thread.

#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;
#[cfg(native_services_image)]
use native_framework::native_binder_process;

#[cfg(not(native_services_image))]
extern crate self as native_permission_controller_one_time;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

#[cfg(target_os = "android")]
pub mod app_policy;
#[cfg(target_os = "android")]
pub mod binder_clients;
#[cfg(target_os = "android")]
pub mod binder_service;
#[cfg(all(target_os = "android", not(native_permission_controller_app)))]
pub mod controller_manager;
pub mod runtime_backup;
pub mod permission_mapping;
pub mod service;

const PER_USER_RANGE: u32 = 100_000;

/// `PermissionInfo.PROTECTION_MASK_BASE`.
pub const PROTECTION_MASK_BASE: u32 = 0x0f;
/// `PermissionInfo.PROTECTION_DANGEROUS`.
pub const PROTECTION_DANGEROUS: u32 = 1;
/// `PermissionInfo.FLAG_REMOVED`.
pub const PERMISSION_INFO_FLAG_REMOVED: u32 = 1 << 1;
/// `PermissionInfo.FLAG_HARD_RESTRICTED`.
pub const PERMISSION_INFO_FLAG_HARD_RESTRICTED: u32 = 1 << 2;
/// `PermissionInfo.FLAG_SOFT_RESTRICTED`.
pub const PERMISSION_INFO_FLAG_SOFT_RESTRICTED: u32 = 1 << 3;

/// `PackageManager.FLAG_PERMISSION_USER_SET`.
pub const FLAG_PERMISSION_USER_SET: u32 = 1 << 0;
/// `PackageManager.FLAG_PERMISSION_USER_FIXED`.
pub const FLAG_PERMISSION_USER_FIXED: u32 = 1 << 1;
/// `PackageManager.FLAG_PERMISSION_POLICY_FIXED`.
pub const FLAG_PERMISSION_POLICY_FIXED: u32 = 1 << 2;
/// `PackageManager.FLAG_PERMISSION_REVOKED_COMPAT`.
pub const FLAG_PERMISSION_REVOKED_COMPAT: u32 = 1 << 3;
/// `PackageManager.FLAG_PERMISSION_SYSTEM_FIXED`.
pub const FLAG_PERMISSION_SYSTEM_FIXED: u32 = 1 << 4;
/// `PackageManager.FLAG_PERMISSION_REVIEW_REQUIRED`.
pub const FLAG_PERMISSION_REVIEW_REQUIRED: u32 = 1 << 6;
/// Installer restricted-permission exemption.
pub const FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT: u32 = 1 << 11;
/// System restricted-permission exemption.
pub const FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT: u32 = 1 << 12;
/// Upgrade restricted-permission exemption.
pub const FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT: u32 = 1 << 13;
/// `PackageManager.FLAG_PERMISSION_ONE_TIME`.
pub const FLAG_PERMISSION_ONE_TIME: u32 = 1 << 16;
/// `PackageManager.FLAG_PERMISSION_AUTO_REVOKED`.
pub const FLAG_PERMISSION_AUTO_REVOKED: u32 = 1 << 17;
/// `PackageManager.FLAG_PERMISSION_SELECTED_LOCATION_ACCURACY`.
pub const FLAG_PERMISSION_SELECTED_LOCATION_ACCURACY: u32 = 1 << 19;

/// `AppOpsManager.MODE_ALLOWED`.
pub const APP_OP_MODE_ALLOWED: i32 = 0;
/// `AppOpsManager.MODE_IGNORED`.
pub const APP_OP_MODE_IGNORED: i32 = 1;
/// `AppOpsManager.MODE_FOREGROUND`.
pub const APP_OP_MODE_FOREGROUND: i32 = 4;

/// Exact PackageManager revoke reason used by Android 14 PermissionController.
pub const ONE_TIME_PERMISSION_REVOKED_REASON: &str = "one-time permission revoked";

const FLAGS_PERMISSION_RESTRICTION_ANY_EXEMPT: u32 = FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT
    | FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT
    | FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT;
const PERSIST_FLAGS_BASE_MASK: u32 = FLAG_PERMISSION_USER_SET
    | FLAG_PERMISSION_USER_FIXED
    | FLAG_PERMISSION_REVOKED_COMPAT
    | FLAG_PERMISSION_POLICY_FIXED
    | FLAG_PERMISSION_ONE_TIME
    | FLAG_PERMISSION_AUTO_REVOKED
    | FLAG_PERMISSION_SELECTED_LOCATION_ACCURACY;

const GROUP_LOCATION: &str = "android.permission-group.LOCATION";
const GROUP_CAMERA: &str = "android.permission-group.CAMERA";
const GROUP_MICROPHONE: &str = "android.permission-group.MICROPHONE";
const ACCESS_FINE_LOCATION: &str = "android.permission.ACCESS_FINE_LOCATION";
const ACCESS_BACKGROUND_LOCATION: &str = "android.permission.ACCESS_BACKGROUND_LOCATION";

/// Package-owned facts returned for one installed package and Android user.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackagePermissionSnapshot {
    /// Exact package name retained by the UID-scoped one-time session.
    pub package_name: String,
    /// Full per-user Android UID.
    pub uid: u32,
    /// Application target SDK used by legacy runtime-permission behavior.
    pub target_sdk_version: i32,
    /// Requested permissions in PackageInfo declaration order, with duplicates removed.
    pub requested_permissions: Vec<String>,
}

/// Reconciled Permission and AppOps facts for one requested permission.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionSnapshot {
    /// Fully-qualified permission name.
    pub name: String,
    /// Package owning the reconciled permission definition.
    pub declaring_package: String,
    /// Manifest permission group before the canonical platform mapping.
    pub group: Option<String>,
    /// Package owning the resolved group, or `None` when the declared group is missing.
    pub group_declaring_package: Option<String>,
    /// Platform-only permission extending this permission to background access.
    pub background_permission: Option<String>,
    /// Complete `PermissionInfo.protectionLevel`.
    pub protection_level: u32,
    /// Complete reconciled `PermissionInfo.flags`; registry presence implies installed.
    pub definition_flags: u32,
    /// Current Permission grant state for the package UID.
    pub granted: bool,
    /// Current `PackageManager.FLAG_PERMISSION_*` state.
    pub flags: u32,
}

/// AppOps-owned permission mapping and raw UID mode.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpSnapshot {
    /// Permission whose AppOp mapping was requested.
    pub permission_name: String,
    /// AppOp name returned by `AppOpsManager.permissionToOp`.
    pub op: String,
    /// Raw UID mode observed for `op` and the package UID.
    pub mode: i32,
}

/// Location-owned exceptional grant policy used by the one-time check.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LocationPolicySnapshot {
    /// Groups forced false because the package is a provider or extra controller package.
    pub forced_false_one_time_groups: BTreeSet<String>,
}

/// One Permission-owner write mirroring `AppPermissionGroup.persistChanges`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionMutation {
    /// Permission being persisted.
    pub permission_name: String,
    /// Grant state observed while constructing the controller snapshot.
    pub expected_granted: bool,
    /// Complete permission flags observed while constructing the controller snapshot.
    pub expected_flags: u32,
    /// Desired grant state.
    pub granted: bool,
    /// Whether PackageManager may change the grant; system-fixed permissions set this false.
    pub write_grant: bool,
    /// Exact flag mask passed to `updatePermissionFlags`.
    pub flag_mask: u32,
    /// Exact masked flag values passed to `updatePermissionFlags`.
    pub flag_values: u32,
    /// Revoke reason, present on every group persist that can revoke a current grant.
    pub revoke_reason: &'static str,
}

/// One AppOps-owner UID mode transition in exact persist order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpMutation {
    /// AppOp string name.
    pub op: String,
    /// Raw mode observed immediately before this planned write.
    pub expected_mode: i32,
    /// Desired raw UID mode.
    pub mode: i32,
}

/// Follow-up one-time session decision made after one group persist.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SessionMutation {
    /// At least one granted permission remains marked one-time.
    Start,
    /// No granted one-time permission remains in this persisted group model.
    Stop,
}

/// One foreground or background `AppPermissionGroup.persistChanges` operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionPersistBatch {
    /// Effective PermissionController group name.
    pub group_name: String,
    /// Whether this batch represents the linked background subgroup.
    pub background: bool,
    /// Stats records emitted immediately before this batch.
    pub logs: Vec<OneTimeRevokeLog>,
    /// Permission writes in requested-permission order.
    pub permissions: Vec<PermissionMutation>,
    /// AppOp mode writes after permission and flag updates.
    pub app_ops: Vec<AppOpMutation>,
    /// Whether the stale background-location warning must be cancelled after this persist.
    pub cancel_location_warning: bool,
    /// Session start/stop call made at the end of this persist.
    pub session: SessionMutation,
}

/// One stats record emitted before a selected foreground group is revoked.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OneTimeRevokeLog {
    /// Session-wide request ID.
    pub request_id: i64,
    /// Full package UID.
    pub uid: u32,
    /// Package name.
    pub package_name: String,
    /// Granted foreground permission logged by Android 14.
    pub permission_name: String,
}

/// Complete ordered effect plan for one timeout Binder call.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct OneTimeTimeoutPlan {
    /// Ordered foreground/background batches, including each batch's immediately preceding logs.
    pub batches: Vec<PermissionPersistBatch>,
}

/// Invalid or internally inconsistent owner snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PlanningError {
    /// Two different facts used the same permission name.
    DuplicatePermission(String),
    /// AppOps returned more than one mapping for a permission.
    DuplicateAppOpPermission(String),
    /// A foreground/background permission requiring AppOps had no operation mapping.
    MissingAppOp(String),
}

impl fmt::Display for PlanningError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicatePermission(name) => {
                write!(formatter, "duplicate permission snapshot {name:?}")
            }
            Self::DuplicateAppOpPermission(name) => {
                write!(
                    formatter,
                    "duplicate AppOp snapshot for permission {name:?}"
                )
            }
            Self::MissingAppOp(name) => {
                write!(
                    formatter,
                    "permission {name:?} requires a missing AppOp mapping"
                )
            }
        }
    }
}

impl std::error::Error for PlanningError {}

/// Package-owner client used by the PermissionController Binder-thread consumer.
pub trait PackageOwnerClient: Send + Sync + 'static {
    /// Returns the installed package, UID, target SDK, and requested-permission order.
    fn one_time_package_snapshot(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<Option<PackagePermissionSnapshot>, String>;
}

/// Permission-owner client used by the PermissionController Binder-thread consumer.
pub trait PermissionOwnerClient: Send + Sync + 'static {
    /// Returns reconciled definitions and grant state for the exact Package-owned identity.
    fn one_time_permission_snapshot(
        &self,
        user_id: u32,
        app_id: u32,
        package_name: &str,
        permission_names: &[String],
    ) -> Result<Vec<PermissionSnapshot>, String>;

    /// Commits one foreground or background grant/flag batch for that exact package atomically.
    fn apply_one_time_permission_batch(
        &self,
        user_id: u32,
        app_id: u32,
        package_name: &str,
        mutations: &[PermissionMutation],
    ) -> Result<bool, String>;
}

/// AppOps-owner client used by the PermissionController Binder-thread consumer.
pub trait AppOpsOwnerClient: Send + Sync + 'static {
    /// Returns permission-to-op mappings and raw UID modes for this installed package.
    fn one_time_app_op_snapshot(
        &self,
        uid: u32,
        package_name: &str,
        permission_names: &[String],
    ) -> Result<Vec<AppOpSnapshot>, String>;

    /// Applies UID modes in the order emitted by `AppPermissionGroup.persistChanges`.
    fn apply_one_time_app_op_batch(
        &self,
        uid: u32,
        package_name: &str,
        mutations: &[AppOpMutation],
    ) -> Result<(), String>;
}

/// Location-owner client for provider/controller policy and warning cancellation.
pub trait LocationOwnerClient: Send + Sync + 'static {
    /// Returns only the exceptional one-time policy facts owned by Location.
    fn one_time_location_policy(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<LocationPolicySnapshot, String>;

    /// Cancels the stale background-location warning after a real revoke transition.
    fn cancel_background_location_warning(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<(), String>;
}

/// Native stats sink for one-time permission revoke records.
pub trait OneTimeStatsSink: Send + Sync + 'static {
    /// Writes one record. Stats failures are intentionally non-blocking like `StatsLog.write`.
    fn log_one_time_revoke(&self, record: &OneTimeRevokeLog);
}

/// DeviceConfig-owned values read each time Android starts a one-time session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OneTimeSessionParameters {
    /// Inactivity timeout in milliseconds.
    pub timeout_millis: i64,
    /// Grace period after all UID processes die.
    pub killed_delay_millis: i64,
}

/// PermissionController DeviceConfig client.
pub trait OneTimeSessionConfigSource: Send + Sync + 'static {
    /// Reads the current non-self-revocation session parameters.
    fn session_parameters(&self) -> Result<OneTimeSessionParameters, String>;
}

/// Permission-owner one-time session client.
pub trait OneTimeSessionClient: Send + Sync + 'static {
    /// Starts or tightens the package session with current controller parameters.
    fn start_session(
        &self,
        user_id: u32,
        package_name: &str,
        parameters: OneTimeSessionParameters,
    ) -> Result<(), String>;

    /// Stops the package session without producing another timeout callback.
    fn stop_session(&self, user_id: u32, package_name: &str) -> Result<(), String>;
}

/// Synchronous owner failure while serving one timeout Binder transaction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ExecutionError {
    /// Package snapshot query failed.
    Package(String),
    /// The package disappeared before the timeout was handled.
    UnknownPackage(String),
    /// Package returned a snapshot for a different package than the Binder request.
    PackageSnapshotMismatch {
        /// Package name supplied by the timeout producer.
        requested: String,
        /// Different package name returned by Package's snapshot.
        returned: String,
    },
    /// Package returned a full UID belonging to a different Android user.
    InvalidPackageUid {
        /// Android user selected by the component binding.
        user_id: u32,
        /// Full UID returned by Package for the requested package.
        uid: u32,
    },
    /// Permission snapshot or mutation failed.
    Permission(String),
    /// AppOps snapshot or mutation failed.
    AppOps(String),
    /// Location policy query or warning cancellation failed.
    Location(String),
    /// One-time session DeviceConfig read failed.
    SessionConfig(String),
    /// Permission one-time session mutation failed.
    Session(String),
    /// PermissionController could not obtain the callback's stats session ID.
    SessionId(String),
    /// The stats source returned `Constants.INVALID_SESSION_ID`.
    InvalidSessionId(i64),
    /// Owner snapshots could not form a valid Android permission-group model.
    Planning(PlanningError),
}

impl fmt::Display for ExecutionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Package(error) => write!(formatter, "Package owner: {error}"),
            Self::UnknownPackage(package_name) => {
                write!(formatter, "unknown package {package_name:?}")
            }
            Self::PackageSnapshotMismatch {
                requested,
                returned,
            } => write!(
                formatter,
                "Package owner returned {returned:?} for requested package {requested:?}"
            ),
            Self::InvalidPackageUid { user_id, uid } => {
                write!(
                    formatter,
                    "package UID {uid} is not in Android user {user_id}"
                )
            }
            Self::Permission(error) => write!(formatter, "Permission owner: {error}"),
            Self::AppOps(error) => write!(formatter, "AppOps owner: {error}"),
            Self::Location(error) => write!(formatter, "Location owner: {error}"),
            Self::SessionConfig(error) => write!(formatter, "one-time DeviceConfig: {error}"),
            Self::Session(error) => write!(formatter, "Permission session owner: {error}"),
            Self::SessionId(error) => write!(formatter, "one-time stats session ID: {error}"),
            Self::InvalidSessionId(session_id) => {
                write!(formatter, "invalid one-time stats session ID {session_id}")
            }
            Self::Planning(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for ExecutionError {}

/// Binder-thread executor preserving Android 14's per-group cross-owner effect order.
///
/// This consumer is entirely synchronous and creates no Handler, Looper, executor, or thread.
/// Production clients cross process boundaries through their owner-specific Binder interfaces.
pub struct OneTimeTimeoutExecutor {
    packages: Arc<dyn PackageOwnerClient>,
    permissions: Arc<dyn PermissionOwnerClient>,
    app_ops: Arc<dyn AppOpsOwnerClient>,
    location: Arc<dyn LocationOwnerClient>,
    stats: Arc<dyn OneTimeStatsSink>,
    session_config: Arc<dyn OneTimeSessionConfigSource>,
    sessions: Arc<dyn OneTimeSessionClient>,
    additional_platform_groups: Arc<permission_mapping::PermissionMapping>,
}

impl OneTimeTimeoutExecutor {
    /// Creates the real PermissionController consumer from explicit owner clients.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        packages: Arc<dyn PackageOwnerClient>,
        permissions: Arc<dyn PermissionOwnerClient>,
        app_ops: Arc<dyn AppOpsOwnerClient>,
        location: Arc<dyn LocationOwnerClient>,
        stats: Arc<dyn OneTimeStatsSink>,
        session_config: Arc<dyn OneTimeSessionConfigSource>,
        sessions: Arc<dyn OneTimeSessionClient>,
        additional_platform_groups: Arc<permission_mapping::PermissionMapping>,
    ) -> Self {
        Self {
            packages,
            permissions,
            app_ops,
            location,
            stats,
            session_config,
            sessions,
            additional_platform_groups,
        }
    }

    /// Handles one `notifyOneTimePermissionSessionTimeout` transaction on its Binder thread.
    pub fn execute(
        &self,
        user_id: u32,
        package_name: &str,
        request_id: i64,
    ) -> Result<OneTimeTimeoutPlan, ExecutionError> {
        let package = self.package_snapshot(user_id, package_name)?;
        self.execute_package(user_id, package, request_id)
    }

    /// Handles one production timeout after obtaining its stats session ID at the AOSP point.
    ///
    /// Android obtains the random ID only after Package has resolved the target and established
    /// that it declares at least one permission. This keeps an unknown package from consuming an
    /// otherwise observable stats ID and leaves no source-specific state in this executor.
    pub fn execute_with_session_id_source(
        &self,
        user_id: u32,
        package_name: &str,
        session_ids: &dyn service::OneTimeSessionIdSource,
    ) -> Result<OneTimeTimeoutPlan, ExecutionError> {
        let package = self.package_snapshot(user_id, package_name)?;
        if package.requested_permissions.is_empty() {
            return Ok(OneTimeTimeoutPlan::default());
        }
        let request_id = session_ids
            .next_session_id()
            .map_err(ExecutionError::SessionId)?;
        if request_id == service::INVALID_SESSION_ID {
            return Err(ExecutionError::InvalidSessionId(request_id));
        }
        self.execute_package(user_id, package, request_id)
    }

    fn package_snapshot(
        &self,
        user_id: u32,
        package_name: &str,
    ) -> Result<PackagePermissionSnapshot, ExecutionError> {
        let package = self
            .packages
            .one_time_package_snapshot(user_id, package_name)
            .map_err(ExecutionError::Package)?
            .ok_or_else(|| ExecutionError::UnknownPackage(package_name.to_owned()))?;
        if package.package_name != package_name {
            return Err(ExecutionError::PackageSnapshotMismatch {
                requested: package_name.to_owned(),
                returned: package.package_name,
            });
        }
        if package.uid / PER_USER_RANGE != user_id {
            return Err(ExecutionError::InvalidPackageUid {
                user_id,
                uid: package.uid,
            });
        }
        Ok(package)
    }

    fn execute_package(
        &self,
        user_id: u32,
        package: PackagePermissionSnapshot,
        request_id: i64,
    ) -> Result<OneTimeTimeoutPlan, ExecutionError> {
        if package.requested_permissions.is_empty() {
            return Ok(OneTimeTimeoutPlan::default());
        }
        let app_id = package.uid % PER_USER_RANGE;
        let permission_snapshots = self
            .permissions
            .one_time_permission_snapshot(
                user_id,
                app_id,
                &package.package_name,
                &package.requested_permissions,
            )
            .map_err(ExecutionError::Permission)?;
        // AppPermissionGroup.create's inner permission loop rejects non-runtime definitions
        // and legacy non-platform groups before permissionToOp/unsafeCheckOpRaw. Keep manifest
        // order: sorting or deduplicating here would change the observable query sequence.
        // Full per-group construction and AppOps-before-getPermissionFlags sequencing remain
        // separate from this eligibility step; the aggregate Permission snapshot is not that
        // original sequence.
        let app_op_permissions = package.requested_permissions.iter().filter(|name| {
            let Some(fact) = permission_snapshots.iter().find(|fact| fact.name == **name) else {
                return false;
            };
            if fact.protection_level & PROTECTION_MASK_BASE != PROTECTION_DANGEROUS {
                return false;
            }
            let additional = self.additional_platform_groups.group(name);
            let (_, _, declaring) = effective_group(fact, additional.as_ref());
            package.target_sdk_version > 22 || declaring == "android"
        }).cloned().collect::<Vec<_>>();
        let app_op_snapshots = self
            .app_ops
            .one_time_app_op_snapshot(
                package.uid,
                &package.package_name,
                &app_op_permissions,
            )
            .map_err(ExecutionError::AppOps)?;
        // `AppPermissionGroup.areRuntimePermissionsGranted()` enters LocationUtils only for a
        // location group. Do not make camera/microphone or unrelated timeout handling depend on
        // the Location owner being callable.
        let needs_location_policy = permission_snapshots.iter().any(|snapshot| {
            if snapshot.protection_level & PROTECTION_MASK_BASE != PROTECTION_DANGEROUS
                || snapshot.definition_flags & PERMISSION_INFO_FLAG_REMOVED != 0
            {
                return false;
            }
            let additional_group = self.additional_platform_groups.group(&snapshot.name);
            let (_, group_name, group_declaring_package) = effective_group(snapshot, additional_group.as_ref());
            group_name == GROUP_LOCATION
                && snapshot.flags & FLAG_PERMISSION_ONE_TIME != 0
                && (package.target_sdk_version > 22 || group_declaring_package == "android")
        });
        let location_policy = if needs_location_policy {
            self.location
                .one_time_location_policy(user_id, &package.package_name)
                .map_err(ExecutionError::Location)?
        } else {
            LocationPolicySnapshot::default()
        };
        let plan = self.additional_platform_groups.with_groups(|groups| plan_one_time_permission_timeout(
            &package,
            permission_snapshots,
            app_op_snapshots,
            &location_policy,
            groups,
            request_id,
        ))
        .map_err(ExecutionError::Planning)?;

        for batch in &plan.batches {
            for record in &batch.logs {
                self.stats.log_one_time_revoke(record);
            }
            self.permissions
                .apply_one_time_permission_batch(
                    user_id,
                    app_id,
                    &package.package_name,
                    &batch.permissions,
                )
                .map_err(ExecutionError::Permission)?;
            if !batch.app_ops.is_empty() {
                self.app_ops
                    .apply_one_time_app_op_batch(package.uid, &package.package_name, &batch.app_ops)
                    .map_err(ExecutionError::AppOps)?;
            }
            if batch.cancel_location_warning {
                self.location
                    .cancel_background_location_warning(user_id, &package.package_name)
                    .map_err(ExecutionError::Location)?;
            }
            match batch.session {
                SessionMutation::Start => {
                    // AppPermissionGroup.persistChanges: one try/finally covers BOTH Utils
                    // DeviceConfig reads and PermissionManager.startOneTimePermissionSession.
                    // Do not clear each client separately or extend clearance to stop/revoke.
                    #[cfg(target_os = "android")]
                    let _identity = native_binder_process::BinderCallingIdentity::clear();
                    let parameters = self
                        .session_config
                        .session_parameters()
                        .map_err(ExecutionError::SessionConfig)?;
                    self.sessions
                        .start_session(user_id, &package.package_name, parameters)
                        .map_err(ExecutionError::Session)?;
                }
                SessionMutation::Stop => self
                    .sessions
                    .stop_session(user_id, &package.package_name)
                    .map_err(ExecutionError::Session)?,
            }
        }
        Ok(plan)
    }
}

/// Plans Android 14 `onOneTimePermissionSessionTimeout` without performing cross-owner calls.
///
/// `additional_platform_groups` carries the runtime Health permission mapping installed by
/// PermissionController. Static API-34 platform permissions are mapped internally.
pub fn plan_one_time_permission_timeout(
    package: &PackagePermissionSnapshot,
    snapshots: Vec<PermissionSnapshot>,
    app_op_snapshots: Vec<AppOpSnapshot>,
    location_policy: &LocationPolicySnapshot,
    additional_platform_groups: &BTreeMap<String, String>,
    request_id: i64,
) -> Result<OneTimeTimeoutPlan, PlanningError> {
    let mut facts = BTreeMap::new();
    for snapshot in snapshots {
        let name = snapshot.name.clone();
        if facts.insert(name.clone(), snapshot).is_some() {
            return Err(PlanningError::DuplicatePermission(name));
        }
    }
    let mut app_ops_by_permission = BTreeMap::new();
    for snapshot in app_op_snapshots {
        let permission_name = snapshot.permission_name.clone();
        if app_ops_by_permission
            .insert(permission_name.clone(), snapshot)
            .is_some()
        {
            return Err(PlanningError::DuplicateAppOpPermission(permission_name));
        }
    }

    let mut models = BTreeMap::<String, PermissionModel>::new();
    let mut groups = Vec::<PermissionGroup>::new();
    let mut group_indices = BTreeMap::<String, usize>::new();
    let mut seen_requested = BTreeSet::new();

    for requested_name in &package.requested_permissions {
        if !seen_requested.insert(requested_name.clone()) {
            continue;
        }
        let Some(fact) = facts.get(requested_name) else {
            // AppPermissionGroup.create returns null when PermissionInfo lookup fails.
            continue;
        };
        if fact.protection_level & PROTECTION_MASK_BASE != PROTECTION_DANGEROUS
            || fact.definition_flags & PERMISSION_INFO_FLAG_REMOVED != 0
        {
            continue;
        }

        let (group_key, group_name, group_declaring_package) =
            effective_group(fact, additional_platform_groups.get(requested_name));
        if package.target_sdk_version <= 22 && group_declaring_package != "android" {
            continue;
        }
        let index = if let Some(index) = group_indices.get(&group_key).copied() {
            index
        } else {
            let index = groups.len();
            group_indices.insert(group_key, index);
            groups.push(PermissionGroup {
                name: group_name,
                all: Vec::new(),
                foreground: Vec::new(),
                background: Vec::new(),
            });
            index
        };
        groups[index].all.push(requested_name.clone());
        models.insert(
            requested_name.clone(),
            PermissionModel::from(fact, app_ops_by_permission.get(requested_name)),
        );
    }

    for group in &mut groups {
        link_background_permissions(group, &mut models);
        for name in &group.all {
            let permission = &models[name];
            if !visible_permission(permission, package.target_sdk_version) {
                continue;
            }
            if permission.foreground_permissions.is_empty() {
                group.foreground.push(name.clone());
            } else {
                group.background.push(name.clone());
            }
        }
    }

    let mut plan = OneTimeTimeoutPlan::default();
    let mut app_op_modes = app_ops_by_permission
        .values()
        .map(|snapshot| (snapshot.op.clone(), snapshot.mode))
        .collect::<BTreeMap<_, _>>();

    for group in groups {
        if group.foreground.is_empty()
            || !group
                .foreground
                .iter()
                .chain(group.background.iter())
                .any(|name| models[name].is_one_time())
        {
            continue;
        }

        let check_forced_false = location_policy
            .forced_false_one_time_groups
            .contains(&group.name);
        if !check_forced_false
            && group
                .foreground
                .iter()
                .chain(group.background.iter())
                .any(|name| models[name].granted && models[name].is_one_time())
        {
            let logs = group
                .foreground
                .iter()
                .filter_map(|name| {
                    models[name].granted.then(|| OneTimeRevokeLog {
                        request_id,
                        uid: package.uid,
                        package_name: package.package_name.clone(),
                        permission_name: name.clone(),
                    })
                })
                .collect();

            let one_time_granted_foreground = group
                .foreground
                .iter()
                .filter(|name| models[*name].granted && models[*name].is_one_time())
                .cloned()
                .collect::<Vec<_>>();
            let every_foreground_is_one_time =
                group.foreground.len() == one_time_granted_foreground.len();
            let mut cancel_location_warning = false;
            revoke_permissions(
                &one_time_granted_foreground,
                package.target_sdk_version,
                &mut models,
                &mut cancel_location_warning,
            );
            for name in &one_time_granted_foreground {
                let permission = models.get_mut(name).expect("selected permission exists");
                permission.flags &= !FLAG_PERMISSION_USER_SET;
                if !permission.granted && permission.flags & FLAG_PERMISSION_REVOKED_COMPAT != 0 {
                    permission.flags &= !FLAG_PERMISSION_REVOKED_COMPAT;
                }
            }

            let background_targets = if every_foreground_is_one_time {
                group.background.clone()
            } else {
                group
                    .background
                    .iter()
                    .filter(|name| models[*name].granted && models[*name].is_one_time())
                    .cloned()
                    .collect()
            };
            let mut background_cancel_location_warning = false;
            revoke_permissions(
                &background_targets,
                package.target_sdk_version,
                &mut models,
                &mut background_cancel_location_warning,
            );

            if !supports_one_time(&group.name) {
                clear_one_time(&group.foreground, &mut models);
            }
            plan.batches.push(persist_batch(
                &group,
                false,
                &group.foreground,
                logs,
                cancel_location_warning,
                check_forced_false,
                &mut models,
                &mut app_op_modes,
            )?);

            if !group.background.is_empty() {
                if !supports_one_time(&group.name) {
                    clear_one_time(&group.background, &mut models);
                }
                plan.batches.push(persist_batch(
                    &group,
                    true,
                    &group.background,
                    Vec::new(),
                    background_cancel_location_warning,
                    check_forced_false,
                    &mut models,
                    &mut app_op_modes,
                )?);
            }
        } else {
            // Android still persists selected groups when provider/controller policy makes the
            // as-one-time grant check false.
            if !supports_one_time(&group.name) {
                clear_one_time(&group.foreground, &mut models);
            }
            plan.batches.push(persist_batch(
                &group,
                false,
                &group.foreground,
                Vec::new(),
                false,
                check_forced_false,
                &mut models,
                &mut app_op_modes,
            )?);
            if !group.background.is_empty() {
                if !supports_one_time(&group.name) {
                    clear_one_time(&group.background, &mut models);
                }
                plan.batches.push(persist_batch(
                    &group,
                    true,
                    &group.background,
                    Vec::new(),
                    false,
                    check_forced_false,
                    &mut models,
                    &mut app_op_modes,
                )?);
            }
        }
    }
    Ok(plan)
}

#[derive(Clone)]
struct PermissionModel {
    name: String,
    background_permission: Option<String>,
    foreground_permissions: Vec<String>,
    definition_flags: u32,
    original_granted: bool,
    original_flags: u32,
    granted: bool,
    flags: u32,
    app_op: Option<String>,
    app_op_allowed: bool,
}

impl PermissionModel {
    fn from(snapshot: &PermissionSnapshot, app_op: Option<&AppOpSnapshot>) -> Self {
        Self {
            name: snapshot.name.clone(),
            background_permission: snapshot.background_permission.clone(),
            foreground_permissions: Vec::new(),
            definition_flags: snapshot.definition_flags,
            original_granted: snapshot.granted,
            original_flags: snapshot.flags,
            granted: snapshot.granted,
            flags: snapshot.flags,
            app_op: app_op.map(|snapshot| snapshot.op.clone()),
            app_op_allowed: app_op.map_or(false, |snapshot| {
                matches!(snapshot.mode, APP_OP_MODE_ALLOWED | APP_OP_MODE_FOREGROUND)
            }),
        }
    }

    fn is_one_time(&self) -> bool {
        self.flags & FLAG_PERMISSION_ONE_TIME != 0
    }

    fn is_system_fixed(&self) -> bool {
        self.flags & FLAG_PERMISSION_SYSTEM_FIXED != 0
    }

    fn affects_app_op(&self) -> bool {
        self.app_op.is_some() || !self.foreground_permissions.is_empty()
    }

    fn is_granted_including_app_op(&self) -> bool {
        self.granted
            && (!self.affects_app_op() || self.app_op_allowed)
            && self.flags & FLAG_PERMISSION_REVIEW_REQUIRED == 0
    }
}

struct PermissionGroup {
    name: String,
    all: Vec<String>,
    foreground: Vec<String>,
    background: Vec<String>,
}

fn effective_group(
    fact: &PermissionSnapshot,
    additional_platform_group: Option<&String>,
) -> (String, String, String) {
    if let Some(group) =
        platform_group(&fact.name).or(additional_platform_group.map(String::as_str))
    {
        let declaring = fact
            .group_declaring_package
            .clone()
            .unwrap_or_else(|| "android".to_owned());
        return (format!("group:{group}"), group.to_owned(), declaring);
    }
    if let (Some(group), Some(declaring)) = (&fact.group, &fact.group_declaring_package) {
        return (format!("group:{group}"), group.clone(), declaring.clone());
    }
    (
        format!("permission:{}", fact.name),
        fact.name.clone(),
        fact.declaring_package.clone(),
    )
}

fn link_background_permissions(
    group: &PermissionGroup,
    models: &mut BTreeMap<String, PermissionModel>,
) {
    for foreground_name in &group.all {
        let background_name = models[foreground_name].background_permission.clone();
        let Some(background_name) = background_name else {
            continue;
        };
        if !models.contains_key(&background_name) || !group.all.contains(&background_name) {
            continue;
        }
        let foreground_allowed = models[foreground_name].app_op_allowed;
        models
            .get_mut(&background_name)
            .expect("background permission checked")
            .foreground_permissions
            .push(foreground_name.clone());
        if foreground_allowed {
            models
                .get_mut(&background_name)
                .expect("background permission checked")
                .app_op_allowed = true;
        }
    }
}

fn visible_permission(permission: &PermissionModel, target_sdk_version: i32) -> bool {
    let exempt = permission.flags & FLAGS_PERMISSION_RESTRICTION_ANY_EXEMPT != 0;
    if permission.definition_flags & PERMISSION_INFO_FLAG_HARD_RESTRICTED != 0 && !exempt {
        return false;
    }
    if permission.definition_flags & PERMISSION_INFO_FLAG_SOFT_RESTRICTED != 0
        && matches!(
            permission.name.as_str(),
            "android.permission.READ_EXTERNAL_STORAGE"
                | "android.permission.WRITE_EXTERNAL_STORAGE"
        )
        && !exempt
        && target_sdk_version < 29
    {
        return false;
    }
    true
}

fn revoke_permissions(
    names: &[String],
    target_sdk_version: i32,
    models: &mut BTreeMap<String, PermissionModel>,
    cancel_location_warning: &mut bool,
) {
    for name in names {
        if models[name].is_system_fixed() {
            break;
        }
        let was_granted = models[name].is_granted_including_app_op();
        if target_sdk_version > 22 {
            let permission = models
                .get_mut(name)
                .expect("permission selected from model");
            permission.granted = false;
            if permission.flags & FLAG_PERMISSION_USER_SET == 0
                || permission.flags & FLAG_PERMISSION_USER_FIXED != 0
            {
                permission.flags |= FLAG_PERMISSION_USER_SET;
                permission.flags &= !FLAG_PERMISSION_USER_FIXED;
            }
            if permission.affects_app_op() {
                permission.app_op_allowed = false;
            }
        } else {
            let permission = models
                .get_mut(name)
                .expect("permission selected from model");
            if !permission.granted {
                continue;
            }
            if permission.affects_app_op() {
                permission.app_op_allowed = false;
                permission.flags |= FLAG_PERMISSION_REVOKED_COMPAT;
            }
        }
        if was_granted && !models[name].is_granted_including_app_op() {
            if name == ACCESS_FINE_LOCATION {
                if let Some(background) = models[name].background_permission.as_ref() {
                    if models
                        .get(background)
                        .map_or(true, |permission| !permission.is_granted_including_app_op())
                    {
                        *cancel_location_warning = true;
                    }
                }
            } else if name == ACCESS_BACKGROUND_LOCATION
                && models[name]
                    .foreground_permissions
                    .iter()
                    .any(|foreground| {
                        foreground == ACCESS_FINE_LOCATION
                            && !models[foreground].is_granted_including_app_op()
                    })
            {
                *cancel_location_warning = true;
            }
        }
    }
}

fn clear_one_time(names: &[String], models: &mut BTreeMap<String, PermissionModel>) {
    for name in names {
        models.get_mut(name).expect("group permission exists").flags &= !FLAG_PERMISSION_ONE_TIME;
    }
}

#[allow(clippy::too_many_arguments)]
fn persist_batch(
    group: &PermissionGroup,
    background: bool,
    names: &[String],
    logs: Vec<OneTimeRevokeLog>,
    cancel_location_warning: bool,
    check_forced_false: bool,
    models: &mut BTreeMap<String, PermissionModel>,
    app_op_modes: &mut BTreeMap<String, i32>,
) -> Result<PermissionPersistBatch, PlanningError> {
    let mut permissions = Vec::with_capacity(names.len());
    let mut app_ops = Vec::new();
    for name in names {
        let permission = models
            .get_mut(name)
            .expect("persisted group permission exists");
        let mut flag_mask = PERSIST_FLAGS_BASE_MASK;
        if permission.flags & FLAG_PERMISSION_REVIEW_REQUIRED == 0 {
            flag_mask |= FLAG_PERMISSION_REVIEW_REQUIRED;
        }
        permission.flags &= !FLAG_PERMISSION_AUTO_REVOKED;
        permissions.push(PermissionMutation {
            permission_name: name.clone(),
            expected_granted: permission.original_granted,
            expected_flags: permission.original_flags,
            granted: permission.granted,
            write_grant: !permission.is_system_fixed(),
            flag_mask,
            flag_values: permission.flags & flag_mask,
            revoke_reason: ONE_TIME_PERMISSION_REVOKED_REASON,
        });
    }
    for name in names {
        append_app_op_mutations(name, models, app_op_modes, &mut app_ops)?;
    }

    let session_names = if background {
        group.background.iter().collect::<Vec<_>>()
    } else {
        group
            .foreground
            .iter()
            .chain(group.background.iter())
            .collect::<Vec<_>>()
    };
    let session = if check_forced_false
        || !session_names
            .into_iter()
            .any(|name| models[name].granted && models[name].is_one_time())
    {
        SessionMutation::Stop
    } else {
        SessionMutation::Start
    };
    Ok(PermissionPersistBatch {
        group_name: group.name.clone(),
        background,
        logs,
        permissions,
        app_ops,
        cancel_location_warning,
        session,
    })
}

fn append_app_op_mutations(
    name: &str,
    models: &BTreeMap<String, PermissionModel>,
    app_op_modes: &mut BTreeMap<String, i32>,
    output: &mut Vec<AppOpMutation>,
) -> Result<(), PlanningError> {
    let permission = &models[name];
    if permission.is_system_fixed() || !permission.affects_app_op() {
        return Ok(());
    }
    if !permission.foreground_permissions.is_empty() {
        for foreground_name in &permission.foreground_permissions {
            let foreground = &models[foreground_name];
            if foreground.app_op_allowed {
                let op = foreground
                    .app_op
                    .as_ref()
                    .ok_or_else(|| PlanningError::MissingAppOp(foreground.name.clone()))?;
                append_mode(
                    op,
                    if permission.app_op_allowed {
                        APP_OP_MODE_ALLOWED
                    } else {
                        APP_OP_MODE_FOREGROUND
                    },
                    app_op_modes,
                    output,
                );
            }
        }
        return Ok(());
    }

    let op = permission
        .app_op
        .as_ref()
        .ok_or_else(|| PlanningError::MissingAppOp(permission.name.clone()))?;
    let mode = if permission.app_op_allowed {
        if let Some(background_name) = &permission.background_permission {
            if models
                .get(background_name)
                .map_or(false, |background| background.app_op_allowed)
            {
                APP_OP_MODE_ALLOWED
            } else {
                APP_OP_MODE_FOREGROUND
            }
        } else {
            APP_OP_MODE_ALLOWED
        }
    } else {
        APP_OP_MODE_IGNORED
    };
    append_mode(op, mode, app_op_modes, output);
    Ok(())
}

fn append_mode(
    op: &str,
    mode: i32,
    modes: &mut BTreeMap<String, i32>,
    output: &mut Vec<AppOpMutation>,
) {
    let expected_mode = modes.get(op).copied().unwrap_or(mode);
    if expected_mode != mode {
        output.push(AppOpMutation {
            op: op.to_owned(),
            expected_mode,
            mode,
        });
        modes.insert(op.to_owned(), mode);
    }
}

fn supports_one_time(group: &str) -> bool {
    matches!(group, GROUP_LOCATION | GROUP_CAMERA | GROUP_MICROPHONE)
}

fn platform_group(permission: &str) -> Option<&'static str> {
    match permission {
        "android.permission.READ_CONTACTS"
        | "android.permission.WRITE_CONTACTS"
        | "android.permission.GET_ACCOUNTS" => Some("android.permission-group.CONTACTS"),
        "android.permission.READ_CALENDAR" | "android.permission.WRITE_CALENDAR" => {
            Some("android.permission-group.CALENDAR")
        }
        "android.permission.SEND_SMS"
        | "android.permission.RECEIVE_SMS"
        | "android.permission.READ_SMS"
        | "android.permission.RECEIVE_MMS"
        | "android.permission.RECEIVE_WAP_PUSH"
        | "android.permission.READ_CELL_BROADCASTS" => Some("android.permission-group.SMS"),
        "android.permission.READ_EXTERNAL_STORAGE"
        | "android.permission.WRITE_EXTERNAL_STORAGE" => Some("android.permission-group.STORAGE"),
        "android.permission.READ_MEDIA_AUDIO" => Some("android.permission-group.READ_MEDIA_AURAL"),
        "android.permission.READ_MEDIA_IMAGES"
        | "android.permission.READ_MEDIA_VIDEO"
        | "android.permission.ACCESS_MEDIA_LOCATION"
        | "android.permission.READ_MEDIA_VISUAL_USER_SELECTED" => {
            Some("android.permission-group.READ_MEDIA_VISUAL")
        }
        "android.permission.ACCESS_FINE_LOCATION"
        | "android.permission.ACCESS_COARSE_LOCATION"
        | "android.permission.ACCESS_BACKGROUND_LOCATION" => Some(GROUP_LOCATION),
        "android.permission.BLUETOOTH_ADVERTISE"
        | "android.permission.BLUETOOTH_CONNECT"
        | "android.permission.BLUETOOTH_SCAN"
        | "android.permission.UWB_RANGING"
        | "android.permission.NEARBY_WIFI_DEVICES" => {
            Some("android.permission-group.NEARBY_DEVICES")
        }
        "android.permission.READ_CALL_LOG"
        | "android.permission.WRITE_CALL_LOG"
        | "android.permission.PROCESS_OUTGOING_CALLS" => Some("android.permission-group.CALL_LOG"),
        "android.permission.READ_PHONE_STATE"
        | "android.permission.READ_PHONE_NUMBERS"
        | "android.permission.CALL_PHONE"
        | "android.permission.ADD_VOICEMAIL"
        | "android.permission.USE_SIP"
        | "android.permission.ANSWER_PHONE_CALLS"
        | "android.permission.ACCEPT_HANDOVER" => Some("android.permission-group.PHONE"),
        "android.permission.RECORD_AUDIO" | "android.permission.RECORD_BACKGROUND_AUDIO" => {
            Some(GROUP_MICROPHONE)
        }
        "android.permission.ACTIVITY_RECOGNITION" => {
            Some("android.permission-group.ACTIVITY_RECOGNITION")
        }
        "android.permission.CAMERA" | "android.permission.BACKGROUND_CAMERA" => Some(GROUP_CAMERA),
        "android.permission.BODY_SENSORS" | "android.permission.BODY_SENSORS_BACKGROUND" => {
            Some("android.permission-group.SENSORS")
        }
        "android.permission.POST_NOTIFICATIONS" => Some("android.permission-group.NOTIFICATIONS"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn package(requested: &[&str]) -> PackagePermissionSnapshot {
        PackagePermissionSnapshot {
            package_name: "com.example.app".to_owned(),
            uid: 10_123,
            target_sdk_version: 34,
            requested_permissions: requested.iter().map(|name| (*name).to_owned()).collect(),
        }
    }

    fn permission(name: &str, granted: bool, flags: u32) -> PermissionSnapshot {
        PermissionSnapshot {
            name: name.to_owned(),
            declaring_package: "android".to_owned(),
            group: Some("android.permission-group.UNDEFINED".to_owned()),
            group_declaring_package: Some("android".to_owned()),
            background_permission: None,
            protection_level: PROTECTION_DANGEROUS,
            definition_flags: 0,
            granted,
            flags,
        }
    }

    fn test_app_op(permission_name: &str) -> Option<AppOpSnapshot> {
        let op = match permission_name {
            "android.permission.ACCESS_COARSE_LOCATION" => "android:coarse_location",
            ACCESS_FINE_LOCATION => "android:fine_location",
            "android.permission.READ_CONTACTS" => "android:read_contacts",
            "android.permission.CAMERA" => "android:camera",
            _ => return None,
        };
        Some(AppOpSnapshot {
            permission_name: permission_name.to_owned(),
            op: op.to_owned(),
            mode: APP_OP_MODE_ALLOWED,
        })
    }

    fn plan(
        package: &PackagePermissionSnapshot,
        permissions: Vec<PermissionSnapshot>,
    ) -> OneTimeTimeoutPlan {
        plan_with_policy(package, permissions, &LocationPolicySnapshot::default())
    }

    fn plan_with_policy(
        package: &PackagePermissionSnapshot,
        permissions: Vec<PermissionSnapshot>,
        location_policy: &LocationPolicySnapshot,
    ) -> OneTimeTimeoutPlan {
        let app_ops = permissions
            .iter()
            .filter_map(|permission| test_app_op(&permission.name))
            .collect();
        plan_one_time_permission_timeout(
            package,
            permissions,
            app_ops,
            location_policy,
            &BTreeMap::new(),
            77,
        )
        .unwrap()
    }

    struct RecordingBackends {
        package: PackagePermissionSnapshot,
        permissions: Vec<PermissionSnapshot>,
        app_ops: Vec<AppOpSnapshot>,
        location_policy: LocationPolicySnapshot,
        parameters: OneTimeSessionParameters,
        events: Mutex<Vec<String>>,
    }

    impl RecordingBackends {
        fn new(package: PackagePermissionSnapshot, permissions: Vec<PermissionSnapshot>) -> Self {
            let app_ops = permissions
                .iter()
                .filter_map(|permission| test_app_op(&permission.name))
                .collect();
            Self {
                package,
                permissions,
                app_ops,
                location_policy: LocationPolicySnapshot::default(),
                parameters: OneTimeSessionParameters {
                    timeout_millis: 60_000,
                    killed_delay_millis: 5_000,
                },
                events: Mutex::new(Vec::new()),
            }
        }

        fn record(&self, event: impl Into<String>) {
            self.events.lock().unwrap().push(event.into());
        }

        fn events(&self) -> Vec<String> {
            self.events.lock().unwrap().clone()
        }
    }

    impl PackageOwnerClient for RecordingBackends {
        fn one_time_package_snapshot(
            &self,
            user_id: u32,
            package_name: &str,
        ) -> Result<Option<PackagePermissionSnapshot>, String> {
            self.record(format!("package:{user_id}:{package_name}"));
            Ok(Some(self.package.clone()))
        }
    }

    impl PermissionOwnerClient for RecordingBackends {
        fn one_time_permission_snapshot(
            &self,
            user_id: u32,
            app_id: u32,
            package_name: &str,
            permission_names: &[String],
        ) -> Result<Vec<PermissionSnapshot>, String> {
            self.record(format!(
                "permission_snapshot:{user_id}:{app_id}:{package_name}:{}",
                permission_names.join(",")
            ));
            Ok(self.permissions.clone())
        }

        fn apply_one_time_permission_batch(
            &self,
            user_id: u32,
            app_id: u32,
            package_name: &str,
            mutations: &[PermissionMutation],
        ) -> Result<bool, String> {
            self.record(format!(
                "permission_apply:{user_id}:{app_id}:{package_name}:{}",
                mutations
                    .iter()
                    .map(|mutation| mutation.permission_name.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            ));
            Ok(!mutations.is_empty())
        }
    }

    impl AppOpsOwnerClient for RecordingBackends {
        fn one_time_app_op_snapshot(
            &self,
            uid: u32,
            package_name: &str,
            permission_names: &[String],
        ) -> Result<Vec<AppOpSnapshot>, String> {
            self.record(format!(
                "appops_snapshot:{uid}:{package_name}:{}",
                permission_names.join(",")
            ));
            Ok(self.app_ops.clone())
        }

        fn apply_one_time_app_op_batch(
            &self,
            uid: u32,
            package_name: &str,
            mutations: &[AppOpMutation],
        ) -> Result<(), String> {
            self.record(format!(
                "appops_apply:{uid}:{package_name}:{}",
                mutations
                    .iter()
                    .map(|mutation| mutation.op.as_str())
                    .collect::<Vec<_>>()
                    .join(",")
            ));
            Ok(())
        }
    }

    impl LocationOwnerClient for RecordingBackends {
        fn one_time_location_policy(
            &self,
            user_id: u32,
            package_name: &str,
        ) -> Result<LocationPolicySnapshot, String> {
            self.record(format!("location_snapshot:{user_id}:{package_name}"));
            Ok(self.location_policy.clone())
        }

        fn cancel_background_location_warning(
            &self,
            user_id: u32,
            package_name: &str,
        ) -> Result<(), String> {
            self.record(format!("location_cancel:{user_id}:{package_name}"));
            Ok(())
        }
    }

    impl OneTimeStatsSink for RecordingBackends {
        fn log_one_time_revoke(&self, record: &OneTimeRevokeLog) {
            self.record(format!("stats:{}", record.permission_name));
        }
    }

    impl OneTimeSessionConfigSource for RecordingBackends {
        fn session_parameters(&self) -> Result<OneTimeSessionParameters, String> {
            self.record("session_config");
            Ok(self.parameters)
        }
    }

    impl OneTimeSessionClient for RecordingBackends {
        fn start_session(
            &self,
            user_id: u32,
            package_name: &str,
            parameters: OneTimeSessionParameters,
        ) -> Result<(), String> {
            self.record(format!(
                "session_start:{user_id}:{package_name}:{}:{}",
                parameters.timeout_millis, parameters.killed_delay_millis
            ));
            Ok(())
        }

        fn stop_session(&self, user_id: u32, package_name: &str) -> Result<(), String> {
            self.record(format!("session_stop:{user_id}:{package_name}"));
            Ok(())
        }
    }

    fn executor(backends: &Arc<RecordingBackends>) -> OneTimeTimeoutExecutor {
        OneTimeTimeoutExecutor::new(
            backends.clone(),
            backends.clone(),
            backends.clone(),
            backends.clone(),
            backends.clone(),
            backends.clone(),
            backends.clone(),
            Arc::new(permission_mapping::PermissionMapping::default()),
        )
    }

    #[test]
    fn executor_preserves_per_group_stats_permission_appops_and_session_order() {
        let camera = permission("android.permission.CAMERA", true, FLAG_PERMISSION_ONE_TIME);
        let mut contacts = permission(
            "android.permission.READ_CONTACTS",
            true,
            FLAG_PERMISSION_ONE_TIME,
        );
        contacts.group = None;
        let mut internet = permission("android.permission.INTERNET", true, 0);
        internet.protection_level = 0; // PROTECTION_NORMAL, not an AppPermissionGroup member.
        let backends = Arc::new(RecordingBackends::new(
            package(&[
                "android.permission.CAMERA",
                "android.permission.INTERNET",
                "com.example.MISSING",
                "android.permission.READ_CONTACTS",
            ]),
            vec![camera, internet, contacts],
        ));

        let plan = executor(&backends)
            .execute(0, "com.example.app", 91)
            .unwrap();
        assert_eq!(plan.batches.len(), 2);
        assert_eq!(
            backends.events(),
            [
                "package:0:com.example.app",
                "permission_snapshot:0:10123:com.example.app:android.permission.CAMERA,android.permission.INTERNET,com.example.MISSING,android.permission.READ_CONTACTS",
                "appops_snapshot:10123:com.example.app:android.permission.CAMERA,android.permission.READ_CONTACTS",
                "stats:android.permission.CAMERA",
                "permission_apply:0:10123:com.example.app:android.permission.CAMERA",
                "appops_apply:10123:com.example.app:android:camera",
                "session_stop:0:com.example.app",
                "stats:android.permission.READ_CONTACTS",
                "permission_apply:0:10123:com.example.app:android.permission.READ_CONTACTS",
                "appops_apply:10123:com.example.app:android:read_contacts",
                "session_stop:0:com.example.app",
            ]
        );
    }

    #[test]
    fn executor_reads_session_config_only_for_start_and_skips_empty_appops_batch() {
        let camera = permission(
            "android.permission.CAMERA",
            true,
            FLAG_PERMISSION_ONE_TIME | FLAG_PERMISSION_SYSTEM_FIXED | FLAG_PERMISSION_USER_SET,
        );
        let backends = Arc::new(RecordingBackends::new(
            package(&["android.permission.CAMERA"]),
            vec![camera],
        ));

        executor(&backends)
            .execute(0, "com.example.app", 92)
            .unwrap();
        assert_eq!(
            backends.events(),
            [
                "package:0:com.example.app",
                "permission_snapshot:0:10123:com.example.app:android.permission.CAMERA",
                "appops_snapshot:10123:com.example.app:android.permission.CAMERA",
                "stats:android.permission.CAMERA",
                "permission_apply:0:10123:com.example.app:android.permission.CAMERA",
                "session_config",
                "session_start:0:com.example.app:60000:5000",
            ]
        );
    }

    #[test]
    fn executor_rejects_a_package_snapshot_for_a_different_request() {
        let backends = Arc::new(RecordingBackends::new(package(&[]), Vec::new()));
        assert_eq!(
            executor(&backends)
                .execute(0, "com.example.other", 93)
                .unwrap_err(),
            ExecutionError::PackageSnapshotMismatch {
                requested: "com.example.other".to_owned(),
                returned: "com.example.app".to_owned(),
            }
        );
        assert_eq!(backends.events(), ["package:0:com.example.other"]);
    }

    #[test]
    fn mixed_location_group_revokes_only_one_time_foreground_and_logs_all_grants() {
        let coarse = permission("android.permission.ACCESS_COARSE_LOCATION", true, 0);
        let mut fine = permission(
            ACCESS_FINE_LOCATION,
            true,
            FLAG_PERMISSION_ONE_TIME
                | FLAG_PERMISSION_USER_SET
                | FLAG_PERMISSION_USER_FIXED
                | FLAG_PERMISSION_REVOKED_COMPAT
                | FLAG_PERMISSION_AUTO_REVOKED,
        );
        fine.background_permission = Some(ACCESS_BACKGROUND_LOCATION.to_owned());
        let result = plan(
            &package(&[
                "android.permission.ACCESS_COARSE_LOCATION",
                ACCESS_FINE_LOCATION,
            ]),
            vec![coarse, fine],
        );
        assert_eq!(result.batches.len(), 1);
        let batch = &result.batches[0];
        assert_eq!(batch.logs.len(), 2);
        let fine = batch
            .permissions
            .iter()
            .find(|mutation| mutation.permission_name == ACCESS_FINE_LOCATION)
            .unwrap();
        assert_eq!(
            fine.expected_flags,
            FLAG_PERMISSION_ONE_TIME
                | FLAG_PERMISSION_USER_SET
                | FLAG_PERMISSION_USER_FIXED
                | FLAG_PERMISSION_REVOKED_COMPAT
                | FLAG_PERMISSION_AUTO_REVOKED
        );
        assert!(!fine.granted);
        assert_eq!(
            fine.flag_values
                & (FLAG_PERMISSION_USER_SET
                    | FLAG_PERMISSION_USER_FIXED
                    | FLAG_PERMISSION_REVOKED_COMPAT
                    | FLAG_PERMISSION_AUTO_REVOKED),
            0
        );
        assert_eq!(batch.app_ops.len(), 1);
        assert_eq!(batch.app_ops[0].op, "android:fine_location");
        assert_eq!(batch.app_ops[0].mode, APP_OP_MODE_IGNORED);
        assert_eq!(batch.session, SessionMutation::Stop);
    }

    #[test]
    fn all_one_time_foreground_revokes_background_even_without_one_time_flag() {
        let mut fine = permission(ACCESS_FINE_LOCATION, true, FLAG_PERMISSION_ONE_TIME);
        fine.background_permission = Some(ACCESS_BACKGROUND_LOCATION.to_owned());
        let background = permission(
            ACCESS_BACKGROUND_LOCATION,
            true,
            FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT,
        );
        let result = plan(
            &package(&[ACCESS_FINE_LOCATION, ACCESS_BACKGROUND_LOCATION]),
            vec![fine, background],
        );
        assert_eq!(result.batches.len(), 2);
        assert!(!result.batches[0].permissions[0].granted);
        assert!(!result.batches[1].permissions[0].granted);
        assert_ne!(
            result.batches[1].permissions[0].flag_values & FLAG_PERMISSION_USER_SET,
            0
        );
        assert!(!result.batches[0].cancel_location_warning);
        assert!(result.batches[1].cancel_location_warning);
        assert_eq!(result.batches[1].session, SessionMutation::Stop);
    }

    #[test]
    fn unsupported_group_revokes_stale_grant_and_clears_one_time_from_group() {
        let mut contacts = permission(
            "android.permission.READ_CONTACTS",
            true,
            FLAG_PERMISSION_ONE_TIME,
        );
        contacts.group = None;
        let result = plan(
            &package(&["android.permission.READ_CONTACTS"]),
            vec![contacts],
        );
        assert_eq!(result.batches.len(), 1);
        let mutation = &result.batches[0].permissions[0];
        assert!(!mutation.granted);
        assert_eq!(mutation.flag_values & FLAG_PERMISSION_ONE_TIME, 0);
    }

    #[test]
    fn system_fixed_break_still_runs_controller_user_set_cleanup() {
        let mut fine = permission(
            ACCESS_FINE_LOCATION,
            true,
            FLAG_PERMISSION_ONE_TIME | FLAG_PERMISSION_SYSTEM_FIXED | FLAG_PERMISSION_USER_SET,
        );
        fine.background_permission = Some(ACCESS_BACKGROUND_LOCATION.to_owned());
        let result = plan(&package(&[ACCESS_FINE_LOCATION]), vec![fine]);
        let mutation = &result.batches[0].permissions[0];
        assert!(mutation.granted);
        assert!(!mutation.write_grant);
        assert_eq!(mutation.flag_values & FLAG_PERMISSION_USER_SET, 0);
        assert_eq!(result.batches[0].session, SessionMutation::Start);
    }

    #[test]
    fn unexempt_hard_restricted_background_is_not_persisted() {
        let mut fine = permission(ACCESS_FINE_LOCATION, true, FLAG_PERMISSION_ONE_TIME);
        fine.background_permission = Some(ACCESS_BACKGROUND_LOCATION.to_owned());
        let mut background = permission(ACCESS_BACKGROUND_LOCATION, true, FLAG_PERMISSION_ONE_TIME);
        background.definition_flags = PERMISSION_INFO_FLAG_HARD_RESTRICTED;
        let result = plan(
            &package(&[ACCESS_FINE_LOCATION, ACCESS_BACKGROUND_LOCATION]),
            vec![fine, background],
        );
        assert_eq!(result.batches.len(), 1);
        assert!(!result.batches[0].background);
    }

    #[test]
    fn legacy_target_keeps_grant_sets_revoked_compat_and_stops_appop() {
        let mut legacy = package(&["android.permission.CAMERA"]);
        legacy.target_sdk_version = 22;
        let camera = permission(
            "android.permission.CAMERA",
            true,
            FLAG_PERMISSION_ONE_TIME | FLAG_PERMISSION_USER_SET,
        );
        let result = plan(&legacy, vec![camera]);
        let mutation = &result.batches[0].permissions[0];
        assert!(mutation.granted);
        assert_ne!(mutation.flag_values & FLAG_PERMISSION_REVOKED_COMPAT, 0);
        assert_eq!(mutation.flag_values & FLAG_PERMISSION_USER_SET, 0);
        assert_eq!(result.batches[0].app_ops[0].mode, APP_OP_MODE_IGNORED);
        assert_eq!(result.batches[0].session, SessionMutation::Start);
    }

    #[test]
    fn location_provider_override_persists_without_revoking_and_stops_session() {
        let provider = package(&[ACCESS_FINE_LOCATION]);
        let mut location_policy = LocationPolicySnapshot::default();
        location_policy
            .forced_false_one_time_groups
            .insert(GROUP_LOCATION.to_owned());
        let fine = permission(ACCESS_FINE_LOCATION, true, FLAG_PERMISSION_ONE_TIME);
        let result = plan_with_policy(&provider, vec![fine], &location_policy);
        assert!(result.batches[0].logs.is_empty());
        assert!(result.batches[0].permissions[0].granted);
        assert!(result.batches[0].app_ops.is_empty());
        assert_eq!(result.batches[0].session, SessionMutation::Stop);
    }

    #[test]
    fn duplicate_snapshot_is_rejected_before_any_effect_is_planned() {
        let camera = permission("android.permission.CAMERA", true, FLAG_PERMISSION_ONE_TIME);
        assert_eq!(
            plan_one_time_permission_timeout(
                &package(&["android.permission.CAMERA"]),
                vec![camera.clone(), camera],
                Vec::new(),
                &LocationPolicySnapshot::default(),
                &BTreeMap::new(),
                1,
            ),
            Err(PlanningError::DuplicatePermission(
                "android.permission.CAMERA".to_owned()
            ))
        );
    }
}
