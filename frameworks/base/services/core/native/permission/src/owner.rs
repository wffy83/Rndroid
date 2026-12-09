// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 `PermissionManagerServiceImpl` owner state and lifecycle boundary.
//!
//! Package, User, AppOps and ActivityManager remain separate authorities.  This module consumes
//! immutable Package/User facts and emits explicit effects; it never fabricates missing owner
//! state and never creates a thread, Looper, executor, or Binder pool.

use native_framework::native_async_task_executor::Executor;
use native_permission_persistence::{
    RuntimePermissionRecord, RuntimePermissionsDocument,
};
pub use crate::native_permission_state::state::PermissionPackageIdentity;
use crate::native_permission_state::state::{
    PermissionDefinition, PermissionGroupDefinition, PermissionStore, PermissionType, StateError,
    FLAG_PERMISSION_APPLY_RESTRICTION, FLAG_PERMISSION_AUTO_REVOKED,
    FLAG_PERMISSION_GRANTED_BY_DEFAULT, FLAG_PERMISSION_GRANTED_BY_ROLE, FLAG_PERMISSION_ONE_TIME,
    FLAG_PERMISSION_POLICY_FIXED, FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT,
    FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT, FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT,
    FLAG_PERMISSION_REVIEW_REQUIRED, FLAG_PERMISSION_REVOKED_COMPAT,
    FLAG_PERMISSION_REVOKE_WHEN_REQUESTED, FLAG_PERMISSION_SELECTED_LOCATION_ACCURACY,
    FLAG_PERMISSION_SYSTEM_FIXED, FLAG_PERMISSION_USER_FIXED, FLAG_PERMISSION_USER_SET,
    MASK_PERMISSION_FLAGS_ALL, PER_USER_RANGE, PROTECTION_INTERNAL, PROTECTION_NORMAL,
    PROTECTION_SIGNATURE,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::Duration;

pub const ROOT_UID: u32 = 0;
pub const SYSTEM_UID: u32 = 1_000;
pub const SHELL_UID: u32 = 2_000;
pub const FIRST_APPLICATION_UID: u32 = 10_000;
pub const ANDROID_M_API_LEVEL: i32 = 23;
pub const ANDROID_Q_API_LEVEL: i32 = 29;
const RUNTIME_PERMISSION_BACKUP_TIMEOUT: Duration = Duration::from_secs(60);

pub const GRANT_RUNTIME_PERMISSIONS: &str = "android.permission.GRANT_RUNTIME_PERMISSIONS";
pub const REVOKE_RUNTIME_PERMISSIONS: &str = "android.permission.REVOKE_RUNTIME_PERMISSIONS";
pub const GET_RUNTIME_PERMISSIONS: &str = "android.permission.GET_RUNTIME_PERMISSIONS";
pub const ADJUST_RUNTIME_PERMISSIONS_POLICY: &str =
    "android.permission.ADJUST_RUNTIME_PERMISSIONS_POLICY";
pub const INTERACT_ACROSS_USERS: &str = "android.permission.INTERACT_ACROSS_USERS";
pub const INTERACT_ACROSS_USERS_FULL: &str = "android.permission.INTERACT_ACROSS_USERS_FULL";
pub const WHITELIST_RESTRICTED_PERMISSIONS: &str =
    "android.permission.WHITELIST_RESTRICTED_PERMISSIONS";
pub const WHITELIST_AUTO_REVOKE_PERMISSIONS: &str =
    "android.permission.WHITELIST_AUTO_REVOKE_PERMISSIONS";
pub const OP_AUTO_REVOKE_PERMISSIONS_IF_UNUSED: u32 = 97;
pub const OP_AUTO_REVOKE_MANAGED_BY_INSTALLER: u32 = 98;
pub const MODE_ALLOWED: i32 = 0;
pub const MODE_IGNORED: i32 = 1;
pub const MODE_ERRORED: i32 = 2;
pub const MODE_DEFAULT: i32 = 3;
pub const AUTO_REVOKE_DISCOURAGED: i32 = 1;
pub const AUTO_REVOKE_DISALLOWED: i32 = 2;
const POST_NOTIFICATIONS: &str = "android.permission.POST_NOTIFICATIONS";
const USE_FULL_SCREEN_INTENT: &str = "android.permission.USE_FULL_SCREEN_INTENT";
const ACTIVITY_RECOGNITION: &str = "android.permission.ACTIVITY_RECOGNITION";
const READ_EXTERNAL_STORAGE: &str = "android.permission.READ_EXTERNAL_STORAGE";
const WRITE_EXTERNAL_STORAGE: &str = "android.permission.WRITE_EXTERNAL_STORAGE";
const READ_MEDIA_AUDIO: &str = "android.permission.READ_MEDIA_AUDIO";
const READ_MEDIA_IMAGES: &str = "android.permission.READ_MEDIA_IMAGES";
const READ_MEDIA_VIDEO: &str = "android.permission.READ_MEDIA_VIDEO";
const SYSTEM_ALERT_WINDOW: &str = "android.permission.SYSTEM_ALERT_WINDOW";

const PROTECTION_FLAG_PRIVILEGED: u32 = 0x10;
const PROTECTION_FLAG_RUNTIME_ONLY: u32 = 0x2000;
const PROTECTION_FLAG_PRE23: u32 = 0x80;
const PROTECTION_FLAG_INSTALLER: u32 = 0x100;
const PROTECTION_FLAG_VERIFIER: u32 = 0x200;
const PROTECTION_FLAG_PREINSTALLED: u32 = 0x400;
const PROTECTION_FLAG_SETUP: u32 = 0x800;
const PROTECTION_FLAG_OEM: u32 = 0x4000;
const PROTECTION_FLAG_VENDOR_PRIVILEGED: u32 = 0x8000;
const PROTECTION_FLAG_SYSTEM_TEXT_CLASSIFIER: u32 = 0x10000;
const PROTECTION_FLAG_CONFIGURATOR: u32 = 0x80000;
const PROTECTION_FLAG_INCIDENT_REPORT_APPROVER: u32 = 0x100000;
const PROTECTION_FLAG_APP_PREDICTOR: u32 = 0x200000;
const PROTECTION_FLAG_MODULE: u32 = 0x400000;
const PROTECTION_FLAG_COMPANION: u32 = 0x800000;
const PROTECTION_FLAG_RETAIL_DEMO: u32 = 0x1000000;
const PROTECTION_FLAG_RECENTS: u32 = 0x2000000;
const PROTECTION_FLAG_KNOWN_SIGNER: u32 = 0x8000000;

pub const FLAG_PERMISSION_WHITELIST_INSTALLER: u32 = 1 << 0;
pub const FLAG_PERMISSION_WHITELIST_SYSTEM: u32 = 1 << 1;
pub const FLAG_PERMISSION_WHITELIST_UPGRADE: u32 = 1 << 2;
pub const FLAG_PERMISSION_WHITELIST_ALL: u32 = FLAG_PERMISSION_WHITELIST_INSTALLER
    | FLAG_PERMISSION_WHITELIST_SYSTEM
    | FLAG_PERMISSION_WHITELIST_UPGRADE;

/// Package-owned facts used by one Permission reconciliation transaction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionPackageSnapshot {
    pub package_name: String,
    pub app_id: u32,
    pub target_sdk_version: i32,
    pub instant_app: bool,
    pub system_package: bool,
    pub permission_controller: bool,
    pub shared_user_name: Option<String>,
    pub installer_uid: Option<u32>,
    pub auto_revoke_policy: i32,
    pub install_grant_facts: BTreeMap<String, PermissionInstallGrantFacts>,
    pub requested_permissions: Vec<String>,
    pub permissions: Vec<PermissionDefinition>,
    pub permission_groups: Vec<PermissionGroupDefinition>,
    pub permission_trees: Vec<PermissionDefinition>,
}

/// Factory-system facts retained by Package while a data update is active.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PermissionDisabledSystemPackageSnapshot {
    pub requested_permissions: Vec<String>,
    pub permission_definitions: Vec<(String, u32)>,
}

/// Captured PackageSetting and nullable AndroidPackage at PMS's boot-only full removal.
/// This is not an ordinary-uninstall transaction or an active-package replacement snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionBootSystemPackageRemovalRequest {
    pub package_name: String,
    pub app_id: u32,
    pub system_package: bool,
    pub deleted_package: Option<PermissionPackageSnapshot>,
    pub shared_uid_packages: Vec<PermissionPackageSnapshot>,
    pub user_id: i32,
}

/// Only the original restorePermissionState inputs, without PackageInstaller transaction facts.
#[derive(Clone, Debug)]
pub struct PermissionRestorePackageFacts {
    pub package: PermissionPackageSnapshot,
    pub uid_requested_permissions: BTreeSet<String>,
    pub uid_implicit_permissions: BTreeSet<String>,
    pub uid_target_sdk_version: i32,
    pub permission_policy_initialized: BTreeMap<u32, bool>,
    pub package_implicit_permissions: BTreeSet<String>,
    pub leanback: bool,
}

/// Original Package legacy-state readout, including settings-only nullable packages.
pub struct PermissionBootLegacyUidPermissionState {
    pub package_name: String,
    pub app_id: u32,
    pub user_id: u32,
    pub install_permissions_fixed: bool,
    pub missing: bool,
    pub permissions: Vec<RuntimePermissionRecord>,
}

/// Exact Package facts captured before an uninstall mutates its active registry.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionPackageUninstallPreRequest {
    pub removed_package: PermissionPackageSnapshot,
    pub disabled_system_package: Option<PermissionDisabledSystemPackageSnapshot>,
    pub shared_uid_survivors: Vec<PermissionPackageSnapshot>,
    pub user_id: i32,
    pub affected_user_ids: Vec<u32>,
    pub removes_active_android_package: bool,
}

/// Exact post-commit Package facts consumed by `onPackageUninstalled`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionPackageUninstallPostRequest {
    pub package_name: String,
    pub app_id: u32,
    pub active_package_after_removal: Option<PermissionPackageSnapshot>,
    pub shared_uid_survivors: Vec<PermissionPackageSnapshot>,
    pub user_id: i32,
    pub affected_user_ids: Vec<u32>,
}

/// Permission-owned exact-once receipt spanning Package's durable uninstall commit.
pub struct PermissionPackageUninstallTransaction {
    owner: Weak<PermissionManagerOwner>,
    pre: PermissionPackageUninstallPreRequest,
    base_store: Option<PermissionStore>,
    prepared_store: Option<PermissionStore>,
    package_commit_observed: bool,
}

enum ResetPermissionCallback {
    RuntimeFlagsChanged {
        uid: u32,
    },
    InstallFlagsChanged {
        uid: u32,
    },
    RuntimeGranted {
        uid: u32,
        app_id: u32,
        user_id: u32,
        gids_changed: bool,
    },
}

impl Drop for PermissionPackageUninstallTransaction {
    fn drop(&mut self) {
        if self.package_commit_observed {
            return;
        }
        let (Some(owner), Some(base), Some(prepared)) = (
            self.owner.upgrade(),
            self.base_store.take(),
            self.prepared_store.take(),
        ) else {
            return;
        };
        let Ok(mut store) = owner.store.write() else {
            return;
        };
        // Never overwrite a concurrent Permission mutation. A mismatch remains recoverable from
        // the normal persisted boot state and is not represented as a successful Package abort.
        if *store == prepared {
            *store = base;
        }
    }
}

/// Package/SystemConfig facts consumed by Permission's signature/protection-flag decision.
/// These are facts, not a precomputed grant decision.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PermissionInstallGrantFacts {
    pub signature_or_capability_match: bool,
    pub known_signer_match: bool,
    pub privileged: bool,
    pub privileged_allowlisted: bool,
    pub vendor: bool,
    pub preinstalled: bool,
    pub oem: bool,
    pub oem_allowlist_state: Option<bool>,
    pub updated_system_app: bool,
    pub disabled_system_privileged: bool,
    pub disabled_system_oem: bool,
    pub disabled_system_oem_allowlist_state: Option<bool>,
    pub disabled_system_requested_permission: bool,
    pub installer: bool,
    pub verifier: bool,
    pub setup_wizard: bool,
    pub system_text_classifier: bool,
    pub configurator: bool,
    pub incident_report_approver: bool,
    pub app_predictor: bool,
    pub module: bool,
    pub companion: bool,
    pub retail_demo: bool,
    pub recents: bool,
}

impl PermissionPackageSnapshot {
    pub fn validate(&self) -> Result<(), PermissionOwnerError> {
        if self.package_name.is_empty() {
            return Err(PermissionOwnerError::InvalidArgument(
                "empty package name".to_owned(),
            ));
        }
        if self.app_id >= PER_USER_RANGE {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "invalid appId {} for {}",
                self.app_id, self.package_name
            )));
        }
        if self.target_sdk_version < 0 {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "invalid target SDK {} for {}",
                self.target_sdk_version, self.package_name
            )));
        }
        if self
            .permissions
            .iter()
            .chain(self.permission_trees.iter())
            .any(|permission| {
                permission.package_name() != self.package_name
                    || permission.uid() != self.app_id
                    || permission.permission_type() != PermissionType::Manifest
                    || permission.name().is_empty()
            })
            || self
                .permission_groups
                .iter()
                .any(|group| group.package_name() != self.package_name)
        {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "Package supplied a foreign permission declaration for {}",
                self.package_name
            )));
        }
        // ParsedPackage retains compatible repeated permissions; trees have a separate
        // registry and may also share a declaration name. Package's parser checks malformed
        // protection/group duplicates. Do not invent a uniqueness requirement at this boundary.
        let mut groups = BTreeSet::new();
        if self
            .permission_groups
            .iter()
            .any(|group| !groups.insert(group.name()))
        {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "Package {} supplied duplicate permission groups",
                self.package_name
            )));
        }
        Ok(())
    }

    pub fn requests_permission(&self, permission_name: &str) -> bool {
        self.requested_permissions
            .iter()
            .any(|requested| requested == permission_name)
    }
}

/// PackageInstaller's requested state for one manifest permission.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionInstallerState {
    Default,
    Granted,
    Denied,
}

/// Why Package is publishing the same API-34 install callback.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionInstallKind {
    NewInstall,
    Update,
    Downgrade,
    RollbackRestore,
    SystemRestore,
}

/// Per-user Package/User/PermissionPolicy facts captured for one install transaction.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionInstallUserFacts {
    pub user_id: u32,
    pub instant_app: bool,
    pub permission_policy_initialized: bool,
    /// Exact requested-permission union for every current package in the appId/shared UID.
    pub uid_requested_permissions: BTreeSet<String>,
    /// Exact implicit-permission union for every current package in the appId/shared UID.
    pub uid_implicit_permissions: BTreeSet<String>,
    /// Lowest target SDK of the current appId/shared UID.
    pub uid_target_sdk_version: i32,
    /// Remaining request union under `previous_app_id` after leaving a shared UID.
    pub previous_uid_survivor_requests: BTreeSet<String>,
    /// Exact post-commit Package/shared-UID identities for this user's runtime-permission file.
    /// Package produces this projection from the same unpublished Settings generation that owns
    /// the outer install commit; Permission never reads or reconstructs that generation.
    pub post_commit_package_identities: Vec<PermissionPackageIdentity>,
}

/// PackageInstaller inputs applied after general grant reconciliation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionInstallParams {
    pub allowlisted_restricted_permissions: BTreeSet<String>,
    pub permission_states: BTreeMap<String, PermissionInstallerState>,
    /// Permission-to-AppOp mapping for installer-changeable app-op permissions in this request.
    pub installer_changeable_app_ops: BTreeMap<String, u32>,
    pub auto_revoke_permissions_mode: i32,
}

impl Default for PermissionInstallParams {
    fn default() -> Self {
        Self {
            allowlisted_restricted_permissions: BTreeSet::new(),
            permission_states: BTreeMap::new(),
            installer_changeable_app_ops: BTreeMap::new(),
            auto_revoke_permissions_mode: MODE_DEFAULT,
        }
    }
}

/// Narrow Package-to-Permission `onPackageInstalled` transaction.
///
/// Fields are immutable Package scan/reconcile results plus current User/PermissionPolicy facts.
/// Permission does not parse APKs or infer signing, installer, version, or target-SDK facts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionPackageInstallRequest {
    /// Unpublished Package Settings generation participating in the outer durable commit.
    pub package_generation: u64,
    /// Opaque Package transaction token; Permission only carries and matches this value.
    pub package_transaction_token: u64,
    pub kind: PermissionInstallKind,
    pub package: PermissionPackageSnapshot,
    pub previous_package: Option<PermissionPackageSnapshot>,
    pub previous_app_id: Option<u32>,
    /// Created and pre-created users, matching API-34 `updatePermissions(... USER_ALL)`.
    pub users: Vec<PermissionInstallUserFacts>,
    /// One target user or the exact USER_ALL set receiving PackageInstaller parameters.
    pub install_user_ids: BTreeSet<u32>,
    pub params: PermissionInstallParams,
    pub request_legacy_external_storage: bool,
    pub previous_request_legacy_external_storage: Option<bool>,
}

/// One complete PackageInstaller session-set projection for Permission reconciliation.
///
/// Every leaf is derived from the same unpublished Package Settings generation.  Permission
/// verifies that each embedded leaf identity matches these outer values before it clones its
/// store, so a caller cannot accidentally turn one atomic Package commit into sequential
/// Permission generations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionPackageInstallBatchRequest {
    /// The one unpublished Package Settings generation shared by every leaf.
    pub package_generation: u64,
    /// The opaque Package transaction token shared by every leaf.
    pub package_transaction_token: u64,
    /// Exact real-package leaf coverage captured from the complete `SessionSetWork` before
    /// Permission is called. This prevents a caller from preparing a prefix while claiming the
    /// generation/token of the complete Package transaction.
    pub expected_package_names: Vec<String>,
    /// Complete leaf set in PackageInstaller transaction order.
    pub leaves: Vec<PermissionPackageInstallRequest>,
}

/// Permission-owner state and persistence effects committed by one install transaction.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PermissionPackageInstallReport {
    pub changed_user_ids: Vec<u32>,
    pub synchronously_persisted_user_ids: Vec<u32>,
    pub revoked_uids: Vec<u32>,
}

/// Permission-owned projections attached to Package's one outer install transaction.
///
/// Runtime grants are pulled from the live Permission projection by Package Settings only when
/// its writer runs. This transaction therefore carries only the affected-user receipt plus the
/// derived `packages.list` projection; it never stages a second runtime-permission document.
#[derive(Clone, Eq, PartialEq)]
pub struct PermissionPackageInstallSettingsFragments {
    package_generation: u64,
    package_transaction_token: u64,
    runtime_permission_user_ids: BTreeSet<u32>,
    package_list_projection: BTreeMap<String, PermissionPackageListRuntimeProjection>,
}

impl fmt::Debug for PermissionPackageInstallSettingsFragments {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PermissionPackageInstallSettingsFragments")
            .field("package_generation", &self.package_generation)
            .field("package_transaction_token", &self.package_transaction_token)
            .field(
                "runtime_permission_user_ids",
                &self.runtime_permission_user_ids,
            )
            .field("package_list_projection", &self.package_list_projection)
            .finish()
    }
}

impl PermissionPackageInstallSettingsFragments {
    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    pub fn package_transaction_token(&self) -> u64 {
        self.package_transaction_token
    }

    /// Permission-owned `packages.list` runtime fields from the same candidate store.
    /// Package transports `serialized_gids` and must obtain `seinfo` from SELinux/Package.
    pub fn package_list_projection(
        &self,
    ) -> &BTreeMap<String, PermissionPackageListRuntimeProjection> {
        &self.package_list_projection
    }
}

/// One package row's Permission-owned portion of the API-34 `packages.list` derivation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionPackageListRuntimeProjection {
    app_id: u32,
    shared_user_name: Option<String>,
    gids_by_user: BTreeMap<u32, Vec<u32>>,
    serialized_gids: Vec<u32>,
}

impl PermissionPackageListRuntimeProjection {
    pub fn app_id(&self) -> u32 {
        self.app_id
    }

    pub fn shared_user_name(&self) -> Option<&str> {
        self.shared_user_name.as_deref()
    }

    pub fn gids_by_user(&self) -> &BTreeMap<u32, Vec<u32>> {
        &self.gids_by_user
    }

    /// Exact user-order concatenation written in the `packages.list` GID column.
    pub fn serialized_gids(&self) -> &[u32] {
        &self.serialized_gids
    }
}

/// Prepared Permission participation in one Package install settings transaction.
///
/// All transition state and effects remain private to Permission. Dropping the token after any
/// participant or durable-write failure performs no live mutation, listener callback, write, or
/// kill. A successful Package commit must consume it through the adapter acknowledgement API.
#[must_use = "Package must commit its outer settings, invoke Permission persistence, then acknowledge; drop after outer commit failure"]
pub struct PermissionPackageInstallTransaction {
    owner: Weak<PermissionManagerOwner>,
    lease: PermissionPackageInstallLease,
    package_name: String,
    base_store: PermissionStore,
    next_store: PermissionStore,
    settings_fragments: PermissionPackageInstallSettingsFragments,
    effects: PreparedPermissionInstallEffects,
    report: PermissionPackageInstallReport,
}

/// Prepared install after Permission completed every AOSP-required synchronous runtime write.
/// Only this token is accepted by the live acknowledgement edge.
#[must_use = "Package must acknowledge the Permission transaction after its persistence phase"]
pub struct PersistedPermissionPackageInstallTransaction {
    transaction: PermissionPackageInstallTransaction,
}

/// Prepared Permission participation in one complete PackageInstaller session-set transaction.
///
/// The candidate is calculated from exactly one Permission-store baseline.  Dropping it before
/// acknowledgement has no live Permission effect, so a Package failure can fail closed without
/// advancing the shared Package generation.
#[must_use = "Package must commit its outer settings, invoke Permission persistence once, then acknowledge; drop after outer commit failure"]
pub struct PermissionPackageInstallBatchTransaction {
    owner: Weak<PermissionManagerOwner>,
    lease: PermissionPackageInstallLease,
    package_names: Vec<String>,
    base_store: PermissionStore,
    next_store: PermissionStore,
    settings_fragments: PermissionPackageInstallSettingsFragments,
    effects: PreparedPermissionInstallEffects,
    report: PermissionPackageInstallReport,
}

/// Prepared batch install after Permission completed its one synchronous persistence phase.
///
/// Only this receipt can advance the Permission generation after Package publishes the matching
/// durable generation.
#[must_use = "Package must acknowledge the Permission batch transaction after its persistence phase"]
pub struct PersistedPermissionPackageInstallBatchTransaction {
    transaction: PermissionPackageInstallBatchTransaction,
}

/// Recoverable Permission persistence failure after Package has durably committed its batch.
///
/// Runtime-permission files are atomic per user, not across users. Consequently a later user can
/// fail after an earlier user's candidate document is already durable. This receipt retains the
/// complete candidate and the exact successful prefix; Package must retry it (or terminate and
/// let boot reconciliation recover from its durable generation), never roll Package back.
#[must_use = "Package has durably committed; retain and retry this Permission receipt or fail-stop for boot reconciliation"]
pub struct PermissionPackageInstallBatchPersistenceFailure {
    transaction: PermissionPackageInstallBatchTransaction,
    persisted_user_ids: Vec<u32>,
    error: PermissionOwnerError,
}

impl PermissionPackageInstallBatchPersistenceFailure {
    /// Exact owner or persistence error that stopped the durable phase.
    pub fn error(&self) -> &PermissionOwnerError {
        &self.error
    }

    /// Users whose complete candidate document was durable before the reported failure.
    pub fn persisted_user_ids(&self) -> &[u32] {
        &self.persisted_user_ids
    }

    /// Returns the sole in-flight candidate for an idempotent full persistence retry.
    pub fn into_transaction(self) -> PermissionPackageInstallBatchTransaction {
        self.transaction
    }
}

impl fmt::Debug for PermissionPackageInstallBatchPersistenceFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PermissionPackageInstallBatchPersistenceFailure")
            .field("transaction", &self.transaction)
            .field("persisted_user_ids", &self.persisted_user_ids)
            .field("error", &self.error)
            .finish()
    }
}

impl fmt::Display for PermissionPackageInstallBatchPersistenceFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "Permission batch persistence failed after users {:?}: {}",
            self.persisted_user_ids, self.error
        )
    }
}

impl std::error::Error for PermissionPackageInstallBatchPersistenceFailure {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct PermissionPackageInstallIdentity {
    package_generation: u64,
    package_transaction_token: u64,
}

struct PermissionPackageInstallLease {
    owner: Weak<PermissionManagerOwner>,
    identity: PermissionPackageInstallIdentity,
}

impl Drop for PermissionPackageInstallLease {
    fn drop(&mut self) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let Ok(mut in_flight) = owner.in_flight_package_install.lock() else {
            return;
        };
        if *in_flight == Some(self.identity) {
            *in_flight = None;
        }
    }
}

impl fmt::Debug for PersistedPermissionPackageInstallTransaction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("PersistedPermissionPackageInstallTransaction")
            .field(&self.transaction)
            .finish()
    }
}

impl fmt::Debug for PersistedPermissionPackageInstallBatchTransaction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("PersistedPermissionPackageInstallBatchTransaction")
            .field(&self.transaction)
            .finish()
    }
}

impl PermissionPackageInstallTransaction {
    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    pub fn settings_fragments(&self) -> &PermissionPackageInstallSettingsFragments {
        &self.settings_fragments
    }
}

impl PermissionPackageInstallBatchTransaction {
    /// Package names covered by this one atomic transaction, in PackageInstaller leaf order.
    pub fn package_names(&self) -> &[String] {
        &self.package_names
    }

    /// Permission-owned projections derived from the single candidate store.
    pub fn settings_fragments(&self) -> &PermissionPackageInstallSettingsFragments {
        &self.settings_fragments
    }
}

impl fmt::Debug for PermissionPackageInstallTransaction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PermissionPackageInstallTransaction")
            .field("package_name", &self.package_name)
            .field("settings_fragments", &self.settings_fragments)
            .field("report", &self.report)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for PermissionPackageInstallBatchTransaction {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PermissionPackageInstallBatchTransaction")
            .field("package_names", &self.package_names)
            .field("settings_fragments", &self.settings_fragments)
            .field("report", &self.report)
            .finish_non_exhaustive()
    }
}

#[derive(Default)]
struct PreparedPermissionInstallEffects {
    changed_users: BTreeSet<u32>,
    sync_users: BTreeSet<u32>,
    revoked_uids: BTreeSet<u32>,
    granted_uids: BTreeSet<u32>,
    installer_uid_modes: Vec<(u32, u32, i32)>,
    auto_revoke_modes: Vec<(u32, String, i32)>,
}

