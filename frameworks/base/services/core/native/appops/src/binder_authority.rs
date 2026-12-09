// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder-entry policy for the Native AppOps owner.
//!
//! This is the mechanical boundary between transport identity and the already package-verified
//! mode/operation state machines. It intentionally owns no thread and no package/permission
//! state: the Native host injects those owner facts. A transport captures Binder UID/PID and
//! attribution-token trust once, then calls this authority synchronously on the Binder thread.

use super::{
    AppOpsActiveWatcherCallback, AppOpsActiveWatcherRegistration, AppOpsAsyncNotedCallback,
    AppOpsAsyncNotedOp, AppOpsAsyncNotedOps, AppOpsAudioRestrictions, AppOpsFinishRequest,
    AppOpsHistoricalRegistryAuthority, AppOpsModeOwner, AppOpsModeWatcherCallback,
    AppOpsModeWatcherRegistration, AppOpsModeWatchers, AppOpsNotedWatcherCallback,
    AppOpsNotedWatcherRegistration, AppOpsOperationError, AppOpsOperationOwner,
    AppOpsOperationResult, AppOpsOperationWatcherError, AppOpsOperationWatchers, AppOpsOwnerError,
    AppOpsPackageOpsSnapshot, AppOpsPackageTags, AppOpsPendingWrites, AppOpsProxyInfo,
    AppOpsProxyStartRequest, AppOpsResetEnvironment, AppOpsResetRequest, AppOpsResetResult,
    AppOpsRestrictionAuthority, AppOpsRestrictionBypass, AppOpsRuntimeAccessMessage,
    AppOpsRuntimeSampling, AppOpsSamplingConfig, AppOpsShutdownFlushError, AppOpsStartRequest,
    AppOpsStartedWatcherCallback, AppOpsStartedWatcherRegistration, AppOpsUidStateTracker,
    AppOpsVerifiedCheck, AppOpsVerifiedNote, AppOpsVerifiedProxyParty, ClearedCallingIdentity,
    OP_FLAG_SELF, OP_FLAG_TRUSTED_PROXIED, OP_FLAG_TRUSTED_PROXY, OP_FLAG_UNTRUSTED_PROXIED,
    OP_FLAG_UNTRUSTED_PROXY,
};
use crate::native_appops_state::{
    AppOpsHistoricalOps, AppOpsStateError, MODE_ALLOWED, MODE_DEFAULT, MODE_ERRORED, MODE_IGNORED,
    PER_USER_RANGE,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

const ROOT_UID: u32 = 0;
const SYSTEM_UID: u32 = 1_000;
const SHELL_UID: u32 = 2_000;
const MEDIA_UID: u32 = 1_013;
const AUDIOSERVER_UID: u32 = 1_041;
const CAMERASERVER_UID: u32 = 1_047;
const FIRST_SDK_SANDBOX_APP_ID: u32 = 20_000;
const LAST_SDK_SANDBOX_APP_ID: u32 = 29_999;
const USER_ALL: i32 = -1;

const OP_CAMERA: u32 = 26;
const OP_RECORD_AUDIO: u32 = 27;
const OP_INTERACT_ACROSS_PROFILES: u32 = 93;
const OP_RECORD_AUDIO_HOTWORD: u32 = 102;
const OP_RECEIVE_AMBIENT_TRIGGER_AUDIO: u32 = 120;
const OP_CAMERA_SANDBOXED: u32 = 134;
const OP_RECORD_AUDIO_SANDBOXED: u32 = 135;

fn lock_authority<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn null_package_manager() -> AppOpsBinderError {
    AppOpsBinderError::Thrown(Arc::new(binder::Status::new_exception_str(
        binder::ExceptionCode::NULL_POINTER, Some("Context PackageManager is null"))))
}

/// Android permission gates enforced by the AppOps Binder entry.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum AppOpsBinderPermission {
    /// `android.permission.UPDATE_APP_OPS_STATS`.
    UpdateAppOpsStats,
    /// `android.permission.MANAGE_APPOPS`.
    ManageAppOps,
    /// `android.permission.MANAGE_APP_OPS_MODES`.
    ManageAppOpsModes,
    /// `android.permission.GET_APP_OPS_STATS`.
    GetAppOpsStats,
    /// `android.permission.GET_HISTORICAL_APP_OPS_STATS`.
    GetHistoricalAppOpsStats,
    /// `android.permission.WATCH_APPOPS`.
    WatchAppOps,
    /// `android.permission.MANAGE_APP_OPS_RESTRICTIONS`.
    ManageAppOpsRestrictions,
    /// `android.permission.INTERACT_ACROSS_USERS_FULL`.
    InteractAcrossUsersFull,
    /// `android.permission.INTERACT_ACROSS_USERS`.
    InteractAcrossUsers,
}

/// Exact Binder exception category produced by AMS `handleIncomingUser`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsIncomingUserError {
    /// Cross-user permission or shell-restriction denial.
    Security(String),
    /// Unsupported special-user argument.
    IllegalArgument(String),
    /// AMS/User/Permission owner state was unavailable.
    Unavailable(String),
}

impl fmt::Display for AppOpsIncomingUserError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Security(message)
            | Self::IllegalArgument(message)
            | Self::Unavailable(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for AppOpsIncomingUserError {}

/// Cross-owner effects used only by AppOps management calls.
///
/// Package, Permission, Role, DevicePolicy, Storage and ActivityManager retain their authority;
/// the final system-server host injects one process-local projection implementing these calls.
pub trait AppOpsManagementEnvironment: AppOpsResetEnvironment {
    /// Verifies that every late process-local owner projection is attached before a mutation
    /// whose first cross-owner callback occurs after AppOps state publication.
    fn ensure_ready(&self) -> Result<(), String>;

    /// API-34 `PermissionManagerServiceInternal.getAppOpPermissionPackages` used exclusively by
    /// `AppOpsCheckingServiceImpl`'s legacy XML upgrade.  The default is intentionally an
    /// explicit failure rather than an empty package list: a partially attached Native host must
    /// not silently skip an authority migration.
    fn checking_upgrade_app_op_permission_packages(
        &self,
        permission_name: &str,
    ) -> Result<Vec<String>, String> {
        Err(format!(
            "AppOps checking-state upgrade has no Permission package projection for {permission_name:?}"
        ))
    }

    /// API-34 `UserManagerInternal.getUserIds` snapshot used by each checking-service upgrade
    /// pass.  This is deliberately separate from AppOps' `USER_ALL` expansion, which has
    /// different User owner filtering semantics.
    fn checking_upgrade_user_ids(&self) -> Result<Vec<u32>, String> {
        Err(
            "AppOps checking-state upgrade has no UserManagerInternal getUserIds projection"
                .to_owned(),
        )
    }

    /// API-34 `PermissionManager.getPermissionFlags` read used by the full-screen-intent
    /// cleanup.  A missing Permission owner is a boot failure, never a synthetic zero flag set.
    fn checking_upgrade_permission_flags(
        &self,
        permission_name: &str,
        package_name: &str,
        user_id: u32,
    ) -> Result<u32, String> {
        Err(format!(
            "AppOps checking-state upgrade has no Permission flags projection for {permission_name:?} package {package_name:?} user {user_id}"
        ))
    }

    /// Mirrors the fixed `ActivityManager.handleIncomingUser(..., allowAll=true,
    /// requireFull=true, "resetAllModes", null)` projection. The source captures the live
    /// Binder identity itself before any caller clears it.
    fn handle_reset_all_modes_incoming_user(
        &self,
        requested_user_id: i32,
    ) -> Result<i32, AppOpsIncomingUserError>;

    /// `getPackageUid(..., MATCH_UNINSTALLED_PACKAGES, userId)` used only by `resetAllModes`.
    fn package_uid_including_uninstalled(
        &self,
        user_id: i32,
        package_name: &str,
    ) -> Result<Option<u32>, String>;

    /// Applies AppOpsService's runtime-permission REVOKED_COMPAT flag projection.
    fn update_permission_revoked_compat(
        &self,
        uid: u32,
        switch_code: u32,
        mode: i32,
    ) -> Result<(), String>;

    /// Synchronous StorageManagerInternal mode-change callback; package is null for UID modes.
    fn notify_mode_changed(
        &self,
        code: u32,
        uid: u32,
        package_name: Option<&str>,
        mode: i32,
        previous_mode: i32,
    ) -> Result<(), String>;
}

/// Binder caller captured before any identity clear.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppOpsBinderCaller {
    /// Binder calling UID.
    pub uid: u32,
    /// Binder calling PID.
    pub pid: i32,
    /// Native AppOps host PID, used for AOSP's in-process bypass.
    pub service_pid: i32,
}

impl AppOpsBinderCaller {
    fn is_in_process(self) -> bool {
        self.pid == self.service_pid
    }
}

/// Immutable Package-owner facts used by AppOps verification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsPackageFacts {
    /// Android appId from Package settings.
    pub app_id: u32,
    /// Manifest-declared attribution tags.
    pub attribution_tags: BTreeSet<String>,
    /// Whether the package is privileged.
    pub privileged: bool,
    /// Whether the package holds `EXEMPT_FROM_AUDIO_RECORD_RESTRICTIONS`.
    pub record_audio_restriction_exempt: bool,
    /// Per-user PackageManager suspension state.
    pub suspended: bool,
}

/// A retained AMI getInstrumentationSourceUid operation. Production keeps the actual selected
/// LocalService reference; the source UID is read at invocation, not captured as a snapshot.
pub type AppOpsInstrumentationQuery = Arc<dyn Fn(i32) -> i32 + Send + Sync>;

/// Retained original Context PackageManager view, never a Package snapshot or appId projection.
pub trait AppOpsPackageManager: Send + Sync {
    /// Original per-instance controller-name cache.
    fn permission_controller_package_name(&self) -> binder::Result<String>;
    /// Public flags=0 query; None is exclusively NameNotFoundException.
    fn package_uid_for_user(&self, package: &str, user: i32) -> binder::Result<Option<i32>>;
}

/// Owner-specific facts required by the AppOps Binder boundary.
///
/// Implementations are adapters over Package, Permission and PlatformCompat authorities. They do
/// not move those facts into AppOps and must fail closed on unavailable security state.
pub trait AppOpsBinderEnvironment: Send + Sync {
    /// Whether a package exists in PackageManager's global package state.
    fn package_exists(&self, package_name: &str) -> Result<bool, String>;

    /// Whether Package visibility hides this package from one Binder caller/user.
    fn filter_app_access(
        &self,
        package_name: &str,
        calling_uid: u32,
        user_id: u32,
    ) -> Result<bool, String>;

    /// Returns raw installed package facts. The authority invokes this with Binder identity
    /// cleared, as API-34 `verifyAndGetBypass` does.
    fn package_facts(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<AppOpsPackageFacts>, String>;

    /// Original PMI.getPackage attribution declarations, without PackageState/bypass queries.
    fn package_attribution_tags(&self, package_name: &str)
        -> Result<Option<BTreeSet<String>>, String>;

    /// Product SDK-sandbox service package, if discovered by Package owner boot state.
    fn sdk_sandbox_package_name(&self) -> Result<Option<String>, String>;

    /// Whether both API-34 invalid-attribution compatibility changes are enabled.
    fn enforce_valid_attribution_tag(
        &self,
        package_name: &str,
        user_id: u32,
        calling_uid: u32,
    ) -> Result<bool, String>;

    /// Permission check with Android's exact PID/UID inputs (`pid == -1` is UID-only).
    fn has_permission(
        &self,
        permission: AppOpsBinderPermission,
        pid: i32,
        uid: u32,
    ) -> Result<bool, String>;

    /// Original nullable LocalServices lookup. The returned query retains the selected AMI
    /// across subsequent argument/permission evaluation and reads its live mProcLock state.
    fn activity_manager_internal(&self) -> Option<AppOpsInstrumentationQuery>;

    /// Original nullable Context.getPackageManager, with its original construction failure.
    fn package_manager(&self) -> binder::Result<Option<Arc<dyn AppOpsPackageManager>>>;
    /// Original Context permission entry, not direct AMS authority access.
    fn context_check_permission(&self, permission: &str, pid: i32, uid: i32) -> binder::Result<i32>;
    /// Original Context enforcement, including its exception and message.
    fn context_enforce_permission(&self, permission: &str, pid: i32, uid: i32, message: &str) -> binder::Result<()>;

    /// Permission/Role-owned packages exempted from privacy-indicator chain proxy visibility.
    fn indicator_exempted_packages(&self) -> Result<BTreeSet<String>, String>;

    /// Original Context UserManager.getUsers used to expand `UserHandle.USER_ALL` restrictions.
    fn all_user_ids(&self) -> binder::Result<Vec<i32>>;

    /// Whether this op's Permission-owned definition is dangerous or has PROTECTION_FLAG_APPOP.
    ///
    /// This is mandatory: a Binder environment without Permission metadata cannot publish AppOps.
    fn permission_collects_notes(&self, permission_name: &str) -> Result<bool, String>;
}

/// Binder-entry decision for an asynchronous historical query.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppOpsHistoricalAccess {
    /// Post and execute the requested query.
    Allowed,
    /// Post an empty callback Bundle on the AMS owner queue.
    EmptyCallback,
    /// Return from Binder without posting a callback when PermissionController resolution fails.
    DropCallback,
}

/// Two-hop `AttributionSource` projection after parcel validation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsBinderProxyRequest {
    /// Proxy UID/package/tag.
    pub proxy: AppOpsBinderTarget,
    /// Proxied UID/package/tag.
    pub proxied: AppOpsBinderTarget,
    /// Whether `AttributionSource.isTrusted` accepted its registration token.
    pub attribution_source_trusted: bool,
}

/// One incoming AppOps target before Package verification.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsBinderTarget {
    /// Full Android UID.
    pub uid: u32,
    /// Nullable package name accepted for special Android UIDs.
    pub package_name: Option<String>,
    /// Nullable manifest attribution tag.
    pub attribution_tag: Option<String>,
}

/// Folded Native result corresponding to `SyncNotedAppOp`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppOpsBinderResult {
    /// Evaluated AppOps mode.
    pub mode: i32,
    /// Exact requested operation.
    pub code: u32,
    /// Canonical attribution tag after API-34 validation.
    pub attribution_tag: Option<String>,
    /// Resolved package name, nullable only on an early invalid input.
    pub package_name: Option<String>,
}

impl From<AppOpsOperationResult> for AppOpsBinderResult {
    fn from(result: AppOpsOperationResult) -> Self {
        Self {
            mode: result.mode,
            code: result.code,
            attribution_tag: result.attribution_tag,
            package_name: Some(result.package_name),
        }
    }
}

/// AppOps Binder-entry failure. Normal AppOps denials remain result modes, not transport errors.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppOpsBinderError {
    /// Actual owner-produced exception; preserve its payload and capture through dispatch.
    Thrown(Arc<binder::Status>),
    /// Caller UID/PID lacks the required Android permission or identity relationship.
    Security(String),
    /// Invalid op/UID/attribution-chain arguments.
    IllegalArgument(String),
    /// A required Package/Permission/compat owner was unavailable.
    Environment(String),
    /// AppOps owner state/queue rejected the operation.
    Owner(String),
}

impl fmt::Display for AppOpsBinderError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Thrown(error) => fmt::Display::fmt(error, formatter),
            Self::Security(error)
            | Self::IllegalArgument(error)
            | Self::Environment(error)
            | Self::Owner(error) => formatter.write_str(error),
        }
    }
}

impl std::error::Error for AppOpsBinderError {}

#[derive(Clone, Debug)]
struct VerifiedPackage {
    uid: u32,
    package_name: String,
    attribution_tag: Option<String>,
    bypass: Option<AppOpsRestrictionBypass>,
    suspended: bool,
}

impl VerifiedPackage {
    fn party(&self) -> AppOpsVerifiedProxyParty<'_> {
        AppOpsVerifiedProxyParty {
            uid: self.uid,
            package_name: &self.package_name,
            attribution_tag: self.attribution_tag.as_deref(),
            app_bypass: self.bypass,
        }
    }
}

/// Synchronous AppOps authority entered by an owner-specific Binder transport.
pub struct AppOpsBinderAuthority {
    mode_owner: AppOpsModeOwner,
    operation_owner: Arc<AppOpsOperationOwner>,
    mode_watchers: Option<Arc<AppOpsModeWatchers>>,
    operation_watchers: Arc<AppOpsOperationWatchers>,
    async_noted: Arc<AppOpsAsyncNotedOps>,
    restrictions: Arc<AppOpsRestrictionAuthority>,
    uid_state_tracker: Arc<AppOpsUidStateTracker>,
    audio_restrictions: Arc<AppOpsAudioRestrictions>,
    environment: Arc<dyn AppOpsBinderEnvironment>,
    management: Option<Arc<dyn AppOpsManagementEnvironment>>,
    historical_registry: Option<Arc<AppOpsHistoricalRegistryAuthority>>,
    runtime_sampling: Option<Arc<AppOpsRuntimeSampling>>,
    profile_owners: Mutex<BTreeMap<u32, u32>>,
}

impl AppOpsBinderAuthority {
    /// Original AppOpsService monitor, shared by Binder and local-manager operations.
    pub fn service_monitor(&self) -> Arc<native_monitor_client::Monitor> {
        self.mode_owner.transaction_gate()
    }

    /// AppOpsManagerLocalImpl reads the same tracker under AppOpsService.this.
    pub fn is_uid_in_foreground(&self, uid: u32) -> bool {
        let monitor = self.service_monitor();
        let _guard = monitor.enter();
        self.uid_state_tracker.is_uid_in_foreground(uid)
    }
    /// Composes the Binder policy with the existing AppOps owner state; creates no thread.
    pub fn new(
        mode_owner: AppOpsModeOwner,
        operation_owner: Arc<AppOpsOperationOwner>,
        restrictions: Arc<AppOpsRestrictionAuthority>,
        uid_state_tracker: Arc<AppOpsUidStateTracker>,
        audio_restrictions: Arc<AppOpsAudioRestrictions>,
        environment: Arc<dyn AppOpsBinderEnvironment>,
    ) -> Self {
        let mode_watchers = mode_owner.mode_watchers();
        let operation_watchers = operation_owner.operation_watchers();
        let async_noted = operation_owner.async_noted_ops();
        Self {
            mode_owner,
            operation_owner,
            mode_watchers,
            operation_watchers,
            async_noted,
            restrictions,
            uid_state_tracker,
            audio_restrictions,
            environment,
            management: None,
            historical_registry: None,
            runtime_sampling: None,
            profile_owners: Mutex::new(BTreeMap::new()),
        }
    }

