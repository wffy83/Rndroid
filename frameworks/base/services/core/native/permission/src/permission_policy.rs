// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/pm/permission/Permission.java
// Copyright (C) 2006 The Android Open Source Project

//! API-34 `PermissionPolicyService` owner state and its narrow owner attachments.
//!
//! This is the policy which keeps runtime-permission state and AppOps state coherent.  It does
//! not own Package records, User records, AppOps modes, Permission grants, Storage facts, the
//! PermissionController process, ATMS, or Telephony.  Each of those remains behind a typed
//! attachment below.  In particular, a missing late owner is an error at its use site; it is
//! never represented by a permissive local answer.

use crate::native_permission_manager::owner::{
    PermissionPolicyInitialization, PermissionPolicyInitializedCallback,
    PermissionSoftRestrictedPolicy,
};
use native_framework::native_async_task_executor::Executor;
use native_framework::CompletableFuture;
use native_framework::native_handler_runtime::{
    Handler, MessageOptions, ObjectToken, TypedEventDispatcher, TypedHandler,
};
use native_framework::native_intent::Intent;
#[cfg(native_services_image)]
use crate::native_package_service::ManifestRequestedPermissions;
#[cfg(not(native_services_image))]
use native_package_service::ManifestRequestedPermissions;
use crate::native_permission_state::state::{PermissionDefinition, PermissionDefinitionSnapshot, PER_USER_RANGE};
use crate::native_permission_thread::PermissionThread;
use crate::native_permission_policy_internal_client as policy_internal;
use native_framework::native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const SYSTEM_UID: u32 = 1_000;
const SYSTEM_USER_ID: u32 = 0;
const ANDROID_Q_API_LEVEL: i32 = 29;
const ANDROID_R_API_LEVEL: i32 = 30;
const ANDROID_M_API_LEVEL: i32 = 23;
const USER_SENSITIVE_UPDATE_DELAY_MILLIS: u64 = 60_000;

fn trace_startup<T>(name: &str, operation: impl FnOnce() -> T) -> T {
    const SYSTEM_SERVER: u64 = 1 << 19;
    native_framework::native_trace_client::trace_begin(SYSTEM_SERVER, Some(name));
    let result = operation();
    native_framework::native_trace_client::trace_end(SYSTEM_SERVER);
    result
}

const READ_EXTERNAL_STORAGE: &str = "android.permission.READ_EXTERNAL_STORAGE";
const WRITE_EXTERNAL_STORAGE: &str = "android.permission.WRITE_EXTERNAL_STORAGE";
const WRITE_MEDIA_STORAGE: &str = "android.permission.WRITE_MEDIA_STORAGE";
const ACCESS_NOTIFICATIONS: &str = "android.permission.ACCESS_NOTIFICATIONS";
const MANAGE_IPSEC_TUNNELS: &str = "android.permission.MANAGE_IPSEC_TUNNELS";
const REQUEST_INSTALL_PACKAGES: &str = "android.permission.REQUEST_INSTALL_PACKAGES";
const POST_NOTIFICATIONS: &str = "android.permission.POST_NOTIFICATIONS";
const ACTION_MAIN: &str = "android.intent.action.MAIN";
const ACTION_CHANGE_DEFAULT_DIALER: &str = "android.telecom.action.CHANGE_DEFAULT_DIALER";
const ACTION_CHANGE_DEFAULT_SMS: &str = "android.provider.Telephony.ACTION_CHANGE_DEFAULT";
const LOG_TAG: &str = "PermissionPolicyService";
const ACTION_REQUEST_PERMISSIONS_FOR_OTHER: &str =
    "android.content.pm.action.REQUEST_PERMISSIONS_FOR_OTHER";
const ACTION_REQUEST_PERMISSIONS: &str = "android.content.pm.action.REQUEST_PERMISSIONS";
const CATEGORY_LAUNCHER: &str = "android.intent.category.LAUNCHER";
const CATEGORY_LEANBACK_LAUNCHER: &str = "android.intent.category.LEANBACK_LAUNCHER";
const CATEGORY_CAR_LAUNCHER: &str = "android.intent.category.CAR_LAUNCHER";
const NOTIFICATION_PERM_CHANGE_ID: i64 = 194833441;

// API-34 AppOpsManager constants consumed by PermissionPolicy's own soft-restriction policy.
// AppOps remains authoritative for validating the explicit code and resolving switch/default
// metadata; this owner selects only the policy's named extra operation.
const OP_NONE: i32 = -1;
const OP_LEGACY_STORAGE: i32 = 87;
const UID_ANY: i32 = -2;

const WHAT_RESET_APP_OPS_FOR_UID: i32 = 1;
const WHAT_UPDATE_USER_SENSITIVE: i32 = 2;
const WHAT_SYNCHRONIZE_PACKAGE: i32 = 1;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Permission metadata read from the real Permission owner while policy plans one sync pass.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionPolicyPermissionDefinition {
    pub name: String,
    pub dangerous: bool,
    pub runtime: bool,
    pub app_op_permission: bool,
    pub soft_restricted: bool,
}

/// Per-package facts supplied by Package for one user-specific policy operation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PermissionPolicyPackageSnapshot {
    pub package_name: String,
    /// Complete Android UID, including the user component.
    pub uid: u32,
    pub target_sdk_version: i32,
    pub requested_permissions: ManifestRequestedPermissions,
    pub requested_legacy_external_storage: bool,
    pub preserve_legacy_external_storage: bool,
}

/// The Permission owner's current grant and restriction flags for one package/user/permission.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PermissionPolicyGrantState {
    pub granted: bool,
    pub review_required: bool,
    pub revoked_compat: bool,
    pub apply_restriction: bool,
    pub restriction_exempt: bool,
}

/// AppOps modes used by PermissionPolicy's policy-specific local calls.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PermissionPolicyAppOpMode {
    Allowed,
    Ignored,
    Foreground,
    Default,
    Errored,
}

/// AppOps-owned metadata for one explicit API-34 operation.
///
/// PermissionPolicy never constructs this value. A zero-state bridge obtains it from the live
/// AppOps projection for each call, so switch aliases and default modes are not copied here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PermissionPolicyAppOpMetadata {
    pub requested_op: i32,
    pub switch_op: i32,
    pub default_mode: PermissionPolicyAppOpMode,
}

/// Package's direct observer edge into PermissionPolicyService.
pub trait PermissionPolicyPackageObserver: Send + Sync + 'static {
    fn on_package_added(&self, package_name: &str, app_id: u32) -> Result<(), String>;
    fn on_package_changed(&self, package_name: &str, app_id: u32) -> Result<(), String>;
    fn on_package_removed(&self, package_name: &str, app_id: u32) -> Result<(), String>;
}

/// D03's delivery of the `ACTION_PACKAGE_ADDED`/`ACTION_PACKAGE_CHANGED` policy receiver.
///
/// Package continues to produce the event and D03 continues to dispatch it.  This interface is
/// only the existing receiver edge needed by PermissionPolicy's user-sensitive update logic.
pub trait PermissionPolicyPackageBroadcastObserver: Send + Sync + 'static {
    fn on_package_added_or_changed_broadcast(&self, uid: u32) -> Result<(), String>;
}

/// Package-owned facts and callbacks consumed by PermissionPolicy.
pub trait PermissionPolicyPackageAuthority: Send + Sync + 'static {
    fn register_permission_policy_observer(
        &self,
        observer: Arc<dyn PermissionPolicyPackageObserver>,
    ) -> Result<(), String>;

    fn register_permission_policy_broadcast_observer(
        &self,
        observer: Arc<dyn PermissionPolicyPackageBroadcastObserver>,
    ) -> Result<(), String>;

    fn package_for_user(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<PermissionPolicyPackageSnapshot>, String>;

    /// Package names in Package's authoritative scan/iteration order.
    fn package_names_in_scan_order(&self) -> Result<Vec<String>, String>;

    /// The current shared-UID members for `package_name`, in Package's authoritative order.
    fn shared_uid_packages_for_package(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Vec<String>, String>;

    /// Names associated with one complete Android UID, in Package's authoritative order.
    fn package_names_for_uid(&self, uid: u32) -> Result<Vec<String>, String>;

    /// Mirrors the original receiver's `PackageManagerInternal.getPackage(uid) != null` check.
    fn has_package_for_uid(&self, uid: u32) -> Result<bool, String>;

    /// Live `PackageManagerInternal.isPermissionUpgradeNeeded(userId)` decision made at the
    /// beginning of every API-34 user-start transaction. Package retains the persisted
    /// runtime-permission version/fingerprint authority; PermissionPolicy neither caches nor
    /// reconstructs this fact.
    fn is_permission_upgrade_needed(&self, user_id: u32) -> Result<bool, String>;

    /// Updates Package's runtime-permissions fingerprint after the real PermissionController
    /// grant/upgrade transaction succeeds. Package retains fingerprint persistence and recovery.
    fn update_runtime_permissions_fingerprint(&self, user_id: u32) -> Result<(), String>;
}

/// The exact PackageManager object cached by PermissionPolicy's original SystemService Context.
pub trait PermissionPolicyPackageManagerSource: Send + Sync + 'static {
    fn permission_controller_package_name(&self) -> Result<String, String>;
    /// PackageManager.getPackageUid(package, 0) uses this Context's user, not TaskInfo.userId.
    fn package_uid(&self, package_name: &str) -> Result<Option<u32>, String>;
    /// `getApplicationInfoAsUser(package, 0, user).targetSdkVersion`; None is NameNotFound.
    fn application_target_sdk_as_user(&self, package_name: &str, user_id: i32)
        -> Result<Option<i32>, String>;
}

/// User-owned facts used by PermissionPolicy lifecycle callbacks.
pub trait PermissionPolicyUserAuthority: Send + Sync + 'static {
    fn user_ids(&self) -> Result<Vec<u32>, String>;
    /// Exact `UserManagerInternal.isUserRunning(userId)` edge used during
    /// `PHASE_ACTIVITY_MANAGER_READY`.  Keep the scan and predicate separate so User retains
    /// both the authoritative ID order and running-state decision.
    fn is_user_running(&self, user_id: u32) -> Result<bool, String>;
}

/// Listener installed into Permission's runtime-permission-state change registry.
pub trait PermissionPolicyRuntimePermissionListener: Send + Sync + 'static {
    fn on_runtime_permission_state_changed(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), String>;
}

/// Permission-owned definitions and per-package grant state needed by this policy.
pub trait PermissionPolicyPermissionAuthority: Send + Sync + 'static {
    fn register_permission_policy_runtime_permission_listener(
        &self,
        listener: Arc<dyn PermissionPolicyRuntimePermissionListener>,
    ) -> Result<(), String>;

    /// All definitions returned by the original dangerous/AppOp protection queries.
    fn permission_policy_definitions(
        &self,
    ) -> Result<Vec<PermissionPolicyPermissionDefinition>, String>;

    /// Definition metadata captured once for the original synchronizer. Grant flags remain live.
    fn permission_definition_snapshot(&self) -> Result<PermissionDefinitionSnapshot, String>;

    fn permission_state(
        &self,
        package_name: &str,
        user_id: u32,
        permission_name: &str,
    ) -> Result<PermissionPolicyGrantState, String>;

    /// API-34 `LegacyPermissionManager.grantDefaultPermissionsToCarrierServiceApp`. Permission
    /// retains the default-grant mutation; Telephony only delivers carrier-privilege events.
    fn grant_default_permissions_to_carrier_service_app(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), String>;
}

/// LegacyPermission's API-34 default-permission policy selection for carrier-service packages.
///
/// Permission owns the resulting grant/flag mutation, while LegacyPermission owns this platform
/// policy table. The system-server composition supplies its concrete Legacy adapter backed by
/// the same PermissionManagerOwner; this trait does not authorize a host-local policy table.
pub trait PermissionPolicyCarrierDefaultGrantAuthority: Send + Sync + 'static {
    fn grant_default_permissions_to_carrier_service_app(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), String>;
}