/// Read-only Package authority required by the Permission owner.
pub trait PermissionPackageSource: Send + Sync {
    /// Original Package state lookup for getGrantedPermissionsInternal: appId and the queried
    /// user's instant state, without installed/visibility or declaration-policy filtering.
    fn grant_query_facts(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<(u32, bool)>, String>;
    /// Live appId of an installed package for PermissionPolicy's grant query.
    fn permission_policy_package_app_id(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<u32>, String>;
    fn package_snapshot(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<PermissionPackageSnapshot>, String>;
    fn package_snapshot_for_uid(
        &self,
        uid: u32,
    ) -> Result<Option<PermissionPackageSnapshot>, String>;
    fn packages_for_app_id(
        &self,
        app_id: u32,
        user_id: u32,
    ) -> Result<Vec<PermissionPackageSnapshot>, String>;
    fn installed_packages(&self, user_id: u32) -> Result<Vec<PermissionPackageSnapshot>, String>;
    fn installed_packages_in_scan_order(&self) -> Result<Vec<PermissionPackageSnapshot>, String>;
    /// Original PackageManagerInternal.forEachPackage traversal, not boot scan order.
    fn permission_update_packages(&self) -> Result<Vec<PermissionPackageSnapshot>, String> {
        Err("Permission update-all Package state traversal is not attached".to_owned())
    }
    /// Live Package state and policy for the Permission registry's current definitions.
    /// Legacy owners may still await their ordered boot-removal callback.
    fn permission_restore_facts(&self, _package_name: &str, _users: &[u32],
        _definitions: &[PermissionDefinition])
        -> Result<Option<PermissionRestorePackageFacts>, String> {
        Err("Permission restorePermissionState facts are not attached".to_owned())
    }
    fn filter_app_access(
        &self,
        package_name: &str,
        calling_uid: u32,
        user_id: u32,
    ) -> Result<bool, String>;
}

/// User authority required for existence/restriction and lifecycle validation.
pub trait PermissionUserSource: Send + Sync {
    fn user_exists(&self, user_id: u32) -> Result<bool, String>;
    fn user_ids(&self) -> Result<Vec<u32>, String>;
    fn user_ids_including_pre_created(&self) -> Result<Vec<u32>, String>;
    fn has_restriction(&self, user_id: u32, restriction: &str) -> Result<bool, String>;
}

/// Permission check source used only to authorize the current Binder caller.
pub trait PermissionCallerAuthorizer: Send + Sync {
    fn uid_has_permission(&self, uid: u32, permission_name: &str) -> Result<bool, String>;
}

/// Package Settings' runtime-permission persistence adapter. Scheduling must succeed before
/// ordinary state publication; synchronous callers publish the exact live state first so the
/// Package writer can pull it on the original AOSP boundary.
pub trait PermissionPersistenceScheduler: Send + Sync {
    fn schedule_write(&self, user_id: u32) -> Result<(), String>;
    /// Runs Package Settings' synchronous writer. The Package owner must pull Permission's
    /// current grant snapshot through [`PermissionRuntimePermissionPersistenceProjection`] while
    /// performing this call; Permission never hands the file owner a prebuilt XML document.
    fn write_sync(&self, user_id: u32) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    /// Makes Package Settings synchronously read/recover this user through Permission's apply
    /// projection, or confirms the same generation was already recovered. It must return only
    /// after legacy reconciliation and Package metadata recovery are complete.
    fn ensure_recovered(&self, user_id: u32) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    fn cancel_user(&self, user_id: u32) -> Result<(), String>;
}

/// AppOps calls owned by AppOpsService for auto-revoke exemptions.
pub trait PermissionAutoRevokeAppOps: Send + Sync {
    fn check_mode(&self, op: u32, uid: u32, package_name: &str) -> Result<i32, String>;
    fn set_mode(&self, op: u32, uid: u32, package_name: &str, mode: i32) -> Result<(), String>;

    /// PackageInstaller's UID-mode mutation. AppOps retains its mode table and persistence.
    fn set_uid_mode(&self, op: u32, uid: u32, mode: i32) -> Result<(), String> {
        let _ = (op, uid, mode);
        Err("AppOps UID-mode install effect is not attached".to_owned())
    }
}

/// API-34 `PermissionPolicyInternal` initialization edge.
///
/// This is intentionally separate from [`PermissionSoftRestrictedPolicy`].  The callback and
/// per-user initialized state belong to `PermissionPolicyService`; D05 Storage facts only decide
/// a live soft-restricted grant and must never become a synthetic `systemReady` prerequisite.
pub trait PermissionPolicyInitialization: Send + Sync {
    /// Live `PermissionPolicyInternal.isInitialized(userId)` state used by install reconciliation.
    fn permission_policy_initialized(&self, user_id: u32) -> Result<bool, String> {
        let _ = user_id;
        Err("PermissionPolicy initialization source is not attached".to_owned())
    }

    /// Installs API-34 `PermissionPolicyInternal.OnInitializedCallback`.
    ///
    /// This mirrors the original setter: a later call replaces the stored callback and never
    /// replays already initialized users. Permission supplies only the callback body which
    /// reruns `updateAllPermissions` against live Package/User authorities.
    fn set_on_initialized_callback(
        &self,
        callback: Arc<dyn PermissionPolicyInitializedCallback>,
    ) -> Result<(), String> {
        let _ = callback;
        Err("PermissionPolicy initialized callback sink is not attached".to_owned())
    }
}

/// Dynamic `SoftRestrictedPermissionPolicy` decision owned by PermissionPolicy/Storage.
///
/// API-34 evaluates this at the grant call site from current permission flags, every package in
/// the UID, and StorageManager's legacy-storage state. It must therefore never be cached in a
/// Package boot snapshot or used as PermissionPolicy initialization state.
pub trait PermissionSoftRestrictedPolicy: Send + Sync {
    fn may_grant_permission(
        &self,
        package_name: &str,
        app_id: u32,
        user_id: u32,
        permission_name: &str,
    ) -> Result<bool, String>;
}

/// Permission-owned body of API-34 `PermissionPolicyInternal.OnInitializedCallback`.
pub trait PermissionPolicyInitializedCallback: Send + Sync + 'static {
    fn on_initialized(&self, user_id: u32) -> Result<(), String>;
}

/// Host-owned effects retaining ActivityManager/FgThread authority and ordering.
pub trait PermissionOwnerEffects: Send + Sync {
    fn kill_uid_for_permission_change(
        &self,
        app_id: u32,
        user_id: i32,
        reason: &str,
    ) -> Result<(), String>;
    /// The original Permission Handler post, retaining its actual failure carrier. Diagnostic
    /// implementations retain only their existing text; they do not manufacture a Throwable.
    fn kill_uid_for_permission_change_typed(&self, app_id: u32, user_id: i32, reason: &str)
        -> Result<(), PermissionOwnerError> {
        self.kill_uid_for_permission_change(app_id, user_id, reason).map_err(external)
    }
    fn permissions_changed(&self, uid: u32) -> Result<(), String>;
    fn permission_definitions_changed(&self, async_write: bool) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

/// Process-local API-34 runtime-permission-state notification edge.
///
/// Permission owns the mutation and supplies the exact package/user pair after publishing the
/// state.  The system-server composition retains the listener registry and moves delivery onto
/// the already-existing FgThread Handler; the owner never creates a queue or infers a package
/// from a UID.
pub trait PermissionPolicyRuntimePermissionStateNotifier: Send + Sync {
    fn runtime_permission_state_changed(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), String>;
}

#[cfg(test)]
struct NoRegisteredPermissionPolicyRuntimeListener;

#[cfg(test)]
impl PermissionPolicyRuntimePermissionStateNotifier
    for NoRegisteredPermissionPolicyRuntimeListener
{
    fn runtime_permission_state_changed(
        &self,
        _package_name: &str,
        _user_id: u32,
    ) -> Result<(), String> {
        // The standalone owner tests model the pre-PermissionPolicy onStart phase, where the
        // original local listener list is empty and a committed mutation has no policy callback.
        Ok(())
    }
}

/// The real API-34 `PermissionControllerManager` client constructed during Permission
/// `onSystemReady`. Its implementation owns Package component resolution, AMS binding,
/// ServiceConnector death/rebind, pipe/future transport, and the PermissionController process.
pub trait RuntimePermissionControllerManager: Send + Sync + 'static {
    /// Starts `getRuntimePermissionBackup`; completion must be dispatched on `callback_executor`.
    /// As in PermissionControllerManager, asynchronous transport failure completes with an empty
    /// payload instead of suppressing the callback.
    fn get_runtime_permission_backup(
        &self,
        user_id: u32,
        callback_executor: Arc<dyn Executor>,
        callback: Box<dyn FnOnce(Vec<u8>) + Send>,
    ) -> Result<(), String>;

    /// Starts the one-way pipe transfer for `stageAndApplyRuntimePermissionsBackup`.
    fn stage_and_apply_runtime_permissions_backup(
        &self,
        backup: Vec<u8>,
        user_id: u32,
    ) -> Result<(), String>;

    /// Starts `applyStagedRuntimePermissionBackup`. The implementation must preserve
    /// PermissionControllerManager's clear/restore-calling-identity boundary before dispatching
    /// the callback on `callback_executor`; asynchronous failure completes with `true` so Package
    /// continues attempting delayed restores.
    fn apply_staged_runtime_permission_backup(
        &self,
        package_name: String,
        user_id: u32,
        callback_executor: Arc<dyn Executor>,
        callback: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String>;
}

#[derive(Clone)]
struct RuntimePermissionControllerAttachment {
    manager: Arc<dyn RuntimePermissionControllerManager>,
    callback_executor: Arc<dyn Executor>,
}

/// Permission-owned grants/flags sampled for Package Settings' one physical
/// `runtime-permissions.xml` writer.
///
/// The value deliberately contains no Settings version, fingerprint, path, recovery state, or
/// write acknowledgement. `package_generation` binds every package/shared-user identity used to
/// form the snapshot to one Package authority generation; Package must revalidate that generation
/// immediately before committing its file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionRuntimePermissionGrantSnapshot {
    package_generation: u64,
    user_id: u32,
    package_permissions: BTreeMap<String, Vec<RuntimePermissionRecord>>,
    shared_user_permissions: BTreeMap<String, Vec<RuntimePermissionRecord>>,
}

impl PermissionRuntimePermissionGrantSnapshot {
    pub fn new(
        package_generation: u64,
        user_id: u32,
        package_permissions: BTreeMap<String, Vec<RuntimePermissionRecord>>,
        shared_user_permissions: BTreeMap<String, Vec<RuntimePermissionRecord>>,
    ) -> Result<Self, PermissionOwnerError> {
        if package_generation == 0 {
            return Err(PermissionOwnerError::InvalidArgument(
                "runtime-permission persistence requires a non-zero Package generation".to_owned(),
            ));
        }
        Ok(Self {
            package_generation,
            user_id,
            package_permissions,
            shared_user_permissions,
        })
    }

    pub fn package_generation(&self) -> u64 {
        self.package_generation
    }

    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    pub fn package_permissions(&self) -> &BTreeMap<String, Vec<RuntimePermissionRecord>> {
        &self.package_permissions
    }

    pub fn shared_user_permissions(&self) -> &BTreeMap<String, Vec<RuntimePermissionRecord>> {
        &self.shared_user_permissions
    }
}

/// Zero-state callback surface attached to Package Settings' physical persistence owner.
///
/// Clones retain only the one Permission owner. They do not cache grants, Package identities, or
/// a file generation. Package supplies identities from one live generation on every callback.
#[derive(Clone)]
pub struct PermissionRuntimePermissionPersistenceProjection(Arc<PermissionManagerOwner>);

impl PermissionRuntimePermissionPersistenceProjection {
    fn new(owner: Arc<PermissionManagerOwner>) -> Self {
        Self(owner)
    }

    pub fn snapshot_for_package_generation(
        &self,
        user_id: u32,
        package_generation: u64,
        identities: &[PermissionPackageIdentity],
    ) -> Result<PermissionRuntimePermissionGrantSnapshot, PermissionOwnerError> {
        self.0
            .runtime_permission_grant_snapshot(user_id, package_generation, identities)
    }

    pub fn apply_for_package_generation(
        &self,
        snapshot: PermissionRuntimePermissionGrantSnapshot,
        identities: &[PermissionPackageIdentity],
        upgrade_from_pre_r: bool,
    ) -> Result<(), PermissionOwnerError> {
        self.0
            .apply_runtime_permission_grant_snapshot(snapshot, identities, upgrade_from_pre_r)
    }
}

/// Immutable caller identity captured at the Binder entry before any identity clear.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PermissionCaller {
    pub uid: u32,
    pub pid: i32,
}

impl PermissionCaller {
    pub fn user_id(self) -> u32 {
        self.uid / PER_USER_RANGE
    }

    pub fn app_id(self) -> u32 {
        self.uid % PER_USER_RANGE
    }
}

/// Exact owner state plus its narrow dependencies.
pub struct PermissionManagerOwner {
    store: Arc<RwLock<PermissionStore>>,
    packages: Arc<dyn PermissionPackageSource>,
    users: Arc<dyn PermissionUserSource>,
    authorizer: Arc<dyn PermissionCallerAuthorizer>,
    persistence: Arc<dyn PermissionPersistenceScheduler>,
    auto_revoke_appops: Arc<dyn PermissionAutoRevokeAppOps>,
    soft_restricted_policy: Arc<dyn PermissionSoftRestrictedPolicy>,
    effects: Arc<dyn PermissionOwnerEffects>,
    /// Same PermissionManager mHandler effects, before the FgThread listener wrapper.
    boot_handler_effects: Arc<dyn PermissionOwnerEffects>,
    policy_runtime_permission_notifier: Arc<dyn PermissionPolicyRuntimePermissionStateNotifier>,
    permission_controller: Mutex<Option<RuntimePermissionControllerAttachment>>,
    has_no_delayed_permission_backup: Arc<Mutex<BTreeSet<u32>>>,
    package_reconciliation_complete: AtomicBool,
    acknowledged_package_generation: AtomicU64,
    /// Highest Package generation admitted by the stateless persistence callback. This is a
    /// stale-receipt fence, not a Package snapshot or a second generation authority.
    runtime_persistence_package_generation: AtomicU64,
    /// One recovery receipt per user. Grants remain solely in `store`; this map only prevents a
    /// delayed/duplicated Package file callback from reapplying state after mutations begin.
    runtime_persistence_recovered_users: Mutex<BTreeMap<u32, u64>>,
    /// Sole unpublished Permission participant for Package's serialized install authority.
    /// This does not copy Package state; it only prevents duplicate generation/token receipts.
    in_flight_package_install: Mutex<Option<PermissionPackageInstallIdentity>>,
}

impl PermissionManagerOwner {
    pub fn read_legacy_permissions_before_scan(&self,
        permissions: Vec<PermissionDefinition>, trees: Vec<PermissionDefinition>)
        -> Result<(), PermissionOwnerError> {
        for (is_tree, definitions) in [(false, permissions), (true, trees)] {
            let mut store = self.store.write().map_err(|_| poisoned("Legacy permission definitions"))?;
            for mut definition in definitions {
                if !is_tree {
                    if let Some(config) = store.registry().permission(definition.name())
                        .filter(|existing| existing.permission_type() == PermissionType::Config) {
                        definition = definition.with_retained_definition_state(config);
                    }
                }
                let label = definition.non_localized_label().map(str::to_owned);
                definition.mark_unreconciled();
                // The legacy constructor is unreconciled but retains PermissionInfo's text.
                definition = definition.with_non_localized_text(label, None);
                if is_tree { store.registry_mut().add_permission_tree(definition); }
                else { store.registry_mut().add_permission(definition); }
            }
        }
        Ok(())
    }

    pub fn read_legacy_uid_states_before_scan(&self,
        states: Vec<PermissionBootLegacyUidPermissionState>) -> Result<(), PermissionOwnerError> {
        for state in states {
            let mut store = self.store.write().map_err(|_| poisoned("Legacy UID permission state"))?;
            let mut uid = crate::native_permission_state::state::UidPermissionState::default();
            uid.set_missing(state.missing);
            for record in state.permissions {
                let name = record.name();
                if name.and_then(|name| store.registry().permission(name)).is_none() {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PermissionManager",
                        &format!("Unknown permission: {}", name.unwrap_or("null")));
                    continue;
                }
                uid.put_permission(name.expect("canonical known permission"), record.is_granted(), record.flags());
            }
            let user = store.user_state_mut(state.user_id);
            user.set_install_permissions_fixed(&state.package_name, state.install_permissions_fixed);
            user.replace_uid_state(state.app_id, uid);
        }
        Ok(())
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_with_policy_runtime_permission_notifier(
        store: Arc<RwLock<PermissionStore>>,
        packages: Arc<dyn PermissionPackageSource>,
        users: Arc<dyn PermissionUserSource>,
        authorizer: Arc<dyn PermissionCallerAuthorizer>,
        persistence: Arc<dyn PermissionPersistenceScheduler>,
        auto_revoke_appops: Arc<dyn PermissionAutoRevokeAppOps>,
        soft_restricted_policy: Arc<dyn PermissionSoftRestrictedPolicy>,
        effects: Arc<dyn PermissionOwnerEffects>,
        boot_handler_effects: Arc<dyn PermissionOwnerEffects>,
        policy_runtime_permission_notifier: Arc<dyn PermissionPolicyRuntimePermissionStateNotifier>,
    ) -> Self {
        Self {
            store,
            packages,
            users,
            authorizer,
            persistence,
            auto_revoke_appops,
            soft_restricted_policy,
            effects,
            boot_handler_effects,
            policy_runtime_permission_notifier,
            permission_controller: Mutex::new(None),
            has_no_delayed_permission_backup: Arc::new(Mutex::new(BTreeSet::new())),
            package_reconciliation_complete: AtomicBool::new(false),
            acknowledged_package_generation: AtomicU64::new(0),
            runtime_persistence_package_generation: AtomicU64::new(0),
            runtime_persistence_recovered_users: Mutex::new(BTreeMap::new()),
            in_flight_package_install: Mutex::new(None),
        }
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        store: Arc<RwLock<PermissionStore>>,
        packages: Arc<dyn PermissionPackageSource>,
        users: Arc<dyn PermissionUserSource>,
        authorizer: Arc<dyn PermissionCallerAuthorizer>,
        persistence: Arc<dyn PermissionPersistenceScheduler>,
        auto_revoke_appops: Arc<dyn PermissionAutoRevokeAppOps>,
        soft_restricted_policy: Arc<dyn PermissionSoftRestrictedPolicy>,
        effects: Arc<dyn PermissionOwnerEffects>,
    ) -> Self {
        Self::new_with_policy_runtime_permission_notifier(
            store,
            packages,
            users,
            authorizer,
            persistence,
            auto_revoke_appops,
            soft_restricted_policy,
            Arc::clone(&effects),
            effects,
            Arc::new(NoRegisteredPermissionPolicyRuntimeListener),
        )
    }

    pub fn store(&self) -> &Arc<RwLock<PermissionStore>> {
        &self.store
    }

    pub fn runtime_permission_persistence_projection(
        self: &Arc<Self>,
    ) -> PermissionRuntimePermissionPersistenceProjection {
        PermissionRuntimePermissionPersistenceProjection::new(Arc::clone(self))
    }