    /// Resolves the public API-34 `android:*` operation name through this authority's one catalog.
    pub fn code_for_name(&self, op_name: &str) -> Option<u32> {
        self.mode_owner.code_for_name(op_name)
    }

    /// Returns API-34's product-resolved default for `OP_INTERACT_ACROSS_PROFILES`.
    ///
    /// This is the narrow metadata edge used by CrossProfileApps reset/clear. It deliberately
    /// remains on the live AppOps authority so that the consumer neither hard-codes a numeric
    /// default nor gains a generic catalog surface.
    pub fn interact_across_profiles_default_mode(&self) -> Result<i32, AppOpsBinderError> {
        self.default_mode(OP_INTERACT_ACROSS_PROFILES)
    }

    /// Attaches management effects, HistoricalRegistry and runtime sampling without moving any
    /// of their state into the Binder transport or creating an execution context.
    pub fn with_management_components(
        mut self,
        management: Arc<dyn AppOpsManagementEnvironment>,
        historical_registry: Arc<AppOpsHistoricalRegistryAuthority>,
        runtime_sampling: Arc<AppOpsRuntimeSampling>,
    ) -> Result<Self, AppOpsBinderError> {
        let historical_sink: Arc<dyn super::AppOpsHistoricalRegistry> = historical_registry.clone();
        self.operation_owner
            .bind_historical_registry(historical_sink)
            .map_err(|error| AppOpsBinderError::Owner(error.to_owned()))?;
        self.management = Some(management);
        self.historical_registry = Some(historical_registry);
        self.runtime_sampling = Some(runtime_sampling);
        Ok(self)
    }

    /// Fails closed unless every AppOps-owned component required by the published service is
    /// attached. The unpublished constructors remain available to focused owner tests, while the
    /// product host uses this gate before registering `appops` with ServiceManager.
    pub fn ensure_publication_ready(&self) -> Result<(), AppOpsBinderError> {
        if self.management.is_none() {
            return Err(AppOpsBinderError::Owner(
                "AppOps management environment is not bound".to_owned(),
            ));
        }
        if self.historical_registry.is_none() {
            return Err(AppOpsBinderError::Owner(
                "AppOps HistoricalRegistry authority is not bound".to_owned(),
            ));
        }
        if self.runtime_sampling.is_none() {
            return Err(AppOpsBinderError::Owner(
                "AppOps runtime sampling authority is not bound".to_owned(),
            ));
        }
        Ok(())
    }

    /// Completes the AppOps-owned portion of API-34 `systemReady`: HistoricalRegistry first,
    /// then runtime sampling's five-minute AMS Handler event.
    ///
    /// Package's complete boot inventory is deliberately initialized through the retained
    /// Package lifecycle adapter before this method. Keeping the two edges separate prevents a
    /// host from passing a synthetic or incomplete vector as a `systemReady` fixture.
    /// Runs the original registration/recovery section after history, before runtime sampling.
    pub fn system_ready_with_package_recovery(&self, packages: impl FnOnce() -> Result<(), String>)
        -> Result<(), AppOpsBinderError> {
        self.historical_registry()?
            .system_ready()
            .map_err(AppOpsBinderError::Owner)?;
        packages().map_err(AppOpsBinderError::Owner)?;
        self.runtime_sampling()?
            .system_ready()
            .map_err(|error| AppOpsBinderError::Owner(error.to_string()))?;
        Ok(())
    }

    /// Runs the API-34 checking-service `systemReady` migration before Package initializes the
    /// current UID-state containers.  The complete management bundle is a mandatory typed gate:
    /// an unavailable Package/User/Permission authority must not turn an old `appops.xml` into a
    /// partially upgraded document.
    pub fn upgrade_checking_state(&self) -> Result<(), AppOpsBinderError> {
        let management = self.management()?;
        self.mode_owner
            .upgrade_checking_state(management.as_ref())
            .map_err(owner_error)
    }

    /// Replaces AppOpsManagerInternal's profile-owner UID map atomically.
    pub fn set_device_and_profile_owners(&self, owners: BTreeMap<u32, u32>) {
        *lock_authority(&self.profile_owners) = owners;
    }

    /// Trusted process-local `AppOpsManagerInternal.setUidModeFromPermissionPolicy` route.
    ///
    /// PermissionPolicy is already a system_server owner, so this path intentionally does not
    /// re-enter Binder permission enforcement or mutate Permission's REVOKED_COMPAT flags.  It
    /// still validates the API-34 op, uses the one durable AppOps mode authority, updates active
    /// operations, skips exactly the registered policy callback, and performs the ordinary
    /// nullable Storage notification after publication.
    pub fn set_uid_mode_from_permission_policy(
        &self,
        code: u32,
        uid: u32,
        mode: i32,
        watcher_to_ignore: Option<u64>,
    ) -> Result<bool, AppOpsBinderError> {
        let switch_code = self.internal_mode_switch(code)?;
        let management = self.management()?;
        // API-34's trusted PermissionPolicy setter skips REVOKED_COMPAT management. Its
        // synchronous StorageManagerInternal notification does not require the later DPMS/
        // resetAllModes owner bundle; requiring it invents a boot-phase dependency.
        let previous_mode = self
            .mode_owner
            .set_uid_mode_from_permission_policy(uid, switch_code, mode, watcher_to_ignore)
            .map_err(owner_error)?;
        if let Some(previous_mode) = previous_mode {
            management
                .notify_mode_changed(switch_code, uid, None, mode, previous_mode)
                .map_err(AppOpsBinderError::Environment)?;
        }
        Ok(previous_mode.is_some())
    }

    /// Trusted process-local `AppOpsManagerInternal.setModeFromPermissionPolicy` route.
    /// Invalid/hidden Package targets retain AppOpsService's successful no-op semantics; a real
    /// Package authority failure remains typed and fail-closed.  The policy callback is omitted
    /// only from its own mode-change delivery, exactly as `setMode(..., mAppOpsCallback)`.
    pub fn set_mode_from_permission_policy(
        &self,
        code: u32,
        uid: u32,
        package_name: &str,
        mode: i32,
        watcher_to_ignore: Option<u64>,
    ) -> Result<bool, AppOpsBinderError> {
        let switch_code = self.internal_mode_switch(code)?;
        let caller = AppOpsBinderCaller {
            uid: SYSTEM_UID,
            // The direct LocalService path has no caller PID.  Neither package visibility nor
            // package verification use this synthetic system PID.
            pid: -1,
            service_pid: -2,
        };
        let target = AppOpsBinderTarget {
            uid,
            package_name: Some(package_name.to_owned()),
            attribution_tag: None,
        };
        if !self.is_incoming_package_valid(caller, &target)? {
            return Ok(false);
        }
        match self.verify_package(caller, uid, package_name, None, None) {
            Ok(_) => {}
            Err(AppOpsBinderError::Security(_)) => return Ok(false),
            Err(error) => return Err(error),
        }

        let management = self.management()?;
        // See set_uid_mode_from_permission_policy: only the existing Storage observer is used.
        let previous_mode = self
            .mode_owner
            .set_package_mode_from_permission_policy(
                uid,
                package_name,
                switch_code,
                mode,
                watcher_to_ignore,
            )
            .map_err(owner_error)?;
        // AppOpsService's package-mode path calls notifyOpChangedSync for every valid edited Op,
        // including a no-op mutation.  `MODE_DEFAULT` remains its legacy previous-mode value.
        management
            .notify_mode_changed(
                switch_code,
                uid,
                Some(package_name),
                mode,
                previous_mode.unwrap_or(MODE_DEFAULT),
            )
            .map_err(AppOpsBinderError::Environment)?;
        Ok(previous_mode.is_some())
    }

    /// API-34 `setUidMode`, including the legacy previous-mode value and Permission's
    /// REVOKED_COMPAT update before AppOps state mutation.
    pub fn set_uid_mode(
        &self,
        caller: AppOpsBinderCaller,
        code: i32,
        uid: i32,
        mode: i32,
    ) -> Result<bool, AppOpsBinderError> {
        // Java enforces mode-management authority before validating the operation code.
        self.enforce_manage_app_ops_modes(caller, u32::try_from(uid).ok())?;
        let code = self.verify_incoming_op_signed(caller, code)?;
        let uid = u32::try_from(uid).map_err(|_| {
            AppOpsBinderError::IllegalArgument(format!("UID {uid} must be non-negative"))
        })?;
        let switch_code = self.mode_owner.switch_code(code).map_err(owner_error)?;
        let management = self.management()?;
        management
            .update_permission_revoked_compat(uid, switch_code, mode)
            .map_err(AppOpsBinderError::Environment)?;

        let previous_mode = self
            .mode_owner
            .set_uid_mode_with_previous(uid, switch_code, mode)
            .map_err(owner_error)?;
        if let Some(previous_mode) = previous_mode {
            management
                .notify_mode_changed(switch_code, uid, None, mode, previous_mode)
                .map_err(AppOpsBinderError::Environment)?;
        }
        Ok(previous_mode.is_some())
    }

    /// API-34 package `setMode`. Invalid or hidden packages and package/UID mismatches are the
    /// same successful no-op as Java; StorageManager is synchronously notified after every valid
    /// verified call, even when the raw mode did not change.
    pub fn set_mode(
        &self,
        caller: AppOpsBinderCaller,
        code: i32,
        uid: i32,
        package_name: &str,
        mode: i32,
    ) -> Result<bool, AppOpsBinderError> {
        self.enforce_manage_app_ops_modes(caller, u32::try_from(uid).ok())?;
        let code = self.verify_incoming_op_signed(caller, code)?;
        let uid = u32::try_from(uid).map_err(|_| {
            AppOpsBinderError::IllegalArgument(format!("UID {uid} must be non-negative"))
        })?;
        let target = AppOpsBinderTarget {
            uid,
            package_name: Some(package_name.to_owned()),
            attribution_tag: None,
        };
        if !self.is_incoming_package_valid(caller, &target)? {
            return Ok(false);
        }
        match self.verify_package(caller, uid, package_name, None, None) {
            Ok(_) => {}
            Err(AppOpsBinderError::Security(_)) => return Ok(false),
            Err(error) => return Err(error),
        }

        // Resolve the synchronous Storage projection before publishing AppOps state. Production
        // always attaches it, but a miswired Native host must not turn the otherwise fail-closed
        // component check into a partially committed setMode transaction.
        let management = self.management()?;
        management
            .ensure_ready()
            .map_err(AppOpsBinderError::Environment)?;
        let switch_code = self.mode_owner.switch_code(code).map_err(owner_error)?;
        let previous_mode = self
            .mode_owner
            .set_package_mode_for_uid_with_previous(uid, package_name, switch_code, mode)
            .map_err(owner_error)?;
        management
            .notify_mode_changed(
                switch_code,
                uid,
                Some(package_name),
                mode,
                previous_mode.unwrap_or(MODE_DEFAULT),
            )
            .map_err(AppOpsBinderError::Environment)?;
        Ok(previous_mode.is_some())
    }

    /// API-34 `resetAllModes`, preserving incoming-user handling before package lookup and the
    /// profile-owner/MANAGE_APP_OPS_MODES decision.
    pub fn reset_all_modes(
        &self,
        caller: AppOpsBinderCaller,
        requested_user_id: i32,
        requested_package_name: Option<&str>,
    ) -> Result<AppOpsResetResult, AppOpsBinderError> {
        let management = self.management()?;
        let requested_user_id = management
            .handle_reset_all_modes_incoming_user(requested_user_id)
            .map_err(|error| match error {
                AppOpsIncomingUserError::Security(message) => AppOpsBinderError::Security(message),
                AppOpsIncomingUserError::IllegalArgument(message) => {
                    AppOpsBinderError::IllegalArgument(message)
                }
                AppOpsIncomingUserError::Unavailable(message) => {
                    AppOpsBinderError::Environment(message)
                }
            })?;
        let requested_uid = match requested_package_name {
            Some(package_name) => management
                .package_uid_including_uninstalled(requested_user_id, package_name)
                .map_err(AppOpsBinderError::Environment)?,
            _ => None,
        };
        self.enforce_manage_app_ops_modes(caller, requested_uid)?;
        self.operation_owner
            .reset_all_modes_after_caller_verification(
                AppOpsResetRequest {
                    requested_user_id,
                    requested_package_name,
                    requested_uid,
                },
                management.as_ref(),
            )
            .map_err(operation_error)
    }

    /// API-34 MANAGE_APPOPS TestApi that drops one package's modes/recent state without history
    /// or finish callbacks.
    pub fn reset_package_ops_no_history(
        &self,
        caller: AppOpsBinderCaller,
        package_name: &str,
    ) -> Result<bool, AppOpsBinderError> {
        self.enforce_permission(
            caller,
            AppOpsBinderPermission::ManageAppOps,
            "resetPackageOpsNoHistory requires android.permission.MANAGE_APPOPS",
        )?;
        let management = self.management()?;
        let user_id = caller.uid / PER_USER_RANGE;
        let Some(uid) = AppOpsResetEnvironment::package_uid(
            management.as_ref(),
            user_id,
            package_name,
        )
        .map_err(AppOpsBinderError::Environment)?
        else {
            return Ok(false);
        };
        self.operation_owner
            .reset_package_ops_no_history(uid, package_name)
            .map_err(operation_error)
    }

    /// API-34 Zen audio restriction mutation. The audio owner itself posts the op-only watcher
    /// callback on AMS MainHandler after synchronous publication.
    #[allow(clippy::too_many_arguments)]
    pub fn set_audio_restriction(
        &self,
        caller: AppOpsBinderCaller,
        code: i32,
        usage: i32,
        uid: i32,
        mode: i32,
        exception_packages: Option<&[Option<String>]>,
    ) -> Result<(), AppOpsBinderError> {
        self.enforce_manage_app_ops_modes(caller, u32::try_from(uid).ok())?;
        let uid = self.verify_incoming_uid_signed(caller, uid)?;
        let code = self.verify_incoming_op_signed(caller, code)?;
        self.audio_restrictions.set_zen_mode_audio_restriction(
            code,
            usage,
            uid,
            mode,
            exception_packages,
        );
        Ok(())
    }

    /// API-34 camera audio restriction mutation and its PLAY_AUDIO then VIBRATE notifications.
    pub fn set_camera_audio_restriction(
        &self,
        caller: AppOpsBinderCaller,
        mode: i32,
    ) -> Result<(), AppOpsBinderError> {
        self.enforce_manage_app_ops_modes(caller, None)?;
        self.audio_restrictions.set_camera_audio_restriction(mode);
        Ok(())
    }

    /// Implements `shouldCollectNotes` from the AppOps catalog plus Permission-owned metadata.
    pub fn should_collect_notes(&self, code: u32) -> Result<bool, AppOpsBinderError> {
        if code >= crate::native_appops_state::NUM_OPS {
            return Err(AppOpsBinderError::IllegalArgument(format!(
                "opCode {code} is outside 0..{}",
                crate::native_appops_state::NUM_OPS - 1
            )));
        }
        if self
            .mode_owner
            .force_collect_notes(code)
            .map_err(owner_error)?
        {
            return Ok(true);
        }
        let Some(permission_name) = self.mode_owner.permission_name_for_code(code) else {
            return Ok(false);
        };
        self.environment
            .permission_collects_notes(permission_name)
            .map_err(AppOpsBinderError::Environment)
    }

    /// Synchronous runtime-access sampling report. As in Android 14, the reporting Binder UID is
    /// authoritative and package ownership is not reverified by this API.
    pub fn report_runtime_access_message_and_get_config(
        &self,
        caller: AppOpsBinderCaller,
        package_name: &str,
        code: u32,
        attribution_tag: Option<&str>,
        message: &str,
    ) -> Result<AppOpsSamplingConfig, AppOpsBinderError> {
        // Java receives an op string from SyncNotedAppOp and converts it with strOpToOp. This
        // validates the catalog entry but deliberately does not apply verifyIncomingOp's
        // restricted-read MANAGE_APPOPS gate to the reporting application.
        let _ = self.default_mode(code)?;
        Ok(self
            .runtime_sampling()?
            .report_runtime_access_message_and_get_config(
                caller.uid,
                package_name,
                code,
                attribution_tag,
                message,
            ))
    }

    /// Pulls and clears one sampled runtime access after Android's system/instrumentation and
    /// GET_APP_OPS_STATS gates, then queues resampling on AMS MainHandler.
    pub fn collect_runtime_access_message(
        &self,
        caller: AppOpsBinderCaller,
    ) -> Result<Option<AppOpsRuntimeAccessMessage>, AppOpsBinderError> {
        let ami = self.environment.activity_manager_internal().ok_or_else(||
            AppOpsBinderError::Environment("ActivityManagerInternal is null".to_owned()))?;
        let instrumented = ami(caller.uid as i32) != -1;
        if !caller.is_in_process() && !instrumented {
            return Ok(None);
        }
        self.enforce_permission(
            caller,
            AppOpsBinderPermission::GetAppOpsStats,
            "collectRuntimeAppOpAccessMessage requires android.permission.GET_APP_OPS_STATS",
        )?;
        Ok(self.runtime_sampling()?.collect_after_caller_verification())
    }

    /// Synchronously persists and reloads only the non-historical checking authority.
    pub fn reload_non_historical_state(
        &self,
        caller: AppOpsBinderCaller,
    ) -> Result<(), AppOpsBinderError> {
        self.enforce_permission(
            caller,
            AppOpsBinderPermission::ManageAppOps,
            "reloadNonHistoricalState requires android.permission.MANAGE_APPOPS",
        )?;
        self.mode_owner
            .reload_non_historical_state()
            .map_err(AppOpsBinderError::Owner)
    }

    /// MANAGE_APPOPS HistoricalRegistry parameter mutation.
    pub fn set_history_parameters(
        &self,
        caller: AppOpsBinderCaller,
        mode: i32,
        base_snapshot_interval_millis: i64,
        interval_compression_multiplier: i64,
    ) -> Result<(), AppOpsBinderError> {
        self.enforce_manage_appops(caller, "setHistoryParameters")?;
        self.historical_registry()?.set_history_parameters(
            mode,
            base_snapshot_interval_millis,
            interval_compression_multiplier,
        );
        Ok(())
    }