/// Listener registered with AppOps for modes watched by PermissionPolicy.
pub trait PermissionPolicyAppOpsObserver: Send + Sync + 'static {
    fn on_app_op_changed(
        &self,
        op: i32,
        uid: i32,
        package_name: Option<&str>,
    ) -> Result<(), String>;
}

/// AppOps-owned mapping, observation and policy-specific mutation path.
///
/// `set_*_from_permission_policy` is deliberately distinct from ordinary AppOps mutation.  The
/// AppOps owner retains the original callback-suppression/notification semantics and its durable
/// mode state; PermissionPolicy owns neither.
pub trait PermissionPolicyAppOpsAuthority: Send + Sync + 'static {
    /// Resolves permission mapping and switch/default facts from one live AppOps lookup.
    fn permission_op(
        &self,
        permission_name: &str,
    ) -> Result<Option<PermissionPolicyAppOpMetadata>, String>;

    /// Validates one operation explicitly selected by PermissionPolicy and returns AppOps-owned
    /// switch/default metadata. This interface deliberately contains no permission-to-extra-op
    /// policy table.
    fn explicit_op_metadata(&self, op: i32) -> Result<PermissionPolicyAppOpMetadata, String>;
    fn start_watching_permission_policy_mode(
        &self,
        op: i32,
        observer: Arc<dyn PermissionPolicyAppOpsObserver>,
    ) -> Result<(), String>;
    fn check_op_raw(
        &self,
        op: i32,
        uid: u32,
        package_name: &str,
    ) -> Result<PermissionPolicyAppOpMode, String>;
    fn set_uid_mode_from_permission_policy(
        &self,
        op: i32,
        uid: u32,
        mode: PermissionPolicyAppOpMode,
    ) -> Result<(), String>;
    fn set_package_mode_from_permission_policy(
        &self,
        op: i32,
        uid: u32,
        package_name: &str,
        mode: PermissionPolicyAppOpMode,
    ) -> Result<(), String>;
}

/// PermissionController's real client path used by PermissionPolicy's user-start and
/// user-sensitive calls.  Implementations keep component resolution, AMS binding, callback
/// waiting and death handling in their original owners.
pub trait PermissionPolicyControllerAuthority: Send + Sync + 'static {
    /// Creates the API-34 system-user `PermissionControllerManager` on the supplied shared
    /// `android.perm` Handler. The controller owner retains component resolution, binding and
    /// death handling; PermissionPolicy only preserves creation order.
    fn prepare_permission_controller_for_user(
        &self,
        user_id: u32,
        permission_handler: &Handler,
    ) -> Result<(), String>;

    /// Runs the original grant/upgrade transaction after Package's live upgrade-needed decision.
    /// The callback reports false on remote failure or rejection; PermissionPolicy owns the
    /// undefined-state report and wait. Completion must be delivered through `callback_executor`,
    /// which is the Executor paired with the very same process-shared `android.perm` instance as
    /// `permission_handler`.
    fn grant_or_upgrade_default_runtime_permissions_if_needed(
        &self,
        user_id: u32,
        permission_handler: &Handler,
        callback_executor: Arc<dyn Executor>,
        callback: Box<dyn FnOnce(bool) + Send>,
    ) -> Result<(), String>;
    fn update_user_sensitive(
        &self,
        user_id: u32,
        permission_handler: &Handler,
    ) -> Result<(), String>;
    fn update_user_sensitive_for_app(
        &self,
        uid: u32,
        permission_handler: &Handler,
    ) -> Result<(), String>;
}

/// D05's Settings source for the package broadcast's USER_SETUP_COMPLETE check.
pub trait PermissionPolicySetupCompleteAuthority: Send + Sync + 'static {
    fn user_setup_complete_state(&self) -> Result<PermissionPolicyUserSetupState, String>;
}

/// Exact result of the Settings read used by the package receiver.
///
/// API 34 treats a missing `USER_SETUP_COMPLETE` row as complete, while an unavailable Settings
/// authority remains a typed attachment failure rather than an invented answer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionPolicyUserSetupState {
    Complete,
    Incomplete,
    Missing,
}

/// D05's StorageManager facts used by the real soft-restricted storage policy.
pub trait PermissionPolicyStorageAuthority: Send + Sync + 'static {
    fn has_legacy_external_storage(&self, uid: u32) -> Result<bool, String>;
}

/// DeviceConfig supplies the raw property; the one-time static policy snapshot remains here.
pub trait PermissionPolicyDeviceConfigSource: Send + Sync + 'static {
    fn forced_scoped_storage_whitelist(&self) -> Result<Option<String>, String>;
}

/// D04's ActivityTaskManager owner registers the original PermissionPolicy activity interceptor.
/// It remains an explicit late attachment: PermissionPolicy never creates an ATMS substitute.
pub trait PermissionPolicyActivityTaskAuthority: Send + Sync + 'static {
    fn register_permission_policy_activity_interceptor(
        &self,
        callback: Arc<dyn PermissionPolicyActivityInterceptorCallback>,
    ) -> Result<(), String>;

    /// The original trampoline branch calls `getAppTasks` for the package's live UID.
    fn app_tasks_for_package(&self, package_name: &str, uid: u32)
        -> Result<Vec<PermissionPolicyTaskInfo>, String>;
}

/// ATMS's `TaskInfo` projection read by PermissionPolicy's successful-launch callback.
#[derive(Clone, Debug)]
pub struct PermissionPolicyTaskInfo {
    pub task_id: i32,
    pub user_id: u32,
    pub base_intent: Intent,
    pub base_activity_package: Option<String>,
    pub top_activity_name: Option<String>,
    pub num_activities: usize,
    pub focused: bool,
    pub visible: bool,
    pub running: bool,
}

/// The original callback receives TaskInfo, ActivityInfo and ActivityInterceptorInfo together.
#[derive(Clone, Debug)]
pub struct PermissionPolicyActivityLaunchInfo {
    pub task: PermissionPolicyTaskInfo,
    pub activity_package: String,
    pub activity_name: String,
    pub theme_resource: u32,
    /// Original nullable caller package; null does not match the current package.
    pub calling_package: Option<String>,
    pub intent: Intent,
    pub eligible_for_legacy_prompt: bool,
}

/// Strong callback object retained by ATMS at ordered ID 1.
pub trait PermissionPolicyActivityInterceptorCallback: Send + Sync + 'static {
    fn on_activity_launched(&self, info: PermissionPolicyActivityLaunchInfo)
        -> Result<(), String>;
}

/// AttributeCache/Resources retains the `windowNoDisplay` theme lookup.
pub trait PermissionPolicyActivityThemeSource: Send + Sync + 'static {
    fn window_no_display(&self, package_name: &str, theme_resource: u32)
        -> Result<bool, String>;
}


/// D03's delivery edge for PermissionPolicy's original multi-SIM configuration receiver.
pub trait PermissionPolicyMultiSimConfigObserver: Send + Sync + 'static {
    fn on_multi_sim_config_changed(&self) -> Result<(), String>;
}

/// D06's delivery edge for the original `CarrierPrivilegesCallback`.
///
/// API 34's callback body deliberately ignores the incoming privilege sets: it resolves the
/// carrier-service package for the logical slot and performs the per-user default-grant work.
/// Preserve those inputs here nevertheless, because they belong to Telephony's event contract.
pub trait PermissionPolicyCarrierPrivilegesObserver: Send + Sync + 'static {
    fn on_carrier_privileges_changed(
        &self,
        logical_slot_id: i32,
        privileged_package_names: &[String],
        privileged_uids: &[u32],
    ) -> Result<(), String>;
}

/// D06's Telephony owners retain carrier callback registration and carrier-service lookup.
/// The multi-SIM broadcast registration and delivery remain D03/PermissionPolicy-owned; when it
/// arrives PermissionPolicy uses this interface only for the original unregister-then-register
/// Telephony calls.
pub trait PermissionPolicyTelephonyAuthority: Send + Sync + 'static {
    fn register_permission_policy_carrier_callbacks(
        &self,
        observer: Arc<dyn PermissionPolicyCarrierPrivilegesObserver>,
    ) -> Result<(), String>;
    fn unregister_permission_policy_carrier_callbacks(&self) -> Result<(), String>;
    fn carrier_service_package_for_logical_slot(
        &self,
        logical_slot_id: i32,
    ) -> Result<Option<String>, String>;
}

/// Dependencies available when `PermissionPolicyService.onStart()` runs.
pub struct NativePermissionPolicyDependencies {
    pub package: Arc<dyn PermissionPolicyPackageAuthority>,
    pub package_manager: Arc<dyn PermissionPolicyPackageManagerSource>,
    pub users: Arc<dyn PermissionPolicyUserAuthority>,
    pub permission: Arc<dyn PermissionPolicyPermissionAuthority>,
    pub appops: Arc<dyn PermissionPolicyAppOpsAuthority>,
    pub controller: Arc<dyn PermissionPolicyControllerAuthority>,
    pub device_config: Arc<dyn PermissionPolicyDeviceConfigSource>,
    /// The existing process-shared `android.fg` Handler.  Heavy package synchronization is
    /// posted here, exactly as API 34's `FgThread.getHandler()` path.
    pub foreground_handler: Handler,
    /// The SystemServer main Looper used by PermissionPolicy's own `mHandler`.
    pub main_handler: Handler,
}

/// Result of `isActionRemovedForCallingPackage`, including its request-Intent side effect.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ActionRemoval {
    Removed,
    Kept,
    KeptWithCallingPackageExtra,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PermissionPolicyDiagnostic {
    ForegroundSynchronizationFailed {
        package_name: String,
        user_id: u32,
        error: String,
    },
    PermissionThreadResetFailed {
        uid: i32,
        error: String,
    },
    UserSensitiveUpdateFailed {
        user_id: u32,
        error: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum PolicyLifecycle {
    New,
    Starting,
    Started,
    Failed(String),
    Detached,
}

#[derive(Default)]
enum InitialUserSensitiveUpdate {
    #[default]
    WaitingForActivityManager,
    Deferred,
    Ready,
}

struct PolicyState {
    lifecycle: PolicyLifecycle,
    boot_completed: bool,
    initial_user_sensitive_update: InitialUserSensitiveUpdate,
    started_users: BTreeSet<u32>,
    initialized_callback: Option<Arc<dyn PermissionPolicyInitializedCallback>>,
    scheduled_package_syncs: BTreeSet<(u32, String)>,
    scheduled_uid_resets: BTreeSet<i32>,
    app_op_permissions: Vec<String>,
    forced_scoped_storage_app_whitelist: Option<BTreeSet<String>>,
    user_setup_uids: Vec<u32>,
    diagnostics: Vec<PermissionPolicyDiagnostic>,
}

impl Default for PolicyState {
    fn default() -> Self {
        Self {
            lifecycle: PolicyLifecycle::New,
            boot_completed: false,
            initial_user_sensitive_update: InitialUserSensitiveUpdate::default(),
            started_users: BTreeSet::new(),
            initialized_callback: None,
            scheduled_package_syncs: BTreeSet::new(),
            scheduled_uid_resets: BTreeSet::new(),
            app_op_permissions: Vec::new(),
            forced_scoped_storage_app_whitelist: None,
            user_setup_uids: Vec::new(),
            diagnostics: Vec::new(),
        }
    }
}

enum PermissionThreadEvent {
    ResetAppOpsForUid { uid: i32 },
    UpdateUserSensitive { user_id: u32 },
}

enum ForegroundEvent {
    SynchronizePackage { package_name: String, user_id: u32 },
}

enum MainEvent {
    ShowNotificationPrompt(PermissionPolicyActivityLaunchInfo),
}

struct PolicyQueues {
    permission: TypedHandler<PermissionThreadEvent>,
    foreground: TypedHandler<ForegroundEvent>,
    main: TypedHandler<MainEvent>,
    permission_token: ObjectToken,
    foreground_token: ObjectToken,
    main_token: ObjectToken,
}

/// Native owner for the API-34 PermissionPolicy service.
///
/// It has no Binder service name.  Its local-service equivalent is attached to Permission by
/// `NativePermissionSystemServerComposition::attach_permission_policy`, before Package's one
/// `PermissionManagerServiceImpl.onSystemReady` pass.
pub struct NativePermissionPolicyService {
    dependencies: NativePermissionPolicyDependencies,
    state: Mutex<PolicyState>,
    /// Lifecycle callbacks arrive on the SystemService/main sequencing path in API 34. Keep the
    /// full user-start transaction serialized so a stop cannot interleave its grant, sync and
    /// initialized callback in a Native multi-threaded host.
    queues: Mutex<Option<PolicyQueues>>,
    self_reference: Mutex<Weak<NativePermissionPolicyService>>,
    storage: Mutex<Option<Arc<dyn PermissionPolicyStorageAuthority>>>,
    setup_complete: Mutex<Option<Arc<dyn PermissionPolicySetupCompleteAuthority>>>,
    activity_task: Mutex<Option<Arc<dyn PermissionPolicyActivityTaskAuthority>>>,
    activity_theme: Mutex<Option<Arc<dyn PermissionPolicyActivityThemeSource>>>,
    telephony: Mutex<Option<Arc<dyn PermissionPolicyTelephonyAuthority>>>,
}

unsafe extern "C" fn release_policy_internal(context: *mut c_void) {
    if !context.is_null() {
        drop(Arc::<NativePermissionPolicyService>::from_raw(
            context.cast::<NativePermissionPolicyService>()));
    }
}

unsafe extern "C" fn check_start_activity_policy_internal(context: *mut c_void,
    action_present: bool, action: *const u8, action_len: usize, calling_uid: i32,
    package_present: bool, package: *const u8, package_len: usize,
    decision: *mut policy_internal::StartActivityDecision) -> *mut c_void {
    unsafe fn decode(present: bool, bytes: *const u8, len: usize)
        -> Result<Option<String>, CallbackFailure> {
        if !present { return Ok(None); }
        if bytes.is_null() {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "PermissionPolicyInternal present String has null bytes")));
        }
        std::str::from_utf8(std::slice::from_raw_parts(bytes, len))
            .map(|value| Some(value.to_owned())).map_err(CallbackFailure::new)
    }
    let result = (|| -> Result<policy_internal::StartActivityDecision, CallbackFailure> {
        if context.is_null() || decision.is_null() {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "null PermissionPolicyInternal owner or result")));
        }
        let action = unsafe { decode(action_present, action, action_len) }?;
        let package = unsafe { decode(package_present, package, package_len) }?;
        unsafe { &*context.cast::<NativePermissionPolicyService>() }
            .check_start_activity_for_atm(action.as_deref(), calling_uid, package.as_deref())
            .map_err(|message| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, message)))
    })();
    match result {
        Ok(value) => { *decision = value; std::ptr::null_mut() },
        Err(failure) => failure.into_owned_handle(),
    }
}