    /// Live, unfiltered local-service read used by PermissionPolicyService.
    pub(crate) fn permission_policy_grant_state(
        &self,
        package_name: &str,
        user_id: u32,
        permission_name: &str,
    ) -> Result<(bool, u32), PermissionOwnerError> {
        if !self.users.user_exists(user_id).map_err(external)? {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "Unknown user {user_id}"
            )));
        }
        // Preserve Package -> Permission lock order and read Package live on every query.
        let app_id = self
            .packages
            .permission_policy_package_app_id(package_name, user_id)
            .map_err(external)?
            .ok_or_else(|| {
                PermissionOwnerError::InvalidArgument(format!(
                    "Unknown package {package_name} for user {user_id}"
                ))
            })?;
        let store = self
            .store
            .read()
            .map_err(|_| poisoned("PermissionPolicy grant-state read"))?;
        if store.registry().permission(permission_name).is_none() {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "Unknown permission {permission_name}"
            )));
        }
        Ok(store.permission_state(user_id, app_id, permission_name))
    }

    fn notify_runtime_permission_state_changed(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), PermissionOwnerError> {
        self.policy_runtime_permission_notifier
            .runtime_permission_state_changed(package_name, user_id)
            .map_err(external)
    }

    /// Attaches the API-34 PermissionControllerManager constructed at `onSystemReady` together
    /// with the Executor returned by the same process-shared `PermissionThread` instance.
    pub fn attach_runtime_permission_controller_manager(
        &self,
        manager: Arc<dyn RuntimePermissionControllerManager>,
        callback_executor: Arc<dyn Executor>,
    ) -> Result<(), PermissionOwnerError> {
        let mut slot = self
            .permission_controller
            .lock()
            .map_err(|_| poisoned("PermissionControllerManager attachment"))?;
        if slot.is_some() {
            return Err(PermissionOwnerError::InvalidArgument(
                "PermissionControllerManager was attached more than once".to_owned(),
            ));
        }
        *slot = Some(RuntimePermissionControllerAttachment {
            manager,
            callback_executor,
        });
        Ok(())
    }

    fn runtime_permission_controller(
        &self,
    ) -> Result<RuntimePermissionControllerAttachment, PermissionOwnerError> {
        self.permission_controller
            .lock()
            .map_err(|_| poisoned("PermissionControllerManager attachment"))?
            .clone()
            .ok_or_else(|| {
                PermissionOwnerError::External(
                    "PermissionControllerManager is unavailable before Permission onSystemReady"
                        .to_owned(),
                )
            })
    }

    /// Opens live install effects only after boot declaration registration, runtime restore, and
    /// final scan-order grant reconciliation completed.
    pub fn mark_package_reconciliation_complete(&self) -> Result<(), PermissionOwnerError> {
        self.package_reconciliation_complete
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| {
                PermissionOwnerError::InvalidArgument(
                    "Package permission reconciliation was already marked complete".to_owned(),
                )
            })?;
        Ok(())
    }

    /// Captures Permission's exact API-34 Health definition projection for the one AppOps
    /// catalog construction. This is deliberately a registry read rather than a prefix rule or
    /// a Permission-side cache; a missing/corrupt restored definition state remains an error.
    pub fn api34_appops_health_permissions(
        &self,
    ) -> Result<BTreeSet<String>, PermissionOwnerError> {
        self.store
            .read()
            .map_err(|_| poisoned("API-34 Health AppOps projection"))?
            .api34_appops_health_permissions()
            .map_err(|error| PermissionOwnerError::External(error.to_string()))
    }

    pub fn permission_definition(
        &self,
        caller: PermissionCaller,
        permission_name: &str,
        op_package_name: &str,
    ) -> Result<Option<PermissionDefinition>, PermissionOwnerError> {
        if permission_name.is_empty() || op_package_name.is_empty() {
            return Err(PermissionOwnerError::InvalidArgument(
                "permission and operation package must be non-empty".to_owned(),
            ));
        }
        if self
            .packages
            .package_snapshot_for_uid(caller.uid)
            .map_err(external)?
            .map_or(false, |p| p.instant_app)
        {
            return Ok(None);
        }
        let definition = self
            .store
            .read()
            .map_err(|_| poisoned("Permission definition read"))?
            .registry()
            .permission(permission_name)
            .cloned();
        let Some(definition) = definition else {
            return Ok(None);
        };
        if self
            .packages
            .filter_app_access(definition.package_name(), caller.uid, caller.user_id())
            .map_err(external)?
        {
            return Ok(None);
        }
        Ok(Some(definition))
    }

    /// The flags=0 permission-group projection consumed by HealthConnectManager. Permission
    /// owns the registry; Package owns caller instant-app identity and visibility filtering.
    pub fn permission_group(
        &self,
        caller: PermissionCaller,
        group_name: &str,
    ) -> Result<Option<PermissionGroupDefinition>, PermissionOwnerError> {
        if self.is_instant_app_uid(caller.uid)? {
            return Ok(None);
        }
        let group = self.store.read()
            .map_err(|_| poisoned("Permission group read"))?
            .registry().permission_group(group_name).cloned();
        let Some(group) = group else {
            return Ok(None);
        };
        if self.packages.filter_app_access(group.package_name(), caller.uid, caller.user_id())
            .map_err(external)?
        {
            // API 34 emits this event only for a present but hidden group, outside mLock.
            // EventLog write failures do not turn the nullable query into an owner error.
            native_framework::native_log_output::security_event("186113473", caller.uid as i32, group_name);
            return Ok(None);
        }
        Ok(Some(group))
    }

    pub fn all_permission_groups(
        &self,
        caller: PermissionCaller,
    ) -> Result<Vec<PermissionGroupDefinition>, PermissionOwnerError> {
        if self
            .packages
            .package_snapshot_for_uid(caller.uid)
            .map_err(external)?
            .map_or(false, |p| p.instant_app)
        {
            return Ok(Vec::new());
        }
        let groups = self
            .store
            .read()
            .map_err(|_| poisoned("Permission group read"))?
            .registry()
            .permission_groups()
            .cloned()
            .collect::<Vec<_>>();
        groups
            .into_iter()
            .filter_map(|group| {
                match self.packages.filter_app_access(
                    group.package_name(),
                    caller.uid,
                    caller.user_id(),
                ) {
                    Ok(false) => Some(Ok(group)),
                    Ok(true) => None,
                    Err(error) => Some(Err(external(error))),
                }
            })
            .collect()
    }

    pub fn permissions_by_group(
        &self,
        caller: PermissionCaller,
        group_name: Option<&str>,
    ) -> Result<Vec<PermissionDefinition>, PermissionOwnerError> {
        if self.is_instant_app_uid(caller.uid)? {
            return Ok(Vec::new());
        }
        let definitions = self
            .store
            .read()
            .map_err(|_| poisoned("Permission query read"))?
            .registry()
            .permissions()
            .filter(|permission| permission.group() == group_name)
            .cloned()
            .collect::<Vec<_>>();
        definitions
            .into_iter()
            .filter_map(|permission| {
                match self.packages.filter_app_access(
                    permission.package_name(),
                    caller.uid,
                    caller.user_id(),
                ) {
                    Ok(false) => Some(Ok(permission)),
                    Ok(true) => None,
                    Err(error) => Some(Err(external(error))),
                }
            })
            .collect()
    }

    pub fn check_package_permission(
        &self,
        caller: PermissionCaller,
        package_name: &str,
        permission_name: &str,
        user_id: u32,
    ) -> Result<i32, PermissionOwnerError> {
        if !self.users.user_exists(user_id).map_err(external)? {
            return Ok(crate::native_permission_state::state::PERMISSION_DENIED);
        }
        let Some(package) = self
            .packages
            .package_snapshot(package_name, user_id)
            .map_err(external)?
        else {
            return Ok(crate::native_permission_state::state::PERMISSION_DENIED);
        };
        // `PermissionManagerServiceImpl.checkPermissionInternal` consults AppsFilter with the
        // original Binder caller even though the package permission itself is checked in the
        // requested user. In particular, AppOps' system-context user-0 check must not bypass the
        // caller that requested the mode mutation.
        if self
            .packages
            .filter_app_access(package_name, caller.uid, user_id)
            .map_err(external)?
        {
            return Ok(crate::native_permission_state::state::PERMISSION_DENIED);
        }
        Ok(self
            .store
            .read()
            .map_err(|_| poisoned("Permission check read"))?
            .check_app_id_permission(
                user_id,
                package.app_id,
                package.instant_app,
                permission_name,
            ))
    }

    pub fn check_uid_permission(
        &self,
        uid: u32,
        permission_name: &str,
    ) -> Result<i32, PermissionOwnerError> {
        let user_id = uid / PER_USER_RANGE;
        if !self.users.user_exists(user_id).map_err(external)? {
            return Ok(crate::native_permission_state::state::PERMISSION_DENIED);
        }
        let package = self
            .packages
            .package_snapshot_for_uid(uid)
            .map_err(external)?;
        Ok(self
            .store
            .read()
            .map_err(|_| poisoned("UID permission check read"))?
            .check_uid_permission(
                uid,
                package.as_ref().map(|package| package.app_id),
                package
                    .as_ref()
                    .map_or(false, |package| package.instant_app),
                permission_name,
            ))
    }

    /// Package-owned instant-app identity query used by Framework entry-point gating.
    /// Package is consulted before Permission state so this helper cannot invert the owner locks.
    pub fn is_instant_app_uid(&self, uid: u32) -> Result<bool, PermissionOwnerError> {
        Ok(self
            .packages
            .package_snapshot_for_uid(uid)
            .map_err(external)?
            .map_or(false, |package| package.instant_app))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_dynamic_permission(
        &self,
        caller: PermissionCaller,
        permission_name: &str,
        protection_level: u32,
        flags: u32,
        group: Option<String>,
        non_localized_label: String,
        non_localized_description: Option<String>,
        async_write: bool,
    ) -> Result<bool, PermissionOwnerError> {
        if permission_name.is_empty() {
            return Err(PermissionOwnerError::InvalidArgument(
                "empty permission name".to_owned(),
            ));
        }
        if self.is_instant_app_uid(caller.uid)? {
            return Err(PermissionOwnerError::Security(
                "Instant applications cannot add permissions".to_owned(),
            ));
        }
        if non_localized_label.is_empty() {
            return Err(PermissionOwnerError::Security(
                "A dynamic permission must have a label".to_owned(),
            ));
        }
        let mut store = self
            .store
            .write()
            .map_err(|_| poisoned("Dynamic permission write"))?;
        let tree = store
            .registry()
            .find_permission_tree(permission_name)
            .cloned()
            .ok_or_else(|| {
                PermissionOwnerError::Security(format!("No permission tree owns {permission_name}"))
            })?;
        if caller.uid != ROOT_UID && caller.app_id() != SYSTEM_UID && caller.app_id() != tree.uid()
        {
            return Err(PermissionOwnerError::Security(format!(
                "uid {} does not own permission tree {}",
                caller.uid,
                tree.name()
            )));
        }
        let added = store.registry().permission(permission_name).is_none();
        if let Some(existing) = store.registry().permission(permission_name) {
            if existing.permission_type() != PermissionType::Dynamic
                || existing.package_name() != tree.package_name()
            {
                return Err(PermissionOwnerError::Security(format!(
                    "Cannot replace non-dynamic permission {permission_name}"
                )));
            }
        }
        if tree.uid() != SYSTEM_UID {
            let current_footprint = store
                .registry()
                .permissions()
                .filter(|permission| permission.uid() == tree.uid())
                .map(permission_footprint)
                .sum::<usize>();
            let incoming_footprint = utf16_len(permission_name) * 2
                + utf16_len(&non_localized_label)
                + non_localized_description.as_deref().map_or(0, utf16_len);
            if current_footprint.saturating_add(incoming_footprint) > 32_768 {
                return Err(PermissionOwnerError::Security(
                    "Permission tree size cap exceeded".to_owned(),
                ));
            }
        }
        let protection_level = fix_protection_level(protection_level);
        store.registry_mut().add_permission(
            PermissionDefinition::new(
                permission_name,
                tree.package_name(),
                PermissionType::Dynamic,
                protection_level,
                flags,
                tree.uid(),
            )
            .with_group(group)
            .with_non_localized_text(Some(non_localized_label), non_localized_description),
        );
        drop(store);
        self.effects
            .permission_definitions_changed(async_write)
            .map_err(PermissionOwnerError::Callback)?;
        Ok(added)
    }

    pub fn remove_dynamic_permission(
        &self,
        caller: PermissionCaller,
        permission_name: &str,
    ) -> Result<bool, PermissionOwnerError> {
        if self.is_instant_app_uid(caller.uid)? {
            return Err(PermissionOwnerError::Security(
                "Instant applications cannot remove permissions".to_owned(),
            ));
        }
        let mut store = self
            .store
            .write()
            .map_err(|_| poisoned("Dynamic permission removal"))?;
        let tree = store
            .registry()
            .find_permission_tree(permission_name)
            .cloned()
            .ok_or_else(|| {
                PermissionOwnerError::Security(format!("No permission tree owns {permission_name}"))
            })?;
        if caller.uid != ROOT_UID && caller.app_id() != SYSTEM_UID && caller.app_id() != tree.uid()
        {
            return Err(PermissionOwnerError::Security(format!(
                "uid {} does not own permission tree {}",
                caller.uid,
                tree.name()
            )));
        }
        let removable = store
            .registry()
            .permission(permission_name)
            .map_or(false, |permission| {
                permission.permission_type() == PermissionType::Dynamic
                    && permission.package_name() == tree.package_name()
            });
        if !removable {
            return Ok(false);
        }
        let mut next = store.clone();
        next.registry_mut().remove_permission(permission_name);
        let affected = next.remove_permission_from_all_users(permission_name);
        let affected_users = affected
            .iter()
            .map(|(user_id, _)| *user_id)
            .collect::<BTreeSet<_>>();
        for user_id in affected_users {
            self.persistence.schedule_write(user_id).map_err(external)?;
        }
        *store = next;
        drop(store);
        self.effects
            .permission_definitions_changed(false)
            .map_err(PermissionOwnerError::Callback)?;
        for (user_id, app_id) in affected {
            self.effects
                .permissions_changed(compose_uid(user_id, app_id)?)
                .map_err(external)?;
            self.effects
                .kill_uid_for_permission_change(
                    app_id,
                    signed_user_id(user_id)?,
                    "dynamic permission removed",
                )
                .map_err(external)?;
        }
        Ok(true)
    }

    pub fn permission_flags(
        &self,
        caller: PermissionCaller,
        package_name: &str,
        permission_name: &str,
        user_id: u32,
    ) -> Result<u32, PermissionOwnerError> {
        if !self.users.user_exists(user_id).map_err(external)? {
            return Ok(0);
        }
        self.enforce_any(
            caller.uid,
            &[
                GET_RUNTIME_PERMISSIONS,
                GRANT_RUNTIME_PERMISSIONS,
                REVOKE_RUNTIME_PERMISSIONS,
            ],
        )?;
        self.enforce_cross_user(caller, user_id, true, false)?;
        let Some(package) = self
            .packages
            .package_snapshot(package_name, user_id)
            .map_err(external)?
        else {
            return Ok(0);
        };
        if self
            .packages
            .filter_app_access(package_name, caller.uid, user_id)
            .map_err(external)?
        {
            return Ok(0);
        }
        let store = self
            .store
            .read()
            .map_err(|_| poisoned("Permission flags read"))?;
        if store.registry().permission(permission_name).is_none() {
            return Ok(0);
        }
        Ok(store
            .permission_state(user_id, package.app_id, permission_name)
            .1)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_permission_flags(
        &self,
        caller: PermissionCaller,
        package_name: &str,
        permission_name: &str,
        user_id: u32,
        mut mask: u32,
        mut values: u32,
        check_adjust_policy: bool,
    ) -> Result<bool, PermissionOwnerError> {
        if !self.users.user_exists(user_id).map_err(external)? {
            return Ok(false);
        }
        self.enforce_cross_user(caller, user_id, true, true)?;
        self.enforce_any(
            caller.uid,
            &[GRANT_RUNTIME_PERMISSIONS, REVOKE_RUNTIME_PERMISSIONS],
        )?;
        if caller.uid != SYSTEM_UID
            && caller.uid != ROOT_UID
            && mask & FLAG_PERMISSION_POLICY_FIXED != 0
        {
            if check_adjust_policy {
                if !self.has_permission(caller.uid, ADJUST_RUNTIME_PERMISSIONS_POLICY)? {
                    return Err(PermissionOwnerError::Security(format!(
                        "uid {} lacks {ADJUST_RUNTIME_PERMISSIONS_POLICY}",
                        caller.uid
                    )));
                }
            } else {
                let target_sdk = self
                    .packages
                    .package_snapshot_for_uid(caller.uid)
                    .map_err(external)?
                    .map_or(i32::MAX, |package| package.target_sdk_version);
                if target_sdk >= ANDROID_Q_API_LEVEL {
                    return Err(PermissionOwnerError::InvalidArgument(format!(
                        "{ADJUST_RUNTIME_PERMISSIONS_POLICY} must be checked for target SDK {target_sdk}"
                    )));
                }
            }
        }
        if caller.uid != SYSTEM_UID {
            mask &= !(FLAG_PERMISSION_SYSTEM_FIXED | FLAG_PERMISSION_GRANTED_BY_DEFAULT);
            values &= !(FLAG_PERMISSION_SYSTEM_FIXED
                | FLAG_PERMISSION_GRANTED_BY_DEFAULT
                | FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT
                | FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT
                | FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT
                | FLAG_PERMISSION_APPLY_RESTRICTION);
            if permission_name != POST_NOTIFICATIONS
                && caller.uid != SHELL_UID
                && caller.uid != ROOT_UID
            {
                values &= !FLAG_PERMISSION_REVIEW_REQUIRED;
            }
        }
        if mask & !MASK_PERMISSION_FLAGS_ALL != 0 {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "invalid permission flags mask={mask:#x} values={values:#x}"
            )));
        }
        // `PermissionManagerServiceImpl.updatePermissionFlagsInternal` logs and returns when
        // the package vanished between AppOps' package lookup and this update. It only reports
        // an invalid package to a caller when AppsFilter hides an extant package. Keep those
        // outcomes distinct so AppOps' REVOKED_COMPAT cleanup remains race-safe without
        // suppressing a real caller-visibility failure.
        let Some(package) = self
            .packages
            .package_snapshot(package_name, user_id)
            .map_err(external)?
        else {
            return Ok(false);
        };
        if self
            .packages
            .filter_app_access(package_name, caller.uid, user_id)
            .map_err(external)?
        {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "Unknown package: {package_name}"
            )));
        }
        let requested_by_uid = package.requests_permission(permission_name)
            || self
                .packages
                .packages_for_app_id(package.app_id, user_id)
                .map_err(external)?
                .iter()
                .any(|member| member.requests_permission(permission_name));
        let mut store = self
            .store
            .write()
            .map_err(|_| poisoned("Permission flags write"))?;
        let is_runtime_permission = store
            .registry()
            .permission(permission_name)
            .ok_or_else(|| {
                PermissionOwnerError::InvalidArgument(format!(
                    "Unknown permission {permission_name}"
                ))
            })?
            .is_runtime();
        let before = store.permission_state(user_id, package.app_id, permission_name);
        if before == (false, 0) && !requested_by_uid {
            return Ok(false);
        }
        if ((before.1 & !mask) | (values & mask)) == before.1 {
            return Ok(false);
        }
        let changed = store
            .update_permission_flags(user_id, package.app_id, permission_name, mask, values)
            .map_err(state_error)?;
        drop(store);
        if changed {
            if is_runtime_permission {
                self.notify_runtime_permission_state_changed(package_name, user_id)?;
                // onPermissionUpdatedNotifyListener follows the state notification and uses
                // Package's per-user runtime writer, not the global writeSettings path.
                self.persistence.schedule_write(user_id).map_err(external)?;
            } else {
                self.effects.permission_definitions_changed(true).map_err(PermissionOwnerError::Callback)?;
            }
            self.effects
                .permissions_changed(compose_uid(user_id, package.app_id)?)
                .map_err(external)?;
        }
        Ok(changed)
    }

    pub fn grant_runtime_permission(
        &self,
        caller: PermissionCaller,
        package_name: &str,
        permission_name: &str,
        user_id: u32,
    ) -> Result<bool, PermissionOwnerError> {
        self.mutate_runtime_permission(caller, package_name, permission_name, user_id, true, None)
    }

    pub fn update_permission_flags_for_all_apps(
        &self,
        caller: PermissionCaller,
        user_id: u32,
        mut mask: u32,
        values: u32,
    ) -> Result<bool, PermissionOwnerError> {
        if !self.users.user_exists(user_id).map_err(external)? {
            return Ok(false);
        }
        self.enforce_cross_user(caller, user_id, true, true)?;
        self.enforce_any(
            caller.uid,
            &[GRANT_RUNTIME_PERMISSIONS, REVOKE_RUNTIME_PERMISSIONS],
        )?;
        if mask & FLAG_PERMISSION_POLICY_FIXED != 0
            && !self.has_permission(caller.uid, ADJUST_RUNTIME_PERMISSIONS_POLICY)?
        {
            return Err(PermissionOwnerError::Security(format!(
                "uid {} lacks {ADJUST_RUNTIME_PERMISSIONS_POLICY}",
                caller.uid
            )));
        }
        if caller.uid != SYSTEM_UID {
            mask &= !(FLAG_PERMISSION_SYSTEM_FIXED | FLAG_PERMISSION_GRANTED_BY_DEFAULT);
        }
        if mask & !MASK_PERMISSION_FLAGS_ALL != 0 {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "invalid permission flags mask={mask:#x} values={values:#x}"
            )));
        }
        let mut store = self
            .store
            .write()
            .map_err(|_| poisoned("All-app permission flag write"))?;
        let mut next = store.clone();
        let changed = next
            .update_permission_flags_for_all(user_id, mask, values)
            .map_err(state_error)?;
        if changed {
            self.persistence.schedule_write(user_id).map_err(external)?;
            *store = next;
        }
        drop(store);
        if changed {
            let packages = self
                .packages
                .installed_packages(user_id)
                .map_err(external)?;
            let app_ids = packages
                .iter()
                .map(|package| package.app_id)
                .collect::<BTreeSet<_>>();
            for app_id in app_ids {
                self.effects
                    .permissions_changed(compose_uid(user_id, app_id)?)
                    .map_err(external)?;
            }
            for package in packages {
                self.notify_runtime_permission_state_changed(&package.package_name, user_id)?;
            }
        }
        Ok(changed)
    }

    pub fn revoke_runtime_permission(
        &self,
        caller: PermissionCaller,
        package_name: &str,
        permission_name: &str,
        user_id: u32,
        reason: Option<&str>,
    ) -> Result<bool, PermissionOwnerError> {
        self.mutate_runtime_permission(
            caller,
            package_name,
            permission_name,
            user_id,
            false,
            reason,
        )
    }

    pub fn should_show_request_permission_rationale(
        &self,
        caller: PermissionCaller,
        package_name: &str,
        permission_name: &str,
        user_id: u32,
    ) -> Result<bool, PermissionOwnerError> {
        self.enforce_cross_user(caller, user_id, false, false)?;
        let package = self.require_visible_package(caller, package_name, user_id)?;
        let package_uid = compose_uid(user_id, package.app_id)?;
        if caller.uid != ROOT_UID && caller.app_id() != SYSTEM_UID && caller.uid != package_uid {
            return Err(PermissionOwnerError::Security(format!(
                "uid {} cannot query rationale for {package_name}",
                caller.uid
            )));
        }
        let (granted, flags) = self
            .store
            .read()
            .map_err(|_| poisoned("Permission rationale read"))?
            .permission_state(user_id, package.app_id, permission_name);
        Ok(!granted
            && flags & FLAG_PERMISSION_USER_SET != 0
            && flags
                & (FLAG_PERMISSION_USER_FIXED
                    | FLAG_PERMISSION_POLICY_FIXED
                    | FLAG_PERMISSION_SYSTEM_FIXED)
                == 0)
    }

    pub fn is_permission_revoked_by_policy(
        &self,
        caller: PermissionCaller,
        package_name: &str,
        permission_name: &str,
        user_id: u32,
    ) -> Result<bool, PermissionOwnerError> {
        self.enforce_cross_user(caller, user_id, false, false)?;
        let package = self.require_visible_package(caller, package_name, user_id)?;
        let (granted, flags) = self
            .store
            .read()
            .map_err(|_| poisoned("Permission policy-revoke read"))?
            .permission_state(user_id, package.app_id, permission_name);
        Ok(!granted && flags & FLAG_PERMISSION_POLICY_FIXED != 0)
    }

    fn mutate_runtime_permission(
        &self,
        caller: PermissionCaller,
        package_name: &str,
        permission_name: &str,
        user_id: u32,
        grant: bool,
        reason: Option<&str>,
    ) -> Result<bool, PermissionOwnerError> {
        self.enforce_cross_user(caller, user_id, true, true)?;
        self.enforce_any(
            caller.uid,
            &[if grant {
                GRANT_RUNTIME_PERMISSIONS
            } else {
                REVOKE_RUNTIME_PERMISSIONS
            }],
        )?;
        self.enforce_shell_restriction(caller, user_id)?;
        let package = self.require_visible_package(caller, package_name, user_id)?;
        let caller_is_permission_controller = self
            .packages
            .package_snapshot_for_uid(caller.uid)
            .map_err(external)?
            .map_or(false, |package| package.permission_controller);
        let override_policy = self.has_permission(caller.uid, ADJUST_RUNTIME_PERMISSIONS_POLICY)?;
        let requested_by_uid = package.requests_permission(permission_name)
            || self
                .packages
                .packages_for_app_id(package.app_id, user_id)
                .map_err(external)?
                .iter()
                .any(|member| member.requests_permission(permission_name));
        if !requested_by_uid {
            return Err(PermissionOwnerError::Security(format!(
                "Package {package_name} has not requested {permission_name}"
            )));
        }
        let mut store = self
            .store
            .write()
            .map_err(|_| poisoned("Runtime permission write"))?;
        let definition = store
            .registry()
            .permission(permission_name)
            .cloned()
            .ok_or_else(|| {
                PermissionOwnerError::InvalidArgument(format!(
                    "Unknown permission {permission_name}"
                ))
            })?;
        if !definition.is_runtime()
            && !definition.is_development()
            && !(definition.is_role()
                && (caller_is_permission_controller || (!grant && caller.uid == SYSTEM_UID)))
        {
            return Err(PermissionOwnerError::Security(format!(
                "Permission {permission_name} is not a caller-changeable permission"
            )));
        }
        if definition.is_runtime() && package.target_sdk_version < ANDROID_M_API_LEVEL {
            return Err(PermissionOwnerError::Security(format!(
                "Package {package_name} targets pre-runtime-permissions SDK"
            )));
        }
        if grant && package.instant_app && !definition.is_instant() {
            return Err(PermissionOwnerError::Security(format!(
                "Cannot grant non-instant permission {permission_name}"
            )));
        }
        let (was_granted, flags) = store.permission_state(user_id, package.app_id, permission_name);
        if flags & FLAG_PERMISSION_SYSTEM_FIXED != 0 {
            if grant {
                // Even system must clear SYSTEM_FIXED before granting (the default policy
                // does so explicitly). Only revoke has the original system-appId exemption.
                return Ok(false);
            }
            if caller.app_id() != SYSTEM_UID {
                return Err(PermissionOwnerError::Security(format!(
                    "Non-System UID cannot revoke system fixed permission {permission_name}"
                )));
            }
        }
        if flags & FLAG_PERMISSION_POLICY_FIXED != 0 && !override_policy {
            return if grant { Ok(false) } else {
                Err(PermissionOwnerError::Security(format!(
                    "Cannot revoke policy fixed permission {permission_name}"
                )))
            };
        }
        let restriction_exempt = flags
            & (FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT
                | FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT
                | FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT)
            != 0;
        if grant && definition.is_hard_restricted() && !restriction_exempt {
            return Ok(false);
        }
        if grant
            && definition.is_soft_restricted()
            && !self
                .soft_restricted_policy
                .may_grant_permission(
                    &package.package_name,
                    package.app_id,
                    user_id,
                    permission_name,
                )
                .map_err(external)?
        {
            return Ok(false);
        }
        if was_granted == grant {
            return Ok(false);
        }
        let permission_has_gids = definition.has_gids();
        let changed = if grant {
            store.grant_permission(user_id, package.app_id, permission_name)
        } else {
            store.revoke_permission(user_id, package.app_id, permission_name)
        }
        .map_err(state_error)?;
        drop(store);
        if changed {
            let uid = compose_uid(user_id, package.app_id)?;
            if definition.is_runtime() {
                self.effects.permissions_changed(uid).map_err(external)?;
            }
            // Original default callback requests the global Package Settings write here.
            // Revoke waits for the global write, whose runtime tail is still asynchronous.
            self.effects.permission_definitions_changed(grant || !definition.is_runtime())
                .map_err(PermissionOwnerError::Callback)?;
            if !grant && definition.is_runtime() {
                self.effects
                    .kill_uid_for_permission_change(
                        package.app_id,
                        signed_user_id(user_id)?,
                        reason.unwrap_or("permissions revoked"),
                    )
                    .map_err(external)?;
            } else if permission_has_gids {
                self.effects
                    .kill_uid_for_permission_change(
                        package.app_id,
                        signed_user_id(user_id)?,
                        "permission grant or revoke changed gids",
                    )
                    .map_err(external)?;
            }
            if definition.is_runtime() {
                self.notify_runtime_permission_state_changed(package_name, user_id)?;
            }
        }
        Ok(changed)
    }

    pub fn restricted_allowlist(
        &self,
        caller: PermissionCaller,
        package_name: &str,
        user_id: u32,
        allowlist_flags: u32,
    ) -> Result<Vec<String>, PermissionOwnerError> {
        self.enforce_cross_user(caller, user_id, false, false)?;
        self.enforce_any(caller.uid, &[WHITELIST_RESTRICTED_PERMISSIONS])?;
        let package = self.require_visible_package(caller, package_name, user_id)?;
        let permission_mask = allowlist_to_permission_mask(allowlist_flags)?;
        let store = self
            .store
            .read()
            .map_err(|_| poisoned("Restricted permission read"))?;
        Ok(package
            .requested_permissions
            .iter()
            .filter(|name| {
                store
                    .registry()
                    .permission(name)
                    .map_or(false, |definition| {
                        (definition.is_hard_restricted() || definition.is_soft_restricted())
                            && store.permission_state(user_id, package.app_id, name).1
                                & permission_mask
                                != 0
                    })
            })
            .cloned()
            .collect())
    }

    pub fn set_restricted_allowlisted(
        &self,
        caller: PermissionCaller,
        package_name: &str,
        permission_name: &str,
        user_id: u32,
        allowlist_flags: u32,
        allowlisted: bool,
    ) -> Result<bool, PermissionOwnerError> {
        self.enforce_cross_user(caller, user_id, true, true)?;
        self.enforce_any(caller.uid, &[WHITELIST_RESTRICTED_PERMISSIONS])?;
        let mask = allowlist_to_permission_mask(allowlist_flags)?;
        let package = self.require_visible_package(caller, package_name, user_id)?;
        if !package.requests_permission(permission_name) {
            return Ok(false);
        }
        let mut store = self
            .store
            .write()
            .map_err(|_| poisoned("Restricted permission write"))?;
        let definition = store
            .registry()
            .permission(permission_name)
            .ok_or_else(|| {
                PermissionOwnerError::InvalidArgument(format!(
                    "Unknown permission {permission_name}"
                ))
            })?;
        let is_runtime_permission = definition.is_runtime();
        if !definition.is_hard_restricted() && !definition.is_soft_restricted() {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "Permission {permission_name} is not restricted"
            )));
        }
        let old = store
            .permission_state(user_id, package.app_id, permission_name)
            .1;
        let values = if allowlisted { mask } else { 0 };
        if (old & mask) == values {
            return Ok(false);
        }
        self.persistence.schedule_write(user_id).map_err(external)?;
        let changed = store
            .update_permission_flags(user_id, package.app_id, permission_name, mask, values)
            .map_err(state_error)?;
        drop(store);
        if changed {
            if is_runtime_permission {
                self.notify_runtime_permission_state_changed(package_name, user_id)?;
            }
            self.effects
                .permissions_changed(compose_uid(user_id, package.app_id)?)
                .map_err(external)?;
        }
        Ok(changed)
    }

    pub fn auto_revoke_packages(
        &self,
        caller: PermissionCaller,
        user_id: u32,
        policy: i32,
    ) -> Result<Vec<String>, PermissionOwnerError> {
        self.enforce_cross_user(caller, user_id, false, false)?;
        self.enforce_any(caller.uid, &[ADJUST_RUNTIME_PERMISSIONS_POLICY])?;
        Ok(self
            .packages
            .installed_packages(user_id)
            .map_err(external)?
            .into_iter()
            .filter(|package| package.auto_revoke_policy == policy)
            .map(|package| package.package_name)
            .collect())
    }

    pub fn set_auto_revoke_exempted(
        &self,
        caller: PermissionCaller,
        package_name: &str,
        user_id: u32,
        exempted: bool,
    ) -> Result<bool, PermissionOwnerError> {
        self.enforce_cross_user(caller, user_id, false, false)?;
        let package = self.require_visible_package(caller, package_name, user_id)?;
        let privileged = self.has_permission(caller.uid, WHITELIST_AUTO_REVOKE_PERMISSIONS)?;
        if !privileged && package.installer_uid != Some(caller.uid) {
            return Err(PermissionOwnerError::Security(format!(
                "uid {} is neither privileged nor installer of {package_name}",
                caller.uid
            )));
        }
        let uid = compose_uid(user_id, package.app_id)?;
        if self
            .auto_revoke_appops
            .check_mode(OP_AUTO_REVOKE_MANAGED_BY_INSTALLER, uid, package_name)
            .map_err(external)?
            != MODE_ALLOWED
        {
            return Ok(false);
        }
        self.auto_revoke_appops
            .set_mode(
                OP_AUTO_REVOKE_PERMISSIONS_IF_UNUSED,
                uid,
                package_name,
                if exempted { MODE_IGNORED } else { MODE_ALLOWED },
            )
            .map_err(external)?;
        Ok(true)
    }

    pub fn is_auto_revoke_exempted(
        &self,
        caller: PermissionCaller,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, PermissionOwnerError> {
        self.enforce_cross_user(caller, user_id, false, false)?;
        let package = self.require_visible_package(caller, package_name, user_id)?;
        let privileged = self.has_permission(caller.uid, WHITELIST_AUTO_REVOKE_PERMISSIONS)?;
        if !privileged && package.installer_uid != Some(caller.uid) {
            return Err(PermissionOwnerError::Security(format!(
                "uid {} is neither privileged nor installer of {package_name}",
                caller.uid
            )));
        }
        Ok(self
            .auto_revoke_appops
            .check_mode(
                OP_AUTO_REVOKE_PERMISSIONS_IF_UNUSED,
                compose_uid(user_id, package.app_id)?,
                package_name,
            )
            .map_err(external)?
            == MODE_IGNORED)
    }

    fn register_package_declarations_locked(
        next: &mut PermissionStore,
        package: &PermissionPackageSnapshot,
        replace: bool,
    ) -> Result<(), PermissionOwnerError> {
        let mut permissions = Vec::with_capacity(package.permissions.len());
        for permission in &package.permissions {
            let mut declaration = permission.clone();
            if let Some(existing) = next.registry().permission(permission.name()) {
                // Permission.createOrUpdate: a built-in TYPE_CONFIG entry has no manifest
                // owner until a system package claims it. Reconciled owners remain protected.
                let claims_config = package.system_package
                    && existing.permission_type() == PermissionType::Config
                    && !existing.is_reconciled();
                if existing.package_name() != package.package_name && !claims_config {
                    // createOrUpdate keeps the original owner when a declaration cannot
                    // claim it. Ignoring that declaration must not abort the package's scan.
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PermissionManager",
                        &format!("Permission {} from package {} ignored: original from {}",
                            permission.name(), package.package_name, existing.package_name()));
                    continue;
                }
                declaration = declaration.with_retained_definition_state(existing);
            }
            permissions.push(declaration);
        }
        let mut groups = Vec::with_capacity(package.permission_groups.len());
        for group in &package.permission_groups {
            if let Some(existing) = next.registry().permission_group(group.name()) {
                if existing.package_name() != package.package_name {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PermissionManager",
                        &format!("Permission group {} from package {} ignored: original from {}",
                            group.name(), package.package_name, existing.package_name()));
                    continue;
                }
            }
            groups.push(group.clone());
        }
        let mut trees = Vec::with_capacity(package.permission_trees.len());
        for tree in &package.permission_trees {
            if let Some(existing) = next
                .registry()
                .permission_trees()
                .find(|existing| existing.name() == tree.name())
            {
                if existing.package_name() != package.package_name {
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PermissionManager",
                        &format!("Permission tree {} from package {} ignored: original from {}",
                            tree.name(), package.package_name, existing.package_name()));
                    continue;
                }
            }
            trees.push(tree.clone());
        }
        if replace {
            remove_package_registry_entries(next.registry_mut(), &package.package_name);
        }
        for group in groups {
            next.registry_mut().add_permission_group(group);
        }
        for tree in trees {
            next.registry_mut().add_permission_tree(tree);
        }
        for permission in permissions {
            next.registry_mut().add_permission(permission);
        }
        Ok(())
    }

    fn package_uid_requests(
        &self,
        package: &PermissionPackageSnapshot,
        user_ids: &[u32],
    ) -> Result<BTreeMap<u32, BTreeSet<String>>, PermissionOwnerError> {
        let mut uid_requests = BTreeMap::new();
        for user_id in user_ids {
            if !self.users.user_exists(*user_id).map_err(external)? {
                return Err(PermissionOwnerError::InvalidArgument(format!(
                    "Unknown user {user_id}"
                )));
            }
            let mut requests = self
                .packages
                .packages_for_app_id(package.app_id, *user_id)
                .map_err(external)?
                .iter()
                .flat_map(|member| member.requested_permissions.iter().cloned())
                .collect::<BTreeSet<_>>();
            requests.extend(package.requested_permissions.iter().cloned());
            uid_requests.insert(*user_id, requests);
        }
        Ok(uid_requests)
    }

    fn reconcile_package_state_locked(
        next: &mut PermissionStore,
        package: &PermissionPackageSnapshot,
        user_ids: &[u32],
        uid_requests: &BTreeMap<u32, BTreeSet<String>>,
    ) -> Result<Vec<u32>, PermissionOwnerError> {
        next.registry_mut()
            .remove_app_op_package_from_all(&package.package_name);
        for requested in &package.requested_permissions {
            if next
                .registry()
                .permission(requested)
                .map_or(false, PermissionDefinition::is_app_op)
            {
                next.registry_mut()
                    .add_app_op_package(requested, &package.package_name);
            }
        }
        // Existing UID state survives replace/shared-user join because it is keyed by appId.
        // Normal permissions are install grants; pre-M dangerous permissions receive the legacy
        // review grant while M+ dangerous permissions remain denied.
        let mut changed_users = Vec::new();
        for user_id in user_ids {
            let before = next
                .user_state(*user_id)
                .and_then(|user| user.uid_state(package.app_id))
                .cloned()
                .unwrap_or_default();
            next.user_state_mut(*user_id).uid_state_mut(package.app_id);
            for requested in &package.requested_permissions {
                let Some(definition) = next.registry().permission(requested) else {
                    continue;
                };
                if package.instant_app && !definition.is_instant() {
                    continue;
                }
                let grant_normal = definition.protection_level()
                    & crate::native_permission_state::state::PROTECTION_MASK_BASE
                    == PROTECTION_NORMAL;
                let grant_legacy_runtime =
                    definition.is_runtime() && package.target_sdk_version < ANDROID_M_API_LEVEL;
                // API-34's updated-system-app exception reads the original Permission UID state
                // under the Permission lock. Package cannot precompute this owner fact in its
                // boot projection.
                let permission_was_previously_granted = before
                    .permission_state(requested)
                    .map_or(false, |state| state.is_granted());
                let grant_install = match package.install_grant_facts.get(requested) {
                    Some(facts) => should_grant_install_permission(
                        definition.protection_level(),
                        package.target_sdk_version,
                        *facts,
                        permission_was_previously_granted,
                        &package.package_name,
                        requested,
                    )?,
                    None => false,
                };
                if grant_normal || grant_legacy_runtime || grant_install {
                    next.grant_permission(*user_id, package.app_id, requested)
                        .map_err(state_error)?;
                }
                if grant_legacy_runtime {
                    next.update_permission_flags(
                        *user_id,
                        package.app_id,
                        requested,
                        FLAG_PERMISSION_REVIEW_REQUIRED | FLAG_PERMISSION_REVOKE_WHEN_REQUESTED,
                        FLAG_PERMISSION_REVIEW_REQUIRED,
                    )
                    .map_err(state_error)?;
                }
            }
            let stale = next
                .user_state(*user_id)
                .and_then(|user| user.uid_state(package.app_id))
                .map(|uid| {
                    uid.permission_names()
                        .filter(|permission| {
                            !uid_requests
                                .get(user_id)
                                .map_or(false, |requests| requests.contains(*permission))
                        })
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            for permission in stale {
                next.user_state_mut(*user_id)
                    .uid_state_mut(package.app_id)
                    .remove_permission(&permission);
            }
            let after = next
                .user_state(*user_id)
                .and_then(|user| user.uid_state(package.app_id))
                .cloned()
                .unwrap_or_default();
            if before != after {
                changed_users.push(*user_id);
            }
        }
        Ok(changed_users)
    }

    /// Registers only manifest permission groups, trees, and definitions during Package boot.
    ///
    /// This is the API-34 `onPackageAddedInternal` scan phase. It deliberately does not touch UID
    /// grants or enqueue persistence before the saved runtime-permission document is restored.
    pub fn register_package_declarations(
        &self,
        package: &PermissionPackageSnapshot,
        replace: bool,
    ) -> Result<(), PermissionOwnerError> {
        package.validate()?;
        let mut store = self
            .store
            .write()
            .map_err(|_| poisoned("Package permission declaration registration"))?;
        let mut next = store.clone();
        Self::register_package_declarations_locked(&mut next, package, replace)?;
        *store = next;
        Ok(())
    }

    /// Restores grants/flags for one already-registered package during `updateAllPermissions`.
    pub fn reconcile_package_state(
        &self,
        package: &PermissionPackageSnapshot,
        user_ids: &[u32],
    ) -> Result<(), PermissionOwnerError> {
        package.validate()?;
        // Snapshot the complete shared-UID request union before taking Permission's lock.
        let uid_requests = self.package_uid_requests(package, user_ids)?;
        let mut store = self
            .store
            .write()
            .map_err(|_| poisoned("Package permission state reconciliation"))?;
        let mut next = store.clone();
        let changed_users =
            Self::reconcile_package_state_locked(&mut next, package, user_ids, &uid_requests)?;
        for user_id in &changed_users {
            self.persistence
                .schedule_write(*user_id)
                .map_err(external)?;
        }
        *store = next;
        drop(store);
        for user_id in changed_users {
            self.effects
                .permissions_changed(compose_uid(user_id, package.app_id)?)
                .map_err(external)?;
            self.notify_runtime_permission_state_changed(&package.package_name, user_id)?;
        }
        Ok(())
    }

    /// Atomically registers declarations and reconciles state for a live package add/replace.
    /// Package remains the source of manifest facts.
    pub fn reconcile_package(
        &self,
        package: &PermissionPackageSnapshot,
        user_ids: &[u32],
        replace: bool,
    ) -> Result<(), PermissionOwnerError> {
        package.validate()?;
        let uid_requests = self.package_uid_requests(package, user_ids)?;
        let mut store = self
            .store
            .write()
            .map_err(|_| poisoned("Package permission reconciliation"))?;
        let mut next = store.clone();
        Self::register_package_declarations_locked(&mut next, package, replace)?;
        let changed_users =
            Self::reconcile_package_state_locked(&mut next, package, user_ids, &uid_requests)?;
        for user_id in &changed_users {
            self.persistence
                .schedule_write(*user_id)
                .map_err(external)?;
        }
        *store = next;
        drop(store);
        for user_id in changed_users {
            self.effects
                .permissions_changed(compose_uid(user_id, package.app_id)?)
                .map_err(external)?;
            self.notify_runtime_permission_state_changed(&package.package_name, user_id)?;
        }
        Ok(())
    }

    /// Prepares Permission's sibling fragments for Package's outer install settings commit.
    ///
    /// Package supplies authoritative old/new facts from its unpublished reconciled generation.
    /// Permission computes against a clone and neither publishes live state nor schedules a
    /// write, listener, AppOps mutation, or kill in this phase.
    pub fn prepare_package_install_settings_transaction(
        self: &Arc<Self>,
        request: PermissionPackageInstallRequest,
    ) -> Result<PermissionPackageInstallTransaction, PermissionOwnerError> {
        self.ensure_package_install_ready()?;
        self.validate_package_install_request_facts(&request)?;

        if request.package_generation
            <= self.acknowledged_package_generation.load(Ordering::Acquire)
        {
            return Err(PermissionOwnerError::External(format!(
                "stale Package generation {}",
                request.package_generation
            )));
        }

        let store = self
            .store
            .read()
            .map_err(|_| poisoned("prepare Package install permission transaction"))?;
        let base_store = store.clone();
        drop(store);
        let mut next = base_store.clone();
        let old_registry = next.registry().clone();
        Self::register_package_declarations_locked(&mut next, &request.package, true)?;

        let mut changed_users = BTreeSet::new();
        let mut sync_users = BTreeSet::new();
        let mut revoked = BTreeSet::new();
        let mut granted = BTreeSet::new();
        let mut install_permission_changed = false;

        if let Some(previous_app_id) = request.previous_app_id {
            migrate_app_id_locked(&mut next, &request, previous_app_id, &mut changed_users)?;
        }

        for facts in &request.users {
            let result = reconcile_install_user_locked(&mut next, &request, facts)?;
            if result.changed {
                changed_users.insert(facts.user_id);
            }
            if result.install_permission_changed {
                install_permission_changed = true;
            }
            if result.runtime_revoked {
                sync_users.insert(facts.user_id);
                revoked.insert(compose_uid(facts.user_id, request.package.app_id)?);
            }
        }

        for user_id in &request.install_user_ids {
            let facts = request
                .users
                .iter()
                .find(|facts| facts.user_id == *user_id)
                .expect("validated install user");
            let result = apply_installer_params_locked(&mut next, &request, facts)?;
            if result.changed {
                changed_users.insert(*user_id);
            }
            if result.runtime_revoked {
                sync_users.insert(*user_id);
                revoked.insert(compose_uid(*user_id, request.package.app_id)?);
            }
            if result.runtime_granted {
                granted.insert(compose_uid(*user_id, request.package.app_id)?);
            }
        }

        // `onPackageAdded` posts these security revocations after live grant reconciliation.
        // Running them here, still in the same cloned owner transaction, preserves that final
        // state without creating AOSP's Java AsyncTask executor replacement.
        revoke_changed_definitions_locked(
            &old_registry,
            &mut next,
            &mut changed_users,
            &mut revoked,
        );
        apply_post_update_revocations_locked(
            &mut next,
            &request,
            &mut changed_users,
            &mut revoked,
        )?;
        sync_users.extend(revoked.iter().map(|uid| uid / PER_USER_RANGE));

        if install_permission_changed && !matches!(request.kind, PermissionInstallKind::NewInstall)
        {
            sync_users.extend(changed_users.iter().copied());
        }
        // API-34 emits one `onPermissionUpdated(updatedUserIds, sync)` callback. Any runtime
        // revocation or replace-time install-permission change therefore makes the complete
        // changed-user set synchronous, rather than selecting persistence mode per user.
        if !sync_users.is_empty() {
            sync_users = changed_users.clone();
        }
        let mut installer_uid_modes = Vec::new();
        for (permission_name, state) in &request.params.permission_states {
            if *state == PermissionInstallerState::Default
                || permission_name != USE_FULL_SCREEN_INTENT
            {
                continue;
            }
            let Some(op) = request
                .params
                .installer_changeable_app_ops
                .get(permission_name)
            else {
                return Err(PermissionOwnerError::InvalidArgument(format!(
                    "missing AppOps mapping for installer-changeable {permission_name}"
                )));
            };
            for user_id in &request.install_user_ids {
                installer_uid_modes.push((
                    *op,
                    compose_uid(*user_id, request.package.app_id)?,
                    if *state == PermissionInstallerState::Granted {
                        MODE_ALLOWED
                    } else {
                        MODE_ERRORED
                    },
                ));
            }
        }
        let mut auto_revoke_modes = Vec::new();
        if request.params.auto_revoke_permissions_mode != MODE_DEFAULT {
            for user_id in &request.install_user_ids {
                auto_revoke_modes.push((
                    compose_uid(*user_id, request.package.app_id)?,
                    request.package.package_name.clone(),
                    request.params.auto_revoke_permissions_mode,
                ));
            }
        }

        let report = PermissionPackageInstallReport {
            changed_user_ids: changed_users.iter().copied().collect(),
            synchronously_persisted_user_ids: sync_users.iter().copied().collect(),
            revoked_uids: revoked.iter().copied().collect(),
        };
        let settings_fragments = PermissionPackageInstallSettingsFragments {
            package_generation: request.package_generation,
            package_transaction_token: request.package_transaction_token,
            runtime_permission_user_ids: changed_users.clone(),
            package_list_projection: package_list_runtime_projection(&next, &request.users)?,
        };
        let lease = self.reserve_package_install(
            request.package_generation,
            request.package_transaction_token,
        )?;
        Ok(PermissionPackageInstallTransaction {
            owner: Arc::downgrade(self),
            lease,
            package_name: request.package.package_name,
            base_store,
            next_store: next,
            settings_fragments,
            effects: PreparedPermissionInstallEffects {
                changed_users,
                sync_users,
                revoked_uids: revoked,
                granted_uids: granted,
                installer_uid_modes,
                auto_revoke_modes,
            },
            report,
        })
    }

    /// Prepares one Permission candidate for every leaf of an atomic PackageInstaller session.
    ///
    /// This is deliberately a batch-only edge: all raw Package leaves must have been reconciled
    /// into one unpublished Package generation before this call.  Permission validates the whole
    /// set, clones its store once, and leaves the candidate unpublished until the sole matching
    /// Package acknowledgement.
    pub fn prepare_package_install_settings_batch_transaction(
        self: &Arc<Self>,
        batch: PermissionPackageInstallBatchRequest,
    ) -> Result<PermissionPackageInstallBatchTransaction, PermissionOwnerError> {
        self.ensure_package_install_ready()?;
        validate_install_batch_request(&batch)?;
        for request in &batch.leaves {
            self.validate_package_install_request_facts(request)?;
        }
        let post_commit_identities = batch_post_commit_package_identities(&batch.leaves)?;

        if batch.package_generation <= self.acknowledged_package_generation.load(Ordering::Acquire)
        {
            return Err(PermissionOwnerError::External(format!(
                "stale Package generation {}",
                batch.package_generation
            )));
        }

        let store = self
            .store
            .read()
            .map_err(|_| poisoned("prepare Package install permission batch transaction"))?;
        let base_store = store.clone();
        drop(store);
        let mut next = base_store.clone();
        let old_registry = next.registry().clone();

        // Declarations form one candidate registry.  Reconciliation below therefore observes
        // the complete post-session definition set rather than a prefix of the session leaves.
        for request in &batch.leaves {
            Self::register_package_declarations_locked(&mut next, &request.package, true)?;
        }

        let mut changed_users = BTreeSet::new();
        let mut sync_users = BTreeSet::new();
        let mut revoked = BTreeSet::new();
        let mut granted = BTreeSet::new();
        let mut replacement_install_permission_changed = false;
        let mut installer_uid_modes = Vec::new();
        let mut auto_revoke_modes = Vec::new();

        for request in &batch.leaves {
            if let Some(previous_app_id) = request.previous_app_id {
                migrate_app_id_locked(&mut next, request, previous_app_id, &mut changed_users)?;
            }

            for facts in &request.users {
                let result = reconcile_install_user_locked(&mut next, request, facts)?;
                if result.changed {
                    changed_users.insert(facts.user_id);
                }
                if result.install_permission_changed
                    && !matches!(request.kind, PermissionInstallKind::NewInstall)
                {
                    replacement_install_permission_changed = true;
                }
                if result.runtime_revoked {
                    sync_users.insert(facts.user_id);
                    revoked.insert(compose_uid(facts.user_id, request.package.app_id)?);
                }
            }

            for user_id in &request.install_user_ids {
                let facts = request
                    .users
                    .iter()
                    .find(|facts| facts.user_id == *user_id)
                    .expect("validated install user");
                let result = apply_installer_params_locked(&mut next, request, facts)?;
                if result.changed {
                    changed_users.insert(*user_id);
                }
                if result.runtime_revoked {
                    sync_users.insert(*user_id);
                    revoked.insert(compose_uid(*user_id, request.package.app_id)?);
                }
                if result.runtime_granted {
                    granted.insert(compose_uid(*user_id, request.package.app_id)?);
                }
            }

            append_installer_effects(request, &mut installer_uid_modes, &mut auto_revoke_modes)?;
        }

        // API-34's definition hardening and post-update revocations apply to the complete
        // resulting registry.  Applying them once avoids a first leaf publishing a state that a
        // later leaf would invalidate.
        revoke_changed_definitions_locked(
            &old_registry,
            &mut next,
            &mut changed_users,
            &mut revoked,
        );
        for request in &batch.leaves {
            apply_post_update_revocations_locked(
                &mut next,
                request,
                &mut changed_users,
                &mut revoked,
            )?;
        }
        sync_users.extend(revoked.iter().map(|uid| uid / PER_USER_RANGE));
        if replacement_install_permission_changed {
            sync_users.extend(changed_users.iter().copied());
        }
        // API-34 emits one `onPermissionUpdated(updatedUserIds, sync)` callback. Any runtime
        // revocation or replace-time install-permission change therefore makes the complete
        // changed-user set synchronous, rather than selecting persistence mode per leaf.
        if !sync_users.is_empty() {
            sync_users = changed_users.clone();
        }

        let report = PermissionPackageInstallReport {
            changed_user_ids: changed_users.iter().copied().collect(),
            synchronously_persisted_user_ids: sync_users.iter().copied().collect(),
            revoked_uids: revoked.iter().copied().collect(),
        };
        let settings_fragments = PermissionPackageInstallSettingsFragments {
            package_generation: batch.package_generation,
            package_transaction_token: batch.package_transaction_token,
            runtime_permission_user_ids: changed_users.clone(),
            package_list_projection: package_list_runtime_projection_for_identities(
                &next,
                &post_commit_identities,
            )?,
        };
        let lease = self
            .reserve_package_install(batch.package_generation, batch.package_transaction_token)?;
        Ok(PermissionPackageInstallBatchTransaction {
            owner: Arc::downgrade(self),
            lease,
            package_names: batch
                .leaves
                .iter()
                .map(|request| request.package.package_name.clone())
                .collect(),
            base_store,
            next_store: next,
            settings_fragments,
            effects: PreparedPermissionInstallEffects {
                changed_users,
                sync_users,
                revoked_uids: revoked,
                granted_uids: granted,
                installer_uid_modes,
                auto_revoke_modes,
            },
            report,
        })
    }

    /// Validates the Permission receipt after Package's outer settings commit succeeds.
    ///
    /// API-34 has no cross-file transaction between Package settings and runtime-permissions.xml.
    /// The physical runtime-permission write remains Package-owned and is invoked only after the
    /// candidate becomes Permission's live state at the acknowledgement boundary below.
    pub fn commit_package_install_permission_state(
        self: &Arc<Self>,
        transaction: PermissionPackageInstallTransaction,
        committed_package_generation: u64,
        committed_package_transaction_token: u64,
    ) -> Result<PersistedPermissionPackageInstallTransaction, PermissionOwnerError> {
        self.validate_package_install_transaction(
            &transaction,
            committed_package_generation,
            committed_package_transaction_token,
            "commit Permission install persistence",
        )?;
        // Package's outer Settings commit must precede Permission publication. The physical
        // runtime-permission writer therefore runs at the acknowledgement edge below, after the
        // candidate becomes the authoritative live state it will pull through the projection.
        Ok(PersistedPermissionPackageInstallTransaction { transaction })
    }

    /// Publishes a persisted Permission transition after Package's matching durable commit.
    ///
    /// The echoed Package generation/token and cloned Permission baseline make a delayed,
    /// duplicated, cross-owner, or raced acknowledgement fail closed before live publication.
    pub fn acknowledge_package_install_settings_transaction(
        self: &Arc<Self>,
        persisted: PersistedPermissionPackageInstallTransaction,
        committed_package_generation: u64,
        committed_package_transaction_token: u64,
    ) -> Result<PermissionPackageInstallReport, PermissionOwnerError> {
        let transaction = persisted.transaction;
        self.validate_package_install_transaction(
            &transaction,
            committed_package_generation,
            committed_package_transaction_token,
            "acknowledge Permission install",
        )?;
        self.publish_package_install_candidate(
            transaction.base_store,
            transaction.next_store,
            transaction.effects,
            transaction.report,
            committed_package_generation,
            transaction.lease,
        )
    }

    /// Runs the one Permission persistence phase for a complete atomic PackageInstaller batch.
    ///
    /// This validates and carries the whole-batch receipt across Package's outer commit. No
    /// runtime-permission document or physical write belongs to Permission at this phase.
    pub fn commit_package_install_batch_permission_state(
        self: &Arc<Self>,
        transaction: PermissionPackageInstallBatchTransaction,
        committed_package_generation: u64,
        committed_package_transaction_token: u64,
    ) -> Result<
        PersistedPermissionPackageInstallBatchTransaction,
        PermissionPackageInstallBatchPersistenceFailure,
    > {
        if let Err(error) = self.validate_prepared_package_install_transaction(
            &transaction.owner,
            &transaction.settings_fragments,
            &transaction.base_store,
            committed_package_generation,
            committed_package_transaction_token,
            "commit Permission install batch persistence",
        ) {
            return Err(PermissionPackageInstallBatchPersistenceFailure {
                transaction,
                persisted_user_ids: Vec::new(),
                error,
            });
        }
        Ok(PersistedPermissionPackageInstallBatchTransaction { transaction })
    }

    /// Publishes every prepared Permission leaf after Package publishes their one generation.
    ///
    /// The shared generation/token and one cloned baseline reject delayed, duplicated, partial,
    /// and cross-owner acknowledgements before any Permission state becomes live.
    pub fn acknowledge_package_install_settings_batch_transaction(
        self: &Arc<Self>,
        persisted: PersistedPermissionPackageInstallBatchTransaction,
        committed_package_generation: u64,
        committed_package_transaction_token: u64,
    ) -> Result<PermissionPackageInstallReport, PermissionOwnerError> {
        let transaction = persisted.transaction;
        self.validate_prepared_package_install_transaction(
            &transaction.owner,
            &transaction.settings_fragments,
            &transaction.base_store,
            committed_package_generation,
            committed_package_transaction_token,
            "acknowledge Permission install batch",
        )?;
        self.publish_package_install_candidate(
            transaction.base_store,
            transaction.next_store,
            transaction.effects,
            transaction.report,
            committed_package_generation,
            transaction.lease,
        )
    }

    /// The original onPackageInstalled authority mutation precedes Settings' journal.
    /// After a durable Package prefix fails later, keep only this prepared memory
    /// prefix; do not run the normal persistence, listener, AppOps or kill tail.
    pub fn keep_package_install_batch_prefix(
        self: &Arc<Self>, transaction: PermissionPackageInstallBatchTransaction,
        committed_package_generation: u64, committed_package_transaction_token: u64,
    ) -> Result<(), PermissionOwnerError> {
        self.validate_prepared_package_install_transaction(
            &transaction.owner, &transaction.settings_fragments, &transaction.base_store,
            committed_package_generation, committed_package_transaction_token,
            "keep Permission install batch prefix",
        )?;
        let _lease = transaction.lease;
        self.publish_package_install_store(transaction.base_store, transaction.next_store,
            committed_package_generation)
    }

    fn validate_package_install_transaction(
        self: &Arc<Self>,
        transaction: &PermissionPackageInstallTransaction,
        committed_package_generation: u64,
        committed_package_transaction_token: u64,
        operation: &str,
    ) -> Result<(), PermissionOwnerError> {
        self.validate_prepared_package_install_transaction(
            &transaction.owner,
            &transaction.settings_fragments,
            &transaction.base_store,
            committed_package_generation,
            committed_package_transaction_token,
            operation,
        )
    }

    fn ensure_package_install_ready(&self) -> Result<(), PermissionOwnerError> {
        if self.package_reconciliation_complete.load(Ordering::Acquire) {
            Ok(())
        } else {
            Err(PermissionOwnerError::External(
                "Permission install authority is not ready".to_owned(),
            ))
        }
    }

    fn reserve_package_install(
        self: &Arc<Self>,
        package_generation: u64,
        package_transaction_token: u64,
    ) -> Result<PermissionPackageInstallLease, PermissionOwnerError> {
        let identity = PermissionPackageInstallIdentity {
            package_generation,
            package_transaction_token,
        };
        let mut in_flight = self
            .in_flight_package_install
            .lock()
            .map_err(|_| poisoned("reserve Package install Permission transaction"))?;
        if package_generation <= self.acknowledged_package_generation.load(Ordering::Acquire) {
            return Err(PermissionOwnerError::External(format!(
                "stale Package generation {package_generation}"
            )));
        }
        if let Some(existing) = *in_flight {
            return Err(PermissionOwnerError::External(format!(
                "Permission install transaction {:?} is already in flight",
                existing
            )));
        }
        *in_flight = Some(identity);
        Ok(PermissionPackageInstallLease {
            owner: Arc::downgrade(self),
            identity,
        })
    }

    fn validate_package_install_request_facts(
        &self,
        request: &PermissionPackageInstallRequest,
    ) -> Result<(), PermissionOwnerError> {
        request.package.validate()?;
        validate_install_request(request)?;

        let mut seen_users = BTreeSet::new();
        for facts in &request.users {
            if !seen_users.insert(facts.user_id) {
                return Err(PermissionOwnerError::InvalidArgument(format!(
                    "duplicate install user {}",
                    facts.user_id
                )));
            }
            if !self.users.user_exists(facts.user_id).map_err(external)? {
                return Err(PermissionOwnerError::InvalidArgument(format!(
                    "Unknown user {}",
                    facts.user_id
                )));
            }
            signed_user_id(facts.user_id)?;
            if !facts.uid_requested_permissions.is_superset(
                &request
                    .package
                    .requested_permissions
                    .iter()
                    .cloned()
                    .collect(),
            ) {
                return Err(PermissionOwnerError::InvalidArgument(format!(
                    "appId request union omits declarations for user {}",
                    facts.user_id
                )));
            }
            validate_post_commit_identities(facts, &request.package)?;
        }
        if request
            .install_user_ids
            .iter()
            .any(|user_id| !seen_users.contains(user_id))
        {
            return Err(PermissionOwnerError::InvalidArgument(
                "PackageInstaller target user is absent from USER_ALL facts".to_owned(),
            ));
        }
        Ok(())
    }

    fn validate_prepared_package_install_transaction(
        self: &Arc<Self>,
        transaction_owner: &Weak<PermissionManagerOwner>,
        settings_fragments: &PermissionPackageInstallSettingsFragments,
        base_store: &PermissionStore,
        committed_package_generation: u64,
        committed_package_transaction_token: u64,
        operation: &str,
    ) -> Result<(), PermissionOwnerError> {
        self.ensure_package_install_ready()?;
        let transaction_owner = transaction_owner.upgrade().ok_or_else(|| {
            PermissionOwnerError::External(
                "prepared Permission install owner was dropped".to_owned(),
            )
        })?;
        if !Arc::ptr_eq(self, &transaction_owner) {
            return Err(PermissionOwnerError::InvalidArgument(
                "prepared Permission install belongs to another owner".to_owned(),
            ));
        }
        if committed_package_generation != settings_fragments.package_generation
            || committed_package_transaction_token != settings_fragments.package_transaction_token
        {
            return Err(PermissionOwnerError::External(format!(
                "Package supplied a different generation/token while attempting to {operation}"
            )));
        }
        let identity = PermissionPackageInstallIdentity {
            package_generation: committed_package_generation,
            package_transaction_token: committed_package_transaction_token,
        };
        if *self
            .in_flight_package_install
            .lock()
            .map_err(|_| poisoned(operation))?
            != Some(identity)
        {
            return Err(PermissionOwnerError::External(format!(
                "Permission install receipt is not the sole in-flight transaction during {operation}"
            )));
        }
        let store = self.store.read().map_err(|_| poisoned(operation))?;
        if committed_package_generation
            <= self.acknowledged_package_generation.load(Ordering::Acquire)
            || *store != *base_store
        {
            return Err(PermissionOwnerError::External(format!(
                "stale Permission install transaction during {operation} for Package generation {committed_package_generation}"
            )));
        }
        Ok(())
    }

    fn publish_package_install_candidate(
        &self,
        base_store: PermissionStore,
        next_store: PermissionStore,
        effects: PreparedPermissionInstallEffects,
        report: PermissionPackageInstallReport,
        committed_package_generation: u64,
        _lease: PermissionPackageInstallLease,
    ) -> Result<PermissionPackageInstallReport, PermissionOwnerError> {
        self.publish_package_install_store(base_store, next_store, committed_package_generation)?;
        // API-34 mutates Permission state before PackageManagerInternal.writePermissionSettings.
        // The memory prefix is never rolled back if its subsequent persistence/effects fail.
        for user_id in &effects.sync_users {
            self.persistence.write_sync(*user_id).map_err(PermissionOwnerError::Callback)?;
        }
        self.run_package_install_effects(effects, report)
    }

    fn publish_package_install_store(&self, base_store: PermissionStore, next_store: PermissionStore,
        committed_package_generation: u64) -> Result<(), PermissionOwnerError> {
        let mut store = self
            .store
            .write()
            .map_err(|_| poisoned("acknowledge Package install permission transaction"))?;
        let acknowledged_generation = self.acknowledged_package_generation.load(Ordering::Acquire);
        if committed_package_generation <= acknowledged_generation || *store != base_store {
            return Err(PermissionOwnerError::External(format!(
                "stale Permission install acknowledgement for Package generation {committed_package_generation}"
            )));
        }
        *store = next_store;
        self.acknowledged_package_generation
            .store(committed_package_generation, Ordering::Release);
        drop(store);
        Ok(())
    }

    fn run_package_install_effects(
        &self,
        effects: PreparedPermissionInstallEffects,
        report: PermissionPackageInstallReport,
    ) -> Result<PermissionPackageInstallReport, PermissionOwnerError> {
        let mut effect_errors = Vec::new();
        for user_id in effects.changed_users.difference(&effects.sync_users) {
            if let Err(error) = self.persistence.schedule_write(*user_id) {
                effect_errors.push(format!(
                    "schedule async Permission state for user {user_id}: {error}"
                ));
            }
        }
        if !effect_errors.is_empty() {
            return Err(PermissionOwnerError::External(effect_errors.join("; ")));
        }
        for uid in &effects.granted_uids {
            if let Err(error) = self.effects.permissions_changed(*uid) {
                effect_errors.push(format!("notify granted uid {uid}: {error}"));
            }
            self.effects.permission_definitions_changed(true).map_err(PermissionOwnerError::Callback)?;
        }
        for uid in &effects.revoked_uids {
            let app_id = uid % PER_USER_RANGE;
            let user_id = uid / PER_USER_RANGE;
            if let Err(error) = self.effects.permissions_changed(*uid) {
                effect_errors.push(format!("notify revoked uid {uid}: {error}"));
                continue;
            }
            self.effects.permission_definitions_changed(false).map_err(PermissionOwnerError::Callback)?;
            if let Err(error) = self.effects.kill_uid_for_permission_change(
                app_id,
                signed_user_id(user_id)?,
                "permissions revoked",
            ) {
                effect_errors.push(format!("enqueue permission kill for uid {uid}: {error}"));
            }
        }
        if effects.revoked_uids.is_empty()
            && effects.granted_uids.is_empty()
            && !effects.changed_users.is_empty()
        {
            self
                .effects
                .permission_definitions_changed(effects.sync_users.is_empty()).map_err(PermissionOwnerError::Callback)?;
        }
        for (op, uid, mode) in effects.installer_uid_modes {
            if let Err(error) = self.auto_revoke_appops.set_uid_mode(op, uid, mode) {
                effect_errors.push(format!("set installer AppOp for uid {uid}: {error}"));
            }
        }
        for (uid, package_name, mode) in effects.auto_revoke_modes {
            if let Err(error) = self.auto_revoke_appops.set_mode(
                OP_AUTO_REVOKE_PERMISSIONS_IF_UNUSED,
                uid,
                &package_name,
                mode,
            ) {
                effect_errors.push(format!("set auto-revoke mode for uid {uid}: {error}"));
            }
        }
        if effect_errors.is_empty() {
            Ok(report)
        } else {
            Err(PermissionOwnerError::External(effect_errors.join("; ")))
        }
    }

    /// Performs API-34 `onPackageRemoved(AndroidPackage)` before Package publishes its candidate
    /// and returns the exact-once state consumed by the later uninstall callback.
    pub fn begin_package_uninstall(
        self: &Arc<Self>,
        request: PermissionPackageUninstallPreRequest,
    ) -> Result<PermissionPackageUninstallTransaction, PermissionOwnerError> {
        validate_package_uninstall_pre(self, &request)?;
        let mut rollback = None;
        if request.removes_active_android_package {
            let package = &request.removed_package;
            let mut store = self
                .store
                .write()
                .map_err(|_| poisoned("Package onPackageRemoved permission registry"))?;
            let base = store.clone();
            let mut next = base.clone();
            for declaration in &package.permissions {
                let matches = next
                    .registry()
                    .permission(declaration.name())
                    .map_or(false, |live| {
                        live.package_name() == declaration.package_name()
                    });
                if matches {
                    next.registry_mut()
                        .permission_mut(declaration.name())
                        .expect("definition existence checked above")
                        .mark_unreconciled();
                }
                if declaration.is_app_op() {
                    next.registry_mut()
                        .remove_app_op_package(declaration.name(), &package.package_name);
                }
            }
            for tree in &package.permission_trees {
                let matches = next.registry().permission_trees().any(|live| {
                    live.name() == tree.name() && live.package_name() == tree.package_name()
                });
                if matches {
                    next.registry_mut()
                        .permission_tree_mut(tree.name())
                        .expect("permission-tree existence checked above")
                        .mark_unreconciled();
                }
            }
            for requested in &package.requested_permissions {
                if next
                    .registry()
                    .permission(requested)
                    .map_or(false, PermissionDefinition::is_app_op)
                {
                    next.registry_mut()
                        .remove_app_op_package(requested, &package.package_name);
                }
            }
            *store = next.clone();
            rollback = Some((base, next));
        }
        Ok(PermissionPackageUninstallTransaction {
            owner: Arc::downgrade(self),
            pre: request,
            base_store: rollback.as_ref().map(|(base, _)| base.clone()),
            prepared_store: rollback.map(|(_, prepared)| prepared),
            package_commit_observed: false,
        })
    }

    /// Performs API-34 `onPackageUninstalled` after Package's durable commit.
    pub fn finish_package_uninstall(
        self: &Arc<Self>,
        transaction: PermissionPackageUninstallTransaction,
        post: PermissionPackageUninstallPostRequest,
    ) -> Result<(), PermissionOwnerError> {
        self.finish_package_uninstall_inner(transaction, post, true)
    }

    /// Keeps the original pre-journal uninstall authority after Package's files
    /// became durable and a later journal operation failed. Consume the same
    /// receipt, reuse the same state calculation, and skip IO and callback tails.
    pub fn keep_package_uninstall_prefix(
        self: &Arc<Self>,
        transaction: PermissionPackageUninstallTransaction,
        post: PermissionPackageUninstallPostRequest,
    ) -> Result<(), PermissionOwnerError> {
        self.finish_package_uninstall_inner(transaction, post, false)
    }

    fn finish_package_uninstall_inner(
        self: &Arc<Self>,
        mut transaction: PermissionPackageUninstallTransaction,
        post: PermissionPackageUninstallPostRequest,
        run_effects: bool,
    ) -> Result<(), PermissionOwnerError> {
        let receipt_owner = transaction.owner.upgrade().ok_or_else(|| {
            PermissionOwnerError::External("Permission uninstall owner was destroyed".to_owned())
        })?;
        if !Arc::ptr_eq(self, &receipt_owner) {
            return Err(PermissionOwnerError::InvalidArgument(
                "Permission uninstall receipt belongs to another authority".to_owned(),
            ));
        }
        // The post projection is created only from Package's durable candidate. From here onward
        // a Permission failure is a post-commit recovery error, not permission to undo the
        // already-observed onPackageRemoved phase, including a failed post validation.
        transaction.package_commit_observed = true;
        validate_package_uninstall_post(self, &transaction.pre, &post)?;
        let package = &transaction.pre.removed_package;
        let user_ids = expand_uninstall_users(self, post.user_id)?;

        // Deleting a data update exposes the disabled factory system package. API 34 deliberately
        // skips onPackageUninstalled in this branch; the subsequent package-added reconciliation
        // restores the factory declaration/grant state.
        if transaction.pre.disabled_system_package.is_some()
            && post.active_package_after_removal.is_some()
        {
            return Ok(());
        }
        if package.system_package {
            if let Some(active_package) = &post.active_package_after_removal {
                return self.reset_uninstalled_system_package(
                    package,
                    active_package,
                    &post.shared_uid_survivors,
                    &user_ids,
                    run_effects,
                );
            }
        }

        let all_packages = self
            .packages
            .installed_packages_in_scan_order()
            .map_err(external)?;
        let created_user_ids = self.users.user_ids().map_err(external)?;
        let mut installed_by_user = BTreeMap::new();
        let all_state_user_ids = self
            .users
            .user_ids_including_pre_created()
            .map_err(external)?;
        for user_id in &all_state_user_ids {
            let installed_for_user = self
                .packages
                .installed_packages(*user_id)
                .map_err(external)?;
            installed_by_user.insert(*user_id, installed_for_user);
        }

        let mut store = self
            .store
            .write()
            .map_err(|_| poisoned("Package onPackageUninstalled permission reconciliation"))?;
        let mut next = store.clone();
        let mut runtime_revocations = BTreeSet::new();
        let mut runtime_grants = BTreeSet::new();
        let mut install_permission_changed = false;
        let mut permission_registry_changed = false;
        let mut changed_users = BTreeSet::new();

        // API 34 calls updatePermissions(packageName, null) for every non-system uninstall,
        // including a single-user uninstall where Package still has a globally active package.
        // Only the active-system-package branch above returns before this ownership pass.
        if post
            .active_package_after_removal
            .as_ref()
            .map_or(true, |active| !active.system_package)
        {
            if !transaction.pre.removes_active_android_package
                && post.active_package_after_removal.is_none()
            {
                return Err(PermissionOwnerError::InvalidArgument(
                    "full uninstall omitted pre-commit onPackageRemoved".to_owned(),
                ));
            }
            let active_manifest_permissions = post
                .active_package_after_removal
                .as_ref()
                .into_iter()
                .flat_map(|active| active.permissions.iter().map(PermissionDefinition::name))
                .collect::<BTreeSet<_>>();
            let definitions = next
                .registry()
                .permissions()
                .filter(|definition| definition.package_name() == package.package_name)
                .map(|definition| {
                    (
                        definition.name().to_owned(),
                        definition.protection_level(),
                        definition.is_runtime(),
                    )
                })
                .collect::<Vec<_>>();
            for (name, protection_level, runtime) in definitions {
                let still_declared_by_active_package =
                    active_manifest_permissions.contains(name.as_str());
                let preserved_by_factory =
                    transaction
                        .pre
                        .disabled_system_package
                        .as_ref()
                        .map_or(false, |disabled| {
                            disabled
                                .permission_definitions
                                .iter()
                                .any(|(disabled_name, level)| {
                                    disabled_name == &name && *level == protection_level
                                })
                        });
                if !still_declared_by_active_package && !preserved_by_factory {
                    for user_id in &created_user_ids {
                        let mut visited = BTreeSet::new();
                        for live in &all_packages {
                            if live.target_sdk_version < ANDROID_M_API_LEVEL
                                || !visited.insert(live.app_id)
                            {
                                continue;
                            }
                            if runtime {
                                if next
                                    .revoke_permission(*user_id, live.app_id, &name)
                                    .map_err(state_error)?
                                {
                                    runtime_revocations.insert((*user_id, live.app_id));
                                    changed_users.insert(*user_id);
                                }
                            } else if next
                                .user_state(*user_id)
                                .and_then(|user| user.uid_state(live.app_id))
                                .and_then(|uid| uid.permission_state(&name))
                                .is_some()
                            {
                                next.user_state_mut(*user_id)
                                    .uid_state_mut(live.app_id)
                                    .remove_permission(&name);
                                changed_users.insert(*user_id);
                            }
                        }
                    }
                }
                if !still_declared_by_active_package && !preserved_by_factory {
                    permission_registry_changed |=
                        next.registry_mut().remove_permission(&name).is_some();
                }
            }
            let trees = next
                .registry()
                .permission_trees()
                .filter(|tree| tree.package_name() == package.package_name)
                .map(|tree| tree.name().to_owned())
                .collect::<Vec<_>>();
            for tree in trees {
                permission_registry_changed |=
                    next.registry_mut().remove_permission_tree(&tree).is_some();
            }

            // Permission ownership changes force API-34's update-all pass. Package supplies the
            // final scan order with complete install-grant facts; Permission derives shared-UID
            // request unions and all grant transitions under this same cloned transaction.
            for live in &all_packages {
                let mut uid_requests = BTreeMap::new();
                let mut before = BTreeMap::new();
                for user_id in &all_state_user_ids {
                    uid_requests.insert(
                        *user_id,
                        installed_by_user
                            .get(user_id)
                            .into_iter()
                            .flatten()
                            .filter(|member| member.app_id == live.app_id)
                            .flat_map(|member| member.requested_permissions.iter().cloned())
                            .collect::<BTreeSet<_>>(),
                    );
                    before.insert(
                        *user_id,
                        next.user_state(*user_id)
                            .and_then(|user| user.uid_state(live.app_id))
                            .cloned()
                            .unwrap_or_default(),
                    );
                }
                changed_users.extend(Self::reconcile_package_state_locked(
                    &mut next,
                    live,
                    &all_state_user_ids,
                    &uid_requests,
                )?);
                for user_id in &all_state_user_ids {
                    let before = before.get(user_id).expect("all users captured above");
                    let after = next
                        .user_state(*user_id)
                        .and_then(|user| user.uid_state(live.app_id))
                        .cloned()
                        .unwrap_or_default();
                    let permission_names = before
                        .permission_names()
                        .chain(after.permission_names())
                        .collect::<BTreeSet<_>>();
                    for permission_name in permission_names {
                        let was_granted = before
                            .permission_state(permission_name)
                            .map_or(false, |state| state.is_granted());
                        let is_granted = after
                            .permission_state(permission_name)
                            .map_or(false, |state| state.is_granted());
                        let runtime = next
                            .registry()
                            .permission(permission_name)
                            .map_or(false, PermissionDefinition::is_runtime);
                        if was_granted && !is_granted {
                            if runtime {
                                runtime_revocations.insert((*user_id, live.app_id));
                            } else {
                                install_permission_changed = true;
                            }
                        } else if !was_granted && is_granted {
                            if runtime {
                                runtime_grants.insert((*user_id, live.app_id));
                            } else {
                                install_permission_changed = true;
                            }
                        }
                    }
                }
            }
        }

        let survivor_requests = post
            .shared_uid_survivors
            .iter()
            .flat_map(|survivor| survivor.requested_permissions.iter().cloned())
            .collect::<BTreeSet<_>>();
        let disabled_requests: BTreeSet<String> = transaction
            .pre
            .disabled_system_package
            .as_ref()
            .map(|disabled| disabled.requested_permissions.iter().cloned().collect())
            .unwrap_or_default();
        let mut shared_uid_gids_changed = false;
        for user_id in &user_ids {
            if post.shared_uid_survivors.is_empty() {
                let fixed = next.user_state(*user_id).map_or(false, |user| {
                    user.are_install_permissions_fixed(&post.package_name)
                });
                if next.remove_app_id(*user_id, post.app_id) || fixed {
                    next.user_state_mut(*user_id)
                        .set_install_permissions_fixed(&post.package_name, false);
                    changed_users.insert(*user_id);
                }
                continue;
            }
            for requested in &package.requested_permissions {
                if survivor_requests.contains(requested) || disabled_requests.contains(requested) {
                    continue;
                }
                let Some(definition) = next.registry().permission(requested) else {
                    continue;
                };
                let has_gids = definition.has_gids();
                if next
                    .user_state(*user_id)
                    .and_then(|user| user.uid_state(post.app_id))
                    .and_then(|uid| uid.permission_state(requested))
                    .is_some()
                {
                    next.user_state_mut(*user_id)
                        .uid_state_mut(post.app_id)
                        .remove_permission(requested);
                    changed_users.insert(*user_id);
                    shared_uid_gids_changed |= has_gids;
                }
            }
        }

        let sync_users = runtime_revocations
            .iter()
            .map(|(user_id, _)| *user_id)
            .collect::<BTreeSet<_>>();
        if run_effects {
            for user_id in changed_users.difference(&sync_users) {
                self.persistence
                    .schedule_write(*user_id)
                    .map_err(external)?;
            }
        }
        *store = next;
        drop(store);
        if !run_effects { return Ok(()); }
        for user_id in &sync_users {
            self.persistence.write_sync(*user_id).map_err(PermissionOwnerError::Callback)?;
        }

        let mut errors = Vec::new();
        if install_permission_changed {
            self.effects.permission_definitions_changed(true).map_err(PermissionOwnerError::Callback)?;
        }
        for (user_id, app_id) in runtime_grants {
            let uid = compose_uid(user_id, app_id)?;
            if let Err(error) = self.effects.permissions_changed(uid) {
                errors.push(format!("notify reconciled grant for uid {uid}: {error}"));
            }
            self.effects.permission_definitions_changed(true).map_err(PermissionOwnerError::Callback)?;
        }
        for (user_id, app_id) in runtime_revocations {
            let uid = compose_uid(user_id, app_id)?;
            if let Err(error) = self.effects.permissions_changed(uid) {
                errors.push(format!("notify permissions changed for uid {uid}: {error}"));
            }
            self.effects.permission_definitions_changed(false).map_err(PermissionOwnerError::Callback)?;
            if let Err(error) = self.effects.kill_uid_for_permission_change(
                app_id,
                signed_user_id(user_id)?,
                "permissions revoked",
            ) {
                errors.push(format!(
                    "enqueue permission-revoke kill for uid {uid}: {error}"
                ));
            }
        }
        if shared_uid_gids_changed {
            if let Err(error) = self.effects.kill_uid_for_permission_change(
                post.app_id,
                -1,
                "permission grant or revoke changed gids",
            ) {
                errors.push(format!("enqueue shared-UID GID-change kill: {error}"));
            }
        }
        // In AOSP this final registry image is captured by Package's enclosing settings commit,
        // which occurs after onPackageUninstalled. Native Package's candidate is already durable
        // when it consumes this receipt, so request the same critical owner write explicitly.
        if permission_registry_changed {
            self.effects.permission_definitions_changed(false).map_err(PermissionOwnerError::Callback)?;
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(PermissionOwnerError::External(errors.join("; ")))
        }
    }

    fn reset_uninstalled_system_package(
        &self,
        removed_package: &PermissionPackageSnapshot,
        active_package: &PermissionPackageSnapshot,
        shared_uid_survivors: &[PermissionPackageSnapshot],
        user_ids: &[u32],
        run_effects: bool,
    ) -> Result<(), PermissionOwnerError> {
        let uid_target_sdk = shared_uid_survivors
            .iter()
            .map(|package| package.target_sdk_version)
            .chain(std::iter::once(active_package.target_sdk_version))
            .min()
            .unwrap_or(active_package.target_sdk_version);
        let mut installed_by_user = BTreeMap::new();
        for user_id in user_ids {
            let installed = self
                .packages
                .installed_packages(*user_id)
                .map_err(external)?;
            installed_by_user.insert(*user_id, installed);
        }
        let user_settable_mask = FLAG_PERMISSION_USER_SET
            | FLAG_PERMISSION_USER_FIXED
            | FLAG_PERMISSION_REVOKED_COMPAT
            | FLAG_PERMISSION_REVIEW_REQUIRED
            | FLAG_PERMISSION_ONE_TIME
            | FLAG_PERMISSION_SELECTED_LOCATION_ACCURACY;
        let policy_or_system = FLAG_PERMISSION_SYSTEM_FIXED | FLAG_PERMISSION_POLICY_FIXED;
        let soft_grant_candidates = {
            let store = self
                .store
                .read()
                .map_err(|_| poisoned("system-package reset restriction read"))?;
            user_ids
                .iter()
                .flat_map(|user_id| {
                    removed_package
                        .requested_permissions
                        .iter()
                        .filter_map(|permission_name| {
                            let definition = store.registry().permission(permission_name)?;
                            let (_, flags) = store.permission_state(
                                *user_id,
                                removed_package.app_id,
                                permission_name,
                            );
                            (definition.is_soft_restricted()
                                && flags & policy_or_system == 0
                                && flags
                                    & (FLAG_PERMISSION_GRANTED_BY_DEFAULT
                                        | FLAG_PERMISSION_GRANTED_BY_ROLE)
                                    != 0
                                && active_package.target_sdk_version >= ANDROID_M_API_LEVEL)
                                .then(|| (*user_id, permission_name.clone()))
                        })
                })
                .collect::<BTreeSet<_>>()
        };
        let mut soft_grant_allowed = BTreeMap::new();
        for (user_id, permission_name) in soft_grant_candidates {
            soft_grant_allowed.insert(
                (user_id, permission_name.clone()),
                self.soft_restricted_policy
                    .may_grant_permission(
                        &active_package.package_name,
                        active_package.app_id,
                        user_id,
                        &permission_name,
                    )
                    .map_err(external)?,
            );
        }

        let mut store = self
            .store
            .write()
            .map_err(|_| poisoned("system-package runtime permission reset"))?;
        let mut next = store.clone();
        let mut changed_users = BTreeSet::new();
        let mut revoked = BTreeSet::new();
        let mut immediate_callbacks = Vec::new();
        for user_id in user_ids {
            // ComputerEngine.getSharedUserPackagesForPackage() filters the shared-user setting
            // by PackageUserState.isInstalled() for this user. The uninstall receipt retains the
            // global SharedUserSetting members for UID target-SDK calculation; request ownership
            // must instead come from Package's live post-commit per-user authority.
            let installed_survivor_requests = installed_by_user
                .get(user_id)
                .into_iter()
                .flatten()
                .filter(|package| {
                    package.package_name != removed_package.package_name
                        && package.app_id == removed_package.app_id
                        && removed_package.shared_user_name.is_some()
                        && package.shared_user_name == removed_package.shared_user_name
                })
                .flat_map(|package| package.requested_permissions.iter().cloned())
                .collect::<BTreeSet<_>>();
            for permission_name in &removed_package.requested_permissions {
                if installed_survivor_requests.contains(permission_name) {
                    continue;
                }
                let Some(definition) = next.registry().permission(permission_name).cloned() else {
                    continue;
                };
                if definition.is_removed() {
                    continue;
                }
                let (was_granted, old_flags) =
                    next.permission_state(*user_id, removed_package.app_id, permission_name);
                let reset_flags = if uid_target_sdk < ANDROID_M_API_LEVEL && definition.is_runtime()
                {
                    FLAG_PERMISSION_REVIEW_REQUIRED | FLAG_PERMISSION_REVOKED_COMPAT
                } else {
                    0
                };
                if next
                    .update_permission_flags(
                        *user_id,
                        removed_package.app_id,
                        permission_name,
                        user_settable_mask,
                        reset_flags,
                    )
                    .map_err(state_error)?
                {
                    // API 34's delaying reset callback forwards AndroidPackage.getUid() here;
                    // that value is the appId, unlike the composed UID used by grant/revoke.
                    let uid = removed_package.app_id;
                    immediate_callbacks.push(if definition.is_runtime() {
                        changed_users.insert(*user_id);
                        ResetPermissionCallback::RuntimeFlagsChanged { uid }
                    } else {
                        ResetPermissionCallback::InstallFlagsChanged { uid }
                    });
                }
                if !definition.is_runtime() || old_flags & policy_or_system != 0 {
                    continue;
                }
                if old_flags
                    & (FLAG_PERMISSION_GRANTED_BY_DEFAULT | FLAG_PERMISSION_GRANTED_BY_ROLE)
                    != 0
                {
                    let restriction_exempt = old_flags
                        & (FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT
                            | FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT
                            | FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT)
                        != 0;
                    let may_grant = active_package.target_sdk_version >= ANDROID_M_API_LEVEL
                        && (!definition.is_hard_restricted() || restriction_exempt)
                        && (!definition.is_soft_restricted()
                            || soft_grant_allowed
                                .get(&(*user_id, permission_name.clone()))
                                .copied()
                                .unwrap_or(false));
                    if may_grant
                        && next
                            .grant_permission(*user_id, removed_package.app_id, permission_name)
                            .map_err(state_error)?
                    {
                        immediate_callbacks.push(ResetPermissionCallback::RuntimeGranted {
                            uid: compose_uid(*user_id, removed_package.app_id)?,
                            app_id: removed_package.app_id,
                            user_id: *user_id,
                            gids_changed: definition.has_gids(),
                        });
                    }
                } else if reset_flags & FLAG_PERMISSION_REVIEW_REQUIRED == 0
                    && !is_permission_split_from_non_runtime(&next, permission_name, uid_target_sdk)
                    && next
                        .revoke_permission(*user_id, removed_package.app_id, permission_name)
                        .map_err(state_error)?
                {
                    changed_users.insert(*user_id);
                    if was_granted {
                        revoked.insert((*user_id, removed_package.app_id));
                    }
                }
            }
        }
        let sync_users = revoked
            .iter()
            .map(|(user_id, _)| *user_id)
            .collect::<BTreeSet<_>>();
        *store = next;
        drop(store);

        if !run_effects { return Ok(()); }

        let mut errors = Vec::new();
        for user_id in &sync_users {
            self.persistence.write_sync(*user_id).map_err(PermissionOwnerError::Callback)?;
        }
        for callback in immediate_callbacks {
            match callback {
                ResetPermissionCallback::RuntimeFlagsChanged { uid } => {
                    if let Err(error) = self.effects.permissions_changed(uid) {
                        errors.push(format!("notify reset flags for uid {uid}: {error}"));
                    }
                }
                ResetPermissionCallback::InstallFlagsChanged { uid } => {
                    self.effects.permission_definitions_changed(true).map_err(PermissionOwnerError::Callback)?;
                    if let Err(error) = self.effects.permissions_changed(uid) {
                        errors.push(format!("notify reset install flags for uid {uid}: {error}"));
                    }
                }
                ResetPermissionCallback::RuntimeGranted {
                    uid,
                    app_id,
                    user_id,
                    gids_changed,
                } => {
                    if let Err(error) = self.effects.permissions_changed(uid) {
                        errors.push(format!("notify reset grant for uid {uid}: {error}"));
                    }
                    self.effects.permission_definitions_changed(true).map_err(PermissionOwnerError::Callback)?;
                    if gids_changed {
                        if let Err(error) = self.effects.kill_uid_for_permission_change(
                            app_id,
                            signed_user_id(user_id)?,
                            "permission grant or revoke changed gids",
                        ) {
                            errors.push(format!(
                                "enqueue reset-grant GID kill for uid {uid}: {error}"
                            ));
                        }
                    }
                }
            }
        }
        for (user_id, app_id) in revoked {
            let uid = compose_uid(user_id, app_id)?;
            if let Err(error) = self.effects.permissions_changed(uid) {
                errors.push(format!("notify reset permissions for uid {uid}: {error}"));
            }
            if let Err(error) = self.effects.kill_uid_for_permission_change(
                app_id,
                signed_user_id(user_id)?,
                "permissions revoked",
            ) {
                errors.push(format!(
                    "enqueue reset-permission kill for uid {uid}: {error}"
                ));
            }
        }
        for user_id in changed_users.difference(&sync_users) {
            if let Err(error) = self.persistence.schedule_write(*user_id) {
                errors.push(format!(
                    "schedule reset permission persistence for user {user_id}: {error}"
                ));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(PermissionOwnerError::External(errors.join("; ")))
        }
    }


    pub fn on_user_created(&self, user_id: u32) -> Result<(), PermissionOwnerError> {
        if !self.users.user_exists(user_id).map_err(external)? {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "User {user_id} was not published by User owner"
            )));
        }
        // API-34 does not merely allocate an empty DevicePermissionState here. Its
        // `onUserCreated` callback immediately executes `updateAllPermissions(..., true)`, which
        // derives the new user's install/runtime grants from every currently installed package.
        // Capture all Package-owned facts before taking Permission's lock so a failed or partial
        // Package projection cannot publish an under-authorized new-user state.
        let packages = self
            .packages
            .installed_packages_in_scan_order()
            .map_err(external)?;
        let user_ids = self
            .users
            .user_ids_including_pre_created()
            .map_err(external)?;
        if !user_ids.contains(&user_id) {
            return Err(PermissionOwnerError::External(format!(
                "User owner omitted newly published user {user_id} from its pre-created-inclusive projection"
            )));
        }
        let mut package_requests = Vec::with_capacity(packages.len());
        for package in packages {
            package.validate()?;
            let requests = self.package_uid_requests(&package, &user_ids)?;
            package_requests.push((package, requests));
        }

        let mut store = self
            .store
            .write()
            .map_err(|_| poisoned("User creation permission reconciliation"))?;
        let mut next = store.clone();
        next.create_user(user_id);
        let mut changed_users = BTreeSet::new();
        let mut changed_uids = BTreeSet::new();
        for (package, requests) in &package_requests {
            for changed_user_id in
                Self::reconcile_package_state_locked(&mut next, package, &user_ids, requests)?
            {
                changed_users.insert(changed_user_id);
                changed_uids.insert((changed_user_id, package.app_id));
            }
        }
        for changed_user_id in &changed_users {
            self.persistence
                .schedule_write(*changed_user_id)
                .map_err(external)?;
        }
        *store = next;
        drop(store);
        for (changed_user_id, app_id) in changed_uids {
            self.effects
                .permissions_changed(compose_uid(changed_user_id, app_id)?)
                .map_err(external)?;
        }
        Ok(())
    }

    /// The PMS boot removal callback, after Settings removed the old system package.
    /// This is not an ordinary uninstall transaction and does not require systemReady.
    pub fn on_boot_system_package_removed(&self,
        request: PermissionBootSystemPackageRemovalRequest) -> Result<(), PermissionOwnerError> {
        let users = if request.user_id == -1 {
            self.users.user_ids_including_pre_created().map_err(external)?
        } else {
            vec![u32::try_from(request.user_id).map_err(|_| {
                PermissionOwnerError::InvalidArgument("Invalid user ID".to_owned())
            })?]
        };
        self.update_permissions_for_boot_removal(&request.package_name, &users)?;
        for user_id in users {
            if request.shared_uid_packages.is_empty() {
                let mut store = self.store.write().map_err(|_| poisoned("Boot UID removal"))?;
                if store.user_state(user_id).is_some() {
                    let user = store.user_state_mut(user_id);
                    user.remove_uid_state(request.app_id);
                    user.set_install_permissions_fixed(&request.package_name, false);
                }
                continue;
            }
            let Some(leaving) = &request.deleted_package else {
                native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "PermissionManager",
                    "Trying to update info for null package. Just ignoring");
                continue;
            };
            let mut gids_changed = false;
            for name in &leaving.requested_permissions {
                if request.shared_uid_packages.iter().any(|member| {
                    member.package_name != leaving.package_name && member.requests_permission(name)
                }) { continue; }
                let mut store = self.store.write().map_err(|_| poisoned("Boot shared UID removal"))?;
                if store.user_state(user_id).and_then(|user| user.uid_state(request.app_id)).is_none() {
                    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "PermissionManager",
                        &format!("Missing permission state for package {} and user {}",
                            leaving.package_name, user_id));
                    continue;
                }
                let Some(definition) = store.registry().permission(name) else { continue; };
                let has_gids = definition.has_gids();
                let removed = store.user_state_mut(user_id).uid_state_mut(request.app_id)
                    .remove_permission(name);
                gids_changed |= removed && has_gids;
            }
            if gids_changed {
                self.boot_handler_effects.kill_uid_for_permission_change_typed(
                    request.app_id, -1, "permission grant or revoke changed gids")?;
            }
        }
        Ok(())
    }

    fn update_permissions_for_boot_removal(&self, package_name: &str, users: &[u32])
        -> Result<(), PermissionOwnerError> {
        // updatePermissions(name, null): trees, dynamic/source definitions, then each live
        // Package in Settings order. Mutations are applied to the one store, not a candidate
        // cloned graph; a callback failure must leave the already-applied prefix visible.
        let trees_changed;
        {
            let mut store = self.store.write().map_err(|_| poisoned("Boot permission trees"))?;
            let trees = store.registry().permission_trees()
                .filter(|tree| tree.package_name() == package_name)
                .map(|tree| tree.name().to_owned()).collect::<Vec<_>>();
            trees_changed = !trees.is_empty();
            for name in trees {
                native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "PermissionManager",
                    &format!("Removing permission tree {name} that used to be declared by {package_name}"));
                store.registry_mut().remove_permission_tree(&name);
            }
        }
        let definitions = {
            let mut store = self.store.write().map_err(|_| poisoned("Boot permission definitions"))?;
            let dynamic = store.registry().permissions()
                .filter(|definition| definition.permission_type() == PermissionType::Dynamic)
                .filter_map(|definition| store.registry().find_permission_tree(definition.name())
                    .map(|tree| (definition.clone(), tree.package_name().to_owned(), tree.uid())))
                .collect::<Vec<_>>();
            for (old, owner, uid) in dynamic {
                let updated = PermissionDefinition::new(old.name(), owner,
                    PermissionType::Dynamic, old.protection_level(), old.flags(), uid)
                    .with_group(old.group().map(str::to_owned))
                    .with_background_permission(old.background_permission().map(str::to_owned))
                    .with_non_localized_text(old.non_localized_label().map(str::to_owned),
                        old.non_localized_description().map(str::to_owned))
                    .with_icon(old.icon()).with_retained_definition_state(&old);
                store.registry_mut().add_permission(updated);
            }
            store.registry().permissions().filter(|definition| definition.package_name() == package_name)
                .cloned().collect::<Vec<_>>()
        };
        let definitions_changed = !definitions.is_empty();
        for definition in definitions {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "PermissionManager",
                &format!("Removing permission {} that used to be declared by {}",
                    definition.name(), definition.package_name()));
            let packages = self.packages.permission_update_packages().map_err(external)?;
            if definition.is_runtime() {
                for user_id in self.users.user_ids().map_err(external)? {
                    for package in &packages {
                        if package.target_sdk_version < ANDROID_M_API_LEVEL { continue; }
                        if !self.users.user_exists(user_id).map_err(external)? { continue; }
                        let Some((app_id, instant)) = self.packages
                            .grant_query_facts(&package.package_name, user_id).map_err(external)?
                            else { continue; };
                        if self.packages.filter_app_access(&package.package_name, SYSTEM_UID, user_id)
                            .map_err(external)? { continue; }
                        self.enforce_any(SYSTEM_UID, &[REVOKE_RUNTIME_PERMISSIONS])?;
                        self.enforce_cross_user(PermissionCaller { uid: SYSTEM_UID, pid: -1 },
                            user_id, true, true)?;
                        let changed = {
                            let mut store = self.store.write().map_err(|_| poisoned("Boot runtime revoke"))?;
                            let granted = store.check_app_id_permission(user_id, app_id, instant,
                                definition.name()) == crate::native_permission_state::state::PERMISSION_GRANTED;
                            if !granted { false } else {
                                store.revoke_permission(user_id, app_id, definition.name())
                                    .map_err(state_error)?
                            }
                        };
                        if changed {
                            self.effects.permissions_changed(compose_uid(user_id, package.app_id)?)
                                .map_err(external)?;
                            self.effects.permission_definitions_changed(false).map_err(PermissionOwnerError::Callback)?;
                            self.boot_handler_effects.kill_uid_for_permission_change_typed(
                                package.app_id, signed_user_id(user_id)?, "permissions revoked")?;
                            self.notify_runtime_permission_state_changed(&package.package_name, user_id)?;
                        }
                    }
                }
            } else {
                for package in &packages {
                    let users = self.users.user_ids().map_err(external)?;
                    let mut store = self.store.write().map_err(|_| poisoned("Boot install permission removal"))?;
                    for user_id in users {
                        if store.user_state(user_id).and_then(|user| user.uid_state(package.app_id)).is_none() {
                            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "PermissionManager",
                                &format!("Missing permission state for package {} and user {}",
                                    package.package_name, user_id));
                            continue;
                        }
                        store.user_state_mut(user_id).uid_state_mut(package.app_id)
                            .remove_permission(definition.name());
                    }
                }
            }
            self.store.write().map_err(|_| poisoned("Boot definition removal"))?
                .registry_mut().remove_permission(definition.name());
        }
        if trees_changed || definitions_changed {
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "PermissionManager",
                "Permission ownership changed. Updating all permissions.");
        }
        // updatePermissions restores every live package after each source removal. Other old
        // sources can still exist in mRegistry until their own callback; use those definitions,
        // not only this boot's scanned manifests. Release the store before querying Package.
        let definitions = self.store.read().map_err(|_| poisoned("Boot restore definitions"))?
            .registry().permissions().cloned().collect::<Vec<_>>();
        for package in self.packages.permission_update_packages().map_err(external)? {
            let Some(facts) = self.packages.permission_restore_facts(&package.package_name, users,
                &definitions)
                .map_err(external)? else { continue; };
            let mut updated_users = Vec::new();
            {
                let mut store = self.store.write().map_err(|_| poisoned("Boot restorePermissionState"))?;
                for user_id in users {
                    let before = store.user_state(*user_id).and_then(|user| user.uid_state(package.app_id))
                        .cloned().unwrap_or_default();
                    let user_facts = RestoreUserFacts { user_id: *user_id,
                        instant_app: false, // API-34 restorePermissionState's instant filter is disabled.
                        permission_policy_initialized: *facts.permission_policy_initialized.get(user_id)
                            .ok_or_else(|| external("PermissionPolicy user facts missing".to_owned()))?,
                        uid_requested_permissions: &facts.uid_requested_permissions,
                        uid_implicit_permissions: &facts.uid_implicit_permissions,
                        uid_target_sdk_version: facts.uid_target_sdk_version,
                        package_implicit_permissions: Some(&facts.package_implicit_permissions) };
                    restore_user_permission_state_locked(&mut store, &facts.package, &user_facts,
                        false, facts.leanback, false)?;
                    let after = store.user_state(*user_id).and_then(|user| user.uid_state(package.app_id));
                    let runtime_changed = store.registry().permissions().filter(|p| p.is_runtime())
                        .any(|p| {
                            let before = before.permission_state(p.name())
                                .map(|state| (state.is_granted(), state.flags())).unwrap_or((false, 0));
                            let after = after.and_then(|u| u.permission_state(p.name()))
                                .map(|state| (state.is_granted(), state.flags())).unwrap_or((false, 0));
                            before != after
                        });
                    let new_implicit_runtime = facts.package_implicit_permissions.iter().any(|name| {
                        facts.package.requests_permission(name) && before.permission_state(name).is_none()
                            && store.registry().permission(name).map_or(false, PermissionDefinition::is_runtime)
                    });
                    if before.is_missing() || runtime_changed || new_implicit_runtime { updated_users.push(*user_id); }
                }
            }
            for user_id in &updated_users { self.persistence.schedule_write(*user_id).map_err(external)?; }
            for user_id in updated_users {
                self.notify_runtime_permission_state_changed(&package.package_name, user_id)?;
            }
        }
        Ok(())
    }

    pub fn on_user_removed(&self, user_id: u32) -> Result<(), PermissionOwnerError> {
        self.persistence.cancel_user(user_id).map_err(external)?;
        self.runtime_persistence_recovered_users
            .lock()
            .map_err(|_| poisoned("Runtime permission recovery receipt removal"))?
            .remove(&user_id);
        self.store
            .write()
            .map_err(|_| poisoned("User removal permission state"))?
            .remove_user(user_id);
        Ok(())
    }

    fn admit_runtime_persistence_package_generation(
        &self,
        package_generation: u64,
    ) -> Result<(), PermissionOwnerError> {
        if package_generation == 0 {
            return Err(PermissionOwnerError::InvalidArgument(
                "runtime-permission persistence requires a non-zero Package generation".to_owned(),
            ));
        }
        let mut observed = self
            .runtime_persistence_package_generation
            .load(Ordering::Acquire);
        loop {
            if package_generation < observed {
                return Err(PermissionOwnerError::External(format!(
                    "stale runtime-permission Package generation {package_generation}; current fence is {observed}"
                )));
            }
            if package_generation == observed {
                return Ok(());
            }
            match self
                .runtime_persistence_package_generation
                .compare_exchange_weak(
                    observed,
                    package_generation,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                ) {
                Ok(_) => return Ok(()),
                Err(current) => observed = current,
            }
        }
    }

    fn runtime_permission_grant_snapshot(
        &self,
        user_id: u32,
        package_generation: u64,
        identities: &[PermissionPackageIdentity],
    ) -> Result<PermissionRuntimePermissionGrantSnapshot, PermissionOwnerError> {
        self.admit_runtime_persistence_package_generation(package_generation)?;
        let document = self
            .store
            .read()
            .map_err(|_| poisoned("Runtime permission persistence snapshot"))?
            .runtime_document(user_id, identities)
            .map_err(state_error)?;
        PermissionRuntimePermissionGrantSnapshot::new(
            package_generation,
            user_id,
            document.package_permissions().clone(),
            document.shared_user_permissions().clone(),
        )
    }

    fn apply_runtime_permission_grant_snapshot(
        &self,
        snapshot: PermissionRuntimePermissionGrantSnapshot,
        identities: &[PermissionPackageIdentity],
        upgrade_from_pre_r: bool,
    ) -> Result<(), PermissionOwnerError> {
        let PermissionRuntimePermissionGrantSnapshot {
            package_generation,
            user_id,
            package_permissions,
            shared_user_permissions,
        } = snapshot;
        self.admit_runtime_persistence_package_generation(package_generation)?;
        let mut recovered = self
            .runtime_persistence_recovered_users
            .lock()
            .map_err(|_| poisoned("Runtime permission recovery receipts"))?;
        if let Some(previous) = recovered.get(&user_id) {
            return Err(PermissionOwnerError::External(format!(
                "runtime-permission user {} was already recovered from Package generation {previous}",
                user_id
            )));
        }
        // Validate the complete Package identity tuple before mutating Permission. This reuses
        // PermissionStore's shared-user/appId consistency checks and prevents a partial apply
        // from a mixed or stale Package generation.
        self.store
            .read()
            .map_err(|_| poisoned("Runtime permission recovery identity validation"))?
            .runtime_document(user_id, identities)
            .map_err(state_error)?;
        let mut document = RuntimePermissionsDocument::new(0, None);
        for (package_name, records) in package_permissions {
            document.set_package_permissions(package_name, records);
        }
        for (shared_user_name, records) in shared_user_permissions {
            document.set_shared_user_permissions(shared_user_name, records);
        }
        self.store
            .write()
            .map_err(|_| poisoned("Runtime permission restore"))?
            .load_runtime_document(user_id, &document, identities, upgrade_from_pre_r);
        recovered.insert(user_id, package_generation);
        Ok(())
    }

    /// Calls API-34 PermissionControllerManager and waits up to 60 seconds for its callback.
    /// A manager-side transport failure completes with an empty payload; failure to receive the
    /// callback within the API-34 wait maps to Java's nullable result.
    pub fn backup_runtime_permissions(
        &self,
        user_id: u32,
    ) -> Result<Option<Vec<u8>>, PermissionOwnerError> {
        let attachment = self.runtime_permission_controller()?;
        let (sender, receiver) = mpsc::sync_channel(1);
        attachment
            .manager
            .get_runtime_permission_backup(
                user_id,
                Arc::clone(&attachment.callback_executor),
                Box::new(move |backup| {
                    let _ = sender.send(backup);
                }),
            )
            .map_err(external)?;
        match receiver.recv_timeout(RUNTIME_PERMISSION_BACKUP_TIMEOUT) {
            Ok(backup) => Ok(Some(backup)),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(mpsc::RecvTimeoutError::Disconnected) => Ok(None),
        }
    }

    /// Starts API-34 PermissionControllerManager's one-way stage/apply pipe transfer.
    pub fn restore_runtime_permissions_backup(
        &self,
        backup: &[u8],
        user_id: u32,
    ) -> Result<(), PermissionOwnerError> {
        let attachment = self.runtime_permission_controller()?;
        self.has_no_delayed_permission_backup
            .lock()
            .map_err(|_| poisoned("Delayed permission backup state"))?
            .remove(&user_id);
        attachment
            .manager
            .stage_and_apply_runtime_permissions_backup(backup.to_vec(), user_id)
            .map_err(external)
    }

    /// Asynchronously asks PermissionController to apply a staged package entry. The no-more flag
    /// is updated only by the callback on the process-shared `android.perm` Executor.
    pub fn restore_delayed_runtime_permissions(
        self: &Arc<Self>,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), PermissionOwnerError> {
        if self
            .has_no_delayed_permission_backup
            .lock()
            .map_err(|_| poisoned("Delayed permission backup state"))?
            .contains(&user_id)
        {
            return Ok(());
        }
        let attachment = self.runtime_permission_controller()?;
        let delayed_state = Arc::clone(&self.has_no_delayed_permission_backup);
        attachment
            .manager
            .apply_staged_runtime_permission_backup(
                package_name.to_owned(),
                user_id,
                Arc::clone(&attachment.callback_executor),
                Box::new(move |has_more_backup| {
                    if !has_more_backup {
                        delayed_state
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .insert(user_id);
                    }
                }),
            )
            .map_err(external)
    }

    pub fn reset_runtime_permissions_for_user(
        &self,
        caller: PermissionCaller,
        user_id: u32,
    ) -> Result<bool, PermissionOwnerError> {
        self.enforce_cross_user(caller, user_id, true, true)?;
        self.enforce_any(caller.uid, &[REVOKE_RUNTIME_PERMISSIONS])?;
        let packages = self
            .packages
            .installed_packages(user_id)
            .map_err(external)?;
        let app_ids = packages
            .iter()
            .map(|package| package.app_id)
            .collect::<BTreeSet<_>>();
        let mut store = self
            .store
            .write()
            .map_err(|_| poisoned("Runtime permission reset"))?;
        let mut next = store.clone();
        let changed_app_ids = app_ids
            .into_iter()
            .filter(|app_id| next.reset_runtime_permissions(user_id, *app_id))
            .collect::<Vec<_>>();
        if !changed_app_ids.is_empty() {
            self.persistence.schedule_write(user_id).map_err(external)?;
            *store = next;
        }
        drop(store);
        for app_id in &changed_app_ids {
            self.effects
                .permissions_changed(compose_uid(user_id, *app_id)?)
                .map_err(external)?;
            self.effects
                .kill_uid_for_permission_change(
                    *app_id,
                    signed_user_id(user_id)?,
                    "runtime permissions reset",
                )
                .map_err(external)?;
        }
        Ok(!changed_app_ids.is_empty())
    }

    pub fn gids_for_uid(&self, uid: u32) -> Result<Vec<i32>, PermissionOwnerError> {
        Ok(self
            .store
            .read()
            .map_err(|_| poisoned("Permission GID read"))?
            .gids_for_uid(uid))
    }

    pub fn app_op_permission_packages(
        &self,
        permission_name: &str,
    ) -> Result<Vec<String>, PermissionOwnerError> {
        Ok(self
            .store
            .read()
            .map_err(|_| poisoned("App-op permission package read"))?
            .registry()
            .app_op_packages(permission_name)
            .map(|packages| packages.iter().cloned().collect())
            .unwrap_or_default())
    }

    pub fn installed_permissions(
        &self,
        package_name: &str,
    ) -> Result<BTreeSet<String>, PermissionOwnerError> {
        Ok(self
            .store
            .read()
            .map_err(|_| poisoned("Installed permission read"))?
            .registry()
            .permissions()
            .filter(|permission| permission.package_name() == package_name)
            .map(|permission| permission.name().to_owned())
            .collect())
    }

    pub fn granted_permissions(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<BTreeSet<String>, PermissionOwnerError> {
        if user_id > i32::MAX as u32 {
            return Err(PermissionOwnerError::InvalidArgument("userId exceeds Android signed range".to_owned()));
        }
        let Some((app_id, instant_app)) = self
            .packages
            .grant_query_facts(package_name, user_id)
            .map_err(external)?
        else {
            return Ok(BTreeSet::new());
        };
        let store = self
            .store
            .read()
            .map_err(|_| poisoned("Granted permission read"))?;
        let Some(uid_state) = store.user_state(user_id).and_then(|user| user.uid_state(app_id)) else {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "PermissionManager",
                &format!("Missing permissions state for {package_name} and user {user_id}"));
            return Ok(BTreeSet::new());
        };
        let mut granted = BTreeSet::new();
        for name in uid_state.granted_permissions_in_order() {
            if instant_app {
                let Some(permission) = store.registry().permission(name) else {
                    continue;
                };
                if !permission.is_instant() {
                    let uid = user_id.wrapping_mul(PER_USER_RANGE).wrapping_add(app_id % PER_USER_RANGE);
                    native_framework::native_log_output::security_event("140256621", uid as i32, name);
                    continue;
                }
            }
            granted.insert(name.to_owned());
        }
        Ok(granted)
    }

    pub fn is_permissions_review_required(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<bool, PermissionOwnerError> {
        let Some(package) = self
            .packages
            .package_snapshot(package_name, user_id)
            .map_err(external)?
        else {
            return Ok(false);
        };
        let store = self
            .store
            .read()
            .map_err(|_| poisoned("Permission review read"))?;
        Ok(package.requested_permissions.iter().any(|permission| {
            store
                .permission_state(user_id, package.app_id, permission)
                .1
                & FLAG_PERMISSION_REVIEW_REQUIRED
                != 0
        }))
    }

    /// Applies one AOSP default-permission policy set after LegacyPermission has enforced its
    /// system/phone caller. Only requested runtime permissions of eligible packages are touched.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_default_permission_set(
        &self,
        caller: PermissionCaller,
        package_names: &[String],
        user_id: u32,
        permission_names: &[&str],
        grant: bool,
        system_fixed: bool,
        whitelist_restricted: bool,
        require_system_package: bool,
        policy_requested_permissions: &[String],
    ) -> Result<Vec<u32>, PermissionOwnerError> {
        if !self.users.user_exists(user_id).map_err(external)? {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "Unknown user {user_id}"
            )));
        }
        let mut packages = Vec::new();
        for package_name in package_names {
            let Some(package) = self
                .packages
                .package_snapshot(package_name, user_id)
                .map_err(external)?
            else {
                continue;
            };
            if (!require_system_package || package.system_package)
                && package.target_sdk_version >= ANDROID_M_API_LEVEL
            {
                packages.push(package);
            }
        }
        let mut changed_app_ids = BTreeSet::new();
        for package in &packages {
            let mut expanded_permissions = permission_names
                .iter()
                .map(|permission| (*permission).to_owned())
                .collect::<BTreeSet<_>>();
            if grant {
                let store = self.store.read().map_err(|_| poisoned("Default permission splits"))?;
                for split in store.split_permissions() {
                    if package.target_sdk_version < split.target_sdk()
                        && permission_names.iter().any(|permission| *permission == split.split_permission())
                    {
                        expanded_permissions.extend(split.new_permissions().iter().cloned());
                    }
                }
            }
            // revokeRuntimePermissions iterates the input ArraySet, not the package manifest,
            // and does not expand split permissions. Stable hash order preserves collisions.
            let mut revoke_permissions = permission_names.to_vec();
            revoke_permissions.sort_by_key(|name| name.encode_utf16().fold(0_i32,
                |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit))));
            revoke_permissions.dedup();
            let requested: Vec<&str> = if grant {
                policy_requested_permissions.iter().map(String::as_str).collect()
            } else {
                revoke_permissions.into_iter()
                    .filter(|name| package.requests_permission(name)).collect()
            };
            // AOSP carries existing exemption bits forward through this package's grant loop.
            let mut new_flags = FLAG_PERMISSION_GRANTED_BY_DEFAULT
                | if system_fixed { FLAG_PERMISSION_SYSTEM_FIXED } else { 0 };
            for permission_name in requested {
                if !expanded_permissions.contains(permission_name) {
                    continue;
                }
                // grantRuntimePermissions/revokeRuntimePermissions do not prefilter the
                // supplied set by protection level or registry presence. The actual flags,
                // grant and revoke calls own their normal and error behavior.
                let old_flags = self.permission_flags(caller, &package.package_name,
                    permission_name, user_id)?;
                let mut changed = false;
                let old_default = old_flags & FLAG_PERMISSION_GRANTED_BY_DEFAULT != 0;
                if grant {
                    let fixed_or_user_set = old_flags & (FLAG_PERMISSION_USER_SET
                                | FLAG_PERMISSION_USER_FIXED
                                | FLAG_PERMISSION_POLICY_FIXED
                                | FLAG_PERMISSION_SYSTEM_FIXED) != 0;
                    let changing_system_fixed = system_fixed
                        && old_flags & FLAG_PERMISSION_SYSTEM_FIXED != 0;
                    if !fixed_or_user_set || changing_system_fixed {
                        if old_flags & FLAG_PERMISSION_POLICY_FIXED != 0 {
                            continue;
                        }
                        new_flags |= old_flags & (FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT
                            | FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT
                            | FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT);
                        // Use the same PermissionManager operations as NO_PM_CACHE. In
                        // particular, allowlisting must happen before the real grant checks.
                        let restricted = if whitelist_restricted {
                            self.store.read()
                                .map_err(|_| poisoned("Default permission definition"))?
                                .registry().permission(permission_name)
                                .map_or(false, |definition|
                                    definition.is_hard_restricted() || definition.is_soft_restricted())
                        } else {
                            false
                        };
                        if restricted {
                            changed |= self.update_permission_flags(caller, &package.package_name,
                                permission_name, user_id, FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT,
                                FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT, true)?;
                        }
                        if changing_system_fixed {
                            changed |= self.update_permission_flags(caller, &package.package_name,
                                permission_name, user_id, old_flags,
                                old_flags & !FLAG_PERMISSION_SYSTEM_FIXED, true)?;
                        }
                        if self.check_package_permission(caller, &package.package_name,
                            permission_name, user_id)? != crate::native_permission_state::state::PERMISSION_GRANTED
                        {
                            changed |= self.grant_runtime_permission(caller, &package.package_name,
                                permission_name, user_id)?;
                        }
                        changed |= self.update_permission_flags(caller, &package.package_name,
                            permission_name, user_id, new_flags | FLAG_PERMISSION_REVIEW_REQUIRED,
                            new_flags, true)?;
                    }
                    // An additional non-fixed default handler weakens a previous default grant.
                    if old_default && old_flags & FLAG_PERMISSION_SYSTEM_FIXED != 0 && !system_fixed
                    {
                        changed |= self.update_permission_flags(caller, &package.package_name,
                            permission_name, user_id, FLAG_PERMISSION_SYSTEM_FIXED, 0, true)?;
                    }
                } else if old_default
                    && old_flags & FLAG_PERMISSION_POLICY_FIXED == 0
                    && (old_flags & FLAG_PERMISSION_SYSTEM_FIXED == 0 || system_fixed)
                {
                    changed |= self.revoke_runtime_permission(caller, &package.package_name,
                        permission_name, user_id, None)?;
                    // AOSP keeps SYSTEM_FIXED and restriction exemptions sticky on revoke.
                    changed |= self.update_permission_flags(caller, &package.package_name,
                        permission_name, user_id, FLAG_PERMISSION_GRANTED_BY_DEFAULT, 0, true)?;
                }
                if changed {
                    changed_app_ids.insert(package.app_id);
                }
            }
        }
        Ok(changed_app_ids.into_iter().collect())
    }

    fn require_visible_package(
        &self,
        caller: PermissionCaller,
        package_name: &str,
        user_id: u32,
    ) -> Result<PermissionPackageSnapshot, PermissionOwnerError> {
        let package = self
            .packages
            .package_snapshot(package_name, user_id)
            .map_err(external)?
            .ok_or_else(|| PermissionOwnerError::UnknownPackage(package_name.to_owned()))?;
        if self
            .packages
            .filter_app_access(package_name, caller.uid, user_id)
            .map_err(external)?
        {
            return Err(PermissionOwnerError::UnknownPackage(
                package_name.to_owned(),
            ));
        }
        Ok(package)
    }

    fn enforce_cross_user(
        &self,
        caller: PermissionCaller,
        user_id: u32,
        require_full: bool,
        check_shell: bool,
    ) -> Result<(), PermissionOwnerError> {
        if !self.users.user_exists(user_id).map_err(external)? {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "Unknown user {user_id}"
            )));
        }
        if caller.user_id() == user_id || caller.uid == ROOT_UID || caller.app_id() == SYSTEM_UID {
            return Ok(());
        }
        let allowed = if require_full {
            self.has_permission(caller.uid, INTERACT_ACROSS_USERS_FULL)?
        } else {
            self.has_permission(caller.uid, INTERACT_ACROSS_USERS_FULL)?
                || self.has_permission(caller.uid, INTERACT_ACROSS_USERS)?
        };
        if !allowed {
            return Err(PermissionOwnerError::Security(format!(
                "uid {} cannot act across users for user {user_id}",
                caller.uid
            )));
        }
        if check_shell {
            self.enforce_shell_restriction(caller, user_id)?;
        }
        Ok(())
    }

    fn enforce_shell_restriction(
        &self,
        caller: PermissionCaller,
        user_id: u32,
    ) -> Result<(), PermissionOwnerError> {
        if caller.app_id() == SHELL_UID
            && self
                .users
                .has_restriction(user_id, "no_debugging_features")
                .map_err(external)?
        {
            return Err(PermissionOwnerError::Security(format!(
                "Shell is restricted for user {user_id}"
            )));
        }
        Ok(())
    }

    fn enforce_any(&self, uid: u32, permissions: &[&str]) -> Result<(), PermissionOwnerError> {
        if uid == ROOT_UID || uid % PER_USER_RANGE == SYSTEM_UID {
            return Ok(());
        }
        for permission in permissions {
            if self.has_permission(uid, permission)? {
                return Ok(());
            }
        }
        Err(PermissionOwnerError::Security(format!(
            "uid {uid} lacks one of {permissions:?}"
        )))
    }

    fn has_permission(
        &self,
        uid: u32,
        permission_name: &str,
    ) -> Result<bool, PermissionOwnerError> {
        self.authorizer
            .uid_has_permission(uid, permission_name)
            .map_err(external)
    }
}