    /// MANAGE_APPOPS aggregate and discrete history offset.
    pub fn offset_history(
        &self,
        caller: AppOpsBinderCaller,
        offset_millis: i64,
    ) -> Result<(), AppOpsBinderError> {
        self.enforce_manage_appops(caller, "offsetHistory")?;
        self.historical_registry()?.offset_history(offset_millis);
        Ok(())
    }

    /// MANAGE_APPOPS aggregate TestApi injection.
    pub fn add_historical_ops(
        &self,
        caller: AppOpsBinderCaller,
        operations: AppOpsHistoricalOps,
    ) -> Result<(), AppOpsBinderError> {
        self.enforce_manage_appops(caller, "addHistoricalOps")?;
        self.historical_registry()?.add_historical_ops(operations);
        Ok(())
    }

    /// Restores aggregate/discrete debug parameters to the Android 14 defaults.
    pub fn reset_history_parameters(
        &self,
        caller: AppOpsBinderCaller,
    ) -> Result<(), AppOpsBinderError> {
        self.enforce_manage_appops(caller, "resetHistoryParameters")?;
        self.historical_registry()?.reset_history_parameters();
        Ok(())
    }

    /// Clears every retained aggregate and discrete history generation.
    pub fn clear_history(&self, caller: AppOpsBinderCaller) -> Result<(), AppOpsBinderError> {
        self.enforce_manage_appops(caller, "clearHistory")?;
        self.historical_registry()?.clear_all_history();
        Ok(())
    }

    /// Reboots HistoricalRegistry after the deliberate TestApi offline delay on this Binder
    /// thread. The delay is not dispatched to, or implemented by, an AppOps-owned thread.
    pub fn reboot_history(
        &self,
        caller: AppOpsBinderCaller,
        offline_duration_millis: i64,
    ) -> Result<(), AppOpsBinderError> {
        self.enforce_manage_appops(caller, "rebootHistory")?;
        let offline_duration_millis = u64::try_from(offline_duration_millis).map_err(|_| {
            AppOpsBinderError::IllegalArgument(
                "offlineDurationMillis must be non-negative".to_owned(),
            )
        })?;
        self.historical_registry()?
            .reboot_history(offline_duration_millis);
        Ok(())
    }

    /// Process-local AMS callback for one UID process-state/capability observation.
    pub fn update_uid_proc_state(
        &self,
        uid: u32,
        process_state: i32,
        capability: u32,
    ) -> Result<(), AppOpsBinderError> {
        self.uid_state_tracker
            .update_uid_proc_state(uid, process_state, capability)
            .map_err(|error| AppOpsBinderError::Owner(error.to_string()))
    }

    /// Process-local AppWidget visibility callback.
    pub fn update_app_widget_visibility(
        &self,
        uid: u32,
        visible: bool,
    ) -> Result<(), AppOpsBinderError> {
        self.uid_state_tracker
            .update_app_widget_visibility(uid, visible)
            .map_err(|error| AppOpsBinderError::Owner(error.to_string()))
    }

    /// Original synchronized(AppOpsService.this) around the complete PackageList callback
    /// mutation, after its Package/User queries. Reentrant calls share this same monitor.
    pub fn package_observer_update(&self, update: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
        let monitor = self.mode_owner.transaction_gate();
        let _guard = monitor.enter();
        update()
    }

    /// Package observer callback for a newly installed package that participates in runtime
    /// access-message sampling.
    pub fn sampling_target_package_added(
        &self,
        package_name: &str,
    ) -> Result<(), AppOpsBinderError> {
        self.runtime_sampling()?
            .on_sampling_target_package_added(package_name);
        Ok(())
    }

    /// Package observer addition for one user-specific UID. The package container is always
    /// initialized; runtime sampling changes only for Package's already-computed target result.
    pub fn package_added(
        &self,
        uid: u32,
        package_name: &str,
        is_sampling_target: bool,
    ) -> Result<bool, AppOpsBinderError> {
        let runtime_sampling = if is_sampling_target {
            Some(self.runtime_sampling()?)
        } else {
            None
        };
        let inserted = self
            .operation_owner
            .initialize_package_uid_state(uid, package_name);
        if let Some(runtime_sampling) = runtime_sampling {
            runtime_sampling.on_sampling_target_package_added(package_name);
        }
        Ok(inserted)
    }

    /// System-ready initialization of PackageManager's complete user/package inventory. Existing
    /// recent access and mode data is retained exactly as in `initializeUidStates`.
    pub fn initialize_package_uid_states(&self,
        inventory: impl FnOnce(&mut dyn FnMut(u32, &str)) -> Result<(), String>) -> Result<usize, String> {
        self.operation_owner.initialize_package_uid_states(inventory)
    }

    /// Package observer removal for one concrete user/UID.
    pub fn package_removed(
        &self,
        uid: u32,
        package_name: &str,
    ) -> Result<usize, AppOpsBinderError> {
        self.operation_owner
            .package_removed(uid, package_name)
            .map_err(operation_error)
    }

    /// Package replacement callback with Package-owned live/inherited attribution facts.
    pub fn package_replaced(
        &self,
        uid: u32,
        package_name: &str,
        live_attribution_tags: &BTreeSet<Option<String>>,
        inherit_from: &BTreeMap<String, String>,
    ) -> Result<usize, AppOpsBinderError> {
        self.operation_owner
            .package_replaced(uid, package_name, live_attribution_tags, inherit_from)
            .map_err(operation_error)
    }

    /// Original restored UID/package pass under the operation owner's AppOps monitor.
    pub fn recover_package_uid_states(
        &self,
        packages_for_uid: impl FnMut(u32) -> Result<Vec<String>, String>,
        submit: impl FnMut(u32, String, bool) -> Result<(), String>,
    ) -> Result<(), String> {
        self.operation_owner.recover_package_uid_states(packages_for_uid, submit)
    }

    /// ActivityManager UID removal callback.
    pub fn uid_removed(&self, uid: u32) -> Result<bool, AppOpsBinderError> {
        self.operation_owner
            .uid_removed(uid)
            .map_err(operation_error)
    }

    /// Package suspension/unsuspension observer. Only op-indexed listeners participate, and the
    /// API-34 order is PLAY_AUDIO, RECORD_AUDIO, CAMERA, VIBRATE for each changed package pair.
    pub fn packages_suspension_changed(
        &self,
        changed_uids: Option<&[i32]>,
        changed_packages: Option<&[Option<String>]>,
    ) -> Result<usize, AppOpsBinderError> {
        let watchers = self.mode_watchers.as_ref().ok_or_else(|| {
            AppOpsBinderError::Owner("AppOps mode-watcher authority is not bound".to_owned())
        })?;
        let mut accepted = 0usize;
        for code in [28, OP_RECORD_AUDIO, OP_CAMERA, 3] {
            let listeners = {
                let monitor = self.mode_owner.transaction_gate();
                let _guard = monitor.enter();
                watchers.get_op_mode_changed_listeners(code)
            };
            // The concrete checking owner returns a nonnull, possibly empty set. Even an
            // empty set does not suppress the original array reads and their errors.
            let uids = changed_uids.ok_or_else(|| AppOpsBinderError::Owner(
                "AppOps suspend changed UID array is null".to_owned()))?;
            for (index, &uid) in uids.iter().enumerate() {
                let packages = changed_packages.ok_or_else(|| AppOpsBinderError::Owner(
                    "AppOps suspend changed package array is null".to_owned()))?;
                let package = packages.get(index).ok_or_else(|| AppOpsBinderError::Owner(
                    format!("AppOps suspend package array index {index} out of bounds")))?;
                accepted += watchers.notify_op_mode_listeners(&listeners, code, uid, package.as_deref())
                    .map_err(AppOpsBinderError::Owner)?;
            }
        }
        Ok(accepted)
    }

    /// Evaluated by getHistoricalOps before request validation; retain the selected instance.
    pub fn context_package_manager(&self) -> Result<Option<Arc<dyn AppOpsPackageManager>>, AppOpsBinderError> {
        self.environment.package_manager().map_err(|error| AppOpsBinderError::Thrown(Arc::new(error)))
    }

    /// Applies API-34 `getHistoricalOps` identity and permission gates on the Binder thread.
    pub fn authorize_historical_query(
        &self,
        caller: AppOpsBinderCaller,
        filtered_uid: Option<u32>,
        package_manager: Option<Arc<dyn AppOpsPackageManager>>,
    ) -> Result<AppOpsHistoricalAccess, AppOpsBinderError> {
        let ami = self.environment.activity_manager_internal();
        if filtered_uid == Some(caller.uid) {
            return Ok(AppOpsHistoricalAccess::Allowed);
        }
        let ami = ami.ok_or_else(||
            AppOpsBinderError::Environment("ActivityManagerInternal is null".to_owned()))?;
        let instrumented = ami(caller.uid as i32) != -1;
        let system = caller.is_in_process();
        // Evaluate the second Context.getPackageManager/name argument before dereferencing
        // the first retained PM receiver. Do not collapse these into one owner projection.
        let second_manager = self.context_package_manager()?.ok_or_else(null_package_manager)?;
        let name = second_manager.permission_controller_package_name()
            .map_err(|error| AppOpsBinderError::Thrown(Arc::new(error)))?;
        let Some(controller_uid) = package_manager.ok_or_else(null_package_manager)?
            .package_uid_for_user(&name, (caller.uid as i32) / PER_USER_RANGE as i32)
            .map_err(|error| AppOpsBinderError::Thrown(Arc::new(error)))? else {
            return Ok(AppOpsHistoricalAccess::DropCallback);
        };
        let permission_controller = caller.uid as i32 == controller_uid;
        let has_historical_permission = self.environment.context_check_permission(
            "android.permission.GET_HISTORICAL_APP_OPS_STATS", caller.pid, caller.uid as i32)
            .map_err(|error| AppOpsBinderError::Thrown(Arc::new(error)))? == 0;
        if !system && !instrumented && !permission_controller && !has_historical_permission {
            return Ok(AppOpsHistoricalAccess::EmptyCallback);
        }
        self.environment.context_enforce_permission("android.permission.GET_APP_OPS_STATS",
            caller.pid, caller.uid as i32, "getHistoricalOps")
            .map_err(|error| AppOpsBinderError::Thrown(Arc::new(error)))?;
        Ok(AppOpsHistoricalAccess::Allowed)
    }

    /// Enforces API-34 `MANAGE_APPOPS` for the raw-disk historical TestApi.
    pub fn authorize_raw_historical_query(
        &self,
        caller: AppOpsBinderCaller,
    ) -> Result<(), AppOpsBinderError> {
        // AOSP deliberately uses the same message as the ordinary historical entry.
        self.environment.context_enforce_permission("android.permission.MANAGE_APPOPS",
            caller.pid, caller.uid as i32, "getHistoricalOps")
            .map_err(|error| AppOpsBinderError::Thrown(Arc::new(error)))
    }

    /// Reads the Permission/Role-owned attribution-chain exemption set after Binder validation.
    pub fn historical_attribution_exempt_packages(
        &self,
    ) -> Result<BTreeSet<String>, AppOpsBinderError> {
        self.environment
            .indicator_exempted_packages()
            .map_err(AppOpsBinderError::Environment)
    }

    /// Authorizes the system-only bulk UserManager restriction projection and returns the exact
    /// API-34 operation plan in numeric order. Unknown Bundle-equivalent keys are ignored.
    pub fn prepare_user_restrictions(
        &self,
        caller: AppOpsBinderCaller,
        enabled_restrictions: &BTreeSet<String>,
    ) -> Result<Vec<(u32, bool)>, AppOpsBinderError> {
        self.enforce_system_uid(caller, "setUserRestrictions")?;
        Ok(self
            .restrictions
            .user_restriction_plan(enabled_restrictions))
    }

    /// Applies the direct user-restriction permission and cross-user gates before token locking.
    pub fn authorize_user_restriction(
        &self,
        caller: AppOpsBinderCaller,
        code: i32,
        user_handle: i32,
    ) -> Result<u32, AppOpsBinderError> {
        if !caller.is_in_process()
            && !self.has_permission(
                AppOpsBinderPermission::ManageAppOpsRestrictions,
                caller.pid,
                caller.uid,
            )?
        {
            return Err(AppOpsBinderError::Security(
                "setUserRestriction requires android.permission.MANAGE_APP_OPS_RESTRICTIONS"
                    .to_owned(),
            ));
        }
        let calling_user = i32::try_from(caller.uid / PER_USER_RANGE).map_err(|_| {
            AppOpsBinderError::IllegalArgument("Calling user ID exceeds signed range".to_owned())
        })?;
        if user_handle != calling_user
            && !self.has_permission(
                AppOpsBinderPermission::InteractAcrossUsersFull,
                caller.pid,
                caller.uid,
            )?
            && !self.has_permission(
                AppOpsBinderPermission::InteractAcrossUsers,
                caller.pid,
                caller.uid,
            )?
        {
            return Err(AppOpsBinderError::Security(
                "Need INTERACT_ACROSS_USERS_FULL or INTERACT_ACROSS_USERS to interact cross user"
                    .to_owned(),
            ));
        }
        self.verify_incoming_op_signed(caller, code)
    }

    /// Applies one already-authorized restriction after the Binder token has been linked. The
    /// `USER_ALL` expansion intentionally occurs here, under the service token lock as in AOSP.
    pub fn set_user_restriction_after_authorization(
        &self,
        token_id: u64,
        code: u32,
        restricted: bool,
        user_handle: i32,
        exclusions: Option<AppOpsPackageTags>,
    ) -> Result<bool, AppOpsBinderError> {
        let user_ids = self.resolve_restriction_users(user_handle)?;
        self.restrictions
            .set_user_restriction(token_id, &user_ids, code, restricted, exclusions)
            .map_err(|error| AppOpsBinderError::Owner(error.to_string()))
    }

    /// Whether the Android 14 client state remains non-default (exclusions do not count).
    pub fn has_user_restrictions(&self, token_id: u64) -> bool {
        self.restrictions.has_user_restrictions(token_id)
    }

    /// Whether restriction or orphaned exclusion storage still uses this stable Binder identity.
    pub fn has_user_restriction_storage(&self, token_id: u64) -> bool {
        self.restrictions.has_user_restriction_storage(token_id)
    }

    /// Binder-death cleanup for one user-restriction token.
    pub fn user_restriction_token_died(&self, token_id: u64) -> bool {
        self.restrictions.clear_user_token(token_id)
    }

    /// Process-local AppOpsManagerInternal global restriction mutation. Caller confinement is
    /// structural: only the retained local adapter exposes this entry.
    pub fn set_global_restriction(
        &self,
        code: u32,
        restricted: bool,
        token_id: u64,
    ) -> Result<bool, AppOpsBinderError> {
        self.restrictions
            .set_global_restriction(token_id, code, restricted)
            .map_err(|error| AppOpsBinderError::Owner(error.to_string()))
    }

    /// Whether a global-restriction Binder identity still owns any restriction.
    pub fn has_global_restrictions(&self, token_id: u64) -> bool {
        self.restrictions.has_global_restrictions(token_id)
    }

    /// Binder-death cleanup for one global-restriction token. API 34 emits no watcher callback.
    pub fn global_restriction_token_died(&self, token_id: u64) -> bool {
        self.restrictions.clear_global_token(token_id)
    }

    /// Process-local AppOpsManagerInternal restriction count used by ATMS.
    pub fn restriction_count(
        &self,
        code: u32,
        user_id: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
    ) -> Result<usize, AppOpsBinderError> {
        self.restrictions
            .restriction_count(user_id, code, package_name, attribution_tag)
            .map_err(|error| AppOpsBinderError::Owner(error.to_string()))
    }

    /// Authorizes and applies API-34 `removeUser` after the transport snapshots token IDs in
    /// reverse registration order.
    pub fn remove_user(
        &self,
        caller: AppOpsBinderCaller,
        user_handle: i32,
        restriction_token_ids: &[u64],
    ) -> Result<bool, AppOpsBinderError> {
        self.enforce_system_uid(caller, "removeUser")?;
        self.remove_user_after_authorization(user_handle, restriction_token_ids)
    }

    /// Trusted process-local User owner lifecycle hook. The Native host invokes this only after
    /// User has committed removal; it deliberately does not fabricate a Binder caller identity.
    pub fn user_removed(
        &self,
        user_handle: i32,
        restriction_token_ids: &[u64],
    ) -> Result<bool, AppOpsBinderError> {
        self.remove_user_after_authorization(user_handle, restriction_token_ids)
    }

    fn remove_user_after_authorization(
        &self,
        user_handle: i32,
        restriction_token_ids: &[u64],
    ) -> Result<bool, AppOpsBinderError> {
        let mut changed = false;
        for token_id in restriction_token_ids {
            changed |= self
                .restrictions
                .clear_user_for_token(*token_id, user_handle);
        }
        if let Ok(user_id) = u32::try_from(user_handle) {
            changed |= self
                .operation_owner
                .user_removed(user_id)
                .map_err(|error| AppOpsBinderError::Owner(error.to_string()))?;
        }
        Ok(changed)
    }

    /// Completes the synchronous AppOps shutdown flush after cancelling AMS Handler callbacks.
    ///
    /// The final host first calls `AppOpsActivityManagerQueue::take_pending_writes_for_shutdown`
    /// directly from AMS' shutdown entry, then enters this method after that queue has stopped
    /// accepting work. Both independent files are attempted before HistoricalRegistry is stopped.
    pub fn flush_pending_writes_for_shutdown(
        &self,
        pending: AppOpsPendingWrites,
    ) -> Result<(), AppOpsShutdownFlushError> {
        self.operation_owner
            .flush_pending_writes_for_shutdown(pending)
    }

    /// API-34 mode-watcher registration after package-visibility filtering.
    #[allow(clippy::too_many_arguments)]
    pub fn start_watching_mode(
        &self,
        caller: AppOpsBinderCaller,
        watcher_id: u64,
        requested_op: i32,
        package_name: Option<&str>,
        flags: u32,
        callback: Arc<dyn AppOpsModeWatcherCallback>,
    ) -> Result<bool, AppOpsBinderError> {
        let may_watch_package = self.prepare_watching_mode(caller, package_name)?;
        self.start_watching_mode_after_validation(
            caller,
            watcher_id,
            requested_op,
            package_name,
            may_watch_package,
            flags,
            callback,
        )
    }