unsafe fn decode_policy_text(value: policy_internal::TextView)
    -> Result<Option<String>, CallbackFailure> {
    if !value.present { return Ok(None); }
    if value.bytes.is_null() {
        return Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidInput, "present PermissionPolicy String has null bytes")));
    }
    std::str::from_utf8(std::slice::from_raw_parts(value.bytes, value.len))
        .map(|value| Some(value.to_owned())).map_err(CallbackFailure::new)
}

unsafe extern "C" fn is_intent_to_permission_dialog_policy_internal(context: *mut c_void,
    action: policy_internal::TextView, package: policy_internal::TextView,
    output: *mut bool) -> *mut c_void {
    let result = (|| -> Result<bool, CallbackFailure> {
        if context.is_null() || output.is_null() {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidInput, "null PermissionPolicy intent result")));
        }
        let action = unsafe { decode_policy_text(action) }?;
        let package = unsafe { decode_policy_text(package) }?;
        let policy = unsafe { &*context.cast::<NativePermissionPolicyService>() };
        policy.is_intent_to_permission_dialog(action.as_deref(), package.as_deref())
    })();
    match result {
        Ok(value) => { *output = value; std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}

unsafe extern "C" fn should_show_notification_dialog_for_task_policy_internal(
    context: *mut c_void, task: *const policy_internal::NotificationDialogTaskView,
    current_package: policy_internal::TextView, calling_package: policy_internal::TextView,
    current_action: policy_internal::TextView, current_categories: u8,
    activity_name: policy_internal::TextView, output: *mut bool) -> *mut c_void {
    let result = (|| -> Result<bool, CallbackFailure> {
        if context.is_null() || task.is_null() || output.is_null() {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidInput, "null PermissionPolicy task result")));
        }
        let task = unsafe { &*task };
        let current_package = unsafe { decode_policy_text(current_package) }?;
        let calling_package = unsafe { decode_policy_text(calling_package) }?;
        let current_action = unsafe { decode_policy_text(current_action) }?;
        let activity_name = unsafe { decode_policy_text(activity_name) }?;
        let base_activity_package = unsafe { decode_policy_text(task.base_activity_package) }?;
        let top_activity_name = unsafe { decode_policy_text(task.top_activity_name) }?;
        let base_action = unsafe { decode_policy_text(task.base_intent_action) }?;
        let policy = unsafe { &*context.cast::<NativePermissionPolicyService>() };
        policy.should_show_notification_dialog_for_task(
            task, current_package.as_deref(), calling_package.as_deref(),
            current_action.as_deref(), current_categories, activity_name.as_deref(),
            base_activity_package.as_deref(), top_activity_name.as_deref(), base_action.as_deref())
    })();
    match result {
        Ok(value) => { *output = value; std::ptr::null_mut() },
        Err(error) => error.into_owned_handle(),
    }
}

static POLICY_INTERNAL_TABLE: policy_internal::Table = policy_internal::Table {
    check_start_activity: check_start_activity_policy_internal,
    is_intent_to_permission_dialog: is_intent_to_permission_dialog_policy_internal,
    should_show_notification_dialog_for_task:
        should_show_notification_dialog_for_task_policy_internal,
};