#[derive(Default)]
struct InstallUserResult {
    changed: bool,
    install_permission_changed: bool,
    runtime_revoked: bool,
    runtime_granted: bool,
}

fn validate_install_request(
    request: &PermissionPackageInstallRequest,
) -> Result<(), PermissionOwnerError> {
    validate_package_install_transaction_identity(
        request.package_generation,
        request.package_transaction_token,
    )?;
    if request.users.is_empty() || request.install_user_ids.is_empty() {
        return Err(PermissionOwnerError::InvalidArgument(
            "install requires USER_ALL facts and at least one target user".to_owned(),
        ));
    }
    let replacing = !matches!(request.kind, PermissionInstallKind::NewInstall);
    if replacing != request.previous_package.is_some() {
        return Err(PermissionOwnerError::InvalidArgument(
            "new install must not have an old package; replace/restore must have one".to_owned(),
        ));
    }
    if let Some(previous) = &request.previous_package {
        previous.validate()?;
        if previous.package_name != request.package.package_name {
            return Err(PermissionOwnerError::InvalidArgument(
                "old and new package names differ".to_owned(),
            ));
        }
        if request.previous_request_legacy_external_storage.is_none() {
            return Err(PermissionOwnerError::InvalidArgument(
                "replace/restore omitted the old legacy-storage manifest fact".to_owned(),
            ));
        }
    }
    if request.package.target_sdk_version < 0 {
        return Err(PermissionOwnerError::InvalidArgument(
            "install contains an invalid target SDK".to_owned(),
        ));
    }
    if request.package.app_id >= PER_USER_RANGE
        || request
            .previous_app_id
            .map_or(false, |app_id| app_id >= PER_USER_RANGE)
    {
        return Err(PermissionOwnerError::InvalidArgument(
            "install contains an invalid appId".to_owned(),
        ));
    }
    if request.previous_app_id == Some(request.package.app_id) {
        return Err(PermissionOwnerError::InvalidArgument(
            "previousAppId must identify an actual UID migration".to_owned(),
        ));
    }
    if !matches!(
        request.params.auto_revoke_permissions_mode,
        MODE_ALLOWED | MODE_IGNORED | MODE_DEFAULT
    ) {
        return Err(PermissionOwnerError::InvalidArgument(format!(
            "invalid auto-revoke mode {}",
            request.params.auto_revoke_permissions_mode
        )));
    }
    if request
        .params
        .permission_states
        .keys()
        .any(|name| !request.package.requests_permission(name))
        || request
            .params
            .allowlisted_restricted_permissions
            .iter()
            .any(|name| !request.package.requests_permission(name))
    {
        return Err(PermissionOwnerError::InvalidArgument(
            "installer parameters contain a permission not requested by the package".to_owned(),
        ));
    }
    Ok(())
}