    /// Resolves Package visibility before entering the AppOps watcher registry lock.
    pub fn prepare_watching_mode(
        &self,
        caller: AppOpsBinderCaller,
        package_name: Option<&str>,
    ) -> Result<bool, AppOpsBinderError> {
        match package_name {
            Some(package_name) => self
                .filter_app_access(package_name, caller.uid, caller.uid / PER_USER_RANGE)
                .map(|filtered| !filtered),
            None => Ok(false),
        }
    }

    /// Installs a mode watcher after Package visibility has been resolved outside owner locks.
    #[allow(clippy::too_many_arguments)]
    pub fn start_watching_mode_after_validation(
        &self,
        caller: AppOpsBinderCaller,
        watcher_id: u64,
        requested_op: i32,
        package_name: Option<&str>,
        may_watch_package: bool,
        flags: u32,
        callback: Arc<dyn AppOpsModeWatcherCallback>,
    ) -> Result<bool, AppOpsBinderError> {
        self.mode_watchers
            .as_ref()
            .ok_or_else(|| {
                AppOpsBinderError::Owner("AppOps mode-watcher authority is not bound".to_owned())
            })?
            .start_watching(AppOpsModeWatcherRegistration {
                watcher_id,
                requested_op,
                package_name: package_name.map(str::to_owned),
                may_watch_package,
                flags,
                watched_uid: None,
                calling_uid: caller.uid,
                calling_pid: caller.pid,
                callback,
            })
            .map_err(|error| AppOpsBinderError::IllegalArgument(error.to_string()))
    }

    /// Explicit mode-watcher stop or Binder-death cleanup.
    pub fn stop_watching_mode(&self, watcher_id: u64) -> bool {
        self.mode_watchers
            .as_ref()
            .map_or(false, |watchers| watchers.stop_watching(watcher_id))
    }

    /// Whether the one canonical ModeWatchers registry retains this callback identity.
    pub fn contains_mode_watcher(&self, watcher_id: u64) -> bool {
        self.mode_watchers
            .as_ref()
            .map_or(false, |watchers| watchers.contains_watcher(watcher_id))
    }

    /// API-34 active-op watcher registration, including WATCH_APPOPS UID confinement.
    pub fn start_watching_active(
        &self,
        caller: AppOpsBinderCaller,
        watcher_id: u64,
        operations: Vec<u32>,
        callback: Arc<dyn AppOpsActiveWatcherCallback>,
    ) -> Result<bool, AppOpsBinderError> {
        let watched_uid = self.prepare_operation_watcher(caller)?;
        self.start_watching_active_after_permission(
            caller,
            watcher_id,
            operations,
            watched_uid,
            callback,
        )
    }

    /// Installs an active watcher after WATCH_APPOPS has been resolved outside owner locks.
    pub fn start_watching_active_after_permission(
        &self,
        caller: AppOpsBinderCaller,
        watcher_id: u64,
        operations: Vec<u32>,
        watched_uid: Option<u32>,
        callback: Arc<dyn AppOpsActiveWatcherCallback>,
    ) -> Result<bool, AppOpsBinderError> {
        self.operation_watchers
            .start_watching_active(AppOpsActiveWatcherRegistration {
                watcher_id,
                operations,
                watched_uid,
                calling_uid: caller.uid,
                calling_pid: caller.pid,
                callback,
            })
            .map_err(operation_watcher_error)
    }

    /// Explicit active-op watcher stop or Binder-death cleanup.
    pub fn stop_watching_active(&self, watcher_id: u64) -> bool {
        self.operation_watchers.stop_watching_active(watcher_id)
    }

    /// API-34 started-op watcher registration, including WATCH_APPOPS UID confinement.
    pub fn start_watching_started(
        &self,
        caller: AppOpsBinderCaller,
        watcher_id: u64,
        operations: Vec<u32>,
        callback: Arc<dyn AppOpsStartedWatcherCallback>,
    ) -> Result<bool, AppOpsBinderError> {
        let watched_uid = self.prepare_operation_watcher(caller)?;
        self.start_watching_started_after_permission(
            caller,
            watcher_id,
            operations,
            watched_uid,
            callback,
        )
    }

    /// Installs a started watcher after WATCH_APPOPS has been resolved outside owner locks.
    pub fn start_watching_started_after_permission(
        &self,
        caller: AppOpsBinderCaller,
        watcher_id: u64,
        operations: Vec<u32>,
        watched_uid: Option<u32>,
        callback: Arc<dyn AppOpsStartedWatcherCallback>,
    ) -> Result<bool, AppOpsBinderError> {
        self.operation_watchers
            .start_watching_started(AppOpsStartedWatcherRegistration {
                watcher_id,
                operations,
                watched_uid,
                calling_uid: caller.uid,
                calling_pid: caller.pid,
                callback,
            })
            .map_err(operation_watcher_error)
    }

    /// Explicit started-op watcher stop or Binder-death cleanup.
    pub fn stop_watching_started(&self, watcher_id: u64) -> bool {
        self.operation_watchers.stop_watching_started(watcher_id)
    }

    /// API-34 noted-op watcher registration, including WATCH_APPOPS UID confinement.
    pub fn start_watching_noted(
        &self,
        caller: AppOpsBinderCaller,
        watcher_id: u64,
        operations: Vec<u32>,
        callback: Arc<dyn AppOpsNotedWatcherCallback>,
    ) -> Result<bool, AppOpsBinderError> {
        let watched_uid = self.prepare_operation_watcher(caller)?;
        self.start_watching_noted_after_permission(
            caller,
            watcher_id,
            operations,
            watched_uid,
            callback,
        )
    }

    /// Installs a noted watcher after WATCH_APPOPS has been resolved outside owner locks.
    pub fn start_watching_noted_after_permission(
        &self,
        caller: AppOpsBinderCaller,
        watcher_id: u64,
        operations: Vec<u32>,
        watched_uid: Option<u32>,
        callback: Arc<dyn AppOpsNotedWatcherCallback>,
    ) -> Result<bool, AppOpsBinderError> {
        self.operation_watchers
            .start_watching_noted(AppOpsNotedWatcherRegistration {
                watcher_id,
                operations,
                watched_uid,
                calling_uid: caller.uid,
                calling_pid: caller.pid,
                callback,
            })
            .map_err(operation_watcher_error)
    }

    /// Explicit noted-op watcher stop or Binder-death cleanup.
    pub fn stop_watching_noted(&self, watcher_id: u64) -> bool {
        self.operation_watchers.stop_watching_noted(watcher_id)
    }

    /// API-34 async-noted callback registration after exact calling-package verification.
    pub fn start_watching_async_noted(
        &self,
        caller: AppOpsBinderCaller,
        package_name: &str,
        callback_id: u64,
        callback: Arc<dyn AppOpsAsyncNotedCallback>,
    ) -> Result<(), AppOpsBinderError> {
        self.verify_async_noted_package(caller, package_name)?;
        self.start_watching_async_noted_after_package_verification(
            caller,
            package_name,
            callback_id,
            callback,
        );
        Ok(())
    }

    /// Verifies the calling package before entering the async callback registry lock.
    pub fn verify_async_noted_package(
        &self,
        caller: AppOpsBinderCaller,
        package_name: &str,
    ) -> Result<(), AppOpsBinderError> {
        self.verify_package(caller, caller.uid, package_name, None, None)
            .map(|_| ())
    }

    /// Installs an async-noted callback after exact calling-package verification.
    pub fn start_watching_async_noted_after_package_verification(
        &self,
        caller: AppOpsBinderCaller,
        package_name: &str,
        callback_id: u64,
        callback: Arc<dyn AppOpsAsyncNotedCallback>,
    ) {
        self.async_noted.start_watching_after_package_verification(
            caller.uid,
            package_name,
            callback_id,
            callback,
        );
    }

    /// API-34 async-noted callback stop after the same calling-package verification.
    pub fn stop_watching_async_noted(
        &self,
        caller: AppOpsBinderCaller,
        package_name: &str,
        callback_id: u64,
    ) -> Result<bool, AppOpsBinderError> {
        self.verify_async_noted_package(caller, package_name)?;
        Ok(self.stop_watching_async_noted_after_package_verification(
            caller,
            package_name,
            callback_id,
        ))
    }

    /// Removes one verified package registration without repeating Package-owner IPC.
    pub fn stop_watching_async_noted_after_package_verification(
        &self,
        caller: AppOpsBinderCaller,
        package_name: &str,
        callback_id: u64,
    ) -> bool {
        self.async_noted.stop_watching_after_package_verification(
            caller.uid,
            package_name,
            callback_id,
        )
    }

    /// Applies async-noted callback Binder death to every package registration.
    pub fn async_noted_callback_died(&self, callback_id: u64) -> usize {
        self.async_noted.callback_died(callback_id)
    }

    /// Whether an async-noted Binder identity is still registered for any verified package.
    pub fn has_async_noted_callback(&self, callback_id: u64) -> bool {
        self.async_noted.has_callback(callback_id)
    }

    /// API-34 atomic extraction of missed async notes for the caller's verified package.
    pub fn extract_async_ops(
        &self,
        caller: AppOpsBinderCaller,
        package_name: &str,
    ) -> Result<Option<Vec<AppOpsAsyncNotedOp>>, AppOpsBinderError> {
        self.verify_package(caller, caller.uid, package_name, None, None)?;
        Ok(self
            .async_noted
            .extract_after_package_verification(caller.uid, package_name))
    }

    /// API-34 `getPackagesForOps`: GET_APP_OPS_STATS expands visibility beyond the caller UID.
    pub fn get_packages_for_ops(
        &self,
        caller: AppOpsBinderCaller,
        requested_ops: Option<Vec<u32>>,
    ) -> Result<Option<Vec<AppOpsPackageOpsSnapshot>>, AppOpsBinderError> {
        let has_get_app_ops_stats = self.has_permission(
            AppOpsBinderPermission::GetAppOpsStats,
            caller.pid,
            caller.uid,
        )?;
        self.operation_owner
            .get_packages_for_ops_after_caller_verification(
                caller.uid,
                has_get_app_ops_stats,
                requested_ops.as_deref(),
            )
            .map_err(operation_error)
    }

    /// API-34 `getOpsForPackage`, including in-process and exact-own-package bypasses.
    pub fn get_ops_for_package(
        &self,
        caller: AppOpsBinderCaller,
        uid: i32,
        package_name: &str,
        requested_ops: Option<Vec<u32>>,
    ) -> Result<Option<Vec<AppOpsPackageOpsSnapshot>>, AppOpsBinderError> {
        let unsigned_uid = u32::try_from(uid).ok();
        let owns_package = !caller.is_in_process()
            && unsigned_uid == Some(caller.uid)
            && self.check_package(caller, caller.uid, package_name)? == MODE_ALLOWED;
        if !caller.is_in_process()
            && !owns_package
            && !self.has_permission(
                AppOpsBinderPermission::GetAppOpsStats,
                caller.pid,
                caller.uid,
            )?
        {
            return Err(AppOpsBinderError::Security(
                "getOpsForPackage requires android.permission.GET_APP_OPS_STATS".to_owned(),
            ));
        }
        let uid = unsigned_uid.ok_or_else(|| {
            AppOpsBinderError::IllegalArgument(format!("UID {uid} must be non-negative"))
        })?;
        let Some(package_name) = resolve_package_name(uid, Some(package_name)) else {
            // Java returns an empty list rather than null for an unresolvable special UID name.
            return Ok(Some(Vec::new()));
        };
        self.operation_owner
            .get_ops_for_resolved_package_after_caller_verification(
                uid,
                &package_name,
                requested_ops.as_deref(),
            )
            .map_err(operation_error)
    }

    /// API-34 `getUidOps`, which always requires GET_APP_OPS_STATS.
    pub fn get_uid_ops(
        &self,
        caller: AppOpsBinderCaller,
        uid: i32,
        requested_ops: Option<Vec<u32>>,
    ) -> Result<Option<Vec<AppOpsPackageOpsSnapshot>>, AppOpsBinderError> {
        if !self.has_permission(
            AppOpsBinderPermission::GetAppOpsStats,
            caller.pid,
            caller.uid,
        )? {
            return Err(AppOpsBinderError::Security(
                "getUidOps requires android.permission.GET_APP_OPS_STATS".to_owned(),
            ));
        }
        let uid = u32::try_from(uid).map_err(|_| {
            AppOpsBinderError::IllegalArgument(format!("UID {uid} must be non-negative"))
        })?;
        Ok(self
            .operation_owner
            .get_uid_ops_after_caller_verification(uid, requested_ops.as_deref()))
    }

    /// API-34 `isOperationActive`, with WATCH_APPOPS required only for a foreign UID.
    pub fn is_operation_active(
        &self,
        caller: AppOpsBinderCaller,
        code: i32,
        uid: i32,
        package_name: &str,
    ) -> Result<bool, AppOpsBinderError> {
        if u32::try_from(uid).ok() != Some(caller.uid)
            && !self.has_permission(AppOpsBinderPermission::WatchAppOps, caller.pid, caller.uid)?
        {
            return Ok(false);
        }
        let code = self.verify_incoming_op_signed(caller, code)?;
        let uid = u32::try_from(uid).map_err(|_| {
            AppOpsBinderError::IllegalArgument(format!("UID {uid} must be non-negative"))
        })?;
        if !self.is_incoming_package_valid(
            caller,
            &AppOpsBinderTarget {
                uid,
                package_name: Some(package_name.to_owned()),
                attribution_tag: None,
            },
        )? {
            return Ok(false);
        }
        let Some(package_name) = resolve_package_name(uid, Some(package_name)) else {
            return Ok(false);
        };
        Ok(self
            .operation_owner
            .is_operation_active(uid, &package_name, code))
    }

    /// API-34 `isProxying`; the internal query runs under cleared Binder identity while the
    /// comparison retains the original caller UID.
    pub fn is_proxying(
        &self,
        caller: AppOpsBinderCaller,
        code: u32,
        proxy_package_name: &str,
        proxy_attribution_tag: Option<&str>,
        proxied_uid: u32,
        proxied_package_name: &str,
    ) -> Result<bool, AppOpsBinderError> {
        if code >= crate::native_appops_state::NUM_OPS {
            return Ok(false);
        }
        let Some(proxied_package_name) =
            resolve_package_name(proxied_uid, Some(proxied_package_name))
        else {
            return Ok(false);
        };
        let _identity = ClearedCallingIdentity::clear();
        self.operation_owner
            .is_proxying_after_caller_verification(
                code,
                proxied_uid,
                &proxied_package_name,
                caller.uid,
                proxy_package_name,
                proxy_attribution_tag,
            )
            .map_err(operation_error)
    }

    /// API-34 `checkOperation`/`checkOperationRaw` Binder semantics.
    pub fn check_operation(
        &self,
        caller: AppOpsBinderCaller,
        code: u32,
        target: &AppOpsBinderTarget,
        raw: bool,
    ) -> Result<i32, AppOpsBinderError> {
        self.verify_incoming_op(caller, code)?;
        let default_mode = self.default_mode(code)?;
        if !self.is_incoming_package_valid(caller, target)? {
            return Ok(default_mode);
        }
        let Some(resolved_package_name) = resolve_package_name(target.uid, target.package_name.as_deref())
        else {
            return Ok(MODE_IGNORED);
        };
        let verified = match self.verify_package(
            caller,
            target.uid,
            &resolved_package_name,
            // checkOperationUnchecked verifies package ownership with a null attribution tag;
            // unlike note/start it must not run invalid-attribution compat reporting here.
            None,
            None,
        ) {
            Ok(verified) => verified,
            Err(AppOpsBinderError::Security(_)) => return Ok(default_mode),
            Err(error) => return Err(error),
        };
        self.mode_owner
            .check_mode_after_package_verification(
                AppOpsVerifiedCheck {
                    uid: verified.uid,
                    package_name: &verified.package_name,
                    // Only checkOperationRaw carries an attribution argument. The ordinary
                    // checkOperation facade supplies null.
                    attribution_tag: if raw {
                        target.attribution_tag.as_deref()
                    } else {
                        None
                    },
                    code,
                    raw,
                    package_suspended: verified.suspended,
                    app_bypass: verified.bypass,
                },
                &self.restrictions,
                &self.uid_state_tracker,
            )
            .map_err(owner_error)
    }

    /// API-34 `checkAudioOperation`: audio restrictions precede the ordinary check.
    pub fn check_audio_operation(
        &self,
        caller: AppOpsBinderCaller,
        code: u32,
        usage: i32,
        target: &AppOpsBinderTarget,
    ) -> Result<i32, AppOpsBinderError> {
        // AudioRestrictionManager is consulted before checkOperation in API 34. In particular,
        // an active Camera/Zen restriction returns immediately without package visibility,
        // ownership, or restricted-read permission checks.
        let audio_mode = self.audio_restrictions.check_audio_restriction_nullable(
            code,
            usage,
            target.uid,
            target.package_name.as_deref(),
        );
        if audio_mode != MODE_ALLOWED {
            return Ok(audio_mode);
        }

        // The Java checkAudioOperation surface has no attribution argument and delegates to
        // checkOperation(code, uid, packageName), so do not carry a Native caller's tag into the
        // fallback verification/restriction path.
        let check_target = AppOpsBinderTarget {
            uid: target.uid,
            package_name: target.package_name.clone(),
            attribution_tag: None,
        };
        self.check_operation(caller, code, &check_target, false)
    }