impl NativePermissionPolicyService {
    fn is_intent_to_permission_dialog(&self, action: Option<&str>, package: Option<&str>)
        -> Result<bool, CallbackFailure> {
        // Java evaluates getPermissionControllerPackageName before its action test.
        let controller = self.dependencies.package_manager.permission_controller_package_name()
            .map_err(|error| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, error)))?;
        Ok(package == Some(controller.as_str())
            && matches!(action, Some(ACTION_REQUEST_PERMISSIONS_FOR_OTHER)
                | Some(ACTION_REQUEST_PERMISSIONS)))
    }

    #[allow(clippy::too_many_arguments)] // Original Policy method's independent Task/Intent facts.
    fn should_show_notification_dialog_for_task(&self,
        task: &policy_internal::NotificationDialogTaskView,
        current_package: Option<&str>, calling_package: Option<&str>,
        current_action: Option<&str>, current_categories: u8,
        activity_name: Option<&str>, base_activity_package: Option<&str>,
        top_activity_name: Option<&str>, base_action: Option<&str>)
        -> Result<bool, CallbackFailure> {
        let (Some(current_package), Some(activity_name), Some(top_activity_name)) =
            (current_package, activity_name, top_activity_name) else { return Ok(false); };
        if !(task.focused && task.visible && task.running) { return Ok(false); }
        let is_launcher = |action: Option<&str>, categories: u8| {
            action == Some(ACTION_MAIN) && categories & 0b111 != 0
        };
        if is_launcher(current_action, current_categories) { return Ok(true); }
        // isTaskStartedFromLauncher dereferences baseActivity before testing its Intent.
        let base_package = base_activity_package.ok_or_else(|| CallbackFailure::new(
            binder::Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                Some("TaskInfo.baseActivity is null"))))?;
        if current_package == base_package
            && is_launcher(base_action, task.base_launcher_categories) { return Ok(true); }
        Ok(Some(current_package) == calling_package && task.base_filter_equals_current
            && task.num_activities == 1 && activity_name == top_activity_name)
    }

    pub fn new(dependencies: NativePermissionPolicyDependencies) -> Result<Arc<Self>, String> {
        let service = Arc::new(Self {
            dependencies,
            state: Mutex::new(PolicyState::default()),
            queues: Mutex::new(None),
            self_reference: Mutex::new(Weak::new()),
            storage: Mutex::new(None),
            setup_complete: Mutex::new(None),
            activity_task: Mutex::new(None),
            activity_theme: Mutex::new(None),
            telephony: Mutex::new(None),
        });
        *lock_unpoisoned(&service.self_reference) = Arc::downgrade(&service);
        // Java publishes its Internal LocalService at the end of the constructor, before
        // PermissionPolicyService.onStart. The registry consumes this extra Arc on either
        // success or duplicate rejection; the returned Arc remains the original service.
        let context = Arc::into_raw(Arc::clone(&service)).cast_mut().cast::<c_void>();
        unsafe { policy_internal::publish(context, &POLICY_INTERNAL_TABLE,
            release_policy_internal) }
            .map_err(|error| format!("PermissionPolicyInternal constructor publication: {error}"))?;
        Ok(service)
    }

    /// Original `Internal.checkStartActivity`. The Intent mutation of
    /// `isActionRemovedForCallingPackage` is returned to ATMS, which owns the request Intent.
    pub fn check_start_activity_for_atm(&self, action: Option<&str>, calling_uid: i32,
        calling_package: Option<&str>) -> Result<policy_internal::StartActivityDecision, String> {
        use policy_internal::StartActivityDecision;
        const SYSTEM_PKG: &str = "android";
        let mut decision = StartActivityDecision::Allowed;
        if let Some(calling_package) = calling_package {
            match self.is_action_removed_for_calling_package(action, calling_uid, calling_package)? {
                ActionRemoval::Removed => {
                    log::warn!(target: LOG_TAG, "Action Removed: starting {} from {} (uid={})",
                        action.unwrap_or("null"), calling_package, calling_uid);
                    return Ok(StartActivityDecision::Denied);
                }
                ActionRemoval::KeptWithCallingPackageExtra =>
                    decision = StartActivityDecision::AllowedWithCallingPackageExtra,
                ActionRemoval::Kept => {}
            }
        }
        if action == Some(ACTION_REQUEST_PERMISSIONS_FOR_OTHER)
            && (calling_uid != SYSTEM_UID as i32 || calling_package != Some(SYSTEM_PKG)) {
            return Ok(StartActivityDecision::Denied);
        }
        Ok(decision)
    }

    /// Original `Internal.isActionRemovedForCallingPackage`: only the legacy default
    /// dialer/SMS change actions consult the caller's ApplicationInfo for its user.
    fn is_action_removed_for_calling_package(&self, action: Option<&str>, calling_uid: i32,
        calling_package: &str) -> Result<ActionRemoval, String> {
        match action {
            Some(ACTION_CHANGE_DEFAULT_DIALER | ACTION_CHANGE_DEFAULT_SMS) => {
                let user_id = calling_uid / PER_USER_RANGE as i32; // UserHandle.getUserId truncates.
                match self.dependencies.package_manager
                    .application_target_sdk_as_user(calling_package, user_id)? {
                    // Applications targeting Q or higher should use RoleManager instead.
                    Some(target_sdk) if target_sdk >= ANDROID_Q_API_LEVEL =>
                        return Ok(ActionRemoval::Removed),
                    Some(_) => {}
                    None => log::info!(target: LOG_TAG,
                        "Cannot find application info for {calling_package}"),
                }
                // RequestRoleActivity reads the calling package when the start is allowed.
                Ok(ActionRemoval::KeptWithCallingPackageExtra)
            }
            _ => Ok(ActionRemoval::Kept),
        }
    }

    /// Mirrors `PermissionPolicyService.onStart()` once.  Registration order is Package,
    /// Permission, AppOps, package broadcast, then the delayed user-sensitive update.  The
    /// final step obtains the one process-shared `android.perm` Handler, just as API 34 does.
    pub fn on_start(&self) -> Result<(), String> {
        {
            let mut state = lock_unpoisoned(&self.state);
            match &state.lifecycle {
                PolicyLifecycle::New => state.lifecycle = PolicyLifecycle::Starting,
                PolicyLifecycle::Starting | PolicyLifecycle::Started => {
                    return Err("PermissionPolicy onStart was invoked more than once".to_owned())
                }
                PolicyLifecycle::Failed(error) => {
                    return Err(format!(
                        "PermissionPolicy onStart previously failed: {error}"
                    ))
                }
                PolicyLifecycle::Detached => {
                    return Err("PermissionPolicy cannot start after teardown".to_owned())
                }
            }
        }

        let result = self.on_start_inner();
        let mut state = lock_unpoisoned(&self.state);
        state.lifecycle = match &result {
            Ok(()) => PolicyLifecycle::Started,
            Err(error) => PolicyLifecycle::Failed(error.clone()),
        };
        result
    }

    fn on_start_inner(&self) -> Result<(), String> {
        let service = self.self_arc()?;
        self.dependencies
            .package
            .register_permission_policy_observer(service.clone())
            .map_err(|error| {
                format!("PermissionPolicy Package observer registration failed: {error}")
            })?;
        self.dependencies
            .permission
            .register_permission_policy_runtime_permission_listener(service.clone())
            .map_err(|error| {
                format!("PermissionPolicy runtime-permission listener registration failed: {error}")
            })?;

        let definitions = self
            .dependencies
            .permission
            .permission_policy_definitions()
            .map_err(|error| format!("PermissionPolicy definition query failed: {error}"))?;
        ensure_unique_definition_names(&definitions)?;

        let app_op_permissions = self.collect_and_watch_app_ops(&definitions, service.clone())?;
        {
            let mut state = lock_unpoisoned(&self.state);
            state.app_op_permissions = app_op_permissions;
        }

        self.dependencies
            .package
            .register_permission_policy_broadcast_observer(service)
            .map_err(|error| {
                format!("PermissionPolicy package-broadcast receiver registration failed: {error}")
            })?;

        // The original onStart constructs a system-user PermissionControllerManager using
        // PermissionThread.getHandler(), then posts its delayed update on that same Handler.
        // Do not move this lazy process-shared thread acquisition to PermissionManager
        // onSystemReady.
        let permission_handler = self.permission_handler()?;
        self.dependencies
            .controller
            .prepare_permission_controller_for_user(SYSTEM_USER_ID, &permission_handler)
            .map_err(|error| {
                format!(
                    "PermissionPolicy system-user PermissionControllerManager construction failed: {error}"
                )
            })?;
        self.enqueue_permission_event(
            PermissionThreadEvent::UpdateUserSensitive {
                user_id: SYSTEM_USER_ID,
            },
            USER_SENSITIVE_UPDATE_DELAY_MILLIS,
            WHAT_UPDATE_USER_SENSITIVE,
        )
    }

    fn collect_and_watch_app_ops(
        &self,
        definitions: &[PermissionPolicyPermissionDefinition],
        observer: Arc<dyn PermissionPolicyAppOpsObserver>,
    ) -> Result<Vec<String>, String> {
        // API 34 performs these two source queries separately: first the dangerous-permission
        // list (runtime and soft-restricted watches), then the protection-flag AppOp list. Do
        // not interleave their registrations merely because Native receives one typed snapshot.
        for definition in definitions {
            if definition.dangerous {
                if definition.runtime {
                    let op = match self.dependencies.appops.permission_op(&definition.name)? {
                        Some(metadata) => {
                            validate_permission_app_op_metadata(&metadata, &definition.name)?;
                            metadata.switch_op
                        }
                        None => OP_NONE,
                    };
                    // API 34 still calls startWatchingMode when getSwitchOp returns OP_NONE.
                    // That creates/reuses the same ModeCallback even without an op index.
                    self.dependencies.appops.start_watching_permission_policy_mode(
                        op, observer.clone(),
                    )?;
                }
                if definition.soft_restricted {
                    // The first forPermission() initializes SoftRestrictedPermissionPolicy's
                    // static DeviceConfig snapshot, including WRITE_EXTERNAL_STORAGE first.
                    self.initialize_soft_restricted_policy()?;
                    let extra_op = soft_restricted_extra_app_op(&definition.name);
                    if extra_op != OP_NONE {
                        let metadata = self.dependencies.appops.explicit_op_metadata(extra_op)?;
                        validate_explicit_app_op_metadata(&metadata, extra_op)?;
                        self.dependencies
                            .appops
                            .start_watching_permission_policy_mode(
                                metadata.requested_op,
                                observer.clone(),
                            )?;
                    }
                }
            }
        }

        let mut app_op_permissions = Vec::new();
        for definition in definitions {
            if definition.app_op_permission
                && !matches!(
                    definition.name.as_str(),
                    ACCESS_NOTIFICATIONS | MANAGE_IPSEC_TUNNELS | REQUEST_INSTALL_PACKAGES
                )
            {
                if let Some(metadata) = self.dependencies.appops.permission_op(&definition.name)? {
                    validate_permission_app_op_metadata(&metadata, &definition.name)?;
                    self.dependencies
                        .appops
                        .start_watching_permission_policy_mode(
                            metadata.requested_op,
                            observer.clone(),
                        )?;
                    app_op_permissions.push(definition.name.clone());
                }
            }
        }
        Ok(app_op_permissions)
    }

    fn initialize_soft_restricted_policy(&self) -> Result<(), String> {
        if lock_unpoisoned(&self.state)
            .forced_scoped_storage_app_whitelist.is_some() {
            return Ok(());
        }
        let raw = self.dependencies.device_config.forced_scoped_storage_whitelist()?;
        // Java String.split(",") discards trailing empty fields and preserves interior ones.
        let mut names: Vec<&str> = raw.as_deref().unwrap_or("").split(',').collect();
        while names.last() == Some(&"") {
            names.pop();
        }
        lock_unpoisoned(&self.state).forced_scoped_storage_app_whitelist =
            Some(names.into_iter().map(str::to_owned).collect());
        Ok(())
    }

    /// API-34 `SystemService.PHASE_ACTIVITY_MANAGER_READY` gate.
    ///
    /// The D04 activity-interceptor registration is not faked.  The caller must attach the real
    /// ATMS owner before this phase; only then do we start every already-running user in the
    /// exact phase order.
    pub fn on_activity_manager_ready(&self) -> Result<(), String> {
        self.require_started()?;
        for user_id in self.user_ids()? {
            if self.dependencies.users.is_user_running(user_id)? {
                self.on_start_user(user_id)?;
            }
        }
        // The API-34 phase first forces running-user initialization, then invokes the Internal
        // activity-interceptor registration. Keep a missing D04 attachment at that exact latter
        // edge instead of moving it ahead of the User/Permission transitions.
        let activity_task = lock_unpoisoned(&self.activity_task)
            .clone()
            .ok_or_else(|| {
                "PermissionPolicy ACTIVITY_MANAGER_READY requires the real D04 ActivityTaskManager attachment"
                    .to_owned()
            })?;
        activity_task.register_permission_policy_activity_interceptor(self.self_arc()?)?;
        let deferred = {
            let mut state = lock_unpoisoned(&self.state);
            matches!(std::mem::replace(&mut state.initial_user_sensitive_update,
                InitialUserSensitiveUpdate::Ready), InitialUserSensitiveUpdate::Deferred)
        };
        if deferred {
            self.enqueue_permission_event(
                PermissionThreadEvent::UpdateUserSensitive { user_id: SYSTEM_USER_ID },
                0,
                WHAT_UPDATE_USER_SENSITIVE,
            )?;
        }
        Ok(())
    }

    /// API-34 `PHASE_DEVICE_SPECIFIC_SERVICES_READY` gate.  Telephony remains its original D06
    /// authority; the policy does not invent carrier privileges or a broadcast receiver.
    pub fn on_device_specific_services_ready(&self) -> Result<(), String> {
        self.require_started()?;
        let telephony = lock_unpoisoned(&self.telephony)
            .clone()
            .ok_or_else(|| {
                "PermissionPolicy DEVICE_SPECIFIC_SERVICES_READY requires the real D06 Telephony attachment"
                    .to_owned()
            })?;
        let service = self.self_arc()?;
        let carrier_observer: Arc<dyn PermissionPolicyCarrierPrivilegesObserver> = service;
        telephony.register_permission_policy_carrier_callbacks(carrier_observer)
    }

    pub fn on_boot_completed(&self) -> Result<(), String> {
        self.require_started()?;
        lock_unpoisoned(&self.state).boot_completed = true;
        Ok(())
    }

    /// PermissionPolicy's own boot-complete state for the later D04 notification-policy path.
    /// The state is not mirrored into ActivityTaskManager, NotificationManager or Keyguard.
    pub fn boot_completed(&self) -> Result<bool, String> {
        self.require_started()?;
        Ok(lock_unpoisoned(&self.state).boot_completed)
    }

    pub fn on_user_starting(&self, user_id: u32) -> Result<(), String> {
        self.require_started()?;
        self.on_start_user(user_id)
    }

    fn on_start_user(&self, user_id: u32) -> Result<(), String> {
        // Original isStarted check only; no in-flight user marker or lock across external calls.
        if self.is_started(user_id) {
            return Ok(());
        }
        trace_startup("PermissionPolicy.grantDefaultRuntimePermissions", || {
            self.grant_or_upgrade_default_runtime_permissions_if_needed(user_id)
        })?;

        let callback = {
            let mut state = lock_unpoisoned(&self.state);
            state.started_users.insert(user_id);
            state.initialized_callback.clone()
        };

        // API 34 marks the user started before the forced all-package synchronization, and calls
        // the PermissionManager callback only after that synchronization returns.
        self.synchronize_permissions_and_app_ops_for_user(user_id)?;
        if let Some(callback) = callback {
            trace_startup("PermissionPolicy.onInitialized", || callback.on_initialized(user_id))
                .map_err(|error| {
                    format!("PermissionPolicy initialized callback failed for user {user_id}: {error}")
                })?;
        }
        Ok(())
    }

    fn grant_or_upgrade_default_runtime_permissions_if_needed(
        &self,
        user_id: u32,
    ) -> Result<(), String> {
        let upgrade_needed = self
            .dependencies
            .package
            .is_permission_upgrade_needed(user_id)
            .map_err(|error| {
                format!(
                    "PermissionPolicy runtime-permission upgrade-needed query failed for user {user_id}: {error}"
                )
            })?;
        if !upgrade_needed {
            return Ok(());
        }

        // API 34 constructs the target-user manager with PermissionThread.getHandler(), then
        // blocks for a callback delivered by the Executor belonging to that same singleton.
        let permission_thread = PermissionThread::process_shared()
            .map_err(|error| format!("PermissionPolicy android.perm access failed: {error}"))?;
        let handler = permission_thread.handler();
        let callback_executor: Arc<dyn Executor> = Arc::new(permission_thread.executor());
        let future = CompletableFuture::new();
        let completion = future.clone();
        self
            .dependencies
            .controller
            .grant_or_upgrade_default_runtime_permissions_if_needed(
                user_id,
                &handler,
                callback_executor,
                Box::new(move |successful| {
                    let result = if successful {
                        Ok(())
                    } else {
                        let message = format!(
                            "Error granting/upgrading runtime permissions for user {user_id}"
                        );
                        native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::SYSTEM,
                            "PermissionPolicyService", &message, None);
                        Err(message)
                    };
                    completion.complete(result);
                }),
            )
            .map_err(|error| {
                format!(
                    "PermissionPolicy default runtime-permission grant/upgrade failed for user {user_id}: {error}"
                )
            })?;
        // AndroidFuture.get() has no separate wall-clock deadline. Shared Thread owns park,
        // interruption and wakeup; only the connector owns the remote request timeout.
        future.get().map_err(|error| format!(
            "PermissionPolicy runtime-permission callback wait failed for user {user_id}: {error}"
        ))?.as_ref().clone()?;

        self.dependencies
            .controller
            .update_user_sensitive(user_id, &handler)
            .map_err(|error| {
                format!(
                    "PermissionPolicy user-sensitive update after upgrade failed for user {user_id}: {error}"
                )
            })?;
        self.dependencies
            .package
            .update_runtime_permissions_fingerprint(user_id)
            .map_err(|error| {
                format!(
                    "PermissionPolicy runtime-permissions fingerprint update failed for user {user_id}: {error}"
                )
            })
    }

    pub fn on_user_stopping(&self, user_id: u32) -> Result<(), String> {
        self.require_started()?;
        let mut state = lock_unpoisoned(&self.state);
        state.started_users.remove(&user_id);
        Ok(())
    }

    /// Drains asynchronous dispatch failures retained by this owner.  These are diagnostics only
    /// and do not mutate Package, Permission, AppOps, User or external readiness state.
    pub fn drain_diagnostics(&self) -> Vec<PermissionPolicyDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.state).diagnostics)
    }

    /// D05 Storage attachment.  It may occur after Permission's system-ready pass because
    /// storage facts are consulted only at the live soft-restricted decision point.
    pub fn attach_storage_authority(
        &self,
        authority: Arc<dyn PermissionPolicyStorageAuthority>,
    ) -> Result<(), String> {
        attach_once(
            &self.storage,
            authority,
            "PermissionPolicy D05 Storage authority",
        )
    }

    /// D05 Settings attachment for the real USER_SETUP_COMPLETE read in the package receiver.
    pub fn attach_setup_complete_authority(
        &self,
        authority: Arc<dyn PermissionPolicySetupCompleteAuthority>,
    ) -> Result<(), String> {
        attach_once(
            &self.setup_complete,
            authority,
            "PermissionPolicy D05 Settings setup-complete authority",
        )
    }

    pub fn attach_activity_task_authority(
        &self,
        authority: Arc<dyn PermissionPolicyActivityTaskAuthority>,
    ) -> Result<(), String> {
        attach_once(
            &self.activity_task,
            authority,
            "PermissionPolicy D04 ActivityTaskManager authority",
        )
    }

    /// Late AttributeCache/Resources attachment for the launched Activity's theme lookup.
    pub fn attach_activity_theme_source(
        &self,
        source: Arc<dyn PermissionPolicyActivityThemeSource>,
    ) -> Result<(), String> {
        attach_once(&self.activity_theme, source, "PermissionPolicy Activity theme source")
    }


    pub fn attach_telephony_authority(
        &self,
        authority: Arc<dyn PermissionPolicyTelephonyAuthority>,
    ) -> Result<(), String> {
        attach_once(
            &self.telephony,
            authority,
            "PermissionPolicy D06 Telephony authority",
        )
    }

    fn on_package_added_internal(&self, package_name: &str, app_id: u32) -> Result<(), String> {
        self.require_accepting_events()?;
        for user_id in self.user_ids()? {
            if self.is_started(user_id) {
                self.synchronize_package_permissions_and_app_ops_for_user(package_name, user_id)?;
            }
        }
        let _ = app_id;
        Ok(())
    }

    fn on_package_changed_internal(&self, package_name: &str, app_id: u32) -> Result<(), String> {
        self.require_accepting_events()?;
        for user_id in self.user_ids()? {
            if self.is_started(user_id) {
                self.synchronize_package_permissions_and_app_ops_for_user(package_name, user_id)?;
                self.reset_app_op_permissions_if_not_requested_for_uid(signed_android_uid(
                    compose_uid(user_id, app_id)?,
                )?)?;
            }
        }
        Ok(())
    }

    fn on_package_removed_internal(&self, _package_name: &str, app_id: u32) -> Result<(), String> {
        self.require_accepting_events()?;
        for user_id in self.user_ids()? {
            if self.is_started(user_id) {
                self.reset_app_op_permissions_if_not_requested_for_uid(signed_android_uid(
                    compose_uid(user_id, app_id)?,
                )?)?;
            }
        }
        Ok(())
    }

    fn on_runtime_permission_state_changed_internal(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), String> {
        self.require_accepting_events()?;
        self.schedule_package_synchronization(package_name, user_id)
    }

    fn on_app_op_changed_internal(
        &self,
        _op: i32,
        uid: i32,
        package_name: Option<&str>,
    ) -> Result<(), String> {
        self.require_accepting_events()?;
        let user_id = app_ops_callback_user_id(uid)?;
        let mut errors = Vec::new();
        if let Some(package_name) = package_name {
            if let Err(error) = self.schedule_package_synchronization(package_name, user_id) {
                errors.push(error);
            }
        }
        if let Err(error) = self.schedule_uid_reset(uid) {
            errors.push(error);
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    fn on_package_broadcast_internal(&self, uid: u32) -> Result<(), String> {
        self.require_accepting_events()?;
        let setup_complete = lock_unpoisoned(&self.setup_complete)
            .clone()
            .ok_or_else(|| {
                "PermissionPolicy package receiver requires the real D05 Settings USER_SETUP_COMPLETE authority"
                    .to_owned()
            })?;
        let setup_state = setup_complete.user_setup_complete_state()?;
        if !self.dependencies.package.has_package_for_uid(uid)? {
            return Ok(());
        }
        if setup_state == PermissionPolicyUserSetupState::Incomplete {
            let mut state = lock_unpoisoned(&self.state);
            if !state.user_setup_uids.contains(&uid) {
                state.user_setup_uids.push(uid);
            }
            return Ok(());
        }

        // The Java receiver drains the retained list from its tail, then updates the new UID.
        let mut queued = {
            let mut state = lock_unpoisoned(&self.state);
            std::mem::take(&mut state.user_setup_uids)
        };
        let handler = self.permission_handler()?;
        while let Some(queued_uid) = queued.pop() {
            self.dependencies
                .controller
                .update_user_sensitive_for_app(queued_uid, &handler)?;
        }
        self.dependencies
            .controller
            .update_user_sensitive_for_app(uid, &handler)
    }

    fn on_multi_sim_config_changed_internal(&self) -> Result<(), String> {
        self.require_accepting_events()?;
        let telephony = lock_unpoisoned(&self.telephony).clone().ok_or_else(|| {
            "PermissionPolicy multi-SIM callback requires the real D06 Telephony attachment"
                .to_owned()
        })?;
        telephony.unregister_permission_policy_carrier_callbacks()?;
        let observer: Arc<dyn PermissionPolicyCarrierPrivilegesObserver> = self.self_arc()?;
        telephony.register_permission_policy_carrier_callbacks(observer)
    }

    fn on_carrier_privileges_changed_internal(
        &self,
        logical_slot_id: i32,
        _privileged_package_names: &[String],
        _privileged_uids: &[u32],
    ) -> Result<(), String> {
        self.require_accepting_events()?;
        let telephony = lock_unpoisoned(&self.telephony).clone().ok_or_else(|| {
            "PermissionPolicy carrier-privileges callback requires the real D06 Telephony attachment"
                .to_owned()
        })?;
        let Some(package_name) =
            telephony.carrier_service_package_for_logical_slot(logical_slot_id)?
        else {
            return Ok(());
        };

        // PermissionPolicy's API-34 callback ignores the incoming privilege sets.  It resolves
        // the carrier-service package, skips users in which that package is absent, and delegates
        // the actual default grant to Permission's LegacyPermissionManager owner.
        for user_id in self.user_ids()? {
            if self
                .dependencies
                .package
                .package_for_user(&package_name, user_id)?
                .is_some()
            {
                self.dependencies
                    .permission
                    .grant_default_permissions_to_carrier_service_app(&package_name, user_id)?;
            }
        }
        Ok(())
    }

    fn schedule_package_synchronization(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), String> {
        if !self.is_started(user_id) {
            return Ok(());
        }
        let key = (user_id, package_name.to_owned());
        {
            let mut state = lock_unpoisoned(&self.state);
            if !state.scheduled_package_syncs.insert(key.clone()) {
                return Ok(());
            }
        }
        let result = self.enqueue_foreground_event(
            ForegroundEvent::SynchronizePackage {
                package_name: package_name.to_owned(),
                user_id,
            },
            WHAT_SYNCHRONIZE_PACKAGE,
        );
        if result.is_err() {
            lock_unpoisoned(&self.state)
                .scheduled_package_syncs
                .remove(&key);
        }
        result
    }

    fn schedule_uid_reset(&self, uid: i32) -> Result<(), String> {
        if !self.is_started(app_ops_callback_user_id(uid)?) {
            return Ok(());
        }
        {
            let mut state = lock_unpoisoned(&self.state);
            if !state.scheduled_uid_resets.insert(uid) {
                return Ok(());
            }
        }
        let result = self.enqueue_permission_event(
            PermissionThreadEvent::ResetAppOpsForUid { uid },
            0,
            WHAT_RESET_APP_OPS_FOR_UID,
        );
        if result.is_err() {
            lock_unpoisoned(&self.state)
                .scheduled_uid_resets
                .remove(&uid);
        }
        result
    }

    fn synchronize_package_permissions_and_app_ops_for_user(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), String> {
        lock_unpoisoned(&self.state)
            .scheduled_package_syncs
            .remove(&(user_id, package_name.to_owned()));
        let Some(package) = self.dependencies.package.package_for_user(package_name, user_id)? else {
            return Ok(());
        };
        let mut packages = vec![package];
        for shared_name in self
            .dependencies
            .package
            .shared_uid_packages_for_package(package_name, user_id)?
        {
            if let Some(shared) = self
                .dependencies
                .package
                .package_for_user(&shared_name, user_id)?
            {
                packages.push(shared);
            }
        }
        let plan = self.build_synchronization_plan(user_id, &packages)?;
        self.apply_synchronization_plan(plan)
    }

    fn synchronize_permissions_and_app_ops_for_user(&self, user_id: u32) -> Result<(), String> {
        let packages = trace_startup("PermissionPolicy.collectPackages", || {
            let names = self.dependencies.package.package_names_in_scan_order()?;
            ensure_unique_package_names(&names, "PermissionPolicy Package scan")?;
            let mut packages = Vec::with_capacity(names.len());
            for package_name in names {
                if let Some(package) =
                    self.dependencies.package.package_for_user(&package_name, user_id)?
                {
                    packages.push(package);
                }
            }
            Ok::<_, String>(packages)
        })?;
        let plan = trace_startup("PermissionPolicy.planAppOps", || {
            self.build_synchronization_plan(user_id, &packages)
        })?;
        trace_startup("PermissionPolicy.applyAppOps", || self.apply_synchronization_plan(plan))
    }

    fn build_synchronization_plan<'packages>(
        &self,
        user_id: u32,
        packages: &'packages [PermissionPolicyPackageSnapshot],
    ) -> Result<SynchronizationPlan<'packages>, String> {
        let definitions = self.dependencies.permission.permission_definition_snapshot()?;
        let mut plan = SynchronizationPlan::default();
        for package in packages {
            validate_package_user(package, user_id)?;
            if package.uid == 0 || package.uid == SYSTEM_UID {
                continue;
            }
            for permission_name in package.requested_permissions.names() {
                let Some(definition) = definitions.get(permission_name) else {
                    continue;
                };
                self.add_permission_app_op(&mut plan, package, user_id, definition, &definitions)?;
                self.add_extra_app_op(&mut plan, package, user_id, definition)?;
            }
        }
        Ok(plan)
    }

    fn add_permission_app_op<'packages>(
        &self,
        plan: &mut SynchronizationPlan<'packages>,
        package: &'packages PermissionPolicyPackageSnapshot,
        user_id: u32,
        definition: &PermissionDefinition,
        definitions: &PermissionDefinitionSnapshot,
    ) -> Result<(), String> {
        if !definition.is_runtime() {
            return Ok(());
        }
        let state = self.dependencies.permission.permission_state(
            &package.package_name,
            user_id,
            definition.name(),
        )?;
        if state.review_required {
            return Ok(());
        }
        let Some(metadata) = self.dependencies.appops.permission_op(definition.name())? else {
            return Ok(());
        };
        validate_permission_app_op_metadata(&metadata, definition.name())?;
        let op = metadata.switch_op;
        let grant = self.should_grant_app_op(package, user_id, definition, state)?;
        let mode = if grant {
            match definition.background_permission() {
                Some(background) => {
                    let background_granted = match definitions.get(background) {
                        Some(background_definition) => {
                            let state = self.dependencies.permission.permission_state(
                                &package.package_name,
                                user_id,
                                background,
                            )?;
                            self.should_grant_app_op(
                                package,
                                user_id,
                                background_definition,
                                state,
                            )?
                        }
                        None => false,
                    };
                    if background_granted {
                        PermissionPolicyAppOpMode::Allowed
                    } else {
                        PermissionPolicyAppOpMode::Foreground
                    }
                }
                None => PermissionPolicyAppOpMode::Allowed,
            }
        } else {
            PermissionPolicyAppOpMode::Ignored
        };
        plan.push_mode(
            mode,
            OpToChange {
                uid: package.uid,
                package_name: &package.package_name,
                op,
            },
        );
        Ok(())
    }

    fn should_grant_app_op(
        &self,
        package: &PermissionPolicyPackageSnapshot,
        user_id: u32,
        definition: &PermissionDefinition,
        state: PermissionPolicyGrantState,
    ) -> Result<bool, String> {
        if !state.granted || state.revoked_compat {
            return Ok(false);
        }
        if definition.is_hard_restricted() && state.apply_restriction {
            return Ok(false);
        }
        if definition.is_soft_restricted() {
            return self.may_grant_soft_restricted_permission(
                package,
                user_id,
                definition.name(),
                state,
            );
        }
        Ok(true)
    }

    fn add_extra_app_op<'packages>(
        &self,
        plan: &mut SynchronizationPlan<'packages>,
        package: &'packages PermissionPolicyPackageSnapshot,
        user_id: u32,
        definition: &PermissionDefinition,
    ) -> Result<(), String> {
        if !definition.is_soft_restricted() {
            return Ok(());
        }
        let op = soft_restricted_extra_app_op(definition.name());
        if op == OP_NONE {
            return Ok(());
        }
        // `SoftRestrictedPermissionPolicy.forPermission` resolves all target-SDK, permission-flag,
        // shared-UID and Storage facts before the policy's extra-op decision is consumed. Keep
        // those reads ahead of AppOps metadata validation, which occurs while applying the plan.
        let mode = self.extra_soft_restricted_op_mode(package, user_id, definition.name())?;
        plan.push_extra_mode(
            mode,
            OpToChange {
                uid: package.uid,
                package_name: &package.package_name,
                op,
            },
        );
        Ok(())
    }

    fn extra_soft_restricted_op_mode(
        &self,
        package: &PermissionPolicyPackageSnapshot,
        user_id: u32,
        permission_name: &str,
    ) -> Result<ExtraAppOpMode, String> {
        if permission_name != READ_EXTERNAL_STORAGE {
            return Err(format!(
                "PermissionPolicy has no API-34 extra-AppOp policy for soft-restricted permission {permission_name}"
            ));
        }
        let state = self.dependencies.permission.permission_state(
            &package.package_name,
            user_id,
            permission_name,
        )?;
        let context = self.storage_context(package, user_id, state)?;
        let may_allow = !context.state.apply_restriction
            && !context.forced_scoped_storage
            && context.minimum_target_sdk < ANDROID_R_API_LEVEL
            && (context.write_media_storage_granted
                || context.has_legacy_external_storage
                || context.uid_requested_legacy_external_storage);
        if may_allow {
            return Ok(ExtraAppOpMode::Allow);
        }
        let may_deny_if_granted = if context.minimum_target_sdk < ANDROID_R_API_LEVEL {
            true
        } else {
            context.state.apply_restriction
                || context.forced_scoped_storage
                || !package.preserve_legacy_external_storage
        };
        Ok(if may_deny_if_granted {
            ExtraAppOpMode::Ignore
        } else {
            ExtraAppOpMode::IgnoreIfNotAllowed
        })
    }

    fn may_grant_soft_restricted_permission(
        &self,
        package: &PermissionPolicyPackageSnapshot,
        user_id: u32,
        permission_name: &str,
        state: PermissionPolicyGrantState,
    ) -> Result<bool, String> {
        match permission_name {
            READ_EXTERNAL_STORAGE => {
                // `forPermission` eagerly resolves every storage/shared-UID fact before its
                // returned policy's `mayGrantPermission` is invoked, even when exempt.
                let context = self.storage_context(package, user_id, state)?;
                Ok(context.state.restriction_exempt
                    || context.minimum_target_sdk >= ANDROID_Q_API_LEVEL)
            }
            WRITE_EXTERNAL_STORAGE => {
                let minimum_target_sdk = self
                    .uid_packages_including(package, user_id)?
                    .iter()
                    .map(|candidate| candidate.target_sdk_version)
                    .min()
                    .ok_or_else(|| {
                        format!("Package returned no members for UID {}", package.uid)
                    })?;
                Ok(state.restriction_exempt || minimum_target_sdk >= ANDROID_Q_API_LEVEL)
            }
            _ => Ok(true),
        }
    }

    fn storage_context(
        &self,
        package: &PermissionPolicyPackageSnapshot,
        user_id: u32,
        state: PermissionPolicyGrantState,
    ) -> Result<StoragePolicyContext, String> {
        let storage = lock_unpoisoned(&self.storage)
            .clone()
            .ok_or_else(|| {
                "PermissionPolicy soft-restricted storage decision requires the real D05 StorageManager authority"
                    .to_owned()
            })?;
        // Preserve API-34 SoftRestrictedPermissionPolicy.forPermission's fact-read order: current
        // permission flags, legacy-storage mount state, shared-UID requested-legacy state,
        // WRITE_MEDIA_STORAGE grants, minimum target SDK, then forced-scoped-storage policy.
        let has_legacy_external_storage = storage.has_legacy_external_storage(package.uid)?;
        let uid_packages = self.uid_packages_including(package, user_id)?;
        let uid_requested_legacy_external_storage = uid_packages
            .iter()
            .any(|candidate| candidate.requested_legacy_external_storage);
        let mut write_media_storage_granted = false;
        for candidate in &uid_packages {
            if self
                .dependencies
                .permission
                .permission_state(&candidate.package_name, user_id, WRITE_MEDIA_STORAGE)?
                .granted
            {
                write_media_storage_granted = true;
                break;
            }
        }
        let minimum_target_sdk = uid_packages
            .iter()
            .map(|candidate| candidate.target_sdk_version)
            .min()
            .ok_or_else(|| format!("Package returned no members for UID {}", package.uid))?;
        let forced_scoped_storage = lock_unpoisoned(&self.state)
            .forced_scoped_storage_app_whitelist
            .as_ref()
            .ok_or_else(|| "PermissionPolicy soft-restricted static configuration was not initialized".to_owned())?
            .contains(&package.package_name);
        Ok(StoragePolicyContext {
            state,
            minimum_target_sdk,
            uid_requested_legacy_external_storage,
            write_media_storage_granted,
            has_legacy_external_storage,
            forced_scoped_storage,
        })
    }

    fn uid_packages(
        &self,
        uid: u32,
        user_id: u32,
    ) -> Result<Vec<PermissionPolicyPackageSnapshot>, String> {
        let names = self.dependencies.package.package_names_for_uid(uid)?;
        ensure_unique_package_names(&names, "PermissionPolicy UID package list")?;
        let mut packages = Vec::with_capacity(names.len());
        for name in names {
            let Some(package) = self
                .dependencies
                .package
                .package_for_user(&name, user_id)?
            else {
                // `getMinimumTargetSDK` and the storage helpers catch NameNotFoundException for
                // a shared-UID package absent from this user. Preserve that per-user skip rather
                // than converting it into a fabricated grant or a global Package failure.
                continue;
            };
            if package.uid != uid {
                return Err(format!(
                    "Package UID list returned {name:?} with UID {}, expected {uid}",
                    package.uid
                ));
            }
            packages.push(package);
        }
        Ok(packages)
    }

    /// API 34 starts shared-UID policy from the package being evaluated, then ignores sibling
    /// names which cannot be resolved for this user. Package remains authoritative for both the
    /// UID membership list and every returned snapshot.
    fn uid_packages_including(
        &self,
        package: &PermissionPolicyPackageSnapshot,
        user_id: u32,
    ) -> Result<Vec<PermissionPolicyPackageSnapshot>, String> {
        let mut packages = vec![package.clone()];
        for candidate in self.uid_packages(package.uid, user_id)? {
            if candidate.package_name != package.package_name {
                packages.push(candidate);
            }
        }
        Ok(packages)
    }

    fn apply_synchronization_plan(&self, plan: SynchronizationPlan<'_>) -> Result<(), String> {
        let mut already_set = BTreeSet::new();
        for change in plan.allow {
            let key = (change.uid, change.op);
            self.set_uid_mode(change, PermissionPolicyAppOpMode::Allowed)?;
            already_set.insert(key);
        }
        for change in plan.foreground {
            if already_set.insert((change.uid, change.op)) {
                self.set_uid_mode(change, PermissionPolicyAppOpMode::Foreground)?;
            }
        }
        for change in plan.ignore {
            if already_set.insert((change.uid, change.op)) {
                self.set_uid_mode(change, PermissionPolicyAppOpMode::Ignored)?;
            }
        }
        for change in plan.ignore_if_not_allowed {
            if already_set.contains(&(change.uid, change.op)) {
                continue;
            }
            let metadata = self.dependencies.appops.explicit_op_metadata(change.op)?;
            validate_explicit_app_op_metadata(&metadata, change.op)?;
            let current = self.dependencies.appops.check_op_raw(
                metadata.requested_op,
                change.uid,
                change.package_name,
            )?;
            if current != PermissionPolicyAppOpMode::Allowed {
                if current != PermissionPolicyAppOpMode::Ignored {
                    self.dependencies
                        .appops
                        .set_uid_mode_from_permission_policy(
                            metadata.requested_op,
                            change.uid,
                            PermissionPolicyAppOpMode::Ignored,
                        )?;
                }
                already_set.insert((change.uid, change.op));
            }
        }
        Ok(())
    }

    fn set_uid_mode(
        &self,
        change: OpToChange<'_>,
        mode: PermissionPolicyAppOpMode,
    ) -> Result<(), String> {
        let metadata = self.dependencies.appops.explicit_op_metadata(change.op)?;
        validate_explicit_app_op_metadata(&metadata, change.op)?;
        let old = self.dependencies.appops.check_op_raw(
            metadata.requested_op,
            change.uid,
            change.package_name,
        )?;
        if old == mode {
            return Ok(());
        }
        self.dependencies
            .appops
            .set_uid_mode_from_permission_policy(metadata.requested_op, change.uid, mode)?;
        let new = self.dependencies.appops.check_op_raw(
            metadata.requested_op,
            change.uid,
            change.package_name,
        )?;
        if new != mode {
            self.dependencies
                .appops
                .set_package_mode_from_permission_policy(
                    metadata.requested_op,
                    change.uid,
                    change.package_name,
                    metadata.default_mode,
                )?;
        }
        Ok(())
    }

    fn reset_app_op_permissions_if_not_requested_for_uid(&self, uid: i32) -> Result<(), String> {
        lock_unpoisoned(&self.state)
            .scheduled_uid_resets
            .remove(&uid);
        // AppOps uses UID_ANY for a mode change not scoped to one UID. API 34 still queues this
        // callback on android.perm, then PackageManager.getPackagesForUid(UID_ANY) yields no
        // packages and the reset returns. Preserve that scheduling/cleanup without converting the
        // sentinel into an application UID or asking Package to accept an invalid identity.
        if uid == UID_ANY {
            return Ok(());
        }
        let uid = u32::try_from(uid).map_err(|_| {
            format!("PermissionPolicy received illegal AppOps callback UID sentinel {uid}")
        })?;
        let user_id = uid / PER_USER_RANGE;
        let packages = self.uid_packages(uid, user_id)?;
        if packages.is_empty() {
            return Ok(());
        }
        let requested = packages
            .iter()
            .flat_map(|package| package.requested_permissions.names().iter().cloned())
            .collect::<BTreeSet<_>>();
        let app_op_permissions = lock_unpoisoned(&self.state).app_op_permissions.clone();
        for permission_name in app_op_permissions {
            if requested.contains(&permission_name) {
                continue;
            }
            let metadata = self
                .dependencies
                .appops
                .permission_op(&permission_name)?
                .ok_or_else(|| {
                    format!(
                        "PermissionPolicy watched AppOp permission {permission_name:?} lost its AppOps mapping"
                    )
                })?;
            validate_permission_app_op_metadata(&metadata, &permission_name)?;
            for package in &packages {
                let mode = self.dependencies.appops.check_op_raw(
                    metadata.requested_op,
                    uid,
                    &package.package_name,
                )?;
                if mode != metadata.default_mode {
                    self.dependencies
                        .appops
                        .set_uid_mode_from_permission_policy(
                            metadata.requested_op,
                            uid,
                            metadata.default_mode,
                        )?;
                    self.dependencies
                        .appops
                        .set_package_mode_from_permission_policy(
                            metadata.requested_op,
                            uid,
                            &package.package_name,
                            metadata.default_mode,
                        )?;
                }
            }
        }
        Ok(())
    }

    fn dispatch_permission_event(&self, event: PermissionThreadEvent) {
        match event {
            PermissionThreadEvent::ResetAppOpsForUid { uid } => {
                if let Err(error) = self.reset_app_op_permissions_if_not_requested_for_uid(uid) {
                    self.record_diagnostic(
                        PermissionPolicyDiagnostic::PermissionThreadResetFailed { uid, error },
                    );
                }
            }
            PermissionThreadEvent::UpdateUserSensitive { user_id } => {
                {
                    let mut state = lock_unpoisoned(&self.state);
                    // A slow boot can reach the original 60 s deadline before AMS allows
                    // app processes to start. An early bind holds PermissionController
                    // until finishBooting, which itself needs its runtime-permission callback.
                    if !matches!(state.initial_user_sensitive_update, InitialUserSensitiveUpdate::Ready) {
                        state.initial_user_sensitive_update = InitialUserSensitiveUpdate::Deferred;
                        return;
                    }
                }
                let result = self.permission_handler().and_then(|handler| {
                    self.dependencies
                        .controller
                        .update_user_sensitive(user_id, &handler)
                });
                if let Err(error) = result {
                    self.record_diagnostic(PermissionPolicyDiagnostic::UserSensitiveUpdateFailed {
                        user_id,
                        error,
                    });
                }
            }
        }
    }

    fn dispatch_foreground_event(&self, event: ForegroundEvent) {
        match event {
            ForegroundEvent::SynchronizePackage {
                package_name,
                user_id,
            } => {
                if let Err(error) = self
                    .synchronize_package_permissions_and_app_ops_for_user(&package_name, user_id)
                {
                    self.record_diagnostic(
                        PermissionPolicyDiagnostic::ForegroundSynchronizationFailed {
                            package_name,
                            user_id,
                            error,
                        },
                    );
                }
            }
        }
    }

    fn dispatch_main_event(&self, event: MainEvent) {
        match event {
            MainEvent::ShowNotificationPrompt(info) => {
                if let Err(error) = self.show_notification_prompt_if_needed(&info) {
                    panic!("PermissionPolicy main Handler notification prompt failed: {error}");
                }
            }
        }
    }

    fn show_notification_prompt_if_needed(
        &self,
        info: &PermissionPolicyActivityLaunchInfo,
    ) -> Result<(), String> {
        if info.task.task_id == -1 {
            return Ok(());
        }
        let package = self.dependencies.package.package_for_user(
            &info.activity_package, info.task.user_id,
        )?;
        let Some(package) = package else {
            log::warn!("Cannot check for Notification prompt, no package for {}", info.activity_package);
            return Ok(());
        };
        if info.activity_package == self.dependencies.package_manager.permission_controller_package_name()?
            || package.target_sdk_version < ANDROID_M_API_LEVEL
        {
            return Ok(());
        }
        if !lock_unpoisoned(&self.state).boot_completed {
            return Ok(());
        }
        if !package.requested_permissions.contains(POST_NOTIFICATIONS) {
            return Ok(());
        }
        Err("PermissionPolicy notification prompt Package/Permission/Notification/Keyguard/Context consumer path is unfinished".to_owned())
    }

    fn enqueue_permission_event(
        &self,
        event: PermissionThreadEvent,
        delay_millis: u64,
        what: i32,
    ) -> Result<(), String> {
        self.ensure_queues()?;
        let queues = lock_unpoisoned(&self.queues);
        let queues = queues
            .as_ref()
            .ok_or_else(|| "PermissionPolicy android.perm queue was not created".to_owned())?;
        let options = MessageOptions {
            what,
            object_token: Some(queues.permission_token),
            ..MessageOptions::default()
        };
        if delay_millis == 0 {
            queues.permission.send(event, options)
        } else {
            queues.permission.send_delayed(event, delay_millis, options)
        }
        .map_err(|error| format!("PermissionPolicy android.perm Handler rejected event: {error}"))
    }

    fn enqueue_foreground_event(&self, event: ForegroundEvent, what: i32) -> Result<(), String> {
        self.ensure_queues()?;
        let queues = lock_unpoisoned(&self.queues);
        let queues = queues
            .as_ref()
            .ok_or_else(|| "PermissionPolicy foreground queue was not created".to_owned())?;
        queues
            .foreground
            .send(
                event,
                MessageOptions {
                    what,
                    object_token: Some(queues.foreground_token),
                    ..MessageOptions::default()
                },
            )
            .map_err(|error| {
                format!("PermissionPolicy FgThread Handler rejected synchronization: {error}")
            })
    }

    fn ensure_queues(&self) -> Result<(), String> {
        let mut queues = lock_unpoisoned(&self.queues);
        if queues.is_some() {
            return Ok(());
        }
        let service = self.self_arc()?;
        let permission_thread = PermissionThread::process_shared()
            .map_err(|error| format!("PermissionPolicy android.perm start failed: {error}"))?;
        let permission_dispatcher: Arc<dyn TypedEventDispatcher<PermissionThreadEvent>> =
            Arc::new(PermissionThreadDispatcher {
                service: Arc::downgrade(&service),
            });
        let foreground_dispatcher: Arc<dyn TypedEventDispatcher<ForegroundEvent>> =
            Arc::new(ForegroundDispatcher {
                service: Arc::downgrade(&service),
            });
        let main_dispatcher: Arc<dyn TypedEventDispatcher<MainEvent>> =
            Arc::new(MainDispatcher {
                service: Arc::downgrade(&service),
            });
        *queues = Some(PolicyQueues {
            permission: permission_thread.handler().typed(permission_dispatcher),
            foreground: self
                .dependencies
                .foreground_handler
                .typed(foreground_dispatcher),
            main: self.dependencies.main_handler.typed(main_dispatcher),
            permission_token: ObjectToken::new(),
            foreground_token: ObjectToken::new(),
            main_token: ObjectToken::new(),
        });
        Ok(())
    }

    fn permission_handler(&self) -> Result<Handler, String> {
        self.ensure_queues()?;
        PermissionThread::process_shared()
            .map(|thread| thread.handler())
            .map_err(|error| format!("PermissionPolicy android.perm access failed: {error}"))
    }

    fn self_arc(&self) -> Result<Arc<Self>, String> {
        lock_unpoisoned(&self.self_reference)
            .upgrade()
            .ok_or_else(|| "PermissionPolicy service was released during attachment".to_owned())
    }

    fn is_started(&self, user_id: u32) -> bool {
        lock_unpoisoned(&self.state)
            .started_users
            .contains(&user_id)
    }

    fn user_ids(&self) -> Result<Vec<u32>, String> {
        let users = self.dependencies.users.user_ids()?;
        ensure_unique_user_ids(&users)?;
        Ok(users)
    }

    fn require_started(&self) -> Result<(), String> {
        match &lock_unpoisoned(&self.state).lifecycle {
            PolicyLifecycle::Started => Ok(()),
            PolicyLifecycle::New | PolicyLifecycle::Starting => {
                Err("PermissionPolicy has not completed onStart".to_owned())
            }
            PolicyLifecycle::Failed(error) => {
                Err(format!("PermissionPolicy onStart failed: {error}"))
            }
            PolicyLifecycle::Detached => {
                Err("PermissionPolicy has detached shared queues".to_owned())
            }
        }
    }

    fn require_accepting_events(&self) -> Result<(), String> {
        match &lock_unpoisoned(&self.state).lifecycle {
            PolicyLifecycle::Starting | PolicyLifecycle::Started => Ok(()),
            PolicyLifecycle::New => {
                Err("PermissionPolicy received an event before onStart".to_owned())
            }
            PolicyLifecycle::Failed(error) => {
                Err(format!("PermissionPolicy onStart failed: {error}"))
            }
            PolicyLifecycle::Detached => {
                Err("PermissionPolicy has detached shared queues".to_owned())
            }
        }
    }

    fn record_diagnostic(&self, diagnostic: PermissionPolicyDiagnostic) {
        lock_unpoisoned(&self.state).diagnostics.push(diagnostic);
    }

    /// Removes only this owner's pending callbacks.  It never quits `android.perm` or
    /// `android.fg`, whose lifecycle remains process-wide.
    pub fn detach_shared_queues(&self) {
        {
            let mut state = lock_unpoisoned(&self.state);
            state.lifecycle = PolicyLifecycle::Detached;
            state.scheduled_package_syncs.clear();
            state.scheduled_uid_resets.clear();
        }
        if let Some(queues) = lock_unpoisoned(&self.queues).as_ref() {
            let _ = queues
                .permission
                .handler()
                .remove_callbacks_and_messages(Some(queues.permission_token));
            let _ = queues
                .foreground
                .handler()
                .remove_callbacks_and_messages(Some(queues.foreground_token));
        }
    }
}