fn validate_install_batch_request(
    batch: &PermissionPackageInstallBatchRequest,
) -> Result<(), PermissionOwnerError> {
    validate_package_install_transaction_identity(
        batch.package_generation,
        batch.package_transaction_token,
    )?;
    if batch.leaves.is_empty() {
        return Err(PermissionOwnerError::InvalidArgument(
            "atomic Package install batch has no leaves".to_owned(),
        ));
    }
    if batch.expected_package_names.is_empty() {
        return Err(PermissionOwnerError::InvalidArgument(
            "atomic Package install batch omitted SessionSet package coverage".to_owned(),
        ));
    }
    let mut package_names = BTreeSet::new();
    for request in &batch.leaves {
        if request.package_generation != batch.package_generation
            || request.package_transaction_token != batch.package_transaction_token
        {
            return Err(PermissionOwnerError::InvalidArgument(
                "atomic Package install leaves must share one generation and transaction token"
                    .to_owned(),
            ));
        }
        if !package_names.insert(request.package.package_name.clone()) {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "atomic Package install batch repeats package {:?}",
                request.package.package_name
            )));
        }
    }
    let actual_package_names = batch
        .leaves
        .iter()
        .map(|request| request.package.package_name.clone())
        .collect::<Vec<_>>();
    if actual_package_names != batch.expected_package_names {
        return Err(PermissionOwnerError::InvalidArgument(format!(
            "atomic Permission leaves {actual_package_names:?} do not cover SessionSet packages {:?}",
            batch.expected_package_names
        )));
    }
    Ok(())
}