    /// API-34 direct `noteOperation` Binder semantics.
    #[allow(clippy::too_many_arguments)]
    pub fn note_operation<'a>(
        &self,
        caller: AppOpsBinderCaller,
        code: u32,
        target: &AppOpsBinderTarget,
        should_collect_async_noted_op: bool,
        message: impl Into<Option<&'a str>>,
        should_collect_message: bool,
    ) -> Result<AppOpsBinderResult, AppOpsBinderError> {
        self.verify_incoming_uid(caller, target.uid)?;
        self.verify_incoming_op(caller, code)?;
        if !self.is_incoming_package_valid(caller, target)? {
            return Ok(early_result(MODE_ERRORED, code, target));
        }
        let Some(package_name) = resolve_package_name(target.uid, target.package_name.as_deref())
        else {
            return Ok(early_result(MODE_IGNORED, code, target));
        };
        let verified = match self.verify_package(
            caller,
            target.uid,
            &package_name,
            target.attribution_tag.as_deref(),
            None,
        ) {
            Ok(verified) => verified,
            Err(AppOpsBinderError::Security(_)) => {
                return Ok(early_result(MODE_ERRORED, code, target))
            }
            Err(error) => return Err(error),
        };
        self.note_verified(
            caller,
            code,
            &verified,
            None,
            OP_FLAG_SELF,
            should_collect_async_noted_op,
            message.into(),
            should_collect_message,
        )
    }

    /// API-34 direct `startOperation` Binder semantics.
    #[allow(clippy::too_many_arguments)]
    pub fn start_operation(
        &self,
        caller: AppOpsBinderCaller,
        client_id: u64,
        code: u32,
        target: &AppOpsBinderTarget,
        start_if_mode_default: bool,
        should_collect_async_noted_op: bool,
        message: Option<&str>,
        should_collect_message: bool,
        attribution_flags: u32,
        attribution_chain_id: i32,
    ) -> Result<AppOpsBinderResult, AppOpsBinderError> {
        self.start_operation_with_client_resolver(
            caller,
            code,
            target,
            start_if_mode_default,
            should_collect_async_noted_op,
            message,
            should_collect_message,
            attribution_flags,
            attribution_chain_id,
            move || Ok(client_id),
        )
    }

    /// Direct start whose Binder transport links the client token only after all AOSP argument,
    /// identity, package, prerequisite and mode checks have reached event creation.
    #[allow(clippy::too_many_arguments)]
    pub fn start_operation_with_client_registration<F>(
        &self,
        caller: AppOpsBinderCaller,
        code: u32,
        target: &AppOpsBinderTarget,
        start_if_mode_default: bool,
        should_collect_async_noted_op: bool,
        message: Option<&str>,
        should_collect_message: bool,
        attribution_flags: u32,
        attribution_chain_id: i32,
        register_client: F,
    ) -> Result<AppOpsBinderResult, AppOpsBinderError>
    where
        F: FnOnce() -> Result<u64, String>,
    {
        self.start_operation_with_client_resolver(
            caller,
            code,
            target,
            start_if_mode_default,
            should_collect_async_noted_op,
            message,
            should_collect_message,
            attribution_flags,
            attribution_chain_id,
            register_client,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn start_operation_with_client_resolver<F>(
        &self,
        caller: AppOpsBinderCaller,
        code: u32,
        target: &AppOpsBinderTarget,
        start_if_mode_default: bool,
        should_collect_async_noted_op: bool,
        message: Option<&str>,
        should_collect_message: bool,
        attribution_flags: u32,
        attribution_chain_id: i32,
        register_client: F,
    ) -> Result<AppOpsBinderResult, AppOpsBinderError>
    where
        F: FnOnce() -> Result<u64, String>,
    {
        self.verify_incoming_uid(caller, target.uid)?;
        self.verify_incoming_op(caller, code)?;
        if !self.is_incoming_package_valid(caller, target)? {
            return Ok(early_result(MODE_ERRORED, code, target));
        }
        let Some(package_name) = resolve_package_name(target.uid, target.package_name.as_deref())
        else {
            return Ok(early_result(MODE_IGNORED, code, target));
        };
        let verified = match self.verify_package(
            caller,
            target.uid,
            &package_name,
            target.attribution_tag.as_deref(),
            None,
        ) {
            Ok(verified) => verified,
            Err(AppOpsBinderError::Security(_)) => {
                return Ok(early_result(MODE_ERRORED, code, target))
            }
            Err(error) => return Err(error),
        };

        let prerequisite = match code {
            OP_RECORD_AUDIO_HOTWORD
            | OP_RECEIVE_AMBIENT_TRIGGER_AUDIO
            | OP_RECORD_AUDIO_SANDBOXED => Some(OP_RECORD_AUDIO),
            OP_CAMERA_SANDBOXED => Some(OP_CAMERA),
            _ => None,
        };
        if let Some(prerequisite) = prerequisite {
            let mode = self.check_operation(caller, prerequisite, target, false)?;
            if mode != MODE_ALLOWED {
                return Ok(AppOpsBinderResult {
                    mode,
                    code,
                    attribution_tag: verified.attribution_tag,
                    package_name: Some(verified.package_name),
                });
            }
        }

        self.operation_owner
            .start_verified_with_client_registration(
                AppOpsStartRequest {
                    uid: verified.uid,
                    package_name: &verified.package_name,
                    attribution_tag: verified.attribution_tag.as_deref(),
                    code,
                    client_id: 0,
                    app_bypass: verified.bypass,
                    proxy: None,
                    flags: OP_FLAG_SELF,
                    start_if_mode_default,
                    dry_run: false,
                    attribution_flags,
                    attribution_chain_id,
                    should_collect_async_noted_op,
                    message,
                    should_collect_message,
                    noting_uid: caller.uid,
                },
                register_client,
            )
            .map(AppOpsBinderResult::from)
            .map_err(operation_error)
    }

    /// API-34 direct `finishOperation`; invalid package ownership is logged/ignored in Java and
    /// therefore is also a successful no-op here.
    pub fn finish_operation(
        &self,
        caller: AppOpsBinderCaller,
        client_id: u64,
        code: u32,
        target: &AppOpsBinderTarget,
    ) -> Result<(), AppOpsBinderError> {
        self.verify_incoming_uid(caller, target.uid)?;
        self.verify_incoming_op(caller, code)?;
        if !self.is_incoming_package_valid(caller, target)? {
            return Ok(());
        }
        let Some(package_name) = resolve_package_name(target.uid, target.package_name.as_deref())
        else {
            return Ok(());
        };
        let verified = match self.verify_package(
            caller,
            target.uid,
            &package_name,
            target.attribution_tag.as_deref(),
            None,
        ) {
            Ok(verified) => verified,
            Err(AppOpsBinderError::Security(_)) => return Ok(()),
            Err(error) => return Err(error),
        };
        self.operation_owner
            .finish_verified(AppOpsFinishRequest {
                uid: verified.uid,
                package_name: &verified.package_name,
                attribution_tag: verified.attribution_tag.as_deref(),
                code,
                client_id,
            })
            .map(|_| ())
            .map_err(operation_error)
    }

    /// API-34 proxy note, including the observable proxy-first ownership-check ordering.
    #[allow(clippy::too_many_arguments)]
    pub fn note_proxy_operation(
        &self,
        caller: AppOpsBinderCaller,
        code: u32,
        chain: &AppOpsBinderProxyRequest,
        should_collect_async_noted_op: bool,
        message: Option<&str>,
        should_collect_message: bool,
        requested_skip_proxy: bool,
    ) -> Result<AppOpsBinderResult, AppOpsBinderError> {
        self.verify_incoming_proxy_uid(caller, chain.proxy.uid, chain.attribution_source_trusted)?;
        self.verify_incoming_op(caller, code)?;
        if !self.is_incoming_package_valid(caller, &chain.proxied)?
            || !self.is_incoming_package_valid(caller, &chain.proxy)?
        {
            return Ok(early_result(MODE_ERRORED, code, &chain.proxied));
        }
        let caller_trusted = self.is_caller_and_attribution_trusted(
            caller,
            chain.proxy.uid,
            chain.attribution_source_trusted,
        )?;
        let skip_proxy = requested_skip_proxy && caller_trusted;
        let Some(proxy_name) = resolve_package_name(
            chain.proxy.uid,
            chain.proxy.package_name.as_deref(),
        ) else {
            return Ok(early_result(MODE_IGNORED, code, &chain.proxied));
        };
        let proxy_has_permission = self.has_permission(
            AppOpsBinderPermission::UpdateAppOpsStats,
            -1,
            chain.proxy.uid,
        )?;
        let proxy_trusted = proxy_has_permission || caller.uid == chain.proxied.uid;
        if !skip_proxy {
            let proxy = match self.verify_package(
                caller,
                chain.proxy.uid,
                &proxy_name,
                chain.proxy.attribution_tag.as_deref(),
                None,
            ) {
                Ok(verified) => verified,
                Err(AppOpsBinderError::Security(_)) => {
                    return Ok(early_result(MODE_ERRORED, code, &chain.proxied))
                }
                Err(error) => return Err(error),
            };
            let proxy_message = format!("proxy {}", message.unwrap_or("null"));
            let result = self.note_verified(
                caller,
                code,
                &proxy,
                None,
                if proxy_trusted {
                    OP_FLAG_TRUSTED_PROXY
                } else {
                    OP_FLAG_UNTRUSTED_PROXY
                },
                !proxy_trusted,
                Some(proxy_message.as_str()),
                should_collect_message,
            )?;
            if result.mode != MODE_ALLOWED {
                return Ok(early_result_with_mode(result.mode, code, &chain.proxied));
            }
        }

        let Some(proxied_name) = resolve_package_name(
            chain.proxied.uid,
            chain.proxied.package_name.as_deref(),
        ) else {
            return Ok(early_result(MODE_IGNORED, code, &chain.proxied));
        };
        let proxied = match self.verify_package(
            caller,
            chain.proxied.uid,
            &proxied_name,
            chain.proxied.attribution_tag.as_deref(),
            Some(&proxy_name),
        ) {
            Ok(verified) => verified,
            Err(AppOpsBinderError::Security(_)) => {
                return Ok(early_result(MODE_ERRORED, code, &chain.proxied))
            }
            Err(error) => return Err(error),
        };
        self.note_verified(
            caller,
            code,
            &proxied,
            Some(AppOpsProxyInfo {
                uid: chain.proxy.uid,
                package_name: Some(proxy_name),
                // The proxy leg canonicalizes its own tag, but AOSP stores the source tag
                // unchanged in the proxied leg's OpEventProxyInfo.
                attribution_tag: chain.proxy.attribution_tag.clone(),
            }),
            if proxy_trusted {
                OP_FLAG_TRUSTED_PROXIED
            } else {
                OP_FLAG_UNTRUSTED_PROXIED
            },
            should_collect_async_noted_op,
            message,
            should_collect_message,
        )
    }

    /// API-34 proxy start, including proxied dry-run before the proxy leg.
    #[allow(clippy::too_many_arguments)]
    pub fn start_proxy_operation(
        &self,
        caller: AppOpsBinderCaller,
        client_id: u64,
        code: u32,
        chain: &AppOpsBinderProxyRequest,
        start_if_mode_default: bool,
        should_collect_async_noted_op: bool,
        message: Option<&str>,
        should_collect_message: bool,
        requested_skip_proxy: bool,
        proxy_attribution_flags: u32,
        proxied_attribution_flags: u32,
        attribution_chain_id: i32,
    ) -> Result<AppOpsBinderResult, AppOpsBinderError> {
        self.start_proxy_operation_with_client_resolver(
            caller,
            code,
            chain,
            start_if_mode_default,
            should_collect_async_noted_op,
            message,
            should_collect_message,
            requested_skip_proxy,
            proxy_attribution_flags,
            proxied_attribution_flags,
            attribution_chain_id,
            move || Ok(client_id),
        )
    }

    /// Proxy start with one lazily linked transport client shared by both recorded legs.
    #[allow(clippy::too_many_arguments)]
    pub fn start_proxy_operation_with_client_registration<F>(
        &self,
        caller: AppOpsBinderCaller,
        code: u32,
        chain: &AppOpsBinderProxyRequest,
        start_if_mode_default: bool,
        should_collect_async_noted_op: bool,
        message: Option<&str>,
        should_collect_message: bool,
        requested_skip_proxy: bool,
        proxy_attribution_flags: u32,
        proxied_attribution_flags: u32,
        attribution_chain_id: i32,
        register_client: F,
    ) -> Result<AppOpsBinderResult, AppOpsBinderError>
    where
        F: FnOnce() -> Result<u64, String>,
    {
        self.start_proxy_operation_with_client_resolver(
            caller,
            code,
            chain,
            start_if_mode_default,
            should_collect_async_noted_op,
            message,
            should_collect_message,
            requested_skip_proxy,
            proxy_attribution_flags,
            proxied_attribution_flags,
            attribution_chain_id,
            register_client,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn start_proxy_operation_with_client_resolver<F>(
        &self,
        caller: AppOpsBinderCaller,
        code: u32,
        chain: &AppOpsBinderProxyRequest,
        start_if_mode_default: bool,
        should_collect_async_noted_op: bool,
        message: Option<&str>,
        should_collect_message: bool,
        requested_skip_proxy: bool,
        proxy_attribution_flags: u32,
        proxied_attribution_flags: u32,
        attribution_chain_id: i32,
        register_client: F,
    ) -> Result<AppOpsBinderResult, AppOpsBinderError>
    where
        F: FnOnce() -> Result<u64, String>,
    {
        self.verify_incoming_proxy_uid(caller, chain.proxy.uid, chain.attribution_source_trusted)?;
        self.verify_incoming_op(caller, code)?;
        if !self.is_incoming_package_valid(caller, &chain.proxy)?
            || !self.is_incoming_package_valid(caller, &chain.proxied)?
        {
            return Ok(early_result(MODE_ERRORED, code, &chain.proxied));
        }
        let caller_trusted = self.is_caller_and_attribution_trusted(
            caller,
            chain.proxy.uid,
            chain.attribution_source_trusted,
        )?;
        let skip_proxy = requested_skip_proxy && caller_trusted;
        let Some(proxy_name) = resolve_package_name(
            chain.proxy.uid,
            chain.proxy.package_name.as_deref(),
        ) else {
            return Ok(early_result(MODE_IGNORED, code, &chain.proxied));
        };
        let proxy_has_permission = self.has_permission(
            AppOpsBinderPermission::UpdateAppOpsStats,
            -1,
            chain.proxy.uid,
        )?;
        let Some(proxied_name) = resolve_package_name(
            chain.proxied.uid,
            chain.proxied.package_name.as_deref(),
        ) else {
            return Ok(early_result(MODE_IGNORED, code, &chain.proxied));
        };
        let proxied = match self.verify_package(
            caller,
            chain.proxied.uid,
            &proxied_name,
            chain.proxied.attribution_tag.as_deref(),
            Some(&proxy_name),
        ) {
            Ok(verified) => verified,
            Err(AppOpsBinderError::Security(_)) => {
                return Ok(early_result(MODE_ERRORED, code, &chain.proxied))
            }
            Err(error) => return Err(error),
        };
        let (proxy_attribution_tag, proxy_bypass) = if skip_proxy {
            // A trusted skip path never enters proxy `startOperationUnchecked`, so Android does
            // not perform proxy UID/package ownership or attribution-tag verification.
            (chain.proxy.attribution_tag.clone(), None)
        } else {
            match self.verify_package(
                caller,
                chain.proxy.uid,
                &proxy_name,
                chain.proxy.attribution_tag.as_deref(),
                None,
            ) {
                Ok(verified) => (verified.attribution_tag, verified.bypass),
                // startOperationUnchecked returns the proxy leg's result unchanged here.
                Err(AppOpsBinderError::Security(_)) => {
                    return Ok(early_result(MODE_ERRORED, code, &chain.proxy))
                }
                Err(error) => return Err(error),
            }
        };
        let proxy = AppOpsVerifiedProxyParty {
            uid: chain.proxy.uid,
            package_name: &proxy_name,
            attribution_tag: proxy_attribution_tag.as_deref(),
            app_bypass: proxy_bypass,
        };
        self.operation_owner
            .start_proxy_verified_with_client_registration(
                AppOpsProxyStartRequest {
                    code,
                    client_id: 0,
                    proxy,
                    proxied_proxy_attribution_tag: chain.proxy.attribution_tag.as_deref(),
                    proxied: proxied.party(),
                    requested_skip_proxy,
                    caller_and_attribution_trusted: caller_trusted,
                    proxy_has_update_app_ops_stats: proxy_has_permission,
                    calling_uid: caller.uid,
                    start_if_mode_default,
                    proxy_attribution_flags,
                    proxied_attribution_flags,
                    attribution_chain_id,
                    should_collect_async_noted_op,
                    message,
                    should_collect_message,
                },
                register_client,
            )
            .map(AppOpsBinderResult::from)
            .map_err(operation_error)
    }

    /// API-34 proxy finish, preserving proxy-before-proxied verification/finish ordering.
    pub fn finish_proxy_operation(
        &self,
        caller: AppOpsBinderCaller,
        client_id: u64,
        code: u32,
        chain: &AppOpsBinderProxyRequest,
        requested_skip_proxy: bool,
    ) -> Result<(), AppOpsBinderError> {
        // finishProxyOperation computes this before verifyIncomingProxyUid/verifyIncomingOp.
        let caller_trusted = self.is_caller_and_attribution_trusted(
            caller,
            chain.proxy.uid,
            chain.attribution_source_trusted,
        )?;
        let skip_proxy = requested_skip_proxy && caller_trusted;
        self.verify_incoming_proxy_uid(caller, chain.proxy.uid, chain.attribution_source_trusted)?;
        self.verify_incoming_op(caller, code)?;
        if !self.is_incoming_package_valid(caller, &chain.proxy)?
            || !self.is_incoming_package_valid(caller, &chain.proxied)?
        {
            return Ok(());
        }
        let Some(proxy_name) = resolve_package_name(
            chain.proxy.uid,
            chain.proxy.package_name.as_deref(),
        ) else {
            return Ok(());
        };
        if !skip_proxy {
            match self.verify_package(
                caller,
                chain.proxy.uid,
                &proxy_name,
                chain.proxy.attribution_tag.as_deref(),
                None,
            ) {
                Ok(proxy) => {
                    self.operation_owner
                        .finish_verified(AppOpsFinishRequest {
                            uid: proxy.uid,
                            package_name: &proxy.package_name,
                            attribution_tag: proxy.attribution_tag.as_deref(),
                            code,
                            client_id,
                        })
                        .map_err(operation_error)?;
                }
                // finishOperationUnchecked logs and ignores a proxy mismatch, then the outer
                // finishProxyOperation continues to the proxied leg.
                Err(AppOpsBinderError::Security(_)) => {}
                Err(error) => return Err(error),
            }
        }
        let Some(proxied_name) = resolve_package_name(
            chain.proxied.uid,
            chain.proxied.package_name.as_deref(),
        ) else {
            return Ok(());
        };
        let proxied = match self.verify_package(
            caller,
            chain.proxied.uid,
            &proxied_name,
            chain.proxied.attribution_tag.as_deref(),
            Some(&proxy_name),
        ) {
            Ok(verified) => verified,
            Err(AppOpsBinderError::Security(_)) => return Ok(()),
            Err(error) => return Err(error),
        };
        self.operation_owner
            .finish_verified(AppOpsFinishRequest {
                uid: proxied.uid,
                package_name: &proxied.package_name,
                attribution_tag: proxied.attribution_tag.as_deref(),
                code,
                client_id,
            })
            .map(|_| ())
            .map_err(operation_error)
    }

    /// API-34 `checkPackage`, including Package visibility and special UID names.
    pub fn check_package(
        &self,
        caller: AppOpsBinderCaller,
        uid: u32,
        package_name: &str,
    ) -> Result<i32, AppOpsBinderError> {
        self.check_package_for_calling_uid(caller.uid, uid, package_name)
    }

    /// API-34 `AppOpsManager.checkPackage` for an in-process owner which captured the checked UID
    /// from the same Binder caller before clearing identity.
    ///
    /// PackageInstaller always passes `Binder.getCallingUid()` as `uid`; checkPackage does not
    /// consume the caller PID. Keeping this as an explicit same-UID entry avoids fabricating a PID
    /// or sampling the cleared ambient Binder identity.
    pub fn check_package_for_same_uid_caller(
        &self,
        uid: u32,
        package_name: &str,
    ) -> Result<i32, AppOpsBinderError> {
        self.check_package_for_calling_uid(uid, uid, package_name)
    }

    fn check_package_for_calling_uid(
        &self,
        calling_uid: u32,
        uid: u32,
        package_name: &str,
    ) -> Result<i32, AppOpsBinderError> {
        match self.verify_package_for_calling_uid(calling_uid, uid, package_name, None, None) {
            Ok(_) => {}
            Err(AppOpsBinderError::Security(_)) => return Ok(MODE_ERRORED),
            Err(error) => return Err(error),
        }
        if resolve_special_uid(package_name) == Some(uid)
            || (self.package_exists(package_name)?
                && !self.filter_app_access(package_name, calling_uid, uid / PER_USER_RANGE)?)
        {
            Ok(MODE_ALLOWED)
        } else {
            Ok(MODE_ERRORED)
        }
    }

    /// Returns the AppOps-owned metadata consumed by PermissionPolicy for one requested op.
    /// PermissionPolicy owns permission/soft-restriction decisions; AppOps remains the sole
    /// authority for switch aliases and product-resolved default modes.
    pub fn permission_policy_op_metadata(
        &self,
        code: u32,
    ) -> Result<(u32, i32), AppOpsBinderError> {
        let switch_code = self.mode_owner.switch_code(code).map_err(owner_error)?;
        let default_mode = self.mode_owner.default_mode(code).map_err(owner_error)?;
        Ok((switch_code, default_mode))
    }

    /// Applies Binder client-token death to every nested running/paused operation.
    pub fn client_died(&self, client_id: u64) -> usize {
        self.operation_owner.client_died(client_id)
    }

    /// Whether a client token still owns any running or paused start.
    pub fn has_client(&self, client_id: u64) -> bool {
        self.operation_owner.has_client(client_id)
    }

    /// Runs transport unlink/removal only while this token is inactive at an AppOps transaction
    /// boundary, preventing a concurrent nested start from losing its death registration.
    pub fn with_inactive_client<T, F>(&self, client_id: u64, action: F) -> Option<T>
    where
        F: FnOnce() -> T,
    {
        self.operation_owner.with_inactive_client(client_id, action)
    }

    #[allow(clippy::too_many_arguments)]
    fn note_verified(
        &self,
        caller: AppOpsBinderCaller,
        code: u32,
        target: &VerifiedPackage,
        proxy: Option<AppOpsProxyInfo>,
        flags: u32,
        should_collect_async_noted_op: bool,
        message: Option<&str>,
        should_collect_message: bool,
    ) -> Result<AppOpsBinderResult, AppOpsBinderError> {
        self.operation_owner
            .note_verified(AppOpsVerifiedNote {
                uid: target.uid,
                package_name: &target.package_name,
                attribution_tag: target.attribution_tag.as_deref(),
                code,
                app_bypass: target.bypass,
                proxy,
                flags,
                should_collect_async_noted_op,
                message,
                should_collect_message,
                noting_uid: caller.uid,
            })
            .map(AppOpsBinderResult::from)
            .map_err(operation_error)
    }

    /// Resolves API-34 WATCH_APPOPS confinement before entering watcher owner locks.
    pub fn prepare_operation_watcher(
        &self,
        caller: AppOpsBinderCaller,
    ) -> Result<Option<u32>, AppOpsBinderError> {
        if self.has_permission(AppOpsBinderPermission::WatchAppOps, caller.pid, caller.uid)? {
            Ok(None)
        } else {
            Ok(Some(caller.uid))
        }
    }

    fn verify_incoming_uid(
        &self,
        caller: AppOpsBinderCaller,
        target_uid: u32,
    ) -> Result<(), AppOpsBinderError> {
        if target_uid == caller.uid
            || caller.is_in_process()
            || self.has_permission(
                AppOpsBinderPermission::UpdateAppOpsStats,
                caller.pid,
                caller.uid,
            )?
        {
            Ok(())
        } else {
            Err(AppOpsBinderError::Security(format!(
                "UID {} cannot act for AppOps UID {target_uid}",
                caller.uid
            )))
        }
    }

    fn verify_incoming_uid_signed(
        &self,
        caller: AppOpsBinderCaller,
        target_uid: i32,
    ) -> Result<u32, AppOpsBinderError> {
        if let Ok(target_uid) = u32::try_from(target_uid) {
            self.verify_incoming_uid(caller, target_uid)?;
            return Ok(target_uid);
        }
        // Preserve verifyIncomingUid's UPDATE_APP_OPS_STATS gate before the Native state rejects
        // a UID that cannot be represented by an Android uid_t.
        if !caller.is_in_process()
            && !self.has_permission(
                AppOpsBinderPermission::UpdateAppOpsStats,
                caller.pid,
                caller.uid,
            )?
        {
            return Err(AppOpsBinderError::Security(format!(
                "UID {} cannot act for AppOps UID {target_uid}",
                caller.uid
            )));
        }
        Err(AppOpsBinderError::IllegalArgument(format!(
            "UID {target_uid} must be non-negative"
        )))
    }

    fn verify_incoming_proxy_uid(
        &self,
        caller: AppOpsBinderCaller,
        proxy_uid: u32,
        attribution_source_trusted: bool,
    ) -> Result<(), AppOpsBinderError> {
        if proxy_uid == caller.uid
            || caller.is_in_process()
            || attribution_source_trusted
            || self.has_permission(
                AppOpsBinderPermission::UpdateAppOpsStats,
                caller.pid,
                caller.uid,
            )?
        {
            Ok(())
        } else {
            Err(AppOpsBinderError::Security(format!(
                "UID {} cannot submit proxy UID {proxy_uid}",
                caller.uid
            )))
        }
    }

    fn verify_incoming_op(
        &self,
        caller: AppOpsBinderCaller,
        code: u32,
    ) -> Result<(), AppOpsBinderError> {
        let restricts_read = self
            .mode_owner
            .operation_restricts_read(code)
            .map_err(|error| match error {
                AppOpsOwnerError::State(AppOpsStateError::UnknownOpCode(_)) => {
                    AppOpsBinderError::IllegalArgument(format!("Bad operation #{code}"))
                }
                other => owner_error(other),
            })?;
        if restricts_read
            && !self.has_permission(AppOpsBinderPermission::ManageAppOps, caller.pid, caller.uid)?
        {
            return Err(AppOpsBinderError::Security(format!(
                "UID {} cannot read restricted AppOp {code}",
                caller.uid
            )));
        }
        Ok(())
    }

    fn verify_incoming_op_signed(
        &self,
        caller: AppOpsBinderCaller,
        code: i32,
    ) -> Result<u32, AppOpsBinderError> {
        let code = u32::try_from(code)
            .map_err(|_| AppOpsBinderError::IllegalArgument(format!("Bad operation #{code}")))?;
        self.verify_incoming_op(caller, code)?;
        Ok(code)
    }

    fn enforce_system_uid(
        &self,
        caller: AppOpsBinderCaller,
        function: &str,
    ) -> Result<(), AppOpsBinderError> {
        if caller.uid == SYSTEM_UID {
            Ok(())
        } else {
            Err(AppOpsBinderError::Security(format!(
                "{function} must be called by the system"
            )))
        }
    }

    fn enforce_manage_app_ops_modes(
        &self,
        caller: AppOpsBinderCaller,
        target_uid: Option<u32>,
    ) -> Result<(), AppOpsBinderError> {
        if caller.is_in_process() {
            return Ok(());
        }
        let calling_user_id = caller.uid / PER_USER_RANGE;
        if lock_authority(&self.profile_owners)
            .get(&calling_user_id)
            .copied()
            == Some(caller.uid)
            && target_uid.map(|uid| uid / PER_USER_RANGE) == Some(calling_user_id)
        {
            return Ok(());
        }
        self.enforce_permission(
            caller,
            AppOpsBinderPermission::ManageAppOpsModes,
            "AppOps mode mutation requires android.permission.MANAGE_APP_OPS_MODES",
        )
    }

    fn enforce_manage_appops(
        &self,
        caller: AppOpsBinderCaller,
        function: &str,
    ) -> Result<(), AppOpsBinderError> {
        self.enforce_permission(
            caller,
            AppOpsBinderPermission::ManageAppOps,
            &format!("{function} requires android.permission.MANAGE_APPOPS"),
        )
    }

    fn enforce_permission(
        &self,
        caller: AppOpsBinderCaller,
        permission: AppOpsBinderPermission,
        message: &str,
    ) -> Result<(), AppOpsBinderError> {
        if self.has_permission(permission, caller.pid, caller.uid)? {
            Ok(())
        } else {
            Err(AppOpsBinderError::Security(message.to_owned()))
        }
    }

    fn management(&self) -> Result<Arc<dyn AppOpsManagementEnvironment>, AppOpsBinderError> {
        self.management.clone().ok_or_else(|| {
            AppOpsBinderError::Environment(
                "AppOps management owner projections are not attached".to_owned(),
            )
        })
    }

    fn historical_registry(
        &self,
    ) -> Result<Arc<AppOpsHistoricalRegistryAuthority>, AppOpsBinderError> {
        self.historical_registry.clone().ok_or_else(|| {
            AppOpsBinderError::Owner("AppOps HistoricalRegistry is not attached".to_owned())
        })
    }

    fn runtime_sampling(&self) -> Result<Arc<AppOpsRuntimeSampling>, AppOpsBinderError> {
        self.runtime_sampling.clone().ok_or_else(|| {
            AppOpsBinderError::Owner("AppOps runtime sampling authority is not attached".to_owned())
        })
    }

    fn resolve_restriction_users(&self, user_handle: i32) -> Result<Vec<i32>, AppOpsBinderError> {
        if user_handle != USER_ALL {
            return Ok(vec![user_handle]);
        }
        self.environment
            .all_user_ids()
            .map_err(|error| AppOpsBinderError::Thrown(Arc::new(error)))
    }

    fn default_mode(&self, code: u32) -> Result<i32, AppOpsBinderError> {
        self.mode_owner
            .default_mode(code)
            .map_err(|error| match error {
                AppOpsOwnerError::State(AppOpsStateError::UnknownOpCode(_)) => {
                    AppOpsBinderError::IllegalArgument(format!("Bad operation #{code}"))
                }
                other => owner_error(other),
            })
    }

    /// Validates an AppOpsManagerInternal mode mutation without applying a Binder caller's
    /// restricted-read permission gate.  The LocalService itself is the trusted owner boundary.
    fn internal_mode_switch(&self, code: u32) -> Result<u32, AppOpsBinderError> {
        self.mode_owner
            .switch_code(code)
            .map_err(|error| match error {
                AppOpsOwnerError::State(AppOpsStateError::UnknownOpCode(_)) => {
                    AppOpsBinderError::IllegalArgument(format!("Bad operation #{code}"))
                }
                other => owner_error(other),
            })
    }

    fn is_incoming_package_valid(
        &self,
        caller: AppOpsBinderCaller,
        target: &AppOpsBinderTarget,
    ) -> Result<bool, AppOpsBinderError> {
        let Some(package_name) = target.package_name.as_deref() else {
            return Ok(true);
        };
        if is_special_package(caller.uid, Some(package_name)) {
            return Ok(true);
        }
        if !self.package_exists(package_name)? {
            return Ok(false);
        }
        Ok(!self.filter_app_access(package_name, caller.uid, target.uid / PER_USER_RANGE)?)
    }

    fn verify_package(
        &self,
        caller: AppOpsBinderCaller,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        proxy_package_name: Option<&str>,
    ) -> Result<VerifiedPackage, AppOpsBinderError> {
        self.verify_package_for_calling_uid(
            caller.uid,
            uid,
            package_name,
            attribution_tag,
            proxy_package_name,
        )
    }

    fn verify_package_for_calling_uid(
        &self,
        calling_uid: u32,
        uid: u32,
        package_name: &str,
        attribution_tag: Option<&str>,
        proxy_package_name: Option<&str>,
    ) -> Result<VerifiedPackage, AppOpsBinderError> {
        if uid == ROOT_UID {
            return Ok(VerifiedPackage {
                uid,
                package_name: "root".to_owned(),
                attribution_tag: attribution_tag.map(str::to_owned),
                bypass: None,
                suspended: false,
            });
        }

        // The original Context/PackageManager query precedes both special-UID resolution
        // and clearCallingIdentity. Keep this separate from the later PMI snapshot read.
        // Remaining closure: use this same Manager's public UID query and its original
        // NameNotFound catch instead of deriving the effective UID from package facts below.
        let supplemental = if is_sdk_sandbox_uid(uid) {
            self.environment.sdk_sandbox_package_name().map_err(AppOpsBinderError::Environment)?
        } else { None };
        let app_id = uid % PER_USER_RANGE;
        let special_app_id = if package_name == "com.android.shell" {
            Some(SHELL_UID)
        } else {
            resolve_special_uid(package_name)
        };
        if let Some(package_app_id) = special_app_id {
            if package_app_id != app_id {
                return Err(package_mismatch(calling_uid, uid, package_name));
            }
            return Ok(VerifiedPackage {
                uid,
                package_name: package_name.to_owned(),
                attribution_tag: attribution_tag.map(str::to_owned),
                bypass: Some(AppOpsRestrictionBypass {
                    system_uid: false,
                    privileged: true,
                    record_audio_restriction_except: true,
                }),
                suspended: false,
            });
        }

        let user_id = uid / PER_USER_RANGE;
        let _identity = ClearedCallingIdentity::clear();
        let facts = self
            .environment
            .package_facts(package_name, user_id)
            .map_err(AppOpsBinderError::Environment)?;
        let mut expected_uid = uid;
        if is_sdk_sandbox_uid(uid) && supplemental.as_deref() == Some(package_name) {
            if let Some(facts) = &facts {
                expected_uid = compose_uid(user_id, facts.app_id)?;
            }
        }
        let Some(facts) = facts else {
            return Err(package_mismatch(calling_uid, uid, package_name));
        };
        let package_uid = compose_uid(user_id, facts.app_id)?;
        if package_uid != expected_uid {
            return Err(package_mismatch(calling_uid, uid, package_name));
        }

        let mut attribution_valid = attribution_tag.is_none()
            || attribution_tag
                .map(|tag| facts.attribution_tags.contains(tag))
                .unwrap_or(false);
        if !attribution_valid {
            if let Some(proxy_package_name) = proxy_package_name {
                attribution_valid = self
                    .environment
                    .package_attribution_tags(proxy_package_name)
                    .map_err(AppOpsBinderError::Environment)?
                    .map(|proxy| {
                        attribution_tag
                            .map(|tag| proxy.contains(tag))
                            .unwrap_or(true)
                    })
                    .unwrap_or(false);
            }
            // Original compatibility reporting still runs when the proxy declared the tag.
            if !self
                    .environment
                    .enforce_valid_attribution_tag(package_name, user_id, calling_uid)
                    .map_err(AppOpsBinderError::Environment)?
            {
                attribution_valid = true;
            }
        }

        Ok(VerifiedPackage {
            uid,
            package_name: package_name.to_owned(),
            attribution_tag: attribution_valid
                .then(|| attribution_tag.map(str::to_owned))
                .flatten(),
            bypass: Some(AppOpsRestrictionBypass {
                system_uid: facts.app_id == SYSTEM_UID,
                privileged: facts.privileged,
                record_audio_restriction_except: facts.record_audio_restriction_exempt,
            }),
            suspended: facts.suspended,
        })
    }

    fn is_caller_and_attribution_trusted(
        &self,
        caller: AppOpsBinderCaller,
        proxy_uid: u32,
        attribution_source_trusted: bool,
    ) -> Result<bool, AppOpsBinderError> {
        Ok((proxy_uid != caller.uid && attribution_source_trusted)
            || self.has_permission(
                AppOpsBinderPermission::UpdateAppOpsStats,
                caller.pid,
                caller.uid,
            )?)
    }

    fn package_exists(&self, package_name: &str) -> Result<bool, AppOpsBinderError> {
        self.environment
            .package_exists(package_name)
            .map_err(AppOpsBinderError::Environment)
    }

    fn filter_app_access(
        &self,
        package_name: &str,
        calling_uid: u32,
        user_id: u32,
    ) -> Result<bool, AppOpsBinderError> {
        self.environment
            .filter_app_access(package_name, calling_uid, user_id)
            .map_err(AppOpsBinderError::Environment)
    }

    fn has_permission(
        &self,
        permission: AppOpsBinderPermission,
        pid: i32,
        uid: u32,
    ) -> Result<bool, AppOpsBinderError> {
        self.environment
            .has_permission(permission, pid, uid)
            .map_err(AppOpsBinderError::Environment)
    }
}

fn compose_uid(user_id: u32, app_id: u32) -> Result<u32, AppOpsBinderError> {
    user_id
        .checked_mul(PER_USER_RANGE)
        .and_then(|base| base.checked_add(app_id))
        .ok_or_else(|| AppOpsBinderError::IllegalArgument("Android UID overflow".to_owned()))
}

fn is_sdk_sandbox_uid(uid: u32) -> bool {
    matches!(
        uid % PER_USER_RANGE,
        FIRST_SDK_SANDBOX_APP_ID..=LAST_SDK_SANDBOX_APP_ID
    )
}

fn resolve_special_uid(package_name: &str) -> Option<u32> {
    match package_name {
        "root" => Some(ROOT_UID),
        "shell" | "dumpstate" => Some(SHELL_UID),
        "media" => Some(MEDIA_UID),
        "audioserver" => Some(AUDIOSERVER_UID),
        "cameraserver" => Some(CAMERASERVER_UID),
        _ => None,
    }
}

fn resolve_package_name(uid: u32, package_name: Option<&str>) -> Option<String> {
    Some(match uid {
        ROOT_UID => "root".to_owned(),
        SHELL_UID => "com.android.shell".to_owned(),
        MEDIA_UID => "media".to_owned(),
        AUDIOSERVER_UID => "audioserver".to_owned(),
        CAMERASERVER_UID => "cameraserver".to_owned(),
        SYSTEM_UID if package_name.is_none() => "android".to_owned(),
        _ => package_name?.to_owned(),
    })
}

fn is_special_package(calling_uid: u32, package_name: Option<&str>) -> bool {
    let Some(resolved) = resolve_package_name(calling_uid, package_name) else {
        return false;
    };
    calling_uid == SYSTEM_UID || resolve_special_uid(&resolved).is_some()
}

fn package_mismatch(calling_uid: u32, uid: u32, package_name: &str) -> AppOpsBinderError {
    AppOpsBinderError::Security(format!(
        "Bad call made by uid {calling_uid}: package {package_name:?} does not belong to uid {uid}"
    ))
}

fn early_result(mode: i32, code: u32, target: &AppOpsBinderTarget) -> AppOpsBinderResult {
    early_result_with_mode(mode, code, target)
}

fn early_result_with_mode(mode: i32, code: u32, target: &AppOpsBinderTarget) -> AppOpsBinderResult {
    AppOpsBinderResult {
        mode,
        code,
        attribution_tag: target.attribution_tag.clone(),
        package_name: target.package_name.clone(),
    }
}

fn owner_error(error: AppOpsOwnerError) -> AppOpsBinderError {
    match error {
        AppOpsOwnerError::State(AppOpsStateError::UnknownOpCode(code)) => {
            AppOpsBinderError::IllegalArgument(format!("Bad operation #{code}"))
        }
        other => AppOpsBinderError::Owner(other.to_string()),
    }
}

fn operation_error(error: AppOpsOperationError) -> AppOpsBinderError {
    match error {
        AppOpsOperationError::Thrown(error) => AppOpsBinderError::Thrown(error),
        other => AppOpsBinderError::Owner(other.to_string()),
    }
}

fn operation_watcher_error(error: AppOpsOperationWatcherError) -> AppOpsBinderError {
    AppOpsBinderError::IllegalArgument(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{
        AppOpsActivityManagerQueue, AppOpsAsyncNotedOps, AppOpsModeAuthority,
        AppOpsModeWatcherEnvironment, AppOpsModeWatchers, AppOpsOperationWatcherEnvironment,
        AppOpsOperationWatchers, AppOpsUidStateEnvironment, AppOpsUidStateSettleTimes,
        SystemAppOpsOperationClock, ATTRIBUTION_CHAIN_ID_NONE, ATTRIBUTION_FLAG_TRUSTED,
    };
    use crate::native_appops_state::{AppOpCatalog, AppOpsFiles, AppOpsState, MODE_DEFAULT, NUM_OPS};
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Mutex, MutexGuard};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[derive(Default)]
    struct RuntimeEnvironment;

    impl AppOpsUidStateEnvironment for RuntimeEnvironment {
        fn is_pending_top_uid(&self, _uid: u32) -> bool {
            false
        }

        fn is_temp_allowlisted_for_fgs_while_in_use(&self, _uid: u32) -> bool {
            false
        }
    }

    impl AppOpsModeWatcherEnvironment for RuntimeEnvironment {
        fn packages_for_uid(&self, _uid: u32) -> Result<Vec<String>, String> {
            Ok(Vec::new())
        }

        fn may_read_restricted_op(&self, _calling_pid: i32, _calling_uid: u32) -> bool {
            true
        }
    }

    impl AppOpsOperationWatcherEnvironment for RuntimeEnvironment {
        fn may_read_restricted_op(&self, _calling_pid: i32, _calling_uid: u32) -> bool {
            true
        }
    }

    impl super::super::AppOpsRuntimeMessageCollector for RuntimeEnvironment {
        fn report_async_runtime_access_message(
            &self,
            _uid: u32,
            _package_name: &str,
            _code: u32,
            _attribution_tag: Option<&str>,
            _message: &str,
        ) {
        }
    }

    #[derive(Default)]
    struct BinderEnvironment {
        packages: Mutex<BTreeMap<(u32, String), AppOpsPackageFacts>>,
        hidden: Mutex<BTreeSet<(u32, u32, String)>>,
        permissions: Mutex<BTreeSet<(AppOpsBinderPermission, i32, u32)>>,
        sdk_sandbox_package: Mutex<Option<String>>,
        enforce_attribution: Mutex<bool>,
        package_fact_queries: AtomicUsize,
        attribution_compat_queries: AtomicUsize,
        instrumentation_sources: Arc<Mutex<BTreeMap<u32, u32>>>,
        ami_unavailable: Mutex<bool>,
        ami_lookups: AtomicUsize,
        permission_controller_app_id: Arc<Mutex<Option<u32>>>,
        controller_user_uids: Arc<Mutex<BTreeMap<i32, Option<i32>>>>,
        user_ids: Mutex<Vec<i32>>,
        reject_user_query: Mutex<bool>,
    }

    struct TestPackageManager(Arc<Mutex<Option<u32>>>, Arc<Mutex<BTreeMap<i32, Option<i32>>>>);
    impl AppOpsPackageManager for TestPackageManager {
        fn permission_controller_package_name(&self) -> binder::Result<String> {
            Ok("permission.controller".to_owned())
        }
        fn package_uid_for_user(&self, _: &str, user: i32) -> binder::Result<Option<i32>> {
            if let Some(uid) = lock(&self.1).get(&user) { return Ok(*uid); }
            Ok(lock(&self.0).map(|app_id| user.wrapping_mul(PER_USER_RANGE as i32).wrapping_add(app_id as i32)))
        }
    }

    impl BinderEnvironment {
        fn add_package(&self, user_id: u32, package_name: &str, app_id: u32, tags: &[&str]) {
            lock(&self.packages).insert(
                (user_id, package_name.to_owned()),
                AppOpsPackageFacts {
                    app_id,
                    attribution_tags: tags.iter().map(|tag| (*tag).to_owned()).collect(),
                    privileged: false,
                    record_audio_restriction_exempt: false,
                    suspended: false,
                },
            );
        }

        fn grant(&self, permission: AppOpsBinderPermission, pid: i32, uid: u32) {
            lock(&self.permissions).insert((permission, pid, uid));
        }
    }

    impl AppOpsBinderEnvironment for BinderEnvironment {
        fn context_check_permission(&self, permission: &str, pid: i32, uid: i32) -> binder::Result<i32> {
            let permission = match permission {
                "android.permission.GET_HISTORICAL_APP_OPS_STATS" => AppOpsBinderPermission::GetHistoricalAppOpsStats,
                "android.permission.GET_APP_OPS_STATS" => AppOpsBinderPermission::GetAppOpsStats,
                "android.permission.MANAGE_APPOPS" => AppOpsBinderPermission::ManageAppOps,
                _ => panic!("unexpected historical permission"),
            };
            Ok(if lock(&self.permissions).contains(&(permission, pid, uid as u32)) { 0 } else { -1 })
        }
        fn context_enforce_permission(&self, permission: &str, pid: i32, uid: i32, message: &str) -> binder::Result<()> {
            if self.context_check_permission(permission, pid, uid)? == 0 { return Ok(()); }
            Err(binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                Some(&format!("{message}: uid {uid} does not have {permission}."))))
        }
        fn package_exists(&self, package_name: &str) -> Result<bool, String> {
            Ok(lock(&self.packages)
                .keys()
                .any(|(_, candidate)| candidate == package_name))
        }

        fn filter_app_access(
            &self,
            package_name: &str,
            calling_uid: u32,
            user_id: u32,
        ) -> Result<bool, String> {
            Ok(lock(&self.hidden).contains(&(calling_uid, user_id, package_name.to_owned())))
        }

        fn package_facts(
            &self,
            package_name: &str,
            user_id: u32,
        ) -> Result<Option<AppOpsPackageFacts>, String> {
            self.package_fact_queries.fetch_add(1, Ordering::Relaxed);
            Ok(lock(&self.packages)
                .get(&(user_id, package_name.to_owned()))
                .cloned())
        }

        fn package_attribution_tags(&self, package_name: &str)
            -> Result<Option<BTreeSet<String>>, String> {
            Ok(lock(&self.packages).iter().find(|((_, name), _)| name == package_name)
                .map(|(_, facts)| facts.attribution_tags.clone()))
        }

        fn sdk_sandbox_package_name(&self) -> Result<Option<String>, String> {
            Ok(lock(&self.sdk_sandbox_package).clone())
        }

        fn enforce_valid_attribution_tag(
            &self,
            _package_name: &str,
            _user_id: u32,
            _calling_uid: u32,
        ) -> Result<bool, String> {
            self.attribution_compat_queries.fetch_add(1, Ordering::Relaxed);
            Ok(*lock(&self.enforce_attribution))
        }

        fn has_permission(
            &self,
            permission: AppOpsBinderPermission,
            pid: i32,
            uid: u32,
        ) -> Result<bool, String> {
            Ok(lock(&self.permissions).contains(&(permission, pid, uid)))
        }

        fn activity_manager_internal(&self) -> Option<AppOpsInstrumentationQuery> {
            self.ami_lookups.fetch_add(1, Ordering::SeqCst);
            if *lock(&self.ami_unavailable) { return None; }
            let sources = self.instrumentation_sources.clone();
            Some(Arc::new(move |uid| lock(&sources).get(&(uid as u32)).map_or(-1, |source| *source as i32)))
        }

        fn package_manager(&self) -> binder::Result<Option<Arc<dyn AppOpsPackageManager>>> {
            Ok(Some(Arc::new(TestPackageManager(self.permission_controller_app_id.clone(), self.controller_user_uids.clone()))))
        }

        fn indicator_exempted_packages(&self) -> Result<BTreeSet<String>, String> {
            Ok(BTreeSet::new())
        }

        fn all_user_ids(&self) -> binder::Result<Vec<i32>> {
            if *lock(&self.reject_user_query) {
                return Err(binder::Status::new_exception_str(binder::ExceptionCode::SECURITY,
                    Some("UserManager getUsers denied")));
            }
            Ok(lock(&self.user_ids).clone())
        }

        fn permission_collects_notes(&self, _permission_name: &str) -> Result<bool, String> {
            Ok(false)
        }
    }

    struct Fixture {
        authority: AppOpsBinderAuthority,
        mode_owner: AppOpsModeOwner,
        operation_owner: Arc<AppOpsOperationOwner>,
        _queue: AppOpsActivityManagerQueue,
    }

    fn fixture_with_handler(
        environment: Arc<BinderEnvironment>,
        activity_manager_handler: Option<native_handler_runtime::Handler>,
    ) -> Fixture {
        let catalog = AppOpCatalog::api34(MODE_DEFAULT).unwrap();
        let queue = if let Some(handler) = activity_manager_handler {
            AppOpsActivityManagerQueue::attach_handler(handler, Arc::new(|| Ok(())))
        } else {
            AppOpsActivityManagerQueue::attach_current_thread(Arc::new(|| Ok(()))).unwrap()
        };
        let runtime_environment = Arc::new(RuntimeEnvironment);
        let mode_watchers = AppOpsModeWatchers::attach(
            queue.handle(),
            catalog.clone(),
            runtime_environment.clone(),
        )
        .unwrap();
        let operation_watchers = AppOpsOperationWatchers::attach(
            queue.handle(),
            catalog.clone(),
            runtime_environment.clone(),
        )
        .unwrap();
        let uid_state_tracker = AppOpsUidStateTracker::attach(
            queue.handle(),
            runtime_environment.clone(),
            AppOpsUidStateSettleTimes::default(),
        )
        .unwrap();
        let restrictions = Arc::new(AppOpsRestrictionAuthority::new_with_mode_watchers(
            catalog.clone(),
            mode_watchers.clone(),
        ));
        let files = AppOpsFiles::new(temporary_file("modes"));
        let mode_authority = AppOpsModeAuthority::new(AppOpsState::default(), files, catalog);
        let mode_owner = AppOpsModeOwner::new_with_mode_watchers(
            mode_authority,
            queue.handle(),
            mode_watchers.clone(),
        );
        let async_noted = Arc::new(AppOpsAsyncNotedOps::new(runtime_environment));
        let operation_owner = AppOpsOperationOwner::attach(
            queue.handle(),
            mode_owner.clone(),
            restrictions.clone(),
            uid_state_tracker.clone(),
            operation_watchers,
            async_noted,
            Arc::new(SystemAppOpsOperationClock::new()),
        )
        .unwrap();
        let audio_restrictions = Arc::new(AppOpsAudioRestrictions::new(mode_watchers));
        let authority = AppOpsBinderAuthority::new(
            mode_owner.clone(),
            operation_owner.clone(),
            restrictions,
            uid_state_tracker,
            audio_restrictions,
            environment,
        );
        Fixture {
            authority,
            mode_owner,
            operation_owner,
            _queue: queue,
        }
    }

    fn fixture(environment: Arc<BinderEnvironment>) -> Fixture {
        fixture_with_handler(environment, None)
    }

    fn caller(uid: u32) -> AppOpsBinderCaller {
        AppOpsBinderCaller {
            uid,
            pid: 222,
            service_pid: 999,
        }
    }

    fn target(uid: u32, package_name: &str, tag: Option<&str>) -> AppOpsBinderTarget {
        AppOpsBinderTarget {
            uid,
            package_name: Some(package_name.to_owned()),
            attribution_tag: tag.map(str::to_owned),
        }
    }

    #[test]
    fn binder_uid_restricted_read_visibility_and_package_mismatch_follow_aosp_paths() {
        const OP_ACCESS_RESTRICTED_SETTINGS: u32 = 119;

        let environment = Arc::new(BinderEnvironment::default());
        environment.add_package(0, "com.self", 12_345, &["camera"]);
        environment.add_package(0, "com.other", 12_346, &[]);
        *lock(&environment.enforce_attribution) = true;
        let fixture = fixture(environment.clone());

        let noted = fixture
            .authority
            .note_operation(
                caller(12_345),
                OP_CAMERA,
                &target(12_345, "com.self", Some("camera")),
                false,
                "camera",
                false,
            )
            .unwrap();
        assert_eq!(noted.mode, MODE_ALLOWED);
        assert_eq!(noted.attribution_tag.as_deref(), Some("camera"));

        assert!(matches!(
            fixture.authority.note_operation(
                caller(12_345),
                OP_CAMERA,
                &target(12_346, "com.other", None),
                false,
                "cross uid",
                false,
            ),
            Err(AppOpsBinderError::Security(_))
        ));

        // checkOperation does not run verifyIncomingUid, but catches package mismatch and returns
        // the requested op default.
        assert_eq!(
            fixture
                .authority
                .check_operation(
                    caller(12_345),
                    24,
                    &target(12_345, "com.other", None),
                    false,
                )
                .unwrap(),
            MODE_DEFAULT
        );
        lock(&environment.hidden).insert((12_345, 0, "com.other".to_owned()));
        assert_eq!(
            fixture
                .authority
                .note_operation(
                    caller(12_345),
                    OP_CAMERA,
                    &target(12_345, "com.other", None),
                    false,
                    "hidden",
                    false,
                )
                .unwrap()
                .mode,
            MODE_ERRORED
        );

        assert!(matches!(
            fixture.authority.check_operation(
                caller(12_345),
                OP_ACCESS_RESTRICTED_SETTINGS,
                &target(12_345, "com.self", None),
                false,
            ),
            Err(AppOpsBinderError::Security(_))
        ));
        environment.grant(AppOpsBinderPermission::ManageAppOps, 222, 12_345);
        assert!(fixture
            .authority
            .check_operation(
                caller(12_345),
                OP_ACCESS_RESTRICTED_SETTINGS,
                &target(12_345, "com.self", None),
                false,
            )
            .is_ok());
    }

    #[test]
    fn check_package_preserves_uid_mapping_visibility_and_special_uid_semantics() {
        let environment = Arc::new(BinderEnvironment::default());
        environment.add_package(0, "com.client", 12_345, &[]);
        environment.add_package(1, "com.client", 12_345, &[]);
        environment.add_package(0, "com.android.shell", SHELL_UID, &[]);
        let fixture = fixture(environment.clone());

        assert_eq!(
            fixture
                .authority
                .check_package(caller(SYSTEM_UID), 12_345, "com.client")
                .unwrap(),
            MODE_ALLOWED
        );
        assert_eq!(
            fixture
                .authority
                .check_package(caller(SYSTEM_UID), 12_346, "com.client")
                .unwrap(),
            MODE_ERRORED
        );
        assert_eq!(
            fixture
                .authority
                .check_package(caller(SYSTEM_UID), 99_001, "com.client")
                .unwrap(),
            MODE_ERRORED
        );
        assert_eq!(
            fixture
                .authority
                .check_package(caller(SYSTEM_UID), SHELL_UID, "shell")
                .unwrap(),
            MODE_ALLOWED
        );
        assert_eq!(
            fixture
                .authority
                .check_package(caller(SYSTEM_UID), SHELL_UID, "com.android.shell")
                .unwrap(),
            MODE_ALLOWED
        );
        // Resolvable special names compare their full UID only after verifyAndGetBypass compares
        // appIds, so a user-shifted shell appId is rejected by checkPackage.
        assert_eq!(
            fixture
                .authority
                .check_package(caller(SYSTEM_UID), PER_USER_RANGE + SHELL_UID, "shell")
                .unwrap(),
            MODE_ERRORED
        );

        lock(&environment.hidden).insert((12_000, 0, "com.client".to_owned()));
        assert_eq!(
            fixture
                .authority
                .check_package(caller(12_000), 12_345, "com.client")
                .unwrap(),
            MODE_ERRORED
        );
        // Package visibility uses the target UID's user and the incoming Binder caller.
        assert_eq!(
            fixture
                .authority
                .check_package(caller(12_000), PER_USER_RANGE + 12_345, "com.client",)
                .unwrap(),
            MODE_ALLOWED
        );
    }

    #[test]
    fn check_package_maps_sdk_sandbox_only_to_package_owners_supplemental_package() {
        let environment = Arc::new(BinderEnvironment::default());
        environment.add_package(0, "com.android.sdksandbox", 10_107, &[]);
        environment.add_package(0, "com.client", 10_123, &[]);
        *lock(&environment.sdk_sandbox_package) = Some("com.android.sdksandbox".to_owned());
        let fixture = fixture(environment);

        assert_eq!(
            fixture
                .authority
                .check_package(caller(SYSTEM_UID), 20_123, "com.android.sdksandbox",),
            Ok(MODE_ALLOWED)
        );
        assert_eq!(
            fixture
                .authority
                .check_package(caller(SYSTEM_UID), 20_123, "com.client"),
            Ok(MODE_ERRORED)
        );
    }

    #[test]
    fn attribution_compat_and_proxy_manifest_fallback_canonicalize_exactly() {
        let environment = Arc::new(BinderEnvironment::default());
        environment.add_package(0, "com.proxy", 12_345, &["delegated"]);
        environment.add_package(0, "com.target", 12_346, &["own"]);
        *lock(&environment.enforce_attribution) = true;
        let fixture = fixture(environment.clone());

        let direct = fixture
            .authority
            .note_operation(
                caller(12_345),
                OP_CAMERA,
                &target(12_345, "com.proxy", Some("invalid")),
                false,
                "invalid",
                false,
            )
            .unwrap();
        assert_eq!(direct.attribution_tag, None);

        *lock(&environment.enforce_attribution) = false;
        let legacy = fixture
            .authority
            .note_operation(
                caller(12_345),
                OP_CAMERA,
                &target(12_345, "com.proxy", Some("legacy")),
                false,
                "legacy",
                false,
            )
            .unwrap();
        assert_eq!(legacy.attribution_tag.as_deref(), Some("legacy"));

        *lock(&environment.enforce_attribution) = true;
        let chain = AppOpsBinderProxyRequest {
            proxy: target(12_345, "com.proxy", None),
            proxied: target(12_346, "com.target", Some("delegated")),
            attribution_source_trusted: false,
        };
        let proxied = fixture
            .authority
            .note_proxy_operation(
                caller(12_345),
                OP_CAMERA,
                &chain,
                false,
                Some("proxy note"),
                false,
                false,
            )
            .unwrap();
        assert_eq!(proxied.mode, MODE_ALLOWED);
        assert_eq!(proxied.attribution_tag.as_deref(), Some("delegated"));
        // Two direct notes above, then proxy and proxied verification; no extra bypass
        // query for the proxy fallback. All three invalid own-package tags report compat.
        assert_eq!(environment.package_fact_queries.load(Ordering::Relaxed), 4);
        assert_eq!(environment.attribution_compat_queries.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn proxy_note_records_proxy_before_late_proxied_ownership_failure() {
        let environment = Arc::new(BinderEnvironment::default());
        environment.add_package(0, "com.proxy", 12_345, &[]);
        // Exists for incoming-package validation but deliberately belongs to another UID.
        environment.add_package(0, "com.target", 12_399, &[]);
        *lock(&environment.enforce_attribution) = true;
        let fixture = fixture(environment);
        let chain = AppOpsBinderProxyRequest {
            proxy: target(12_345, "com.proxy", None),
            proxied: target(12_346, "com.target", None),
            attribution_source_trusted: false,
        };

        let result = fixture
            .authority
            .note_proxy_operation(
                caller(12_345),
                OP_CAMERA,
                &chain,
                false,
                Some("late mismatch"),
                false,
                false,
            )
            .unwrap();
        assert_eq!(result.mode, MODE_ERRORED);
        assert!(fixture
            .operation_owner
            .snapshot(12_345, "com.proxy", OP_CAMERA, None)
            .is_some());
        assert!(fixture
            .operation_owner
            .snapshot(12_346, "com.target", OP_CAMERA, None)
            .is_none());
    }

    #[test]
    fn special_and_sdk_sandbox_uid_resolution_matches_android() {
        let root_environment = Arc::new(BinderEnvironment::default());
        let root_fixture = fixture(root_environment);
        let result = root_fixture
            .authority
            .note_operation(
                caller(ROOT_UID),
                OP_CAMERA,
                &target(ROOT_UID, "ignored.input", Some("any")),
                false,
                "root",
                false,
            )
            .unwrap();
        assert_eq!(result.package_name.as_deref(), Some("root"));
        assert_eq!(result.attribution_tag.as_deref(), Some("any"));

        let environment = Arc::new(BinderEnvironment::default());
        environment.add_package(0, "com.android.sdksandbox", 10_107, &[]);
        *lock(&environment.sdk_sandbox_package) = Some("com.android.sdksandbox".to_owned());
        *lock(&environment.enforce_attribution) = true;
        let sandbox_fixture =
            fixture_with_handler(environment, Some(root_fixture._queue.owner_handler()));
        let result = sandbox_fixture
            .authority
            .note_operation(
                caller(20_123),
                OP_CAMERA,
                &target(20_123, "com.android.sdksandbox", None),
                false,
                "sandbox",
                false,
            )
            .unwrap();
        assert_eq!(result.mode, MODE_ALLOWED);
        assert_eq!(
            result.package_name.as_deref(),
            Some("com.android.sdksandbox")
        );
    }

    #[test]
    fn special_start_prerequisite_and_binder_client_death_are_owner_atomic() {
        let environment = Arc::new(BinderEnvironment::default());
        environment.add_package(0, "com.self", 12_345, &[]);
        *lock(&environment.enforce_attribution) = true;
        let fixture = fixture(environment);
        fixture
            .mode_owner
            .set_uid_mode(12_345, OP_RECORD_AUDIO, MODE_IGNORED)
            .unwrap();
        let request = target(12_345, "com.self", None);
        let denied = fixture
            .authority
            .start_operation(
                caller(12_345),
                77,
                OP_RECORD_AUDIO_HOTWORD,
                &request,
                false,
                false,
                Some("hotword"),
                false,
                0,
                ATTRIBUTION_CHAIN_ID_NONE,
            )
            .unwrap();
        assert_eq!(denied.mode, MODE_IGNORED);
        assert!(fixture
            .operation_owner
            .snapshot(12_345, "com.self", OP_RECORD_AUDIO_HOTWORD, None)
            .is_none());

        fixture
            .mode_owner
            .set_uid_mode(12_345, OP_RECORD_AUDIO, MODE_ALLOWED)
            .unwrap();
        for _ in 0..2 {
            assert_eq!(
                fixture
                    .authority
                    .start_operation(
                        caller(12_345),
                        88,
                        OP_CAMERA,
                        &request,
                        false,
                        false,
                        Some("camera"),
                        false,
                        ATTRIBUTION_FLAG_TRUSTED,
                        9,
                    )
                    .unwrap()
                    .mode,
                MODE_ALLOWED
            );
        }
        assert_eq!(
            fixture
                .operation_owner
                .snapshot(12_345, "com.self", OP_CAMERA, None)
                .unwrap()
                .unfinished_starts,
            2
        );
        assert_eq!(fixture.authority.client_died(88), 1);
        let snapshot = fixture
            .operation_owner
            .snapshot(12_345, "com.self", OP_CAMERA, None)
            .unwrap();
        assert_eq!(snapshot.running_clients, 0);
        assert_eq!(snapshot.unfinished_starts, 0);
    }

    #[test]
    fn binder_client_link_runs_only_at_successful_event_creation_boundary() {
        let environment = Arc::new(BinderEnvironment::default());
        environment.add_package(0, "com.self", 12_345, &[]);
        *lock(&environment.enforce_attribution) = true;
        let fixture = fixture(environment);
        let request = target(12_345, "com.self", None);
        let registrations = Arc::new(AtomicUsize::new(0));

        fixture
            .mode_owner
            .set_uid_mode(12_345, OP_CAMERA, MODE_IGNORED)
            .unwrap();
        let denied_registrations = registrations.clone();
        assert_eq!(
            fixture
                .authority
                .start_operation_with_client_registration(
                    caller(12_345),
                    OP_CAMERA,
                    &request,
                    false,
                    false,
                    Some("denied"),
                    false,
                    0,
                    ATTRIBUTION_CHAIN_ID_NONE,
                    move || {
                        denied_registrations.fetch_add(1, Ordering::SeqCst);
                        Ok(90)
                    },
                )
                .unwrap()
                .mode,
            MODE_IGNORED
        );
        assert_eq!(registrations.load(Ordering::SeqCst), 0);

        fixture
            .mode_owner
            .set_uid_mode(12_345, OP_CAMERA, MODE_ALLOWED)
            .unwrap();
        let failed_registrations = registrations.clone();
        assert!(matches!(
            fixture.authority.start_operation_with_client_registration(
                caller(12_345),
                OP_CAMERA,
                &request,
                false,
                false,
                Some("dead token"),
                false,
                0,
                ATTRIBUTION_CHAIN_ID_NONE,
                move || {
                    failed_registrations.fetch_add(1, Ordering::SeqCst);
                    Err("linkToDeath rejected dead token".to_owned())
                },
            ),
            Err(AppOpsBinderError::Owner(_))
        ));
        assert_eq!(registrations.load(Ordering::SeqCst), 1);
        assert!(!fixture.authority.has_client(90));

        let successful_registrations = registrations.clone();
        assert_eq!(
            fixture
                .authority
                .start_operation_with_client_registration(
                    caller(12_345),
                    OP_CAMERA,
                    &request,
                    false,
                    false,
                    Some("allowed"),
                    false,
                    0,
                    ATTRIBUTION_CHAIN_ID_NONE,
                    move || {
                        successful_registrations.fetch_add(1, Ordering::SeqCst);
                        Ok(91)
                    },
                )
                .unwrap()
                .mode,
            MODE_ALLOWED
        );
        assert_eq!(registrations.load(Ordering::SeqCst), 2);
        assert!(fixture.authority.has_client(91));
        fixture
            .authority
            .finish_operation(caller(12_345), 91, OP_CAMERA, &request)
            .unwrap();
        assert_eq!(
            fixture.authority.with_inactive_client(91, || "unlink"),
            Some("unlink")
        );
    }

    #[test]
    fn historical_binder_gates_preserve_self_empty_drop_and_permission_paths() {
        let environment = Arc::new(BinderEnvironment::default());
        let fixture = fixture(environment.clone());
        let request_caller = caller(12_345);
        assert_eq!(
            fixture
                .authority
                .authorize_historical_query(request_caller, Some(12_345), fixture.authority.context_package_manager().unwrap())
                .unwrap(),
            AppOpsHistoricalAccess::Allowed
        );
        assert_eq!(environment.ami_lookups.load(Ordering::SeqCst), 1);
        *lock(&environment.ami_unavailable) = true;
        // LocalServices is queried even for self, but a null AMI is not dereferenced there.
        assert_eq!(fixture.authority.authorize_historical_query(request_caller, Some(12_345), fixture.authority.context_package_manager().unwrap()).unwrap(),
            AppOpsHistoricalAccess::Allowed);
        assert_eq!(environment.ami_lookups.load(Ordering::SeqCst), 2);
        assert!(matches!(fixture.authority.authorize_historical_query(request_caller, None, fixture.authority.context_package_manager().unwrap()),
            Err(AppOpsBinderError::Environment(_))));
        assert!(matches!(fixture.authority.collect_runtime_access_message(request_caller),
            Err(AppOpsBinderError::Environment(_))));
        *lock(&environment.ami_unavailable) = false;
        let selected_ami = environment.activity_manager_internal().unwrap();
        lock(&environment.instrumentation_sources).insert(request_caller.uid, 20_001);
        *lock(&environment.ami_unavailable) = true;
        assert_eq!(selected_ami(request_caller.uid as i32), 20_001);
        lock(&environment.instrumentation_sources).insert(request_caller.uid, u32::MAX - 1);
        assert_eq!(selected_ami(request_caller.uid as i32), -2);
        lock(&environment.instrumentation_sources).remove(&request_caller.uid);
        assert_eq!(selected_ami(request_caller.uid as i32), -1);
        *lock(&environment.ami_unavailable) = false;
        assert_eq!(
            fixture
                .authority
                .authorize_historical_query(request_caller, None, fixture.authority.context_package_manager().unwrap())
                .unwrap(),
            AppOpsHistoricalAccess::DropCallback
        );

        *lock(&environment.permission_controller_app_id) = Some(10_500);
        assert_eq!(
            fixture
                .authority
                .authorize_historical_query(request_caller, None, fixture.authority.context_package_manager().unwrap())
                .unwrap(),
            AppOpsHistoricalAccess::EmptyCallback
        );
        environment.grant(
            AppOpsBinderPermission::GetHistoricalAppOpsStats,
            request_caller.pid,
            request_caller.uid,
        );
        assert!(matches!(
            fixture
                .authority
                .authorize_historical_query(request_caller, None, fixture.authority.context_package_manager().unwrap()),
            Err(AppOpsBinderError::Thrown(error)) if error.exception_code() == binder::ExceptionCode::SECURITY
        ));
        environment.grant(
            AppOpsBinderPermission::GetAppOpsStats,
            request_caller.pid,
            request_caller.uid,
        );
        assert_eq!(
            fixture
                .authority
                .authorize_historical_query(request_caller, None, fixture.authority.context_package_manager().unwrap())
                .unwrap(),
            AppOpsHistoricalAccess::Allowed
        );

        assert!(matches!(
            fixture
                .authority
                .authorize_raw_historical_query(request_caller),
            Err(AppOpsBinderError::Thrown(error)) if error.exception_code() == binder::ExceptionCode::SECURITY
        ));
        environment.grant(
            AppOpsBinderPermission::ManageAppOps,
            request_caller.pid,
            request_caller.uid,
        );
        assert_eq!(
            fixture
                .authority
                .authorize_raw_historical_query(request_caller),
            Ok(())
        );
        let other_user = caller(1_012_345);
        environment.grant(AppOpsBinderPermission::GetAppOpsStats, other_user.pid, other_user.uid);
        *lock(&environment.permission_controller_app_id) = Some(12_345);
        lock(&environment.controller_user_uids).insert(10, Some(other_user.uid as i32));
        assert_eq!(fixture.authority.authorize_historical_query(other_user, None,
            fixture.authority.context_package_manager().unwrap()).unwrap(), AppOpsHistoricalAccess::Allowed);
        // Equal appId in another user is not equal UID; do not authorize by modulo.
        lock(&environment.controller_user_uids).insert(10, Some(12_345));
        assert_eq!(fixture.authority.authorize_historical_query(other_user, None,
            fixture.authority.context_package_manager().unwrap()).unwrap(), AppOpsHistoricalAccess::EmptyCallback);
        lock(&environment.controller_user_uids).insert(10, None);
        assert_eq!(fixture.authority.authorize_historical_query(other_user, None,
            fixture.authority.context_package_manager().unwrap()).unwrap(), AppOpsHistoricalAccess::DropCallback);
    }

    #[test]
    fn user_restriction_permissions_user_all_and_system_gate_follow_api34_order() {
        let environment = Arc::new(BinderEnvironment::default());
        *lock(&environment.user_ids) = vec![0, 10];
        let fixture = fixture(environment.clone());
        let cross_user_caller = caller(1_012_345);

        assert!(matches!(
            fixture
                .authority
                .authorize_user_restriction(cross_user_caller, OP_CAMERA as i32, 11,),
            Err(AppOpsBinderError::Security(_))
        ));
        environment.grant(
            AppOpsBinderPermission::ManageAppOpsRestrictions,
            cross_user_caller.pid,
            cross_user_caller.uid,
        );
        assert!(matches!(
            fixture
                .authority
                .authorize_user_restriction(cross_user_caller, OP_CAMERA as i32, 11,),
            Err(AppOpsBinderError::Security(_))
        ));
        environment.grant(
            AppOpsBinderPermission::InteractAcrossUsers,
            cross_user_caller.pid,
            cross_user_caller.uid,
        );
        fixture
            .authority
            .authorize_user_restriction(cross_user_caller, OP_CAMERA as i32, 11)
            .unwrap();
        assert!(matches!(
            fixture
                .authority
                .authorize_user_restriction(cross_user_caller, NUM_OPS as i32, 11),
            Err(AppOpsBinderError::IllegalArgument(_))
        ));

        assert!(matches!(
            fixture.authority.prepare_user_restrictions(
                cross_user_caller,
                &BTreeSet::from(["no_camera".to_owned()]),
            ),
            Err(AppOpsBinderError::Security(_))
        ));
        let system_caller = caller(SYSTEM_UID);
        let plan = fixture
            .authority
            .prepare_user_restrictions(system_caller, &BTreeSet::from(["no_camera".to_owned()]))
            .unwrap();
        assert_eq!(plan.iter().filter(|(_, restricted)| *restricted).count(), 1);
        fixture
            .authority
            .set_user_restriction_after_authorization(9, OP_CAMERA, true, USER_ALL, None)
            .unwrap();
        for user_id in [0, 10] {
            assert_eq!(
                fixture
                    .authority
                    .restrictions
                    .restriction_count(user_id, OP_CAMERA, "pkg", None)
                    .unwrap(),
                1
            );
        }
        *lock(&environment.reject_user_query) = true;
        let error = fixture.authority.set_user_restriction_after_authorization(
            9, OP_CAMERA, false, USER_ALL, None).unwrap_err();
        match error {
            AppOpsBinderError::Thrown(error) =>
                assert_eq!(error.exception_code(), binder::ExceptionCode::SECURITY),
            error => panic!("getUsers error lost its original category: {error}"),
        }
        // A failed all-users query has no restriction mutation; an explicit user never queries.
        assert_eq!(fixture.authority.restrictions.restriction_count(10, OP_CAMERA, "pkg", None)
            .unwrap(), 1);
        fixture.authority.set_user_restriction_after_authorization(
            9, OP_CAMERA, false, 10, None).unwrap();
        assert_eq!(fixture.authority.restrictions.restriction_count(10, OP_CAMERA, "pkg", None)
            .unwrap(), 0);
    }

    fn temporary_file(name: &str) -> std::path::PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "native-appops-binder-{name}-{}-{nonce}.xml",
            std::process::id()
        ))
    }

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}