impl PermissionPolicyPackageObserver for NativePermissionPolicyService {
    fn on_package_added(&self, package_name: &str, app_id: u32) -> Result<(), String> {
        self.on_package_added_internal(package_name, app_id)
    }

    fn on_package_changed(&self, package_name: &str, app_id: u32) -> Result<(), String> {
        self.on_package_changed_internal(package_name, app_id)
    }

    fn on_package_removed(&self, package_name: &str, app_id: u32) -> Result<(), String> {
        self.on_package_removed_internal(package_name, app_id)
    }
}

impl PermissionPolicyPackageBroadcastObserver for NativePermissionPolicyService {
    fn on_package_added_or_changed_broadcast(&self, uid: u32) -> Result<(), String> {
        self.on_package_broadcast_internal(uid)
    }
}

impl PermissionPolicyRuntimePermissionListener for NativePermissionPolicyService {
    fn on_runtime_permission_state_changed(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<(), String> {
        self.on_runtime_permission_state_changed_internal(package_name, user_id)
    }
}

impl PermissionPolicyAppOpsObserver for NativePermissionPolicyService {
    fn on_app_op_changed(
        &self,
        op: i32,
        uid: i32,
        package_name: Option<&str>,
    ) -> Result<(), String> {
        self.on_app_op_changed_internal(op, uid, package_name)
    }
}

impl PermissionPolicyMultiSimConfigObserver for NativePermissionPolicyService {
    fn on_multi_sim_config_changed(&self) -> Result<(), String> {
        self.on_multi_sim_config_changed_internal()
    }
}

impl PermissionPolicyCarrierPrivilegesObserver for NativePermissionPolicyService {
    fn on_carrier_privileges_changed(
        &self,
        logical_slot_id: i32,
        privileged_package_names: &[String],
        privileged_uids: &[u32],
    ) -> Result<(), String> {
        self.on_carrier_privileges_changed_internal(
            logical_slot_id,
            privileged_package_names,
            privileged_uids,
        )
    }
}

impl PermissionPolicyInitialization for NativePermissionPolicyService {
    fn permission_policy_initialized(&self, user_id: u32) -> Result<bool, String> {
        self.require_accepting_events()?;
        Ok(self.is_started(user_id))
    }