fn batch_post_commit_package_identities(
    requests: &[PermissionPackageInstallRequest],
) -> Result<BTreeMap<u32, Vec<PermissionPackageIdentity>>, PermissionOwnerError> {
    let mut expected = None;
    for request in requests {
        let mut identities = BTreeMap::new();
        for facts in &request.users {
            if identities
                .insert(facts.user_id, facts.post_commit_package_identities.clone())
                .is_some()
            {
                return Err(PermissionOwnerError::InvalidArgument(format!(
                    "duplicate install user {}",
                    facts.user_id
                )));
            }
        }
        if let Some(expected) = &expected {
            if expected != &identities {
                return Err(PermissionOwnerError::InvalidArgument(format!(
                    "post-commit Package identities differ across atomic leaves at {:?}",
                    request.package.package_name
                )));
            }
        } else {
            expected = Some(identities);
        }
    }
    expected.ok_or_else(|| {
        PermissionOwnerError::InvalidArgument(
            "atomic Package install batch has no USER_ALL facts".to_owned(),
        )
    })
}

fn append_installer_effects(
    request: &PermissionPackageInstallRequest,
    installer_uid_modes: &mut Vec<(u32, u32, i32)>,
    auto_revoke_modes: &mut Vec<(u32, String, i32)>,
) -> Result<(), PermissionOwnerError> {
    for (permission_name, state) in &request.params.permission_states {
        if *state == PermissionInstallerState::Default || permission_name != USE_FULL_SCREEN_INTENT
        {
            continue;
        }
        let Some(op) = request
            .params
            .installer_changeable_app_ops
            .get(permission_name)
        else {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "missing AppOps mapping for installer-changeable {permission_name}"
            )));
        };
        for user_id in &request.install_user_ids {
            installer_uid_modes.push((
                *op,
                compose_uid(*user_id, request.package.app_id)?,
                if *state == PermissionInstallerState::Granted {
                    MODE_ALLOWED
                } else {
                    MODE_ERRORED
                },
            ));
        }
    }
    if request.params.auto_revoke_permissions_mode != MODE_DEFAULT {
        for user_id in &request.install_user_ids {
            auto_revoke_modes.push((
                compose_uid(*user_id, request.package.app_id)?,
                request.package.package_name.clone(),
                request.params.auto_revoke_permissions_mode,
            ));
        }
    }
    Ok(())
}