    fn set_on_initialized_callback(
        &self,
        callback: Arc<dyn PermissionPolicyInitializedCallback>,
    ) -> Result<(), String> {
        self.require_started()?;
        // This is a setter in API 34.  It replaces the previous callback and deliberately does
        // not replay already-started users.
        lock_unpoisoned(&self.state).initialized_callback = Some(callback);
        Ok(())
    }
}

impl PermissionSoftRestrictedPolicy for NativePermissionPolicyService {
    fn may_grant_permission(
        &self,
        package_name: &str,
        app_id: u32,
        user_id: u32,
        permission_name: &str,
    ) -> Result<bool, String> {
        self.require_accepting_events()?;
        let package = self
            .dependencies
            .package
            .package_for_user(package_name, user_id)?
            .ok_or_else(|| {
                format!(
                    "PermissionPolicy soft-restricted grant received absent package {package_name:?} for user {user_id}"
                )
            })?;
        let expected_uid = compose_uid(user_id, app_id)?;
        if package.uid != expected_uid {
            return Err(format!(
                "PermissionPolicy package {package_name:?} UID {} disagrees with user/appId {user_id}/{app_id}",
                package.uid
            ));
        }
        let state = self.dependencies.permission.permission_state(
            package_name,
            user_id,
            permission_name,
        )?;
        self.may_grant_soft_restricted_permission(&package, user_id, permission_name, state)
    }
}

fn is_launcher_intent(intent: &Intent) -> bool {
    intent.action.as_deref() == Some(ACTION_MAIN)
        && (intent.categories.contains(CATEGORY_LAUNCHER)
            || intent.categories.contains(CATEGORY_LEANBACK_LAUNCHER)
            || intent.categories.contains(CATEGORY_CAR_LAUNCHER))
}

fn is_task_started_from_launcher(package_name: &str, task: &PermissionPolicyTaskInfo) -> bool {
    task.base_activity_package.as_deref() == Some(package_name)
        && is_launcher_intent(&task.base_intent)
}

impl NativePermissionPolicyService {
    fn should_show_notification_dialog_or_clear_flags(
        &self,
        info: &PermissionPolicyActivityLaunchInfo,
    ) -> Result<bool, String> {
        let Some(top_activity_name) = info.task.top_activity_name.as_deref() else {
            return Ok(false);
        };
        if is_launcher_intent(&info.intent)
            || info.eligible_for_legacy_prompt
            || is_task_started_from_launcher(&info.activity_package, &info.task)
        {
            return Ok(true);
        }
        if info.calling_package.as_deref() != Some(info.activity_package.as_str())
            || !info.task.base_intent.filter_equals(&info.intent)
            || info.task.num_activities != 1
            || info.activity_name != top_activity_name
        {
            return Ok(false);
        }
        // Original pkgHasRunningLauncherTask first resolves PackageManager.getPackageUid,
        // then asks ATMS.getAppTasks. A missing package is its caught NameNotFound branch.
        let Some(uid) = self.dependencies.package_manager.package_uid(
            &info.activity_package,
        )? else {
            return Ok(false);
        };
        let activity_task = lock_unpoisoned(&self.activity_task).clone()
            .ok_or_else(|| "PermissionPolicy launched activity lost ATMS attachment".to_owned())?;
        for other in activity_task.app_tasks_for_package(&info.activity_package, uid)? {
            if other.task_id != info.task.task_id
                && other.focused
                && other.running
                && is_task_started_from_launcher(&info.activity_package, &other)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn on_policy_activity_launched(
        &self,
        info: PermissionPolicyActivityLaunchInfo,
    ) -> Result<(), String> {
        self.require_started()?;
        if !self.should_show_notification_dialog_or_clear_flags(&info)? {
            return Ok(());
        }
        if info.theme_resource != 0 {
            let theme = lock_unpoisoned(&self.activity_theme).clone()
                .ok_or_else(|| "PermissionPolicy AttributeCache theme source is not attached".to_owned())?;
            if theme.window_no_display(&info.activity_package, info.theme_resource)? {
                return Ok(());
            }
        }
        if native_framework::native_compat_changes_client::is_change_enabled_by_package(
            NOTIFICATION_PERM_CHANGE_ID,
            &info.activity_package,
            i32::try_from(info.task.user_id)
                .map_err(|_| "PermissionPolicy Task user ID overflow".to_owned())?,
        ).map_err(|error| error.to_string())? {
            return Ok(());
        }
        self.ensure_queues()?;
        let queues = lock_unpoisoned(&self.queues);
        let queues = queues.as_ref().ok_or_else(|| "PermissionPolicy main Handler is unavailable".to_owned())?;
        // API-34 ignores Handler.post's false result when the queue has already quit.
        let _ = queues.main.send(
            MainEvent::ShowNotificationPrompt(info),
            MessageOptions {
                what: 0,
                object_token: Some(queues.main_token),
                ..MessageOptions::default()
            },
        );
        Ok(())
    }
}

impl PermissionPolicyActivityInterceptorCallback for NativePermissionPolicyService {
    fn on_activity_launched(
        &self,
        info: PermissionPolicyActivityLaunchInfo,
    ) -> Result<(), String> {
        self.on_policy_activity_launched(info)
    }
}

struct PermissionThreadDispatcher {
    service: Weak<NativePermissionPolicyService>,
}

impl TypedEventDispatcher<PermissionThreadEvent> for PermissionThreadDispatcher {
    fn dispatch(&self, event: PermissionThreadEvent) {
        if let Some(service) = self.service.upgrade() {
            service.dispatch_permission_event(event);
        }
    }
}

struct ForegroundDispatcher {
    service: Weak<NativePermissionPolicyService>,
}

impl TypedEventDispatcher<ForegroundEvent> for ForegroundDispatcher {
    fn dispatch(&self, event: ForegroundEvent) {
        if let Some(service) = self.service.upgrade() {
            service.dispatch_foreground_event(event);
        }
    }
}

struct MainDispatcher {
    service: Weak<NativePermissionPolicyService>,
}

impl TypedEventDispatcher<MainEvent> for MainDispatcher {
    fn dispatch(&self, event: MainEvent) {
        if let Some(service) = self.service.upgrade() {
            service.dispatch_main_event(event);
        }
    }
}

#[derive(Clone)]
struct OpToChange<'packages> {
    uid: u32,
    package_name: &'packages str,
    op: i32,
}

#[derive(Clone, Copy)]
enum ExtraAppOpMode {
    Allow,
    Ignore,
    IgnoreIfNotAllowed,
}

#[derive(Default)]
struct SynchronizationPlan<'packages> {
    allow: Vec<OpToChange<'packages>>,
    foreground: Vec<OpToChange<'packages>>,
    ignore: Vec<OpToChange<'packages>>,
    ignore_if_not_allowed: Vec<OpToChange<'packages>>,
}

impl<'packages> SynchronizationPlan<'packages> {
    fn push_mode(&mut self, mode: PermissionPolicyAppOpMode, change: OpToChange<'packages>) {
        match mode {
            PermissionPolicyAppOpMode::Allowed => self.allow.push(change),
            PermissionPolicyAppOpMode::Foreground => self.foreground.push(change),
            PermissionPolicyAppOpMode::Ignored => self.ignore.push(change),
            PermissionPolicyAppOpMode::Default | PermissionPolicyAppOpMode::Errored => {
                self.ignore.push(change)
            }
        }
    }