pub(crate) fn validate_package_install_transaction_identity(
    package_generation: u64,
    package_transaction_token: u64,
) -> Result<(), PermissionOwnerError> {
    if package_generation == 0 || package_transaction_token == 0 {
        return Err(PermissionOwnerError::InvalidArgument(
            "install requires a non-zero Package generation and transaction token".to_owned(),
        ));
    }
    Ok(())
}

fn validate_post_commit_identities(
    facts: &PermissionInstallUserFacts,
    package: &PermissionPackageSnapshot,
) -> Result<(), PermissionOwnerError> {
    let mut package_names = BTreeSet::new();
    for identity in &facts.post_commit_package_identities {
        if identity.package_name().is_empty()
            || !package_names.insert(identity.package_name().to_owned())
        {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "invalid or duplicate post-commit Package identity for user {}",
                facts.user_id
            )));
        }
    }
    let identity = facts
        .post_commit_package_identities
        .iter()
        .find(|identity| identity.package_name() == package.package_name)
        .ok_or_else(|| {
            PermissionOwnerError::InvalidArgument(format!(
                "post-commit Package identities omit {} for user {}",
                package.package_name, facts.user_id
            ))
        })?;
    if identity.app_id() != package.app_id
        || identity.shared_user_name() != package.shared_user_name.as_deref()
    {
        return Err(PermissionOwnerError::InvalidArgument(format!(
            "post-commit identity disagrees with reconciled facts for {} user {}",
            package.package_name, facts.user_id
        )));
    }
    Ok(())
}

fn package_list_runtime_projection(
    store: &PermissionStore,
    users: &[PermissionInstallUserFacts],
) -> Result<BTreeMap<String, PermissionPackageListRuntimeProjection>, PermissionOwnerError> {
    let mut identities_by_user = BTreeMap::new();
    for facts in users {
        if identities_by_user
            .insert(facts.user_id, facts.post_commit_package_identities.clone())
            .is_some()
        {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "duplicate packages.list projection user {}",
                facts.user_id
            )));
        }
    }
    package_list_runtime_projection_for_identities(store, &identities_by_user)
}