    fn push_extra_mode(&mut self, mode: ExtraAppOpMode, change: OpToChange<'packages>) {
        match mode {
            ExtraAppOpMode::Allow => self.allow.push(change),
            ExtraAppOpMode::Ignore => self.ignore.push(change),
            ExtraAppOpMode::IgnoreIfNotAllowed => self.ignore_if_not_allowed.push(change),
        }
    }
}

struct StoragePolicyContext {
    state: PermissionPolicyGrantState,
    minimum_target_sdk: i32,
    uid_requested_legacy_external_storage: bool,
    write_media_storage_granted: bool,
    has_legacy_external_storage: bool,
    forced_scoped_storage: bool,
}

fn attach_once<T: ?Sized + Send + Sync + 'static>(
    slot: &Mutex<Option<Arc<T>>>,
    authority: Arc<T>,
    name: &str,
) -> Result<(), String> {
    let mut slot = lock_unpoisoned(slot);
    if slot.is_some() {
        return Err(format!("{name} is already attached"));
    }
    *slot = Some(authority);
    Ok(())
}

fn soft_restricted_extra_app_op(permission_name: &str) -> i32 {
    match permission_name {
        // API-34 SoftRestrictedPermissionPolicy's only extra operation. The remaining soft-
        // restricted policies use DUMMY_POLICY.getExtraAppOpCode(), which returns OP_NONE.
        READ_EXTERNAL_STORAGE => OP_LEGACY_STORAGE,
        _ => OP_NONE,
    }
}