fn package_list_runtime_projection_for_identities(
    store: &PermissionStore,
    identities_by_user: &BTreeMap<u32, Vec<PermissionPackageIdentity>>,
) -> Result<BTreeMap<String, PermissionPackageListRuntimeProjection>, PermissionOwnerError> {
    let first = identities_by_user.values().next().ok_or_else(|| {
        PermissionOwnerError::InvalidArgument(
            "packages.list projection requires USER_ALL facts".to_owned(),
        )
    })?;
    let authoritative = first
        .iter()
        .map(|identity| {
            (
                identity.package_name().to_owned(),
                (
                    identity.app_id(),
                    identity.shared_user_name().map(str::to_owned),
                ),
            )
        })
        .collect::<BTreeMap<_, _>>();
    if authoritative.len() != first.len() {
        return Err(PermissionOwnerError::InvalidArgument(
            "packages.list projection contains duplicate Package identities".to_owned(),
        ));
    }
    let mut projection = authoritative
        .iter()
        .map(|(package_name, (app_id, shared_user_name))| {
            (
                package_name.clone(),
                PermissionPackageListRuntimeProjection {
                    app_id: *app_id,
                    shared_user_name: shared_user_name.clone(),
                    gids_by_user: BTreeMap::new(),
                    serialized_gids: Vec::new(),
                },
            )
        })
        .collect::<BTreeMap<_, _>>();
    for (user_id, package_identities) in identities_by_user {
        let identities = package_identities
            .iter()
            .map(|identity| {
                (
                    identity.package_name().to_owned(),
                    (
                        identity.app_id(),
                        identity.shared_user_name().map(str::to_owned),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>();
        if identities.len() != package_identities.len() || identities != authoritative {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "post-commit Package appId/shared-UID projection differs for user {}",
                user_id
            )));
        }
        for (package_name, (app_id, _)) in &authoritative {
            let uid = compose_uid(*user_id, *app_id)?;
            let gids = store
                .gids_for_uid(uid)
                .into_iter()
                .map(|gid| {
                    u32::try_from(gid).map_err(|_| {
                        PermissionOwnerError::External(format!(
                            "Permission candidate returned invalid Android GID {gid}"
                        ))
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let package = projection
                .get_mut(package_name)
                .expect("projection was created from authoritative identities");
            package.gids_by_user.insert(*user_id, gids);
        }
    }
    for package in projection.values_mut() {
        package.serialized_gids = package
            .gids_by_user
            .values()
            .flat_map(|gids| gids.iter().copied())
            .collect();
    }
    Ok(projection)
}

fn migrate_app_id_locked(
    next: &mut PermissionStore,
    request: &PermissionPackageInstallRequest,
    previous_app_id: u32,
    changed_users: &mut BTreeSet<u32>,
) -> Result<(), PermissionOwnerError> {
    for facts in &request.users {
        let source = next
            .user_state(facts.user_id)
            .and_then(|user| user.uid_state(previous_app_id))
            .cloned();
        let Some(source) = source else {
            continue;
        };
        if request.package.shared_user_name.is_some() {
            let destination = next
                .user_state(facts.user_id)
                .and_then(|user| user.uid_state(request.package.app_id))
                .cloned();
            let merged = match destination {
                Some(mut destination) => {
                    for (name, source_state) in source.permission_states() {
                        let (granted, flags) = match destination.permission_state(name) {
                            Some(destination_state) => merge_permission_state(
                                next,
                                facts.uid_target_sdk_version,
                                name,
                                source_state.is_granted(),
                                source_state.flags(),
                                destination_state.is_granted(),
                                destination_state.flags(),
                            ),
                            None => (source_state.is_granted(), source_state.flags()),
                        };
                        destination.put_permission(name, granted, flags);
                    }
                    destination
                }
                None => source.clone(),
            };
            next.user_state_mut(facts.user_id)
                .replace_uid_state(request.package.app_id, merged);
            next.user_state_mut(facts.user_id)
                .remove_uid_state(previous_app_id);
        } else {
            next.user_state_mut(facts.user_id)
                .replace_uid_state(request.package.app_id, source);
            if facts.previous_uid_survivor_requests.is_empty() {
                next.user_state_mut(facts.user_id)
                    .remove_uid_state(previous_app_id);
            } else {
                let stale = next
                    .user_state(facts.user_id)
                    .and_then(|user| user.uid_state(previous_app_id))
                    .map(|uid| {
                        uid.permission_names()
                            .filter(|name| !facts.previous_uid_survivor_requests.contains(*name))
                            .map(str::to_owned)
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default();
                for name in stale {
                    next.user_state_mut(facts.user_id)
                        .uid_state_mut(previous_app_id)
                        .remove_permission(&name);
                }
            }
        }
        changed_users.insert(facts.user_id);
    }
    Ok(())
}

fn reconcile_install_user_locked(
    next: &mut PermissionStore,
    request: &PermissionPackageInstallRequest,
    facts: &PermissionInstallUserFacts,
) -> Result<InstallUserResult, PermissionOwnerError> {
    let package = &request.package;
    let restore = RestoreUserFacts {
        user_id: facts.user_id,
        instant_app: facts.instant_app,
        permission_policy_initialized: facts.permission_policy_initialized,
        uid_requested_permissions: &facts.uid_requested_permissions,
        uid_implicit_permissions: &facts.uid_implicit_permissions,
        uid_target_sdk_version: facts.uid_target_sdk_version,
        package_implicit_permissions: None,
    };
    restore_user_permission_state_locked(next, package, &restore,
        !matches!(request.kind, PermissionInstallKind::NewInstall), false, true)
}

struct RestoreUserFacts<'a> {
    user_id: u32,
    instant_app: bool,
    permission_policy_initialized: bool,
    uid_requested_permissions: &'a BTreeSet<String>,
    uid_implicit_permissions: &'a BTreeSet<String>,
    uid_target_sdk_version: i32,
    package_implicit_permissions: Option<&'a BTreeSet<String>>,
}

fn restore_user_permission_state_locked(
    next: &mut PermissionStore,
    package: &PermissionPackageSnapshot,
    facts: &RestoreUserFacts<'_>,
    replace: bool,
    leanback: bool,
    prune_unused: bool,
) -> Result<InstallUserResult, PermissionOwnerError> {
    let before = next
        .user_state(facts.user_id)
        .and_then(|user| user.uid_state(package.app_id))
        .cloned()
        .unwrap_or_default();
    let fixed_before = next.user_state(facts.user_id).map_or(false, |user| {
        user.are_install_permissions_fixed(&package.package_name)
    });
    let mut original = before.clone();
    next.user_state_mut(facts.user_id).uid_state_mut(package.app_id);
    if replace {
        next.user_state_mut(facts.user_id)
            .set_install_permissions_fixed(&package.package_name, false);
        if package.shared_user_name.is_none() {
            next.user_state_mut(facts.user_id)
                .replace_uid_state(package.app_id, Default::default());
        }
    }

    if original.is_missing() {
        for name in facts.uid_requested_permissions {
            let Some(definition) = next.registry().permission(name).cloned() else {
                continue;
            };
            if definition.package_name() == "android"
                && definition.is_runtime()
                && !definition.is_removed()
            {
                if definition.is_hard_restricted() || definition.is_soft_restricted() {
                    next.update_permission_flags(
                        facts.user_id,
                        package.app_id,
                        name,
                        FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT,
                        FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT,
                    )
                    .map_err(state_error)?;
                }
                if facts.uid_target_sdk_version < ANDROID_M_API_LEVEL {
                    next.grant_permission(facts.user_id, package.app_id, name)
                        .map_err(state_error)?;
                    next.update_permission_flags(
                        facts.user_id,
                        package.app_id,
                        name,
                        FLAG_PERMISSION_REVIEW_REQUIRED | FLAG_PERMISSION_REVOKED_COMPAT,
                        FLAG_PERMISSION_REVIEW_REQUIRED | FLAG_PERMISSION_REVOKED_COMPAT,
                    )
                    .map_err(state_error)?;
                }
            }
        }
        next.user_state_mut(facts.user_id)
            .uid_state_mut(package.app_id)
            .set_missing(false);
        original.set_missing(false);
    }
    if !prune_unused {
        original = next.user_state(facts.user_id).and_then(|u| u.uid_state(package.app_id))
            .cloned().unwrap_or_default();
    }

    let mut install_changed = false;
    let mut runtime_revoked = false;
    for name in &package.requested_permissions {
        let Some(definition) = next.registry().permission(name).cloned() else {
            continue;
        };
        if facts.instant_app && !definition.is_instant() {
            continue;
        }
        let old = original
            .permission_state(name)
            .map(|state| (state.is_granted(), state.flags()))
            .unwrap_or((false, 0));
        let base =
            definition.protection_level() & crate::native_permission_state::state::PROTECTION_MASK_BASE;
        if base == PROTECTION_NORMAL || base == PROTECTION_SIGNATURE || base == PROTECTION_INTERNAL
        {
            let grant = if base == PROTECTION_NORMAL {
                old.0
                    || package.system_package
                    || !fixed_before
                    || is_compat_platform_permission(name, package.target_sdk_version)
            } else {
                let grant_facts = package.install_grant_facts.get(name).ok_or_else(|| {
                    PermissionOwnerError::External(format!(
                        "Package omitted install-grant facts for {name}"
                    ))
                })?;
                should_grant_install_permission(
                    definition.protection_level(),
                    package.target_sdk_version,
                    *grant_facts,
                    old.0,
                    &package.package_name,
                    name,
                )? || ((definition.is_development() || definition.is_role()) && old.0)
            };
            let changed = if grant {
                next.grant_permission(facts.user_id, package.app_id, name)
            } else {
                next.revoke_permission(facts.user_id, package.app_id, name)
            }
            .map_err(state_error)?;
            next.update_permission_flags(
                facts.user_id,
                package.app_id,
                name,
                MASK_PERMISSION_FLAGS_ALL,
                old.1,
            )
            .map_err(state_error)?;
            install_changed |= changed;
            continue;
        }
        if !definition.is_runtime()
            || definition.protection_level() & PROTECTION_FLAG_RUNTIME_ONLY != 0
                && package.target_sdk_version < ANDROID_M_API_LEVEL
        {
            continue;
        }
        let mut flags = old.1;
        let restriction_exempt = flags
            & (FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT
                | FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT
                | FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT)
            != 0;
        let restriction_applied = flags & FLAG_PERMISSION_APPLY_RESTRICTION != 0;
        let supports_runtime = package.target_sdk_version >= ANDROID_M_API_LEVEL;
        let mut grant = old.0;
        if supports_runtime {
            if facts.permission_policy_initialized
                && definition.is_hard_restricted()
                && !restriction_exempt
            {
                grant = false;
                flags |= FLAG_PERMISSION_APPLY_RESTRICTION;
            } else if facts.permission_policy_initialized
                && definition.is_soft_restricted()
                && !restriction_exempt
            {
                flags |= FLAG_PERMISSION_APPLY_RESTRICTION;
            }
            if name != POST_NOTIFICATIONS {
                flags &= !FLAG_PERMISSION_REVIEW_REQUIRED;
            }
            if flags & FLAG_PERMISSION_REVOKED_COMPAT != 0
                && !is_permission_split_from_non_runtime(next, name, package.target_sdk_version)
            {
                flags &= !FLAG_PERMISSION_REVOKED_COMPAT;
            }
        } else {
            grant = true;
            if original.permission_state(name).is_none()
                && definition.package_name() == "android"
                && !definition.is_removed()
            {
                flags |= FLAG_PERMISSION_REVIEW_REQUIRED | FLAG_PERMISSION_REVOKED_COMPAT;
            }
            if facts.permission_policy_initialized
                && (definition.is_hard_restricted() || definition.is_soft_restricted())
                && !restriction_exempt
            {
                flags |= FLAG_PERMISSION_APPLY_RESTRICTION;
            }
        }
        if facts.permission_policy_initialized
            && (!(definition.is_hard_restricted() || definition.is_soft_restricted())
                || restriction_exempt)
            && restriction_applied
        {
            flags &= !FLAG_PERMISSION_APPLY_RESTRICTION;
            if !supports_runtime {
                flags |= FLAG_PERMISSION_REVIEW_REQUIRED;
            }
        }
        if leanback && name == POST_NOTIFICATIONS && supports_runtime { grant = true; }
        if prune_unused {
            next.user_state_mut(facts.user_id).uid_state_mut(package.app_id)
                .put_permission(name, grant, flags);
        } else {
            if grant {
                next.grant_permission(facts.user_id, package.app_id, name).map_err(state_error)?;
            } else {
                next.revoke_permission(facts.user_id, package.app_id, name).map_err(state_error)?;
            }
            if flags != old.1 {
                next.update_permission_flags(facts.user_id, package.app_id, name,
                    MASK_PERMISSION_FLAGS_ALL, flags).map_err(state_error)?;
            }
        }
        runtime_revoked |= old.0 && !grant;
    }

    let stale = next
        .user_state(facts.user_id)
        .and_then(|user| user.uid_state(package.app_id))
        .map(|uid| {
            uid.permission_names()
                .filter(|name| !facts.uid_requested_permissions.contains(*name))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    for name in stale.into_iter().filter(|_| prune_unused) {
        runtime_revoked |= next
            .registry()
            .permission(&name)
            .map_or(false, |definition| {
                definition.is_runtime()
                    && next
                        .user_state(facts.user_id)
                        .and_then(|user| user.uid_state(package.app_id))
                        .and_then(|uid| uid.permission_state(&name))
                        .map_or(false, |state| state.is_granted())
            });
        next.user_state_mut(facts.user_id)
            .uid_state_mut(package.app_id)
            .remove_permission(&name);
    }
    reconcile_implicit_permissions(next, facts, package.app_id, &original)?;

    let should_fix_install_permissions = ((install_changed || replace) && !package.system_package)
        || package
            .install_grant_facts
            .values()
            .any(|facts| facts.updated_system_app);
    if should_fix_install_permissions {
        next.user_state_mut(facts.user_id)
            .set_install_permissions_fixed(&package.package_name, true);
    }
    let after = next
        .user_state(facts.user_id)
        .and_then(|user| user.uid_state(package.app_id))
        .cloned()
        .unwrap_or_default();
    let fixed_after = next.user_state(facts.user_id).map_or(false, |user| {
        user.are_install_permissions_fixed(&package.package_name)
    });
    let changed = before != after || fixed_before != fixed_after;
    Ok(InstallUserResult {
        changed,
        install_permission_changed: install_changed,
        runtime_revoked,
        runtime_granted: false,
    })
}

fn apply_installer_params_locked(
    next: &mut PermissionStore,
    request: &PermissionPackageInstallRequest,
    facts: &PermissionInstallUserFacts,
) -> Result<InstallUserResult, PermissionOwnerError> {
    let package = &request.package;
    let before = next
        .user_state(facts.user_id)
        .and_then(|user| user.uid_state(package.app_id))
        .cloned()
        .unwrap_or_default();
    for name in &package.requested_permissions {
        let Some(definition) = next.registry().permission(name).cloned() else {
            continue;
        };
        if (definition.is_hard_restricted() || definition.is_soft_restricted())
            && request
                .params
                .allowlisted_restricted_permissions
                .contains(name)
        {
            next.update_permission_flags(
                facts.user_id,
                package.app_id,
                name,
                FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT,
                FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT,
            )
            .map_err(state_error)?;
        }
    }
    // Restricted exemptions affect grantability, so mechanically re-run this user's restore.
    let mut restored = reconcile_install_user_locked(next, request, facts)?;
    for name in &package.requested_permissions {
        let state = request
            .params
            .permission_states
            .get(name)
            .copied()
            .unwrap_or(PermissionInstallerState::Default);
        if state == PermissionInstallerState::Default {
            continue;
        }
        let Some(definition) = next.registry().permission(name).cloned() else {
            continue;
        };
        let flags = next.permission_state(facts.user_id, package.app_id, name).1;
        let immutable = flags & (FLAG_PERMISSION_SYSTEM_FIXED | FLAG_PERMISSION_POLICY_FIXED) != 0;
        let supports_runtime = package.target_sdk_version >= ANDROID_M_API_LEVEL;
        if state == PermissionInstallerState::Granted
            && (definition.is_runtime() || definition.is_development())
            && (!facts.instant_app || definition.is_instant())
            && (supports_runtime
                || definition.protection_level() & PROTECTION_FLAG_RUNTIME_ONLY == 0)
        {
            if supports_runtime && !immutable {
                restored.runtime_granted |= next
                    .grant_permission(facts.user_id, package.app_id, name)
                    .map_err(state_error)?;
            } else if !supports_runtime {
                next.update_permission_flags(
                    facts.user_id,
                    package.app_id,
                    name,
                    FLAG_PERMISSION_REVIEW_REQUIRED | FLAG_PERMISSION_REVOKED_COMPAT,
                    0,
                )
                .map_err(state_error)?;
            }
        }
    }
    let after = next
        .user_state(facts.user_id)
        .and_then(|user| user.uid_state(package.app_id))
        .cloned()
        .unwrap_or_default();
    restored.changed |= before != after;
    Ok(restored)
}

fn reconcile_implicit_permissions(
    next: &mut PermissionStore,
    facts: &RestoreUserFacts<'_>,
    app_id: u32,
    original: &crate::native_permission_state::state::UidPermissionState,
) -> Result<(), PermissionOwnerError> {
    let current_names = next
        .user_state(facts.user_id)
        .and_then(|user| user.uid_state(app_id))
        .map(|uid| if facts.package_implicit_permissions.is_some() {
            uid.granted_permissions_in_order().map(str::to_owned).collect::<Vec<_>>()
        } else { uid.permission_names().map(str::to_owned).collect::<Vec<_>>() })
        .unwrap_or_default();
    for name in current_names {
        if facts.uid_implicit_permissions.contains(&name) {
            continue;
        }
        if facts.package_implicit_permissions.is_some() {
            if !next.registry().permission(&name).map_or(false, PermissionDefinition::is_runtime) {
                continue;
            }
            let (_, flags) = next.permission_state(facts.user_id, app_id, &name);
            if flags & FLAG_PERMISSION_REVOKE_WHEN_REQUESTED == 0 { continue; }
            let background = next.permission_state(facts.user_id, app_id,
                "android.permission.ACCESS_BACKGROUND_LOCATION");
            let preserve = matches!(name.as_str(), "android.permission.BLUETOOTH_ADVERTISE"
                | "android.permission.BLUETOOTH_CONNECT" | "android.permission.BLUETOOTH_SCAN")
                && background.0 && background.1
                    & (FLAG_PERMISSION_REVOKE_WHEN_REQUESTED | FLAG_PERMISSION_REVOKED_COMPAT) == 0;
            let mut clear = FLAG_PERMISSION_REVOKE_WHEN_REQUESTED;
            if facts.uid_target_sdk_version >= ANDROID_M_API_LEVEL && !preserve
                && flags & (FLAG_PERMISSION_SYSTEM_FIXED | FLAG_PERMISSION_POLICY_FIXED
                    | FLAG_PERMISSION_GRANTED_BY_DEFAULT) == 0 {
                next.revoke_permission(facts.user_id, app_id, &name).map_err(state_error)?;
                clear |= FLAG_PERMISSION_USER_SET | FLAG_PERMISSION_USER_FIXED;
            }
            next.update_permission_flags(facts.user_id, app_id, &name, clear, 0).map_err(state_error)?;
            continue;
        }
        let (_, flags) = next.permission_state(facts.user_id, app_id, &name);
        if flags & FLAG_PERMISSION_REVOKE_WHEN_REQUESTED != 0 {
            if facts.uid_target_sdk_version >= ANDROID_M_API_LEVEL
                && flags
                    & (FLAG_PERMISSION_SYSTEM_FIXED
                        | FLAG_PERMISSION_POLICY_FIXED
                        | FLAG_PERMISSION_USER_FIXED)
                    == 0
            {
                next.revoke_permission(facts.user_id, app_id, &name).map_err(state_error)?;
            }
            next.update_permission_flags(
                facts.user_id,
                app_id,
                &name,
                FLAG_PERMISSION_REVOKE_WHEN_REQUESTED
                    | FLAG_PERMISSION_USER_SET
                    | FLAG_PERMISSION_USER_FIXED,
                0,
            )
            .map_err(state_error)?;
        }
    }
    let mut split_sources = BTreeMap::<String, BTreeSet<String>>::new();
    for split in next.split_permissions() {
        for name in split.new_permissions() {
            split_sources
                .entry(name.clone())
                .or_default()
                .insert(split.split_permission().to_owned());
        }
    }
    for (name, sources) in split_sources {
        if !facts.package_implicit_permissions.unwrap_or(facts.uid_implicit_permissions).contains(&name)
            || original.permission_state(&name).is_some()
        {
            continue;
        }
        let definition = next.registry().permission(&name).cloned().ok_or_else(|| {
            PermissionOwnerError::External(format!(
                "split permission {name} has no installed definition"
            ))
        })?;
        if !definition.is_runtime() {
            continue;
        }
        let live;
        let source_state = if facts.package_implicit_permissions.is_some() {
            live = next.user_state(facts.user_id).and_then(|u| u.uid_state(app_id))
                .cloned().unwrap_or_default();
            &live
        } else { original };
        let source_states = sources.iter().filter_map(|source| source_state.permission_state(source))
            .collect::<Vec<_>>();
        if facts.package_implicit_permissions.is_some()
            && name != ACTIVITY_RECOGNITION && name != READ_MEDIA_AUDIO
            && name != READ_MEDIA_IMAGES && name != READ_MEDIA_VIDEO {
            next.update_permission_flags(facts.user_id, app_id, &name,
                FLAG_PERMISSION_REVOKE_WHEN_REQUESTED, FLAG_PERMISSION_REVOKE_WHEN_REQUESTED)
                .map_err(state_error)?;
        }
        let inherits_from_install = if facts.package_implicit_permissions.is_some() && !source_states.is_empty() {
            false
        } else { sources.iter().try_fold(false, |found, source| {
            let definition = next.registry().permission(source).ok_or_else(|| {
                PermissionOwnerError::External(format!(
                    "split source permission {source} has no installed definition"
                ))
            })?;
            Ok::<_, PermissionOwnerError>(found || !definition.is_runtime())
        })? };
        if source_states.is_empty() && !inherits_from_install {
            continue;
        }
        let granted = source_states.iter().any(|state| state.is_granted());
        let mut inherited_flags = source_states
            .iter()
            .filter(|state| !granted || state.is_granted())
            .fold(0, |flags, state| flags | state.flags());
        if name != ACTIVITY_RECOGNITION
            && name != READ_MEDIA_AUDIO
            && name != READ_MEDIA_IMAGES
            && name != READ_MEDIA_VIDEO
        {
            inherited_flags |= FLAG_PERMISSION_REVOKE_WHEN_REQUESTED;
        }
        next.user_state_mut(facts.user_id)
            .uid_state_mut(app_id)
            .put_permission(&name, granted, inherited_flags);
    }
    Ok(())
}

fn revoke_changed_definitions_locked(
    old_registry: &crate::native_permission_state::state::PermissionRegistry,
    next: &mut PermissionStore,
    changed_users: &mut BTreeSet<u32>,
    revoked: &mut BTreeSet<u32>,
) {
    let changed = next
        .registry()
        .permissions()
        .filter_map(|new| {
            let old = old_registry.permission(new.name())?;
            let group_changed =
                new.is_runtime() && new.group().is_some() && new.group() != old.group();
            let hardened = (new.is_runtime()
                || new.protection_level() & crate::native_permission_state::state::PROTECTION_MASK_BASE
                    == PROTECTION_INTERNAL)
                && new.protection_level() != old.protection_level();
            (group_changed || hardened).then(|| new.name().to_owned())
        })
        .collect::<Vec<_>>();
    for name in changed {
        let affected = next.remove_permission_from_all_users_with_state(&name);
        for state in affected {
            let revoke = state.granted
                && state.app_id >= FIRST_APPLICATION_UID
                && state.flags
                    & (FLAG_PERMISSION_SYSTEM_FIXED
                        | FLAG_PERMISSION_POLICY_FIXED
                        | FLAG_PERMISSION_GRANTED_BY_DEFAULT
                        | FLAG_PERMISSION_GRANTED_BY_ROLE)
                    == 0;
            next.user_state_mut(state.user_id)
                .uid_state_mut(state.app_id)
                .put_permission(&name, state.granted && !revoke, state.flags);
            if revoke {
                changed_users.insert(state.user_id);
                if let Ok(uid) = compose_uid(state.user_id, state.app_id) {
                    revoked.insert(uid);
                }
            }
        }
    }
}

fn apply_post_update_revocations_locked(
    next: &mut PermissionStore,
    request: &PermissionPackageInstallRequest,
    changed_users: &mut BTreeSet<u32>,
    revoked: &mut BTreeSet<u32>,
) -> Result<(), PermissionOwnerError> {
    let Some(previous) = request.previous_package.as_ref() else {
        return Ok(());
    };
    let old_legacy = request
        .previous_request_legacy_external_storage
        .ok_or_else(|| {
            PermissionOwnerError::InvalidArgument(
                "replace omitted previous requestLegacyExternalStorage".to_owned(),
            )
        })?;
    let downgraded_storage = previous.target_sdk_version >= ANDROID_Q_API_LEVEL
        && request.package.target_sdk_version < ANDROID_Q_API_LEVEL;
    let upgraded_storage = previous.target_sdk_version < ANDROID_Q_API_LEVEL
        && request.package.target_sdk_version >= ANDROID_Q_API_LEVEL;
    let newly_legacy = !upgraded_storage && !old_legacy && request.request_legacy_external_storage;
    let saw_upgraded = previous.target_sdk_version < ANDROID_M_API_LEVEL
        && request.package.target_sdk_version >= ANDROID_M_API_LEVEL
        && request.package.requests_permission(SYSTEM_ALERT_WINDOW);
    let saw_should_remain = if saw_upgraded {
        let definition = next
            .registry()
            .permission(SYSTEM_ALERT_WINDOW)
            .cloned()
            .ok_or_else(|| {
                PermissionOwnerError::External(
                    "SYSTEM_ALERT_WINDOW request has no installed definition".to_owned(),
                )
            })?;
        let grant_facts = request
            .package
            .install_grant_facts
            .get(SYSTEM_ALERT_WINDOW)
            .ok_or_else(|| {
                PermissionOwnerError::External(
                    "Package omitted SYSTEM_ALERT_WINDOW install-grant facts".to_owned(),
                )
            })?;
        should_grant_install_permission(
            definition.protection_level(),
            request.package.target_sdk_version,
            *grant_facts,
            false,
            &request.package.package_name,
            SYSTEM_ALERT_WINDOW,
        )?
    } else {
        true
    };
    for facts in &request.users {
        let mut did_revoke = false;
        if downgraded_storage || newly_legacy {
            for name in &request.package.requested_permissions {
                if is_storage_or_media_permission(name) {
                    did_revoke |= next
                        .revoke_permission(facts.user_id, request.package.app_id, name)
                        .unwrap_or(false);
                }
            }
        }
        if saw_upgraded && !saw_should_remain {
            did_revoke |= next
                .revoke_permission(facts.user_id, request.package.app_id, SYSTEM_ALERT_WINDOW)
                .map_err(state_error)?;
        }
        if did_revoke {
            changed_users.insert(facts.user_id);
            revoked.insert(compose_uid(facts.user_id, request.package.app_id)?);
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn merge_permission_state(
    store: &PermissionStore,
    target_sdk: i32,
    name: &str,
    source_granted: bool,
    source_flags: u32,
    destination_granted: bool,
    destination_flags: u32,
) -> (bool, u32) {
    let user_mask = FLAG_PERMISSION_USER_SET
        | FLAG_PERMISSION_USER_FIXED
        | FLAG_PERMISSION_SELECTED_LOCATION_ACCURACY;
    let default_mask = FLAG_PERMISSION_GRANTED_BY_DEFAULT | FLAG_PERMISSION_GRANTED_BY_ROLE;
    let fixed_mask = FLAG_PERMISSION_SYSTEM_FIXED | FLAG_PERMISSION_POLICY_FIXED;
    let priority_mask = default_mask | fixed_mask;
    let source_effective = effectively_granted(source_granted, source_flags);
    let destination_effective = effectively_granted(destination_granted, destination_flags);
    let combined = source_flags | destination_flags;
    let mut flags = destination_flags & user_mask;
    flags |= combined
        & (FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT
            | FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT
            | FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT);
    if flags
        & (FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT
            | FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT
            | FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT)
        == 0
    {
        flags |= FLAG_PERMISSION_APPLY_RESTRICTION;
    }
    flags |= combined & priority_mask;
    if combined & priority_mask == 0 {
        flags |= combined & FLAG_PERMISSION_REVOKE_WHEN_REQUESTED;
    }
    if flags & fixed_mask == 0 {
        if flags & (default_mask | user_mask) == 0 && name == POST_NOTIFICATIONS {
            flags |= combined & FLAG_PERMISSION_REVIEW_REQUIRED;
        } else if flags & priority_mask == 0 {
            flags |= destination_flags & FLAG_PERMISSION_REVIEW_REQUIRED;
        }
    }
    let effective = if flags & FLAG_PERMISSION_SYSTEM_FIXED != 0 {
        true
    } else if destination_flags & FLAG_PERMISSION_POLICY_FIXED != 0 {
        destination_effective
    } else if source_flags & FLAG_PERMISSION_POLICY_FIXED != 0 {
        if destination_effective != source_effective {
            flags &= !FLAG_PERMISSION_POLICY_FIXED;
        }
        destination_effective || source_effective
    } else if destination_flags & (default_mask | FLAG_PERMISSION_REVOKE_WHEN_REQUESTED) != 0 {
        destination_effective
    } else if source_flags & (default_mask | FLAG_PERMISSION_REVOKE_WHEN_REQUESTED) != 0 {
        if destination_effective {
            flags &= !FLAG_PERMISSION_REVOKE_WHEN_REQUESTED;
        }
        destination_effective || source_effective
    } else {
        destination_effective
    };
    if effective {
        flags &= !FLAG_PERMISSION_REVIEW_REQUIRED;
    } else {
        flags |= combined & FLAG_PERMISSION_AUTO_REVOKED;
        flags &= !FLAG_PERMISSION_REVOKE_WHEN_REQUESTED;
    }
    if effective != destination_effective {
        flags &= !user_mask;
    }
    if !effective && is_permission_split_from_non_runtime(store, name, target_sdk) {
        (true, flags | FLAG_PERMISSION_REVOKED_COMPAT)
    } else {
        (effective, flags)
    }
}

fn effectively_granted(granted: bool, flags: u32) -> bool {
    if flags & FLAG_PERMISSION_SYSTEM_FIXED != 0 {
        true
    } else if flags & FLAG_PERMISSION_POLICY_FIXED != 0 {
        granted && flags & FLAG_PERMISSION_REVOKED_COMPAT == 0
    } else if flags
        & (FLAG_PERMISSION_REVIEW_REQUIRED
            | FLAG_PERMISSION_REVOKED_COMPAT
            | FLAG_PERMISSION_ONE_TIME)
        != 0
    {
        false
    } else {
        granted
    }
}

fn is_permission_split_from_non_runtime(
    store: &PermissionStore,
    permission_name: &str,
    target_sdk: i32,
) -> bool {
    store.split_permissions().iter().any(|split| {
        target_sdk < split.target_sdk()
            && split
                .new_permissions()
                .iter()
                .any(|name| name == permission_name)
            && store
                .registry()
                .permission(split.split_permission())
                .map_or(false, |source| !source.is_runtime())
    })
}

fn is_compat_platform_permission(name: &str, target_sdk: i32) -> bool {
    match name {
        POST_NOTIFICATIONS => target_sdk < 33,
        WRITE_EXTERNAL_STORAGE | "android.permission.READ_PHONE_STATE" => target_sdk < 4,
        _ => false,
    }
}

fn is_storage_or_media_permission(name: &str) -> bool {
    matches!(
        name,
        READ_EXTERNAL_STORAGE
            | WRITE_EXTERNAL_STORAGE
            | READ_MEDIA_AUDIO
            | READ_MEDIA_IMAGES
            | READ_MEDIA_VIDEO
    )
}

fn expand_uninstall_users(
    owner: &PermissionManagerOwner,
    raw_user_id: i32,
) -> Result<Vec<u32>, PermissionOwnerError> {
    if raw_user_id == -1 {
        return owner
            .users
            .user_ids_including_pre_created()
            .map_err(external);
    }
    let user_id = u32::try_from(raw_user_id).map_err(|_| {
        PermissionOwnerError::InvalidArgument(format!(
            "invalid Package uninstall user {raw_user_id}"
        ))
    })?;
    if !owner.users.user_exists(user_id).map_err(external)? {
        return Err(PermissionOwnerError::InvalidArgument(format!(
            "Unknown user {user_id}"
        )));
    }
    Ok(vec![user_id])
}

fn validate_package_uninstall_pre(
    owner: &PermissionManagerOwner,
    request: &PermissionPackageUninstallPreRequest,
) -> Result<(), PermissionOwnerError> {
    request.removed_package.validate()?;
    let _ = expand_uninstall_users(owner, request.user_id)?;
    let mut affected = BTreeSet::new();
    for user_id in &request.affected_user_ids {
        if !affected.insert(*user_id) || !owner.users.user_exists(*user_id).map_err(external)? {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "invalid or duplicate affected uninstall user {user_id}"
            )));
        }
    }
    if request.user_id >= 0
        && request.affected_user_ids != [u32::try_from(request.user_id).unwrap_or_default()]
    {
        return Err(PermissionOwnerError::InvalidArgument(
            "single-user Permission uninstall coverage disagrees with raw user".to_owned(),
        ));
    }
    validate_uninstall_survivors(&request.removed_package, &request.shared_uid_survivors)
}

fn validate_package_uninstall_post(
    owner: &PermissionManagerOwner,
    pre: &PermissionPackageUninstallPreRequest,
    post: &PermissionPackageUninstallPostRequest,
) -> Result<(), PermissionOwnerError> {
    if post.package_name != pre.removed_package.package_name
        || post.app_id != pre.removed_package.app_id
        || post.user_id != pre.user_id
        || post.affected_user_ids != pre.affected_user_ids
    {
        return Err(PermissionOwnerError::InvalidArgument(
            "post-removal Package facts do not match Permission uninstall receipt".to_owned(),
        ));
    }
    let _ = expand_uninstall_users(owner, post.user_id)?;
    if let Some(active) = &post.active_package_after_removal {
        active.validate()?;
        if active.package_name != post.package_name || active.app_id != post.app_id {
            return Err(PermissionOwnerError::InvalidArgument(
                "post-removal active package identity changed".to_owned(),
            ));
        }
    }
    validate_uninstall_survivors(&pre.removed_package, &post.shared_uid_survivors)?;
    let pre_survivors = pre
        .shared_uid_survivors
        .iter()
        .map(|package| {
            (
                package.package_name.as_str(),
                package.app_id,
                package.shared_user_name.as_deref(),
                package.requested_permissions.as_slice(),
            )
        })
        .collect::<Vec<_>>();
    let post_survivors = post
        .shared_uid_survivors
        .iter()
        .map(|package| {
            (
                package.package_name.as_str(),
                package.app_id,
                package.shared_user_name.as_deref(),
                package.requested_permissions.as_slice(),
            )
        })
        .collect::<Vec<_>>();
    if pre_survivors != post_survivors {
        return Err(PermissionOwnerError::InvalidArgument(
            "shared-UID survivors changed across Package uninstall commit".to_owned(),
        ));
    }
    Ok(())
}

fn validate_uninstall_survivors(
    removed: &PermissionPackageSnapshot,
    survivors: &[PermissionPackageSnapshot],
) -> Result<(), PermissionOwnerError> {
    let mut names = BTreeSet::new();
    for survivor in survivors {
        survivor.validate()?;
        if survivor.package_name == removed.package_name
            || survivor.app_id != removed.app_id
            || survivor.shared_user_name != removed.shared_user_name
            || !names.insert(&survivor.package_name)
        {
            return Err(PermissionOwnerError::InvalidArgument(format!(
                "invalid shared-UID uninstall survivor {:?}",
                survivor.package_name
            )));
        }
    }
    if !survivors.is_empty() && removed.shared_user_name.is_none() {
        return Err(PermissionOwnerError::InvalidArgument(
            "non-shared package supplied shared-UID survivors".to_owned(),
        ));
    }
    Ok(())
}

fn remove_package_registry_entries(
    registry: &mut crate::native_permission_state::state::PermissionRegistry,
    package_name: &str,
) {
    let permissions = registry
        .permissions()
        .filter(|permission| permission.package_name() == package_name)
        .map(|permission| permission.name().to_owned())
        .collect::<Vec<_>>();
    let groups = registry
        .permission_groups()
        .filter(|group| group.package_name() == package_name)
        .map(|group| group.name().to_owned())
        .collect::<Vec<_>>();
    let trees = registry
        .permission_trees()
        .filter(|tree| tree.package_name() == package_name)
        .map(|tree| tree.name().to_owned())
        .collect::<Vec<_>>();
    for permission in permissions {
        registry.remove_permission(&permission);
    }
    for group in groups {
        registry.remove_permission_group(&group);
    }
    for tree in trees {
        registry.remove_permission_tree(&tree);
    }
    registry.remove_app_op_package_from_all(package_name);
}

fn allowlist_to_permission_mask(flags: u32) -> Result<u32, PermissionOwnerError> {
    if flags == 0 || flags & !FLAG_PERMISSION_WHITELIST_ALL != 0 {
        return Err(PermissionOwnerError::InvalidArgument(format!(
            "invalid restricted-permission allowlist flags {flags:#x}"
        )));
    }
    let mut mask = 0;
    if flags & FLAG_PERMISSION_WHITELIST_INSTALLER != 0 {
        mask |= FLAG_PERMISSION_RESTRICTION_INSTALLER_EXEMPT;
    }
    if flags & FLAG_PERMISSION_WHITELIST_SYSTEM != 0 {
        mask |= FLAG_PERMISSION_RESTRICTION_SYSTEM_EXEMPT;
    }
    if flags & FLAG_PERMISSION_WHITELIST_UPGRADE != 0 {
        mask |= FLAG_PERMISSION_RESTRICTION_UPGRADE_EXEMPT;
    }
    Ok(mask)
}

fn should_grant_install_permission(
    protection_level: u32,
    target_sdk_version: i32,
    facts: PermissionInstallGrantFacts,
    permission_was_previously_granted: bool,
    package_name: &str,
    permission_name: &str,
) -> Result<bool, PermissionOwnerError> {
    let base = protection_level & crate::native_permission_state::state::PROTECTION_MASK_BASE;
    if base != PROTECTION_SIGNATURE && base != PROTECTION_INTERNAL {
        return Ok(false);
    }
    let privileged_allowlist_allows =
        protection_level & PROTECTION_FLAG_PRIVILEGED == 0 || facts.privileged_allowlisted;
    if base == PROTECTION_SIGNATURE
        && facts.signature_or_capability_match
        && privileged_allowlist_allows
    {
        return Ok(true);
    }
    let privileged_package_eligible = if facts.updated_system_app {
        facts.disabled_system_privileged
            && (facts.disabled_system_requested_permission || permission_was_previously_granted)
    } else {
        facts.preinstalled && facts.privileged
    };
    let privileged = protection_level & PROTECTION_FLAG_PRIVILEGED != 0
        && privileged_package_eligible
        && privileged_allowlist_allows
        // Vendor privileged apps may receive only permissions explicitly carrying
        // `vendorPrivileged`; the flag does not restrict grants to vendor apps.
        && (!facts.vendor || protection_level & PROTECTION_FLAG_VENDOR_PRIVILEGED != 0);
    if privileged {
        return Ok(true);
    }
    if protection_level & PROTECTION_FLAG_OEM != 0
        && facts.preinstalled
        && if facts.updated_system_app {
            facts.disabled_system_oem
        } else {
            facts.oem
        }
    {
        let oem_state = if facts.updated_system_app {
            facts.disabled_system_oem_allowlist_state
        } else {
            facts.oem_allowlist_state
        }
        .ok_or_else(|| {
            PermissionOwnerError::External(format!(
                "OEM permission {permission_name:?} requested by system package {package_name:?} must be explicitly declared granted or denied"
            ))
        })?;
        if oem_state
            && (!facts.updated_system_app
                || facts.disabled_system_requested_permission
                || permission_was_previously_granted)
        {
            return Ok(true);
        }
    }
    if protection_level & PROTECTION_FLAG_PRE23 != 0 && target_sdk_version < 23
        || protection_level & PROTECTION_FLAG_INSTALLER != 0 && facts.installer
        || protection_level & PROTECTION_FLAG_VERIFIER != 0 && facts.verifier
        || protection_level & PROTECTION_FLAG_PREINSTALLED != 0 && facts.preinstalled
        || protection_level & PROTECTION_FLAG_SETUP != 0 && facts.setup_wizard
        || protection_level & PROTECTION_FLAG_SYSTEM_TEXT_CLASSIFIER != 0
            && facts.system_text_classifier
        || protection_level & PROTECTION_FLAG_CONFIGURATOR != 0 && facts.configurator
        || protection_level & PROTECTION_FLAG_INCIDENT_REPORT_APPROVER != 0
            && facts.incident_report_approver
        || protection_level & PROTECTION_FLAG_APP_PREDICTOR != 0 && facts.app_predictor
        || protection_level & PROTECTION_FLAG_MODULE != 0 && facts.module
        || protection_level & PROTECTION_FLAG_COMPANION != 0 && facts.companion
        || protection_level & PROTECTION_FLAG_RETAIL_DEMO != 0 && facts.retail_demo
        || protection_level & PROTECTION_FLAG_RECENTS != 0 && facts.recents
        || protection_level & PROTECTION_FLAG_KNOWN_SIGNER != 0 && facts.known_signer_match
    {
        return Ok(true);
    }
    Ok(false)
}

fn fix_protection_level(mut protection_level: u32) -> u32 {
    // API-34 `PermissionInfo.fixProtectionLevel`: legacy signatureOrSystem becomes
    // signature|privileged, and vendorPrivileged is meaningless without privileged.
    if protection_level & crate::native_permission_state::state::PROTECTION_MASK_BASE == 3 {
        protection_level = (protection_level
            & !crate::native_permission_state::state::PROTECTION_MASK_BASE)
            | PROTECTION_SIGNATURE
            | PROTECTION_FLAG_PRIVILEGED;
    }
    if protection_level & PROTECTION_FLAG_VENDOR_PRIVILEGED != 0
        && protection_level & PROTECTION_FLAG_PRIVILEGED == 0
    {
        protection_level &= !PROTECTION_FLAG_VENDOR_PRIVILEGED;
    }
    protection_level
}

fn permission_footprint(permission: &PermissionDefinition) -> usize {
    utf16_len(permission.name()) * 2
        + permission.non_localized_label().map_or(0, utf16_len)
        + permission.non_localized_description().map_or(0, utf16_len)
}

fn utf16_len(value: &str) -> usize {
    value.encode_utf16().count()
}

fn compose_uid(user_id: u32, app_id: u32) -> Result<u32, PermissionOwnerError> {
    user_id
        .checked_mul(PER_USER_RANGE)
        .and_then(|base| base.checked_add(app_id))
        .ok_or_else(|| PermissionOwnerError::InvalidArgument("Android UID overflow".to_owned()))
}

fn signed_user_id(user_id: u32) -> Result<i32, PermissionOwnerError> {
    i32::try_from(user_id).map_err(|_| {
        PermissionOwnerError::InvalidArgument(format!(
            "Android user ID {user_id} exceeds the signed Binder range"
        ))
    })
}

fn external(message: String) -> PermissionOwnerError {
    PermissionOwnerError::External(message)
}

fn poisoned(operation: &str) -> PermissionOwnerError {
    PermissionOwnerError::External(format!("{operation} lock poisoned"))
}

fn state_error(error: StateError) -> PermissionOwnerError {
    match error {
        StateError::InvalidAppId(_)
        | StateError::UnknownPermission(_)
        | StateError::InvalidPermissionFlags { .. }
        | StateError::SharedUserAppIdMismatch { .. } => {
            PermissionOwnerError::InvalidArgument(error.to_string())
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PermissionOwnerError {
    InvalidArgument(String),
    UnknownPackage(String),
    Security(String),
    External(String),
    /// Original shared Handler/callback failure, not a new class inferred from its text.
    Callback(native_framework::native_handler_runtime::CallbackFailure),
}

impl fmt::Display for PermissionOwnerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidArgument(message) | Self::Security(message) | Self::External(message) => {
                formatter.write_str(message)
            }
            Self::UnknownPackage(package_name) => {
                write!(formatter, "Unknown package {package_name:?}")
            }
            Self::Callback(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for PermissionOwnerError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Callback(error) => Some(error), _ => None }
    }
}

impl PermissionOwnerError {
    /// Preserve an actual callback's print/readout and lease instead of boxing it as opaque text.
    pub fn into_callback_failure(self) -> native_framework::native_handler_runtime::CallbackFailure {
        match self {
            Self::Callback(error) => error,
            error => native_framework::native_handler_runtime::CallbackFailure::new(error),
        }
    }
}

/// Helper used by a Package host to translate a manifest permission without importing owner
/// internals. Package still parses the manifest; Permission owns the reconciled definition.
#[allow(clippy::too_many_arguments)]
pub fn manifest_permission(
    name: impl Into<String>,
    package_name: impl Into<String>,
    protection_level: u32,
    flags: u32,
    group: Option<String>,
    background_permission: Option<String>,
    uid: u32,
) -> PermissionDefinition {
    PermissionDefinition::new(
        name,
        package_name,
        PermissionType::Manifest,
        protection_level,
        flags,
        uid,
    )
    .with_group(group)
    .with_background_permission(background_permission)
}