fn validate_permission_app_op_metadata(
    metadata: &PermissionPolicyAppOpMetadata,
    permission_name: &str,
) -> Result<(), String> {
    if metadata.requested_op == OP_NONE {
        return Err(format!(
            "AppOps returned OP_NONE metadata for mapped permission {permission_name:?}"
        ));
    }
    validate_explicit_app_op_metadata(metadata, metadata.requested_op)
}

fn validate_explicit_app_op_metadata(
    metadata: &PermissionPolicyAppOpMetadata,
    requested_op: i32,
) -> Result<(), String> {
    if requested_op < 0 {
        return Err(format!(
            "PermissionPolicy must not request AppOps metadata for sentinel {requested_op}"
        ));
    }
    if metadata.requested_op != requested_op {
        return Err(format!(
            "AppOps metadata requested operation {} does not match PermissionPolicy operation {requested_op}",
            metadata.requested_op
        ));
    }
    if metadata.switch_op < 0 {
        return Err(format!(
            "AppOps returned invalid switch metadata {} for operation {requested_op}",
            metadata.switch_op
        ));
    }
    Ok(())
}

fn app_ops_callback_user_id(uid: i32) -> Result<u32, String> {
    if uid == UID_ANY {
        // Java integer division in UserHandle.getUserId(UID_ANY) yields system user 0.
        return Ok(SYSTEM_USER_ID);
    }
    let uid = u32::try_from(uid).map_err(|_| {
        format!("PermissionPolicy received illegal AppOps callback UID sentinel {uid}")
    })?;
    Ok(uid / PER_USER_RANGE)
}

fn signed_android_uid(uid: u32) -> Result<i32, String> {
    i32::try_from(uid)
        .map_err(|_| format!("PermissionPolicy Android UID {uid} exceeds the signed API range"))
}

fn compose_uid(user_id: u32, app_id: u32) -> Result<u32, String> {
    if app_id >= PER_USER_RANGE {
        return Err(format!(
            "PermissionPolicy appId {app_id} is outside Android appId range"
        ));
    }
    user_id
        .checked_mul(PER_USER_RANGE)
        .and_then(|base| base.checked_add(app_id))
        .ok_or_else(|| format!("PermissionPolicy UID overflows for user {user_id}, appId {app_id}"))
}

fn validate_package_user(
    package: &PermissionPolicyPackageSnapshot,
    user_id: u32,
) -> Result<(), String> {
    if package.uid / PER_USER_RANGE != user_id {
        return Err(format!(
            "PermissionPolicy Package snapshot {:?} has UID {} outside user {user_id}",
            package.package_name, package.uid
        ));
    }
    Ok(())
}

fn ensure_unique_user_ids(users: &[u32]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    if users.iter().any(|user_id| !seen.insert(*user_id)) {
        Err("User owner returned duplicate PermissionPolicy user IDs".to_owned())
    } else {
        Ok(())
    }
}

fn ensure_unique_definition_names(
    definitions: &[PermissionPolicyPermissionDefinition],
) -> Result<(), String> {
    let names = definitions
        .iter()
        .map(|definition| definition.name.clone())
        .collect::<BTreeSet<_>>();
    if names.len() != definitions.len() {
        Err("Permission owner returned duplicate PermissionPolicy definitions".to_owned())
    } else {
        Ok(())
    }
}

fn ensure_unique_package_names(names: &[String], source: &str) -> Result<(), String> {
    let unique = names.iter().map(String::as_str).collect::<std::collections::HashSet<_>>();
    if unique.len() != names.len() {
        Err(format!("{source} returned duplicate package names"))
    } else {
        Ok(())
    }
}
