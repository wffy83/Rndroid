// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 `ActiveServices` owner state on ActivityManager's shared authority lock.
//!
//! Service resolution remains Package-owned; permission, AppOps, User, application-thread, and
//! connection transports are injected owner-specific boundaries. This module owns ServiceRecord,
//! IntentBindRecord, AppBindRecord, ConnectionRecord, start/bind/publish/unbind, process attach and
//! process-death/restart state. It uses AMS's existing main Handler and creates no thread.

#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod foreground_service_logger;

use super::background_start::BackgroundStartPrivileges;
#[cfg(not(native_services_image))]
use crate::native_appstate_tracker_client::{
    BackgroundRestrictedAppListener, NativeAppStateTracker as AppStateTracker,
};
#[cfg(native_services_image)]
use crate::native_appstate_tracker_device_idle::{
    BackgroundRestrictedAppListener, NativeAppStateTrackerDeviceIdleOwner as AppStateTracker,
};
use super::broadcast_policy::BroadcastPolicyPermissionSource;
use super::process::{
    HostingRecord, HostingType, ProcessDeathPhase, ProcessDeathResult, ProcessKey, ProcessLifecycleHooks,
    ProcessLifecyclePostAction, ProcessListAuthority,
    ProcessServiceBinding, ProcessServiceReference, ProcessAnrReference, ProcessSnapshot, ProcessStartError, ProcessStartSpec, PROCESS_STATE_HEAVY_WEIGHT,
    SCHED_GROUP_BACKGROUND,
};
#[cfg(not(target_os="android"))]
use super::process::ProcessListManagedCrashReceipt;
use super::state::{ActivityManagerState, SharedActivityManagerState};
use super::user_controller::IncomingUserMode;
use binder::{binder_impl::Binder as RawBinder, unstable_api::AsNative, Interface, SpIBinder};
use native_framework::native_binder_process::BinderCallingIdentity;
use native_framework::native_handler_runtime::{
    elapsed_realtime_millis, uptime_millis, CallbackFailure, CallbackToken, Handler, MessageOptions, ObjectToken,
    TypedEventDispatcher, TypedHandler,
};
use native_framework::native_intent::{ComponentName, Intent, IntentFilterKey};
use native_framework::native_notification::NotificationLease;
use native_framework::native_throwable_sdk;
use crate::native_package_state::abi::PackageProcessInstructionSet;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

extern "C" {
    fn native_activity_manager_log_service_crashed_too_much(
        user_id: i32,
        crash_count: i32,
        component: *const u8,
        component_len: usize,
        pid: i32,
    );
}

pub const BIND_AUTO_CREATE: u64 = 0x0000_0001;
pub const BIND_DEBUG_UNBIND: u64 = 0x0000_0002;
pub const BIND_NOT_FOREGROUND: u64 = 0x0000_0004;
pub const BIND_ABOVE_CLIENT: u64 = 0x0000_0008;
pub const BIND_ALLOW_OOM_MANAGEMENT: u64 = 0x0000_0010;
pub const BIND_WAIVE_PRIORITY: u64 = 0x0000_0020;
pub const BIND_IMPORTANT: u64 = 0x0000_0040;
pub const BIND_ADJUST_WITH_ACTIVITY: u64 = 0x0000_0080;
pub const BIND_NOT_PERCEPTIBLE: u64 = 0x0000_0100;
pub const BIND_ALLOW_ACTIVITY_STARTS: u64 = 0x0000_0200;
pub const BIND_INCLUDE_CAPABILITIES: u64 = 0x0000_1000;
pub const BIND_SHARED_ISOLATED_PROCESS: u64 = 0x0000_2000;
pub const BIND_NOT_APP_COMPONENT_USAGE: u64 = 0x0000_8000;
pub const BIND_ALMOST_PERCEPTIBLE: u64 = 0x0001_0000;
pub const BIND_BYPASS_POWER_NETWORK_RESTRICTIONS: u64 = 0x0002_0000;
pub const BIND_ALLOW_FOREGROUND_SERVICE_STARTS_FROM_BACKGROUND: u64 = 0x0004_0000;
pub const BIND_SCHEDULE_LIKE_TOP_APP: u64 = 0x0008_0000;
pub const BIND_ALLOW_BACKGROUND_ACTIVITY_STARTS: u64 = 0x0010_0000;
pub const BIND_RESTRICT_ASSOCIATIONS: u64 = 0x0020_0000;
pub const BIND_ALLOW_INSTANT: u64 = 0x0040_0000;
pub const BIND_IMPORTANT_BACKGROUND: u64 = 0x0080_0000;
pub const BIND_ALLOW_WHITELIST_MANAGEMENT: u64 = 0x0100_0000;
pub const BIND_FOREGROUND_SERVICE_WHILE_AWAKE: u64 = 0x0200_0000;
pub const BIND_FOREGROUND_SERVICE: u64 = 0x0400_0000;
pub const BIND_TREAT_LIKE_ACTIVITY: u64 = 0x0800_0000;
pub const BIND_TREAT_LIKE_VISIBLE_FOREGROUND_SERVICE: u64 = 0x1000_0000;
pub const BIND_SHOWING_UI: u64 = 0x2000_0000;
pub const BIND_NOT_VISIBLE: u64 = 0x4000_0000;
pub const BIND_EXTERNAL_SERVICE: u64 = 0x8000_0000;
pub const BIND_BYPASS_USER_NETWORK_RESTRICTIONS: u64 = 0x1_0000_0000;
pub const BIND_EXTERNAL_SERVICE_LONG: u64 = 1 << 62;
pub const BIND_REDUCTION_FLAGS: u64 =
    BIND_ALLOW_OOM_MANAGEMENT | BIND_WAIVE_PRIORITY | BIND_NOT_PERCEPTIBLE | BIND_NOT_VISIBLE;

pub const SERVICE_FLAG_ISOLATED_PROCESS: u32 = 0x0002;
pub const SERVICE_FLAG_EXTERNAL_SERVICE: u32 = 0x0004;
pub const SERVICE_FLAG_ALLOW_SHARED_ISOLATED_PROCESS: u32 = 0x0010;
pub const SERVICE_FLAG_SINGLE_USER: u32 = 0x4000_0000;

const PER_USER_RANGE: u32 = 100_000;
const USER_ALL: i32 = -1;
const SYSTEM_APP_ID: u32 = 1_000;
const PHONE_APP_ID: u32 = 1_001;
const FIRST_APPLICATION_UID: u32 = 10_000;
const LAST_APPLICATION_UID: u32 = 19_999;
const FIRST_SDK_SANDBOX_UID: u32 = 20_000;
const LAST_SDK_SANDBOX_UID: u32 = 29_999;
const FIRST_CACHE_GID: u32 = 20_000;
const FIRST_SHARED_APPLICATION_GID: u32 = 50_000;
const INTERACT_ACROSS_USERS: &str = "android.permission.INTERACT_ACROSS_USERS";
const INTERACT_ACROSS_USERS_FULL: &str = "android.permission.INTERACT_ACROSS_USERS_FULL";

pub const START_STICKY_COMPATIBILITY: i32 = 0;
pub const START_STICKY: i32 = 1;
pub const START_NOT_STICKY: i32 = 2;
pub const START_REDELIVER_INTENT: i32 = 3;
pub const START_TASK_REMOVED_COMPLETE: i32 = 1000;

const MAX_DELIVERY_COUNT: i32 = 3;
const MAX_DONE_EXECUTING_COUNT: i32 = 6;

// Original ActiveServices.sNumForegroundServices immutable pair, atomically
// replaced/read without the AMS monitor. It belongs only to this services owner.
static NUM_FOREGROUND_SERVICES: AtomicU64 = AtomicU64::new(0);

pub fn num_foreground_services() -> (i32, i32) {
    let pair = NUM_FOREGROUND_SERVICES.load(Ordering::SeqCst);
    (pair as u32 as i32, (pair >> 32) as u32 as i32)
}
const DEFAULT_SERVICE_TIMEOUT_MILLIS: u64 = 20_000;
const DEFAULT_SERVICE_BACKGROUND_TIMEOUT_MILLIS: u64 = DEFAULT_SERVICE_TIMEOUT_MILLIS * 10;
const DEFAULT_SERVICE_START_FOREGROUND_TIMEOUT_MILLIS: u64 = 30_000;
const DEFAULT_SERVICE_START_FOREGROUND_ANR_DELAY_MILLIS: u64 = 10_000;
const DEFAULT_SHORT_FGS_TIMEOUT_MILLIS: u64 = 3 * 60_000;
const DEFAULT_SHORT_FGS_PROC_STATE_EXTRA_WAIT_MILLIS: u64 = 5_000;
const DEFAULT_SHORT_FGS_ANR_EXTRA_WAIT_MILLIS: u64 = 10_000;
const DEFAULT_MAX_SERVICE_CONNECTIONS_PER_PROCESS: usize = 3_000;
const FOREGROUND_SERVICE_PERMISSION: &str = "android.permission.FOREGROUND_SERVICE";
const INSTANT_APP_FOREGROUND_SERVICE_PERMISSION: &str =
    "android.permission.INSTANT_APP_FOREGROUND_SERVICE";
const START_FOREGROUND_SERVICES_FROM_BACKGROUND_PERMISSION: &str =
    "android.permission.START_FOREGROUND_SERVICES_FROM_BACKGROUND";
const START_ACTIVITIES_FROM_BACKGROUND_PERMISSION: &str =
    "android.permission.START_ACTIVITIES_FROM_BACKGROUND";
const MANAGE_ACTIVITY_TASKS_PERMISSION: &str = "android.permission.MANAGE_ACTIVITY_TASKS";
const ROOT_APP_ID: u32 = 0;
const SHELL_APP_ID: u32 = 2_000;
const NFC_APP_ID: u32 = 1_027;
const MODE_ALLOWED: i32 = 0;
const MODE_IGNORED: i32 = 1;
const MODE_ERRORED: i32 = 2;
const MODE_DEFAULT: i32 = 3;

pub const STOP_FOREGROUND_REMOVE: u32 = 1 << 0;
pub const STOP_FOREGROUND_DETACH: u32 = 1 << 1;
pub const FOREGROUND_SERVICE_TYPE_NONE: u32 = 0;
pub const FOREGROUND_SERVICE_TYPE_MANIFEST: i32 = -1;
const FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK: u32 = 1 << 1;
const FOREGROUND_SERVICE_TYPE_PHONE_CALL: u32 = 1 << 2;
const FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE: u32 = 1 << 4;
pub(crate) const FOREGROUND_SERVICE_TYPE_LOCATION: u32 = 1 << 3;
pub(crate) const FOREGROUND_SERVICE_TYPE_CAMERA: u32 = 1 << 6;
pub(crate) const FOREGROUND_SERVICE_TYPE_MICROPHONE: u32 = 1 << 7;
pub(crate) const FOREGROUND_SERVICE_TYPE_SHORT_SERVICE: u32 = 1 << 11;
const FOREGROUND_SERVICE_TYPE_SPECIAL_USE: u32 = 1 << 30;

const PROCESS_STATE_TOP: i32 = 2;
const PROCESS_STATE_BOUND_TOP: i32 = 3;
const PROCESS_STATE_BOUND_FOREGROUND_SERVICE: i32 = 5;
const PROCESS_CAPABILITY_BFSL: i32 = 1 << 4;

const FGS_BG_START_RESTRICTION_CHANGE_ID: i64 = 170_668_199;
const FGS_START_EXCEPTION_CHANGE_ID: i64 = 174_041_399;
const FGS_TYPE_CHECK_FOR_INSTANT_APPS: i64 = 261_055_255;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn process_snapshot_is_current_locked(
    state: &ActivityManagerState,
    expected: &ProcessSnapshot,
) -> bool {
    state
        .processes
        .snapshot(&expected.key)
        .map(|current| {
            current.pid == expected.pid
                && current.start_seq == expected.start_seq
                && current.application_thread == expected.application_thread
                && current.attached
        })
        .unwrap_or(false)
}

// The ProcessRecord overload, after the original device-provisioning package check.
// Do not substitute current OOM computation or an aggregate/pending-top UID state.
fn background_restricted_process_allows_fgs(state: &super::process::ProcessStateSnapshot) -> bool {
    !state.background_restricted
        || state.set_proc_state <= super::process::PROCESS_STATE_BOUND_TOP
        || (state.set_proc_state == super::process::PROCESS_STATE_FOREGROUND_SERVICE
            && state.set_bound_by_non_bg_restricted_app)
}

/// Unforgeable system_server-local `ServiceRecord` Binder identity exposed to an app process.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ServiceToken(pub SpIBinder);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServiceEndpoint(pub SpIBinder);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServiceCaller {
    pub pid: i32,
    pub uid: u32,
    pub process: Option<ProcessKey>,
    pub package_name: String,
    pub user_id: i32,
    pub system: bool,
}

/// API-34 SDK-sandbox instance identity stored only on its ActiveServices ServiceRecord.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SdkSandboxServiceIdentity {
    pub client_uid: u32,
    pub client_package_name: String,
    pub client_process: ProcessKey,
    /// PID of the exact ProcessRecord selected by the client's application-thread token.
    pub client_pid: i32,
    /// Start sequence of that same immutable process generation.
    pub client_start_seq: u64,
    /// Exact application-thread token retained by API-34 SDK-sandbox binding attribution.
    pub client_application_thread: SpIBinder,
    pub client_debuggable: bool,
    pub client_profileable_from_shell: bool,
    pub sandbox_uid: u32,
    pub process_name: String,
}

/// Stable fields which select one SDK-sandbox ServiceRecord after its client process has died.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SdkSandboxServiceSelector {
    pub client_uid: u32,
    pub client_package_name: String,
    pub sandbox_uid: u32,
    pub process_name: String,
}

impl SdkSandboxServiceIdentity {
    fn selector(&self) -> SdkSandboxServiceSelector {
        SdkSandboxServiceSelector {
            client_uid: self.client_uid,
            client_package_name: self.client_package_name.clone(),
            sandbox_uid: self.sandbox_uid,
            process_name: self.process_name.clone(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedService {
    /// The selected ServiceInfo.applicationInfo code/data facts, not a process-bind receipt.
    pub loaded_package: ResolvedServicePackage,
    /// Package's selected ApplicationInfo, not the service's component flags.
    pub application_info_flags: super::process::ProcessApplicationInfoFlags,
    /// Original ServiceInfo.applicationInfo.getCodePath from its Package query.
    pub application_code_path: Option<String>,
    /// Original label/resources fields of this SAME ApplicationInfo.
    pub application_label_fields: native_framework::native_application_info_client::ApplicationLabelFields,
    pub component: ComponentName,
    /// Nonzero Package generation which supplied this ServiceInfo/process projection.
    pub package_generation: u64,
    /// ServiceInfo.applicationInfo.longVersionCode from this same Package resolution.
    pub long_version_code: i64,
    pub alias_component: Option<ComponentName>,
    pub defining_package_name: String,
    pub defining_uid: u32,
    pub package_name: String,
    pub uid: u32,
    pub process_name: String,
    pub runtime_path: String,
    pub target_sdk_version: i32,
    pub service_flags: u32,
    pub foreground_service_type: u32,
    pub permission: Option<String>,
    pub exported: bool,
    pub instant_app: bool,
    pub persistent: bool,
    pub debuggable: bool,
    pub profileable_from_shell: bool,
    pub system_app: bool,
    pub gwp_asan_mode: i32,
    pub memtag_mode: i32,
    pub allows_native_heap_pointer_tagging: bool,
    pub target_instruction_set: PackageProcessInstructionSet,
    pub native_heap_zero_initialized: i32,
    pub denied_permissions: Vec<String>,
    /// Process-start-only facts; absent for the resident framework process, never fake GIDs.
    pub gids: Option<Vec<u32>>,
    pub se_info: String,
}

/// Original Package ApplicationInfo constructor declarations. The receiving ActivityThread
/// selects using its actual process name; AMS does not resolve classes or own their behavior.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ResolvedApplicationClasses {
    pub class_name: Option<String>,
    pub by_process: BTreeMap<String, String>,
    pub component_factory: Option<String>,
}

/// Frozen original ApplicationInfo inputs for its NetworkSecurityConfig source.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ResolvedNetworkSecurityConfig {
    pub flags: u32,
    pub private_flags: u32,
    pub target_sdk: i32,
    pub config_resource: u32,
    pub instant_app: bool,
    pub process_name: String,
}

/// An independently installed APP image, when the Service is not resident framework code.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedServiceNativeImage {
    /// Actual canonical installed image, never the system process executable/DSO as an APP.
    pub canonical_image_path: String,
    /// Build/install-produced identity of that same APP image.
    pub image_id: [u8; 32],
}

/// Package's immutable ApplicationInfo projection from the same snapshot as ResolvedService.
/// Data paths do not assert installd preparation or credential-encrypted storage readiness.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ResolvedServicePackage {
    pub native_libraries: native_framework::native_application_thread_client::native_library_paths::NativeLibraryNamespaceInfo,
    pub network_security: ResolvedNetworkSecurityConfig,
    pub application_classes: ResolvedApplicationClasses,
    pub shared_uid: bool,
    pub base_code_path: String,
    pub split_code_paths: BTreeMap<String, String>,
    pub data_dir: String,
    pub credential_protected_data_dir: Option<String>,
    pub device_protected_data_dir: Option<String>,
    pub default_to_device_protected_storage: bool,
    /// None only for the real android/UID1000/system-process package already resident in SS.
    pub native_image: Option<ResolvedServiceNativeImage>,
    pub base_resource_path: String,
    pub split_resource_paths: Vec<String>,
    pub shared_library_resource_paths: Vec<String>,
    pub overlay_paths: Vec<String>,
    /// None uses all splits; Some (including empty) is getSplitPaths(null)'s isolated base node.
    pub base_configuration_split_indices: Option<Vec<usize>>,
}

impl ResolvedService {
    fn is_isolated(&self) -> bool {
        self.service_flags & SERVICE_FLAG_ISOLATED_PROCESS != 0
    }

    fn process_start_spec(
        &self,
        user_id: u32,
        key: ProcessKey,
        sdk_sandbox: Option<&SdkSandboxServiceIdentity>,
    ) -> ProcessStartSpec {
        let isolated = self.is_isolated() && sdk_sandbox.is_none();
        let mut gids = if isolated {
            Vec::new()
        } else {
            self.gids.as_ref().expect("APP process start has Package GID facts").clone()
        };
        if sdk_sandbox.is_some() {
            // Package supplied permission GIDs plus the package UID's synthetic shared/cache
            // GIDs. API-34 recomputes those synthetic entries from the runtime sandbox UID, for
            // which both mappings are invalid, while retaining the same user and permission GIDs.
            let package_app_id = self.uid % PER_USER_RANGE;
            if (FIRST_APPLICATION_UID..=LAST_APPLICATION_UID).contains(&package_app_id) {
                let shared_gid =
                    package_app_id - FIRST_APPLICATION_UID + FIRST_SHARED_APPLICATION_GID;
                let cache_gid = user_id * PER_USER_RANGE + package_app_id - FIRST_APPLICATION_UID
                    + FIRST_CACHE_GID;
                gids.retain(|gid| *gid != shared_gid && *gid != cache_gid);
            }
        }
        ProcessStartSpec {
            start_uid: key.uid,
            application_info_flags: self.application_info_flags,
            package_uid: self.uid,
            package_name: self.package_name.clone(),
            application_code_path: self.application_code_path.clone(),
            application_label_fields: self.application_label_fields.clone(),
            // API-34 substitutes the caller's ApplicationInfo identity for an external service,
            // but evaluates Zygote memory-safety policy against the defining ApplicationInfo.
            memory_safety_package_name: self.defining_package_name.clone(),
            memory_safety_uid: self.defining_uid,
            runtime_path: self.runtime_path.clone(),
            user_id,
            target_sdk_version: self.target_sdk_version,
            long_version_code: Some(self.long_version_code),
            disabled_compat_changes: Vec::new(),
            gids,
            se_info: self.se_info.clone(),
            mount_external: 0,
            debuggable: self.debuggable
                || sdk_sandbox.map_or(false, |identity| identity.client_debuggable),
            profileable_from_shell: self.profileable_from_shell
                || sdk_sandbox.map_or(false, |identity| identity.client_profileable_from_shell),
            system_app: self.system_app,
            gwp_asan_mode: self.gwp_asan_mode,
            memtag_mode: self.memtag_mode,
            allows_native_heap_pointer_tagging: self.allows_native_heap_pointer_tagging,
            target_instruction_set: self.target_instruction_set.clone(),
            native_heap_zero_initialized: self.native_heap_zero_initialized,
            native_memory_safety_flags: 0,
            denied_permissions: self.denied_permissions.clone(),
            persistent: self.persistent && !isolated && sdk_sandbox.is_none(),
            isolated,
            sdk_sandbox: sdk_sandbox.is_some(),
            key,
        }
    }
}

pub trait ServicePackageSource: Send + Sync + 'static {
    /// Uses Package's configured provisioning package, not an AMS-owned allowlist.
    fn is_device_provisioning_package(&self, package_name: &str) -> Result<bool, String>;

    fn package_belongs_to_uid(&self, package_name: &str, uid: u32) -> Result<bool, String>;

    fn package_uid_for_user(&self, package_name: &str, user_id: u32)
        -> Result<Option<u32>, String>;

    fn resolve_service(
        &self,
        intent: &Intent,
        user_id: u32,
        calling_uid: u32,
        allow_instant: bool,
    ) -> Result<Option<ResolvedService>, String>;

    fn set_package_stopped_state_for_service(
        &self,
        package_name: &str,
        stopped: bool,
        user_id: u32,
    ) -> Result<(), ServicePackageStoppedStateError>;

    /// Original AMS.notifyPackageUse(..., NOTIFY_PACKAGE_USE_SERVICE).
    fn notify_package_use_for_service(&self, package_name: &str) -> Result<(), CallbackFailure>;
}

/// Actual PMS exception classification for bringUpService's IllegalArgument-only catch.
pub enum ServicePackageStoppedStateError {
    IllegalArgument(String),
    Original(CallbackFailure),
}

pub trait ServicePermissionSource: Send + Sync + 'static {
    fn check_component_permission(
        &self,
        permission: Option<&str>,
        calling_pid: i32,
        calling_uid: u32,
        owning_uid: u32,
        exported: bool,
    ) -> Result<bool, String>;

    fn check_uid_permission(&self, permission: &str, uid: u32) -> Result<bool, String>;
}

/// PlatformCompat gates evaluated by ActiveServices at the original system-server call sites.
pub trait ServiceCompatSource: Send + Sync + 'static {
    fn is_change_enabled_for_uid(&self, change_id: i64, uid: u32) -> Result<bool, String>;
}

/// UID state and capability facts owned by AMS under its process-state lock.
pub trait ServiceUidStateSource: Send + Sync + 'static {
    fn uid_process_state(&self, uid: u32) -> Result<i32, String>;

    fn uid_process_capability(&self, uid: u32) -> Result<i32, String>;

    fn is_temp_allowlisted_for_fgs_while_in_use(&self, uid: u32) -> Result<bool, String>;
}

/// AMS-owned DeviceIdle exemption view consumed by ActiveServices' FGS admission path.
pub trait ServiceDeviceIdleAllowlistSource: Send + Sync + 'static {
    /// Original AMS item, including the reason needed by background-restriction demotion.
    /// A boolean projection loses the distinction between alarm-clock and other exemptions.
    fn fgs_start_allowlist_item(&self, uid: u32) -> Option<super::device_idle::FgsTempAllowListItem>;
}

/// The original AMS Context's PackageManager, not PackageManagerInternal or a copied config.
pub trait ActiveServicesSystemContext: Send + Sync + 'static {
    fn attention_service_package_name(&self) -> Result<Option<String>, String>;
    fn system_captions_service_package_name(&self) -> Result<Option<String>, String>;
}

/// Original AppRestrictionController reason queries, not Context facts or an FGS-local policy.
/// Its concrete owner must retain the original caches, default state and lifecycle; this
/// interface does not supply a fallback when that owner has not been constructed.
pub trait AppRestrictionControllerExemptions: Send + Sync + 'static {
    fn potential_system_exemption_reason(&self, uid: i32) -> Result<i32, String>;
    fn potential_system_exemption_reason_for_package(&self, uid: i32, package: &str)
        -> Result<i32, String>;
    fn potential_user_allowed_exemption_reason(&self, uid: i32, package: &str)
        -> Result<i32, String>;
}

/// PackageManagerInternal.getKnownPackageNames(PACKAGE_INSTALLER, USER_SYSTEM).
pub trait ServiceKnownInstallerSource: Send + Sync + 'static {
    fn system_user_installer_package_names(&self) -> Result<Vec<String>, String>;
}

pub trait ServiceAppOpsSource: Send + Sync + 'static {
    /// API-34 `AppOpsManager.checkPackage` used by SDK-sandbox local-service boundaries.
    ///
    /// Existing sources which do not expose this authority fail closed until their owner adds the
    /// narrow projection; Package ownership lookup is not an authority-equivalent substitute.
    fn check_package(&self, _uid: u32, _package_name: &str) -> Result<bool, String> {
        Err("ActiveServices AppOps checkPackage source is not attached".to_owned())
    }

    fn is_permission_operation_allowed(
        &self,
        permission: &str,
        calling_uid: u32,
        calling_package: &str,
    ) -> Result<bool, String>;

    /// Returns the raw API-34 `OP_START_FOREGROUND` mode.
    fn check_start_foreground(&self, uid: u32, package_name: &str) -> Result<i32, String>;

    /// Returns the API-34 `OP_INSTANT_APP_START_FOREGROUND` mode.
    fn check_instant_app_start_foreground(
        &self,
        uid: u32,
        package_name: &str,
    ) -> Result<i32, String>;

    /// Starts the long-running `OP_START_FOREGROUND` attribution owned by ActiveServices.
    fn start_foreground_operation(&self, uid: u32, package_name: &str) -> Result<(), String>;

    /// Finishes the matching long-running foreground-service AppOp.
    fn finish_foreground_operation(&self, uid: u32, package_name: &str) -> Result<(), String>;
}

/// D06 Notification boundary retained by D03's foreground-service lifecycle owner.
#[derive(Clone, Debug)]
pub struct ForegroundServiceNotification {
    pub component: ComponentName,
    pub package_name: String,
    pub uid: u32,
    pub user_id: u32,
    pub notification_id: i32,
    pub payload: NotificationLease,
    pub foreground_service_type: u32,
}

pub trait ForegroundServiceNotificationSource: Send + Sync + 'static {
    fn post_foreground_notification(
        &self,
        notification: ForegroundServiceNotification,
    ) -> Result<(), String>;

    fn cancel_foreground_notification(
        &self,
        package_name: &str,
        uid: u32,
        user_id: u32,
        notification_id: i32,
    ) -> Result<(), String>;

    fn detach_foreground_notification(
        &self,
        package_name: &str,
        uid: u32,
        user_id: u32,
        notification_id: i32,
    ) -> Result<(), String>;
}

/// ActiveServices-owned association event. The later stats consumer combines this immutable D03
/// lifecycle snapshot with its Notification and Android-ID hash facts before writing the atom.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForegroundServiceApiAssociation {
    pub component: ComponentName,
    pub uid: u32,
    pub allow_start_foreground: bool,
    pub allow_while_in_use_permission_in_fgs: bool,
    pub target_sdk_version: i32,
    pub recent_calling_uid: u32,
    pub start_foreground_count: u32,
    pub foreground_service_type: u32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ForegroundServiceApiEvent {
    pub uid: i32,
    pub association: Option<ForegroundServiceApiAssociation>,
    pub api_state: i32,
    pub api_type: i32,
    pub timestamp_millis: i64,
    pub api_duration_before_fgs_start_millis: i64,
    pub api_duration_after_fgs_end_millis: i64,
}

/// Narrow late boundary for the existing stats consumer. The logger state itself remains owned by
/// ActiveServices and exists before this consumer reaches its SystemServer phase.
pub trait ForegroundServiceApiEventSink: Send + Sync + 'static {
    fn log_foreground_service_api_event(&self, event: ForegroundServiceApiEvent);
}

/// D06/AppStateTracker edge used by API-34 `ActivityManagerService.getAppStartModeLOSP`.
///
/// ActiveServices retains start/bind state and ordering; the mutable standby, power and
/// DeviceConfig facts which decide whether a background launch is admitted stay with their
/// original owner.  There is deliberately no default implementation.
pub trait ServiceBackgroundRestrictionSource: Send + Sync + 'static {
    fn check_background_service_start(
        &self,
        request: &ServiceBackgroundStartRequest,
    ) -> Result<ServiceBackgroundStartMode, String>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ServiceBackgroundStartMode {
    Normal,
    /// API-34 `APP_START_MODE_DELAYED`/`DELAYED_RIGID`: silently drop this request.
    Delayed,
    /// Strict-background restriction denied an otherwise foreground-service launch.
    DeniedSilently,
    /// API-34 disabled/background denial surfaced to the caller.
    Denied,
}

#[derive(Clone, Debug)]
pub struct ServiceBackgroundStartRequest {
    pub calling_pid: i32,
    pub calling_uid: u32,
    pub calling_package: String,
    pub caller_foreground: bool,
    pub service_uid: u32,
    pub service_package: String,
    pub service_target_sdk_version: i32,
    pub service_already_started: bool,
    pub foreground_required: bool,
}

/// D02's legacy runtime-permission-review state consumed at the service admission boundary.
pub trait ServicePermissionReviewStateSource: Send + Sync + 'static {
    fn is_permissions_review_required(
        &self,
        receiving_uid: u32,
        target_sdk_version: i32,
    ) -> Result<bool, String>;
}

impl<T> ServicePermissionReviewStateSource for T
where
    T: BroadcastPolicyPermissionSource + ?Sized,
{
    fn is_permissions_review_required(
        &self,
        receiving_uid: u32,
        target_sdk_version: i32,
    ) -> Result<bool, String> {
        BroadcastPolicyPermissionSource::is_permissions_review_required(
            self,
            receiving_uid,
            target_sdk_version,
        )
    }
}

/// D04's exact service permission-review UI handoff. D03 never constructs an Activity,
/// PendingIntent, or RemoteCallback substitute.
pub trait ServicePermissionReviewLauncher: Send + Sync + 'static {
    fn request_review(&self, request: ServicePermissionReviewRequest) -> Result<(), String>;
}

#[derive(Clone, Debug)]
pub struct ServicePermissionReviewRequest {
    pub caller: ServiceCaller,
    pub intent: Intent,
    pub service: ComponentName,
    pub service_uid: u32,
    pub service_target_sdk_version: i32,
    pub user_id: u32,
    pub binding_connection: Option<SpIBinder>,
}

pub trait ServiceKeepWarmConstants: Send + Sync + 'static {
    fn minimum_crash_interval(&self)->i32;
    fn bound_service_max_crash_retry(&self)->i32;
    fn keep_warming_services_contains(&self, service: &ComponentName) -> bool;
}

pub trait ServiceUserSource: Send + Sync + 'static {
    fn current_user_id(&self) -> u32;
    fn is_current_profile(&self, user_id: u32) -> bool;
    fn handle_incoming_user(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        requested_user_id: i32,
        allow_mode: IncomingUserMode,
        calling_package: &str,
    ) -> Result<u32, String>;

    fn is_user_running(&self, user_id: u32) -> Result<bool, String>;
    fn has_started_user_state(&self, user_id: u32) -> bool;
}

pub trait ServiceAssociationSource: Send + Sync + 'static {
    fn is_association_allowed(
        &self,
        calling_package: &str,
        calling_uid: u32,
        target_package: &str,
        target_uid: u32,
    ) -> Result<bool, String>;

    fn require_allowed_associations(&self, package_name: &str) -> Result<(), String>;

    fn firewall_allows(
        &self,
        component: &ComponentName,
        intent: &Intent,
        calling_pid: i32,
        calling_uid: u32,
        receiving_uid: u32,
    ) -> Result<bool, CallbackFailure>;
}

/// Write-once post-PMS sources for the ActiveServices object constructed during early AMS boot.
///
/// This is not a second service authority: calls continue to use the same shared AMS state and
/// Handler dispatchers. Before all three sources are attached, component operations fail closed.
struct ActiveServicesLateSources {
    package: Mutex<Option<Arc<dyn ServicePackageSource>>>,
    appops: Mutex<Option<Arc<dyn ServiceAppOpsSource>>>,
    associations: Mutex<Option<Arc<dyn ServiceAssociationSource>>>,
}

impl ActiveServicesLateSources {
    fn new() -> Self {
        Self {
            package: Mutex::new(None),
            appops: Mutex::new(None),
            associations: Mutex::new(None),
        }
    }

    fn attach(
        &self,
        package: Arc<dyn ServicePackageSource>,
        appops: Arc<dyn ServiceAppOpsSource>,
        associations: Arc<dyn ServiceAssociationSource>,
    ) -> Result<(), String> {
        let mut package_slot = lock_unpoisoned(&self.package);
        let mut appops_slot = lock_unpoisoned(&self.appops);
        let mut associations_slot = lock_unpoisoned(&self.associations);
        if package_slot.is_some() || appops_slot.is_some() || associations_slot.is_some() {
            return Err("ActiveServices post-PMS sources are already attached".to_owned());
        }
        *package_slot = Some(package);
        *appops_slot = Some(appops);
        *associations_slot = Some(associations);
        Ok(())
    }

    fn ready(&self) -> bool {
        lock_unpoisoned(&self.package).is_some()
            && lock_unpoisoned(&self.appops).is_some()
            && lock_unpoisoned(&self.associations).is_some()
    }

    fn package(&self) -> Result<Arc<dyn ServicePackageSource>, String> {
        lock_unpoisoned(&self.package)
            .clone()
            .ok_or_else(|| "ActiveServices Package source is not ready".to_owned())
    }

    fn appops(&self) -> Result<Arc<dyn ServiceAppOpsSource>, String> {
        lock_unpoisoned(&self.appops)
            .clone()
            .ok_or_else(|| "ActiveServices AppOps source is not ready".to_owned())
    }

    fn associations(&self) -> Result<Arc<dyn ServiceAssociationSource>, String> {
        lock_unpoisoned(&self.associations)
            .clone()
            .ok_or_else(|| "ActiveServices association/firewall source is not ready".to_owned())
    }
}

impl ServicePackageSource for ActiveServicesLateSources {
    fn notify_package_use_for_service(&self, package_name: &str) -> Result<(), CallbackFailure> {
        self.package().map_err(|message| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::NotConnected, message)))?
            .notify_package_use_for_service(package_name)
    }

    fn is_device_provisioning_package(&self, package_name: &str) -> Result<bool, String> {
        self.package()?.is_device_provisioning_package(package_name)
    }

    fn package_belongs_to_uid(&self, package_name: &str, uid: u32) -> Result<bool, String> {
        self.package()?.package_belongs_to_uid(package_name, uid)
    }

    fn package_uid_for_user(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Option<u32>, String> {
        self.package()?.package_uid_for_user(package_name, user_id)
    }

    fn resolve_service(
        &self,
        intent: &Intent,
        user_id: u32,
        calling_uid: u32,
        allow_instant: bool,
    ) -> Result<Option<ResolvedService>, String> {
        self.package()?
            .resolve_service(intent, user_id, calling_uid, allow_instant)
    }

    fn set_package_stopped_state_for_service(
        &self,
        package_name: &str,
        stopped: bool,
        user_id: u32,
    ) -> Result<(), ServicePackageStoppedStateError> {
        self.package().map_err(|message| ServicePackageStoppedStateError::Original(
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::NotConnected, message))))?
            .set_package_stopped_state_for_service(package_name, stopped, user_id)
    }
}

impl ServiceAppOpsSource for ActiveServicesLateSources {
    fn check_package(&self, uid: u32, package_name: &str) -> Result<bool, String> {
        self.appops()?.check_package(uid, package_name)
    }

    fn is_permission_operation_allowed(
        &self,
        permission: &str,
        calling_uid: u32,
        calling_package: &str,
    ) -> Result<bool, String> {
        self.appops()?
            .is_permission_operation_allowed(permission, calling_uid, calling_package)
    }

    fn check_start_foreground(&self, uid: u32, package_name: &str) -> Result<i32, String> {
        self.appops()?.check_start_foreground(uid, package_name)
    }

    fn check_instant_app_start_foreground(
        &self,
        uid: u32,
        package_name: &str,
    ) -> Result<i32, String> {
        self.appops()?
            .check_instant_app_start_foreground(uid, package_name)
    }

    fn start_foreground_operation(&self, uid: u32, package_name: &str) -> Result<(), String> {
        self.appops()?.start_foreground_operation(uid, package_name)
    }

    fn finish_foreground_operation(&self, uid: u32, package_name: &str) -> Result<(), String> {
        self.appops()?
            .finish_foreground_operation(uid, package_name)
    }
}

impl ServiceAssociationSource for ActiveServicesLateSources {
    fn is_association_allowed(
        &self,
        calling_package: &str,
        calling_uid: u32,
        target_package: &str,
        target_uid: u32,
    ) -> Result<bool, String> {
        self.associations()?.is_association_allowed(
            calling_package,
            calling_uid,
            target_package,
            target_uid,
        )
    }

    fn require_allowed_associations(&self, package_name: &str) -> Result<(), String> {
        self.associations()?
            .require_allowed_associations(package_name)
    }

    fn firewall_allows(
        &self,
        component: &ComponentName,
        intent: &Intent,
        calling_pid: i32,
        calling_uid: u32,
        receiving_uid: u32,
    ) -> Result<bool, CallbackFailure> {
        self.associations().map_err(|s|CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,s)))?.firewall_allows(
            component,
            intent,
            calling_pid,
            calling_uid,
            receiving_uid,
        )
    }
}

pub trait ApplicationThreadTransport: Send + Sync + 'static {
    fn schedule_create_service(
        &self,
        application_thread: &SpIBinder,
        service: ServiceToken,
        info: &ResolvedService,
        process_state: i32,
    ) -> Result<(), ApplicationThreadCallError>;

    fn schedule_service_args(
        &self,
        application_thread: &SpIBinder,
        service: ServiceToken,
        args: &[ServiceStartArgs],
    ) -> Result<(), ApplicationThreadCallError>;

    fn schedule_bind_service(
        &self,
        application_thread: &SpIBinder,
        service: ServiceToken,
        intent: &Intent,
        rebind: bool,
        process_state: i32,
        bind_sequence: u64,
    ) -> Result<(), ApplicationThreadCallError>;

    fn schedule_unbind_service(
        &self,
        application_thread: &SpIBinder,
        service: ServiceToken,
        intent: &Intent,
    ) -> Result<(), ApplicationThreadCallError>;

    fn schedule_stop_service(
        &self,
        application_thread: &SpIBinder,
        service: ServiceToken,
    ) -> Result<(), ApplicationThreadCallError>;

    fn schedule_timeout_service(
        &self,
        application_thread: &SpIBinder,
        service: ServiceToken,
        start_id: i32,
    ) -> Result<(), ApplicationThreadCallError>;
}

/// Binder transport failures whose distinctions change ActiveServices state and caller results.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ApplicationThreadCallError {
    DeadObject(String),
    TransactionTooLarge(String),
    Remote(String),
    OriginalDeadObject(CallbackFailure),
    OriginalTransactionTooLarge(CallbackFailure),
    OriginalRemote(CallbackFailure),
    OriginalUnchecked(CallbackFailure),
}

impl ApplicationThreadCallError {
    // catch (Exception) excludes Error, and unavailable readout is not evidence
    // that a Native failure belongs to the original Exception class hierarchy.
    fn outside_exception_catch(&self) -> bool {
        match self {
            Self::OriginalUnchecked(failure) => {
                native_throwable_sdk::borrowed_readout(failure).map_or(true, |readout|
                    readout.context.is_null() || readout.operations.java_error
                        || readout.operations.thread_death)
            }
            _ => false,
        }
    }

    /// Keeps the exact Binder Status/LocalException lease while selecting the original
    /// DeadObject/TransactionTooLarge/Remote service-control branch before conversion.
    pub fn from_status(_operation: &str, status: binder::Status) -> Self {
        let dead = status.is_dead_object();
        let too_large = status.is_transaction_too_large();
        let remote = status.is_remote_transport_failure();
        let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
        if dead { Self::OriginalDeadObject(failure) }
        else if too_large { Self::OriginalTransactionTooLarge(failure) }
        else if remote { Self::OriginalRemote(failure) }
        else { Self::OriginalUnchecked(failure) }
    }

    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::OriginalDeadObject(failure) | Self::OriginalTransactionTooLarge(failure)
                | Self::OriginalRemote(failure) | Self::OriginalUnchecked(failure) => failure,
            // Only old non-Binder/test projections have no original Throwable lease.
            other => CallbackFailure::new(other),
        }
    }
}

impl fmt::Display for ApplicationThreadCallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DeadObject(message) | Self::TransactionTooLarge(message)
                | Self::Remote(message) => formatter.write_str(message),
            Self::OriginalDeadObject(error) | Self::OriginalTransactionTooLarge(error)
                | Self::OriginalRemote(error) | Self::OriginalUnchecked(error) => fmt::Display::fmt(error, formatter),
        }
    }
}

impl std::error::Error for ApplicationThreadCallError {}

pub trait ServiceConnectionTransport: Send + Sync + 'static {
    fn connected(
        &self,
        connection: &SpIBinder,
        component: &ComponentName,
        service: Option<&ServiceEndpoint>,
        dead: bool,
    ) -> Result<(), CallbackFailure>;

    fn binder_to_string_utf16(&self, connection: &SpIBinder) -> Result<Vec<u16>, CallbackFailure>;
}

/// AMS-local handoff from ActiveServices to the D03 process-error owner. The timeout decision and
/// annotation stay ActiveServices-owned; ANR collection, policy and termination stay AppErrors-
/// owned and run after the AMS lock is released.
pub trait ServiceAnrSource: Send + Sync + 'static {
    fn app_not_responding_for_service(&self, process: ProcessAnrReference, component: ComponentName,
        timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;

    fn crash_foreground_service_did_not_start(
        &self,
        process: ProcessSnapshot,
        component: ComponentName,
    ) -> Result<(), CallbackFailure>;

    fn crash_bad_foreground_service_notification(
        &self,
        process: ProcessSnapshot,
        component: ComponentName,
        message: String,
    ) -> Result<(), CallbackFailure>;

    fn app_not_responding_for_short_fgs(&self, process: ProcessAnrReference, component: ComponentName,
        timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

/// AMS-local OomAdjuster boundary used after the short-FGS callback grace period.
pub trait ServiceOomAdjusterSource: Send + Sync + 'static {
    fn update_process(&self, process: ProcessKey);

    fn update_service_process(&self, process: &ProcessServiceReference, reason: i32)
        -> Result<(), CallbackFailure>;

    fn enqueue_service_process(&self, process: &ProcessServiceReference);

    fn update_pending_service_targets(&self, reason: i32) -> Result<(), CallbackFailure>;

    fn demote_short_foreground_service(&self, process: ProcessSnapshot);
}

#[derive(Clone, Debug)]
pub struct ServiceStartArgs {
    pub task_removed: bool,
    pub start_id: i32,
    pub flags: u32,
    pub intent: Option<Intent>,
    pub owner_payload: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServiceStartResult {
    pub component: ComponentName,
    pub service: ServiceToken,
    pub start_id: i32,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServiceConnectionSnapshot {
    pub callback: SpIBinder,
    pub flags: u64,
    pub client: ProcessKey,
    pub client_uid: u32,
    pub client_process_name: String,
    pub client_package_name: String,
    pub client_label: i32,
    pub client_intent: Option<SpIBinder>,
    pub attributed_client: Option<ProcessKey>,
    pub service_dead: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServiceSnapshot {
    pub service: ServiceToken,
    pub component: ComponentName,
    pub package_name: String,
    pub defining_uid: u32,
    pub process: ProcessKey,
    pub user_id: u32,
    pub running: bool,
    pub start_requested: bool,
    pub pending_start_count: usize,
    pub delivered_start_count: usize,
    pub execute_nesting: i32,
    pub execute_foreground: bool,
    pub executing_start_uptime_millis: u64,
    pub foreground_required: bool,
    pub foreground_waiting: bool,
    pub is_foreground: bool,
    pub foreground_id: i32,
    pub foreground_service_type: u32,
    pub allow_start_foreground: bool,
    pub allow_while_in_use_permission_in_fgs: bool,
    pub start_foreground_count: u32,
    pub short_fgs_start_uptime_millis: Option<u64>,
    pub short_fgs_proc_state_demote_uptime_millis: Option<u64>,
    pub short_fgs_start_id: Option<i32>,
    pub connection_count: usize,
    pub connections: Vec<ServiceConnectionSnapshot>,
    /// API-34 `ServiceRecord.crashCount`, distinct from restart scheduling attempts.
    pub crash_count: u32,
    pub restart_count: u32,
    pub restart_delay_millis: u64,
    pub next_restart_uptime_millis: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ActiveServicesError {
    /// Same owned failure from the original Activity holder/LocalService call.
    Original(CallbackFailure),
    NotReady(&'static str),
    User(String),
    UserStopped(u32),
    Package(String),
    ServiceNotFound,
    AssociationDenied,
    FirewallDenied,
    NotExported {
        owning_uid: u32,
    },
    PermissionDenied(String),
    SingleUserPermissionDenied(ComponentName),
    AppOpDenied(String),
    CallerPackageMismatch(String),
    CallerProcessMissing,
    CallerProcessMismatch,
    BackgroundServiceStartSilentlyDenied(ComponentName),
    BackgroundServiceStartDenied(ComponentName),
    PermissionReviewRequired(ComponentName),
    ForegroundServiceStartDenied(ComponentName),
    ForegroundServiceStartSilentlyDenied(ComponentName),
    ForegroundNotificationRequired,
    MissingForegroundServiceType,
    ForegroundServiceTypePermissionDenied {
        foreground_service_type: u32,
        required_permissions: String,
    },
    StartForegroundCalledOnStoppedService(ComponentName),
    InvalidForegroundServiceTypeValue(i32),
    InvalidForegroundServiceType {
        requested: u32,
        manifest: u32,
    },
    InvalidBindingFlags(String),
    InvalidServiceInstance(String),
    InvalidSdkSandboxIdentity(String),
    SharedIsolatedProcessDenied(String),
    ExternalServiceDenied(String),
    IdentifierExhausted,
    MissingServiceRecord,
    UnknownService(ServiceToken),
    UnknownConnection(SpIBinder),
    ProcessStart(ProcessStartError),
    TransactionTooLarge(String),
    /// Original application-thread Binder failure, not a message-derived exception.
    OriginalTransactionTooLarge(CallbackFailure),
    ApplicationThread(ApplicationThreadCallError),
    InvalidStartResult(i32),
}

impl ActiveServicesError {
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::Original(failure) | Self::OriginalTransactionTooLarge(failure) => failure,
            Self::ApplicationThread(error) => error.into_callback_failure(),
            Self::ProcessStart(error) => error.into_callback_failure(),
            other => CallbackFailure::new(other),
        }
    }
}

impl fmt::Display for ActiveServicesError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Original(failure) => fmt::Display::fmt(failure, formatter),
            Self::NotReady(source) => write!(formatter, "ActiveServices {source} is not ready"),
            Self::User(message) => write!(formatter, "User owner rejected service call: {message}"),
            Self::UserStopped(user) => write!(formatter, "user {user} is stopped"),
            Self::Package(message) => {
                write!(formatter, "Package owner service lookup failed: {message}")
            }
            Self::ServiceNotFound => formatter.write_str("service was not found"),
            Self::AssociationDenied => formatter.write_str("package association is not allowed"),
            Self::FirewallDenied => formatter.write_str("service blocked by IntentFirewall"),
            Self::NotExported { owning_uid } => {
                write!(formatter, "service is not exported from uid {owning_uid}")
            }
            Self::PermissionDenied(permission) => {
                write!(formatter, "service requires permission {permission}")
            }
            Self::SingleUserPermissionDenied(component) => write!(
                formatter,
                "component {component} requests singleUser but does not hold {INTERACT_ACROSS_USERS}"
            ),
            Self::AppOpDenied(permission) => {
                write!(
                    formatter,
                    "service permission AppOp denied for {permission}"
                )
            }
            Self::CallerPackageMismatch(package_name) => write!(
                formatter,
                "calling package {package_name:?} does not belong to the Binder UID"
            ),
            Self::CallerProcessMissing => formatter.write_str("caller process is not registered"),
            Self::CallerProcessMismatch => {
                formatter.write_str("caller process PID/UID does not match AMS state")
            }
            Self::BackgroundServiceStartSilentlyDenied(component) => write!(
                formatter,
                "background service start was silently delayed for {component}"
            ),
            Self::BackgroundServiceStartDenied(component) => {
                write!(formatter, "background service start is not allowed for {component}")
            }
            Self::PermissionReviewRequired(component) => {
                write!(formatter, "service {component} requires permission review")
            }
            Self::ForegroundServiceStartDenied(component) => write!(
                formatter,
                "background foreground-service start is not allowed for {component}"
            ),
            Self::ForegroundServiceStartSilentlyDenied(component) => write!(
                formatter,
                "background foreground-service start was silently dropped for {component}"
            ),
            Self::ForegroundNotificationRequired => {
                formatter.write_str("startForeground requires a non-null notification")
            }
            Self::MissingForegroundServiceType => {
                formatter.write_str("startForeground requires a foreground service type")
            }
            Self::ForegroundServiceTypePermissionDenied {
                foreground_service_type,
                required_permissions,
            } => write!(
                formatter,
                "foreground service type 0x{foreground_service_type:08x} requires permissions {}",
                required_permissions
            ),
            Self::StartForegroundCalledOnStoppedService(component) => write!(
                formatter,
                "startForeground(shortService) called on stopped service {component}"
            ),
            Self::InvalidForegroundServiceTypeValue(value) => {
                write!(formatter, "invalid foreground service type {value}")
            }
            Self::InvalidForegroundServiceType {
                requested,
                manifest,
            } => write!(
                formatter,
                "foreground service type 0x{requested:08x} is not a subset of manifest type 0x{manifest:08x}"
            ),
            Self::InvalidBindingFlags(message) => formatter.write_str(message),
            Self::InvalidServiceInstance(message) => formatter.write_str(message),
            Self::InvalidSdkSandboxIdentity(message) => {
                write!(formatter, "invalid SDK sandbox service identity: {message}")
            }
            Self::SharedIsolatedProcessDenied(message) => formatter.write_str(message),
            Self::ExternalServiceDenied(message) => formatter.write_str(message),
            Self::IdentifierExhausted => formatter.write_str("service identifier exhausted"),
            Self::MissingServiceRecord => formatter.write_str("internal ServiceRecord disappeared"),
            Self::UnknownService(token) => write!(formatter, "unknown service token {token:?}"),
            Self::UnknownConnection(connection) => {
                write!(formatter, "unknown service connection {connection:?}")
            }
            Self::ProcessStart(error) => write!(formatter, "service process start failed: {error}"),
            Self::TransactionTooLarge(message) => {
                write!(formatter, "service callback transaction too large: {message}")
            }
            Self::OriginalTransactionTooLarge(error) => fmt::Display::fmt(error, formatter),
            Self::ApplicationThread(error) => fmt::Display::fmt(error, formatter),
            Self::InvalidStartResult(result) => {
                write!(formatter, "unknown Service.onStartCommand result {result}")
            }
        }
    }
}

impl std::error::Error for ActiveServicesError {}

impl From<ProcessStartError> for ActiveServicesError {
    fn from(error: ProcessStartError) -> Self {
        Self::ProcessStart(error)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ActiveServicesDiagnostic {
    PackageUnstopFailed {
        package_name: String,
        user_id: u32,
        message: String,
    },
    ApplicationThreadCallFailed {
        process: ProcessKey,
        operation: &'static str,
        message: String,
    },
    ConnectionCallbackFailed {
        connection: SpIBinder,
        message: String,
    },
    RestartQueueClosed {
        service: ServiceToken,
    },
    ServiceTimeoutQueueClosed {
        process: ProcessKey,
    },
    ForegroundServiceTimeoutQueueClosed {
        component: ComponentName,
    },
    ForegroundNotificationFailed {
        component: ComponentName,
        operation: &'static str,
        message: String,
    },
    ForegroundAppOpFailed {
        component: ComponentName,
        operation: &'static str,
        message: String,
    },
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) struct ServiceId(u64);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) struct ConnectionId(u64);

struct ServiceStartOptions {
    validate_live_caller: bool,
    require_foreground: bool,
    background_start_privileges: BackgroundStartPrivileges,
    sdk_sandbox: Option<SdkSandboxServiceIdentity>,
}

struct ServiceMap {
    by_instance_name: BTreeMap<ComponentName, ServiceId>,
    // ArrayMap.valueAt uses signed ComponentName Java hashes; unequal keys with equal hashes
    // retain their insertion order. This is distinct from the BTreeMap lookup key order.
    by_instance_order: Vec<ServiceId>,
    by_intent: BTreeMap<IntentFilterKey, ServiceId>,
    // Original per-user Handler and ArrayLists, not routing keys or a second service graph.
    handler: Handler,
    starting_background: Vec<Arc<ServiceRecordOomReference>>,
    delayed_starts: Vec<Arc<ServiceRecordOomReference>>,
    // Original ActiveForegroundApps is a distinct census: exited FGS records may remain
    // here until the display-duration policy removes them. Never derive it from services.
    active_foreground_apps: Vec<ActiveForegroundApp>,
    // Read/reset belongs to the explicitly unpaired updateForegroundApps display tail.
    #[allow(dead_code)]
    active_foreground_apps_changed: bool,
}

struct ActiveForegroundApp {
    package: String,
    uid: i32,
    app_on_top: bool,
    #[allow(dead_code)]
    shown_while_top: bool,
    num_active: i32,
    // Original foregroundAppShownEnoughLocked/updateScreenState readers remain unpaired.
    #[allow(dead_code)]
    shown_while_screen_on: bool,
    #[allow(dead_code)]
    start_time: u64,
    #[allow(dead_code)]
    start_visible_time: u64,
    #[allow(dead_code)]
    end_time: u64,
}

#[cfg(target_os = "android")]
struct ServiceMapHandlerBinding {
    owner: Weak<ActiveServicesInner>,
    user_id: u32,
}
#[cfg(target_os = "android")]
impl native_framework::native_handler_runtime_owner::RustMessageDispatcher for ServiceMapHandlerBinding {
    fn class_name(&self) -> &'static str { "com.android.server.am.ActiveServices$ServiceMap" }
    unsafe fn handle_message(&self, raw: *const std::ffi::c_void)
        -> Result<(), native_framework::native_handler_runtime_owner::CallbackFailure> {
        let message = native_framework::native_message_client::Message::from_borrowed(raw);
        match message.scalars().what {
            1 | 3 => {
                let owner = self.owner.upgrade().expect("queued ServiceMap retains ActiveServices");
                let _ams = owner.state.lock_owner();
                // These messages are produced by the distinct background startService
                // scheduling path. Bound-service bringUp/create/restart does not add to
                // either list; do not pretend the future rescheduler has run.
                Err(native_framework::native_handler_runtime_owner::CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Unsupported,
                        format!("ServiceMap({}) rescheduleDelayedStarts is not paired", self.user_id))))
            }
            2 => Err(native_framework::native_handler_runtime_owner::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "ServiceMap.updateForegroundApps is not paired"))),
            _ => Ok(()),
        }
    }
}

#[derive(Clone)]
struct StartItem {
    task_removed: bool,
    id: i32,
    intent: Option<Intent>,
    owner_payload: Vec<u8>,
    delivered_uptime_millis: u64,
    delivery_count: i32,
    done_executing_count: i32,
}

struct IntentBindRecord {
    key: IntentFilterKey,
    filter_hash: i32,
    intent: Intent,
    data: Mutex<IntentBindRecordData>,
}

impl IntentBindRecord {
    fn fields(&self) -> MutexGuard<'_, IntentBindRecordData> {
        lock_unpoisoned(&self.data)
    }
}

struct IntentBindRecordData {
    apps: Vec<Arc<AppBindRecord>>,
    binder: Option<ServiceEndpoint>,
    requested: bool,
    received: bool,
    has_bound: bool,
    do_rebind: bool,
}

struct AppBindRecord {
    client_record: ProcessServiceBinding,
    attributed_client_record: Option<ProcessServiceBinding>,
    connections: Mutex<Vec<Weak<ConnectionRecordAllocation>>>,
}

pub(crate) struct ConnectionRecord {
    // A source lease, not another Android ConnectionRecord. All original fields
    // and membership identities stay on allocation; only this escaping view
    // owns the actual client/WPC, host and Activity roots through its return.
    allocation: Arc<ConnectionRecordAllocation>,
    client_record: ProcessServiceReference,
    service_record: Arc<ServiceRecordOomReference>,
    attributed_client_record: Option<ProcessServiceReference>,
    activity: Option<Arc<dyn native_framework::native_activity_manager_internal_client::ActivityServiceConnectionsHolder>>,
}

impl std::ops::Deref for ConnectionRecord {
    type Target = ConnectionRecordAllocation;
    fn deref(&self) -> &Self::Target { &self.allocation }
}

pub(crate) struct ConnectionRecordAllocation {
    source: Mutex<Weak<ConnectionRecord>>,
    id: ConnectionId,
    service: ServiceId,
    client: ProcessKey,
    service_record: Arc<ServiceRecordAllocation>,
    // ConnectionRecord.binding.intent retains the original IntentBindRecord,
    // including when a synchronous callback clears ServiceRecord.bindings.
    binding: Arc<IntentBindRecord>,
    app_binding: Arc<AppBindRecord>,
    association: Mutex<Option<Arc<dyn super::app_profiler::ProcessStatsAssociation>>>,
    activity: Option<Arc<dyn native_framework::native_activity_manager_internal_client::ActivityServiceConnectionsHolderBinding>>,
    callback: SpIBinder,
    flags: u64,
    client_uid: u32,
    client_process_name: String,
    client_package_name: String,
    // Original ConnectionRecord client metadata; the PendingIntent keeps its Binder identity.
    client_label: i32,
    client_intent: Option<SpIBinder>,
    alias_component: Option<ComponentName>,
    service_dead: AtomicBool,
    string_name: OnceLock<Box<str>>,
}

impl ConnectionRecord {
    pub(crate) fn resident_allocation(&self) -> Arc<ConnectionRecordAllocation> {
        Arc::clone(&self.allocation)
    }
    pub(crate) fn service_member_root(&self) -> Arc<ServiceRecordOomReference> {
        Arc::clone(&self.service_record)
    }
    pub(crate) fn id(&self) -> ConnectionId { self.id }
    fn service_dead(&self) -> bool { self.service_dead.load(Ordering::Relaxed) }
    pub(crate) fn client_for_oom(&self) -> ProcessServiceReference { self.client_record.clone() }
    pub(crate) fn flags_for_oom(&self) -> u64 { self.flags }
    pub(crate) fn attributed_client_for_oom(&self) -> Option<ProcessServiceReference> {
        self.attributed_client_record.clone()
    }
    pub(crate) fn track_proc_state(&self, state: i32, sequence: i64) -> Result<(), CallbackFailure> {
        let association = lock_unpoisoned(&self.association).clone();
        if let Some(association) = association { association.track_proc_state(state, sequence)?; }
        Ok(())
    }
    fn start_association_if_needed(&self) -> Result<(), CallbackFailure> {
        if lock_unpoisoned(&self.association).is_some() { return Ok(()); }
        let Some(host) = self.service_record.running_record() else { return Ok(()); };
        if self.service_record.application_uid == self.client_uid
            && self.service_record.process_name == self.client_process_name { return Ok(()); }
        let process = host.report_reference();
        let snapshot = process.pss_profile_for_association().snapshot();
        let package = self.service_record.instance_name.package_name();
        let Some(version) = snapshot.package_versions.get(package) else {
            native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                "ActivityManager", &format!("No package in referenced service {}: proc={}",
                    self.service_record.instance_name.flatten_to_short_string(), process.diagnostic()))
                .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            return Ok(());
        };
        if !process.pss_profile_for_association().process_stats_is_active() {
            native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                "ActivityManager", &format!("Inactive holder in referenced service {}: proc={}",
                    self.service_record.instance_name.flatten_to_short_string(), process.diagnostic()))
                .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            return Ok(());
        }
        let version = version.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "ServiceRecord selected holder lost its original versionCode")))?;
        let stats = self.service_record.process_stats.as_ref().expect("AMS creates ProcessStats before ServiceRecord");
        let association = stats.start_association(&super::app_profiler::ProcessStatsAssociationRequest {
            package: package.to_owned(), uid: process.application_uid(), version,
            process_name: process.process_name().to_owned(), process,
            component_class: self.service_record.instance_name.class_name().to_owned(),
            source_uid: self.client_uid, source_process_name: self.client_process_name.clone(),
            source_package: self.client_package_name.clone(), kind: "service",
        })?;
        let previous = std::mem::replace(&mut *lock_unpoisoned(&self.association), association);
        drop(previous);
        Ok(())
    }
    fn stop_association(&self) -> Result<(), CallbackFailure> {
        let association = lock_unpoisoned(&self.association).clone();
        if let Some(association) = association {
            association.stop()?;
            let previous = lock_unpoisoned(&self.association).take();
            drop(previous);
        }
        Ok(())
    }
    pub(crate) fn activity_for_oom(&self)
        -> Option<Arc<dyn native_framework::native_activity_manager_internal_client::ActivityServiceConnectionsHolder>> {
        self.activity.clone()
    }
}

impl ConnectionRecordAllocation {
    fn diagnostic_name(&self) -> &str {
        self.string_name.get_or_init(|| {
            let mut name = String::with_capacity(128);
            let user = self.client_uid / PER_USER_RANGE;
            write!(name, "ConnectionRecord{{{:x} u{user} ", self.id.0 as u32).unwrap();
            for (flag, label) in [
                (BIND_AUTO_CREATE, "CR "),
                (BIND_DEBUG_UNBIND, "DBG "),
                (BIND_NOT_FOREGROUND, "!FG "),
                (BIND_IMPORTANT_BACKGROUND, "IMPB "),
                (BIND_ABOVE_CLIENT, "ABCLT "),
                (BIND_ALLOW_OOM_MANAGEMENT, "OOM "),
                (BIND_WAIVE_PRIORITY, "WPRI "),
                (BIND_IMPORTANT, "IMP "),
                (BIND_ADJUST_WITH_ACTIVITY, "WACT "),
                (BIND_FOREGROUND_SERVICE_WHILE_AWAKE, "FGSA "),
                (BIND_FOREGROUND_SERVICE, "FGS "),
                (BIND_TREAT_LIKE_ACTIVITY, "LACT "),
                (BIND_SCHEDULE_LIKE_TOP_APP, "SLTA "),
                (BIND_TREAT_LIKE_VISIBLE_FOREGROUND_SERVICE, "VFGS "),
                (BIND_SHOWING_UI, "UI "),
                (BIND_NOT_VISIBLE, "!VIS "),
                (BIND_NOT_PERCEPTIBLE, "!PRCP "),
                (BIND_ALLOW_ACTIVITY_STARTS, "BALF "),
                (BIND_INCLUDE_CAPABILITIES, "CAPS "),
            ] {
                if self.flags & flag != 0 {
                    name.push_str(label);
                }
            }
            if self.service_dead.load(Ordering::Relaxed) {
                name.push_str("DEAD ");
            }
            let service = self.service_record.instance_name.flatten_to_short_string();
            let binder = self.callback.as_native() as usize as u32;
            write!(name, "{service}:@{binder:x} flags=0x{:x}}}", self.flags).unwrap();
            name.into_boxed_str()
        })
    }

    pub(crate) fn has_above_client_flag(&self) -> bool { self.flags & BIND_ABOVE_CLIENT != 0 }
    pub(crate) fn retain_source(self: &Arc<Self>) -> Arc<ConnectionRecord> {
        if let Some(source) = lock_unpoisoned(&self.source).upgrade() { return source; }
        // Promoting the original Activity binding takes its Record monitor. No
        // Rust connection storage guard may cross that original lock acquisition.
        let retained = Arc::new(ConnectionRecord {
            allocation: Arc::clone(self),
            client_record: self.app_binding.client_record.retain(),
            service_record: self.service_record.retain_source(),
            attributed_client_record: self.app_binding.attributed_client_record.as_ref()
                .map(ProcessServiceBinding::retain),
            activity: self.activity.as_ref().map(|activity| activity.retain()
                .expect("resident connection lost its original Activity holder owner")),
        });
        let mut source = lock_unpoisoned(&self.source);
        if let Some(existing) = source.upgrade() {
            drop(source);
            drop(retained);
            return existing;
        }
        *source = Arc::downgrade(&retained);
        drop(source);
        retained
    }
}

// This is only a member's escaping lease. Original fields and all membership
// identities remain on allocation. In particular there is no activity lease
// here: the escaping holder already roots it and owns this lease, not vice versa.
struct ActivityConnectionRoots {
    _allocation: Arc<ConnectionRecordAllocation>,
    _client: ProcessServiceReference,
    _service: Arc<ServiceRecordOomReference>,
    _attributed_client: Option<ProcessServiceReference>,
}

impl native_framework::native_activity_manager_internal_client::ActivityServiceConnection
    for ConnectionRecordAllocation {
    fn into_any(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> { self }
    fn retain_for_holder(self: Arc<Self>) -> Arc<dyn std::any::Any + Send + Sync> {
        Arc::new(ActivityConnectionRoots {
            _client: self.app_binding.client_record.retain(),
            _service: self.service_record.retain_source(),
            _attributed_client: self.app_binding.attributed_client_record.as_ref()
                .map(ProcessServiceBinding::retain),
            _allocation: self,
        })
    }
}

pub(crate) fn append_activity_connection_name(
    connection: Arc<dyn native_framework::native_activity_manager_internal_client::ActivityServiceConnection>,
    text: &mut String,
) -> Result<(), CallbackFailure> {
    let connection = connection.into_any().downcast::<ConnectionRecordAllocation>()
        .map_err(|_| native_throwable_sdk::class_cast_message(None))?;
    text.push_str(connection.diagnostic_name());
    Ok(())
}

/// Original ServiceRecord.getConnections ArrayMap and its ArrayList values. The
/// map and each retained list have one membership store; routing remains on
/// ActiveServices. Inward links avoid service -> connection -> service cycles.
#[derive(Default)]
struct ServiceConnections {
    groups: Mutex<Vec<(SpIBinder, i32, Arc<ServiceConnectionList>)>>,
}
#[derive(Default)]
pub(crate) struct ServiceConnectionList {
    members: Mutex<Vec<Weak<ConnectionRecordAllocation>>>,
}
impl ServiceConnectionList {
    pub(crate) fn len(&self) -> usize { lock_unpoisoned(&self.members).len() }
    pub(crate) fn get(&self, index: usize) -> Arc<ConnectionRecord> {
        let member = lock_unpoisoned(&self.members)[index].upgrade()
            .expect("ServiceRecord connection lost its original member root");
        member.retain_source()
    }
    fn get_for_failure_log(&self, index: usize) -> Result<Arc<ConnectionRecord>, CallbackFailure> {
        let (member, size) = {
            let members = lock_unpoisoned(&self.members);
            (members.get(index).cloned(), members.len())
        };
        let member = member.ok_or_else(|| native_framework::native_throwable_sdk::index_out_of_bounds_message(
            Some(&format!("Index: {index}, Size: {size}").to_utf16_vec())))?;
        Ok(member.upgrade().expect("live ServiceRecord list retains its canonical connection")
            .retain_source())
    }
}
impl ServiceConnections {
    fn add(&self, connection: &Arc<ConnectionRecord>) {
        let mut groups = lock_unpoisoned(&self.groups);
        if let Some((_, _, list)) = groups.iter().find(|(binder, _, _)| *binder == connection.callback) {
            lock_unpoisoned(&list.members).push(Arc::downgrade(&connection.allocation));
            return;
        }
        // Binder's Object identity hash is immutable; the SDK-native allocation
        // identity supplies it without replacing Binder equality by PID/handle.
        let hash = connection.callback.as_native() as usize as i32;
        let index = groups.iter().position(|(_, existing, _)| *existing > hash).unwrap_or(groups.len());
        groups.insert(index, (connection.callback.clone(), hash, Arc::new(ServiceConnectionList {
            members: Mutex::new(vec![Arc::downgrade(&connection.allocation)]),
        })));
    }
    fn ids(&self) -> Vec<ConnectionId> {
        lock_unpoisoned(&self.groups).iter().flat_map(|(_, _, list)| {
            lock_unpoisoned(&list.members).iter().map(|connection| connection.upgrade()
                .expect("ServiceRecord connection lost its ActiveServices/removal root").id).collect::<Vec<_>>()
        }).collect()
    }
    fn is_empty(&self) -> bool { lock_unpoisoned(&self.groups).is_empty() }
    fn retain(&self, mut retain: impl FnMut(&ConnectionId) -> bool) {
        lock_unpoisoned(&self.groups).retain(|(_, _, list)| {
            let mut members = lock_unpoisoned(&list.members);
            members.retain(|connection| retain(&connection.upgrade()
                .expect("ServiceRecord connection lost its ActiveServices/removal root").id));
            !members.is_empty()
        });
    }
    fn count(&self) -> usize { lock_unpoisoned(&self.groups).len() }
    fn at(&self, index: usize) -> Arc<ServiceConnectionList> {
        Arc::clone(&lock_unpoisoned(&self.groups)[index].2)
    }
}

/// Escaping reference to the complete original ServiceRecord allocation. The
/// root members contain only ownership of the same mApp/allowed-start objects;
/// their original field identities stay on allocation and change at setProcess.
pub(crate) struct ServiceRecordOomReference {
    allocation: Arc<ServiceRecordAllocation>,
    running_root: Mutex<Option<ProcessServiceReference>>,
    allowed_start_root: Mutex<Option<ProcessServiceReference>>,
}

impl std::ops::Deref for ServiceRecordOomReference {
    type Target = ServiceRecordAllocation;
    fn deref(&self) -> &Self::Target { &self.allocation }
}

pub(crate) struct ServiceRecordAllocation {
    // Weak identity of its live escaping lease, not routing or Android state.
    source: Mutex<Weak<ServiceRecordOomReference>>,
    data: Mutex<ServiceRecordData>,
    instance_name: ComponentName,
    application_uid: u32,
    process_name: String,
    process_stats: Option<super::app_profiler::ProcessStatsDirectLease>,
    running_record: Mutex<Option<ProcessServiceBinding>>,
    start_requested: AtomicBool,
    last_activity_uptime_millis: AtomicU64,
    last_top_almost_perceptible_bind_request: AtomicI64,
    is_foreground: AtomicBool,
    foreground_service_type: AtomicU32,
    allow_while_in_use_permission_in_fgs: AtomicBool,
    keep_warming: AtomicBool,
    connections: ServiceConnections,
}
impl ServiceRecordOomReference {
    pub(crate) fn resident_allocation(&self) -> Arc<ServiceRecordAllocation> {
        Arc::clone(&self.allocation)
    }
    fn same_allocation(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.allocation, &other.allocation)
    }
    pub(crate) fn id_for_process_services(&self) -> ServiceId {
        ServiceId(lock_unpoisoned(&self.data).stats_id)
    }
    fn fields<'a>(self: &'a Arc<Self>) -> ServiceRecord<'a> {
        ServiceRecord { oom: self, data: lock_unpoisoned(&self.data) }
    }
    pub(crate) fn running_record(&self) -> Option<ProcessServiceReference> {
        lock_unpoisoned(&self.running_root).clone()
    }
    fn update_process_state_on_request(&self) {
        let state = self.running_record().map_or(super::process::PROCESS_STATE_NONEXISTENT,
            |app| app.process_state_on_service_request());
        lock_unpoisoned(&self.data).process_state_on_request = state;
    }
    pub(crate) fn binder_entity(&self) -> SpIBinder { lock_unpoisoned(&self.data).token.clone() }
    fn background_privileges_with_exclusive_token(&self) -> BackgroundStartPrivileges {
        let fields = lock_unpoisoned(&self.data);
        if fields.allowed_bg_activity_starts_by_binding {
            BackgroundStartPrivileges::allow_background_activity_starts(None)
        } else if fields.background_privileges_by_start.is_empty() {
            BackgroundStartPrivileges::None
        } else { fields.background_privileges_by_start_merged.clone() }
    }
    pub(crate) fn start_requested(&self) -> bool { self.start_requested.load(Ordering::Relaxed) }
    pub(crate) fn last_activity(&self) -> u64 { self.last_activity_uptime_millis.load(Ordering::Relaxed) }
    pub(crate) fn service_permission(&self) -> Option<String> {
        lock_unpoisoned(&self.data).info.permission.clone()
    }
    fn diagnostic(&self) -> String {
        let fields = lock_unpoisoned(&self.data);
        format!("ServiceRecord{{{:x} u{} {}}}", Arc::as_ptr(&self.allocation) as usize as i32,
            fields.user_id, self.instance_name.flatten_to_short_string())
    }
    pub(crate) fn last_top_almost_perceptible_bind_request(&self) -> i64 {
        self.last_top_almost_perceptible_bind_request.load(Ordering::Relaxed)
    }
    pub(crate) fn is_almost_perceptible(&self) -> bool {
        if self.last_top_almost_perceptible_bind_request() <= 0 { return false; }
        for group in (0..self.connection_group_count()).rev() {
            let list = self.connections_at(group);
            for index in (0..list.len()).rev() {
                if list.get(index).flags & BIND_ALMOST_PERCEPTIBLE != 0 { return true; }
            }
        }
        false
    }
    pub(crate) fn is_foreground(&self) -> bool { self.is_foreground.load(Ordering::Relaxed) }
    pub(crate) fn foreground_service_type(&self) -> u32 { self.foreground_service_type.load(Ordering::Relaxed) }
    pub(crate) fn allow_while_in_use_permission_in_fgs(&self) -> bool {
        self.allow_while_in_use_permission_in_fgs.load(Ordering::Relaxed)
    }
    pub(crate) fn keep_warming(&self) -> bool { self.keep_warming.load(Ordering::Relaxed) }
    pub(crate) fn connection_group_count(&self) -> usize { self.connections.count() }
    pub(crate) fn connections_at(&self, index: usize) -> Arc<ServiceConnectionList> { self.connections.at(index) }
    pub(crate) fn instance_name(&self) -> &ComponentName { &self.instance_name }
    fn needed(&self) -> bool {
        self.start_requested() || self.has_auto_create()
    }
    fn has_auto_create(&self) -> bool {
        for group in 0..self.connection_group_count() {
            let list = self.connections_at(group);
            for index in 0..list.len() {
                if list.get(index).flags & BIND_AUTO_CREATE != 0 { return true; }
            }
        }
        false
    }
}

impl ServiceRecordAllocation {
    pub(crate) fn is_foreground(&self) -> bool { self.is_foreground.load(Ordering::Relaxed) }
    pub(crate) fn retain_source(self: &Arc<Self>) -> Arc<ServiceRecordOomReference> {
        let mut source = lock_unpoisoned(&self.source);
        if let Some(source) = source.upgrade() { return source; }
        let running = lock_unpoisoned(&self.running_record).as_ref()
            .map(ProcessServiceBinding::retain);
        let allowed = lock_unpoisoned(&self.data).app_allowing_bg_activity_starts_by_start.clone();
        let retained = Arc::new(ServiceRecordOomReference {
            allocation: Arc::clone(self), running_root: Mutex::new(running),
            allowed_start_root: Mutex::new(allowed.as_ref().map(ProcessServiceBinding::retain)),
        });
        *source = Arc::downgrade(&retained);
        retained
    }
}

#[derive(Clone, Copy)]
struct ShortFgsInfo {
    start_uptime_millis: u64,
    proc_state_demote_uptime_millis: u64,
    start_foreground_count: u32,
    start_id: i32,
    generation: u64,
}

struct ServiceRecordData {
    stats_id: u64,
    token: SpIBinder,
    name: ComponentName,
    instance_name: ComponentName,
    defining_package_name: String,
    defining_uid: u32,
    intent_key: IntentFilterKey,
    intent: Intent,
    info: ResolvedService,
    user_id: u32,
    process: ProcessKey,
    sdk_sandbox: Option<SdkSandboxServiceIdentity>,
    in_shared_isolated_process: bool,
    running_process: Option<ProcessKey>,
    application_thread: Option<SpIBinder>,
    // Original ServiceRecord.mProcessStateOnRequest, not a process-map snapshot.
    process_state_on_request: i32,
    allowed_bg_activity_starts_by_binding: bool,
    background_privileges_by_start: Vec<BackgroundStartPrivileges>,
    background_privileges_by_start_merged: BackgroundStartPrivileges,
    app_allowing_bg_activity_starts_by_start: Option<ProcessServiceBinding>,
    cleanup_bg_activity_starts_by_start_callback: Option<CallbackToken>,
    pending_connection_group: i32,
    pending_connection_importance: i32,
    // Original ServiceRecord bindings order: signed filter hash, then insertion
    // order within a collision group. This is the sole binding-record storage.
    bindings: Vec<Arc<IntentBindRecord>>,
    pending_starts: Vec<StartItem>,
    delivered_starts: Vec<StartItem>,
    last_start_id: i32,
    stop_if_killed: bool,
    call_start: bool,
    created_from_foreground: bool,
    execute_nesting: i32,
    execute_foreground: bool,
    allowlist_manager: bool,
    executing_start_uptime_millis: u64,
    foreground_required: bool,
    foreground_waiting: bool,
    foreground_id: i32,
    foreground_notification: Option<NotificationLease>,
    create_elapsed_realtime_millis: u64,
    // Original mDestroyTime is retained by this same record; dump is not yet a consumer.
    #[allow(dead_code)]
    destroy_uptime_millis: u64,
    foreground_exit_uptime_millis: u64,
    foreground_start_op_active: bool,
    allow_start_foreground: bool,
    start_foreground_count: u32,
    short_fgs_info: Option<ShortFgsInfo>,
    short_fgs_generation: u64,
    short_fgs_timeout_token: ObjectToken,
    recent_calling_pid: i32,
    recent_calling_uid: u32,
    recent_calling_package: Option<String>,
    is_not_app_component_usage: bool,
    recent_background_start_privileges: BackgroundStartPrivileges,
    foreground_timeout_generation: u64,
    foreground_timeout_token: ObjectToken,
    destroying: bool,
    restart_time_uptime_millis: u64,
    /// Number of recent crashes of the hosting process while this service was running.
    crash_count: u32,
    restart_count: u32,
    total_restart_count: u32,
    restart_delay_millis: u64,
    next_restart_uptime_millis: u64,
    earliest_restart_uptime_millis: u64,
    restart_scheduling_uptime_millis: u64,
    restart_token: CallbackToken,
    // Original ServiceRestarter.mService. The same escaped Runnable/message
    // roots its actual target, while the resident inward binding avoids a cycle.
    restarter_service: Option<Weak<ServiceRecordOomReference>>,
    tracked_started: bool,
    stats_bound_active: bool,
    tracked_bound: bool,
    tracked_executing: bool,
    tracked_foreground: bool,
    tracked_owner: bool,
    tracked_restarting: bool,
}

struct ProcessConnectionGroup {
    // ProcessServiceRecord retains the ServiceRecord that last supplied this grouping even after
    // the service itself stops. The group is cleared only by updateServiceGroup(group <= 0) or
    // process death, matching Android 14.
    #[allow(dead_code)]
    connection_service: ServiceId,
    group: i32,
    importance: i32,
}

struct ExecutingServicesRecord {
    // This entry roots the original app for its timeout. Executing membership and
    // mExecServicesFg live only in that app's canonical ProcessServiceRecord.
    process: ProcessServiceReference,
    timeout_generation: u64,
    timeout_token: ObjectToken,
}

// This guard is only a short Rust field borrow under the original AMS monitor;
// it must be released before an owner callback. The Arc above is the object root.
struct ServiceRecord<'a> {
    oom: &'a Arc<ServiceRecordOomReference>,
    data: MutexGuard<'a, ServiceRecordData>,
}
impl std::ops::Deref for ServiceRecord<'_> {
    type Target = ServiceRecordData;
    fn deref(&self) -> &Self::Target { &self.data }
}
impl std::ops::DerefMut for ServiceRecord<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.data }
}

impl ServiceRecord<'_> {
    fn can_stop_if_killed(&self, start_canceled: bool) -> bool {
        is_short_foreground_service(self) || (self.oom.start_requested()
            && (self.stop_if_killed || start_canceled) && self.pending_starts.is_empty())
    }

    fn next_start_id(&mut self) -> i32 {
        self.last_start_id = self.last_start_id.wrapping_add(1);
        if self.last_start_id < 1 {
            self.last_start_id = 1;
        }
        self.last_start_id
    }

    // ServiceRecord.getTracker is lazy and skips persistent applications. Each transition
    // enters the same ProcessStatsService.mLock while AMS still holds its original monitor.
    fn track(&mut self, transition: super::app_profiler::ProcessStatsServiceTransition,
        enabled: bool) {
        let Some(stats) = self.oom.process_stats.as_ref() else { return; };
        stats.service_transition(self.stats_id(), &self.info.package_name, self.info.uid,
            self.info.long_version_code, &self.info.process_name,
            self.info.component.class_name(), self.info.persistent, transition, enabled);
    }

    fn stats_id(&self) -> u64 { self.stats_id }

    fn sync_tracker(&mut self, _now: u64) {
        use super::app_profiler::ProcessStatsServiceTransition as Transition;
        if self.info.persistent { return; }
        let started = self.oom.start_requested();
        let bound = self.stats_bound_active;
        let executing = self.execute_nesting != 0;
        let foreground = self.oom.is_foreground();
        if started != self.tracked_started {
            self.track(Transition::Started, started);
            self.tracked_started = started;
            self.tracked_owner = true;
        }
        if bound != self.tracked_bound {
            self.track(Transition::Bound, bound);
            self.tracked_bound = bound;
            self.tracked_owner = true;
        }
        if executing != self.tracked_executing {
            self.track(Transition::Executing, executing);
            self.tracked_executing = executing;
            self.tracked_owner = true;
        }
        if foreground != self.tracked_foreground {
            self.track(Transition::Foreground, foreground);
            self.tracked_foreground = foreground;
            self.tracked_owner = true;
        }
    }

    fn set_restarting_tracker(&mut self, restarting: bool, _now: u64) {
        use super::app_profiler::ProcessStatsServiceTransition as Transition;
        if self.info.persistent || self.tracked_restarting == restarting { return; }
        self.track(Transition::Restarting, restarting);
        self.tracked_restarting = restarting;
    }
}

// Keep ServiceId order for the owner scans. IDs normally grow, so new records
// append to the compact index and lookups still use binary search.
#[derive(Default)]
struct ServiceRecords(Vec<(ServiceId, Arc<ServiceRecordOomReference>)>);
impl ServiceRecords {
    fn position(&self, id: &ServiceId) -> Result<usize, usize> {
        self.0.binary_search_by_key(id, |(key, _)| *key)
    }

    fn record(&self, id: &ServiceId) -> Option<&Arc<ServiceRecordOomReference>> {
        let index = self.position(id).ok()?;
        Some(&self.0[index].1)
    }

    fn reference(&self, id: &ServiceId) -> Option<Arc<ServiceRecordOomReference>> {
        self.record(id).cloned()
    }
    fn get(&self, id: &ServiceId) -> Option<ServiceRecord<'_>> {
        self.record(id).map(ServiceRecordOomReference::fields)
    }
    fn get_mut(&mut self, id: &ServiceId) -> Option<ServiceRecord<'_>> { self.get(id) }
    fn insert(&mut self, id: ServiceId, record: Arc<ServiceRecordOomReference>)
        -> Option<Arc<ServiceRecordOomReference>> {
        match self.position(&id) {
            Ok(index) => Some(std::mem::replace(&mut self.0[index].1, record)),
            Err(index) => {
                self.0.insert(index, (id, record));
                None
            }
        }
    }
    fn remove(&mut self, id: &ServiceId) -> Option<Arc<ServiceRecordOomReference>> {
        let index = self.position(id).ok()?;
        let (_, record) = self.0.remove(index);
        if self.0.len() < self.0.capacity() / 4 {
            self.0.shrink_to(self.0.len() * 2);
        }
        Some(record)
    }
    fn is_empty(&self) -> bool { self.0.is_empty() }
    #[cfg(not(target_os = "android"))]
    fn values_mut(&mut self) -> impl DoubleEndedIterator<Item = ServiceRecord<'_>> + '_ {
        self.values()
    }
    fn iter(&self) -> impl DoubleEndedIterator<Item = (&ServiceId, ServiceRecord<'_>)> + '_ {
        self.0.iter().map(|(id, record)| (id, record.fields()))
    }
    fn values(&self) -> impl DoubleEndedIterator<Item = ServiceRecord<'_>> + '_ {
        self.0.iter().map(|(_, record)| record.fields())
    }
}

// Original mDestroyingServices is an insertion-ordered list of the full records,
// not ids resolved through a mutable routing map after a callback.
#[derive(Default)]
struct DestroyingServiceRecords(Vec<Arc<ServiceRecordOomReference>>);
impl DestroyingServiceRecords {
    fn contains(&self, id: &ServiceId) -> bool {
        self.0.iter().any(|record| record.id_for_process_services() == *id)
    }
    fn insert(&mut self, record: Arc<ServiceRecordOomReference>) { self.0.push(record); }
    fn remove(&mut self, id: &ServiceId) -> bool {
        if let Some(index) = self.0.iter().position(|record| record.id_for_process_services() == *id) {
            self.0.remove(index);
            true
        } else { false }
    }
    fn len(&self) -> usize { self.0.len() }
    fn at(&self, index: usize) -> Arc<ServiceRecordOomReference> { Arc::clone(&self.0[index]) }
    fn remove_at(&mut self, index: usize) { self.0.remove(index); }
}

#[derive(Default)]
pub(crate) struct ActiveServicesState {
    service_maps: BTreeMap<u32, ServiceMap>,
    services: ServiceRecords,
    services_by_token: BTreeMap<SpIBinder, ServiceId>,
    connections: BTreeMap<ConnectionId, Arc<ConnectionRecord>>,
    connections_by_callback: BTreeMap<SpIBinder, Vec<ConnectionId>>,
    // AOSP ArrayLists: pending insertion order and scheduled restart-time order.
    // ServiceId order is not a scheduling order (records can leave and re-enter).
    pending_services: Vec<ServiceId>,
    restarting_services: Vec<ServiceId>,
    destroying_services: DestroyingServiceRecords,
    executing_services_by_process: BTreeMap<ProcessKey, ExecutingServicesRecord>,
    treated_like_activity_processes: BTreeSet<ProcessKey>,
    connection_groups_by_process: BTreeMap<ProcessKey, ProcessConnectionGroup>,
    foreground_service_logger: foreground_service_logger::ForegroundServiceTypeLoggerState,
    next_service_id: u64,
    next_connection_id: u64,
    next_bind_sequence: u64,
    process_stats: Option<super::app_profiler::ProcessStatsDirectLease>,
    restart_backoff_disabled_packages: BTreeSet<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct ServiceBindingOomFact {
    pub(crate) client: ProcessKey,
    pub(crate) attributed_client: Option<ProcessKey>,
    pub(crate) flags: u64,
    pub(crate) service_last_activity_uptime_millis: u64,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ServiceOomFacts {
    pub(crate) running_service_count: usize,
    pub(crate) executing: bool,
    pub(crate) execute_foreground: bool,
    pub(crate) has_started_services: bool,
    pub(crate) most_recent_service_activity_uptime_millis: u64,
    pub(crate) has_foreground_services: bool,
    pub(crate) has_non_short_foreground_services: bool,
    pub(crate) has_short_foreground_service_before_procstate_timeout: bool,
    pub(crate) foreground_service_types: u32,
    pub(crate) has_while_in_use_foreground_service: bool,
    pub(crate) while_in_use_foreground_service_types: u32,
    pub(crate) treat_like_activity: bool,
    pub(crate) has_above_client: bool,
    pub(crate) connection_group: i32,
    pub(crate) connection_importance: i32,
    pub(crate) bindings: Vec<ServiceBindingOomFact>,
}

pub(crate) struct ServiceOomRecordFacts {
    pub(crate) values: ServiceOomFacts,
}

impl ActiveServicesState {
    pub(crate) fn all_short_foreground_services_procstate_timed_out(&self,
        process: &ProcessServiceReference, now: u64) -> Result<bool, CallbackFailure> {
        if !process.oom_has_foreground_services() || process.oom_has_non_short_foreground_services() {
            return Ok(false);
        }
        for index in (0..process.running_service_count_for_oom()).rev() {
            let record = process.running_service_at(index);
            let service = record.fields();
            if !is_short_foreground_service(&service) { continue; }
            if let Some(info) = service.short_fgs_info {
                if info.proc_state_demote_uptime_millis as i64 >= now as i64 { return Ok(false); }
            }
        }
        Ok(true)
    }

    // Targeted OOM visits the original mServices membership. The existing full-graph
    // snapshot reader below remains separate; it cannot resolve these client objects.
    pub(crate) fn oom_facts_for_record(&self, process: &ProcessServiceReference,
        now: u64) -> Result<ServiceOomRecordFacts, CallbackFailure> {
        let members = process.oom_service_fields();
        let mut facts = ServiceOomFacts {
            treat_like_activity: members.treat_like_activity,
            has_above_client: members.has_above_client,
            connection_group: members.connection_group,
            connection_importance: members.connection_importance,
            ..ServiceOomFacts::default()
        };
        facts.executing = process.executing_service_count() != 0;
        facts.execute_foreground = process.should_execute_services_foreground();
        let mut has_type_none = false;
        let mut has_current_short = false;
        for index in (0..process.running_service_count_for_oom()).rev() {
            let record = process.running_service_at(index);
            let service = record.fields();
            // During persistent process recovery, PSR membership outlives sr.app.
            facts.running_service_count += 1;
            if service.oom.start_requested() {
                facts.has_started_services = true;
                facts.most_recent_service_activity_uptime_millis = facts
                    .most_recent_service_activity_uptime_millis.max(service.oom.last_activity());
            }
            // updateServiceForegroundLocked includes a required FGS before its
            // startForeground acknowledgement. Capability grants below still
            // require the actual isForeground state, as in OomAdjuster's loop.
            if service.oom.is_foreground() || service.foreground_required {
                facts.has_foreground_services = true;
                facts.foreground_service_types |= service.oom.foreground_service_type();
                has_type_none |= service.oom.foreground_service_type() == FOREGROUND_SERVICE_TYPE_NONE;
            }
            if service.oom.is_foreground() && service.oom.allow_while_in_use_permission_in_fgs() {
                facts.has_while_in_use_foreground_service = true;
                facts.while_in_use_foreground_service_types |= service.oom.foreground_service_type();
            }
            if is_short_foreground_service(&service) {
                has_current_short |= service.short_fgs_info.map_or(false, |info|
                    info.proc_state_demote_uptime_millis >= now);
            }
            for id in service.oom.connections.ids().into_iter().rev() {
                let connection = self.connections.get(&id).ok_or_else(|| CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other,
                        "ServiceRecord connection lost its ActiveServices root")))?;
                let attributed_client = connection.attributed_client_record.as_ref()
                    .map(|record| record.key().clone());
                facts.bindings.push(ServiceBindingOomFact {
                    client: connection.client_record.key().clone(),
                    attributed_client,
                    flags: connection.flags,
                    service_last_activity_uptime_millis: service.oom.last_activity(),
                });
            }
        }
        facts.has_non_short_foreground_services = facts.has_foreground_services
            && (has_type_none || facts.foreground_service_types != FOREGROUND_SERVICE_TYPE_SHORT_SERVICE);
        facts.has_short_foreground_service_before_procstate_timeout = facts.has_foreground_services
            && !facts.has_non_short_foreground_services && has_current_short;
        Ok(ServiceOomRecordFacts { values: facts })
    }

    // Original updateServiceConnectionActivitiesLocked: forward client connection visits,
    // nullable/self server skips, and deduplication by the actual ProcessRecord allocation.
    pub(crate) fn update_service_connection_activities_locked(&self,
        client: &ProcessServiceReference) {
        let mut updated = Vec::<ProcessServiceReference>::new();
        for connection in client.service_connections() {
            let server = connection.service_record.running_record();
            let Some(server) = server else { continue; };
            if server.same_record(client) || updated.iter().any(|record| record.same_record(&server)) {
                continue;
            }
            updated.push(server.clone());
            self.update_service_client_activities_locked(&server, None);
        }
    }

    // The original pure field traversal/setter. Only its actual caller decides whether
    // a changed value causes an LRU update; the WPC-listener caller passes updateLru=false.
    fn update_service_client_activities_locked(&self, server: &ProcessServiceReference,
        modified_client: Option<&ProcessServiceReference>) -> Option<bool> {
        if modified_client.map_or(false, |client| !client.has_activities_for_services()) {
            return None;
        }
        let mut any = false;
        for index in (0..server.running_service_count_for_oom()).rev() {
            let record = server.running_service_at(index);
            let service = record.fields();
            for connection in service.oom.connections.ids().into_iter().rev() {
                let client = &self.connections.get(&connection)
                    .expect("ServiceRecord retained a removed ConnectionRecord").client_record;
                if client.same_record(server) { continue; }
                if client.has_activities_for_services() { any = true; break; }
            }
            if any { break; }
        }
        if any == server.has_client_activities() { return None; }
        server.set_has_client_activities(any);
        Some(any)
    }

    // Actual WPC listener path uses the original PSR list, preserving its reverse order and
    // duplicate visits. LruSeq in the same server record, not a deduplicating key set, skips repeats.
    pub(crate) fn lru_dependencies_for_client_record(&self, client: &ProcessServiceReference)
        -> Vec<ProcessServiceReference> {
        client.service_connections().into_iter().rev().filter_map(|connection| {
            if connection.service_dead() || connection.flags & BIND_REDUCTION_FLAGS != 0 {
                return None;
            }
            connection.service_record.running_record()
        }).collect()
    }

    // Read the selected original connection at each LRU traversal point, rather than
    // deduplicating by a process-name routing key or retaining a stale whole-graph snapshot.
    pub(crate) fn lru_dependency_for_connection(&self, connection: &ConnectionRecord)
        -> Option<(ProcessServiceReference, String)> {
        if connection.service_dead() || connection.flags & BIND_REDUCTION_FLAGS != 0 {
            return None;
        }
        let service = connection.service_record.fields();
        let process = connection.service_record.running_record()?;
        Some((process, format!("ConnectionRecord{{{} {}}}", connection.id().0,
            service.name.flatten_to_short_string())))
    }

    // Original collectReachableProcessesLocked reads every outbound ConnectionRecord,
    // unlike LRU's reduction/dead filters. Return its same server and flags at this visit.
    pub(crate) fn reachable_dependency_for_connection(&self, connection: &ConnectionRecord)
        -> Result<Option<(ProcessServiceReference, u64)>, CallbackFailure> {
        if connection.flags & u64::from(SERVICE_FLAG_ISOLATED_PROCESS) != 0 {
            // The original branch reads isolationHostProc, not ServiceRecord.app.
            // Its distinct start-before-attach producer is still unpaired here.
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "ServiceRecord.isolationHostProc reachable projection is not paired")));
        }
        Ok(connection.service_record.running_record().map(|record| (record, connection.flags)))
    }

    pub(crate) fn is_treated_like_activity(&self, process: &ProcessKey) -> bool {
        self.treated_like_activity_processes.contains(process)
            || self
                .services
                .values()
                .filter(|service| {
                    service.running_process.as_ref() == Some(process) && !service.destroying
                })
                .flat_map(|service| service.oom.connections.ids().into_iter())
                .filter_map(|connection| self.connections.get(&connection))
                .any(|connection| connection.flags & BIND_TREAT_LIKE_ACTIVITY != 0)
    }

    pub(crate) fn oom_facts_for_process(
        &self,
        process: &ProcessKey,
        now_uptime_millis: u64,
    ) -> ServiceOomFacts {
        let mut facts = ServiceOomFacts {
            treat_like_activity: self.is_treated_like_activity(process),
            has_above_client: self.connections.values().any(|connection| {
                connection.client == *process
                    && !connection.service_dead()
                    && connection.flags & BIND_ABOVE_CLIENT != 0
            }),
            ..ServiceOomFacts::default()
        };
        if let Some(connection_group) = self.connection_groups_by_process.get(process) {
            facts.connection_group = connection_group.group;
            facts.connection_importance = connection_group.importance;
        }
        if let Some(executing) = self.executing_services_by_process.get(process) {
            facts.executing = executing.process.executing_service_count() != 0;
            facts.execute_foreground = executing.process.should_execute_services_foreground();
        }

        let mut has_type_none = false;
        let mut has_current_short = false;
        for service in self.services.values().filter(|service| {
            service.running_process.as_ref() == Some(process) && !service.destroying
        }) {
            facts.running_service_count += 1;
            if service.oom.start_requested() {
                facts.has_started_services = true;
                facts.most_recent_service_activity_uptime_millis = facts
                    .most_recent_service_activity_uptime_millis
                    .max(service.oom.last_activity());
            }
            if service.oom.is_foreground() || service.foreground_required {
                facts.has_foreground_services = true;
                facts.foreground_service_types |= service.oom.foreground_service_type();
                has_type_none |= service.oom.foreground_service_type() == FOREGROUND_SERVICE_TYPE_NONE;
            }
            if service.oom.is_foreground() && service.oom.allow_while_in_use_permission_in_fgs() {
                facts.has_while_in_use_foreground_service = true;
                facts.while_in_use_foreground_service_types |= service.oom.foreground_service_type();
            }
            if is_short_foreground_service(&service) {
                has_current_short |= service.short_fgs_info.map_or(false, |info| {
                    info.proc_state_demote_uptime_millis >= now_uptime_millis
                });
            }
            for connection_id in service.oom.connections.ids() {
                let Some(connection) = self.connections.get(&connection_id) else {
                    continue;
                };
                facts.bindings.push(ServiceBindingOomFact {
                    client: connection.client.clone(),
                    attributed_client: connection.attributed_client_record.as_ref()
                        .map(|record| record.key().clone()),
                    flags: connection.flags,
                    service_last_activity_uptime_millis: service.oom.last_activity(),
                });
                facts.treat_like_activity |= connection.flags & BIND_TREAT_LIKE_ACTIVITY != 0;
            }
        }
        facts.has_non_short_foreground_services = facts.has_foreground_services
            && (has_type_none
                || facts.foreground_service_types != FOREGROUND_SERVICE_TYPE_SHORT_SERVICE);
        facts.has_short_foreground_service_before_procstate_timeout = facts.has_foreground_services
            && !facts.has_non_short_foreground_services
            && has_current_short;
        facts
    }
}

#[derive(Clone, Copy)]
pub struct ActiveServicesConfig {
    pub restart_duration_millis: u64,
    pub reset_run_duration_millis: u64,
    pub restart_duration_factor: u32,
    pub min_restart_time_between_millis: u64,
    /// API-34 `ActivityManagerConstants.MIN_CRASH_INTERVAL`.
    pub minimum_crash_interval_millis: u64,
    /// API-34 `ActivityManagerConstants.BOUND_SERVICE_MAX_CRASH_RETRY`.
    pub bound_service_max_crash_retry: u32,
    /// API-34 `ActivityManagerConstants.BOUND_SERVICE_CRASH_RESTART_DURATION`.
    pub bound_service_crash_restart_duration_millis: u64,
    pub service_timeout_millis: u64,
    pub service_background_timeout_millis: u64,
    pub service_start_foreground_timeout_millis: u64,
    pub service_start_foreground_anr_delay_millis: u64,
    pub short_fgs_timeout_millis: u64,
    pub short_fgs_proc_state_extra_wait_millis: u64,
    pub short_fgs_anr_extra_wait_millis: u64,
    pub max_service_connections_per_process: usize,
    pub background_fgs_start_restriction_enabled: bool,
    pub fgs_start_restriction_enabled: bool,
    pub fgs_start_restriction_check_caller_target_sdk: bool,
}

impl Default for ActiveServicesConfig {
    fn default() -> Self {
        Self {
            restart_duration_millis: 1_000,
            reset_run_duration_millis: 60_000,
            restart_duration_factor: 4,
            min_restart_time_between_millis: 10_000,
            minimum_crash_interval_millis: 2 * 60 * 1_000,
            bound_service_max_crash_retry: 16,
            bound_service_crash_restart_duration_millis: 30 * 60 * 1_000,
            service_timeout_millis: DEFAULT_SERVICE_TIMEOUT_MILLIS,
            service_background_timeout_millis: DEFAULT_SERVICE_BACKGROUND_TIMEOUT_MILLIS,
            service_start_foreground_timeout_millis:
                DEFAULT_SERVICE_START_FOREGROUND_TIMEOUT_MILLIS,
            service_start_foreground_anr_delay_millis:
                DEFAULT_SERVICE_START_FOREGROUND_ANR_DELAY_MILLIS,
            short_fgs_timeout_millis: DEFAULT_SHORT_FGS_TIMEOUT_MILLIS,
            short_fgs_proc_state_extra_wait_millis: DEFAULT_SHORT_FGS_PROC_STATE_EXTRA_WAIT_MILLIS,
            short_fgs_anr_extra_wait_millis: DEFAULT_SHORT_FGS_ANR_EXTRA_WAIT_MILLIS,
            max_service_connections_per_process: DEFAULT_MAX_SERVICE_CONNECTIONS_PER_PROCESS,
            background_fgs_start_restriction_enabled: true,
            fgs_start_restriction_enabled: true,
            fgs_start_restriction_check_caller_target_sdk: true,
        }
    }
}

#[derive(Clone)]
enum ServiceEffect {
    // Release a removed ServiceRecord.app member only after the AMS Rust data borrow ends.
    // This uses the existing synchronous effect interval, not another Handler or thread.
    // Original removed ConnectionRecord, including its callback/client leases. The
    // complete allocation remains a real root until the enclosing effect interval.
    ReleaseConnectionRecord(Arc<ConnectionRecord>),
    BumpExecuting { record: Arc<ServiceRecordOomReference>, foreground: bool, reason: i32 },
    Create {
        record: Arc<ServiceRecordOomReference>,
        app: ProcessServiceReference,
        process_snapshot: Box<ProcessSnapshot>,
        application_thread: SpIBinder,
        service: ServiceToken,
        info: ResolvedService,
        execute_foreground: bool,
        new_service: bool,
    },
    StartArgs {
        record: Arc<ServiceRecordOomReference>,
        args: Vec<ServiceStartArgs>,
    },
    Bind {
        record: Arc<ServiceRecordOomReference>,
        binding: Arc<IntentBindRecord>,
        rebind: bool,
        execute_foreground: bool,
    },
    Timeout {
        record: Arc<ServiceRecordOomReference>,
        start_id: i32,
    },
    Connected {
        connection: Arc<ConnectionRecord>,
        live_failure_log: Option<(Arc<ServiceConnectionList>, usize)>,
        component: ComponentName,
        endpoint: Option<ServiceEndpoint>,
        dead: bool,
    },
    CancelRestart {
        token: CallbackToken,
    },
    ScheduleTimeout {
        event: ServiceTimeoutEvent,
        delay_millis: u64,
        token: ObjectToken,
    },
    CancelTimeout {
        token: ObjectToken,
    },
    ScheduleForegroundEvent {
        event: ForegroundServiceEvent,
        delay_millis: u64,
        token: Option<ObjectToken>,
    },
    CancelForegroundTimeout {
        token: ObjectToken,
    },
    LogForegroundServiceApiEvent {
        event: ForegroundServiceApiEvent,
    },
    UpdateNumForegroundServices,
    PostForegroundNotification {
        notification: ForegroundServiceNotification,
        record: Arc<ServiceRecordOomReference>,
        instance_name: ComponentName,
        process: Option<Box<ProcessSnapshot>>,
    },
    CancelForegroundNotification {
        component: ComponentName,
        package_name: String,
        uid: u32,
        user_id: u32,
        notification_id: i32,
    },
    DetachForegroundNotification {
        component: ComponentName,
        package_name: String,
        uid: u32,
        user_id: u32,
        notification_id: i32,
    },
    CrashForegroundServiceDidNotStart {
        process: ProcessKey,
        component: ComponentName,
    },
    UpdateLru {
        record: ProcessServiceReference,
        client: Option<ProcessServiceReference>,
        activity_change: bool,
    },
    UpdateOomAdj {
        process: ProcessKey,
    },
    DoneExecuting {
        record: Arc<ServiceRecordOomReference>,
        in_destroying: bool,
        finishing: bool,
        enqueue_oom_adj: bool,
        reason: i32,
    },
    StartForegroundAppOp {
        component: ComponentName,
        package_name: String,
        uid: u32,
    },
    FinishForegroundAppOp {
        component: ComponentName,
        package_name: String,
        uid: u32,
    },
}

#[derive(Clone)]
struct RestartEvent {
    service: ServiceId,
    record: Arc<ServiceRecordOomReference>,
    scheduling_uptime_millis: u64,
    reason: &'static str,
}

#[derive(Clone, Copy)]
struct ServiceRestartPreparation {
    can_stop_if_killed: bool,
    minimum_duration_millis: u64,
    reset_duration_millis: u64,
}

impl ServiceRestartPreparation {
    fn empty(config: &ActiveServicesConfig) -> Self {
        Self {
            can_stop_if_killed: false,
            minimum_duration_millis: config.restart_duration_millis,
            reset_duration_millis: config.reset_run_duration_millis,
        }
    }
}

#[derive(Clone)]
struct ServiceTimeoutEvent {
    process: ProcessKey,
    app: ProcessServiceReference,
    generation: u64,
    // This is the executing-services record identity, not merely the Handler cancellation
    // token.  Java places the exact ProcessRecord in SERVICE_TIMEOUT_MSG; retaining the
    // token makes a stale dispatched message fail closed if that ProcessKey has since acquired
    // a replacement executing-services record.
    timeout_token: ObjectToken,
}

#[derive(Clone)]
enum ForegroundServiceEvent {
    TransitionTimeout {
        service: ServiceId,
        record: Arc<ServiceRecordOomReference>,
        generation: u64,
    },
    TimeoutAnr {
        process: ProcessAnrReference,
        component: ComponentName,
    },
    ShortTimeout {
        service: ServiceId,
        record: Arc<ServiceRecordOomReference>,
        generation: u64,
    },
    ShortProcStateTimeout {
        record: Arc<ServiceRecordOomReference>,
        generation: u64,
    },
    ShortAnrTimeout {
        record: Arc<ServiceRecordOomReference>,
        generation: u64,
    },
    CrashDidNotStart {
        process: ProcessKey,
        pid: i32,
        start_seq: u64,
        component: ComponentName,
    },
    PostNotification {
        notification: ForegroundServiceNotification,
        record: Arc<ServiceRecordOomReference>,
        instance_name: ComponentName,
        process: Option<Box<ProcessSnapshot>>,
    },
    CancelNotification {
        component: ComponentName,
        package_name: String,
        uid: u32,
        user_id: u32,
        notification_id: i32,
    },
    DetachNotification {
        component: ComponentName,
        package_name: String,
        uid: u32,
        user_id: u32,
        notification_id: i32,
    },
}

struct RestartDispatcher {
    inner: Weak<ActiveServicesInner>,
}

struct RestartMessageDispatcher {
    owner: Arc<ActiveServicesInner>,
    _restarter: Arc<ServiceRecordOomReference>,
}

// The attachApplication Runnable is posted on the original AMS Handler after
// all immediate restarters. Its outer source keeps the same ActiveServices alive
// through dispatch and Message recycle, without a second Handler or registry.
struct RestartRescheduleDispatcher {
    owner: Arc<ActiveServicesInner>,
}
impl TypedEventDispatcher<()> for RestartRescheduleDispatcher {
    fn dispatch(&self, _: ()) { unreachable!("fallible restart rescheduling") }
    fn try_dispatch(&self, _: ()) -> Result<(), CallbackFailure> {
        // Original Runnable reads uptime before entering synchronized(mAm).
        let now = uptime_millis() as i64;
        let _ams = self.owner.state.lock_owner();
        let policy = lock_unpoisoned(&self.owner.restart_policy).clone()
            .expect("ActiveServices restart policy is attached before process attach");
        let (enabled, delays, memory_factor) = policy()?;
        let extra = if enabled { delays[memory_factor as usize] } else { 0 };
        self.owner.reschedule_service_restart_if_possible_locked(extra,
            self.owner.config.min_restart_time_between_millis as i64, "other", now);
        Ok(())
    }
}
impl TypedEventDispatcher<RestartEvent> for RestartMessageDispatcher {
    fn dispatch(&self, _: RestartEvent) { unreachable!("fallible ServiceRestarter") }
    fn try_dispatch(&self, event: RestartEvent) -> Result<(), CallbackFailure> {
        self.owner.handle_restart(event)
    }
}

impl TypedEventDispatcher<RestartEvent> for RestartDispatcher {
    fn dispatch(&self, _: RestartEvent) { unreachable!("fallible ServiceRestarter") }
    fn try_dispatch(&self, event: RestartEvent) -> Result<(), CallbackFailure> {
        if let Some(inner) = self.inner.upgrade() {
            inner.handle_restart(event)?;
        }
        Ok(())
    }
}

struct ServiceTimeoutDispatcher {
    inner: Weak<ActiveServicesInner>,
}

// Message.obj and its original AMS Handler owner remain rooted through Message recycle,
// including the Looper observer/identity tail after the event has been consumed. The SDK
// Pending.dispatcher is retired at that boundary, not when try_dispatch returns.
struct ServiceTimeoutMessageDispatcher {
    owner: Arc<ActiveServicesInner>,
    _object: ProcessServiceReference,
}

impl TypedEventDispatcher<ServiceTimeoutEvent> for ServiceTimeoutMessageDispatcher {
    fn dispatch(&self, _: ServiceTimeoutEvent) { unreachable!("fallible service timeout dispatch") }
    fn try_dispatch(&self, event: ServiceTimeoutEvent) -> Result<(), CallbackFailure> {
        self.owner.handle_service_timeout(event)
    }
}

struct ForegroundServiceDispatcher {
    inner: Weak<ActiveServicesInner>,
}

impl TypedEventDispatcher<ServiceTimeoutEvent> for ServiceTimeoutDispatcher {
    fn dispatch(&self, _: ServiceTimeoutEvent) { unreachable!("fallible service timeout dispatch") }
    fn try_dispatch(&self, event: ServiceTimeoutEvent)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if let Some(inner) = self.inner.upgrade() {
            inner.handle_service_timeout(event)?;
        }
        Ok(())
    }
}

impl TypedEventDispatcher<ForegroundServiceEvent> for ForegroundServiceDispatcher {
    fn dispatch(&self, _: ForegroundServiceEvent) { unreachable!("fallible foreground-service dispatch") }
    fn try_dispatch(&self, event: ForegroundServiceEvent)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if let Some(inner) = self.inner.upgrade() {
            inner.handle_foreground_service_event(event)?;
        }
        Ok(())
    }
}

// Original ActiveServices.SystemExemptedFgsTypePermission. Reason selection remains with
// AppRestrictionController; only this consumer's accepted reason set belongs to ActiveServices.
struct SystemExemptedFgsTypePermission {
    restrictions: Arc<dyn AppRestrictionControllerExemptions>,
    installers: Arc<dyn ServiceKnownInstallerSource>,
}

impl native_framework::native_fgs_type_policy_client::CustomPermission for SystemExemptedFgsTypePermission {
    fn check(&self, caller: &native_framework::native_fgs_type_policy_client::Caller<'_>) -> Result<bool, String> {
        const DENIED: i32 = -1;
        let mut reason = self.restrictions.potential_system_exemption_reason(caller.uid)?;
        if reason == DENIED {
            reason = self.restrictions.potential_system_exemption_reason_for_package(
                caller.uid, caller.package)?;
            if reason == DENIED {
                reason = self.restrictions.potential_user_allowed_exemption_reason(
                    caller.uid, caller.package)?;
            }
        }
        // A non-DENIED reason rejected by this FGS type must NOT fall through to installer.
        // Query the live PMS authority only after all three original queries returned DENIED.
        if reason == DENIED && self.installers.system_user_installer_package_names()?
            .iter().any(|package| package == caller.package) {
            reason = 326; // REASON_PACKAGE_INSTALLER
        }
        Ok(matches!(reason,
            10 | 11 | // PROC_STATE_PERSISTENT / PERSISTENT_UI
            51 | 55 | 56 | // SYSTEM_UID / DEVICE_OWNER / PROFILE_OWNER
            63 | 65 | 300 | // DEVICE_DEMO_MODE / ALLOWLISTED_PACKAGE / SYSTEM_ALLOW_LISTED
            319 | 320 | 321 | // ROLE_EMERGENCY / SYSTEM_MODULE / CARRIER_PRIVILEGED_APP
            322 | 323 | 324 | // DPO_PROTECTED_APP / DISALLOW_APPS_CONTROL / ACTIVE_DEVICE_ADMIN
            326 | 327 // PACKAGE_INSTALLER / SYSTEM_EXEMPT_APP_OP
        ))
    }
}

// Original ActiveServices.MediaProjectionFgsTypeCustomPermission. Construction does not query
// permission, AppOps, or a projection service; the eventual check reads the live AMS token map.
struct MediaProjectionFgsTypeCustomPermission {
    tokens: Arc<super::media_projection::ActivityManagerMediaProjectionTokens>,
}

impl native_framework::native_fgs_type_policy_client::CustomPermission for MediaProjectionFgsTypeCustomPermission {
    fn check(&self, caller: &native_framework::native_fgs_type_policy_client::Caller<'_>) -> Result<bool, String> {
        Ok(self.tokens.is_allowed_media_projection_no_op_check(caller.uid))
    }
}

pub(crate) struct ActiveServicesInner {
    self_reference: Weak<ActiveServicesInner>,
    state: SharedActivityManagerState,
    process_list: ProcessListAuthority,
    // Original AMS-owned BatteryStatsService, shared with ProcessList/AppProfiler.
    #[cfg(target_os = "android")]
    battery_stats: Mutex<Option<Arc<crate::native_battery_stats_device_idle::NativeBatteryStatsDeviceIdleOwner>>>,
    package: Arc<dyn ServicePackageSource>,
    permission: Arc<dyn ServicePermissionSource>,
    compat: Arc<dyn ServiceCompatSource>,
    uid_state: Arc<dyn ServiceUidStateSource>,
    appops: Arc<dyn ServiceAppOpsSource>,
    users: Arc<dyn ServiceUserSource>,
    constants: Mutex<Option<Arc<dyn ServiceKeepWarmConstants>>>,
    boot_phase: Mutex<Option<super::boot_phase::ActivityManagerBootPhase>>,
    associations: Arc<dyn ServiceAssociationSource>,
    application_threads: Arc<dyn ApplicationThreadTransport>,
    connections: Arc<dyn ServiceConnectionTransport>,
    anr: Arc<dyn ServiceAnrSource>,
    oom_adjuster: Arc<dyn ServiceOomAdjusterSource>,
    late_sources: Option<Arc<ActiveServicesLateSources>>,
    foreground_notifications: Mutex<Option<Arc<dyn ForegroundServiceNotificationSource>>>,
    foreground_api_events: Mutex<Option<Arc<dyn ForegroundServiceApiEventSink>>>,
    background_restrictions: Mutex<Option<Arc<dyn ServiceBackgroundRestrictionSource>>>,
    fgs_type_context: Mutex<Option<Arc<dyn native_framework::native_fgs_type_policy_client::Context>>>,
    system_context: Mutex<Option<Arc<dyn ActiveServicesSystemContext>>>,
    restriction_exemptions: Mutex<Option<Arc<dyn AppRestrictionControllerExemptions>>>,
    app_state_tracker: Mutex<Option<Arc<AppStateTracker>>>,
    app_widget_manager_internal: Mutex<Option<Arc<dyn std::any::Any + Send + Sync>>>,
    known_installers: Mutex<Option<Arc<dyn ServiceKnownInstallerSource>>>,
    media_projection_tokens: Mutex<Option<Arc<super::media_projection::ActivityManagerMediaProjectionTokens>>>,
    // Original ActiveServices.mAllowListWhileInUsePermissionInFgs. Kept separate from the
    // shared Framework FGS policy; no other owner may populate its package decisions.
    allow_list_while_in_use_permission_in_fgs: Mutex<BTreeSet<String>>,
    device_idle_allowlist: Mutex<Option<Arc<dyn ServiceDeviceIdleAllowlistSource>>>,
    permission_review_state: Mutex<Option<Arc<dyn ServicePermissionReviewStateSource>>>,
    permission_review_launcher: Mutex<Option<Arc<dyn ServicePermissionReviewLauncher>>>,
    restart_events: Mutex<Option<TypedHandler<RestartEvent>>>,
    restart_policy: Mutex<Option<Arc<ServiceRestartPolicySource>>>,
    shutting_down: Mutex<Option<Arc<ServiceShutdownSource>>>,
    usage_reporter: Mutex<Option<Arc<ServiceUsageReportSource>>>,
    timeout_events: Mutex<Option<TypedHandler<ServiceTimeoutEvent>>>,
    foreground_events: Mutex<Option<TypedHandler<ForegroundServiceEvent>>>,
    main_handler: Handler,
    screen_on: AtomicBool,
    config: ActiveServicesConfig,
    diagnostics: Mutex<Vec<ActiveServicesDiagnostic>>,
}

struct ActiveServicesProcessLifecycleHooks {
    inner: Weak<ActiveServicesInner>,
}

fn app_state_tracker() -> Option<Arc<AppStateTracker>> {
    #[cfg(native_services_image)]
    { AppStateTracker::get() }
    #[cfg(not(native_services_image))]
    { AppStateTracker::get().map(Arc::new) }
}

struct BackgroundRestrictedListener {
    inner: Weak<ActiveServicesInner>,
}

impl BackgroundRestrictedAppListener for BackgroundRestrictedListener {
    fn update_background_restricted_for_uid_package(&self, uid: i32, package: Option<&str>,
        restricted: bool) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let result = (|| {
            let owner = self.inner.upgrade()
                .ok_or_else(|| "ActiveServices listener outlived its AMS owner".to_owned())?;
            let _ams = owner.state.lock_owner();
            owner.process_list.update_background_restricted_for_uid_package_locked(
                uid, package, restricted)?;
            // This continuation is not activated by registration (no replay). Do not turn its
            // absent FGS demotion implementation into a successful callback or permission denial.
            Err("ActiveServices background-restricted FGS demotion path unfinished".to_owned())
        })();
        result.map_err(|error| native_framework::native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, error)))
    }
}

#[derive(Clone)]
pub struct ActiveServicesAuthority {
    inner: Arc<ActiveServicesInner>,
}

/// Non-owning callback handle for the same ActiveServices instance. DeviceConfig and
/// AppProfiler handlers must not create a strong AMS/Constants/AppProfiler reference cycle.
#[derive(Clone)]
pub struct WeakActiveServicesAuthority(Weak<ActiveServicesInner>);

/// Live AMS Constants and AppProfiler projection evaluated at each restart decision.
pub type ServiceRestartPolicySource = dyn Fn() -> Result<(bool, [i64; 4], i32), CallbackFailure>
    + Send + Sync;
pub type ServiceShutdownSource = dyn Fn() -> Result<bool, CallbackFailure> + Send + Sync;
pub type ServiceUsageReportSource = dyn Fn(&str, u32) -> Result<(), CallbackFailure> + Send + Sync;

// The original method's finally ends the trace even when tag checking skipped begin.
struct ServiceOperationTrace;
impl ServiceOperationTrace {
    fn begin(operation: &str, record: &Arc<ServiceRecordOomReference>) -> Self {
        const TAG: u64 = 1 << 6;
        if native_framework::native_trace_client::is_tag_enabled(TAG) {
            native_framework::native_trace_client::trace_begin(TAG,
                Some(&format!("{operation}: {}", record.instance_name.flatten_to_short_string())));
        }
        Self
    }
}
impl Drop for ServiceOperationTrace {
    fn drop(&mut self) { native_framework::native_trace_client::trace_end(1 << 6); }
}

impl WeakActiveServicesAuthority {
    /// Enters the original AMS monitor, preserving a dead-owner failure rather than a no-op.
    pub fn with_owner_monitor<T>(&self,
        action: impl FnOnce(&ActiveServicesAuthority) -> T) -> Result<T, String> {
        let inner = self.0.upgrade()
            .ok_or_else(|| "ActiveServices released before queued memory callback".to_owned())?;
        let _ams = inner.state.lock_owner();
        Ok(action(&ActiveServicesAuthority { inner: Arc::clone(&inner) }))
    }
}

impl ActiveServicesAuthority {
    /// Original scheduleServiceTimeoutLocked after an ANR WAIT. Membership and
    /// the thread come from the held SAME ProcessRecord, without a ProcessMap gate.
    pub fn schedule_anr_service_timeout(&self, process: &super::process::ProcessAnrReference)
        -> Result<(),CallbackFailure> {
        let app = process.service_reference();
        if app.executing_service_count() == 0 || !process.has_thread() { return Ok(()); }
        self.inner.schedule_execution_timeout(&app).map_err(ActiveServicesError::into_callback_failure)
    }
    /// Bind the already-constructed AMS BatteryStatsService before any Service creation.
    /// This is one cold-construction reference, not a lookup or a second statistics owner.
    #[cfg(target_os = "android")]
    pub fn attach_battery_stats(&self,
        owner: Arc<crate::native_battery_stats_device_idle::NativeBatteryStatsDeviceIdleOwner>)
        -> Result<(), String> {
        let mut current = lock_unpoisoned(&self.inner.battery_stats);
        if current.is_some() {
            return Err("ActiveServices BatteryStatsService is already attached".to_owned());
        }
        *current = Some(owner);
        Ok(())
    }

    /// Original AMS LocalService callback. The caller supplies this same AMS mProcLock;
    /// the AMS monitor is entered first and both logical locks span the whole copied walk.
    pub fn disconnect_activity_from_services(&self, holder: &dyn
        native_framework::native_activity_manager_internal_client::ActivityServiceConnectionsHolder,
        process_lock: &parking_lot::ReentrantMutex<()>) -> Result<(), CallbackFailure> {
        let _ams = self.inner.state.lock_owner();
        let _proc = process_lock.lock();
        holder.for_each_connection(&mut |value| {
            let allocation = value.clone().downcast::<ConnectionRecordAllocation>()
                .map_err(|_| native_throwable_sdk::class_cast_message(None))?;
            let connection = allocation.retain_source();
            let result = (|| {
                let effects = self.inner.remove_connection(connection.clone(), false,
                    Some(holder.holder_identity()), false)?;
                self.inner.execute_effects(effects)?;
                // enqueueOomAdj=false does not suppress the immediate OOM update in
                // bumpServiceExecutingLocked. Keep those pre-transaction effects;
                // only removeConnection's final enqueue is controlled by its argument.
                Ok(())
            })();
            result.map_err(ActiveServicesError::into_callback_failure)
        })
    }
    /// Original `ActiveServices.hasForegroundServiceNotificationLocked`, called with the AMS
    /// monitor held by its LocalService. The indexed ServiceMap and instance order are the
    /// same records written by startForeground/stopForeground; no NMS list is consulted.
    pub fn has_foreground_service_notification(
        &self, package: &str, user_id: i32, channel_id: Option<&str>,
    ) -> Result<bool, CallbackFailure> {
        let _ams = self.inner.state.lock_owner();
        let global = self.inner.state.lock();
        let Some(map) = u32::try_from(user_id).ok()
            .and_then(|user| global.services.service_maps.get(&user)) else {
            return Ok(false);
        };
        for service_id in &map.by_instance_order {
            let service = global.services.services.get(service_id)
                .expect("ServiceMap contains a removed ServiceRecord");
            if service.info.package_name != package || !service.oom.is_foreground() { continue; }
            let notification = service.foreground_notification.as_ref().ok_or_else(|| {
                CallbackFailure::new(binder::Status::new_exception_str(
                    binder::ExceptionCode::NULL_POINTER,
                    Some("ServiceRecord.foregroundNoti"),
                ))
            })?;
            if notification.channel_id().as_deref() == channel_id {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// ActivityManagerService.LocalService.applyForegroundServiceNotification reaches this
    /// exact ServiceMap in ArrayMap.valueAt order under the caller's AMS monitor.
    /// The matching branch remains an explicit dependency until its deferral state/handler and
    /// live ActivityManagerConstants fields are paired; never report NOT for a matched FGS.
    pub fn apply_foreground_service_notification(
        &self, notification: &native_framework::native_activity_manager_internal_client::NotificationLease,
        tag: Option<&str>, id: i32, package: &str, user_id: i32,
    ) -> Result<native_framework::native_activity_manager_internal_client::ServiceNotificationPolicy, String> {
        use native_framework::native_activity_manager_internal_client::ServiceNotificationPolicy as Policy;
        if tag.is_some() { return Ok(Policy::NotForegroundService); }
        let global = self.inner.state.lock();
        let Some(map) = u32::try_from(user_id).ok()
            .and_then(|user| global.services.service_maps.get(&user)) else {
            return Ok(Policy::NotForegroundService);
        };
        for service_id in &map.by_instance_order {
            let Some(service) = global.services.services.get(service_id) else { continue; };
            if !service.oom.is_foreground() || id != service.foreground_id
                || package != service.info.package_name { continue; }
            // The original next operation mutates this same Notification and assigns it to
            // ServiceRecord.foregroundNoti before evaluating shouldShow/timer. Do not make a
            // partial mutation while that mandatory policy state is still absent.
            let _ = notification;
            return Err("ActiveServices FGS notification deferral policy/ServiceRecord state is unfinished".into());
        }
        Ok(Policy::NotForegroundService)
    }
    /// Retains only a Weak reference for original Handler/DeviceConfig callbacks.
    pub fn downgrade(&self) -> WeakActiveServicesAuthority {
        WeakActiveServicesAuthority(Arc::downgrade(&self.inner))
    }

    /// Attaches live Constants/AppProfiler reads before the first restart. Neither value is
    /// cached in ActiveServices; the original AMS owner remains their sole authority.
    pub fn attach_service_restart_policy(&self,
        source: Arc<ServiceRestartPolicySource>)
        -> Result<(), String> {
        let _ams = self.inner.state.lock_owner();
        if !self.inner.state.lock().services.services.is_empty() {
            return Err("ActiveServices restart policy attached after ServiceRecord creation".into());
        }
        let mut slot = lock_unpoisoned(&self.inner.restart_policy);
        if slot.is_some() { return Err("ActiveServices restart policy already attached".into()); }
        *slot = Some(source);
        Ok(())
    }

    pub fn attach_shutting_down_source(&self, source: Arc<ServiceShutdownSource>) -> Result<(), String> {
        let _ams = self.inner.state.lock_owner();
        if !self.inner.state.lock().services.services.is_empty() {
            return Err("AMS mAtmInternal attached after ServiceRecord creation".into());
        }
        let mut slot = lock_unpoisoned(&self.inner.shutting_down);
        if slot.is_some() { return Err("ActiveServices mAtmInternal already attached".into()); }
        *slot = Some(source);
        Ok(())
    }

    /// Reads the existing AMS volatile UsageStats receiver at this original service call;
    /// neither ServiceRecord nor ActiveServices caches another LocalService instance.
    pub fn attach_service_usage_reporter(&self, source: Arc<ServiceUsageReportSource>) -> Result<(), String> {
        let _ams = self.inner.state.lock_owner();
        if !self.inner.state.lock().services.services.is_empty() {
            return Err("AMS UsageStats receiver attached after ServiceRecord creation".into());
        }
        let mut slot = lock_unpoisoned(&self.inner.usage_reporter);
        if slot.is_some() { return Err("ActiveServices UsageStats receiver already attached".into()); }
        *slot = Some(source);
        Ok(())
    }

    /// ActiveServices.performRescheduleServiceRestartOnMemoryPressureLocked. Caller holds the
    /// original AMS monitor; callbacks are removed/reposted by the same main Handler afterward.
    pub fn reschedule_service_restarts_on_memory_pressure_locked(&self,
        old_extra: i64, new_extra: i64, reason: &str) {
        let delta = new_extra.wrapping_sub(old_extra);
        if delta == 0 { return; }
        let now = uptime_millis() as i64;
        if delta < 0 {
            self.inner.reschedule_service_restart_if_possible_locked(new_extra,
                self.inner.config.min_restart_time_between_millis as i64, reason, now);
            return;
        }
        let mut changed = Vec::new();
        {
            let mut global = self.inner.state.lock();
            let services = &mut global.services;
            let min_between = self.inner.config.min_restart_time_between_millis as i64;
            if delta > 0 {
                let between = min_between.wrapping_add(new_extra);
                let mut last = now;
                for service_id in services.restarting_services.clone() {
                    let Some(mut service) = services.services.get_mut(&service_id) else { continue; };
                    if service.info.persistent
                        || services.restart_backoff_disabled_packages
                            .contains(&service.info.package_name) {
                        last = service.next_restart_uptime_millis as i64;
                        continue;
                    }
                    let previous = service.next_restart_uptime_millis as i64;
                    let next = if last <= now {
                        now.max((service.earliest_restart_uptime_millis as i64)
                            .max((service.restart_scheduling_uptime_millis as i64)
                                .wrapping_add(new_extra)))
                    } else if previous.wrapping_sub(last) < between {
                        now.max(last.wrapping_add(between))
                    } else { previous };
                    service.next_restart_uptime_millis = next as u64;
                    service.restart_delay_millis = next.wrapping_sub(now) as u64;
                    last = next;
                    if next != previous { changed.push(service_id); }
                }
            }
        }
        let events = changed.into_iter().map(|service| {
            let record = self.inner.state.lock().services.services.reference(&service)
                .expect("restart ServiceRecord");
            RestartEvent { service, record,
                scheduling_uptime_millis: now as u64, reason: "" }
        }).collect();
        self.inner.enqueue_restart_events_with_reason(events, Some(reason));
    }
    /// Attaches the same ProcessStatsService constructed in AMS before ServiceRecord creation.
    /// A late attach cannot replay original getTracker order and therefore fails explicitly.
    pub fn attach_process_stats_direct_lease(
        &self, lease: super::app_profiler::ProcessStatsDirectLease,
    ) -> Result<(), String> {
        let _owner = self.inner.state.lock_owner();
        let mut global = self.inner.state.lock();
        if global.services.process_stats.is_some() {
            return Err("ActiveServices ProcessStats already attached".into());
        }
        if !global.services.services.is_empty() {
            return Err("ActiveServices ProcessStats attached after ServiceRecord creation".into());
        }
        global.services.process_stats = Some(lease);
        Ok(())
    }
    /// ActiveServices.mAm.mConstants points to the existing AMS instance.
    pub fn attach_constants(&self, constants: Arc<dyn ServiceKeepWarmConstants>)
        -> Result<(), String> {
        let _owner = self.inner.state.lock_owner();
        if !self.inner.state.lock().services.services.is_empty() {
            return Err("ActiveServices Constants attached after ServiceRecord creation".into());
        }
        let mut slot = lock_unpoisoned(&self.inner.constants);
        if slot.is_some() { return Err("ActiveServices Constants already attached".into()); }
        *slot = Some(constants);
        Ok(())
    }

    pub fn attach_boot_phase(&self,
        phase: super::boot_phase::ActivityManagerBootPhase)
        -> Result<(), String> {
        let _owner = self.inner.state.lock_owner();
        if !self.inner.state.lock().services.services.is_empty() {
            return Err("ActiveServices boot phase attached after ServiceRecord creation".into());
        }
        let mut slot = lock_unpoisoned(&self.inner.boot_phase);
        if slot.is_some() { return Err("ActiveServices boot phase already attached".into()); }
        *slot = Some(phase);
        Ok(())
    }

    pub(crate) fn belongs_to_process_list(&self, processes: &ProcessListAuthority) -> bool {
        self.inner.process_list.same_authority(processes)
    }

    fn ensure_post_package_sources(&self) -> Result<(), ActiveServicesError> {
        if self
            .inner
            .late_sources
            .as_ref()
            .map_or(false, |sources| !sources.ready())
        {
            Err(ActiveServicesError::NotReady(
                "Package/Permission/AppOps policy sources",
            ))
        } else {
            Ok(())
        }
    }

    /// ActivityManagerLocal.canStartForegroundService.  The query uses the live ProcessList
    /// generation selected by the supplied PID, then evaluates the original ActiveServices FGS
    /// restriction while holding the shared AMS state lock.  No caller-supplied package or UID is
    /// accepted without the same package-ownership check used by service resolution.
    pub fn can_start_foreground_service(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        calling_package: &str,
    ) -> Result<bool, ActiveServicesError> {
        self.ensure_post_package_sources()?;
        if !self
            .inner
            .package
            .package_belongs_to_uid(calling_package, calling_uid)
            .map_err(ActiveServicesError::Package)?
        {
            return Err(ActiveServicesError::CallerPackageMismatch(calling_package.to_owned()));
        }
        // ActivityManagerService.canStartForegroundServiceLocked does not require a
        // currently attached ProcessRecord.  The supplied PID participates in permission
        // checks, while UID state and binding propagation are read from AMS's live owners.
        let process = self.inner.process_list.snapshot_for_pid(calling_pid);
        if process.as_ref().map_or(false, |value| value.key.uid != calling_uid) {
            return Err(ActiveServicesError::CallerProcessMismatch);
        }
        let caller = ServiceCaller {
            pid: calling_pid,
            uid: calling_uid,
            process: process.as_ref().map(|value| value.key.clone()),
            package_name: calling_package.to_owned(),
            user_id: process.as_ref().map_or_else(
                || i32::try_from(calling_uid / PER_USER_RANGE).unwrap_or(-1),
                |value| i32::try_from(value.user_id).unwrap_or(-1)),
            system: false,
        };
        let global = self.inner.state.lock();
        let (_, allow_start) = self
            .inner
            .fgs_restriction_locked(&global, &caller, &BackgroundStartPrivileges::None)?;
        Ok(allow_start)
    }

    /// ActivityManagerLocal.canAllowWhileInUsePermissionInFgs.  This intentionally shares the
    /// same caller validation and lock boundary as canStartForegroundService but returns only the
    /// while-in-use decision.
    pub fn can_allow_while_in_use_permission_in_fgs(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        calling_package: &str,
    ) -> Result<bool, ActiveServicesError> {
        self.ensure_post_package_sources()?;
        if !self
            .inner
            .package
            .package_belongs_to_uid(calling_package, calling_uid)
            .map_err(ActiveServicesError::Package)?
        {
            return Err(ActiveServicesError::CallerPackageMismatch(calling_package.to_owned()));
        }
        // Keep the same no-attached-process behavior as the sibling AMS local query.
        let process = self.inner.process_list.snapshot_for_pid(calling_pid);
        if process.as_ref().map_or(false, |value| value.key.uid != calling_uid) {
            return Err(ActiveServicesError::CallerProcessMismatch);
        }
        let caller = ServiceCaller {
            pid: calling_pid,
            uid: calling_uid,
            process: process.as_ref().map(|value| value.key.clone()),
            package_name: calling_package.to_owned(),
            user_id: process.as_ref().map_or_else(
                || i32::try_from(calling_uid / PER_USER_RANGE).unwrap_or(-1),
                |value| i32::try_from(value.user_id).unwrap_or(-1)),
            system: false,
        };
        self.inner
            .fgs_while_in_use_allowed(&caller, &BackgroundStartPrivileges::None)
    }

    /// Constructs the one real ActiveServices authority before PMS/AppOps are live.
    ///
    /// Package resolution, AppOps and association/firewall policy attach exactly once through
    /// [`Self::attach_post_package_sources`]. Until then start/bind/stop return `NotReady`; no
    /// request is queued or reported as successful.
    #[allow(clippy::too_many_arguments)]
    pub fn new_before_post_package_sources(
        process_list: ProcessListAuthority,
        activity_manager_main_handler: &Handler,
        permission: Arc<dyn ServicePermissionSource>,
        compat: Arc<dyn ServiceCompatSource>,
        uid_state: Arc<dyn ServiceUidStateSource>,
        users: Arc<dyn ServiceUserSource>,
        application_threads: Arc<dyn ApplicationThreadTransport>,
        connections: Arc<dyn ServiceConnectionTransport>,
        anr: Arc<dyn ServiceAnrSource>,
        oom_adjuster: Arc<dyn ServiceOomAdjusterSource>,
    ) -> Result<Self, CallbackFailure> {
        // ActivityManagerConstants scales both execution timeouts for slow devices.
        let multiplier = native_framework::native_build_time::hw_timeout_multiplier()
            .map_err(CallbackFailure::new)?;
        let multiplier = u64::try_from(multiplier).map_err(CallbackFailure::new)?;
        let config = ActiveServicesConfig {
            service_timeout_millis: DEFAULT_SERVICE_TIMEOUT_MILLIS * multiplier,
            service_background_timeout_millis: DEFAULT_SERVICE_BACKGROUND_TIMEOUT_MILLIS * multiplier,
            ..ActiveServicesConfig::default()
        };
        let late_sources = Arc::new(ActiveServicesLateSources::new());
        let package: Arc<dyn ServicePackageSource> = late_sources.clone();
        let appops: Arc<dyn ServiceAppOpsSource> = late_sources.clone();
        let associations: Arc<dyn ServiceAssociationSource> = late_sources.clone();
        Ok(Self::new_with_config_and_late_sources(
            process_list,
            activity_manager_main_handler,
            package,
            permission,
            compat,
            uid_state,
            appops,
            users,
            associations,
            application_threads,
            connections,
            anr,
            oom_adjuster,
            None,
            config,
            Some(late_sources),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        process_list: ProcessListAuthority,
        activity_manager_main_handler: &Handler,
        package: Arc<dyn ServicePackageSource>,
        permission: Arc<dyn ServicePermissionSource>,
        compat: Arc<dyn ServiceCompatSource>,
        uid_state: Arc<dyn ServiceUidStateSource>,
        appops: Arc<dyn ServiceAppOpsSource>,
        users: Arc<dyn ServiceUserSource>,
        associations: Arc<dyn ServiceAssociationSource>,
        application_threads: Arc<dyn ApplicationThreadTransport>,
        connections: Arc<dyn ServiceConnectionTransport>,
        anr: Arc<dyn ServiceAnrSource>,
        oom_adjuster: Arc<dyn ServiceOomAdjusterSource>,
        foreground_notifications: Arc<dyn ForegroundServiceNotificationSource>,
    ) -> Self {
        Self::new_with_config(
            process_list,
            activity_manager_main_handler,
            package,
            permission,
            compat,
            uid_state,
            appops,
            users,
            associations,
            application_threads,
            connections,
            anr,
            oom_adjuster,
            Some(foreground_notifications),
            ActiveServicesConfig::default(),
        )
    }

    /// Constructs ActiveServices at AMS's early boot point before D06 NotificationManager is
    /// available. Normal started/bound services remain usable; foreground-notification work
    /// fails closed until the real owner is attached.
    #[allow(clippy::too_many_arguments)]
    pub fn new_before_notification_owner(
        process_list: ProcessListAuthority,
        activity_manager_main_handler: &Handler,
        package: Arc<dyn ServicePackageSource>,
        permission: Arc<dyn ServicePermissionSource>,
        compat: Arc<dyn ServiceCompatSource>,
        uid_state: Arc<dyn ServiceUidStateSource>,
        appops: Arc<dyn ServiceAppOpsSource>,
        users: Arc<dyn ServiceUserSource>,
        associations: Arc<dyn ServiceAssociationSource>,
        application_threads: Arc<dyn ApplicationThreadTransport>,
        connections: Arc<dyn ServiceConnectionTransport>,
        anr: Arc<dyn ServiceAnrSource>,
        oom_adjuster: Arc<dyn ServiceOomAdjusterSource>,
    ) -> Self {
        Self::new_with_config(
            process_list,
            activity_manager_main_handler,
            package,
            permission,
            compat,
            uid_state,
            appops,
            users,
            associations,
            application_threads,
            connections,
            anr,
            oom_adjuster,
            None,
            ActiveServicesConfig::default(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_with_config(
        process_list: ProcessListAuthority,
        activity_manager_main_handler: &Handler,
        package: Arc<dyn ServicePackageSource>,
        permission: Arc<dyn ServicePermissionSource>,
        compat: Arc<dyn ServiceCompatSource>,
        uid_state: Arc<dyn ServiceUidStateSource>,
        appops: Arc<dyn ServiceAppOpsSource>,
        users: Arc<dyn ServiceUserSource>,
        associations: Arc<dyn ServiceAssociationSource>,
        application_threads: Arc<dyn ApplicationThreadTransport>,
        connections: Arc<dyn ServiceConnectionTransport>,
        anr: Arc<dyn ServiceAnrSource>,
        oom_adjuster: Arc<dyn ServiceOomAdjusterSource>,
        foreground_notifications: Option<Arc<dyn ForegroundServiceNotificationSource>>,
        config: ActiveServicesConfig,
    ) -> Self {
        Self::new_with_config_and_late_sources(
            process_list,
            activity_manager_main_handler,
            package,
            permission,
            compat,
            uid_state,
            appops,
            users,
            associations,
            application_threads,
            connections,
            anr,
            oom_adjuster,
            foreground_notifications,
            config,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn new_with_config_and_late_sources(
        process_list: ProcessListAuthority,
        activity_manager_main_handler: &Handler,
        package: Arc<dyn ServicePackageSource>,
        permission: Arc<dyn ServicePermissionSource>,
        compat: Arc<dyn ServiceCompatSource>,
        uid_state: Arc<dyn ServiceUidStateSource>,
        appops: Arc<dyn ServiceAppOpsSource>,
        users: Arc<dyn ServiceUserSource>,
        associations: Arc<dyn ServiceAssociationSource>,
        application_threads: Arc<dyn ApplicationThreadTransport>,
        connections: Arc<dyn ServiceConnectionTransport>,
        anr: Arc<dyn ServiceAnrSource>,
        oom_adjuster: Arc<dyn ServiceOomAdjusterSource>,
        foreground_notifications: Option<Arc<dyn ForegroundServiceNotificationSource>>,
        config: ActiveServicesConfig,
        late_sources: Option<Arc<ActiveServicesLateSources>>,
    ) -> Self {
        let state = process_list.shared_state();
        let inner = Arc::new_cyclic(|self_reference| ActiveServicesInner {
            self_reference: self_reference.clone(),
            state,
            process_list,
            #[cfg(target_os = "android")]
            battery_stats: Mutex::new(None),
            package,
            permission,
            compat,
            uid_state,
            appops,
            users,
            constants: Mutex::new(None),
            boot_phase: Mutex::new(None),
            associations,
            application_threads,
            connections,
            anr,
            oom_adjuster,
            late_sources,
            foreground_notifications: Mutex::new(foreground_notifications),
            foreground_api_events: Mutex::new(None),
            background_restrictions: Mutex::new(None),
            fgs_type_context: Mutex::new(None),
            system_context: Mutex::new(None),
            restriction_exemptions: Mutex::new(None),
            app_state_tracker: Mutex::new(None),
            app_widget_manager_internal: Mutex::new(None),
            known_installers: Mutex::new(None),
            media_projection_tokens: Mutex::new(None),
            allow_list_while_in_use_permission_in_fgs: Mutex::new(BTreeSet::new()),
            device_idle_allowlist: Mutex::new(None),
            permission_review_state: Mutex::new(None),
            permission_review_launcher: Mutex::new(None),
            restart_events: Mutex::new(None),
            restart_policy: Mutex::new(None),
            shutting_down: Mutex::new(None),
            usage_reporter: Mutex::new(None),
            timeout_events: Mutex::new(None),
            foreground_events: Mutex::new(None),
            main_handler: activity_manager_main_handler.clone(),
            screen_on: AtomicBool::new(true),
            config,
            diagnostics: Mutex::new(Vec::new()),
        });
        inner.process_list.attach_active_services_for_process_start(&inner);
        *lock_unpoisoned(&inner.restart_events) = Some(activity_manager_main_handler.typed(
            Arc::new(RestartDispatcher {
                inner: Arc::downgrade(&inner),
            }),
        ));
        *lock_unpoisoned(&inner.timeout_events) = Some(activity_manager_main_handler.typed(
            Arc::new(ServiceTimeoutDispatcher {
                inner: Arc::downgrade(&inner),
            }),
        ));
        *lock_unpoisoned(&inner.foreground_events) = Some(activity_manager_main_handler.typed(
            Arc::new(ForegroundServiceDispatcher {
                inner: Arc::downgrade(&inner),
            }),
        ));
        inner
            .process_list
            .install_lifecycle_hooks(Arc::new(ActiveServicesProcessLifecycleHooks {
                inner: Arc::downgrade(&inner),
            }));
        Self { inner }
    }

    /// Attaches the post-PMS live sources atomically and exactly once.
    pub fn attach_post_package_sources(
        &self,
        package: Arc<dyn ServicePackageSource>,
        appops: Arc<dyn ServiceAppOpsSource>,
        associations: Arc<dyn ServiceAssociationSource>,
    ) -> Result<(), String> {
        self.inner
            .late_sources
            .as_ref()
            .ok_or_else(|| {
                "ActiveServices was constructed with already-live post-PMS sources".to_owned()
            })?
            .attach(package, appops, associations)
    }

    /// Attaches D06 NotificationManager exactly once at its later SystemServer phase.
    pub fn attach_foreground_notification_source(
        &self,
        source: Arc<dyn ForegroundServiceNotificationSource>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.foreground_notifications);
        if slot.is_some() {
            return Err("Foreground-service Notification owner is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    /// Attaches the real stats consumer exactly once after its Android-ID hash and Notification
    /// facts are available. API association state is already live under the AMS lock before this.
    pub fn attach_foreground_service_api_event_sink(
        &self,
        sink: Arc<dyn ForegroundServiceApiEventSink>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.foreground_api_events);
        if slot.is_some() {
            return Err("Foreground-service API event sink is already attached".to_owned());
        }
        *slot = Some(sink);
        Ok(())
    }

    /// Connects the original Context/Compat/DeviceConfig facts to the shared Framework policy.
    /// Missing facts remain unfinished, never a synthesized denial or an AMS-private policy.
    pub fn attach_fgs_type_context(&self, source: Arc<dyn native_framework::native_fgs_type_policy_client::Context>)
        -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.fgs_type_context);
        if slot.is_some() { return Err("FGS Context already attached".into()); }
        *slot = Some(source);
        Ok(())
    }

    pub fn attach_system_context(&self, context: Arc<dyn ActiveServicesSystemContext>)
        -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.system_context);
        if slot.is_some() { return Err("ActiveServices system Context already attached".into()); }
        *slot = Some(context);
        Ok(())
    }

    /// Retains the real Package query endpoint without consulting it at construction time.
    pub fn attach_known_installer_source(&self, source: Arc<dyn ServiceKnownInstallerSource>)
        -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.known_installers);
        if slot.is_some() { return Err("FGS known-installer source already attached".into()); }
        *slot = Some(source);
        Ok(())
    }

    /// Retains only the original AMS AppRestrictionController's reason-query endpoint.
    pub fn attach_app_restriction_exemptions(&self, source: Arc<dyn AppRestrictionControllerExemptions>)
        -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.restriction_exemptions);
        if slot.is_some() { return Err("FGS AppRestrictionController already attached".into()); }
        *slot = Some(source);
        Ok(())
    }

    /// Original phase-500 registration sequence. This does not assert that future listener,
    /// AppWidget or FGS requests have been implemented or exercised.
    pub fn system_services_ready(&self) -> Result<(), String> {
        let tracker = {
            let mut slot = lock_unpoisoned(&self.inner.app_state_tracker);
            if slot.is_none() {
                *slot = app_state_tracker();
            }
            slot.clone().ok_or_else(|| "ActiveServices AppStateTracker LocalService is null".to_owned())?
        };
        tracker.add_background_restricted_app_listener(Arc::new(BackgroundRestrictedListener {
            inner: Arc::downgrade(&self.inner),
        }));
        *lock_unpoisoned(&self.inner.app_widget_manager_internal) =
            native_framework::native_local_services::get_typed_service("android.appwidget.AppWidgetManagerInternal");
        self.set_allow_list_while_in_use_permission_in_fgs()?;
        self.init_system_exempted_fgs_type_permission()?;
        self.init_media_projection_fgs_type_custom_permission()
    }

    /// Fourth step of systemServicesReady. No permission query or policy-local default is
    /// executed here, and the missing AppRestrictionController is not treated as a denial.
    pub fn init_system_exempted_fgs_type_permission(&self) -> Result<(), String> {
        let restrictions = lock_unpoisoned(&self.inner.restriction_exemptions).clone()
            .ok_or_else(|| "AMS AppRestrictionController not attached".to_owned())?;
        let installers = lock_unpoisoned(&self.inner.known_installers).clone()
            .ok_or_else(|| "Package known-installer source not attached".to_owned())?;
        native_framework::native_fgs_type_policy_client::set_custom(1024,
            Some(Arc::new(SystemExemptedFgsTypePermission { restrictions, installers })));
        Ok(())
    }

    /// Reference handoff only: retain AMS's original token map without installing the checker
    /// before systemServicesReady reaches its final step.
    pub fn attach_media_projection_tokens(
        &self,
        tokens: Arc<super::media_projection::ActivityManagerMediaProjectionTokens>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.media_projection_tokens);
        if slot.is_some() { return Err("AMS media projection tokens already attached".into()); }
        *slot = Some(tokens);
        Ok(())
    }

    /// Final step of the original systemServicesReady sequence, after system-exempted custom
    /// permission installation. This method alone does not assert phase readiness.
    pub fn init_media_projection_fgs_type_custom_permission(&self) -> Result<(), String> {
        let tokens = lock_unpoisoned(&self.inner.media_projection_tokens).clone()
            .ok_or_else(|| "AMS media projection tokens not attached".to_owned())?;
        let permission = Arc::new(MediaProjectionFgsTypeCustomPermission { tokens });
        // FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION = 32. Like the original nullable lookup,
        // absence of a policy entry does not create one. This is the shared Framework owner.
        native_framework::native_fgs_type_policy_client::set_custom(32, Some(permission));
        Ok(())
    }

    /// The allowlist step of systemServicesReady, after the original listener and AppWidget
    /// lookup. This is not a phase-ready signal and must not be invoked early by the host.
    pub fn set_allow_list_while_in_use_permission_in_fgs(&self) -> Result<(), String> {
        let context = lock_unpoisoned(&self.inner.system_context).clone()
            .ok_or_else(|| "ActiveServices system Context not attached".to_owned())?;
        // Preserve both calls and their order, including the first insertion if the second
        // query throws. No AMS data/cache lock crosses PackageManager or Resources.
        if let Some(package) = context.attention_service_package_name()? {
            if !package.is_empty() {
                lock_unpoisoned(&self.inner.allow_list_while_in_use_permission_in_fgs)
                    .insert(package);
            }
        }
        if let Some(package) = context.system_captions_service_package_name()? {
            if !package.is_empty() {
                lock_unpoisoned(&self.inner.allow_list_while_in_use_permission_in_fgs)
                    .insert(package);
            }
        }
        Ok(())
    }

    /// Attaches D06's AppStateTracker/power/DeviceConfig-backed service-start decision once.
    pub fn attach_background_restriction_source(
        &self,
        source: Arc<dyn ServiceBackgroundRestrictionSource>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.background_restrictions);
        if slot.is_some() {
            return Err(
                "ActiveServices background-restriction source is already attached".to_owned(),
            );
        }
        *slot = Some(source);
        Ok(())
    }

    /// Attaches the AMS-owned DeviceIdle arrays/FGS temporary records exactly once.
    pub fn attach_device_idle_allowlist_source(
        &self,
        source: Arc<dyn ServiceDeviceIdleAllowlistSource>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.device_idle_allowlist);
        if slot.is_some() {
            return Err(
                "ActiveServices DeviceIdle allowlist source is already attached".to_owned(),
            );
        }
        *slot = Some(source);
        Ok(())
    }

    /// Attaches D02's live runtime-permission-review projection before Binder publication.
    pub fn attach_permission_review_state_source(
        &self,
        source: Arc<dyn ServicePermissionReviewStateSource>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.permission_review_state);
        if slot.is_some() {
            return Err(
                "ActiveServices permission-review state source is already attached".to_owned(),
            );
        }
        *slot = Some(source);
        Ok(())
    }

    /// Attaches D04's permission-review Activity/PendingIntent owner once.
    pub fn attach_permission_review_launcher(
        &self,
        source: Arc<dyn ServicePermissionReviewLauncher>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.permission_review_launcher);
        if slot.is_some() {
            return Err("ActiveServices permission-review launcher is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    #[cfg(not(target_os="android"))]
    /// Performs API-34 `ProcessServiceRecord.incServiceCrashCountLocked` on the one real
    /// ActiveServices state while holding AMS's shared state lock.
    ///
    /// `process` must be the fresh ProcessList receipt snapshot returned at AppErrors'
    /// `noteAppKill` boundary. The generation, PID and application-thread identity are checked
    /// again under the same lock that protects ServiceRecord state, so a crash report cannot
    /// increment services belonging to a replacement process. This method owns no AppErrors
    /// policy and does not schedule a restart; it returns only AOSP's `tryAgain` decision.
    pub fn increment_service_crash_count_for_managed_crash(
        &self,
        receipt: &ProcessListManagedCrashReceipt,
        now_uptime_millis: u64,
    ) -> Result<bool, String> {
        let mut global = self.inner.state.lock();
        let process = global
            .processes
            .managed_crash_snapshot(receipt)
            .ok_or_else(|| {
                format!(
                    "managed-crash ProcessRecord generation is stale for pid={} startSeq={}",
                    receipt.process().pid,
                    receipt.process().start_seq
                )
            })?;
        let process_is_bound_foreground =
            process.process_state.cur_proc_state == PROCESS_STATE_BOUND_FOREGROUND_SERVICE;
        let minimum_crash_interval_millis = self.inner.config.minimum_crash_interval_millis;
        let max_retry = self.inner.config.bound_service_max_crash_retry;
        let mut try_again = false;
        // ProcessServiceRecord walks its ArraySet from the end. ServiceId is monotonic insertion
        // order, so the reverse BTreeMap walk preserves that mutation order without another list.
        for mut service in global
            .services
            .services
            .values_mut()
            .rev()
            .filter(|service| {
                service.running_process.as_ref() == Some(&process.key)
                    && service.application_thread == process.application_thread
            })
        {
            service.crash_count = if now_uptime_millis
                > service
                    .restart_time_uptime_millis
                    .saturating_add(minimum_crash_interval_millis)
            {
                1
            } else {
                service.crash_count.wrapping_add(1)
            };
            if service.crash_count < max_retry
                && (service.oom.is_foreground() || process_is_bound_foreground)
            {
                try_again = true;
            }
        }
        Ok(try_again)
    }

    /// Same ProcessServiceRecord's actual running ArraySet, including after its
    /// ProcessMap row has retired. Java int/long operations retain their bit widths.
    pub fn increment_service_crash_count(&self, process:&ProcessServiceReference,
        now:i64)->Result<bool,CallbackFailure> {
        let _owner=self.inner.state.lock_owner();
        let constants=lock_unpoisoned(&self.inner.constants).clone().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "ActiveServices original ActivityManagerConstants is not attached")))?;
        let bound_foreground=process.process_state_on_service_request()==PROCESS_STATE_BOUND_FOREGROUND_SERVICE;
        let mut try_again=false;
        let count=process.running_service_count_for_oom();
        for index in (0..count).rev() {
            let service=process.running_service_at(index);
            let restart_time=service.fields().restart_time_uptime_millis as i64;
            let expired=now>restart_time.wrapping_add(i64::from(constants.minimum_crash_interval()));
            {
                let mut fields=service.fields();
                fields.crash_count=if expired{1}else{fields.crash_count.wrapping_add(1)};
            }
            let crash_count=service.fields().crash_count as i32;
            if crash_count<constants.bound_service_max_crash_retry()
                && (service.is_foreground() || bound_foreground) {try_again=true;}
        }
        Ok(try_again)
    }

    /// Mirrors API-34 `ActiveServices.logFgsApiBeginLocked(int uid, int pid, int apiType)`.
    pub fn log_fgs_api_begin_locked(
        &self,
        uid: i32,
        pid: i32,
        api_type: i32,
    ) -> Result<(), String> {
        self.inner
            .foreground_service_api_event_sink()
            .map_err(|error| error.to_string())?;
        let events = {
            let mut global = self.inner.state.lock();
            // ActivityManagerService calls the Java method positionally as
            // `(apiType, appUid, appPid)`, while the logger's signature is
            // `(apiType, uid, pid)`. Keep that two-step API-34 ordering exactly.
            let requests = global.services.foreground_service_logger.api_begin(
                uid,
                pid,
                api_type,
                wall_time_millis(),
            );
            materialize_foreground_service_api_events(&global.services, requests)
        };
        self.inner.dispatch_foreground_service_api_events(events);
        Ok(())
    }

    /// Mirrors API-34 `ActiveServices.logFgsApiEndLocked(int uid, int pid, int apiType)`.
    pub fn log_fgs_api_end_locked(&self, uid: i32, pid: i32, api_type: i32) -> Result<(), String> {
        self.inner
            .foreground_service_api_event_sink()
            .map_err(|error| error.to_string())?;
        let events = {
            let mut global = self.inner.state.lock();
            let requests = global.services.foreground_service_logger.api_end(
                uid,
                pid,
                api_type,
                wall_time_millis(),
            );
            materialize_foreground_service_api_events(&global.services, requests)
        };
        self.inner.dispatch_foreground_service_api_events(events);
        Ok(())
    }

    /// Mirrors API-34 `ActiveServices.logFgsApiStateChangedLocked` including its absent-UID error.
    pub fn log_fgs_api_state_changed_locked(
        &self,
        uid: i32,
        pid: i32,
        api_type: i32,
        state: i32,
    ) -> Result<(), String> {
        self.inner
            .foreground_service_api_event_sink()
            .map_err(|error| error.to_string())?;
        let events = {
            let mut global = self.inner.state.lock();
            let requests = global
                .services
                .foreground_service_logger
                .api_state_changed(uid, pid, api_type, state, wall_time_millis())?;
            materialize_foreground_service_api_events(&global.services, requests)
        };
        self.inner.dispatch_foreground_service_api_events(events);
        Ok(())
    }

    pub fn start_service(
        &self,
        caller: &ServiceCaller,
        intent: Intent,
    ) -> Result<ServiceStartResult, ActiveServicesError> {
        self.start_service_internal(
            caller,
            intent,
            Vec::new(),
            ServiceStartOptions {
                validate_live_caller: true,
                require_foreground: false,
                background_start_privileges: BackgroundStartPrivileges::None,
                sdk_sandbox: None,
            },
        )
    }

    pub fn start_service_with_payload(
        &self,
        caller: &ServiceCaller,
        intent: Intent,
        owner_payload: Vec<u8>,
    ) -> Result<ServiceStartResult, ActiveServicesError> {
        self.start_service_internal(
            caller,
            intent,
            owner_payload,
            ServiceStartOptions {
                validate_live_caller: true,
                require_foreground: false,
                background_start_privileges: BackgroundStartPrivileges::None,
                sdk_sandbox: None,
            },
        )
    }

    pub fn start_foreground_service_with_payload(
        &self,
        caller: &ServiceCaller,
        intent: Intent,
        owner_payload: Vec<u8>,
    ) -> Result<ServiceStartResult, ActiveServicesError> {
        self.start_service_internal(
            caller,
            intent,
            owner_payload,
            ServiceStartOptions {
                validate_live_caller: true,
                require_foreground: true,
                background_start_privileges: BackgroundStartPrivileges::None,
                sdk_sandbox: None,
            },
        )
    }

    /// PendingIntent retains the creator identity beyond creator-process death. Normal package,
    /// user, association, firewall, permission and AppOps policy is still checked at send time.
    pub fn start_service_from_pending_intent(
        &self,
        caller: &ServiceCaller,
        intent: Intent,
        owner_payload: Vec<u8>,
        require_foreground: bool,
        background_start_privileges: BackgroundStartPrivileges,
    ) -> Result<ServiceStartResult, ActiveServicesError> {
        self.start_service_internal(
            caller,
            intent,
            owner_payload,
            ServiceStartOptions {
                validate_live_caller: false,
                require_foreground,
                background_start_privileges,
                sdk_sandbox: None,
            },
        )
    }

    /// API-34 `ActivityManagerInternal.startSdkSandboxService` on the normal started-service path.
    pub fn start_sdk_sandbox_service(
        &self,
        caller: &ServiceCaller,
        intent: Intent,
        identity: SdkSandboxServiceIdentity,
    ) -> Result<ServiceStartResult, ActiveServicesError> {
        self.start_service_internal(
            caller,
            intent,
            Vec::new(),
            ServiceStartOptions {
                validate_live_caller: true,
                require_foreground: false,
                background_start_privileges: BackgroundStartPrivileges::None,
                sdk_sandbox: Some(identity),
            },
        )
    }

    fn start_service_internal(
        &self,
        caller: &ServiceCaller,
        intent: Intent,
        owner_payload: Vec<u8>,
        options: ServiceStartOptions,
    ) -> Result<ServiceStartResult, ActiveServicesError> {
        let ServiceStartOptions {
            validate_live_caller,
            mut require_foreground,
            background_start_privileges,
            sdk_sandbox,
        } = options;
        self.ensure_post_package_sources()?;
        // Original AMS startService/startServiceInPackage hold this same owner across
        // startServiceLocked, including caller lookup and the later Firewall decision.
        let _owner = self.inner.state.lock_owner();
        let caller_foreground = if validate_live_caller {
            let global = self.inner.state.lock();
            self.inner
                .validate_caller_locked(&global, caller, false)?
                .set_sched_group
                != SCHED_GROUP_BACKGROUND
        } else {
            // ActivityManagerInternal.startServiceInPackage passes a null IApplicationThread;
            // ActiveServices therefore treats retained-identity/system-local calls as foreground.
            true
        };
        let (user_id, resolved) = self.inner.resolve_checked(caller, &intent, false, true)?;
        if let Some(identity) = sdk_sandbox.as_ref() {
            self.inner
                .validate_sdk_sandbox_identity(identity, &resolved, user_id, true)?;
        }
        let (allow_while_in_use, allow_start_foreground) = {
            let global = self.inner.state.lock();
            self.inner
                .fgs_restriction_locked(&global, caller, &background_start_privileges)?
        };
        let mut force_silent_abort = false;
        if require_foreground {
            if !allow_start_foreground
                && self
                    .inner
                    .fgs_bg_restriction_enabled(resolved.uid, caller.uid)?
            {
                let component = resolved.component;
                if self
                    .inner
                    .change_enabled(FGS_START_EXCEPTION_CHANGE_ID, caller.uid)?
                {
                    return Err(ActiveServicesError::ForegroundServiceStartDenied(component));
                }
                return Err(ActiveServicesError::ForegroundServiceStartSilentlyDenied(
                    component,
                ));
            }
            match self
                .inner
                .appops
                .check_start_foreground(resolved.uid, &resolved.package_name)
                .map_err(ActiveServicesError::Package)?
            {
                MODE_ALLOWED | MODE_DEFAULT => {}
                MODE_IGNORED => {
                    require_foreground = false;
                    force_silent_abort = true;
                }
                _ => {
                    return Err(ActiveServicesError::AppOpDenied(
                        "android:start_foreground".to_owned(),
                    ))
                }
            }
        }
        let service_already_started = {
            let global = self.inner.state.lock();
            global
                .services
                .service_maps
                .get(&user_id)
                .and_then(|map| map.by_instance_name.get(&resolved.component))
                .and_then(|service_id| global.services.services.get(service_id))
                .map(|service| service.oom.start_requested())
                .unwrap_or(false)
        };
        match self
            .inner
            .check_background_service_start(&ServiceBackgroundStartRequest {
                calling_pid: caller.pid,
                calling_uid: caller.uid,
                calling_package: caller.package_name.clone(),
                caller_foreground,
                service_uid: resolved.uid,
                service_package: resolved.package_name.clone(),
                service_target_sdk_version: resolved.target_sdk_version,
                service_already_started,
                foreground_required: require_foreground,
            })? {
            ServiceBackgroundStartMode::Normal => {}
            ServiceBackgroundStartMode::Delayed => {
                return Err(ActiveServicesError::BackgroundServiceStartSilentlyDenied(
                    resolved.component,
                ))
            }
            ServiceBackgroundStartMode::DeniedSilently => {
                return Err(ActiveServicesError::BackgroundServiceStartSilentlyDenied(
                    resolved.component,
                ))
            }
            ServiceBackgroundStartMode::Denied => {
                if force_silent_abort {
                    return Err(ActiveServicesError::BackgroundServiceStartSilentlyDenied(
                        resolved.component,
                    ));
                }
                return Err(ActiveServicesError::BackgroundServiceStartDenied(
                    resolved.component,
                ));
            }
        }
        // Only after policy and AppOps does Android fold pre-O callers back to startService.
        if require_foreground && resolved.target_sdk_version < 26 {
            require_foreground = false;
        }
        if require_foreground {
            self.inner.ensure_foreground_service_external_sources()?;
        }
        self.inner.check_permission_review(
            caller,
            caller_foreground,
            &intent,
            &resolved,
            user_id,
            None,
        )?;

        let foreground_operation_started = if require_foreground {
            self.inner
                .appops
                .start_foreground_operation(resolved.uid, &resolved.package_name)
                .map_err(ActiveServicesError::Package)?;
            true
        } else {
            false
        };
        let foreground_appop_identity = (
            resolved.uid,
            resolved.package_name.clone(),
            resolved.component.clone(),
        );

        let prepared = (|| -> Result<_, ActiveServicesError> {
            let mut global = self.inner.state.lock();
            if validate_live_caller {
                self.inner.validate_caller_locked(&global, caller, false)?;
            }
            if let Some(identity) = sdk_sandbox.as_ref() {
                self.inner
                    .validate_sdk_sandbox_client_locked(&global, identity)?;
            }
            let start_intent = intent.clone();
            let service_id = get_or_create_service_locked(
                &mut global.services,
                intent,
                resolved,
                user_id,
                caller_foreground,
                sdk_sandbox
                    .as_ref()
                    .map(|identity| identity.process_name.as_str()),
                &caller.package_name,
                false,
                sdk_sandbox.as_ref(),
                |info| self.inner.keep_warming_for_service(info, user_id),
                || self.inner.new_service_map(user_id),
            )?;
            let record = global.services.services.reference(&service_id)
                .expect("newly resolved ServiceRecord disappeared");
            record.update_process_state_on_request();
            let cancel_restart = unschedule_service_restart_locked(&record, &mut global.services, service_id,
                caller.uid,
                false,
            );
            let now = uptime_millis();
            let start_id = {
                let mut service = record.fields();
                service.oom.last_activity_uptime_millis.store(now, Ordering::Relaxed);
                service.oom.start_requested.store(true, Ordering::Relaxed);
                service.sync_tracker(now);
                service.oom.allow_while_in_use_permission_in_fgs.store(service.oom.allow_while_in_use_permission_in_fgs() || allow_while_in_use, Ordering::Relaxed);
                service.allow_start_foreground |= allow_start_foreground;
                service.recent_calling_pid = caller.pid;
                service.recent_calling_uid = caller.uid;
                service.recent_calling_package = Some(caller.package_name.clone());
                service.recent_background_start_privileges = background_start_privileges.clone();
                if require_foreground {
                    service.foreground_required = true;
                    service.foreground_start_op_active = true;
                }
                let start_id = service.next_start_id();
                service.pending_starts.push(StartItem {
                    task_removed: false,
                    id: start_id,
                    intent: Some(start_intent),
                    owner_payload,
                    delivered_uptime_millis: 0,
                    delivery_count: 0,
                    done_executing_count: 0,
                });
                start_id
            };
            let effects = cancel_restart.into_iter().collect::<Vec<_>>();
            drop(global);
            self.inner.execute_effects(effects)?;
            let error = self.inner.bring_up_service_locked(
                &record,
                caller_foreground,
                false,
                true,
            )?;
            self.inner.oom_adjuster.update_pending_service_targets(6)
                .map_err(ActiveServicesError::Original)?;
            let service = record.fields();
            let component = match error {
                Some(message) => ComponentName::new("!!", message),
                None => service.name.clone(),
            };
            Ok((
                ServiceStartResult {
                    component,
                    service: ServiceToken(service.token.clone()),
                    start_id,
                },
                Vec::new(),
            ))
        })();
        let (result, effects) = match prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                if foreground_operation_started {
                    let _ = self.inner.appops.finish_foreground_operation(
                        foreground_appop_identity.0,
                        &foreground_appop_identity.1,
                    );
                }
                return Err(error);
            }
        };
        self.inner.execute_effects(effects)?;
        Ok(result)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn bind_service(
        &self,
        caller: &ServiceCaller,
        intent: Intent,
        connection: SpIBinder,
        flags: u64,
        attributed_client: Option<ProcessKey>,
    ) -> Result<i32, ActiveServicesError> {
        self.bind_service_instance(caller, intent, connection, flags, None, attributed_client, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn bind_service_instance(
        &self,
        caller: &ServiceCaller,
        intent: Intent,
        connection: SpIBinder,
        flags: u64,
        instance_name: Option<String>,
        attributed_client: Option<ProcessKey>,
        activity_token: Option<&SpIBinder>,
    ) -> Result<i32, ActiveServicesError> {
        self.bind_service_instance_internal(
            caller,
            intent,
            connection,
            flags,
            instance_name,
            attributed_client,
            None,
            activity_token,
        )
    }

    /// API-34 SDK-sandbox bind: flags are always zero and the client ProcessRecord is retained as
    /// the attributed app on the ordinary AppBindRecord/ConnectionRecord chain.
    pub fn bind_sdk_sandbox_service(
        &self,
        caller: &ServiceCaller,
        intent: Intent,
        connection: SpIBinder,
        identity: SdkSandboxServiceIdentity,
    ) -> Result<i32, ActiveServicesError> {
        self.bind_service_instance_internal(
            caller,
            intent,
            connection,
            0,
            Some(identity.process_name.clone()),
            Some(identity.client_process.clone()),
            Some(identity),
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn bind_service_instance_internal(
        &self,
        caller: &ServiceCaller,
        mut intent: Intent,
        connection: SpIBinder,
        flags: u64,
        instance_name: Option<String>,
        attributed_client: Option<ProcessKey>,
        sdk_sandbox: Option<SdkSandboxServiceIdentity>,
        activity_token: Option<&SpIBinder>,
    ) -> Result<i32, ActiveServicesError> {
        self.ensure_post_package_sources()?;
        // The original bindServiceLocked owner interval includes the caller/token
        // lookups, before system-client extras or binding-flag permission checks.
        let _owner = self.inner.state.lock_owner();
        // ActiveServices consumes these extras only for the actual caller ProcessRecord's
        // ApplicationInfo.uid, not the incoming Binder UID or a caller-supplied system flag.
        let is_caller_system = {
            let global = self.inner.state.lock();
            self.inner.validate_caller_locked(&global, caller, true)?.package_uid == 1000
        };
        let activity = if let Some(token) = activity_token {
            let internal = self.inner.process_list.cached_activity_task_internal()
                .ok_or_else(|| ActiveServicesError::Original(native_throwable_sdk::null_pointer_failure()))?;
            let activity = internal.get_service_connections_holder(token).map_err(ActiveServicesError::Original)?;
            let Some(activity) = activity else {
                let tag: Vec<u16> = "ActivityManager".to_utf16_vec();
                let message: Vec<u16> = format!("Binding with unknown activity: {token:?}").to_utf16_vec();
                native_framework::native_log_output::record_utf16(
                    native_framework::native_log_output::SYSTEM, 5, &tag, &message);
                return Ok(0);
            };
            Some(activity)
        } else { None };
        let client_intent = if is_caller_system { intent.client_intent.clone() } else { None };
        let client_label = if client_intent.is_some() { intent.client_label.unwrap_or(0) } else { 0 };
        if client_label != 0 { intent = intent.clone_filter(); }
        validate_binding_flags(caller, flags)?;
        self.inner.enforce_binding_flag_permissions(caller, flags)?;
        if let Some(instance_name) = instance_name.as_deref() {
            if intent.component.is_none() {
                return Err(ActiveServicesError::InvalidServiceInstance(format!(
                    "can't use custom instance name {instance_name:?} without an explicit component"
                )));
            }
        }
        let initial_caller_foreground = {
            let global = self.inner.state.lock();
            self.inner
                .validate_caller_locked(&global, caller, true)?
                .set_sched_group
                != SCHED_GROUP_BACKGROUND
        };
        let allow_instant = flags & BIND_ALLOW_INSTANT != 0;
        let (user_id, mut resolved) =
            self.inner
                .resolve_checked(caller, &intent, allow_instant, true)?;
        if let Some(identity) = sdk_sandbox.as_ref() {
            self.inner
                .validate_sdk_sandbox_identity(identity, &resolved, user_id, true)?;
        }
        let bind_external = flags & (BIND_EXTERNAL_SERVICE | BIND_EXTERNAL_SERVICE_LONG) != 0;
        let external_service = resolved.service_flags & SERVICE_FLAG_EXTERNAL_SERVICE != 0;
        if external_service {
            if !bind_external {
                return Err(ActiveServicesError::ExternalServiceDenied(format!(
                    "BIND_EXTERNAL_SERVICE is required for {}",
                    resolved.component
                )));
            }
            if !resolved.exported {
                return Err(ActiveServicesError::ExternalServiceDenied(format!(
                    "BIND_EXTERNAL_SERVICE failed: {} is not exported",
                    resolved.component
                )));
            }
            if !resolved.is_isolated() {
                return Err(ActiveServicesError::ExternalServiceDenied(format!(
                    "BIND_EXTERNAL_SERVICE failed: {} is not an isolated service",
                    resolved.component
                )));
            }
            let external_uid = self
                .inner
                .package
                .package_uid_for_user(&caller.package_name, user_id)
                .map_err(ActiveServicesError::Package)?
                .ok_or_else(|| {
                    ActiveServicesError::ExternalServiceDenied(format!(
                        "BIND_EXTERNAL_SERVICE failed: caller package {} is unavailable for user {user_id}",
                        caller.package_name
                    ))
                })?;
            let external_class_name = resolved.component.class_name().to_owned();
            resolved.component =
                ComponentName::new(caller.package_name.clone(), external_class_name);
            resolved.package_name = caller.package_name.clone();
            resolved.application_label_fields.package_name = Some(caller.package_name.to_utf16_vec());
            if let Some(resources) = resolved.application_label_fields.resources.as_mut() {
                resources.packageName = caller.package_name.clone();
                resources.uid = external_uid as i32;
            }
            resolved.uid = external_uid;
            // External services are required to be isolated, so no owner permission GIDs enter
            // the process. The provider's code path, target SDK, seinfo and process policy stay
            // intact while ApplicationInfo's package/UID identity is rewritten to the client.
            resolved.gids = Some(Vec::new());
        } else if bind_external {
            return Err(ActiveServicesError::ExternalServiceDenied(format!(
                "BIND_EXTERNAL_SERVICE failed: {} is not an external service",
                resolved.component
            )));
        }
        let isolated = resolved.is_isolated();
        if instance_name.is_some() && !isolated && sdk_sandbox.is_none() {
            return Err(ActiveServicesError::InvalidServiceInstance(format!(
                "can't use an instance name with non-isolated service {}",
                resolved.component
            )));
        }
        let in_shared_isolated_process = flags & BIND_SHARED_ISOLATED_PROCESS != 0;
        if in_shared_isolated_process {
            if !isolated {
                return Err(ActiveServicesError::SharedIsolatedProcessDenied(format!(
                    "BIND_SHARED_ISOLATED_PROCESS failed: {} is not an isolated service",
                    resolved.component
                )));
            }
            if resolved.service_flags & SERVICE_FLAG_ALLOW_SHARED_ISOLATED_PROCESS == 0 {
                return Err(ActiveServicesError::SharedIsolatedProcessDenied(format!(
                    "BIND_SHARED_ISOLATED_PROCESS failed: {} does not allow a shared isolated process",
                    resolved.component
                )));
            }
            if instance_name.is_none() {
                return Err(ActiveServicesError::InvalidServiceInstance(
                    "instanceName must be provided for a shared isolated service".to_owned(),
                ));
            }
        }
        self.inner.check_permission_review(
            caller,
            initial_caller_foreground,
            &intent,
            &resolved,
            user_id,
            Some(connection.clone()),
        )?;
        // Keep the original bindServiceLocked owner interval while releasing
        // only the Rust data borrow for bringUpService's outbound calls.
        let (identity, connection_record, caller_foreground) = {
            let mut global = self.inner.state.lock();
            let caller_process = self.inner.validate_caller_locked(&global, caller, true)?;
            let caller_foreground = caller_process.set_sched_group != SCHED_GROUP_BACKGROUND;
            let client_record = global.processes.retained_record_for_snapshot(&caller_process)
                .expect("bindService validated caller lost its canonical ProcessRecord in the same AMS interval");
            let caller_key = caller_process.key;
            if let Some(identity) = sdk_sandbox.as_ref() {
                self.inner
                    .validate_sdk_sandbox_client_locked(&global, identity)?;
            }
            // ActiveServices.bindServiceLocked retains the original Binder identity through
            // resolution, permission/AppOps, frozen-package and permission-review checks. State
            // mutation and outgoing lifecycle callbacks run only after this exact boundary.
            let identity = BinderCallingIdentity::clear();
            if flags & BIND_RESTRICT_ASSOCIATIONS != 0 {
                self.inner
                    .associations
                    .require_allowed_associations(&resolved.package_name)
                    .map_err(ActiveServicesError::Package)?;
            }
            if global
                .services
                .connections
                .values()
                .filter(|record| record.client == caller_key)
                .count()
                >= self.inner.config.max_service_connections_per_process
            {
                // API 34 refuses the bind without creating another ConnectionRecord. The
                // ProcessRecord remains the authority for the client identity; this is only the
                // ActiveServices-owned per-process resource ceiling.
                return Ok(0);
            }
            let service_id = get_or_create_service_locked(
                &mut global.services,
                intent.clone(),
                resolved,
                user_id,
                caller_foreground,
                instance_name.as_deref(),
                &caller.package_name,
                in_shared_isolated_process,
                sdk_sandbox.as_ref(),
                |info| self.inner.keep_warming_for_service(info, user_id),
                || self.inner.new_service_map(user_id),
            )?;
            let selected_record = global.services.services.reference(&service_id)
                .expect("resolved bind ServiceRecord disappeared");
            {
                let mut service = selected_record.fields();
                service.recent_calling_package = Some(caller.package_name.clone());
                service.recent_calling_uid = caller.uid;
                if flags & BIND_NOT_APP_COMPONENT_USAGE != 0 { service.is_not_app_component_usage = true; }
            }
            selected_record.update_process_state_on_request();
            let cancel_restart = unschedule_service_restart_locked(&global.services.services.reference(&service_id).expect("selected ServiceRecord"), &mut global.services, service_id,
                caller.uid,
                false,
            );
            let first_auto_create = flags & BIND_AUTO_CREATE != 0
                && !has_auto_create_connections(&global.services, service_id);
            if flags & BIND_AUTO_CREATE != 0 {
                let mut service = global.services.services.get_mut(&service_id)
                    .expect("resolved ServiceRecord disappeared before first binding");
                service.oom.last_activity_uptime_millis.store(uptime_millis(), Ordering::Relaxed);
                if first_auto_create {
                    service.stats_bound_active = true;
                    service.sync_tracker(uptime_millis());
                }
            }
            let connection_id = next_connection_id(&mut global.services)?;
            let intent_key = intent.filter_key();
            let alias_component = global
                .services
                .services
                .get(&service_id)
                .and_then(|service| service.info.alias_component.clone());
            let record = global.services.services.reference(&service_id).expect("bind ServiceRecord");
            let binding = {
                let mut service = record.fields();
                if let Some(binding) = service.bindings.iter().find(|binding| binding.key == intent_key) {
                    Arc::clone(binding)
                } else {
                    let filter_hash = intent.filter_hash_code();
                    let index = service.bindings.iter()
                        .position(|binding| binding.filter_hash > filter_hash)
                        .unwrap_or(service.bindings.len());
                    let binding = Arc::new(IntentBindRecord {
                        key: intent_key,
                        filter_hash,
                        intent: intent.clone_filter(),
                        data: Mutex::new(IntentBindRecordData {
                            apps: Vec::new(),
                            binder: None,
                            requested: false,
                            received: false,
                            has_bound: false,
                            do_rebind: false,
                        }),
                    });
                    service.bindings.insert(index, Arc::clone(&binding));
                    binding
                }
            };
            let existing_app_binding = binding.fields().apps.iter()
                .find(|app| app.client_record.same_record(&client_record)).cloned();
            let app_binding = match existing_app_binding {
                Some(app) => app,
                None => {
                    let attributed_client_record = attributed_client.as_ref().map(|key| {
                    let snapshot = global.processes.snapshot(key)
                        .expect("bindService attributed client lost its selected ProcessRecord");
                    global.processes.retained_record_for_snapshot(&snapshot)
                        .expect("bindService attributed client lost its original WPC root")
                        .resident_binding()
                    });
                    let app = Arc::new(AppBindRecord { client_record: client_record.resident_binding(),
                        attributed_client_record, connections: Mutex::new(Vec::new()) });
                    let mut fields = binding.fields();
                    let hash = client_record.service_identity_hash();
                    let index = fields.apps.iter().position(|existing|
                        existing.client_record.service_identity_hash() > hash).unwrap_or(fields.apps.len());
                    fields.apps.insert(index, Arc::clone(&app));
                    app
                }
            };
            let connection_record = Arc::new_cyclic(|source| ConnectionRecord {
                    client_record: client_record.clone(),
                    service_record: Arc::clone(&record),
                    attributed_client_record: app_binding.attributed_client_record.as_ref()
                        .map(ProcessServiceBinding::retain),
                    activity: activity.clone(),
                    allocation: Arc::new(ConnectionRecordAllocation {
                    source: Mutex::new(source.clone()),
                    id: connection_id,
                    service: service_id,
                    client: caller_key.clone(),
                    service_record: record.resident_allocation(),
                    binding: Arc::clone(&binding),
                    app_binding: Arc::clone(&app_binding),
                    association: Mutex::new(None),
                    activity: activity.as_ref().map(|activity| activity.resident_binding()),
                    callback: connection.clone(),
                    flags,
                    client_uid: caller.uid,
                    client_process_name: caller_key.process_name.clone(),
                    client_package_name: caller.package_name.clone(),
                    client_label,
                    client_intent,
                    alias_component,
                    service_dead: AtomicBool::new(false),
                    string_name: OnceLock::new(),
                    }),
                });
            global.services.connections.insert(connection_id, Arc::clone(&connection_record));
            let service = global
                .services
                .services
                .get_mut(&service_id)
                .expect("resolved ServiceRecord disappeared");
            service.oom.connections.add(&connection_record);
            lock_unpoisoned(&app_binding.connections).push(Arc::downgrade(&connection_record.allocation));
            drop(service);
            drop(global);
            if let Some(activity) = activity.as_ref() {
                let connection: Arc<dyn native_framework::native_activity_manager_internal_client::ActivityServiceConnection>
                    = connection_record.resident_allocation();
                activity.add_connection(&connection);
            }
            client_record.add_service_connection(&connection_record);
            // Original startAssociationIfNeeded is synchronous after all three
            // memberships, before the subsequent flag/bringUp handling. No AMS
            // data borrow may cross the ProcessStats/WTF consumer.
            connection_record.start_association_if_needed().map_err(ActiveServicesError::Original)?;
            global = self.inner.state.lock();
            if flags & BIND_ABOVE_CLIENT != 0 { client_record.set_has_above_client(true); }
            if flags & BIND_ALLOW_WHITELIST_MANAGEMENT != 0 {
                connection_record.service_record.fields().allowlist_manager = true;
            }
            drop(global);
            if flags & BIND_ALLOW_BACKGROUND_ACTIVITY_STARTS != 0 {
                self.inner.set_allowed_background_starts_by_binding(
                    &connection_record.service_record, true)?;
            }
            global = self.inner.state.lock();
            if let Some(app) = connection_record.service_record.running_record() {
                if app.oom_current_process_state() <= 2 && flags & BIND_ALMOST_PERCEPTIBLE != 0 {
                    connection_record.service_record.last_top_almost_perceptible_bind_request
                        .store(uptime_millis() as i64, Ordering::Relaxed);
                }
            }

            let effects = cancel_restart.into_iter().collect::<Vec<_>>();
            if let Some(record) = connection_record.service_record.running_record() {
                if let Some(activity_change) = global.services
                    .update_service_client_activities_locked(&record, Some(&client_record)) {
                    let dependencies = global.services.lru_dependencies_for_client_record(&record);
                    global.processes.update_lru_service_record(&record, activity_change,
                        None, &dependencies);
                }
            }
            global.services.connections_by_callback.entry(connection).or_default()
                .push(connection_id);
            drop(global);
            self.inner.execute_effects(effects)?;
            if flags & BIND_AUTO_CREATE != 0
                && self.inner.bring_up_service_locked(
                    &connection_record.service_record,
                    caller_foreground,
                    false,
                    true,
                )?.is_some() {
                    self.inner.oom_adjuster.update_pending_service_targets(5)
                        .map_err(ActiveServicesError::Original)?;
                    return Ok(0);
            }
            // Original s.app is selected after bringUp, not from its earlier ProcessKey
            // projection. Keep this same ProcessRecord alive through LRU and enqueue.
            let app = connection_record.service_record.running_record();
            if let Some(app) = app.as_ref() {
                if flags & BIND_TREAT_LIKE_ACTIVITY != 0 {
                    app.set_treated_like_activity(true);
                    self.inner.state.lock().services.treated_like_activity_processes
                        .insert(app.key().clone());
                }
                if connection_record.service_record.fields().allowlist_manager {
                    app.set_allowlist_manager(true);
                }
                let activity_change = (client_record.has_activities_or_recent_tasks()
                    && app.oom_has_client_activities())
                    || (client_record.oom_current_process_state() <= PROCESS_STATE_TOP
                        && flags & BIND_TREAT_LIKE_ACTIVITY != 0);
                self.inner.execute_effects(vec![ServiceEffect::UpdateLru {
                    record: app.clone(), client: Some(client_record), activity_change,
                }])?;
                // Original enqueue rereads s.app after the LRU update.
                if let Some(app) = connection_record.service_record.running_record() {
                    self.inner.oom_adjuster.enqueue_service_process(&app);
                }
            }
            if flags & BIND_AUTO_CREATE != 0 || app.is_some() {
                self.inner.oom_adjuster.update_pending_service_targets(5)
                    .map_err(ActiveServicesError::Original)?;
            }
            (identity, connection_record, caller_foreground)
        };
        let dispatch_result = self.inner.request_or_publish_binding(
            connection_record, caller_foreground,
        );
        drop(identity);
        dispatch_result?;
        Ok(1)
    }

    pub fn publish_service(
        &self,
        caller_process: &ProcessKey,
        service_token: &ServiceToken,
        intent: &Intent,
        endpoint: Option<ServiceEndpoint>,
    ) -> Result<(), ActiveServicesError> {
        self.publish_service_internal(caller_process, None, service_token, intent, endpoint)
    }

    /// Binder app callback variant which rejects a transaction from a dead/replaced app-thread
    /// generation even when the same process key and PID have already been reused.
    pub fn publish_service_for_process(
        &self,
        caller_process: &ProcessSnapshot,
        service_token: &ServiceToken,
        intent: &Intent,
        endpoint: Option<ServiceEndpoint>,
    ) -> Result<(), ActiveServicesError> {
        self.publish_service_internal(
            &caller_process.key,
            Some(caller_process),
            service_token,
            intent,
            endpoint,
        )
    }

    fn publish_service_internal(
        &self,
        caller_process: &ProcessKey,
        expected_process: Option<&ProcessSnapshot>,
        service_token: &ServiceToken,
        intent: &Intent,
        endpoint: Option<ServiceEndpoint>,
    ) -> Result<(), ActiveServicesError> {
        let _owner = self.inner.state.lock_owner();
        let _identity = BinderCallingIdentity::clear();
        let effects = {
            let global = self.inner.state.lock();
            if expected_process.map_or(false, |expected| {
                !process_snapshot_is_current_locked(&global, expected)
            }) {
                return Err(ActiveServicesError::CallerProcessMismatch);
            }
            let service_id = resolve_service_token_locked(&global.services, service_token)?;
            let record = global.services.services.reference(&service_id)
                .ok_or_else(|| ActiveServicesError::UnknownService(service_token.clone()))?;
            let filter = intent.filter_key();
            let publish = {
                let service = record.fields();
                if service.running_process.as_ref() != Some(caller_process) {
                    return Err(ActiveServicesError::CallerProcessMismatch);
                }
                service.bindings.iter().find(|binding| binding.key == filter)
                    .map(|binding| {
                        let mut fields = binding.fields();
                        if fields.received { return false; }
                        fields.binder = endpoint.clone();
                        fields.requested = true;
                        fields.received = true;
                        true
                    }).unwrap_or(false)
            };
            drop(global);
            if publish {
                // ArrayMap captured outer size/reverse live valueAt. Each
                // retained ArrayList is read again only after connected returns.
                let count = record.connections.count();
                for group in (0..count).rev() {
                    let list = record.connections.at(group);
                    let mut index = 0;
                    while index < list.len() {
                        let connection = list.get(index);
                        index += 1;
                        if connection.binding.key != filter { continue; }
                        let component = connection.alias_component.clone()
                            .unwrap_or_else(|| record.fields().name.clone());
                        self.inner.execute_effects(vec![ServiceEffect::Connected {
                            connection: connection.clone(),
                            live_failure_log: None,
                            component,
                            endpoint: endpoint.clone(),
                            dead: false,
                        }])?;
                    }
                }
            }
            let mut global = self.inner.state.lock();
            // Even an already-received or absent binding completes this
            // execution. For a new publication, callbacks must finish first.
            let in_destroying = global.services.destroying_services.contains(&service_id);
            service_done_executing_locked(&record, &mut global.services, in_destroying, false, false, 20)
        };
        self.inner.execute_effects(effects)?;
        Ok(())
    }

    pub fn unbind_service(&self, connection: &SpIBinder) -> Result<bool, ActiveServicesError> {
        let _owner = self.inner.state.lock_owner();
        {
            let global = self.inner.state.lock();
            if !global.services.connections_by_callback.contains_key(connection) {
                // ActiveServices.unbindServiceLocked logs this ordinary race/misuse and returns
                // false; it does not surface an IllegalArgumentException through Context.
                return Ok(false);
            }
        }
        // Resolve the first live member again after each synchronous removal,
        // not a snapshot of IDs before callbacks can alter this same list.
        let _identity = BinderCallingIdentity::clear();
        loop {
            let member = {
                let global = self.inner.state.lock();
                global.services.connections_by_callback.get(connection)
                    .and_then(|ids| ids.first())
                    .and_then(|id| global.services.connections.get(id)).cloned()
            };
            let Some(member) = member else { break; };
            let effects = self.inner.remove_connection(member.clone(), false, None, true)?;
            self.inner.execute_effects(effects)?;
            // Original unbindServiceLocked selects r.binding.service.app only
            // after removeConnection (including its synchronous callbacks).
            if let Some(app) = member.service_record.running_record() {
                if app.service_allowlist_manager() { self.inner.update_allowlist_manager(&app); }
                if member.flags & BIND_TREAT_LIKE_ACTIVITY != 0 {
                    app.set_treated_like_activity(true);
                    self.inner.update_service_lru(&app, true);
                }
                self.inner.oom_adjuster.enqueue_service_process(&app);
            }
        }
        self.inner.oom_adjuster.update_pending_service_targets(5)
            .map_err(ActiveServicesError::Original)?;
        Ok(true)
    }

    /// Context.updateServiceGroup counterpart. Android applies this only to isolated services and
    /// deliberately waits for the next normal OOM adjustment rather than triggering one here.
    pub fn update_service_group(
        &self,
        connection: &SpIBinder,
        group: i32,
        importance: i32,
    ) -> Result<(), ActiveServicesError> {
        let mut global = self.inner.state.lock();
        let ids = global
            .services
            .connections_by_callback
            .get(connection)
            .cloned()
            .ok_or_else(|| ActiveServicesError::UnknownConnection(connection.clone()))?;

        // ArrayList is traversed newest-to-oldest in ActiveServices. If several connections under
        // the same callback target one process, the oldest matching ServiceRecord therefore wins.
        for connection_id in ids.into_iter().rev() {
            let Some(service_id) = global
                .services
                .connections
                .get(&connection_id)
                .map(|record| record.service)
            else {
                continue;
            };
            let Some(service) = global.services.services.get(&service_id) else {
                continue;
            };
            if service.info.service_flags & SERVICE_FLAG_ISOLATED_PROCESS == 0 {
                continue;
            }
            let record = Arc::clone(service.oom);
            let process = service.running_process.clone();
            drop(service);
            if let Some(process) = process {
                record.running_record().expect("ServiceRecord.app lost its retained record")
                    .set_connection_group(service_id, group, importance);
                if group > 0 {
                    global.services.connection_groups_by_process.insert(
                        process,
                        ProcessConnectionGroup {
                            connection_service: service_id,
                            group,
                            importance,
                        },
                    );
                } else {
                    global
                        .services
                        .connection_groups_by_process
                        .remove(&process);
                }
            } else {
                let mut service = record.fields();
                if group > 0 {
                    service.pending_connection_group = group;
                    service.pending_connection_importance = importance;
                } else {
                    service.pending_connection_group = 0;
                    service.pending_connection_importance = 0;
                }
            }
        }
        Ok(())
    }

    pub fn unbind_finished(
        &self,
        caller_process: &ProcessKey,
        service_token: &ServiceToken,
        intent: &Intent,
        _do_rebind: bool,
    ) -> Result<(), ActiveServicesError> {
        self.unbind_finished_internal(caller_process, None, service_token, intent, _do_rebind)
    }

    pub fn unbind_finished_for_process(
        &self,
        caller_process: &ProcessSnapshot,
        service_token: &ServiceToken,
        intent: &Intent,
        do_rebind: bool,
    ) -> Result<(), ActiveServicesError> {
        self.unbind_finished_internal(
            &caller_process.key,
            Some(caller_process),
            service_token,
            intent,
            do_rebind,
        )
    }

    fn unbind_finished_internal(
        &self,
        caller_process: &ProcessKey,
        expected_process: Option<&ProcessSnapshot>,
        service_token: &ServiceToken,
        intent: &Intent,
        _do_rebind: bool,
    ) -> Result<(), ActiveServicesError> {
        let _owner = self.inner.state.lock_owner();
        let _identity = BinderCallingIdentity::clear();
        let effects = {
            let mut global = self.inner.state.lock();
            if expected_process.map_or(false, |expected| {
                !process_snapshot_is_current_locked(&global, expected)
            }) {
                return Err(ActiveServicesError::CallerProcessMismatch);
            }
            let service_id = resolve_service_token_locked(&global.services, service_token)?;
            let in_destroying = global.services.destroying_services.contains(&service_id);
            let record = global.services.services.reference(&service_id)
                .ok_or_else(|| ActiveServicesError::UnknownService(service_token.clone()))?;
            let key = intent.filter_key();
            let binding = {
                let service = record.fields();
                if service.running_process.as_ref() != Some(caller_process) {
                    return Err(ActiveServicesError::CallerProcessMismatch);
                }
                service
                    .bindings
                    .iter().find(|binding| binding.key == key).cloned()
            };
            let mut effects = Vec::new();
            if let Some(binding) = binding {
                let clients = binding.fields().apps.iter().rev()
                    .map(|app| app.client_record.retain()).collect::<Vec<_>>();
                if clients.is_empty() || in_destroying {
                    binding.fields().do_rebind = true;
                } else {
                    let in_foreground = clients.iter().any(|client| {
                        client.oom_state().set_sched_group != SCHED_GROUP_BACKGROUND
                    });
                    effects.extend(request_binding_locked(&record, &mut global.services, service_id,
                        &binding,
                        true,
                        in_foreground,
                    ));
                }
            }
            drop(global);
            match self.inner.execute_effects(effects) {
                // This rebind is unrelated to ActivityThread's unbind completion.
                Err(ActiveServicesError::TransactionTooLarge(_))
                | Err(ActiveServicesError::OriginalTransactionTooLarge(_)) | Ok(()) => {}
                Err(error) => return Err(error),
            }
            let mut global = self.inner.state.lock();
            service_done_executing_locked(&record, &mut global.services, in_destroying, false, false, 5)
        };
        self.inner.execute_effects(effects)?;
        Ok(())
    }

    /// Service.startForeground/stopForeground counterpart. The unforgeable ServiceRecord token and
    /// calling user select the record, matching ActiveServices.findServiceLocked; outgoing
    /// Notification work remains asynchronous on the ActivityManager main Handler.
    #[allow(clippy::too_many_arguments)]
    pub fn set_service_foreground(
        &self,
        calling_uid: u32,
        component: &ComponentName,
        service_token: &ServiceToken,
        notification_id: i32,
        notification_payload: Option<NotificationLease>,
        flags: u32,
        requested_foreground_service_type: i32,
    ) -> Result<(), ActiveServicesError> {
        self.set_service_foreground_internal(
            None,
            calling_uid,
            component,
            service_token,
            notification_id,
            notification_payload,
            flags,
            requested_foreground_service_type,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_service_foreground_for_process(
        &self,
        caller_process: &ProcessSnapshot,
        component: &ComponentName,
        service_token: &ServiceToken,
        notification_id: i32,
        notification_payload: Option<NotificationLease>,
        flags: u32,
        requested_foreground_service_type: i32,
    ) -> Result<(), ActiveServicesError> {
        self.set_service_foreground_internal(
            Some(caller_process),
            caller_process.key.uid,
            component,
            service_token,
            notification_id,
            notification_payload,
            flags,
            requested_foreground_service_type,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn set_service_foreground_internal(
        &self,
        expected_process: Option<&ProcessSnapshot>,
        calling_uid: u32,
        component: &ComponentName,
        service_token: &ServiceToken,
        notification_id: i32,
        notification_payload: Option<NotificationLease>,
        flags: u32,
        requested_foreground_service_type: i32,
    ) -> Result<(), ActiveServicesError> {
        let calling_user_id = calling_uid / PER_USER_RANGE;
        let _owner = self.inner.state.lock_owner();
        if notification_id != 0 {
            // Do not enter foreground state and then discover asynchronously that the original
            // Notification/Stats owners are absent. These attachments are immutable once set, so
            // this preflight also guarantees every queued FGS effect has a real consumer.
            self.inner.ensure_foreground_service_external_sources()?;
        }
        if notification_id == 0 {
            let effects = {
                let global = self.inner.state.lock();
                if expected_process.map_or(false, |expected| {
                    !process_snapshot_is_current_locked(&global, expected)
                }) {
                    return Err(ActiveServicesError::CallerProcessMismatch);
                }
                let Ok(service_id) =
                    resolve_service_token_locked(&global.services, service_token)
                else {
                    return Ok(());
                };
                let Some(service) = global.services.services.get(&service_id) else {
                    return Ok(());
                };
                if service.name != *component || service.user_id != calling_user_id {
                    return Ok(());
                }
                if !service.oom.is_foreground() {
                    return Ok(());
                }
                drop(service);

                let record = global.services.services.reference(&service_id)
                    .expect("selected foreground ServiceRecord");
                drop(global);
                self.inner.decrement_active_foreground_app(&record)?;
                let mut global = self.inner.state.lock();

                let should_cancel = flags & STOP_FOREGROUND_REMOVE != 0
                    && should_cancel_foreground_notification_locked(&global.services.services.reference(&service_id).expect("selected ServiceRecord"), &global.services, service_id);
                let (package_name, uid, user_id, old_id, target_sdk_version, oom_process) = {
                    let service = global
                        .services
                        .services
                        .get(&service_id)
                        .expect("validated ServiceRecord disappeared");
                    (
                        service.info.package_name.clone(),
                        service.info.uid,
                        service.user_id,
                        service.foreground_id,
                        service.info.target_sdk_version,
                        service.running_process.clone(),
                    )
                };
                let mut effects = Vec::new();
                if should_cancel {
                    effects.push(ServiceEffect::CancelForegroundNotification {
                        component: component.clone(),
                        package_name: package_name.clone(),
                        uid,
                        user_id,
                        notification_id: old_id,
                    });
                } else if flags & STOP_FOREGROUND_REMOVE == 0
                    && target_sdk_version >= 21
                    && old_id != 0
                {
                    effects.push(ServiceEffect::DetachForegroundNotification {
                        component: component.clone(),
                        package_name: package_name.clone(),
                        uid,
                        user_id,
                        notification_id: old_id,
                    });
                }

                let mut service = global
                    .services
                    .services
                    .get_mut(&service_id)
                    .expect("validated ServiceRecord disappeared");
                service.oom.is_foreground.store(false, Ordering::Relaxed);
                service.sync_tracker(uptime_millis());
                service.foreground_exit_uptime_millis = uptime_millis();
                service.oom.foreground_service_type.store(FOREGROUND_SERVICE_TYPE_NONE, Ordering::Relaxed);
                if flags & STOP_FOREGROUND_REMOVE != 0
                    || (target_sdk_version >= 21 && flags & STOP_FOREGROUND_DETACH != 0)
                {
                    service.foreground_id = 0;
                    service.foreground_notification = None;
                }
                service.allow_start_foreground = false;
                service.oom.allow_while_in_use_permission_in_fgs.store(false, Ordering::Relaxed);
                effects.extend(clear_short_fgs_tracking_locked(&mut service));
                if service.foreground_start_op_active {
                    effects.push(ServiceEffect::FinishForegroundAppOp {
                        component: component.clone(),
                        package_name,
                        uid,
                    });
                    // A direct startForegroundService operation can still be outstanding while the
                    // service exits an already-established foreground state.
                    service.foreground_start_op_active = service.foreground_required;
                }
                // API-34 clears foregroundServiceType before invoking the logger on the explicit
                // stopForeground path. Preserve that observable ordering, including its empty
                // type conversion, rather than repairing the baseline behavior here.
                drop(service);
                effects.extend(log_foreground_service_stopped_locked(&global.services.services.reference(&service_id).expect("selected ServiceRecord"), &mut global.services, service_id,
                ));
                if let Some(process) = oom_process {
                    effects.push(ServiceEffect::UpdateLru {
                        record: global.services.services.reference(&service_id)
                            .expect("foreground ServiceRecord").running_record()
                            .expect("foreground service same app"),
                        client: None,
                        activity_change: false,
                    });
                    effects.push(ServiceEffect::UpdateOomAdj { process });
                }
                effects.push(ServiceEffect::UpdateNumForegroundServices);
                effects
            };
            self.inner.execute_effects(effects)?;
            return Ok(());
        }

        let notification_payload = notification_payload
            .ok_or(ActiveServicesError::ForegroundNotificationRequired)?;
        let (service_id, info) = {
            let global = self.inner.state.lock();
            if expected_process.map_or(false, |expected| {
                !process_snapshot_is_current_locked(&global, expected)
            }) {
                return Err(ActiveServicesError::CallerProcessMismatch);
            }
            let Ok(service_id) = resolve_service_token_locked(&global.services, service_token)
            else {
                return Ok(());
            };
            let Some(service) = global.services.services.get(&service_id) else {
                return Ok(());
            };
            if service.name != *component || service.user_id != calling_user_id {
                return Ok(());
            }
            if service.running_process.is_none() || service.destroying {
                return Ok(());
            }
            (service_id, service.info.clone())
        };

        if info.instant_app {
            match self
                .inner
                .appops
                .check_instant_app_start_foreground(info.uid, &info.package_name)
                .map_err(ActiveServicesError::Package)?
            {
                MODE_ALLOWED => {}
                MODE_IGNORED => return Ok(()),
                MODE_ERRORED => {
                    return Err(ActiveServicesError::PermissionDenied(
                        INSTANT_APP_FOREGROUND_SERVICE_PERMISSION.to_owned(),
                    ))
                }
                _ => {
                    let allowed = self
                        .inner
                        .permission
                        .check_uid_permission(INSTANT_APP_FOREGROUND_SERVICE_PERMISSION, info.uid)
                        .map_err(ActiveServicesError::Package)?;
                    if !allowed {
                        return Err(ActiveServicesError::PermissionDenied(
                            INSTANT_APP_FOREGROUND_SERVICE_PERMISSION.to_owned(),
                        ));
                    }
                }
            }
        } else if info.target_sdk_version >= 28 {
            let allowed = self
                .inner
                .permission
                .check_uid_permission(FOREGROUND_SERVICE_PERMISSION, info.uid)
                .map_err(ActiveServicesError::Package)?;
            if !allowed {
                return Err(ActiveServicesError::PermissionDenied(
                    FOREGROUND_SERVICE_PERMISSION.to_owned(),
                ));
            }
        }

        let mut foreground_service_type =
            if requested_foreground_service_type == FOREGROUND_SERVICE_TYPE_MANIFEST {
                info.foreground_service_type
            } else {
                u32::try_from(requested_foreground_service_type).map_err(|_| {
                    ActiveServicesError::InvalidForegroundServiceTypeValue(
                        requested_foreground_service_type,
                    )
                })?
            };
        if foreground_service_type & info.foreground_service_type != foreground_service_type
            && (!info.instant_app
                || self
                    .inner
                    .change_enabled(FGS_TYPE_CHECK_FOR_INSTANT_APPS, info.uid)?)
        {
            return Err(ActiveServicesError::InvalidForegroundServiceType {
                requested: foreground_service_type,
                manifest: info.foreground_service_type,
            });
        }
        if foreground_service_type & FOREGROUND_SERVICE_TYPE_SHORT_SERVICE != 0
            && foreground_service_type != FOREGROUND_SERVICE_TYPE_SHORT_SERVICE
        {
            foreground_service_type &= !FOREGROUND_SERVICE_TYPE_SHORT_SERVICE;
        }

        let (
            mut contract_effects,
            finish_contract,
            allow_start_foreground,
            allow_while_in_use,
            recent_calling_uid,
            start_requested,
            bypass_short_fgs_bfsl,
            extend_short_fgs_timeout,
            policy_process,
        ) = {
            let mut global = self.inner.state.lock();
            if expected_process.map_or(false, |expected| {
                !process_snapshot_is_current_locked(&global, expected)
            }) {
                return Err(ActiveServicesError::CallerProcessMismatch);
            }
            let Some(service) = global.services.services.get(&service_id) else {
                return Ok(());
            };
            if service.token != service_token.0
                || service.name != *component
                || service.user_id != calling_user_id
                || service.running_process.is_none()
                || service.destroying
            {
                return Ok(());
            }
            let had_required = service.foreground_required;
            let timeout_token = service.foreground_timeout_token;
            let was_short_fgs = is_short_foreground_service(&service);
            let was_foreground = service.oom.is_foreground();
            let owner_process = service
                .running_process
                .as_ref()
                .and_then(|process| global.processes.snapshot(process));
            let policy_process = owner_process.clone().ok_or(ActiveServicesError::NotReady(
                "FGS ServiceRecord ProcessRecord missing"))?;
            drop(service);
            let mut effects = Vec::new();
            if had_required {
                effects.push(ServiceEffect::CancelForegroundTimeout {
                    token: timeout_token,
                });
            }

            {
                let mut service = global
                    .services
                    .services
                    .get_mut(&service_id)
                    .expect("validated ServiceRecord disappeared");
                if had_required {
                    service.foreground_required = false;
                    service.foreground_waiting = false;
                    service.foreground_start_op_active = service.oom.is_foreground();
                }
            }
            if was_short_fgs {
                let recomputed = owner_process.as_ref().map(|process| ServiceCaller {
                    pid: process.pid,
                    uid: info.uid,
                    process: Some(process.key.clone()),
                    package_name: info.package_name.clone(),
                    user_id: i32::try_from(process.user_id).unwrap_or(-1),
                    system: false,
                });
                let (computed_while_in_use, computed_allow_start) = match recomputed {
                    Some(caller) => self.inner.fgs_restriction_locked(
                        &global,
                        &caller,
                        &BackgroundStartPrivileges::None,
                    )?,
                    None => (false, false),
                };
                let mut service = global
                    .services
                    .services
                    .get_mut(&service_id)
                    .expect("validated ServiceRecord disappeared");
                service.oom.allow_while_in_use_permission_in_fgs.store(service.oom.allow_while_in_use_permission_in_fgs() || computed_while_in_use, Ordering::Relaxed);
                service.allow_start_foreground = computed_allow_start;
            }
            let service = global
                .services
                .services
                .get(&service_id)
                .expect("validated ServiceRecord disappeared");
            (
                effects,
                had_required.then(|| ServiceEffect::FinishForegroundAppOp {
                    component: component.clone(),
                    package_name: info.package_name.clone(),
                    uid: info.uid,
                }),
                service.allow_start_foreground,
                service.oom.allow_while_in_use_permission_in_fgs(),
                service.recent_calling_uid,
                service.oom.start_requested(),
                was_foreground
                    && was_short_fgs
                    && foreground_service_type == FOREGROUND_SERVICE_TYPE_SHORT_SERVICE
                    && !service.allow_start_foreground
                    && self
                        .inner
                        .fgs_bg_restriction_enabled(info.uid, service.recent_calling_uid)?,
                was_short_fgs
                    && foreground_service_type == FOREGROUND_SERVICE_TYPE_SHORT_SERVICE
                    && (service.allow_start_foreground
                        || !self
                            .inner
                            .fgs_bg_restriction_enabled(info.uid, service.recent_calling_uid)?),
                policy_process,
            )
        };

        let promotion = (|| -> Result<bool, ActiveServicesError> {
            match self
                .inner
                .appops
                .check_start_foreground(info.uid, &info.package_name)
                .map_err(ActiveServicesError::Package)?
            {
                MODE_ALLOWED | MODE_DEFAULT => {}
                MODE_IGNORED => return Ok(false),
                _ => {
                    return Err(ActiveServicesError::AppOpDenied(
                        "android:start_foreground".to_owned(),
                    ))
                }
            }
            // ActiveServices2104: after AppOps, before SHORT_SERVICE/BFSL/type policy.
            // AppOps may synchronously re-enter AMS. Re-read the exact ProcessRecord instead
            // of using the earlier policy snapshot or an aggregate UID process state.
            let process = {
                let global = self.inner.state.lock();
                if !process_snapshot_is_current_locked(&global, &policy_process) {
                    return Err(ActiveServicesError::CallerProcessMismatch);
                }
                global.processes.snapshot(&policy_process.key)
                    .ok_or(ActiveServicesError::CallerProcessMismatch)?
            };
            if !self.inner.foreground_service_allowed_in_background_restricted(&process)?
                && !self.inner.temp_allowed_by_alarm_clock(process.key.uid)?
            {
                log::warn!("Service.startForeground() not allowed due to bg restriction: service {}",
                    component.flatten_to_short_string());
                // fgRequired/fgWaiting and the transition timeout were cleared above. The
                // existing non-promotion exit balances their foreground AppOp; it must not
                // fall through into notification/type-policy effects or a permission error.
                return Ok(false);
            }
            if foreground_service_type == FOREGROUND_SERVICE_TYPE_SHORT_SERVICE && !start_requested
            {
                return Err(ActiveServicesError::StartForegroundCalledOnStoppedService(
                    component.clone(),
                ));
            }
            if !bypass_short_fgs_bfsl
                && !allow_start_foreground
                && self
                    .inner
                    .fgs_bg_restriction_enabled(info.uid, recent_calling_uid)?
            {
                return if self
                    .inner
                    .change_enabled(FGS_START_EXCEPTION_CHANGE_ID, info.uid)?
                {
                    Err(ActiveServicesError::ForegroundServiceStartDenied(
                        component.clone(),
                    ))
                } else {
                    Ok(false)
                };
            }
            self.inner.enforce_fgs_type_permissions(
                foreground_service_type,
                requested_foreground_service_type,
                &info,
                &policy_process,
                allow_while_in_use,
            )?;
            Ok(true)
        })();

        let promote = match promotion {
            Ok(promote) => promote,
            Err(error) => {
                if let Some(finish_contract) = finish_contract {
                    contract_effects.push(finish_contract);
                }
                self.inner.execute_effects(contract_effects)?;
                return Err(error);
            }
        };
        if !promote {
            if let Some(finish_contract) = finish_contract {
                contract_effects.push(finish_contract);
            }
            self.inner.execute_effects(contract_effects)?;
            return Ok(());
        }

        let mut effects = contract_effects;
        let notification_for_record = notification_payload.clone();
        {
            let mut global = self.inner.state.lock();
            if expected_process.map_or(false, |expected| {
                !process_snapshot_is_current_locked(&global, expected)
            }) {
                if let Some(finish_contract) = finish_contract {
                    effects.push(finish_contract);
                }
                drop(global);
                self.inner.execute_effects(effects)?;
                return Err(ActiveServicesError::CallerProcessMismatch);
            }
            let Some(service) = global.services.services.get(&service_id) else {
                if let Some(finish_contract) = finish_contract {
                    effects.push(finish_contract);
                }
                drop(global);
                self.inner.execute_effects(effects)?;
                return Ok(());
            };
            if service.token != service_token.0
                || service.name != *component
                || service.user_id != calling_user_id
                || service.running_process.is_none()
                || service.destroying
            {
                if let Some(finish_contract) = finish_contract {
                    effects.push(finish_contract);
                }
                drop(service);
                drop(global);
                self.inner.execute_effects(effects)?;
                return Ok(());
            }
            let was_foreground = service.oom.is_foreground();
            let old_id = service.foreground_id;
            let record = Arc::clone(service.oom);
            let oom_process = service
                .running_process
                .clone()
                .expect("validated foreground service lost its process");
            let instance_name = service.instance_name.clone();
            let posting_process = service
                .running_process
                .as_ref()
                .and_then(|process| global.processes.snapshot(process))
                .map(Box::new);
            drop(service);
            let should_cancel_old = old_id != notification_id
                && should_cancel_foreground_notification_locked(&record, &global.services, service_id);
            if should_cancel_old {
                effects.push(ServiceEffect::CancelForegroundNotification {
                    component: component.clone(),
                    package_name: info.package_name.clone(),
                    uid: info.uid,
                    user_id: calling_user_id,
                    notification_id: old_id,
                });
            }
            if !was_foreground {
                effects.push(ServiceEffect::StartForegroundAppOp {
                    component: component.clone(),
                    package_name: info.package_name.clone(),
                    uid: info.uid,
                });
            }
            let post_notification = ServiceEffect::PostForegroundNotification {
                notification: ForegroundServiceNotification {
                    component: component.clone(),
                    package_name: info.package_name.clone(),
                    uid: info.uid,
                    user_id: calling_user_id,
                    notification_id,
                    payload: notification_payload,
                    foreground_service_type,
                },
                record: Arc::clone(&record),
                instance_name,
                process: posting_process,
            };
            let mut service = record.fields();
            service.foreground_id = notification_id;
            // ActiveServices sets this flag on the very Notification retained by the record
            // and queued for NMS, after the old-ID cancellation decision has been made.
            notification_for_record.or_flags(native_framework::native_notification::FLAG_FOREGROUND_SERVICE);
            service.foreground_notification = Some(notification_for_record);
            service.oom.foreground_service_type.store(foreground_service_type, Ordering::Relaxed);
            if !was_foreground {
                drop(service);
                drop(global);
                self.inner.increment_active_foreground_app(&record)
                    .map_err(ActiveServicesError::Original)?;
                global = self.inner.state.lock();
                service = record.fields();
            }
            service.oom.is_foreground.store(true, Ordering::Relaxed);
            service.sync_tracker(uptime_millis());
            service.foreground_start_op_active = true;
            if !was_foreground {
                service.start_foreground_count = service.start_foreground_count.saturating_add(1);
            }
            let short_fgs_effects = maybe_update_short_fgs_tracking_locked(
                &mut service,
                service_id,
                extend_short_fgs_timeout,
                &self.inner.config,
            );
            drop(service);
            if !was_foreground {
                effects.extend(log_foreground_service_started_locked(
                    &record,
                    &mut global.services,
                    service_id,
                ));
                effects.push(ServiceEffect::UpdateNumForegroundServices);
            }
            effects.push(post_notification);
            effects.extend(short_fgs_effects);
            effects.push(ServiceEffect::UpdateOomAdj {
                process: oom_process,
            });
        }
        if let Some(finish_contract) = finish_contract {
            effects.push(finish_contract);
        }
        self.inner.execute_effects(effects)?;
        Ok(())
    }

    /// `ActivityManager.shouldServiceTimeOut` revalidates a queued short-FGS callback from the
    /// application main Looper using the caller's user and the unforgeable ServiceRecord token.
    pub fn should_service_time_out(
        &self,
        calling_uid: u32,
        component: &ComponentName,
        service_token: &ServiceToken,
    ) -> bool {
        self.should_service_time_out_internal(None, calling_uid, component, service_token)
    }

    pub fn should_service_time_out_for_process(
        &self,
        caller_process: &ProcessSnapshot,
        component: &ComponentName,
        service_token: &ServiceToken,
    ) -> bool {
        self.should_service_time_out_internal(
            Some(caller_process),
            caller_process.key.uid,
            component,
            service_token,
        )
    }

    fn should_service_time_out_internal(
        &self,
        expected_process: Option<&ProcessSnapshot>,
        calling_uid: u32,
        component: &ComponentName,
        service_token: &ServiceToken,
    ) -> bool {
        let calling_user_id = calling_uid / PER_USER_RANGE;
        let global = self.inner.state.lock();
        if expected_process.map_or(false, |expected| {
            !process_snapshot_is_current_locked(&global, expected)
        }) {
            return false;
        }
        let Ok(service_id) = resolve_service_token_locked(&global.services, service_token) else {
            return false;
        };
        let Some(service) = global.services.services.get(&service_id) else {
            return false;
        };
        if service.name != *component || service.user_id != calling_user_id {
            return false;
        }
        let Some(info) = service.short_fgs_info else {
            return false;
        };
        let alive = service
            .running_process
            .as_ref()
            .and_then(|process| global.processes.snapshot(process))
            .map(|process| process.attached)
            .unwrap_or(false);
        alive
            && short_fgs_event_is_current(
                &service,
                info.generation,
                info.start_uptime_millis
                    .saturating_add(self.inner.config.short_fgs_timeout_millis),
                uptime_millis(),
            )
    }

    /// Original ActiveServices.cleanUpServices, on the AMS monitor and the same ServiceMap.
    pub fn clean_up_removed_task_services(&self, user: u32, component: &ComponentName,
        base: &native_framework::native_intent::ParcelledIntent) -> Result<(), ActiveServicesError> {
        use binder::{binder_impl::Parcel, Parcelable};
        const FLAG_STOP_WITH_TASK: u32 = 1;
        const OOM_ADJ_REASON_REMOVE_TASK: i32 = 17;
        let _owner = self.inner.state.lock_owner();
        let records = {
            let mut global = self.inner.state.lock();
            let map = global.services.service_maps.entry(user)
                .or_insert_with(|| self.inner.new_service_map(user));
            let ids: Vec<_> = map.by_instance_name.values().copied().collect();
            ids.into_iter().filter_map(|id| {
                let record = global.services.services.reference(&id)?;
                (record.instance_name.package_name() == component.package_name()).then_some((id, record))
            }).collect::<Vec<_>>()
        };
        // ArrayMap iterates the ComponentName hash, retaining insertion order on collisions.
        let mut records = records;
        native_framework::native_arrays::stable_sort_by(&mut records,
            |(left_id, left), (right_id, right)| {
                left.instance_name.java_hash_code().cmp(&right.instance_name.java_hash_code())
                    .then_with(|| left_id.0.cmp(&right_id.0))
            });

        let mut need_oom_adj = false;
        for (id, record) in records {
            let stop_with_task = {
                let service = record.fields();
                if !service.oom.start_requested.load(Ordering::Relaxed) { continue; }
                service.info.service_flags & FLAG_STOP_WITH_TASK != 0
            };
            if stop_with_task {
                native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
                    "ActivityManager", &format!("Stopping service {}: remove task", record.instance_name.flatten_to_short_string()));
                let effects = {
                    let mut service = record.fields();
                    let mut effects = Vec::new();
                    if let Some(process) = service.running_process.clone() {
                        effects.push(ServiceEffect::UpdateOomAdj { process });
                    }
                    effects.extend(clear_short_fgs_tracking_locked(&mut service));
                    service.oom.start_requested.store(false, Ordering::Relaxed);
                    service.sync_tracker(uptime_millis());
                    service.call_start = false;
                    effects
                };
                self.inner.execute_effects(effects)?;
                self.inner.bring_down_service_if_needed(record, true)?;
                need_oom_adj = true;
                continue;
            }

            // Preserve the original Task's Intent extras across the same APP scheduling path.
            let mut parcel = Parcel::new();
            let parcel_failure = |error: binder::StatusCode| ActiveServicesError::Original(
                native_framework::native_binder_death::failure::status_to_callback_failure(error.into()));
            base.write_to_parcel(&mut parcel.borrowed()).map_err(parcel_failure)?;
            let owner_payload = parcel.marshal().map_err(parcel_failure)?;
            let deliver = {
                let mut service = record.fields();
                let start_id = service.last_start_id;
                service.pending_starts.push(StartItem { task_removed: true, id: start_id,
                    intent: Some(base.value.clone()), owner_payload, delivered_uptime_millis: 0,
                    delivery_count: 0, done_executing_count: 0 });
                service.running_process.is_some() && service.application_thread.is_some()
            };
            if deliver {
                let effects = send_service_args_locked(&record, &mut self.inner.state.lock().services,
                    id, true, &self.inner.config);
                match self.inner.execute_effects(effects) {
                    Ok(()) | Err(ActiveServicesError::TransactionTooLarge(_)
                        | ActiveServicesError::OriginalTransactionTooLarge(_)
                        | ActiveServicesError::ApplicationThread(ApplicationThreadCallError::TransactionTooLarge(_)
                            | ApplicationThreadCallError::OriginalTransactionTooLarge(_))) => (),
                    Err(error) => return Err(error),
                }
            }
        }
        if need_oom_adj {
            self.inner.oom_adjuster.update_pending_service_targets(OOM_ADJ_REASON_REMOVE_TASK)
                .map_err(ActiveServicesError::Original)?;
        }
        Ok(())
    }

    pub fn stop_service(
        &self,
        caller: &ServiceCaller,
        intent: &Intent,
    ) -> Result<bool, ActiveServicesError> {
        self.ensure_post_package_sources()?;
        let _owner = self.inner.state.lock_owner();
        {
            let global = self.inner.state.lock();
            self.inner.validate_caller_locked(&global, caller, false)?;
        }
        let (user_id, resolved) = self.inner.resolve_checked(caller, intent, false, false)?;
        let (identity, record, effects) = {
            let mut global = self.inner.state.lock();
            self.inner.validate_caller_locked(&global, caller, false)?;
            let service_id =
                find_service_locked(&global.services, user_id, intent, &resolved.component, None);
            let Some(service_id) = service_id else {
                return Ok(false);
            };
            // stopServiceLocked performs lookup with the app identity and clears it only once an
            // active ServiceRecord has been found.
            let identity = BinderCallingIdentity::clear();
            let mut short_fgs_effects = Vec::new();
            if let Some(mut service) = global.services.services.get_mut(&service_id) {
                if let Some(process) = service.running_process.clone() {
                    short_fgs_effects.push(ServiceEffect::UpdateOomAdj { process });
                }
                short_fgs_effects.extend(clear_short_fgs_tracking_locked(&mut service));
                service.oom.start_requested.store(false, Ordering::Relaxed);
                service.sync_tracker(uptime_millis());
                service.call_start = false;
            }
            (identity, global.services.services.reference(&service_id).expect("stop ServiceRecord"), short_fgs_effects)
        };
        self.inner.execute_effects(effects)?;
        self.inner.bring_down_service_if_needed(record, false)?;
        drop(identity);
        Ok(true)
    }

    /// Stops the exact API-34 SDK-sandbox started-service instance without affecting another
    /// client's instance of the same declared component.
    pub fn stop_sdk_sandbox_service(
        &self,
        caller: &ServiceCaller,
        intent: &Intent,
        selector: &SdkSandboxServiceSelector,
    ) -> Result<bool, ActiveServicesError> {
        self.ensure_post_package_sources()?;
        let _owner = self.inner.state.lock_owner();
        {
            let global = self.inner.state.lock();
            self.inner.validate_caller_locked(&global, caller, false)?;
        }
        let (user_id, resolved) = self.inner.resolve_checked(caller, intent, false, false)?;
        self.inner
            .validate_sdk_sandbox_selector(selector, user_id)?;
        if resolved.is_isolated() {
            return Err(ActiveServicesError::InvalidSdkSandboxIdentity(format!(
                "SDK sandbox service {} may not also be isolated",
                resolved.component
            )));
        }
        let instance_component = ComponentName::new(
            resolved.component.package_name(),
            format!(
                "{}:{}",
                resolved.component.class_name(),
                selector.process_name
            ),
        );
        let (cleared_identity, record, effects) = {
            let mut global = self.inner.state.lock();
            self.inner.validate_caller_locked(&global, caller, false)?;
            let Some(service_id) = find_service_locked(
                &global.services,
                user_id,
                intent,
                &resolved.component,
                Some(&instance_component),
            ) else {
                return Ok(false);
            };
            if global
                .services
                .services
                .get(&service_id)
                .and_then(|service| service.sdk_sandbox.as_ref().map(SdkSandboxServiceIdentity::selector))
                .as_ref()
                != Some(selector)
            {
                return Err(ActiveServicesError::InvalidSdkSandboxIdentity(
                    "stop request does not match the existing ServiceRecord".to_owned(),
                ));
            }
            let cleared_identity = BinderCallingIdentity::clear();
            let mut effects = Vec::new();
            if let Some(mut service) = global.services.services.get_mut(&service_id) {
                if let Some(process) = service.running_process.clone() {
                    effects.push(ServiceEffect::UpdateOomAdj { process });
                }
                effects.extend(clear_short_fgs_tracking_locked(&mut service));
                service.oom.start_requested.store(false, Ordering::Relaxed);
                service.sync_tracker(uptime_millis());
                service.call_start = false;
            }
            (cleared_identity, global.services.services.reference(&service_id).expect("stop ServiceRecord"), effects)
        };
        self.inner.execute_effects(effects)?;
        self.inner.bring_down_service_if_needed(record, false)?;
        drop(cleared_identity);
        Ok(true)
    }

    /// Mirrors `ActiveServices.bringDownDisabledPackageServicesLocked` for Package/User
    /// lifecycle consumers. Component selection and state mutation stay under AMS's shared
    /// authority lock; application-thread, connection, AppOps, notification, timeout and OOM
    /// effects run only after that lock is released.
    pub fn bring_down_disabled_package_services(
        &self,
        package_name: Option<&str>,
        filter_by_classes: Option<&BTreeSet<String>>,
        user_id: i32,
        even_persistent: bool,
        full_stop: bool,
        do_it: bool,
    ) -> Result<bool, ActiveServicesError> {
        let _owner = self.inner.state.lock_owner();
        let matching = {
            let global = self.inner.state.lock();
            let matching = global
                .services
                .services
                .iter()
                .filter_map(|(_service_id, service)| {
                    if user_id != USER_ALL && service.user_id != user_id as u32 {
                        return None;
                    }
                    if let Some(package_name) = package_name {
                        if service.info.package_name != package_name {
                            return None;
                        }
                        if filter_by_classes.map_or(false, |classes| {
                            !classes.contains(service.name.class_name())
                        }) {
                            return None;
                        }
                    }
                    let persistent_process = service
                        .running_process
                        .as_ref()
                        .and_then(|process| global.processes.snapshot(process))
                        .map(|process| process.persistent)
                        .unwrap_or(false);
                    (even_persistent || !persistent_process).then(|| Arc::clone(service.oom))
                })
                .collect::<Vec<_>>();
            if matching.is_empty() {
                return Ok(false);
            }
            if !do_it {
                return Ok(true);
            }
            matching
        };
        let mut delayed_notification_cleanup = Vec::new();
        for record in matching {
            let notifications = self.inner.bring_down_service(record, true)?;
            if full_stop { delayed_notification_cleanup.extend(notifications); }
        }
        // `bringDownDisabledPackageServicesLocked(..., fullStop=true)` performs a second
        // notification cleanup pass on AMS's MainHandler after shutdown to close races with a
        // concurrent FGS post. Reuse that same Handler rather than introducing an owner thread.
        for event in delayed_notification_cleanup {
            self.inner.enqueue_foreground_event(event, 250, None);
        }
        Ok(true)
    }

    pub fn service_done_executing_start(
        &self,
        caller_process: &ProcessKey,
        service_token: &ServiceToken,
        start_id: i32,
        result: i32,
    ) -> Result<(), ActiveServicesError> {
        self.service_done_executing_start_internal(
            caller_process,
            None,
            service_token,
            start_id,
            result,
        )
    }

    pub fn service_done_executing_start_for_process(
        &self,
        caller_process: &ProcessSnapshot,
        service_token: &ServiceToken,
        start_id: i32,
        result: i32,
    ) -> Result<(), ActiveServicesError> {
        self.service_done_executing_start_internal(
            &caller_process.key,
            Some(caller_process),
            service_token,
            start_id,
            result,
        )
    }

    fn service_done_executing_start_internal(
        &self,
        caller_process: &ProcessKey,
        expected_process: Option<&ProcessSnapshot>,
        service_token: &ServiceToken,
        start_id: i32,
        result: i32,
    ) -> Result<(), ActiveServicesError> {
        let _owner = self.inner.state.lock_owner();
        let effects = {
            let mut global = self.inner.state.lock();
            if expected_process.map_or(false, |expected| {
                !process_snapshot_is_current_locked(&global, expected)
            }) {
                return Err(ActiveServicesError::CallerProcessMismatch);
            }
            let service_id = resolve_service_token_locked(&global.services, service_token)?;
            {
                let mut service = global
                    .services
                    .services
                    .get_mut(&service_id)
                    .ok_or_else(|| ActiveServicesError::UnknownService(service_token.clone()))?;
                if service.running_process.as_ref() != Some(caller_process) {
                    return Err(ActiveServicesError::CallerProcessMismatch);
                }
                service.call_start = true;
                match result {
                    START_STICKY_COMPATIBILITY | START_STICKY => {
                        remove_delivered_start(&mut service, start_id, false);
                        service.stop_if_killed = false;
                        if result == START_STICKY_COMPATIBILITY {
                            service.call_start = false;
                        }
                    }
                    START_NOT_STICKY => {
                        remove_delivered_start(&mut service, start_id, false);
                        if service.last_start_id == start_id {
                            service.stop_if_killed = true;
                        }
                    }
                    START_REDELIVER_INTENT => {
                        if let Some(start) = service
                            .delivered_starts
                            .iter_mut()
                            .find(|start| !start.task_removed && start.id == start_id)
                        {
                            start.delivery_count = 0;
                            start.done_executing_count =
                                start.done_executing_count.wrapping_add(1);
                            service.stop_if_killed = true;
                        }
                    }
                    START_TASK_REMOVED_COMPLETE => {
                        remove_delivered_start(&mut service, start_id, true);
                    }
                    other => return Err(ActiveServicesError::InvalidStartResult(other)),
                }
            }
            let in_destroying = global.services.destroying_services.contains(&service_id);
            service_done_executing_locked(&global.services.services.reference(&service_id).expect("selected ServiceRecord"),
                &mut global.services, in_destroying, in_destroying, false, 20)
        };
        self.inner.execute_effects(effects)?;
        Ok(())
    }

    pub fn service_done_executing_anonymous(
        &self,
        caller_process: &ProcessKey,
        service_token: &ServiceToken,
    ) -> Result<(), ActiveServicesError> {
        self.service_done_executing_anonymous_internal(caller_process, None, service_token)
    }

    pub fn service_done_executing_anonymous_for_process(
        &self,
        caller_process: &ProcessSnapshot,
        service_token: &ServiceToken,
    ) -> Result<(), ActiveServicesError> {
        self.service_done_executing_anonymous_internal(
            &caller_process.key,
            Some(caller_process),
            service_token,
        )
    }

    fn service_done_executing_anonymous_internal(
        &self,
        caller_process: &ProcessKey,
        expected_process: Option<&ProcessSnapshot>,
        service_token: &ServiceToken,
    ) -> Result<(), ActiveServicesError> {
        let _owner = self.inner.state.lock_owner();
        let effects = {
            let mut global = self.inner.state.lock();
            if expected_process.map_or(false, |expected| {
                !process_snapshot_is_current_locked(&global, expected)
            }) {
                return Err(ActiveServicesError::CallerProcessMismatch);
            }
            let service_id = resolve_service_token_locked(&global.services, service_token)?;
            let service = global
                .services
                .services
                .get(&service_id)
                .ok_or_else(|| ActiveServicesError::UnknownService(service_token.clone()))?;
            if service.running_process.as_ref() != Some(caller_process) {
                return Err(ActiveServicesError::CallerProcessMismatch);
            }
            let record = Arc::clone(service.oom);
            drop(service);
            let in_destroying = global.services.destroying_services.contains(&service_id);
            service_done_executing_locked(&record, &mut global.services, in_destroying, in_destroying, false, 20)
        };
        self.inner.execute_effects(effects)?;
        Ok(())
    }

    pub fn service_done_executing_stop(
        &self,
        caller_process: &ProcessKey,
        service_token: &ServiceToken,
    ) -> Result<(), ActiveServicesError> {
        self.service_done_executing_stop_internal(caller_process, None, service_token)
    }

    pub fn service_done_executing_stop_for_process(
        &self,
        caller_process: &ProcessSnapshot,
        service_token: &ServiceToken,
    ) -> Result<(), ActiveServicesError> {
        self.service_done_executing_stop_internal(
            &caller_process.key,
            Some(caller_process),
            service_token,
        )
    }

    fn service_done_executing_stop_internal(
        &self,
        caller_process: &ProcessKey,
        expected_process: Option<&ProcessSnapshot>,
        service_token: &ServiceToken,
    ) -> Result<(), ActiveServicesError> {
        let _owner = self.inner.state.lock_owner();
        let (service_id, service, in_destroying) = {
            let mut global = self.inner.state.lock();
            if expected_process.map_or(false, |expected| {
                !process_snapshot_is_current_locked(&global, expected)
            }) {
                return Err(ActiveServicesError::CallerProcessMismatch);
            }
            let service_id = resolve_service_token_locked(&global.services, service_token)?;
            let in_destroying = global.services.destroying_services.contains(&service_id);
            {
                let mut service = global
                    .services
                    .services
                    .get_mut(&service_id)
                    .ok_or_else(|| ActiveServicesError::UnknownService(service_token.clone()))?;
                if service.running_process.as_ref() != Some(caller_process) {
                    return Err(ActiveServicesError::CallerProcessMismatch);
                }
                // ActivityThread's STOP completion is the final nesting. Android repairs a
                // malformed count here so no orphaned executing-service entry can ANR forever.
                if in_destroying && service.execute_nesting != 1 {
                    service.execute_nesting = 1;
                }
            }
            (service_id, global.services.services.reference(&service_id)
                .expect("validated ServiceRecord disappeared"), in_destroying)
        };
        let _identity = BinderCallingIdentity::clear();
        self.inner.service_done_executing(&service, in_destroying, in_destroying, false, 20)?;
        if !in_destroying || service.fields().execute_nesting > 0 { return Ok(()); }
        {
            let mut global = self.inner.state.lock();
            if service.connections.is_empty() {
                global.services.destroying_services.remove(&service_id);
                remove_service_record_locked(&mut global.services, service_id);
            }
        }
        Ok(())
    }

    pub fn snapshot(&self, service: &ServiceToken) -> Option<ServiceSnapshot> {
        let global = self.inner.state.lock();
        let service_id = resolve_service_token_locked(&global.services, service).ok()?;
        service_snapshot(&global.services, service_id)
    }

    /// Original stopInBackgroundLocked's live reverse ServiceMap selection. A selected
    /// started service still needs the original app-start policy and stop/log suffix.
    pub fn stop_uid_services_in_background(&self, uid: i32,
        uid_state: &super::uid_observer::UidStateAuthority) -> Result<(), CallbackFailure> {
        let _owner = self.inner.state.lock_owner();
        let user = (uid / PER_USER_RANGE as i32) as u32;
        let count = self.inner.state.lock().services.service_maps.get(&user)
            .map_or(0, |map| map.by_instance_order.len());
        for index in (0..count).rev() {
            let record = {
                let state = self.inner.state.lock();
                let id = state.services.service_maps.get(&user)
                    .and_then(|map| map.by_instance_order.get(index)).ok_or_else(||
                        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                            "ServiceMap changed during stopInBackgroundLocked")))?;
                state.services.services.reference(id).ok_or_else(|| CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other, "ServiceMap record missing")))?
            };
            if record.application_uid != uid as u32 || !record.start_requested() { continue; }
            // Original getAppStartModeLOSP first returns NORMAL for pending-top or an
            // active, non-idle UID (alwaysRestrict/forcedStandby are both false here).
            if uid_state.is_pending_top_uid(uid) { continue; }
            let uid_record = uid_state.active_uid_record(uid)
                .map_err(CallbackFailure::new)?;
            if uid_record.as_ref().map_or(false, |uid| !uid.current_oom_state().idle) { continue; }
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "stopInBackgroundLocked started-service policy/log/stop suffix is not paired")));
        }
        Ok(())
    }

    /// Original foregroundServiceProcStateChangedLocked on its own retained census.
    pub fn foreground_service_uid_state_changed(&self, uid: &super::uid_observer::UidRecordHandle)
        -> Result<(), CallbackFailure> {
        let _owner = self.inner.state.lock_owner();
        let user = (uid.uid() / PER_USER_RANGE as i32) as u32;
        let mut changed = false;
        {
            let mut state = self.inner.state.lock();
            let Some(map) = state.services.service_maps.get_mut(&user) else { return Ok(()); };
            for app in map.active_foreground_apps.iter_mut().rev() {
                if app.uid != uid.uid() { continue; }
                if uid.current_process_state() <= super::process::PROCESS_STATE_TOP {
                    if !app.app_on_top { app.app_on_top = true; changed = true; }
                    app.shown_while_top = true;
                } else if app.app_on_top { app.app_on_top = false; changed = true; }
            }
        }
        if changed { self.inner.request_update_active_foreground_apps(user)?; }
        Ok(())
    }

    /// Updates the original ActiveServices screen flag and visibility clocks under the AMS monitor.
    pub fn update_screen_state_locked(&self, screen_on: bool) -> Result<(), CallbackFailure> {
        let _owner = self.inner.state.lock_owner();
        if self.inner.screen_on.swap(screen_on, Ordering::Relaxed) == screen_on || !screen_on {
            return Ok(());
        }
        let now = elapsed_realtime_millis();
        let mut state = self.inner.state.lock();
        for (_, map) in state.services.service_maps.iter_mut().rev() {
            for app in map.active_foreground_apps.iter_mut().rev() {
                if app.end_time == 0 {
                    if !app.shown_while_screen_on {
                        app.shown_while_screen_on = true;
                        app.start_visible_time = now;
                    }
                } else {
                    if !app.shown_while_screen_on && app.start_visible_time == app.start_time {
                        app.end_time = now;
                        app.start_visible_time = now;
                    }
                    return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                        "ActiveServices foregroundAppShownEnoughLocked for an exited service")));
                }
            }
        }
        Ok(())
    }

    /// Original stopAllForegroundServicesLocked first creates the user ServiceMap and
    /// walks its captured count with live valueAt reads, even when no FGS is selected.
    pub fn stop_all_foreground_services(&self, uid: i32, package: &str)
        -> Result<(), CallbackFailure> {
        let _owner = self.inner.state.lock_owner();
        let user = (uid / PER_USER_RANGE as i32) as u32;
        let count = {
            let mut state = self.inner.state.lock();
            let map = state.services.service_maps.entry(user)
                .or_insert_with(|| self.inner.new_service_map(user));
            map.by_instance_order.len()
        };
        for index in 0..count {
            let record = {
                let state = self.inner.state.lock();
                let id = state.services.service_maps.get(&user)
                    .and_then(|map| map.by_instance_order.get(index)).ok_or_else(||
                        CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                            "ServiceMap changed during stopAllForegroundServicesLocked")))?;
                state.services.services.reference(id).ok_or_else(|| CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other, "ServiceMap record missing")))?
            };
            if (record.application_uid == uid as u32 || record.fields().info.package_name == package)
                && record.is_foreground() {
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "FGS entering-reason/provisioning policy and foreground stop are not paired")));
            }
        }
        Ok(())
    }

    pub fn snapshot_by_component(
        &self,
        user_id: u32,
        component: &ComponentName,
    ) -> Option<ServiceSnapshot> {
        let global = self.inner.state.lock();
        let service_id = global
            .services
            .service_maps
            .get(&user_id)?
            .by_instance_name
            .get(component)?;
        service_snapshot(&global.services, *service_id)
    }

    pub fn drain_diagnostics(&self) -> Vec<ActiveServicesDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.inner.diagnostics))
    }
}

impl ActiveServicesInner {
    pub(crate) fn cached_app_state_tracker_for_process_start(&self)
        -> Option<Arc<AppStateTracker>> {
        lock_unpoisoned(&self.app_state_tracker).clone()
    }

    fn new_service_map(&self, user_id: u32) -> ServiceMap {
        #[cfg(target_os = "android")]
        let handler = unsafe {
            let dispatch = Arc::new(ServiceMapHandlerBinding {
                owner: self.self_reference.clone(), user_id,
            });
            let raw = native_framework::native_handler_runtime_owner::new_rust_message_handler_on_owned_queue(
                self.main_handler.queue().into_owned_native_handle(), false, dispatch);
            Handler::from_owned_native_handle(raw)
        };
        #[cfg(not(target_os = "android"))]
        let handler = {
            let _ = user_id;
            self.main_handler.create_handler(false, false)
        };
        ServiceMap {
            by_instance_name: BTreeMap::new(), by_instance_order: Vec::new(),
            by_intent: BTreeMap::new(), handler,
            starting_background: Vec::new(), delayed_starts: Vec::new(),
            active_foreground_apps: Vec::new(), active_foreground_apps_changed: false,
        }
    }

    fn request_update_active_foreground_apps(&self, user: u32)
        -> Result<(), CallbackFailure> {
        let handler = {
            let mut state = self.state.lock();
            let map = state.services.service_maps.get_mut(&user).expect("same ServiceMap");
            map.active_foreground_apps_changed = true;
            map.handler.clone()
        };
        #[cfg(target_os = "android")]
        unsafe {
            let source = self.self_reference.upgrade().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, "ActiveServices retired")))?;
            let raw = native_framework::native_handler_runtime_owner::handler_with_source_lease(
                handler.into_owned_native_handle(),
                native_framework::native_application_abi::SourceLease::Rust(source));
            let message = native_framework::native_message_client::Message::obtain();
            message.set_what(2);
            let _ = native_framework::native_message::send_to_handler_delayed(message.as_raw(), raw, 0)
                .map_err(|failure| CallbackFailure::from_owned_handle(failure))?;
            Ok(())
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = handler;
            Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "Host ActiveForegroundApps dispatcher is not paired")))
        }
    }

    fn increment_active_foreground_app(&self, record: &Arc<ServiceRecordOomReference>)
        -> Result<(), CallbackFailure> {
        let (user, package) = { let fields = record.fields();
            (fields.user_id, fields.info.package_name.clone()) };
        let existing = self.state.lock().services.service_maps.get(&user)
            .and_then(|map| map.active_foreground_apps.iter().position(|app| app.package == package));
        if existing.is_none() {
            let screen_on = self.screen_on.load(Ordering::Relaxed);
            let on_top = match record.running_record() {
                Some(process) => process.uid_record_for_oom()?.map_or(false, |uid|
                    uid.current_process_state() <= super::process::PROCESS_STATE_TOP),
                None => false,
            };
            let now = elapsed_realtime_millis();
            let mut state = self.state.lock();
            let map = state.services.service_maps.entry(user).or_insert_with(|| self.new_service_map(user));
            let hash = |text: &str| text.encode_utf16().fold(0_i32, |hash, unit|
                hash.wrapping_mul(31).wrapping_add(unit as i32));
            let index = map.active_foreground_apps.iter().position(|app|
                hash(&app.package) > hash(&package)).unwrap_or(map.active_foreground_apps.len());
            map.active_foreground_apps.insert(index, ActiveForegroundApp {
                package: package.clone(), uid: record.application_uid as i32,
                app_on_top: on_top, shown_while_top: on_top,
                shown_while_screen_on: screen_on,
                start_time: now, start_visible_time: now, end_time: 0, num_active: 0,
            });
            drop(state);
            self.request_update_active_foreground_apps(user)?;
        }
        let mut state = self.state.lock();
        let app = state.services.service_maps.get_mut(&user).expect("same ServiceMap")
            .active_foreground_apps.iter_mut().find(|app| app.package == package)
            .expect("same ActiveForegroundApp");
        app.num_active = app.num_active.wrapping_add(1);
        Ok(())
    }

    fn decrement_active_foreground_app(&self, record: &Arc<ServiceRecordOomReference>)
        -> Result<(), ActiveServicesError> {
        let (user, package) = { let fields = record.fields();
            (fields.user_id, fields.info.package_name.clone()) };
        let mut state = self.state.lock();
        let app = state.services.service_maps.get_mut(&user)
            .and_then(|map| map.active_foreground_apps.iter_mut().find(|app| app.package == package));
        if let Some(app) = app {
            app.num_active = app.num_active.wrapping_sub(1);
            if app.num_active <= 0 {
                app.end_time = elapsed_realtime_millis();
                // Do not remove an exited census record by looking at r.isForeground. The
                // original visibility-duration policy is a distinct, currently unpaired tail.
                return Err(ActiveServicesError::NotReady("foregroundAppShownEnoughLocked"));
            }
        }
        Ok(())
    }

    fn ensure_not_starting_background(&self, service: &Arc<ServiceRecordOomReference>)
        -> Result<(), ActiveServicesError> {
        let user_id = service.fields().user_id;
        let (handler, removed) = {
            let mut global = self.state.lock();
            let map = global.services.service_maps.get_mut(&user_id).expect("same ServiceMap");
            let removed = map.starting_background.iter().position(|candidate|
                candidate.same_allocation(service)).map(|index| map.starting_background.remove(index));
            (map.handler.clone(), removed)
        };
        if removed.is_some() {
            handler.remove_messages(3);
            #[cfg(target_os = "android")]
            unsafe {
                let source = native_framework::native_application_abi::SourceLease::Rust(
                    self.self_reference.upgrade().expect("live ServiceMap owner"));
                let raw = native_framework::native_handler_runtime_owner::handler_with_source_lease(
                    handler.into_owned_native_handle(), source);
                let message = native_framework::native_message_client::Message::obtain();
                message.set_what(3);
                // Original sendMessage ignores false; no extra immediate-send/error fallback.
                let _ = native_framework::native_message::send_to_handler_delayed(message.as_raw(), raw, 0)
                    .map_err(|failure| CallbackFailure::from_owned_handle(failure))
                    .map_err(ActiveServicesError::Original)?;
            }
            #[cfg(not(target_os = "android"))]
            return Err(ActiveServicesError::NotReady("Host ServiceMap background-start messages"));
        }
        drop(removed);
        let removed = {
            let mut global = self.state.lock();
            let map = global.services.service_maps.get_mut(&user_id).expect("same ServiceMap");
            map.delayed_starts.iter().position(|candidate| candidate.same_allocation(service))
                .map(|index| map.delayed_starts.remove(index))
        };
        drop(removed);
        Ok(())
    }

    fn update_num_foreground_services(&self) {
        let (count, processes) = self.state.lock().processes.num_foreground_services();
        NUM_FOREGROUND_SERVICES.store(count as u32 as u64 | ((processes as u32 as u64) << 32),
            Ordering::SeqCst);
    }
    fn bring_down_service_if_needed(&self, record: Arc<ServiceRecordOomReference>, enqueue_oom_adj: bool)
        -> Result<(), ActiveServicesError> {
        let _owner = self.state.lock_owner();
        let service_id = ServiceId(record.fields().stats_id);
        let needed = {
            let global = self.state.lock();
            record.needed()
                || global.services.pending_services.contains(&service_id)
        };
        if !needed { self.bring_down_service(record, enqueue_oom_adj)?; }
        Ok(())
    }

    fn bring_down_service(&self, service: Arc<ServiceRecordOomReference>, enqueue_oom_adj: bool)
        -> Result<Vec<ForegroundServiceEvent>, ActiveServicesError> {
        let _owner = self.state.lock_owner();
        let (component, effects) = {
            let mut row = service.fields();
            let effects = if is_short_foreground_service(&row) {
                clear_short_fgs_tracking_locked(&mut row)
            } else { Vec::new() };
            (row.name.clone(), effects)
        };
        self.execute_effects(effects)?;
        // Original bringDownServiceLocked visits reverse live groups and
        // forward live members. stopAssociation precedes this connection's
        // callback, and no Rust state borrow crosses either owner call.
        for group_index in (0..service.connection_group_count()).rev() {
            let connections = service.connections_at(group_index);
            let mut index = 0;
            while index < connections.len() {
                let connection = connections.get(index);
                connection.service_dead.store(true, Ordering::Relaxed);
                connection.stop_association().map_err(ActiveServicesError::Original)?;
                self.execute_effects(vec![ServiceEffect::Connected {
                    connection: connection.clone(),
                    live_failure_log: Some((connections.clone(), index)),
                    // The API-34 body passes r.name (not the computed alias).
                    component: component.clone(), endpoint: None, dead: true,
                }])?;
                index += 1;
            }
        }
        let mut oom_adjusted = false;
        if service.running_record().map_or(false, |app|
            app.application_thread_for_service().is_some()) {
            let count = service.fields().bindings.len();
            for index in (0..count).rev() {
                let binding = Arc::clone(&service.fields().bindings[index]);
                if !binding.fields().has_bound { continue; }
                // Original retained ibr is updated after bump/OOM, before the
                // transaction. Neither routing nor a field guard spans it.
                let result = (|| {
                    oom_adjusted |= self.bump_service_executing(&service, false, 5)?;
                    {
                        let mut fields = binding.fields();
                        fields.has_bound = false;
                        fields.requested = false;
                    }
                    let app = service.running_record();
                    self.service_callback_target(&service, app.as_ref())
                        .and_then(|(thread, token)| self.application_threads
                            .schedule_unbind_service(&thread, token, &binding.intent))
                        .map_err(ActiveServicesError::ApplicationThread)
                })();
                match result {
                    Ok(()) => {},
                    Err(error) => {
                        let error = Self::service_exception_for_catch(error)?;
                        self.log_service_callback_failure(&service, &error,
                            "Exception when unbinding service", true)?;
                        self.service_callback_process_gone(&service, enqueue_oom_adj)?;
                        break;
                    }
                }
            }
        }
        if service.fields().foreground_required {
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM, "ActivityManager",
                &format!("Bringing down service while still waiting for start foreground: {}",
                    service.diagnostic()));
        }
        let foreground_requirement = {
            let mut row = service.fields();
            if row.foreground_required {
                row.foreground_required = false;
                row.foreground_waiting = false;
                use super::app_profiler::ProcessStatsServiceTransition as Transition;
                row.track(Transition::Foreground, false);
                row.tracked_foreground = false;
                Some((row.name.clone(), row.info.package_name.clone(), row.info.uid,
                    row.foreground_timeout_token))
            } else { None }
        };
        if let Some((component, package_name, uid, token)) = foreground_requirement {
            self.execute_effects(vec![ServiceEffect::FinishForegroundAppOp {
                component: component.clone(), package_name, uid }])?;
            self.execute_effects(vec![ServiceEffect::CancelForegroundTimeout { token }])?;
            if let Some(app) = service.running_record() {
                self.execute_effects(vec![ServiceEffect::CrashForegroundServiceDidNotStart {
                    process: app.key().clone(), component }])?;
            }
        }
        service.fields().destroy_uptime_millis = uptime_millis();
        let id = service.id_for_process_services();
        let (user, instance, intent) = {
            let row = service.fields();
            (row.user_id, row.instance_name.clone(), row.intent_key.clone())
        };
        // Instance routing is removed first. A replaced object must be restored
        // before throwing; the retained ServiceRecord itself is never moved.
        let different = {
            let mut global = self.state.lock();
            let found = global.services.service_maps.get_mut(&user)
                .and_then(|map| map.by_instance_name.remove(&instance));
            if let Some(found) = found.filter(|found| *found != id) {
                global.services.service_maps.get_mut(&user).expect("same ServiceMap")
                    .by_instance_name.insert(instance, found);
                Some(global.services.services.reference(&found)
                    .expect("ServiceMap retains its canonical ServiceRecord"))
            } else {
                if let Some(map) = global.services.service_maps.get_mut(&user) {
                    map.by_instance_order.retain(|candidate| *candidate != id);
                    map.by_intent.remove(&intent);
                }
                None
            }
        };
        if let Some(found) = different {
            return Err(ActiveServicesError::Original(
                native_framework::native_throwable_sdk::illegal_state_message(Some(
                    &format!("Bringing down {} but actually running {}",
                        service.diagnostic(), found.diagnostic()).to_utf16_vec()))));
        }
        service.fields().total_restart_count = 0;
        let restart = {
            let mut global = self.state.lock();
            unschedule_service_restart_locked(&service, &mut global.services, id, 0, true)
        };
        self.execute_effects(restart.into_iter().collect())?;
        self.state.lock().services.pending_services.retain(|candidate| *candidate != id);
        let cancel = {
            let global = self.state.lock();
            if should_cancel_foreground_notification_locked(&service, &global.services, id) {
                let row = service.fields();
                Some(ServiceEffect::CancelForegroundNotification {
                    component: row.name.clone(), package_name: row.info.package_name.clone(),
                    uid: row.info.uid, user_id: row.user_id, notification_id: row.foreground_id })
            } else { None }
        };
        let notification_cleanup = cancel.as_ref().map(|effect| match effect {
            ServiceEffect::CancelForegroundNotification {
                component, package_name, uid, user_id, notification_id,
            } => ForegroundServiceEvent::CancelNotification {
                component: component.clone(), package_name: package_name.clone(),
                uid: *uid, user_id: *user_id, notification_id: *notification_id,
            },
            _ => unreachable!("foreground notification cancellation"),
        }).into_iter().collect();
        self.execute_effects(cancel.into_iter().collect())?;
        if service.is_foreground() {
            self.decrement_active_foreground_app(&service)?;
            let effects = {
                let mut global = self.state.lock();
                let mut row = service.fields();
                use super::app_profiler::ProcessStatsServiceTransition as Transition;
                row.track(Transition::Foreground, false);
                row.tracked_foreground = false;
                row.foreground_exit_uptime_millis = uptime_millis();
                let appop = ServiceEffect::FinishForegroundAppOp {
                    component: row.name.clone(), package_name: row.info.package_name.clone(),
                    uid: row.info.uid };
                drop(row);
                let mut effects = vec![appop];
                effects.extend(log_foreground_service_stopped_locked(&service,
                    &mut global.services, id));
                effects
            };
            self.execute_effects(effects)?;
        }
        let short = {
            let mut row = service.fields();
            let effects = clear_short_fgs_tracking_locked(&mut row);
            service.is_foreground.store(false, Ordering::Relaxed);
            row.foreground_id = 0;
            row.foreground_notification = None;
            service.foreground_service_type.store(FOREGROUND_SERVICE_TYPE_NONE, Ordering::Relaxed);
            row.foreground_start_op_active = false;
            row.allow_start_foreground = false;
            service.allow_while_in_use_permission_in_fgs.store(false, Ordering::Relaxed);
            row.delivered_starts.clear();
            row.pending_starts.clear();
            effects
        };
        self.execute_effects(short)?;
        let removed_delayed = {
            let mut global = self.state.lock();
            let map = global.services.service_maps.get_mut(&service.fields().user_id)
                .expect("same ServiceMap");
            map.delayed_starts.iter().position(|candidate| candidate.same_allocation(&service))
                .map(|index| map.delayed_starts.remove(index))
        };
        drop(removed_delayed);
        if let Some(app) = service.running_record() {
            let (uid, package, class) = {
                let fields = service.fields();
                (fields.info.uid as i32, fields.name.package_name().to_owned(),
                    fields.name.class_name().to_owned())
            };
            self.note_service_stop_launch(uid, &package, &class)?;
            app.stop_service(&service);
            self.update_bound_client_uids(&app)?;
            if service.fields().allowlist_manager { self.update_allowlist_manager(&app); }
            if app.application_thread_for_service().is_some() {
                self.update_service_lru(&app, false);
                self.update_service_foreground(&app, false)?;
                let result = (|| {
                    oom_adjusted |= self.bump_service_executing(&service, false,
                        if oom_adjusted { 0 } else { 19 })?;
                    self.state.lock().services.destroying_services.insert(Arc::clone(&service));
                    service.fields().destroying = true;
                    let target = service.running_record();
                    self.service_callback_target(&service, target.as_ref())
                        .and_then(|(thread, token)| self.application_threads
                            .schedule_stop_service(&thread, token))
                        .map_err(ActiveServicesError::ApplicationThread)
                })();
                if let Err(error) = result {
                    let error = Self::service_exception_for_catch(error)?;
                    self.log_service_callback_failure(&service, &error,
                        "Exception when destroying service", true)?;
                    self.service_callback_process_gone(&service, enqueue_oom_adj)?;
                }
            }
        }
        if !oom_adjusted {
            if let Some(app) = service.running_record() { self.oom_adjuster.enqueue_service_process(&app); }
            if !enqueue_oom_adj {
                self.oom_adjuster.update_pending_service_targets(19)
                    .map_err(ActiveServicesError::Original)?;
            }
        }
        service.fields().bindings.clear();
        service.fields().restarter_service = None;
        let tracker = {
            let row = service.fields();
            row.tracked_owner.then(|| (row.stats_id, row.info.clone(), row.execute_nesting == 0))
        };
        if let (Some((id, info, clear_owner)), Some(stats)) = (tracker, service.process_stats.as_ref()) {
            stats.service_brought_down(id, &info.package_name, info.uid, info.long_version_code,
                &info.process_name, info.component.class_name(), info.persistent, clear_owner)
                .map_err(ActiveServicesError::Original)?;
            let mut row = service.fields();
            row.tracked_started = false;
            row.tracked_bound = false;
            row.stats_bound_active = false;
            if clear_owner { row.tracked_owner = false; }
        }
        if service.running_record().is_none() && service.connections.is_empty() {
            let mut global = self.state.lock();
            global.services.destroying_services.remove(&id);
            let retired = remove_service_record_locked(&mut global.services, id);
            drop(global);
            drop(retired);
        }
        self.ensure_not_starting_background(&service)?;
        self.update_num_foreground_services();
        Ok(notification_cleanup)
    }

    fn keep_warming_for_service(&self, service: &ResolvedService, user_id: u32)
        -> Result<bool, ActiveServicesError> {
        let constants = lock_unpoisoned(&self.constants).clone()
            .ok_or(ActiveServicesError::NotReady("AMS Constants"))?;
        Ok(constants.keep_warming_services_contains(&service.component)
            && (self.users.current_user_id() == user_id
                || self.users.is_current_profile(user_id)
                || self.is_singleton_service(service)?))
    }
    fn foreground_service_api_event_sink(
        &self,
    ) -> Result<Arc<dyn ForegroundServiceApiEventSink>, ActiveServicesError> {
        lock_unpoisoned(&self.foreground_api_events)
            .clone()
            .ok_or(ActiveServicesError::NotReady(
                "D06 foreground-service Stats owner",
            ))
    }

    fn ensure_foreground_service_external_sources(&self) -> Result<(), ActiveServicesError> {
        self.foreground_notification_source().map_err(|_| {
            ActiveServicesError::NotReady("D06 foreground-service Notification owner")
        })?;
        self.foreground_service_api_event_sink()?;
        Ok(())
    }

    fn dispatch_foreground_service_api_events(&self, events: Vec<ForegroundServiceApiEvent>) {
        let sink = lock_unpoisoned(&self.foreground_api_events).clone();
        if let Some(sink) = sink {
            for event in events {
                sink.log_foreground_service_api_event(event);
            }
        }
    }

    fn foreground_notification_source(
        &self,
    ) -> Result<Arc<dyn ForegroundServiceNotificationSource>, String> {
        lock_unpoisoned(&self.foreground_notifications)
            .clone()
            .ok_or_else(|| "D06 foreground-service Notification owner is not attached".to_owned())
    }

    fn check_background_service_start(
        &self,
        request: &ServiceBackgroundStartRequest,
    ) -> Result<ServiceBackgroundStartMode, ActiveServicesError> {
        if request.calling_uid % PER_USER_RANGE < FIRST_APPLICATION_UID {
            return Ok(ServiceBackgroundStartMode::Normal);
        }
        let source = lock_unpoisoned(&self.background_restrictions)
            .clone()
            .ok_or(ActiveServicesError::NotReady(
                "D06 background-service restriction source",
            ))?;
        source
            .check_background_service_start(request)
            .map_err(ActiveServicesError::Package)
    }

    fn check_permission_review(
        &self,
        caller: &ServiceCaller,
        caller_foreground: bool,
        intent: &Intent,
        resolved: &ResolvedService,
        user_id: u32,
        binding_connection: Option<SpIBinder>,
    ) -> Result<(), ActiveServicesError> {
        let state = match lock_unpoisoned(&self.permission_review_state).clone() {
            Some(state) => state,
            None if caller.system => return Ok(()),
            None => {
                return Err(ActiveServicesError::NotReady(
                    "D02 permission-review state source",
                ))
            }
        };
        if !state
            .is_permissions_review_required(resolved.uid, resolved.target_sdk_version)
            .map_err(ActiveServicesError::Package)?
        {
            return Ok(());
        }
        if caller_foreground {
            if binding_connection.is_some() {
                // API-34 retains the ConnectionRecord and gives D04 a RemoteCallback which later
                // either brings up this exact pending bind or unbinds it. Until that typed return
                // edge is composed, do not launch UI and pretend the original bind can resume.
                return Err(ActiveServicesError::NotReady(
                    "D04 binding permission-review completion route",
                ));
            }
            let launcher = lock_unpoisoned(&self.permission_review_launcher)
                .clone()
                .ok_or(ActiveServicesError::NotReady(
                    "D04 permission-review launcher",
                ))?;
            let _identity = BinderCallingIdentity::clear();
            launcher
                .request_review(ServicePermissionReviewRequest {
                    caller: caller.clone(),
                    intent: intent.clone(),
                    service: resolved.component.clone(),
                    service_uid: resolved.uid,
                    service_target_sdk_version: resolved.target_sdk_version,
                    user_id,
                    binding_connection,
                })
                .map_err(ActiveServicesError::Package)?;
        }
        Err(ActiveServicesError::PermissionReviewRequired(
            resolved.component.clone(),
        ))
    }

    fn enforce_binding_flag_permissions(
        &self,
        caller: &ServiceCaller,
        flags: u64,
    ) -> Result<(), ActiveServicesError> {
        let required = [
            (BIND_TREAT_LIKE_ACTIVITY, MANAGE_ACTIVITY_TASKS_PERMISSION),
            (
                BIND_ALLOW_BACKGROUND_ACTIVITY_STARTS,
                START_ACTIVITIES_FROM_BACKGROUND_PERMISSION,
            ),
            (
                BIND_ALLOW_FOREGROUND_SERVICE_STARTS_FROM_BACKGROUND,
                START_FOREGROUND_SERVICES_FROM_BACKGROUND_PERMISSION,
            ),
        ];
        for (flag, permission) in required {
            if flags & flag != 0
                && !self
                    .permission
                    .check_uid_permission(permission, caller.uid)
                    .map_err(ActiveServicesError::Package)?
            {
                return Err(ActiveServicesError::PermissionDenied(permission.to_owned()));
            }
        }
        Ok(())
    }

    fn change_enabled(&self, change_id: i64, uid: u32) -> Result<bool, ActiveServicesError> {
        self.compat
            .is_change_enabled_for_uid(change_id, uid)
            .map_err(ActiveServicesError::Package)
    }

    fn fgs_while_in_use_allowed(
        &self,
        caller: &ServiceCaller,
        background_start_privileges: &BackgroundStartPrivileges,
    ) -> Result<bool, ActiveServicesError> {
        if !self.config.background_fgs_start_restriction_enabled {
            return Ok(true);
        }
        let app_id = caller.uid % PER_USER_RANGE;
        if matches!(
            app_id,
            ROOT_APP_ID | SYSTEM_APP_ID | NFC_APP_ID | SHELL_APP_ID
        ) {
            return Ok(true);
        }
        if self
            .uid_state
            .uid_process_state(caller.uid)
            .map_err(ActiveServicesError::Package)?
            <= PROCESS_STATE_TOP
        {
            return Ok(true);
        }
        if background_start_privileges.allows_background_activity_starts() {
            return Ok(true);
        }
        if self
            .uid_state
            .is_temp_allowlisted_for_fgs_while_in_use(caller.uid)
            .map_err(ActiveServicesError::Package)?
        {
            return Ok(true);
        }
        self.permission
            .check_uid_permission(START_ACTIVITIES_FROM_BACKGROUND_PERMISSION, caller.uid)
            .map_err(ActiveServicesError::Package)
    }

    fn foreground_service_allowed_in_background_restricted(
        &self, process: &ProcessSnapshot,
    ) -> Result<bool, ActiveServicesError> {
        // Original ProcessRecord ApplicationInfo package, not a caller-supplied package.
        if self.package.is_device_provisioning_package(&process.package_name)
            .map_err(ActiveServicesError::Package)? {
            return Ok(true);
        }
        Ok(background_restricted_process_allows_fgs(&process.process_state))
    }

    fn temp_allowed_by_alarm_clock(&self, uid: u32) -> Result<bool, ActiveServicesError> {
        let source = lock_unpoisoned(&self.device_idle_allowlist).clone()
            .ok_or(ActiveServicesError::NotReady("AMS FGS temp allowlist not attached"))?;
        // Original live item/expiry semantics, not merely membership or a cached boolean.
        Ok(source.fgs_start_allowlist_item(uid)
            .map_or(false, |item| item.reason_code == 301))
    }

    fn fgs_start_allowed_without_bindings(
        &self,
        caller: &ServiceCaller,
        background_start_privileges: &BackgroundStartPrivileges,
        allow_while_in_use: bool,
    ) -> Result<bool, ActiveServicesError> {
        if !self.config.background_fgs_start_restriction_enabled || allow_while_in_use {
            return Ok(true);
        }
        let proc_state = self
            .uid_state
            .uid_process_state(caller.uid)
            .map_err(ActiveServicesError::Package)?;
        if proc_state <= PROCESS_STATE_BOUND_TOP {
            return Ok(true);
        }
        let capability = self
            .uid_state
            .uid_process_capability(caller.uid)
            .map_err(ActiveServicesError::Package)?;
        if capability & PROCESS_CAPABILITY_BFSL != 0
            && proc_state <= PROCESS_STATE_BOUND_FOREGROUND_SERVICE
        {
            return Ok(true);
        }
        if self
            .permission
            .check_uid_permission(
                START_FOREGROUND_SERVICES_FROM_BACKGROUND_PERMISSION,
                caller.uid,
            )
            .map_err(ActiveServicesError::Package)?
        {
            return Ok(true);
        }
        if lock_unpoisoned(&self.device_idle_allowlist)
            .as_ref()
            .map_or(false, |source| {
                source.fgs_start_allowlist_item(caller.uid).is_some()
            })
        {
            return Ok(true);
        }
        Ok(background_start_privileges.allows_background_fgs_starts())
    }

    fn binding_client_can_start_fgs_locked(
        &self,
        global: &ActivityManagerState,
        calling_uid: u32,
    ) -> Result<bool, ActiveServicesError> {
        let clients = global
            .services
            .services
            .values()
            .filter(|service| service.info.uid == calling_uid)
            .flat_map(|service| service.oom.connections.ids().into_iter())
            .filter_map(|connection_id| global.services.connections.get(&connection_id))
            .map(|connection| {
                (
                    connection.client.clone(),
                    connection.client_uid,
                    connection.client_package_name.clone(),
                )
            })
            .collect::<Vec<_>>();
        let mut checked_uids = BTreeSet::new();
        for (client_key, client_uid, client_package_name) in clients {
            if client_uid == calling_uid || !checked_uids.insert(client_uid) {
                continue;
            }
            let Some(process) = global.processes.snapshot(&client_key) else {
                continue;
            };
            if process.persistent || !process.attached {
                continue;
            }
            let caller = ServiceCaller {
                pid: process.pid,
                uid: client_uid,
                process: Some(client_key),
                package_name: client_package_name,
                user_id: i32::try_from(process.user_id).unwrap_or(-1),
                system: false,
            };
            let privileges = BackgroundStartPrivileges::None;
            let allow_while_in_use = self.fgs_while_in_use_allowed(&caller, &privileges)?;
            if self.fgs_start_allowed_without_bindings(&caller, &privileges, allow_while_in_use)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn fgs_restriction_locked(
        &self,
        global: &ActivityManagerState,
        caller: &ServiceCaller,
        background_start_privileges: &BackgroundStartPrivileges,
    ) -> Result<(bool, bool), ActiveServicesError> {
        let allow_while_in_use =
            self.fgs_while_in_use_allowed(caller, background_start_privileges)?;
        let mut allow_start = self.fgs_start_allowed_without_bindings(
            caller,
            background_start_privileges,
            allow_while_in_use,
        )?;
        if !allow_start {
            allow_start = self.binding_client_can_start_fgs_locked(global, caller.uid)?;
        }
        Ok((allow_while_in_use, allow_start))
    }

    fn fgs_bg_restriction_enabled(
        &self,
        service_uid: u32,
        calling_uid: u32,
    ) -> Result<bool, ActiveServicesError> {
        if !self.config.fgs_start_restriction_enabled
            || !self.change_enabled(FGS_BG_START_RESTRICTION_CHANGE_ID, service_uid)?
        {
            return Ok(false);
        }
        Ok(!self.config.fgs_start_restriction_check_caller_target_sdk
            || self.change_enabled(FGS_BG_START_RESTRICTION_CHANGE_ID, calling_uid)?)
    }

    fn validate_sdk_sandbox_identity(
        &self,
        identity: &SdkSandboxServiceIdentity,
        resolved: &ResolvedService,
        user_id: u32,
        require_package_ownership: bool,
    ) -> Result<(), ActiveServicesError> {
        self.validate_sdk_sandbox_selector(&identity.selector(), user_id)?;
        if identity.client_process.uid != identity.client_uid
            || identity.client_pid <= 0
            || identity.client_start_seq == 0
        {
            return Err(ActiveServicesError::InvalidSdkSandboxIdentity(
                "client ProcessRecord does not match the SDK-sandbox client UID".to_owned(),
            ));
        }
        if resolved.is_isolated() {
            return Err(ActiveServicesError::InvalidSdkSandboxIdentity(format!(
                "SDK sandbox service {} may not also be isolated",
                resolved.component
            )));
        }
        if require_package_ownership {
            let allowed = self
                .appops
                .check_package(identity.client_uid, &identity.client_package_name)
                .map_err(|error| {
                    ActiveServicesError::AppOpDenied(format!(
                        "checkPackage({}, {:?}) failed: {error}",
                        identity.client_uid, identity.client_package_name
                    ))
                })?;
            if !allowed {
                return Err(ActiveServicesError::CallerPackageMismatch(
                    identity.client_package_name.clone(),
                ));
            }
        }
        Ok(())
    }

    fn validate_sdk_sandbox_client_locked(
        &self,
        global: &ActivityManagerState,
        identity: &SdkSandboxServiceIdentity,
    ) -> Result<(), ActiveServicesError> {
        let current = global.processes.snapshot(&identity.client_process);
        if !current.map_or(false, |current| {
            current.attached
                && current.package_uid == identity.client_uid
                && current.pid == identity.client_pid
                && current.start_seq == identity.client_start_seq
                && current.application_thread.as_ref() == Some(&identity.client_application_thread)
        }) {
            return Err(ActiveServicesError::InvalidSdkSandboxIdentity(
                "SDK-sandbox client process generation is no longer attached".to_owned(),
            ));
        }
        Ok(())
    }

    fn validate_sdk_sandbox_selector(
        &self,
        selector: &SdkSandboxServiceSelector,
        user_id: u32,
    ) -> Result<(), ActiveServicesError> {
        let client_app_id = selector.client_uid % PER_USER_RANGE;
        let sandbox_app_id = selector.sandbox_uid % PER_USER_RANGE;
        if !(FIRST_APPLICATION_UID..=LAST_APPLICATION_UID).contains(&client_app_id)
            || !(FIRST_SDK_SANDBOX_UID..=LAST_SDK_SANDBOX_UID).contains(&sandbox_app_id)
            || selector.client_uid.checked_add(FIRST_APPLICATION_UID) != Some(selector.sandbox_uid)
            || selector.client_uid / PER_USER_RANGE != user_id
            || selector.sandbox_uid / PER_USER_RANGE != user_id
            || selector.client_package_name.is_empty()
            || selector.process_name.is_empty()
        {
            return Err(ActiveServicesError::InvalidSdkSandboxIdentity(
                "client UID, sandbox UID, process name and user do not form one SDK sandbox"
                    .to_owned(),
            ));
        }
        Ok(())
    }

    fn enforce_fgs_type_permissions(
        &self, foreground_service_type: u32, original_start_type: i32,
        info: &ResolvedService, process: &ProcessSnapshot, allow_while_in_use: bool,
    ) -> Result<(), ActiveServicesError> {
        // Policy and mutable flags/custom permissions belong to the shared Framework owner.
        // No AMS-local permission table or early compat shortcut may replace it.
        let source = lock_unpoisoned(&self.fgs_type_context).clone()
            .ok_or(ActiveServicesError::NotReady("FGS original Context operation attachment"))?;
        let fallback = if foreground_service_type & FOREGROUND_SERVICE_TYPE_SPECIAL_USE != 0 {
            FOREGROUND_SERVICE_TYPE_SPECIAL_USE as i32
        } else { 0 };
        let mut remaining = foreground_service_type;
        loop {
            let kind = if remaining == 0 { 0 } else { 1_u32 << (31 - remaining.leading_zeros()) };
            remaining &= !kind;
            let policy = native_framework::native_fgs_type_policy_client::check(source.as_ref(),
                native_framework::native_fgs_type_policy_client::Caller {
                    uid: process.key.uid as i32, pid: process.pid,
                    package: &info.package_name, allow_while_in_use,
                }, kind as i32, fallback).map_err(ActiveServicesError::Package)?;
            match policy.code {
                3 if original_start_type == FOREGROUND_SERVICE_TYPE_MANIFEST && kind == 0 =>
                    return Err(ActiveServicesError::MissingForegroundServiceType),
                3 => return Err(ActiveServicesError::InvalidForegroundServiceTypeValue(kind as i32)),
                5 => return Err(ActiveServicesError::ForegroundServiceTypePermissionDenied {
                    foreground_service_type: kind, required_permissions: policy.permissions,
                }),
                2 | 4 => {
                    // Original wtfQuiet + warning delivery remains to be connected with the
                    // actual ProcessRecord diagnostics; do not silently report permissive OK.
                    return Err(ActiveServicesError::NotReady("FGS policy wtfQuiet/warning diagnostics"));
                }
                1 => {}
                _ => unreachable!("Framework FGS check result"),
            }
            if remaining == 0 { break; }
        }
        Ok(())
    }

    fn resolve_checked(
        &self,
        caller: &ServiceCaller,
        intent: &Intent,
        allow_instant: bool,
        with_calling_package: bool,
    ) -> Result<(u32, ResolvedService), ActiveServicesError> {
        if !self
            .package
            .package_belongs_to_uid(&caller.package_name, caller.uid)
            .map_err(ActiveServicesError::Package)?
        {
            return Err(ActiveServicesError::CallerPackageMismatch(
                caller.package_name.clone(),
            ));
        }
        let allow_mode = if with_calling_package
            && intent
                .component
                .as_ref()
                .map(|component| component.package_name())
                == Some(caller.package_name.as_str())
        {
            IncomingUserMode::ProfilesOrNonFull
        } else {
            IncomingUserMode::NonFullInProfile
        };
        let user_id = self
            .users
            .handle_incoming_user(
                caller.pid,
                caller.uid,
                caller.user_id,
                allow_mode,
                &caller.package_name,
            )
            .map_err(ActiveServicesError::User)?;
        let mut resolved = self
            .package
            .resolve_service(intent, user_id, caller.uid, allow_instant)
            .map_err(ActiveServicesError::Package)?
            .ok_or(ActiveServicesError::ServiceNotFound)?;
        let mut user_id = user_id;
        if user_id > 0
            && self.is_singleton_service(&resolved)?
            && self.is_valid_singleton_call(caller.uid, resolved.uid)?
        {
            user_id = 0;
            resolved = self
                .package
                .resolve_service(intent, user_id, caller.uid, allow_instant)
                .map_err(ActiveServicesError::Package)?
                .ok_or(ActiveServicesError::ServiceNotFound)?;
        }
        if !self
            .associations
            .is_association_allowed(
                &caller.package_name,
                caller.uid,
                &resolved.package_name,
                resolved.uid,
            )
            .map_err(ActiveServicesError::Package)?
        {
            return Err(ActiveServicesError::AssociationDenied);
        }
        if !self
            .associations
            .firewall_allows(
                &resolved.component,
                intent,
                caller.pid,
                caller.uid,
                resolved.uid,
            )
            .map_err(ActiveServicesError::Original)?
        {
            return Err(ActiveServicesError::FirewallDenied);
        }
        if !self
            .permission
            .check_component_permission(
                resolved.permission.as_deref(),
                caller.pid,
                caller.uid,
                resolved.uid,
                resolved.exported,
            )
            .map_err(ActiveServicesError::Package)?
        {
            return if resolved.exported {
                Err(ActiveServicesError::PermissionDenied(
                    resolved.permission.unwrap_or_default(),
                ))
            } else {
                Err(ActiveServicesError::NotExported {
                    owning_uid: resolved.uid,
                })
            };
        }
        if with_calling_package {
            if let Some(permission) = resolved.permission.as_deref() {
                if !self
                    .appops
                    .is_permission_operation_allowed(permission, caller.uid, &caller.package_name)
                    .map_err(ActiveServicesError::Package)?
                {
                    return Err(ActiveServicesError::AppOpDenied(permission.to_owned()));
                }
            }
        }
        Ok((user_id, resolved))
    }

    fn is_singleton_service(
        &self,
        resolved: &ResolvedService,
    ) -> Result<bool, ActiveServicesError> {
        let app_id = resolved.uid % PER_USER_RANGE;
        let single_user = resolved.service_flags & SERVICE_FLAG_SINGLE_USER != 0;
        if app_id >= FIRST_APPLICATION_UID {
            if !single_user {
                return Ok(false);
            }
            if !self
                .permission
                .check_uid_permission(INTERACT_ACROSS_USERS, resolved.uid)
                .map_err(ActiveServicesError::Package)?
            {
                return Err(ActiveServicesError::SingleUserPermissionDenied(
                    resolved.component.clone(),
                ));
            }
            return Ok(true);
        }
        if resolved.process_name == "system" {
            return Ok(true);
        }
        Ok(single_user && (app_id == PHONE_APP_ID || resolved.persistent))
    }

    fn is_valid_singleton_call(
        &self,
        calling_uid: u32,
        component_uid: u32,
    ) -> Result<bool, ActiveServicesError> {
        let component_app_id = component_uid % PER_USER_RANGE;
        Ok(calling_uid % PER_USER_RANGE == component_app_id
            || component_app_id == SYSTEM_APP_ID
            || component_app_id == PHONE_APP_ID
            || self
                .permission
                .check_uid_permission(INTERACT_ACROSS_USERS_FULL, component_uid)
                .map_err(ActiveServicesError::Package)?)
    }

    fn unstop_package(&self, package_name: &str, user_id: u32)
        -> Result<(), ActiveServicesError> {
        match self.package.set_package_stopped_state_for_service(package_name, false, user_id) {
            Ok(()) => Ok(()),
            Err(ServicePackageStoppedStateError::IllegalArgument(message)) => {
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::SYSTEM, "ActivityManager",
                    &format!("Failed trying to unstop package {package_name}: java.lang.IllegalArgumentException: {message}"));
                lock_unpoisoned(&self.diagnostics).push(
                    ActiveServicesDiagnostic::PackageUnstopFailed {
                        package_name: package_name.to_owned(), user_id, message,
                    });
                Ok(())
            }
            Err(ServicePackageStoppedStateError::Original(failure)) => {
                if !native_framework::native_throwable_sdk::has_catch_membership(
                    &failure, native_throwable_text_abi::CatchMembership::IllegalArgument)
                {
                    return Err(ActiveServicesError::Original(failure));
                }
                let suffix = native_framework::native_throwable_sdk::callback_failure_to_string(
                    &failure).map_err(ActiveServicesError::Original)?;
                let mut message = format!("Failed trying to unstop package {package_name}: ")
                    .to_utf16_vec();
                message.extend(&suffix);
                native_framework::native_log_println::println_buffer(
                    native_framework::native_log_output::SYSTEM, 5,
                    &"ActivityManager".to_utf16_vec(), &message);
                lock_unpoisoned(&self.diagnostics).push(
                    ActiveServicesDiagnostic::PackageUnstopFailed {
                        package_name: package_name.to_owned(), user_id,
                        message: String::from_utf16_lossy(&suffix),
                    });
                Ok(())
            }
        }
    }

    fn validate_caller_locked(
        &self,
        global: &ActivityManagerState,
        caller: &ServiceCaller,
        required: bool,
    ) -> Result<ProcessSnapshot, ActiveServicesError> {
        let Some(key) = caller.process.as_ref() else {
            if required || !caller.system {
                return Err(ActiveServicesError::CallerProcessMissing);
            }
            return Ok(ProcessSnapshot {
                key: ProcessKey::new("system", caller.uid),
                // This existing non-record caller carrier has no ApplicationInfo authority.
                application_info_flags: None,
                package_name: caller.package_name.clone(),
                package_names: vec![caller.package_name.clone()],
                package_uid: caller.uid,
                launch_package_generation: 0,
                user_id: u32::try_from(caller.user_id).unwrap_or_default(),
                target_sdk_version: 34,
                // This synthetic system caller is not a launch/attach ProcessRecord and can never
                // be used as a bindApplication image projection.
                selected_isa: None,
                disabled_compat_changes: None,
                pid: caller.pid,
                start_seq: 0,
                pending_start: false,
                attached: true,
                pending_finish_attach: false,
                application_thread: None,
                persistent: true,
                isolated: false,
                sdk_sandbox: false,
                using_wrapper: false,
                killed_by_am: false,
                debugging: false,
                in_full_backup: false,
                set_sched_group: super::process::SCHED_GROUP_DEFAULT,
                process_state: super::process::ProcessStateSnapshot {
                    current_scheduling_group: super::process::SCHED_GROUP_DEFAULT,
                    set_sched_group: super::process::SCHED_GROUP_DEFAULT,
                    ..super::process::ProcessStateSnapshot::default()
                },
                hosting: HostingRecord::new(HostingType::Other, None),
                background_start_privileges:
                    super::background_start::BackgroundStartPrivileges::None,
                error_state: super::process::ProcessErrorStateSnapshot::default(),
            });
        };
        let process = global
            .processes
            .snapshot(key)
            .ok_or(ActiveServicesError::CallerProcessMissing)?;
        if process.pid != caller.pid || process.key.uid != caller.uid || !process.attached {
            return Err(ActiveServicesError::CallerProcessMismatch);
        }
        Ok(process)
    }

    fn process_finished_attach(
        &self,
        shared: &SharedActivityManagerState,
        process: &ProcessSnapshot,
        process_record: &ProcessServiceReference,
    ) -> Result<bool, ActiveServicesError> {
        if !process.attached || process.application_thread.is_none() {
            return Ok(false);
        }
        let tracker = {
            let mut slot = lock_unpoisoned(&self.app_state_tracker);
            if slot.is_none() {
                *slot = app_state_tracker();
            }
            slot.clone()
        };
        process_record.set_background_restricted(tracker.map_or(false, |tracker|
            tracker.is_app_background_restricted(process.key.uid as i32, &process.package_name)));
        // ActiveServices.attachApplicationLocked walks the live pending list.
        // Do not prepare another ServiceRecord before this one's owner calls
        // complete: those calls can reenter AMS and change the pending work.
        let mut index = 0;
        let mut did_something = false;
        loop {
            let (service, execute_foreground) = {
                let mut global = shared.lock();
                let Some(&service_id) = global.services.pending_services.get(index) else {
                    break;
                };
                let matches = global.services.services.get(&service_id)
                    .map_or(false, |service| service.process == process.key);
                if !matches {
                    index += 1;
                    continue;
                }
                global.services.pending_services.remove(index);
                let execute_foreground = global.services.services.get(&service_id).expect("pending ServiceRecord")
                    .created_from_foreground;
                (global.services.services.reference(&service_id).expect("pending ServiceRecord"), execute_foreground)
            };
            self.add_service_package(&service, process_record)?;
            let result = {
                let _trace = ServiceOperationTrace::begin("realStartServiceLocked", &service);
                self.real_start_service(&service, process, process_record.clone(), execute_foreground)
            };
            if let Err(error) = result {
                if let ActiveServicesError::ApplicationThread(failure @ (
                    ApplicationThreadCallError::DeadObject(_)
                    | ApplicationThreadCallError::Remote(_)
                    | ApplicationThreadCallError::OriginalDeadObject(_)
                    | ApplicationThreadCallError::OriginalRemote(_)
                    | ApplicationThreadCallError::TransactionTooLarge(_)
                    | ApplicationThreadCallError::OriginalTransactionTooLarge(_))) = &error {
                    self.log_start_service_remote_failure(&service, failure.clone(),
                        "Exception in new application when starting service")?;
                }
                return Err(error);
            }
            did_something = true;
            self.bring_down_service_if_needed(service, true)?;
            self.oom_adjuster.update_pending_service_targets(6)
                .map_err(ActiveServicesError::Original)?;
        }

        let handler = lock_unpoisoned(&self.restart_events).as_ref()
            .expect("original AMS Handler assigned during ActiveServices construction")
            .handler().clone();
        let mut did_immediate_restart = false;
        let mut index = 0;
        loop {
            let service = {
                let global = shared.lock();
                let Some(id) = global.services.restarting_services.get(index) else { break; };
                global.services.services.reference(id).expect("restarting ServiceRecord")
            };
            index += 1;
            if service.fields().process != process.key { continue; }
            let token = {
                let fields = service.fields();
                fields.restart_token
            };
            handler.remove_callbacks(token, None);
            let dispatcher = Arc::new(RestartMessageDispatcher {
                owner: self.self_reference.upgrade().expect("live ServiceRestarter owner"),
                _restarter: service.clone(),
            });
            // Original post ignores false and retains the same Runnable identity.
            let _ = handler.typed(dispatcher).send(RestartEvent {
                service: service.id_for_process_services(), record: service,
                scheduling_uptime_millis: 0, reason: "",
            }, MessageOptions { callback_token: Some(token), ..MessageOptions::default() });
            did_immediate_restart = true;
        }
        if did_immediate_restart {
            let dispatcher = Arc::new(RestartRescheduleDispatcher {
                owner: self.self_reference.upgrade().expect("live ActiveServices owner"),
            });
            let _ = handler.typed(dispatcher).send((), MessageOptions {
                callback_token: Some(CallbackToken::new()), ..MessageOptions::default()
            });
        }
        Ok(did_something)
    }

    fn update_parent_process_background_start_privileges(&self,
        record: &Arc<ServiceRecordOomReference>) -> Result<(), ActiveServicesError> {
        let Some(app) = record.running_record() else { return Ok(()); };
        let privileges = record.background_privileges_with_exclusive_token();
        if privileges.allows_any() {
            app.add_service_background_start_privileges(record, privileges)
                .map_err(ActiveServicesError::Original)
        } else {
            app.remove_service_background_start_privileges(record);
            Ok(())
        }
    }

    fn set_allowed_background_starts_by_binding(&self,
        record: &Arc<ServiceRecordOomReference>, allowed: bool)
        -> Result<(), ActiveServicesError> {
        record.fields().allowed_bg_activity_starts_by_binding = allowed;
        self.update_parent_process_background_start_privileges(record)
    }

    fn update_allowed_background_starts_by_binding(&self,
        record: &Arc<ServiceRecordOomReference>) -> Result<(), ActiveServicesError> {
        let mut allowed = false;
        for index in (0..record.connection_group_count()).rev() {
            let list = record.connections_at(index);
            let mut connection_index = 0;
            while connection_index < list.len() {
                if list.get(connection_index).flags & BIND_ALLOW_BACKGROUND_ACTIVITY_STARTS != 0 {
                    allowed = true;
                    break;
                }
                connection_index += 1;
            }
            if allowed { break; }
        }
        self.set_allowed_background_starts_by_binding(record, allowed)
    }

    fn set_service_process(&self, record: &Arc<ServiceRecordOomReference>,
        process: Option<ProcessServiceReference>) -> Result<(), ActiveServicesError> {
        let _owner = self.state.lock_owner();
        if let Some(app) = process.as_ref() {
            let previous_allowed = lock_unpoisoned(&record.allowed_start_root).clone();
            if let Some(previous) = previous_allowed.as_ref().filter(|old| !old.same_record(app)) {
                previous.remove_service_background_start_privileges(record);
                let token = record.fields().cleanup_bg_activity_starts_by_start_callback;
                if let Some(token) = token {
                    let handler = lock_unpoisoned(&self.timeout_events).as_ref()
                        .expect("original AMS Handler is assigned during ActiveServices construction")
                        .handler().clone();
                    handler.remove_callbacks(token, None);
                }
            }
            let old_allowed = {
                let mut fields = record.fields();
                let next = fields.background_privileges_by_start_merged.allows_any().then(|| app.clone());
                fields.app_allowing_bg_activity_starts_by_start = next.as_ref()
                    .map(ProcessServiceReference::resident_binding);
                std::mem::replace(&mut *lock_unpoisoned(&record.allowed_start_root), next)
            };
            drop(old_allowed);
            let privileges = record.background_privileges_with_exclusive_token();
            if privileges.allows_any() {
                app.add_service_background_start_privileges(record, privileges)
                    .map_err(ActiveServicesError::Original)?;
            } else { app.remove_service_background_start_privileges(record); }
        }
        let old_app = record.running_record();
        if let Some(old_app) = old_app.as_ref().filter(|old|
            !process.as_ref().map_or(false, |new| old.same_record(new))) {
            if !record.fields().background_privileges_by_start_merged.allows_any() {
                old_app.remove_service_background_start_privileges(record);
            }
            self.update_bound_client_uids(old_app)?;
            old_app.update_hosting_component_type_for_bindings();
        }
        let previous = {
            let mut fields = record.fields();
            fields.running_process = process.as_ref().map(|app| app.key().clone());
            fields.application_thread = process.as_ref().and_then(|app| app.application_thread_for_service());
            *lock_unpoisoned(&record.running_record) = process.as_ref()
                .map(ProcessServiceReference::resident_binding);
            std::mem::replace(&mut *lock_unpoisoned(&record.running_root), process.clone())
        };
        record.update_process_state_on_request();
        if let Some(app) = process.as_ref() {
            let service_id = record.id_for_process_services();
            let pending = {
                let mut fields = record.fields();
                if fields.pending_connection_group > 0 {
                    let value = (fields.pending_connection_group, fields.pending_connection_importance);
                    app.set_connection_group(service_id, value.0, value.1);
                    fields.pending_connection_group = 0;
                    fields.pending_connection_importance = 0;
                    Some(value)
                } else { None }
            };
            if let Some((group, importance)) = pending {
                self.state.lock().services.connection_groups_by_process.insert(app.key().clone(),
                    ProcessConnectionGroup { connection_service: service_id, group, importance });
            }
        }
        // Original captured outer count/reverse groups and each retained live forward list.
        for index in (0..record.connection_group_count()).rev() {
            let list = record.connections_at(index);
            let mut connection_index = 0;
            while connection_index < list.len() {
                let connection = list.get(connection_index);
                if process.is_some() {
                    connection.start_association_if_needed().map_err(ActiveServicesError::Original)?;
                } else { connection.stop_association().map_err(ActiveServicesError::Original)?; }
                connection_index += 1;
            }
        }
        if let Some(app) = process.as_ref() {
            self.update_bound_client_uids(app)?;
            app.update_hosting_component_type_for_bindings();
        }
        drop(previous);
        drop(old_app);
        Ok(())
    }

    fn add_service_package(&self, service: &Arc<ServiceRecordOomReference>,
        process_record: &ProcessServiceReference) -> Result<(), ActiveServicesError> {
        let (package, version) = {
            let row = service.fields();
            (row.info.package_name.clone(), row.info.long_version_code)
        };
        let stats = service.process_stats.as_ref()
            .expect("AMS creates ProcessStats before ServiceRecord");
        let report = process_record.report_reference();
        stats.with_lock(&|| report.add_package_for_process_stats(&package, version, stats))
            .map_err(ActiveServicesError::Original)
    }

    fn real_start_service(&self, service: &Arc<ServiceRecordOomReference>, process: &ProcessSnapshot,
        process_record: ProcessServiceReference, execute_foreground: bool)
        -> Result<(), ActiveServicesError> {
        let application_thread = process.application_thread.clone().ok_or_else(|| {
            ActiveServicesError::Original(native_framework::native_binder_death::remote_exception::new_exception_without_message())
        })?;

        self.set_service_process(service, Some(process_record.clone()))?;
        {
            let now = uptime_millis();
            let mut row = service.fields();
            row.restart_time_uptime_millis = now;
            service.last_activity_uptime_millis.store(now, Ordering::Relaxed);
        }
        let new_service = process_record.start_service(service)
            .map_err(ActiveServicesError::Original)?;
        // These calls precede the original creation try. In particular no
        // pending/restarting membership or bind-only flags are changed here.
        self.bump_service_executing(service, execute_foreground, 0)?;
        self.update_service_lru(&process_record, false);
        self.update_service_foreground(&process_record, false)?;
        self.oom_adjuster.enqueue_service_process(&process_record);
        self.oom_adjuster.update_service_process(&process_record, 6)
            .map_err(ActiveServicesError::Original)?;
        let create = {
            let fields = service.fields();
            ServiceEffect::Create {
                record: Arc::clone(service),
                app: process_record,
                process_snapshot: Box::new(process.clone()),
                application_thread,
                service: ServiceToken(fields.token.clone()),
                info: fields.info.clone(),
                execute_foreground,
                new_service,
            }
        };
        self.execute_effects(vec![create])
    }

    fn remove_connection(&self, connection: Arc<ConnectionRecord>, skip_client: bool,
        skip_activity: Option<*const std::ffi::c_void>, enqueue_oom_adj: bool)
        -> Result<Vec<ServiceEffect>, ActiveServicesError> {
        {
            let _global = self.state.lock();
            // Original ServiceRecord list and AppBindRecord membership are
            // removed first. The routing root remains until stop returns.
            connection.service_record.connections.retain(|id| *id != connection.id);
            {
                lock_unpoisoned(&connection.app_binding.connections)
                    .retain(|member| member.as_ptr() != Arc::as_ptr(&connection.allocation));
            }
        }
        connection.stop_association().map_err(ActiveServicesError::Original)?;
        if let Some(activity) = connection.activity.as_ref() {
            if skip_activity != Some(activity.holder_identity()) {
                let value: Arc<dyn native_framework::native_activity_manager_internal_client::ActivityServiceConnection>
                    = connection.resident_allocation();
                activity.remove_connection(&value);
            }
        }
        if !skip_client {
            connection.client_record.remove_service_connection(&connection);
            if connection.flags & BIND_ABOVE_CLIENT != 0 {
                connection.client_record.update_has_above_client();
            }
            if connection.flags & BIND_ALLOW_WHITELIST_MANAGEMENT != 0 {
                let record = &connection.service_record;
                let mut allowlist_manager = false;
                for index in (0..record.connection_group_count()).rev() {
                    let list = record.connections_at(index);
                    let mut connection_index = 0;
                    while connection_index < list.len() {
                        if list.get(connection_index).flags & BIND_ALLOW_WHITELIST_MANAGEMENT != 0 {
                            allowlist_manager = true;
                            break;
                        }
                        connection_index += 1;
                    }
                    if allowlist_manager { break; }
                }
                record.fields().allowlist_manager = allowlist_manager;
                if !allowlist_manager {
                    if let Some(app) = record.running_record() { self.update_allowlist_manager(&app); }
                }
            }
            if connection.flags & BIND_ALLOW_BACKGROUND_ACTIVITY_STARTS != 0 {
                self.update_allowed_background_starts_by_binding(&connection.service_record)?;
            }
            // updateServiceClientActivitiesLocked occurs before removing the
            // global callback-list member and before the unbind transaction.
            if let Some(server) = connection.service_record.running_record() {
                let change = self.state.lock().services.update_service_client_activities_locked(
                    &server, Some(&connection.client_record));
                if let Some(change) = change { self.update_service_lru(&server, change); }
            }
        }
        {
            let mut global = self.state.lock();
            remove_connection_routing_locked(&mut global.services, &connection);
        }
        let service = &connection.service_record;
        if !connection.service_dead() {
            let app = service.running_record();
            let should_unbind = app.as_ref().map_or(false, |app|
                app.application_thread_for_service().is_some()) && {
                    let binding = connection.binding.fields();
                    binding.apps.is_empty() && binding.has_bound
                };
            if should_unbind {
                // One original catch spans bump/OOM, live app/LRU, binding
                // mutation, and schedule. No Rust data guard crosses any call.
                let result = (|| {
                    self.bump_service_executing(service, false, 5)?;
                    let app = service.running_record();
                    if app.as_ref().map_or(true, |app| !connection.client_record.same_record(app))
                        && connection.flags & BIND_WAIVE_PRIORITY == 0 {
                        let app = app.ok_or_else(|| ActiveServicesError::Original(
                            native_throwable_sdk::null_pointer_failure()))?;
                        if app.service_applied_process_state() <= PROCESS_STATE_HEAVY_WEIGHT {
                            self.update_service_lru(&app, false);
                        }
                    }
                    {
                        let mut binding = connection.binding.fields();
                        binding.has_bound = false;
                        binding.do_rebind = false;
                    }
                    let app = service.running_record();
                    self.service_callback_target(service, app.as_ref())
                        .and_then(|(thread, token)| self.application_threads.schedule_unbind_service(
                            &thread, token, &connection.binding.intent))
                        .map_err(ActiveServicesError::ApplicationThread)
                })();
                if let Err(error) = result {
                    let error = Self::service_exception_for_catch(error)?;
                    self.log_service_callback_failure(service, &error,
                        "Exception when unbinding service", true)?;
                    self.service_callback_process_gone(service, enqueue_oom_adj)?;
                }
            }
            if service.connections.is_empty() {
                self.state.lock().services.pending_services.retain(|id|
                    *id != service.id_for_process_services());
                // Pending bringups have not been admitted; do not fabricate a
                // second collection for their unpaired permission-review path.
            }
            if connection.flags & BIND_AUTO_CREATE != 0 {
                if !service.has_auto_create() {
                    let tracker = {
                        let fields = service.fields();
                        fields.tracked_owner.then(|| (fields.stats_id, fields.info.clone()))
                    };
                    if let Some((id, info)) = tracker {
                        service.process_stats.as_ref().expect("same ServiceState owner")
                            .service_binding_stopped(id, &info.package_name, info.uid,
                                info.long_version_code, &info.process_name,
                                info.component.class_name(), info.persistent)
                            .map_err(ActiveServicesError::Original)?;
                        service.fields().tracked_bound = false;
                    }
                    service.fields().stats_bound_active = false;
                }
                self.bring_down_service_if_needed(Arc::clone(service), enqueue_oom_adj)?;
            }
        }
        Ok(vec![ServiceEffect::ReleaseConnectionRecord(connection)])
    }

    fn process_died(&self, death: &ProcessDeathResult, allow_restart: bool)
        -> Result<(), ActiveServicesError> {
        let _owner = self.state.lock_owner();
        let app = &death.record;
        // The canonical PSR members themselves retain each complete connection
        // through routing removal and an exceptional exit. Clearing still occurs
        // only after the original updateActivities call returns normally.
        for index in (0..app.service_connection_count()).rev() {
            let connection = app.service_connection_at(index)
                .expect("dying PSR connection lost its ActiveServices root");
            let effects = self.remove_connection(connection.clone(), true, None, true)?;
            self.execute_effects(effects)?;
        }
        {
            let global = self.state.lock();
            global.services.update_service_connection_activities_locked(app);
        }
        app.clear_service_connections();
        app.set_allowlist_manager(false);

        // Original first loop uses the retained live PSR members. No restart
        // preparation, notification cancellation or tracker setters precede it.
        for index in (0..app.running_service_count_for_oom()).rev() {
            let service = app.running_service_at(index);
            let (uid, package, class) = {
                let fields = service.fields();
                (fields.info.uid as i32, fields.name.package_name().to_owned(),
                    fields.name.class_name().to_owned())
            };
            self.note_service_stop_launch(uid, &package, &class)?;
            if let Some(other) = service.running_record() {
                if !other.same_record(app) && !other.is_persistent() {
                    other.stop_service(&service);
                    self.update_bound_client_uids(&other)?;
                }
            }
            self.set_service_process(&service, None)?;
            service.fields().execute_nesting = 0;
            self.force_clear_service_tracker(&service)?;
            self.state.lock().services.destroying_services
                .remove(&service.id_for_process_services());
            service.fields().destroying = false;
            let count = service.fields().bindings.len();
            for binding_index in (0..count).rev() {
                let binding = Arc::clone(&service.fields().bindings[binding_index]);
                let mut fields = binding.fields();
                fields.binder = None;
                fields.requested = false;
                fields.received = false;
                fields.has_bound = false;
                // The original client scan has no enabled action: its cached
                // process kill body is commented out in API 34.
            }
        }
        {
            let mut global = self.state.lock();
            global.services.service_maps.entry(app.key().uid / PER_USER_RANGE)
                .or_insert_with(|| self.new_service_map(app.key().uid / PER_USER_RANGE));
        }
        for index in (0..app.running_service_count_for_oom()).rev() {
            let service = app.running_service_at(index);
            if !app.is_persistent() {
                app.stop_service(&service);
                self.update_bound_client_uids(app)?;
            }
            let current = {
                let global = self.state.lock();
                global.services.service_maps.get(&(app.key().uid / PER_USER_RANGE))
                    .and_then(|map| map.by_instance_name.get(&service.instance_name))
                    .and_then(|id| global.services.services.reference(id))
            };
            if !current.as_ref().map_or(false, |current| current.same_allocation(&service)) {
                if let Some(current) = current {
                    native_framework::native_log_wtf::wtf_message(
                        native_framework::native_log_wtf::SYSTEM, "ActivityManager",
                        &format!("Service {} in process {} not same as in map: {}",
                            service.diagnostic(), app.diagnostic(), current.diagnostic()))
                        .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)
                        .map_err(ActiveServicesError::Original)?;
                }
                continue;
            }
            let crashed_too_much = {
                let fields = service.fields();
                    allow_restart
                        && fields.crash_count >= self.config.bound_service_max_crash_retry
                        && !fields.info.persistent
            };
            if crashed_too_much {
                let crash_count = service.fields().crash_count;
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::SYSTEM, "ActivityManager",
                    &format!("Service crashed {} times, stopping: {}",
                        crash_count, service.diagnostic()));
                let pid = service.running_record().map_or(-1, |current| current.pid_for_oom());
                {
                    let fields = service.fields();
                    let component = fields.instance_name.flatten_to_short_string();
                    // API-34 emits AM_SERVICE_CRASHED_TOO_MUCH while holding the AMS lock,
                    // immediately before bringDownServiceLocked. The local EventLog bridge copies
                    // this complete UTF-8 slice synchronously and performs no Binder call.
                    unsafe {
                        native_activity_manager_log_service_crashed_too_much(
                            i32::try_from(fields.user_id).unwrap_or(i32::MAX),
                            i32::try_from(fields.crash_count).unwrap_or(i32::MAX),
                            component.as_ptr(),
                            component.len(),
                            pid,
                        );
                    }
                }
                self.bring_down_service(service, true)?;
            } else if !allow_restart || !self.users.is_user_running({
                    let fields = service.fields(); fields.user_id
                }).map_err(ActiveServicesError::User)?
                || !self.schedule_service_restart(&service, true)? {
                self.bring_down_service(service, true)?;
            } else if service.fields().can_stop_if_killed(false) {
                service.start_requested.store(false, Ordering::Relaxed);
                self.stop_service_tracker_started(&service)?;
            }
        }
        self.oom_adjuster.update_pending_service_targets(19)
            .map_err(ActiveServicesError::Original)?;
        if !allow_restart {
            app.stop_all_services();
            app.clear_bound_client_uids();
            let count = self.state.lock().services.restarting_services.len();
            for index in (0..count).rev() {
                let record = {
                    let global = self.state.lock();
                    global.services.services.reference(&global.services.restarting_services[index])
                        .expect("same restarting ServiceRecord")
                };
                let matches = {
                    let fields = record.fields();
                    fields.info.process_name == app.process_name()
                        && fields.info.uid == app.application_uid()
                };
                if matches {
                    let mut global = self.state.lock();
                    global.services.restarting_services.remove(index);
                    clear_restarting_if_needed_locked(&record, &mut global.services,
                        record.id_for_process_services());
                }
            }
            let count = self.state.lock().services.pending_services.len();
            for index in (0..count).rev() {
                let record = {
                    let global = self.state.lock();
                    global.services.services.reference(&global.services.pending_services[index])
                        .expect("same pending ServiceRecord")
                };
                let matches = {
                    let fields = record.fields();
                    fields.info.process_name == app.process_name()
                        && fields.info.uid == app.application_uid()
                };
                if matches { self.state.lock().services.pending_services.remove(index); }
            }
            // Permission-review pendingBringups producer is not paired in this batch.
        }
        let count = self.state.lock().services.destroying_services.len();
        for index in (0..count).rev() {
            let service = self.state.lock().services.destroying_services.at(index);
            if service.running_record().as_ref().map_or(false, |target| target.same_record(app)) {
                self.force_clear_service_tracker(&service)?;
                self.state.lock().services.destroying_services.remove_at(index);
                service.fields().destroying = false;
            }
        }
        app.clear_executing_services();
        // Retire only the native timeout bookkeeping root. Do not cancel the
        // original queued timeout; its retained app now has no executing services.
        let retired_timeout = {
            let mut global = self.state.lock();
            if global.services.executing_services_by_process.get(app.key())
                .map_or(false, |entry| entry.process.same_record(app)) {
                global.services.executing_services_by_process.remove(app.key())
            } else { None }
        };
        drop(retired_timeout);
        Ok(())
    }

    fn process_start_timed_out(&self, process: &ProcessServiceReference)
        -> Result<(), ActiveServicesError> {
        let _owner = self.state.lock_owner();
        let mut index = 0;
        loop {
            let service_id = {
                let mut global = self.state.lock();
                let Some(&service_id) = global.services.pending_services.get(index) else { break; };
                let matches = global.services.services.get(&service_id)
                    .map_or(false, |service| service.process == *process.key());
                if !matches { index += 1; continue; }
                global.services.pending_services.remove(index);
                global.services.services.reference(&service_id).expect("pending ServiceRecord")
            };
            self.bring_down_service(service_id, true)?;
        }
        Ok(())
    }

    fn bring_up_service_locked(
        &self,
        record: &Arc<ServiceRecordOomReference>,
        execute_foreground: bool,
        while_restarting: bool,
        enqueue_oom_adj: bool,
    ) -> Result<Option<String>, ActiveServicesError> {
        let _trace = ServiceOperationTrace::begin("bringUpServiceLocked", record);
        self.bring_up_service_inner_locked(record, execute_foreground, while_restarting,
            enqueue_oom_adj)
    }

    fn bring_up_service_inner_locked(
        &self,
        record: &Arc<ServiceRecordOomReference>,
        execute_foreground: bool,
        while_restarting: bool,
        enqueue_oom_adj: bool,
    ) -> Result<Option<String>, ActiveServicesError> {
        let service_id = record.id_for_process_services();
        if let Some(app) = record.running_record() {
            if app.application_thread_for_service().is_some() {
                let effects = {
                    let mut global = self.state.lock();
                    send_service_args_locked(record, &mut global.services, service_id,
                        execute_foreground, &self.config)
                };
                self.execute_effects(effects)?;
                return Ok(None);
            }
        }
        {
            let mut global = self.state.lock();
            if !while_restarting && global.services.restarting_services.contains(&service_id) {
                return Ok(None);
            }
            if global.services.restarting_services.contains(&service_id) {
                global.services.restarting_services.retain(|id| *id != service_id);
                clear_restarting_if_needed_locked(record, &mut global.services, service_id);
            }
        }
        let (
            mut process_key, component, defining_package_name, defining_process_name,
            package_name, package_uid, user_id, isolated, in_shared_isolated_process, sdk_sandbox,
        ) = {
            let service = record.fields();
            (
                service.process.clone(), service.instance_name.clone(),
                service.defining_package_name.clone(), service.info.process_name.clone(),
                service.info.package_name.clone(), service.info.uid, service.user_id,
                service.info.is_isolated(), service.in_shared_isolated_process,
                service.sdk_sandbox.clone(),
            )
        };
        if !self.users.has_started_user_state(user_id) {
            let intent = record.fields().intent.clone();
            let message = format!("Unable to launch app {package_name}/{package_uid} for service {intent}: user {user_id} is stopped");
            native_framework::native_log_output::warning(
                native_framework::native_log_output::SYSTEM, "ActivityManager", &message);
            self.bring_down_service(record.clone(), enqueue_oom_adj)?;
            return Ok(Some(message));
        }
        let report_usage = {
            let service = record.fields();
            service.recent_calling_package.as_deref() != Some(package_name.as_str())
                && !service.is_not_app_component_usage
        };
        if report_usage {
            let report = lock_unpoisoned(&self.usage_reporter).clone()
                .ok_or_else(|| ActiveServicesError::Original(
                    native_framework::native_throwable_sdk::null_pointer_failure()))?;
            report(&package_name, user_id).map_err(ActiveServicesError::Original)?;
        }
        self.unstop_package(&package_name, user_id)?;
        let (selected, selected_root) = {
            let global = self.state.lock();
            if isolated && in_shared_isolated_process {
                if let Some(shared) = global.processes.shared_isolated_snapshot(
                    &process_key.process_name, package_uid, &package_name,
                ) {
                    process_key = shared.key;
                    record.fields().process = process_key.clone();
                }
            }
            let process = global.processes.snapshot(&process_key);
            let root = process.as_ref().map(|process|
                global.processes.retained_record_for_snapshot(process)
                    .expect("selected original process lost its canonical allocation in the AMS interval"));
            (process, root)
        };
        // AOSP retains this selected ProcessRecord across realStart's RemoteException.
        // Neither appDied nor a reentrant replacement makes the local app null.
        if let Some(process) = selected.as_ref() {
            if process.application_thread.is_some() {
                let _trace = ServiceOperationTrace::begin("realStartServiceLocked", record);
                let app = selected_root.as_ref().expect("selected app root");
                let result = self.add_service_package(record, app).and_then(|()|
                    self.real_start_service(record, process, app.clone(), execute_foreground));
                match result {
                    Ok(()) => return Ok(None),
                    Err(error @ ActiveServicesError::ApplicationThread(
                        ApplicationThreadCallError::TransactionTooLarge(_)
                        | ApplicationThreadCallError::OriginalTransactionTooLarge(_))) => return Err(error),
                    Err(error @ ActiveServicesError::ApplicationThread(
                        ApplicationThreadCallError::OriginalUnchecked(_))) => return Err(error),
                    Err(ActiveServicesError::ApplicationThread(error)) => {
                        self.log_start_service_remote_failure(record, error,
                            "Exception when starting service")?;
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        if selected.is_none() {
            if record.fields().info.loaded_package.native_image.is_none() {
                // Framework code belongs to the installed system ProcessRecord. Never fork
                // an android APP or reinterpret the SystemServer DSO as an app executable.
                return Err(ActiveServicesError::NotReady(
                    "framework Service system ProcessRecord is absent"));
            }
            let hosting = HostingRecord {
                hosting_type: HostingType::Service,
                name: Some(component.flatten_to_short_string()),
                action: None,
                defining_package_name: Some(defining_package_name),
                defining_process_name: Some(defining_process_name),
            };
            let package_generation = record.fields().info.package_generation;
            let process_spec = if isolated {
                let unallocated_key = ProcessKey::new(process_key.process_name, package_uid);
                record.fields().info.process_start_spec(user_id, unallocated_key, sdk_sandbox.as_ref())
            } else {
                record.fields().info.process_start_spec(user_id, process_key, sdk_sandbox.as_ref())
            };
            let started = self.process_list.request_service_start(
                process_spec, package_generation, hosting)?;
            let Some(started) = started else {
                let intent = record.fields().intent.clone();
                let message = format!("Unable to launch app {package_name}/{package_uid} for service {intent}: process is bad");
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::SYSTEM, "ActivityManager", &message);
                self.bring_down_service(record.clone(), enqueue_oom_adj)?;
                return Ok(Some(message));
            };
            if isolated {
                record.fields().process = started;
            }
        }
        let mut global = self.state.lock();
        if !global.services.pending_services.contains(&service_id) {
            global.services.pending_services.push(service_id);
        }
        Ok(None)
    }

    fn log_start_service_remote_failure(&self, record: &Arc<ServiceRecordOomReference>,
        error: ApplicationThreadCallError, prefix: &str) -> Result<(), ActiveServicesError> {
        let message = format!("{prefix} {}",
            record.instance_name.flatten_to_short_string());
        match error {
            ApplicationThreadCallError::OriginalDeadObject(failure)
            | ApplicationThreadCallError::OriginalRemote(failure)
            | ApplicationThreadCallError::OriginalTransactionTooLarge(failure) => {
                let readout = native_throwable_sdk::borrowed_readout(&failure)
                    .ok_or_else(|| ActiveServicesError::Original(failure.clone()))?;
                unsafe {
                    native_framework::native_log_output::write_exception_utf16(
                        native_framework::native_log_output::SYSTEM, 5,
                        &"ActivityManager".to_utf16_vec(),
                        &message.to_utf16_vec(), readout)
                }.map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)
                    .map_err(ActiveServicesError::Original)?;
            }
            // Legacy test transports have no original Throwable metadata to print.
            ApplicationThreadCallError::DeadObject(message)
            | ApplicationThreadCallError::Remote(message)
            | ApplicationThreadCallError::TransactionTooLarge(message) => {
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::SYSTEM, "ActivityManager",
                    &format!("{prefix} {}: {message}",
                        record.instance_name.flatten_to_short_string()));
            }
            error => return Err(ActiveServicesError::ApplicationThread(error)),
        }
        Ok(())
    }

    // Prefix of scheduleServiceRestartLocked. No exclusive Rust state borrow crosses
    // ATM or Log.wtf; the AMS monitor remains the original synchronization boundary.
    fn restart_prefix(&self, record: &Arc<ServiceRecordOomReference>)
        -> Result<Option<u64>, ActiveServicesError> {
        let source = lock_unpoisoned(&self.shutting_down).clone()
            .ok_or_else(|| ActiveServicesError::Original(native_throwable_sdk::null_pointer_failure()))?;
        if source().map_err(ActiveServicesError::Original)? {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "ActivityManager", &format!("Not scheduling restart of crashed service {} - system is shutting down",
                    record.instance_name.flatten_to_short_string()));
            return Ok(None);
        }
        let current = {
            let user = record.fields().user_id;
            let global = self.state.lock();
            global.services.service_maps.get(&user)
                .and_then(|map| map.by_instance_name.get(&record.instance_name))
                .and_then(|id| global.services.services.reference(id))
        };
        if !current.as_ref().map_or(false, |current| current.same_allocation(record)) {
            native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                "ActivityManager", &format!("Attempting to schedule restart of {} when found in map: {}",
                    record.diagnostic(), current.as_ref().map_or_else(|| "null".to_owned(),
                        |current| current.diagnostic())))
                .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)
                .map_err(ActiveServicesError::Original)?;
            return Ok(None);
        }
        Ok(Some(uptime_millis()))
    }

    fn schedule_service_restart(&self, record: &Arc<ServiceRecordOomReference>, allow_cancel: bool)
        -> Result<bool, ActiveServicesError> {
        let Some(now) = self.restart_prefix(record)? else { return Ok(false); };
        let old_position = self.state.lock().services.restarting_services.iter()
            .position(|id| *id == record.id_for_process_services());
        let mut preparation = ServiceRestartPreparation::empty(&self.config);
        if !record.fields().info.persistent {
            let count = record.fields().delivered_starts.len();
            let mut canceled = false;
            for index in (0..count).rev() {
                // No external StartItem reference exists in this selected native
                // bound-service path. Move its complete value, never clone its state.
                // Positive URI-grant StartItem producer remains outside this window.
                let start = record.fields().delivered_starts.remove(index);
                if start.intent.is_none() { continue; }
                if !allow_cancel || (start.delivery_count < MAX_DELIVERY_COUNT
                    && start.done_executing_count < MAX_DONE_EXECUTING_COUNT) {
                    let delivered = start.delivered_uptime_millis;
                    record.fields().pending_starts.insert(0, start);
                    let duration = (uptime_millis() as i64)
                        .wrapping_sub(delivered as i64).wrapping_mul(2);
                    if (preparation.minimum_duration_millis as i64) < duration {
                        preparation.minimum_duration_millis = duration as u64;
                    }
                    if (preparation.reset_duration_millis as i64) < duration {
                        preparation.reset_duration_millis = duration as u64;
                    }
                } else {
                    native_framework::native_log_output::warning(
                        native_framework::native_log_output::SYSTEM, "ActivityManager",
                        &format!("Canceling start item {} in service {}",
                            start.intent.as_ref().expect("same non-null Intent").to_short_string(),
                            record.instance_name.flatten_to_short_string()));
                    canceled = true;
                }
            }
            preparation.can_stop_if_killed = record.fields().can_stop_if_killed(canceled);
            if allow_cancel && preparation.can_stop_if_killed && !record.has_auto_create() {
                return Ok(false);
            }
        }
        let (persistent, backoff_enabled, reason) = {
            let global = self.state.lock();
            let mut service = record.fields();
            let persistent = service.info.persistent;
            let backoff = !global.services.restart_backoff_disabled_packages
                .contains(&service.info.package_name);
            let reason = if persistent { "persistent" }
                else if !allow_cancel { "always" }
                else if record.start_requested() && !preparation.can_stop_if_killed {
                    "start-requested"
                } else { "connection" };
            service.total_restart_count = service.total_restart_count.wrapping_add(1);
            if persistent {
                service.restart_count = 0;
                service.restart_delay_millis = 0;
                service.earliest_restart_uptime_millis = 0;
                service.next_restart_uptime_millis = now;
            } else {
                if service.restart_delay_millis == 0 {
                    service.restart_count = service.restart_count.wrapping_add(1);
                    service.restart_delay_millis = preparation.minimum_duration_millis;
                } else if service.crash_count > 1 {
                    service.restart_delay_millis = self.config.bound_service_crash_restart_duration_millis
                        .wrapping_mul(u64::from(service.crash_count - 1));
                } else if (now as i64) > (service.restart_time_uptime_millis as i64)
                    .wrapping_add(preparation.reset_duration_millis as i64) {
                    service.restart_count = 1;
                    service.restart_delay_millis = preparation.minimum_duration_millis;
                } else {
                    service.restart_delay_millis = service.restart_delay_millis
                        .wrapping_mul(u64::from(self.config.restart_duration_factor));
                    if (service.restart_delay_millis as i64) < preparation.minimum_duration_millis as i64 {
                        service.restart_delay_millis = preparation.minimum_duration_millis;
                    }
                }
                if backoff {
                    service.next_restart_uptime_millis = now.wrapping_add(service.restart_delay_millis);
                    service.earliest_restart_uptime_millis = service.next_restart_uptime_millis;
                } else {
                    service.restart_delay_millis = self.config.restart_duration_millis;
                    service.next_restart_uptime_millis = now.wrapping_add(service.restart_delay_millis);
                }
            }
            (persistent, backoff, reason)
        };
        if !persistent && backoff_enabled {
            if let Some(position) = old_position {
                self.state.lock().services.restarting_services.remove(position);
            }
            let policy = lock_unpoisoned(&self.restart_policy).clone()
                .ok_or(ActiveServicesError::NotReady("AMS restart constants attachment"))?;
            // No added field-storage mutex spans the Constants/AppProfiler query.
            let (enabled, delays, mem_factor) = policy().map_err(ActiveServicesError::Original)?;
            let extra_delay = if enabled {
                *delays.get(mem_factor as usize).ok_or(ActiveServicesError::NotReady(
                    "AMS restart memory factor outside original range"))?
            } else { 0 };
            let global = self.state.lock();
            let services = &global.services;
            let mut service = record.fields();
            if services.restarting_services.is_empty() {
                service.next_restart_uptime_millis = (service.next_restart_uptime_millis as i64)
                    .max((now as i64).wrapping_add(extra_delay)) as u64;
                service.restart_delay_millis = service.next_restart_uptime_millis.wrapping_sub(now);
            } else {
                let between = extra_delay.wrapping_add(self.config.min_restart_time_between_millis as i64);
                loop {
                    let next = service.next_restart_uptime_millis as i64;
                    let mut collision = None;
                    for index in (0..services.restarting_services.len()).rev() {
                        let other = services.services.reference(&services.restarting_services[index])
                            .expect("same restarting ServiceRecord");
                        let other = other.fields().next_restart_uptime_millis as i64;
                        if next >= other.wrapping_sub(between) && next < other.wrapping_add(between) {
                            collision = Some(other);
                            break;
                        } else if next >= other.wrapping_add(between) { break; }
                    }
                    let Some(other) = collision else { break; };
                    service.next_restart_uptime_millis = other.wrapping_add(between) as u64;
                    service.restart_delay_millis = service.next_restart_uptime_millis.wrapping_sub(now);
                }
            }
        }
        record.fields().restart_scheduling_uptime_millis = now;
        if old_position.is_none() {
            record.fields().created_from_foreground = false;
            let (info, id) = { let fields = record.fields(); (fields.info.clone(), fields.stats_id) };
            record.process_stats.as_ref().expect("same ProcessStats owner")
                .service_restarting_started(id, &info.package_name, info.uid,
                    info.long_version_code, &info.process_name, info.component.class_name(),
                    info.persistent).map_err(ActiveServicesError::Original)?;
            record.fields().tracked_restarting = !info.persistent;
        }
        {
            let mut global = self.state.lock();
            let services = &mut global.services;
            let id = record.id_for_process_services();
            if !services.restarting_services.contains(&id) {
                let next_restart = record.fields().next_restart_uptime_millis;
                let count = services.restarting_services.len();
                let mut position = count;
                for index in 0..count {
                    let other = services.services.reference(&services.restarting_services[index])
                        .expect("same restarting ServiceRecord");
                    if (other.fields().next_restart_uptime_millis as i64) > next_restart as i64 {
                        position = index;
                        break;
                    }
                }
                services.restarting_services.insert(position, id);
            }
        }
        self.enqueue_restart_events(vec![RestartEvent {
            service: record.id_for_process_services(),
            record: Arc::clone(record),
            scheduling_uptime_millis: now,
            reason,
        }]);
        Ok(true)
    }

    fn reschedule_service_restart_if_possible_locked(&self,
        extra: i64, minimum: i64, reason: &str, now: i64) {
        let _ams = self.state.lock_owner();
        let between = extra.wrapping_add(minimum);
        let span = between.wrapping_mul(2);
        let mut last = now;
        let mut last_position: isize = -1;
        let count = self.state.lock().services.restarting_services.len();
        for index in 0..count {
            let event = {
                let mut global = self.state.lock();
                let services = &mut global.services;
                let id = services.restarting_services[index];
                let record = services.services.reference(&id).expect("restart ServiceRecord");
                let fields = record.fields();
                if fields.info.persistent || services.restart_backoff_disabled_packages
                    .contains(&fields.info.package_name) {
                    last = fields.next_restart_uptime_millis as i64;
                    last_position = index as isize;
                    continue;
                }
                let earliest = fields.earliest_restart_uptime_millis as i64;
                let scheduling = fields.restart_scheduling_uptime_millis as i64;
                drop(fields);
                let next = if last.wrapping_add(between) <= earliest {
                    let prior = if index > 0 {
                        (services.services.get(&services.restarting_services[index - 1])
                            .expect("restart ServiceRecord").next_restart_uptime_millis as i64)
                            .wrapping_add(between)
                    } else { 0 };
                    now.max(earliest.max(prior))
                } else {
                    let next = if last <= now {
                        now.max(earliest.max(scheduling.wrapping_add(extra)))
                    } else { now.max(last.wrapping_add(between)) };
                    if index as isize > last_position + 1 {
                        services.restarting_services.remove(index);
                        services.restarting_services.insert((last_position + 1) as usize, id);
                    }
                    next
                };
                record.fields().next_restart_uptime_millis = next as u64;
                for position in ((last_position + 1) as usize)..=index {
                    let time = services.services.get(&services.restarting_services[position])
                        .expect("restart ServiceRecord").next_restart_uptime_millis as i64;
                    let before = if position == 0 { last } else {
                        services.services.get(&services.restarting_services[position - 1])
                            .expect("restart ServiceRecord").next_restart_uptime_millis as i64
                    };
                    if time.wrapping_sub(before) >= span { break; }
                    last = time;
                    last_position = position as isize;
                }
                {
                    let mut fields = record.fields();
                    fields.restart_delay_millis = next.wrapping_sub(now) as u64;
                }
                RestartEvent { service: id, record,
                    scheduling_uptime_millis: now as u64, reason: "" }
            };
            // Original performScheduleRestart is synchronous per live list visit.
            // No ServiceMap/Record data guard crosses postAtTime or Log.w.
            self.enqueue_restart_events_with_reason(vec![event], Some(reason));
        }
    }

    fn enqueue_restart_events(&self, events: Vec<RestartEvent>) {
        self.enqueue_restart_events_with_reason(events, None);
    }

    fn enqueue_restart_events_with_reason(&self, events: Vec<RestartEvent>,
        reason: Option<&str>) {
        let _ams = self.state.lock_owner();
        for event in events {
            if reason.is_none() {
                // scheduleServiceRestartLocked cancels the notification before its restarter.
                // Memory-pressure rescheduling only runs performScheduleRestartLocked.
                let cancel = {
                    let global = self.state.lock();
                    if should_cancel_foreground_notification_locked(&event.record,
                        &global.services, event.service) {
                        let service = event.record.fields();
                        Some(ForegroundServiceEvent::CancelNotification {
                            component: service.name.clone(),
                            package_name: service.info.package_name.clone(),
                            uid: service.info.uid, user_id: service.user_id,
                            notification_id: service.foreground_id,
                        })
                    } else { None }
                };
                if let Some(cancel) = cancel { self.enqueue_foreground_event(cancel, 0, None); }
            }
            let transition_token = {
                let service = event.record.fields();
                (service.foreground_required && service.foreground_waiting)
                    .then_some(service.foreground_timeout_token)
            };
            if let Some(token) = transition_token {
                let handler = lock_unpoisoned(&self.foreground_events).clone();
                if let Some(handler) = handler {
                    let _ = handler.handler().remove_messages_with_token(66, Some(token));
                }
                event.record.fields().foreground_waiting = false;
            }
            let (deadline, restart_token) = {
                let service = event.record.fields();
                (service.next_restart_uptime_millis, service.restart_token)
            };
            let handler = lock_unpoisoned(&self.restart_events).clone();
            if let Some(handler) = handler {
                handler.handler().remove_callbacks(restart_token, None);
                let dispatcher = Arc::new(RestartMessageDispatcher {
                    owner: self.self_reference.upgrade().expect("live ServiceRestarter owner"),
                    _restarter: event.record.clone(),
                });
                // Original Handler.postAtTime ignores false. No synthetic rejection path or
                // delay/second-now conversion; the same Runnable identity cancels this post.
                let _ = handler.handler().typed(dispatcher).send_at_time(event.clone(), deadline,
                    MessageOptions { callback_token: Some(restart_token),
                        ..MessageOptions::default() });
            }
            let (user_id, component, restart_delay) = {
                let mut service = event.record.fields();
                service.next_restart_uptime_millis = event.scheduling_uptime_millis
                    .wrapping_add(service.restart_delay_millis);
                (service.user_id as i32, service.instance_name.flatten_to_short_string(),
                    service.restart_delay_millis as i64)
            };
            let scheduling = if reason.is_some() { "Rescheduling" } else { "Scheduling" };
            let reason = reason.unwrap_or(event.reason);
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager",
                &format!("{scheduling} restart of crashed service {component} in {restart_delay}ms for {reason}"));
            let _ = native_framework::native_event_log_client::write_event_array(30_035, Some(&[
                native_framework::native_event_log_client::EventItem::Int32(user_id),
                native_framework::native_event_log_client::EventItem::String(&component),
                native_framework::native_event_log_client::EventItem::Int64(restart_delay),
            ]));
        }
    }

    fn handle_restart(&self, event: RestartEvent) -> Result<(), CallbackFailure> {
        let _owner = self.state.lock_owner();
        let target = event.record.fields().restarter_service.clone();
        let Some(record) = target.map(|target| target.upgrade()
            .expect("escaped ServiceRestarter retains its original target")) else { return Ok(()); };
        if !self.state.lock().services.restarting_services.contains(&record.id_for_process_services()) {
            return Ok(());
        }
        if !record.needed() {
            return native_framework::native_log_wtf::wtf_message(native_framework::native_log_wtf::SYSTEM,
                "ActivityManager", &format!("Restarting service that is not needed: {}", record.diagnostic()))
                .map(|_| ())
                .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure);
        }
        let execute_foreground = record.fields().created_from_foreground;
        let result = self.bring_up_service_locked(&record, execute_foreground, true, true);
        // Original finally, including TransactionTooLarge and other failures.
        self.oom_adjuster.update_pending_service_targets(6)?;
        match result {
            Ok(_) | Err(ActiveServicesError::TransactionTooLarge(_))
                | Err(ActiveServicesError::OriginalTransactionTooLarge(_)) => Ok(()),
            Err(ActiveServicesError::ApplicationThread(ApplicationThreadCallError::TransactionTooLarge(_)
                | ApplicationThreadCallError::OriginalTransactionTooLarge(_))) => Ok(()),
            Err(ActiveServicesError::ApplicationThread(error)) => Err(error.into_callback_failure()),
            Err(ActiveServicesError::Original(failure)) => Err(failure),
            Err(ActiveServicesError::ProcessStart(failure)) => Err(failure.into_callback_failure()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn handle_service_timeout(&self, event: ServiceTimeoutEvent) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        enum Outcome {
            Ignore,
            Reschedule {
                event: ServiceTimeoutEvent,
                delay_millis: u64,
                token: ObjectToken,
            },
            Anr {
                process: ProcessAnrReference,
                component: ComponentName,
                timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>,
            },
        }

        let outcome = {
            let mut global = self.state.lock();
            let Some(executing) = global
                .services
                .executing_services_by_process
                .get(&event.process)
            else {
                return Ok(());
            };
            if executing.timeout_generation != event.generation
                || executing.timeout_token != event.timeout_token
                || executing.process.executing_service_count() == 0
            {
                return Ok(());
            }
            let process=ProcessAnrReference::from_service(&event.app);
            let process_is_in_lru=self.process_list.anr_record_is_in_lru(&process);
            if process.is_debugging() || !process.has_thread() {return Ok(());}
            let foreground = executing.process.should_execute_services_foreground();
            let app = executing.process.clone();
            let service_count = app.executing_service_count();
            let timeout_token = executing.timeout_token;
            let now = uptime_millis();
            let timeout_millis = if foreground {
                self.config.service_timeout_millis
            } else {
                self.config.service_background_timeout_millis
            };
            let max_time = now.saturating_sub(timeout_millis);
            let mut timed_out = None;
            let mut next_time = 0;
            for index in (0..service_count).rev() {
                let record = app.executing_service_at(index);
                let service = record.fields();
                if service.running_process.as_ref() != Some(&event.process)
                    || service.execute_nesting == 0
                {
                    continue;
                }
                if service.executing_start_uptime_millis < max_time {
                    timed_out = Some(service.name.clone());
                    break;
                }
                next_time = next_time.max(service.executing_start_uptime_millis);
            }
            match (timed_out, process_is_in_lru, next_time) {
                (Some(component), true, _) => Outcome::Anr {
                    process,
                    timeout: native_framework::native_timeout_record::TimeoutRecord::for_service_exec(
                        format!("executing service {}", component.flatten_to_short_string())),
                    component,
                },
                (None, _, 0) => Outcome::Ignore,
                _ => {
                    let Some(executing) = global
                        .services
                        .executing_services_by_process
                        .get_mut(&event.process)
                    else {
                        return Ok(());
                    };
                    executing.timeout_generation = executing.timeout_generation.saturating_add(1);
                    Outcome::Reschedule {
                        event: ServiceTimeoutEvent {
                            process: event.process,
                            app: event.app.clone(),
                            generation: executing.timeout_generation,
                            timeout_token,
                        },
                        delay_millis: next_time.saturating_add(timeout_millis).saturating_sub(now),
                        token: timeout_token,
                    }
                }
            }
        };
        match outcome {
            Outcome::Ignore => {}
            Outcome::Reschedule {
                event,
                delay_millis,
                token,
            } => self.enqueue_service_timeout(event, delay_millis, token),
            Outcome::Anr { process, component, timeout } => {
                self.anr.app_not_responding_for_service(process, component, timeout)?;
            }
        }
        Ok(())
    }

    fn handle_foreground_service_event(&self, event: ForegroundServiceEvent) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        match event {
            ForegroundServiceEvent::TransitionTimeout {
                service: service_id,
                record,
                generation,
            } => {
                let (record, bring_down, timed_out_process, component) = {
                    let global = self.state.lock();
                    let service = record.fields();
                    if service.foreground_timeout_generation != generation
                        || !service.foreground_required
                        || !service.foreground_waiting
                        || service.destroying
                    {
                        return Ok(());
                    }
                    let process=record.running_record().map(|app| ProcessAnrReference::from_service(&app));
                    if process.as_ref().map_or(false, ProcessAnrReference::is_debugging) {
                        return Ok(());
                    }
                    let component = service.name.clone();
                    drop(service);
                    {
                        let mut service = record.fields();
                        service.foreground_waiting = false;
                        service.oom.start_requested.store(false, Ordering::Relaxed);
                        service.sync_tracker(uptime_millis());
                        service.call_start = false;
                    }
                    let bring_down = !record.needed()
                        && !global.services.pending_services.contains(&service_id);
                    (record, bring_down, process, component)
                };
                if bring_down {
                    self.bring_down_service(record, false)
                        .map_err(ActiveServicesError::into_callback_failure)?;
                }
                if let Some(process) = timed_out_process {
                    self.enqueue_foreground_event(
                        ForegroundServiceEvent::TimeoutAnr {
                            process,
                            component,
                        },
                        self.config.service_start_foreground_anr_delay_millis,
                        None,
                    );
                }
            }
            ForegroundServiceEvent::ShortTimeout {
                service: _service_id,
                record,
                generation,
            } => {
                let effects = {
                    let global = self.state.lock();
                    let service = record.fields();
                    let Some(info) = service.short_fgs_info else {
                        return Ok(());
                    };
                    let now = uptime_millis();
                    let timeout_at = info
                        .start_uptime_millis
                        .saturating_add(self.config.short_fgs_timeout_millis);
                    if !short_fgs_event_is_current(&service, generation, timeout_at, now) {
                        return Ok(());
                    }
                    let (Some(process), Some(_application_thread)) = (
                        service.running_process.clone(),
                        service.application_thread.clone(),
                    ) else {
                        return Ok(());
                    };
                    let alive = global
                        .processes
                        .snapshot(&process)
                        .map(|process| process.attached)
                        .unwrap_or(false);
                    if !alive {
                        return Ok(());
                    }
                    let proc_state_at = timeout_at
                        .saturating_add(self.config.short_fgs_proc_state_extra_wait_millis);
                    let anr_at =
                        timeout_at.saturating_add(self.config.short_fgs_anr_extra_wait_millis);
                    vec![
                        ServiceEffect::Timeout {
                            record: Arc::clone(service.oom),
                            start_id: info.start_id,
                        },
                        ServiceEffect::ScheduleForegroundEvent {
                            event: ForegroundServiceEvent::ShortProcStateTimeout {
                                record: Arc::clone(&record),
                                generation,
                            },
                            delay_millis: proc_state_at.saturating_sub(now),
                            token: Some(service.short_fgs_timeout_token),
                        },
                        ServiceEffect::ScheduleForegroundEvent {
                            event: ForegroundServiceEvent::ShortAnrTimeout {
                                record: Arc::clone(&record),
                                generation,
                            },
                            delay_millis: anr_at.saturating_sub(now),
                            token: Some(service.short_fgs_timeout_token),
                        },
                    ]
                };
                let _ = self.execute_effects(effects);
            }
            ForegroundServiceEvent::ShortProcStateTimeout {
                record,
                generation,
            } => {
                let process = {
                    let global = self.state.lock();
                    let service = record.fields();
                    let Some(info) = service.short_fgs_info else {
                        return Ok(());
                    };
                    let target = info
                        .start_uptime_millis
                        .saturating_add(self.config.short_fgs_timeout_millis)
                        .saturating_add(self.config.short_fgs_proc_state_extra_wait_millis);
                    if !short_fgs_event_is_current(&service, generation, target, uptime_millis()) {
                        return Ok(());
                    }
                    service
                        .running_process
                        .as_ref()
                        .and_then(|process| global.processes.snapshot(process))
                        .filter(|process| process.attached)
                };
                if let Some(process) = process {
                    self.oom_adjuster.demote_short_foreground_service(process);
                }
            }
            ForegroundServiceEvent::ShortAnrTimeout {
                record,
                generation,
            } => {
                let component = { record.fields().name.clone() };
                let timeout = native_framework::native_timeout_record::TimeoutRecord::for_short_fgs_timeout(
                    format!("A foreground service of FOREGROUND_SERVICE_TYPE_SHORT_SERVICE did not stop within a timeout: {component}"));
                timeout.latency().waiting_on_ams_lock_started();
                let outcome = {
                    let _owner = self.state.lock_owner();
                    timeout.latency().waiting_on_ams_lock_ended();
                    let service = record.fields();
                    let Some(info) = service.short_fgs_info else {
                        return Ok(());
                    };
                    let target = info
                        .start_uptime_millis
                        .saturating_add(self.config.short_fgs_timeout_millis)
                        .saturating_add(self.config.short_fgs_anr_extra_wait_millis);
                    if !short_fgs_event_is_current(&service, generation, target, uptime_millis()) {
                        return Ok(());
                    }
                    record.running_record().map(|process| ProcessAnrReference::from_service(&process))
                        .filter(ProcessAnrReference::has_thread)
                        .map(|process| (process, service.name.clone()))
                };
                if let Some((process, component)) = outcome {
                    self.anr.app_not_responding_for_short_fgs(process, component, timeout)?;
                }
            }
            ForegroundServiceEvent::TimeoutAnr { process, component } => {
                let timeout = native_framework::native_timeout_record::TimeoutRecord::for_service_exec(
                    format!("executing service {}", component.flatten_to_short_string()));
                self.anr.app_not_responding_for_service(process, component, timeout)?;
            }
            ForegroundServiceEvent::CrashDidNotStart {
                process,
                pid,
                start_seq,
                component,
            } => {
                let snapshot = self.process_list.snapshot(&process).filter(|current| {
                    current.pid == pid && current.start_seq == start_seq && current.attached
                });
                if let Some(process) = snapshot {
                    self.anr
                        .crash_foreground_service_did_not_start(process, component)?;
                }
            }
            ForegroundServiceEvent::PostNotification {
                notification,
                record,
                instance_name,
                process,
            } => {
                let component = notification.component.clone();
                let user_id = notification.user_id;
                if let Err(message) = self
                    .foreground_notification_source()
                    .and_then(|source| source.post_foreground_notification(notification))
                {
                    lock_unpoisoned(&self.diagnostics).push(
                        ActiveServicesDiagnostic::ForegroundNotificationFailed {
                            component: component.clone(),
                            operation: "post",
                            message: message.clone(),
                        },
                    );
                    let (target, effects) = {
                        let mut global = self.state.lock();
                        // ServiceRecord.postNotification retains the exact record used for the
                        // post. If it is already destroying, Android removes and stops a newer
                        // instance with the same instance name before crashing the captured pid.
                        let posted_service = ServiceId(record.fields().stats_id);
                        let target = if !record.fields().destroying {
                            Some((posted_service, Arc::clone(&record)))
                        } else {
                            global
                                .services
                                .service_maps
                                .get_mut(&user_id)
                                .and_then(|map| {
                                    let removed = map.by_instance_name.remove(&instance_name);
                                    if let Some(id) = removed {
                                        map.by_instance_order.retain(|candidate| *candidate != id);
                                    }
                                    removed
                                }).and_then(|id| global.services.services.reference(&id)
                                    .map(|root| (id, root)))
                        };
                        match target {
                            None => (None, Vec::new()),
                            Some((target, target_record)) => {
                                let oom_process = target_record.fields().running_process.clone();
                                {
                                    let mut service = target_record.fields();
                                    service.oom.start_requested.store(false, Ordering::Relaxed);
                                    service.sync_tracker(uptime_millis());
                                    service.call_start = false;
                                }
                                let bring_down = !global.services.pending_services.contains(&target)
                                    && !target_record.needed();
                                let mut effects = if bring_down { Vec::new() } else {
                                        clear_short_fgs_tracking_locked(&mut target_record.fields())
                                    };
                                if let Some(process) = oom_process {
                                    effects.push(ServiceEffect::UpdateOomAdj { process });
                                }
                                (if bring_down { Some(target_record) } else { None }, effects)
                            }
                        }
                    };
                    if let Some(target) = target {
                        self.bring_down_service(target, false)
                            .map_err(ActiveServicesError::into_callback_failure)?;
                    }
                    self.execute_effects(effects)
                        .map_err(ActiveServicesError::into_callback_failure)?;
                    if let Some(process) = process {
                        self.anr.crash_bad_foreground_service_notification(
                            *process, component, message,
                        )?;
                    }
                }
            }
            ForegroundServiceEvent::CancelNotification {
                component,
                package_name,
                uid,
                user_id,
                notification_id,
            } => {
                if let Err(message) = self.foreground_notification_source().and_then(|source| {
                    source.cancel_foreground_notification(
                        &package_name,
                        uid,
                        user_id,
                        notification_id,
                    )
                }) {
                    lock_unpoisoned(&self.diagnostics).push(
                        ActiveServicesDiagnostic::ForegroundNotificationFailed {
                            component,
                            operation: "cancel",
                            message,
                        },
                    );
                }
            }
            ForegroundServiceEvent::DetachNotification {
                component,
                package_name,
                uid,
                user_id,
                notification_id,
            } => {
                if let Err(message) = self.foreground_notification_source().and_then(|source| {
                    source.detach_foreground_notification(
                        &package_name,
                        uid,
                        user_id,
                        notification_id,
                    )
                }) {
                    lock_unpoisoned(&self.diagnostics).push(
                        ActiveServicesDiagnostic::ForegroundNotificationFailed {
                            component,
                            operation: "detach",
                            message,
                        },
                    );
                }
            }
        }
        Ok(())
    }

    fn enqueue_foreground_event(
        &self,
        event: ForegroundServiceEvent,
        delay_millis: u64,
        token: Option<ObjectToken>,
    ) {
        let what = if matches!(&event, ForegroundServiceEvent::TransitionTimeout { .. }) { 66 } else { 0 };
        let component = match &event {
            ForegroundServiceEvent::TransitionTimeout { record, .. }
            | ForegroundServiceEvent::ShortTimeout { record, .. }
            | ForegroundServiceEvent::ShortProcStateTimeout { record, .. }
            | ForegroundServiceEvent::ShortAnrTimeout { record, .. } => Some(record.fields().name.clone()),
            ForegroundServiceEvent::TimeoutAnr { component, .. }
            | ForegroundServiceEvent::CrashDidNotStart { component, .. }
            | ForegroundServiceEvent::CancelNotification { component, .. }
            | ForegroundServiceEvent::DetachNotification { component, .. } => {
                Some(component.clone())
            }
            ForegroundServiceEvent::PostNotification { notification, .. } => {
                Some(notification.component.clone())
            }
        };
        let accepted = lock_unpoisoned(&self.foreground_events)
            .as_ref()
            .map(|handler| {
                handler
                    .send_delayed(
                        event,
                        delay_millis,
                        MessageOptions {
                            what,
                            object_token: token,
                            ..MessageOptions::default()
                        },
                    )
                    .is_ok()
            })
            .unwrap_or(false);
        if !accepted {
            if let Some(component) = component {
                lock_unpoisoned(&self.diagnostics).push(
                    ActiveServicesDiagnostic::ForegroundServiceTimeoutQueueClosed { component },
                );
            }
        }
    }

    fn enqueue_service_timeout(
        &self,
        event: ServiceTimeoutEvent,
        delay_millis: u64,
        token: ObjectToken,
    ) {
        let process = event.process.clone();
        let handler = lock_unpoisoned(&self.timeout_events).clone();
        let accepted = handler.map(|handler| {
            let owner = self.self_reference.upgrade().expect("live ActiveServices call");
            let dispatcher = Arc::new(ServiceTimeoutMessageDispatcher {
                owner, _object: event.app.clone(),
            });
            handler.handler().typed(dispatcher).send_delayed(event, delay_millis,
                MessageOptions { what: 12, object_token: Some(token),
                    ..MessageOptions::default() }).is_ok()
        }).unwrap_or(false);
        if !accepted {
            lock_unpoisoned(&self.diagnostics)
                .push(ActiveServicesDiagnostic::ServiceTimeoutQueueClosed { process });
        }
    }

    fn update_allowlist_manager(&self, app: &ProcessServiceReference) {
        app.set_allowlist_manager(false);
        for index in (0..app.running_service_count_for_oom()).rev() {
            if app.running_service_at(index).fields().allowlist_manager {
                app.set_allowlist_manager(true);
                break;
            }
        }
    }

    fn update_service_lru(&self, app: &ProcessServiceReference, activity_change: bool) {
        let mut global = self.state.lock();
        let dependencies = global.services.lru_dependencies_for_client_record(app);
        global.processes.update_lru_service_record(app, activity_change, None, &dependencies);
    }

    // Evaluate r.app.getThread() at the original transaction point, after preceding
    // synchronous OOM/callback work. Routing membership is not the object's lifetime.
    fn service_callback_target(&self, record: &Arc<ServiceRecordOomReference>,
        app: Option<&ProcessServiceReference>)
        -> Result<(SpIBinder, ServiceToken), ApplicationThreadCallError> {
        let missing = || ApplicationThreadCallError::OriginalUnchecked(
            native_framework::native_throwable_sdk::null_pointer_failure());
        let app = app.ok_or_else(missing)?;
        let thread = app.application_thread_for_service().ok_or_else(missing)?;
        Ok((thread, ServiceToken(record.fields().token.clone())))
    }

    fn log_service_callback_failure(&self, record: &Arc<ServiceRecordOomReference>,
        error: &ApplicationThreadCallError, prefix: &str, append_service: bool)
        -> Result<(), ActiveServicesError> {
        let message = if append_service {
            format!("{prefix} {}", record.instance_name.flatten_to_short_string())
        } else { prefix.to_owned() };
        match error {
            ApplicationThreadCallError::OriginalDeadObject(failure)
            | ApplicationThreadCallError::OriginalRemote(failure)
            | ApplicationThreadCallError::OriginalTransactionTooLarge(failure)
            | ApplicationThreadCallError::OriginalUnchecked(failure) => {
                let readout = native_throwable_sdk::borrowed_readout(failure)
                    .ok_or_else(|| ActiveServicesError::Original(failure.clone()))?;
                unsafe { native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 5,
                    &"ActivityManager".to_utf16_vec(),
                    &message.to_utf16_vec(),
                    readout) }
                    .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)
                    .map_err(ActiveServicesError::Original)?;
            }
            // Only the legacy test transports lack an original Throwable lease.
            error => {
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::SYSTEM, "ActivityManager",
                    &format!("{message}: {error}"));
            }
        }
        Ok(())
    }


    fn service_exception_for_catch(error: ActiveServicesError)
        -> Result<ApplicationThreadCallError, ActiveServicesError> {
        let error = match error {
            ActiveServicesError::Original(failure) => ApplicationThreadCallError::OriginalUnchecked(failure),
            ActiveServicesError::OriginalTransactionTooLarge(failure) =>
                ApplicationThreadCallError::OriginalTransactionTooLarge(failure),
            ActiveServicesError::ApplicationThread(error) => error,
            other => return Err(other),
        };
        if error.outside_exception_catch() { Err(ActiveServicesError::ApplicationThread(error)) }
        else { Ok(error) }
    }

    fn update_service_foreground(&self, app: &ProcessServiceReference,
        oom_adj: bool) -> Result<(), ActiveServicesError> {
        let mut foreground = false;
        let mut types = 0;
        let mut has_none = false;
        let count = app.running_service_count_for_oom();
        for index in (0..count).rev() {
            let record = app.running_service_at(index);
            let service = record.fields();
            if record.is_foreground() || service.foreground_required {
                foreground = true;
                types |= record.foreground_service_type();
                if record.foreground_service_type() == FOREGROUND_SERVICE_TYPE_NONE { has_none = true; }
            }
        }
        self.process_list.update_process_foreground_locked(app, foreground, types, has_none)
            .map_err(ActiveServicesError::Original)?;
        if oom_adj {
            self.oom_adjuster.update_service_process(app, 9)
                .map_err(ActiveServicesError::Original)?;
        }
        app.set_has_reported_foreground_services(foreground);
        Ok(())
    }

    fn update_bound_client_uids(&self, app: &ProcessServiceReference) -> Result<(), ActiveServicesError> {
        app.clear_bound_client_uids();
        if app.running_service_count_for_oom() == 0 { return Ok(()); }
        let mut uids = BTreeSet::new();
        let service_count = app.running_service_count_for_oom();
        for index in 0..service_count {
            let service = app.running_service_at(index);
            let count = service.connections.count();
            for group in 0..count {
                let list = service.connections.at(group);
                let mut index = 0;
                while index < list.len() {
                    let connection = list.get(index);
                    index += 1;
                    uids.insert(connection.client_uid as i32);
                    app.add_bound_client_uid_to_window(connection.client_uid as i32,
                        &connection.client_package_name, connection.flags).map_err(ActiveServicesError::Original)?;
                }
            }
        }
        app.replace_bound_client_uids(uids);
        Ok(())
    }

    fn add_bound_client_uids_of_new_service(&self, app: &ProcessServiceReference,
        record: &Arc<ServiceRecordOomReference>) -> Result<(), ActiveServicesError> {
        let count = record.connections.count();
        for group in (0..count).rev() {
            let list = record.connections.at(group);
            let mut index = 0;
            while index < list.len() {
                let connection = list.get(index);
                index += 1;
                app.add_bound_client_uid(connection.client_uid as i32,
                    &connection.client_package_name, connection.flags).map_err(ActiveServicesError::Original)?;
            }
        }
        Ok(())
    }

    fn service_done_executing(&self, record: &Arc<ServiceRecordOomReference>,
        in_destroying: bool, finishing: bool, enqueue_oom_adj: bool, reason: i32)
        -> Result<(), ActiveServicesError> {
        let _owner = self.state.lock_owner();
        let (finished, was_foreground) = {
            let mut service = record.fields();
            service.execute_nesting = service.execute_nesting.wrapping_sub(1);
            (service.execute_nesting <= 0, service.execute_foreground)
        };
        if !finished { return Ok(()); }
        if let Some(app) = record.running_record() {
            app.set_execute_services_foreground(false);
            app.stop_executing_service(record);
            if app.executing_service_count() == 0 {
                self.execute_effects(vec![ServiceEffect::CancelTimeout {
                    token: app.oom_message_object_token(),
                }])?;
                let removed = {
                    let mut global = self.state.lock();
                    if global.services.executing_services_by_process.get(app.key())
                        .map_or(false, |executing| executing.process.same_record(&app)) {
                        global.services.executing_services_by_process.remove(app.key())
                    } else { None }
                };
                drop(removed);
            } else if was_foreground {
                let count = app.executing_service_count();
                for index in (0..count).rev() {
                    let service = app.executing_service_at(index);
                    if service.fields().execute_foreground {
                        app.set_execute_services_foreground(true);
                        break;
                    }
                }
            }
            if in_destroying {
                self.state.lock().services.destroying_services.remove(&record.id_for_process_services());
                record.fields().bindings.clear();
            }
            if enqueue_oom_adj {
                self.oom_adjuster.enqueue_service_process(&app);
            } else {
                self.oom_adjuster.update_service_process(&app, reason)
                    .map_err(ActiveServicesError::Original)?;
            }
        }
        let tracker = {
            let mut service = record.fields();
            service.execute_foreground = false;
            if service.tracked_owner {
                record.process_stats.clone().map(|stats|
                    (stats, service.stats_id, service.info.clone()))
            } else { None }
        };
        if let Some((stats, id, info)) = tracker {
            stats.service_execution_finished(id, &info.package_name, info.uid,
                info.long_version_code, &info.process_name, info.component.class_name(),
                info.persistent, finishing).map_err(ActiveServicesError::Original)?;
            let mut service = record.fields();
            service.tracked_executing = false;
            service.tracked_foreground = false;
            if finishing {
                service.tracked_started = false;
                service.tracked_bound = false;
                service.tracked_owner = false;
            }
        }
        if finishing {
            if let Some(app) = record.running_record() {
                if !app.is_persistent() {
                    let short = clear_short_fgs_tracking_locked(&mut record.fields());
                    self.execute_effects(short)?;
                    app.stop_service(record);
                    self.update_bound_client_uids(&app)?;
                    if record.fields().allowlist_manager { self.update_allowlist_manager(&app); }
                }
            }
            self.set_service_process(record, None)?;
        }
        Ok(())
    }

    fn bump_service_executing(&self, record: &Arc<ServiceRecordOomReference>,
        foreground: bool, reason: i32) -> Result<bool, ActiveServicesError> {
        let _owner = self.state.lock_owner();
        let phase = lock_unpoisoned(&self.boot_phase).clone()
            .ok_or(ActiveServicesError::NotReady("AMS boot phase"))?;
        let timeout_needed = if phase.get() < 600 && record.running_record()
            .map_or(false, |app| app.pid_for_oom() == std::process::id() as i32) {
            native_framework::native_log_output::record_utf16(native_framework::native_log_output::SYSTEM, 5,
                &"ActivityManager".to_utf16_vec(),
                &format!("Too early to start/bind service in system_server: Phase={} {}",
                    phase.get(), record.fields().name).to_utf16_vec());
            false
        } else { true };
        let idle = record.fields().execute_nesting == 0;
        if idle {
            let (id, info) = {
                let mut service = record.fields();
                service.execute_foreground = foreground;
                (service.stats_id, service.info.clone())
            };
            if let Some(stats) = &record.process_stats {
                stats.service_execution_started(id, &info.package_name, info.uid,
                    info.long_version_code, &info.process_name, info.component.class_name(),
                    info.persistent).map_err(ActiveServicesError::Original)?;
                if !info.persistent {
                    let mut service = record.fields();
                    service.tracked_owner = true;
                    service.tracked_executing = true;
                }
            }
            if let Some(app) = record.running_record() {
                app.start_executing_service(record);
                app.set_execute_services_foreground(app.should_execute_services_foreground() || foreground);
                if timeout_needed && app.executing_service_count() == 1 {
                    self.schedule_execution_timeout(&app)?;
                }
            }
        } else if let Some(app) = record.running_record() {
            if foreground && !app.should_execute_services_foreground() {
                app.set_execute_services_foreground(true);
                if timeout_needed { self.schedule_execution_timeout(&app)?; }
            }
        }
        let mut adjusted = false;
        if reason != 0 {
            if let Some(app) = record.running_record() {
                if app.oom_current_process_state() > 10 {
                    self.oom_adjuster.enqueue_service_process(&app);
                    self.oom_adjuster.update_pending_service_targets(reason)
                        .map_err(ActiveServicesError::Original)?;
                    adjusted = true;
                }
            }
        }
        let mut service = record.fields();
        service.execute_foreground |= foreground;
        service.execute_nesting = service.execute_nesting.wrapping_add(1);
        service.executing_start_uptime_millis = uptime_millis();
        Ok(adjusted)
    }

    fn schedule_execution_timeout(&self, app: &ProcessServiceReference)
        -> Result<(), ActiveServicesError> {
        let effect = {
            let mut global = self.state.lock();
            let execution = global.services.executing_services_by_process.entry(app.key().clone())
                .or_insert_with(|| ExecutingServicesRecord { process: app.clone(),
                    timeout_generation: 0, timeout_token: app.oom_message_object_token() });
            assert!(execution.process.same_record(app), "same ServiceRecord executing process");
            schedule_service_timeout_effect_locked(execution, app.key().clone(), &self.config)
        };
        self.execute_effects(vec![effect])
    }

    fn finish_failed_service_executions(&self, record: &Arc<ServiceRecordOomReference>,
        count: usize, enqueue_oom_adj: bool, reason: i32) -> Result<(), ActiveServicesError> {
        let _owner = self.state.lock_owner();
        let in_destroying = self.state.lock().services.destroying_services
            .contains(&record.id_for_process_services());
        for _ in 0..count {
            self.service_done_executing(record, in_destroying, in_destroying, enqueue_oom_adj, reason)?;
        }
        Ok(())
    }

    fn failed_service_creation(&self, record: &Arc<ServiceRecordOomReference>,
        app: &ProcessServiceReference, new_service: bool) -> Result<(), ActiveServicesError> {
        let _owner = self.state.lock_owner();
        let id = record.id_for_process_services();
        let in_destroying = self.state.lock().services.destroying_services.contains(&id);
        self.service_done_executing(record, in_destroying, in_destroying, false, 19)?;
        if new_service {
            app.stop_service(record);
            self.set_service_process(record, None)?;
        }
        if !in_destroying {
            // Both creation failure and killServices use the same original
            // scheduleServiceRestart entry and synchronous callback order.
            self.schedule_service_restart(record, false)?;
        }
        Ok(())
    }

    fn force_clear_service_tracker(&self, record: &Arc<ServiceRecordOomReference>)
        -> Result<(), ActiveServicesError> {
        let tracker = {
            let fields = record.fields();
            if !fields.tracked_owner { return Ok(()); }
            (record.process_stats.clone().expect("same ServiceState owner"),
                fields.stats_id, fields.info.clone())
        };
        let (stats, id, info) = tracker;
        stats.service_force_clear_tracker(id, &info.package_name, info.uid,
            info.long_version_code, &info.process_name, info.component.class_name(), info.persistent)
            .map_err(ActiveServicesError::Original)?;
        let mut fields = record.fields();
        fields.tracked_owner = false;
        fields.tracked_started = false;
        fields.tracked_bound = false;
        fields.tracked_executing = false;
        fields.tracked_foreground = false;
        Ok(())
    }

    fn stop_service_tracker_started(&self, record: &Arc<ServiceRecordOomReference>)
        -> Result<(), ActiveServicesError> {
        let tracker = {
            let fields = record.fields();
            if !fields.tracked_owner { return Ok(()); }
            (record.process_stats.clone().expect("same ServiceState owner"),
                fields.stats_id, fields.info.clone())
        };
        let (stats, id, info) = tracker;
        stats.service_started_stopped(id, &info.package_name, info.uid,
            info.long_version_code, &info.process_name, info.component.class_name(), info.persistent)
            .map_err(ActiveServicesError::Original)?;
        record.fields().tracked_started = false;
        Ok(())
    }

    fn service_callback_process_gone(
        &self,
        record: &Arc<ServiceRecordOomReference>,
        enqueue_oom_adj: bool,
    ) -> Result<(), ActiveServicesError> {
        let _owner = self.state.lock_owner();
        let tracker = {
            let service = record.fields();
            if service.tracked_owner {
                record.process_stats.clone().map(|stats|
                    (stats, service.stats_id, service.info.clone()))
            } else { None }
        };
        if let Some((stats, id, info)) = tracker {
            stats.service_process_gone(id, &info.package_name, info.uid,
                info.long_version_code, &info.process_name, info.component.class_name(),
                info.persistent).map_err(ActiveServicesError::Original)?;
            let mut service = record.fields();
            service.tracked_executing = false;
            service.tracked_foreground = false;
            service.tracked_bound = false;
            service.tracked_started = false;
        }
        // The original callback catch acts on this retained r even if routing
        // changed during schedule; owner clear/setProcess happen only in done.
        self.service_done_executing(record, true, true, enqueue_oom_adj, 12)
    }

    // The final connection portion of bindServiceLocked. The first client's
    // rebind decision follows the actual connection callback (and its catch).
    fn request_or_publish_binding(
        &self,
        connection: Arc<ConnectionRecord>,
        execute_foreground: bool,
    ) -> Result<(), ActiveServicesError> {
        let _owner = self.state.lock_owner();
        let (received, callback) = {
            let service = connection.service_record.fields();
            if service.running_process.is_none() {
                return Ok(());
            }
            let binding = connection.binding.fields();
            let callback = binding.received.then(|| ServiceEffect::Connected {
                connection: connection.clone(),
                live_failure_log: None,
                component: connection.alias_component.clone()
                    .unwrap_or_else(|| service.name.clone()),
                endpoint: binding.binder.clone(),
                dead: false,
            });
            let received = binding.received;
            (received, callback)
        };
        if let Some(callback) = callback {
            self.execute_effects(vec![callback])?;
        }
        let request = {
            let binding = connection.binding.fields();
            if received {
                if binding.apps.len() != 1 || !binding.do_rebind {
                    return Ok(());
                }
            } else if binding.requested {
                return Ok(());
            }
            received
        };
        self.request_service_binding(
            &connection.service_record, &connection.binding, request, execute_foreground,
        )?;
        Ok(())
    }

    // ActiveServices.requestServiceBindingLocked: no-call is success, a remote
    // failure is false, and TransactionTooLarge alone escapes this catch.
    fn request_service_binding(
        &self,
        record: &Arc<ServiceRecordOomReference>,
        binding: &Arc<IntentBindRecord>,
        rebind: bool,
        execute_foreground: bool,
    ) -> Result<bool, ActiveServicesError> {
        let _owner = self.state.lock_owner();
        let Some(app) = record.running_record() else { return Ok(false); };
        if app.application_thread_for_service().is_none() { return Ok(false); }
        {
            let fields = binding.fields();
            if (fields.requested && !rebind) || fields.apps.is_empty() {
                return Ok(true);
            }
        }
        self.bump_service_executing(record, execute_foreground, 4)?;
        // The original call rereads r.app after the synchronous OOM update.
        // Retain the selected full record, not a ProcessMap receipt/key projection.
        let app = record.running_record().ok_or_else(|| ActiveServicesError::Original(
            native_framework::native_throwable_sdk::null_pointer_failure()))?;
        let thread = app.application_thread_for_service().ok_or_else(|| ActiveServicesError::Original(
            native_framework::native_throwable_sdk::null_pointer_failure()))?;
        let sequence = {
            let mut global = self.state.lock();
            let sequence = global.services.next_bind_sequence;
            global.services.next_bind_sequence = sequence.wrapping_add(1);
            sequence
        };
        let token = ServiceToken(record.fields().token.clone());
        match self.application_threads.schedule_bind_service(
            &thread, token, &binding.intent, rebind,
            app.reported_process_state_for_service(), sequence,
        ) {
            Ok(()) => {
                let mut fields = binding.fields();
                if !rebind { fields.requested = true; }
                fields.has_bound = true;
                fields.do_rebind = false;
                Ok(true)
            }
            // Only RemoteException reaches the original catch/doneExecuting tail.
            Err(ApplicationThreadCallError::OriginalUnchecked(error)) =>
                Err(ActiveServicesError::Original(error)),
            Err(error) => {
                let message = error.to_string();
                lock_unpoisoned(&self.diagnostics).push(
                    ActiveServicesDiagnostic::ApplicationThreadCallFailed {
                        process: app.key().clone(),
                        operation: "bind",
                        message: message.clone(),
                    },
                );
                self.finish_failed_service_executions(record, 1, false, 5)?;
                match error {
                    ApplicationThreadCallError::TransactionTooLarge(_) =>
                        Err(ActiveServicesError::TransactionTooLarge(message)),
                    ApplicationThreadCallError::OriginalTransactionTooLarge(error) =>
                        Err(ActiveServicesError::OriginalTransactionTooLarge(error)),
                    ApplicationThreadCallError::OriginalUnchecked(_) => unreachable!(),
                    ApplicationThreadCallError::DeadObject(_)
                    | ApplicationThreadCallError::Remote(_)
                    | ApplicationThreadCallError::OriginalDeadObject(_)
                    | ApplicationThreadCallError::OriginalRemote(_) => Ok(false),
                }
            }
        }
    }

    fn prepare_service_creation(&self, record: &Arc<ServiceRecordOomReference>)
        -> Result<(), ActiveServicesError> {
        // This tree's original LOG_SERVICE_START_STOP is the compile-time
        // DEBUG_SERVICE=false. The enabled debug EventLog branch is not paired.
        let (uid, package, class) = {
            let service = record.fields();
            (service.info.uid as i32, service.name.package_name().to_owned(),
                service.name.class_name().to_owned())
        };
        native_framework::native_framework_stats_log_job_client::service_launch_reported(
            uid, &package, &class);
        self.note_service_start_launch(uid, &package, &class)?;
        let package = record.fields().info.package_name.clone();
        self.package.notify_package_use_for_service(&package)
            .map_err(ActiveServicesError::Original)
    }

    #[cfg(target_os = "android")]
    fn note_service_start_launch(&self, uid: i32, package: &str, class: &str)
        -> Result<(), ActiveServicesError> {
        let owner = lock_unpoisoned(&self.battery_stats).as_ref().cloned()
            .ok_or(ActiveServicesError::NotReady("AMS BatteryStatsService member"))?;
        owner.note_service_start_launch(uid, package, class)
            .map_err(ActiveServicesError::Original)
    }

    #[cfg(target_os = "android")]
    fn note_service_stop_launch(&self, uid: i32, package: &str, class: &str)
        -> Result<(), ActiveServicesError> {
        let owner = lock_unpoisoned(&self.battery_stats).as_ref().cloned()
            .ok_or(ActiveServicesError::NotReady("AMS BatteryStatsService member"))?;
        owner.note_service_stop_launch(uid, package, class)
            .map_err(ActiveServicesError::Original)
    }

    // BatteryStatsService is a device owner. Keep the pre-existing host-test boundary
    // explicit instead of creating a second statistics owner or reporting fake success.
    #[cfg(not(target_os = "android"))]
    fn note_service_start_launch(&self, _uid: i32, _package: &str, _class: &str)
        -> Result<(), ActiveServicesError> {
        Err(ActiveServicesError::NotReady("BatteryStatsService.noteServiceStartLaunch owner body"))
    }

    #[cfg(not(target_os = "android"))]
    fn note_service_stop_launch(&self, _uid: i32, _package: &str, _class: &str)
        -> Result<(), ActiveServicesError> {
        Err(ActiveServicesError::NotReady("BatteryStatsService.noteServiceStopLaunch owner body"))
    }

    // The original postNotification runs inside the creation try, before created=true.
    fn post_service_creation_notification(
        &self,
        process: &ProcessSnapshot,
        record: &Arc<ServiceRecordOomReference>,
    ) -> Result<(), ActiveServicesError> {
        let notification = {
            let service = record.fields();
            service.foreground_notification.clone().and_then(|payload| {
                (service.oom.is_foreground() && service.foreground_id != 0).then(|| {
                    ServiceEffect::PostForegroundNotification {
                        notification: ForegroundServiceNotification {
                            component: service.name.clone(),
                            package_name: service.info.package_name.clone(),
                            uid: service.info.uid,
                            user_id: service.user_id,
                            notification_id: service.foreground_id,
                            payload,
                            foreground_service_type: service.oom.foreground_service_type(),
                        },
                        record: Arc::clone(record),
                        instance_name: service.instance_name.clone(),
                        process: Some(Box::new(process.clone())),
                    }
                })
            })
        };
        if let Some(notification) = notification {
            self.execute_effects(vec![notification])?;
        }
        Ok(())
    }

    // The successful half uses the entered original psr even if callbacks alter routing.
    fn service_created(&self, app: &ProcessServiceReference,
        record: &Arc<ServiceRecordOomReference>, execute_foreground: bool, new_service: bool)
        -> Result<(), ActiveServicesError> {
        if record.fields().allowlist_manager { app.set_allowlist_manager(true); }
        let binding_count = record.fields().bindings.len();
        for index in (0..binding_count).rev() {
            let binding = Arc::clone(&record.fields().bindings[index]);
            if !self.request_service_binding(record, &binding, false, execute_foreground)? {
                break;
            }
        }
        // A binding transaction can fail or reenter the owner. Only now consume
        // pendingStarts and increment delivery counts / start execution nesting.
        {
            let mut global = self.state.lock();
            if let Some(activity_change) = global.services
                .update_service_client_activities_locked(app, None) {
                let dependencies = global.services.lru_dependencies_for_client_record(app);
                global.processes.update_lru_service_record(app, activity_change, None, &dependencies);
            }
        }
        if new_service { self.add_bound_client_uids_of_new_service(app, record)?; }
        {
            let mut service = record.fields();
            if record.start_requested() && service.call_start && service.pending_starts.is_empty() {
                let id = service.next_start_id();
                service.pending_starts.push(StartItem { task_removed: false, id,
                    intent: None, owner_payload: Vec::new(), delivered_uptime_millis: 0,
                    delivery_count: 0, done_executing_count: 0 });
            }
        }
        let starts = {
            let mut global = self.state.lock();
            let service_id = record.id_for_process_services();
            send_service_args_locked(record, &mut global.services, service_id, execute_foreground, &self.config,
            )
        };
        self.execute_effects(starts)
    }

    fn execute_effects(&self, effects: Vec<ServiceEffect>) -> Result<(), ActiveServicesError> {
        for effect in effects {
            let effect_record = match &effect {
                ServiceEffect::Create { record, .. }
                | ServiceEffect::StartArgs { record, .. }
                | ServiceEffect::Bind { record, .. }
                | ServiceEffect::Timeout { record, .. } => Some(Arc::clone(record)),
                _ => None,
            };
            let failure = match effect {
                ServiceEffect::ReleaseConnectionRecord(connection) => { drop(connection); None }
                ServiceEffect::Create {
                    app,
                    process_snapshot,
                    application_thread,
                    service,
                    info,
                    execute_foreground,
                    new_service,
                    ..
                } => {
                    let receipt = *process_snapshot;
                    let record = effect_record.as_ref().expect("create ServiceRecord");
                    let created = self.prepare_service_creation(record).and_then(|()| {
                        self.application_threads.schedule_create_service(
                            &application_thread, service, &info,
                            app.reported_process_state_for_service())
                            .map_err(ActiveServicesError::ApplicationThread)?;
                        self.post_service_creation_notification(&receipt, record)
                    });
                    match created {
                        Ok(()) => {
                            // created is true before bindings/client callbacks; their failure
                            // does not enter the creation finally's !created cleanup.
                            self.service_created(&app, record, execute_foreground, new_service)?;
                            None
                        }
                        Err(error) => {
                            let death_cleanup = if matches!(&error, ActiveServicesError::ApplicationThread(
                                ApplicationThreadCallError::DeadObject(_)
                                | ApplicationThreadCallError::OriginalDeadObject(_))) {
                                native_framework::native_log_output::warning(
                                    native_framework::native_log_output::SYSTEM, "ActivityManager",
                                    &format!("Application dead when creating service {}",
                                        record.diagnostic()));
                                self.process_list.application_thread_call_died(&receipt)
                                    .map(|_| ()).map_err(ActiveServicesError::Original)
                            } else { Ok(()) };
                            // Always run finally on these exact r/psr roots, including
                            // after appDied has removed/replaced the routing entries.
                            self.failed_service_creation(record, &app, new_service)?;
                            death_cleanup?;
                            return Err(error);
                        }
                    }
                }
                ServiceEffect::StartArgs {
                    args,
                    ..
                } => {
                    let count = args.len();
                    let record = effect_record.as_ref().expect("start ServiceRecord");
                    let app = record.running_record();
                    let result = self.service_callback_target(record, app.as_ref())
                        .and_then(|(thread, token)| self.application_threads
                            .schedule_service_args(&thread, token, &args));
                    result.err().map(|error| (app, "start", error, count))
                }
                ServiceEffect::Bind {
                    binding,
                    rebind,
                    execute_foreground,
                    ..
                } => {
                    self.request_service_binding(
                        effect_record.as_ref().expect("bind ServiceRecord"),
                        &binding, rebind, execute_foreground,
                    )?;
                    None
                }
                ServiceEffect::Timeout {
                    start_id,
                    ..
                } => {
                    let record = effect_record.as_ref().expect("timeout ServiceRecord");
                    let app = record.running_record();
                    let result = self.service_callback_target(record, app.as_ref())
                        .and_then(|(thread, token)| self.application_threads
                            .schedule_timeout_service(&thread, token, start_id));
                    result.err().map(|error| (app, "timeout", error, 0))
                }
                ServiceEffect::Connected {
                    connection,
                    live_failure_log,
                    component,
                    endpoint,
                    dead,
                } => {
                    if let Err(failure) =
                        self.connections
                            .connected(&connection.callback, &component, endpoint.as_ref(), dead)
                    {
                        let error = ApplicationThreadCallError::OriginalUnchecked(failure);
                        if error.outside_exception_catch() {
                            return Err(ActiveServicesError::ApplicationThread(error));
                        }
                        let failure = error.into_callback_failure();
                        let mut message = format!("Failure {} service {} to connection ",
                            if dead { "disconnecting" } else { "sending" },
                            connection.service_record.instance_name.flatten_to_short_string())
                            .to_utf16_vec();
                        let log_connection = match &live_failure_log {
                            Some((list, index)) => list.get_for_failure_log(*index)
                                .map_err(ActiveServicesError::Original)?,
                            None => connection.clone(),
                        };
                        message.extend(self.connections.binder_to_string_utf16(&log_connection.callback)
                            .map_err(ActiveServicesError::Original)?);
                        let log_client = match &live_failure_log {
                            Some((list, index)) => list.get_for_failure_log(*index)
                                .map_err(ActiveServicesError::Original)?,
                            None => connection.clone(),
                        };
                        message.extend(format!(" (in {})", log_client.client_record.key().process_name)
                            .encode_utf16());
                        let readout = native_throwable_sdk::borrowed_readout(&failure)
                            .ok_or_else(|| ActiveServicesError::Original(failure.clone()))?;
                        unsafe { native_framework::native_log_output::write_exception_utf16(
                            native_framework::native_log_output::SYSTEM, 5,
                            &"ActivityManager".to_utf16_vec(), &message,
                            readout) }
                            .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)
                            .map_err(ActiveServicesError::Original)?;
                        lock_unpoisoned(&self.diagnostics).push(
                            ActiveServicesDiagnostic::ConnectionCallbackFailed {
                                connection: connection.callback.clone(),
                                message: failure.to_string(),
                            },
                        );
                    }
                    None
                }
                ServiceEffect::CancelRestart { token } => {
                    let handler = lock_unpoisoned(&self.restart_events).clone();
                    if let Some(handler) = handler {
                        handler.handler().remove_callbacks(token, None);
                    }
                    None
                }
                ServiceEffect::ScheduleTimeout {
                    event,
                    delay_millis,
                    token,
                } => {
                    self.enqueue_service_timeout(event, delay_millis, token);
                    None
                }
                ServiceEffect::CancelTimeout { token } => {
                    let handler = lock_unpoisoned(&self.timeout_events).clone();
                    if let Some(handler) = handler {
                        let _ = handler.handler().remove_messages_with_token(12, Some(token));
                    }
                    None
                }
                ServiceEffect::ScheduleForegroundEvent {
                    event,
                    delay_millis,
                    token,
                } => {
                    self.enqueue_foreground_event(event, delay_millis, token);
                    None
                }
                ServiceEffect::CancelForegroundTimeout { token } => {
                    if let Some(handler) = lock_unpoisoned(&self.foreground_events).as_ref() {
                        let _ = handler.handler().remove_callbacks_and_messages(Some(token));
                    }
                    None
                }
                ServiceEffect::LogForegroundServiceApiEvent { event } => {
                    self.dispatch_foreground_service_api_events(vec![event]);
                    None
                }
                ServiceEffect::UpdateNumForegroundServices => {
                    self.update_num_foreground_services();
                    None
                }
                ServiceEffect::PostForegroundNotification {
                    notification,
                    record,
                    instance_name,
                    process,
                } => {
                    self.enqueue_foreground_event(
                        ForegroundServiceEvent::PostNotification {
                            notification,
                            record,
                            instance_name,
                            process,
                        },
                        0,
                        None,
                    );
                    None
                }
                ServiceEffect::CancelForegroundNotification {
                    component,
                    package_name,
                    uid,
                    user_id,
                    notification_id,
                } => {
                    self.enqueue_foreground_event(
                        ForegroundServiceEvent::CancelNotification {
                            component,
                            package_name,
                            uid,
                            user_id,
                            notification_id,
                        },
                        0,
                        None,
                    );
                    None
                }
                ServiceEffect::DetachForegroundNotification {
                    component,
                    package_name,
                    uid,
                    user_id,
                    notification_id,
                } => {
                    self.enqueue_foreground_event(
                        ForegroundServiceEvent::DetachNotification {
                            component,
                            package_name,
                            uid,
                            user_id,
                            notification_id,
                        },
                        0,
                        None,
                    );
                    None
                }
                ServiceEffect::CrashForegroundServiceDidNotStart { process, component } => {
                    if let Some(process) = self.process_list.snapshot(&process) {
                        self.enqueue_foreground_event(
                            ForegroundServiceEvent::CrashDidNotStart {
                                process: process.key,
                                pid: process.pid,
                                start_seq: process.start_seq,
                                component,
                            },
                            0,
                            None,
                        );
                    }
                    None
                }
                ServiceEffect::UpdateLru {
                    record,
                    client,
                    activity_change,
                } => {
                    let mut global = self.state.lock();
                    let dependencies = global.services.lru_dependencies_for_client_record(&record);
                    global.processes.update_lru_service_record(&record,
                        activity_change, client.as_ref(), &dependencies);
                    None
                }
                ServiceEffect::DoneExecuting { record, in_destroying, finishing, enqueue_oom_adj, reason } => {
                    self.service_done_executing(&record, in_destroying, finishing, enqueue_oom_adj, reason)?;
                    None
                }
                ServiceEffect::BumpExecuting { record, foreground, reason } => {
                    self.bump_service_executing(&record, foreground, reason)?;
                    None
                }
                ServiceEffect::UpdateOomAdj { process } => {
                    self.oom_adjuster.update_process(process);
                    None
                }
                ServiceEffect::StartForegroundAppOp {
                    component,
                    package_name,
                    uid,
                } => {
                    if let Err(message) = self.appops.start_foreground_operation(uid, &package_name)
                    {
                        lock_unpoisoned(&self.diagnostics).push(
                            ActiveServicesDiagnostic::ForegroundAppOpFailed {
                                component,
                                operation: "start",
                                message,
                            },
                        );
                    }
                    None
                }
                ServiceEffect::FinishForegroundAppOp {
                    component,
                    package_name,
                    uid,
                } => {
                    if let Err(message) =
                        self.appops.finish_foreground_operation(uid, &package_name)
                    {
                        lock_unpoisoned(&self.diagnostics).push(
                            ActiveServicesDiagnostic::ForegroundAppOpFailed {
                                component,
                                operation: "finish",
                                message,
                            },
                        );
                    }
                    None
                }
            };
            if let Some((app, operation, error, count)) = failure {
                let record = effect_record.as_ref().expect("failed application-thread ServiceRecord");
                if error.outside_exception_catch() {
                    return Err(ActiveServicesError::ApplicationThread(error));
                }
                let message = error.to_string();
                lock_unpoisoned(&self.diagnostics).push(
                    ActiveServicesDiagnostic::ApplicationThreadCallFailed {
                        process: app.as_ref().map_or_else(|| record.fields().process.clone(),
                            |app| app.key().clone()),
                        operation,
                        message: message.clone(),
                    },
                );
                if operation == "unbind" || operation == "stop" {
                    // Both original catches include TransactionTooLarge/DeadObject;
                    // neither forwards TTL or gates the retained r on a process receipt.
                    self.log_service_callback_failure(record, &error,
                        if operation == "unbind" { "Exception when unbinding service" }
                        else { "Exception when destroying service" }, true)?;
                    self.service_callback_process_gone(record, false)?;
                    continue;
                }
                if operation == "timeout" {
                    match error {
                        ApplicationThreadCallError::OriginalUnchecked(error) =>
                            return Err(ActiveServicesError::Original(error)),
                        _ => {
                            let suffix = match &error {
                                ApplicationThreadCallError::OriginalDeadObject(failure)
                                | ApplicationThreadCallError::OriginalRemote(failure)
                                | ApplicationThreadCallError::OriginalTransactionTooLarge(failure) =>
                                    native_framework::native_throwable_sdk::callback_failure_to_string(failure)
                                        .map_err(ActiveServicesError::Original)?,
                                error => error.to_string().to_utf16_vec(),
                            };
                            let mut message = "Exception from scheduleTimeoutService: "
                                .to_utf16_vec();
                            message.extend(suffix);
                            native_framework::native_log_println::println_buffer(
                                native_framework::native_log_output::SYSTEM, 5,
                                &"ActivityManager".to_utf16_vec(), &message);
                            continue;
                        }
                    }
                }
                self.log_service_callback_failure(record, &error,
                    if matches!(&error, ApplicationThreadCallError::OriginalUnchecked(_)) {
                        "Unexpected exception"
                    } else { "Failed delivering service starts" }, false)?;
                self.finish_failed_service_executions(record, count, true, 19)?;
                self.oom_adjuster.update_pending_service_targets(19)
                    .map_err(ActiveServicesError::Original)?;
                match error {
                    ApplicationThreadCallError::TransactionTooLarge(_) => {
                        return Err(ActiveServicesError::TransactionTooLarge(message));
                    }
                    ApplicationThreadCallError::OriginalTransactionTooLarge(cause) => {
                        return Err(ActiveServicesError::OriginalTransactionTooLarge(cause));
                    }
                    ApplicationThreadCallError::DeadObject(_)
                    | ApplicationThreadCallError::OriginalDeadObject(_)
                    | ApplicationThreadCallError::Remote(_)
                    | ApplicationThreadCallError::OriginalRemote(_)
                    | ApplicationThreadCallError::OriginalUnchecked(_) => {}
                }
            }
        }
        Ok(())
    }
}

impl ProcessLifecycleHooks for ActiveServicesProcessLifecycleHooks {
    fn process_finished_attach(
        &self,
        state: &SharedActivityManagerState,
        process: &ProcessSnapshot,
        record: &ProcessServiceReference,
    ) -> Result<bool, CallbackFailure> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(false);
        };
        inner.process_finished_attach(state, process, record)
            .map_err(ActiveServicesError::into_callback_failure)
    }

    fn process_died_locked(
        &self,
        _state: &mut ActivityManagerState,
        death: &ProcessDeathResult,
        allow_restart: bool,
        phase: ProcessDeathPhase,
    ) -> Option<ProcessLifecyclePostAction> {
        if !matches!(phase, ProcessDeathPhase::All | ProcessDeathPhase::Services) { return None; }
        let inner = self.inner.upgrade()?;
        let death = death.clone();
        Some(Box::new(move || {
            inner.process_died(&death, allow_restart)
                .map_err(ActiveServicesError::into_callback_failure)
        }))
    }

    fn process_start_timed_out_locked(
        &self,
        _state: &mut ActivityManagerState,
        target: super::process::ProcessStartTimeoutTarget<'_>,
    ) -> Option<ProcessLifecyclePostAction> {
        if matches!(target, super::process::ProcessStartTimeoutTarget::PredecessorSuccessor(_, phase)
            if phase != super::process::ProcessStartTimeoutPhase::Services) { return None; }
        let inner = self.inner.upgrade()?;
        let record = target.record().clone();
        Some(Box::new(move || {
            inner.process_start_timed_out(&record)
                .map_err(ActiveServicesError::into_callback_failure)
        }))
    }
}

fn log_foreground_service_started_locked(
    record: &Arc<ServiceRecordOomReference>,
    services: &mut ActiveServicesState,
    service_id: ServiceId,
) -> Vec<ServiceEffect> {
    let service = record.fields();
    let Ok(uid) = i32::try_from(service.info.uid) else {
        log::error!(
            "FGS API logger rejected unsigned uid={} for {}",
            service.info.uid,
            service.name
        );
        return Vec::new();
    };
    let component = service.name.clone();
    let foreground_service_type = service.oom.foreground_service_type();
    drop(service);
    let requests = services
        .foreground_service_logger
        .foreground_service_started(
            uid,
            service_id,
            &component,
            foreground_service_type,
            wall_time_millis(),
        );
    materialize_foreground_service_api_events(services, requests)
        .into_iter()
        .map(|event| ServiceEffect::LogForegroundServiceApiEvent { event })
        .collect()
}

fn log_foreground_service_stopped_locked(
    record: &Arc<ServiceRecordOomReference>,
    services: &mut ActiveServicesState,
    service_id: ServiceId,
) -> Vec<ServiceEffect> {
    let service = record.fields();
    let Ok(uid) = i32::try_from(service.info.uid) else {
        log::error!(
            "FGS API logger rejected unsigned uid={} for {}",
            service.info.uid,
            service.name
        );
        return Vec::new();
    };
    let component = service.name.clone();
    let foreground_service_type = service.oom.foreground_service_type();
    drop(service);
    let requests = services
        .foreground_service_logger
        .foreground_service_stopped(
            uid,
            service_id,
            &component,
            foreground_service_type,
            wall_time_millis(),
        );
    materialize_foreground_service_api_events(services, requests)
        .into_iter()
        .map(|event| ServiceEffect::LogForegroundServiceApiEvent { event })
        .collect()
}

fn materialize_foreground_service_api_events(
    services: &ActiveServicesState,
    requests: Vec<foreground_service_logger::ApiEventRequest>,
) -> Vec<ForegroundServiceApiEvent> {
    requests
        .into_iter()
        .filter_map(|request| match request.target {
            foreground_service_logger::ApiEventTarget::Service(service_id) => {
                let service = services.services.get(&service_id)?;
                let uid = i32::try_from(service.info.uid).ok()?;
                let create_elapsed_realtime_millis =
                    i64::try_from(service.create_elapsed_realtime_millis).unwrap_or(i64::MAX);
                let foreground_exit_uptime_millis =
                    i64::try_from(service.foreground_exit_uptime_millis).unwrap_or(i64::MAX);
                Some(ForegroundServiceApiEvent {
                    uid,
                    association: Some(ForegroundServiceApiAssociation {
                        component: service.instance_name.clone(),
                        uid: service.info.uid,
                        allow_start_foreground: service.allow_start_foreground,
                        allow_while_in_use_permission_in_fgs: service.oom.allow_while_in_use_permission_in_fgs(),
                        target_sdk_version: service.info.target_sdk_version,
                        recent_calling_uid: service.recent_calling_uid,
                        start_foreground_count: service.start_foreground_count,
                        foreground_service_type: service.oom.foreground_service_type(),
                    }),
                    api_state: request.api_state,
                    api_type: request.api_type,
                    timestamp_millis: request.timestamp_millis,
                    api_duration_before_fgs_start_millis: request
                        .first_fgs_timestamp_millis
                        .unwrap_or(create_elapsed_realtime_millis)
                        .wrapping_sub(request.timestamp_millis),
                    api_duration_after_fgs_end_millis: request.timestamp_millis.wrapping_sub(
                        request
                            .last_fgs_timestamp_millis
                            .unwrap_or(foreground_exit_uptime_millis),
                    ),
                })
            }
            foreground_service_logger::ApiEventTarget::NoForegroundService { uid } => {
                Some(ForegroundServiceApiEvent {
                    uid,
                    association: None,
                    api_state: request.api_state,
                    api_type: request.api_type,
                    timestamp_millis: request.timestamp_millis,
                    api_duration_before_fgs_start_millis: 0,
                    api_duration_after_fgs_end_millis: request
                        .last_fgs_timestamp_millis
                        .map(|timestamp| request.timestamp_millis.wrapping_sub(timestamp))
                        .unwrap_or(0),
                })
            }
        })
        .collect()
}

fn wall_time_millis() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};

    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(duration) => i64::try_from(duration.as_millis()).unwrap_or(i64::MAX),
        Err(error) => -i64::try_from(error.duration().as_millis()).unwrap_or(i64::MAX),
    }
}

fn validate_binding_flags(caller: &ServiceCaller, flags: u64) -> Result<(), ActiveServicesError> {
    let system_only = BIND_SCHEDULE_LIKE_TOP_APP
        | BIND_ALLOW_WHITELIST_MANAGEMENT
        | BIND_ALLOW_INSTANT
        | BIND_ALMOST_PERCEPTIBLE;
    if !caller.system && flags & system_only != 0 {
        return Err(ActiveServicesError::InvalidBindingFlags(format!(
            "non-system caller set system-only bind flags 0x{:x}",
            flags & system_only
        )));
    }
    Ok(())
}

fn next_service_id(services: &mut ActiveServicesState) -> Result<ServiceId, ActiveServicesError> {
    services.next_service_id = services
        .next_service_id
        .checked_add(1)
        .ok_or(ActiveServicesError::IdentifierExhausted)?;
    Ok(ServiceId(services.next_service_id))
}

fn resolve_service_token_locked(
    services: &ActiveServicesState,
    token: &ServiceToken,
) -> Result<ServiceId, ActiveServicesError> {
    services
        .services_by_token
        .get(&token.0)
        .copied()
        .ok_or_else(|| ActiveServicesError::UnknownService(token.clone()))
}

fn remove_service_record_locked(
    services: &mut ActiveServicesState,
    service_id: ServiceId,
) -> Option<Arc<ServiceRecordOomReference>> {
    let record = services.services.remove(&service_id)?;
    let token = record.fields().token.clone();
    // Retirement only removes routing references. Original tracker/owner and
    // restart transitions run at their own bringDown/done/unschedule positions,
    // never as a hidden second clear when the full record leaves this table.
    services.services_by_token.remove(&token);
    Some(record)
}

fn next_connection_id(
    services: &mut ActiveServicesState,
) -> Result<ConnectionId, ActiveServicesError> {
    services.next_connection_id = services
        .next_connection_id
        .checked_add(1)
        .ok_or(ActiveServicesError::IdentifierExhausted)?;
    Ok(ConnectionId(services.next_connection_id))
}

fn find_service_locked(
    services: &ActiveServicesState,
    user_id: u32,
    intent: &Intent,
    resolved_component: &ComponentName,
    instance_component: Option<&ComponentName>,
) -> Option<ServiceId> {
    let service_map = services.service_maps.get(&user_id)?;
    if let Some(instance_component) = instance_component {
        return service_map
            .by_instance_name
            .get(instance_component)
            .copied();
    }
    intent
        .component
        .as_ref()
        .and_then(|component| service_map.by_instance_name.get(component).copied())
        .or_else(|| {
            service_map
                .by_instance_name
                .get(resolved_component)
                .copied()
        })
        .or_else(|| service_map.by_intent.get(&intent.filter_key()).copied())
}

#[allow(clippy::too_many_arguments)]
fn get_or_create_service_locked(
    services: &mut ActiveServicesState,
    intent: Intent,
    resolved: ResolvedService,
    user_id: u32,
    caller_foreground: bool,
    instance_name: Option<&str>,
    calling_package: &str,
    in_shared_isolated_process: bool,
    sdk_sandbox: Option<&SdkSandboxServiceIdentity>,
    keep_warming: impl FnOnce(&ResolvedService) -> Result<bool, ActiveServicesError>,
    make_service_map: impl FnOnce() -> ServiceMap,
) -> Result<ServiceId, ActiveServicesError> {
    if let Some(identity) = sdk_sandbox {
        if Some(identity.process_name.as_str()) != instance_name {
            return Err(ActiveServicesError::InvalidSdkSandboxIdentity(
                "ServiceRecord instance name does not match sandbox process name".to_owned(),
            ));
        }
    }
    let instance_component = if let Some(instance_name) = instance_name {
        if intent.component.is_none() {
            return Err(ActiveServicesError::InvalidServiceInstance(format!(
                "can't use custom instance name {instance_name:?} without an explicit component"
            )));
        }
        Some(ComponentName::new(
            resolved.component.package_name(),
            format!("{}:{instance_name}", resolved.component.class_name()),
        ))
    } else {
        None
    };
    services.service_maps.entry(user_id).or_insert_with(make_service_map);
    if let Some(service_id) = find_service_locked(
        services,
        user_id,
        &intent,
        &resolved.component,
        instance_component.as_ref(),
    ) {
        let service = services
            .services
            .get(&service_id)
            .ok_or(ActiveServicesError::MissingServiceRecord)?;
        if service.sdk_sandbox.as_ref() != sdk_sandbox {
            return Err(ActiveServicesError::InvalidSdkSandboxIdentity(
                "existing ServiceRecord belongs to another sandbox instance".to_owned(),
            ));
        }
        return Ok(service_id);
    }
    let service_id = next_service_id(services)?;
    let keep_warming = keep_warming(&resolved)?;
    let name = resolved.component.clone();
    let service_instance_name = instance_component.unwrap_or_else(|| name.clone());
    let intent = intent.clone_filter();
    let intent_key = intent.filter_key();
    let process_name = if let Some(identity) = sdk_sandbox {
        identity.process_name.clone()
    } else if !resolved.is_isolated() {
        resolved.process_name.clone()
    } else if in_shared_isolated_process {
        format!(
            "{calling_package}:ishared:{}",
            instance_name.unwrap_or_default()
        )
    } else {
        format!(
            "{}:{}",
            resolved.process_name,
            service_instance_name.class_name()
        )
    };
    let process_uid = sdk_sandbox.map_or(resolved.uid, |identity| identity.sandbox_uid);
    let process = ProcessKey::new(process_name, process_uid);
    let recent_calling_uid = resolved.uid;
    let recent_calling_package = None;
    let now = uptime_millis();
    let token = RawBinder::new(()).as_binder();
    services.services_by_token.insert(token.clone(), service_id);
    services.services.insert(
        service_id,
        Arc::new_cyclic(|weak| ServiceRecordOomReference {
            running_root: Mutex::new(None),
            allowed_start_root: Mutex::new(None),
            allocation: Arc::new(ServiceRecordAllocation {
                source: Mutex::new(weak.clone()),
                instance_name: service_instance_name.clone(),
                application_uid: resolved.uid,
                process_name: resolved.process_name.clone(),
                process_stats: services.process_stats.clone(),
                running_record: Mutex::new(None),
                start_requested: AtomicBool::new(false),
                last_activity_uptime_millis: AtomicU64::new(now),
                last_top_almost_perceptible_bind_request: AtomicI64::new(0),
                is_foreground: AtomicBool::new(false),
                foreground_service_type: AtomicU32::new(FOREGROUND_SERVICE_TYPE_NONE),
                allow_while_in_use_permission_in_fgs: AtomicBool::new(false),
                keep_warming: AtomicBool::new(keep_warming),
                connections: ServiceConnections::default(),
            data: Mutex::new(ServiceRecordData {
            stats_id: service_id.0,
            token,
            name,
            instance_name: service_instance_name.clone(),
            defining_package_name: resolved.defining_package_name.clone(),
            defining_uid: resolved.defining_uid,
            intent_key: intent_key.clone(),
            intent: intent.clone(),
            info: resolved,
            user_id,
            process,
            sdk_sandbox: sdk_sandbox.cloned(),
            in_shared_isolated_process,
            running_process: None,
            application_thread: None,
            process_state_on_request: 0,
            allowed_bg_activity_starts_by_binding: false,
            background_privileges_by_start: Vec::new(),
            background_privileges_by_start_merged: BackgroundStartPrivileges::None,
            app_allowing_bg_activity_starts_by_start: None,
            cleanup_bg_activity_starts_by_start_callback: None,
            pending_connection_group: 0,
            pending_connection_importance: 0,
            bindings: Vec::new(),
            pending_starts: Vec::new(),
            delivered_starts: Vec::new(),
            last_start_id: 0,
            stop_if_killed: false,
            call_start: false,
            created_from_foreground: caller_foreground,
            execute_nesting: 0,
            execute_foreground: false,
            allowlist_manager: false,
            executing_start_uptime_millis: 0,
            foreground_required: false,
            foreground_waiting: false,
            foreground_id: 0,
            foreground_notification: None,
            create_elapsed_realtime_millis: elapsed_realtime_millis(),
            destroy_uptime_millis: 0,
            foreground_exit_uptime_millis: 0,
            foreground_start_op_active: false,
            allow_start_foreground: false,
            start_foreground_count: 0,
            short_fgs_info: None,
            short_fgs_generation: 0,
            short_fgs_timeout_token: ObjectToken::new(),
            recent_calling_pid: -1,
            recent_calling_uid,
            recent_calling_package,
            is_not_app_component_usage: false,
            recent_background_start_privileges: BackgroundStartPrivileges::None,
            foreground_timeout_generation: 0,
            foreground_timeout_token: ObjectToken::new(),
            destroying: false,
            restart_time_uptime_millis: 0,
            crash_count: 0,
            restart_count: 0,
            total_restart_count: 0,
            restart_delay_millis: 0,
            next_restart_uptime_millis: 0,
            earliest_restart_uptime_millis: 0,
            restart_scheduling_uptime_millis: 0,
                restart_token: CallbackToken::new(),
            restarter_service: Some(weak.clone()),
            tracked_started: false,
            stats_bound_active: false,
            tracked_bound: false,
            tracked_executing: false,
            tracked_foreground: false,
            tracked_owner: false,
            tracked_restarting: false,
            }),
            }),
        }),
    );
    let records = &services.services;
    let map = services.service_maps.get_mut(&user_id).expect("retrieved ServiceMap");
    let component_hash = service_instance_name.java_hash_code();
    if let Some(previous) = map.by_instance_name.insert(service_instance_name, service_id) {
        let position = map.by_instance_order.iter().position(|id| *id == previous)
            .expect("ServiceMap lookup and valueAt indexes disagree");
        map.by_instance_order[position] = service_id;
    } else {
        // ArrayMap.put appends a new colliding key after its existing hash chain; replacing
        // an equal key above retains its original position. Read hashes from the same records.
        let position = map.by_instance_order.iter().position(|id| {
            records.get(id).expect("ServiceMap contains a removed ServiceRecord")
                .instance_name.java_hash_code() > component_hash
        }).unwrap_or(map.by_instance_order.len());
        map.by_instance_order.insert(position, service_id);
    }
    map.by_intent.insert(intent_key, service_id);
    Ok(service_id)
}

fn schedule_service_timeout_effect_locked(
    record: &mut ExecutingServicesRecord,
    process: ProcessKey,
    config: &ActiveServicesConfig,
) -> ServiceEffect {
    record.timeout_generation = record.timeout_generation.saturating_add(1);
    ServiceEffect::ScheduleTimeout {
        event: ServiceTimeoutEvent {
            process,
            app: record.process.clone(),
            generation: record.timeout_generation,
            timeout_token: record.timeout_token,
        },
        delay_millis: if record.process.should_execute_services_foreground() {
            config.service_timeout_millis
        } else {
            config.service_background_timeout_millis
        },
        token: record.timeout_token,
    }
}

fn bump_service_executing_locked(
    record: &Arc<ServiceRecordOomReference>,
    _services: &mut ActiveServicesState,
    foreground: bool,
    _config: &ActiveServicesConfig,
    reason: i32,
) -> Vec<ServiceEffect> {
    vec![ServiceEffect::BumpExecuting { record: Arc::clone(record), foreground, reason }]
}

fn service_done_executing_locked(
    record: &Arc<ServiceRecordOomReference>,
    _services: &mut ActiveServicesState,
    in_destroying: bool,
    finishing: bool,
    enqueue_oom_adj: bool,
    reason: i32,
) -> Vec<ServiceEffect> {
    vec![ServiceEffect::DoneExecuting {
        record: Arc::clone(record), in_destroying, finishing, enqueue_oom_adj, reason,
    }]
}

fn schedule_foreground_transition_if_needed_locked(
    record: &Arc<ServiceRecordOomReference>,
    _services: &mut ActiveServicesState,
    service_id: ServiceId,
    config: &ActiveServicesConfig,
) -> Vec<ServiceEffect> {
    let mut service = record.fields();
    if !service.foreground_required || service.foreground_waiting {
        return Vec::new();
    }
    if service.oom.is_foreground() {
        service.foreground_required = false;
        return Vec::new();
    }
    service.foreground_waiting = true;
    service.foreground_timeout_generation = service.foreground_timeout_generation.saturating_add(1);
    vec![ServiceEffect::ScheduleForegroundEvent {
        event: ForegroundServiceEvent::TransitionTimeout {
            service: service_id,
            record: Arc::clone(record),
            generation: service.foreground_timeout_generation,
        },
        delay_millis: config.service_start_foreground_timeout_millis,
        token: Some(service.foreground_timeout_token),
    }]
}

fn is_short_foreground_service(service: &ServiceRecord) -> bool {
    service.oom.start_requested()
        && service.oom.is_foreground()
        && service.oom.foreground_service_type() == FOREGROUND_SERVICE_TYPE_SHORT_SERVICE
}

fn clear_short_fgs_tracking_locked(service: &mut ServiceRecord) -> Vec<ServiceEffect> {
    if service.short_fgs_info.take().is_none() {
        return Vec::new();
    }
    service.short_fgs_generation = service.short_fgs_generation.saturating_add(1);
    vec![ServiceEffect::CancelForegroundTimeout {
        token: service.short_fgs_timeout_token,
    }]
}

fn maybe_update_short_fgs_tracking_locked(
    service: &mut ServiceRecord,
    service_id: ServiceId,
    extend_timeout: bool,
    config: &ActiveServicesConfig,
) -> Vec<ServiceEffect> {
    if !is_short_foreground_service(service) {
        return clear_short_fgs_tracking_locked(service);
    }
    if service.short_fgs_info.is_some() && !extend_timeout {
        let data: &mut ServiceRecordData = service;
        if let Some(info) = data.short_fgs_info.as_mut() {
            // A new startService delivery changes the startId reported to onTimeout, but calling
            // startForeground(SHORT_SERVICE) without BFSL eligibility does not move the deadline.
            info.start_foreground_count = data.start_foreground_count;
            info.start_id = data.last_start_id;
        }
        return Vec::new();
    }

    service.short_fgs_generation = service.short_fgs_generation.saturating_add(1);
    let generation = service.short_fgs_generation;
    let start_uptime_millis = uptime_millis();
    service.short_fgs_info = Some(ShortFgsInfo {
        start_uptime_millis,
        proc_state_demote_uptime_millis: start_uptime_millis
            .saturating_add(config.short_fgs_timeout_millis)
            .saturating_add(config.short_fgs_proc_state_extra_wait_millis),
        start_foreground_count: service.start_foreground_count,
        start_id: service.last_start_id,
        generation,
    });
    vec![
        ServiceEffect::CancelForegroundTimeout {
            token: service.short_fgs_timeout_token,
        },
        ServiceEffect::ScheduleForegroundEvent {
            event: ForegroundServiceEvent::ShortTimeout {
                service: service_id,
                record: Arc::clone(service.oom),
                generation,
            },
            delay_millis: config.short_fgs_timeout_millis,
            token: Some(service.short_fgs_timeout_token),
        },
    ]
}

fn short_fgs_event_is_current(
    service: &ServiceRecord,
    generation: u64,
    target_uptime_millis: u64,
    now_uptime_millis: u64,
) -> bool {
    let Some(info) = service.short_fgs_info else {
        return false;
    };
    service.running_process.is_some()
        && service.application_thread.is_some()
        && !service.destroying
        && is_short_foreground_service(service)
        && info.generation == generation
        && info.start_foreground_count == service.start_foreground_count
        && target_uptime_millis <= now_uptime_millis
}

fn send_service_args_locked(
    record: &Arc<ServiceRecordOomReference>,
    services: &mut ActiveServicesState,
    service_id: ServiceId,
    execute_foreground: bool,
    config: &ActiveServicesConfig,
) -> Vec<ServiceEffect> {
    let starts = {
        let mut service = record.fields();
        let count = service.pending_starts.len();
        if count == 0 { return Vec::new(); }
        let mut args = Vec::new();
        while !service.pending_starts.is_empty() {
            let mut start = service.pending_starts.remove(0);
            if start.intent.is_none() && count > 1 {
                continue;
            }
            start.delivered_uptime_millis = uptime_millis();
            start.delivery_count = start.delivery_count.wrapping_add(1);
            let flags = if start.delivery_count > 1 { 0x2 } else { 0 }
                | if start.done_executing_count > 0 {
                    0x1
                } else {
                    0
                };
            args.push(ServiceStartArgs {
                task_removed: start.task_removed,
                start_id: start.id,
                flags,
                intent: start.intent.clone(),
                owner_payload: start.owner_payload.clone(),
            });
            service.delivered_starts.push(start);
        }
        args
    };
    let mut effects = Vec::new();
    for _ in 0..starts.len() {
        effects.extend(bump_service_executing_locked(record, services,
            execute_foreground,
            config,
            0,
        ));
    }
    if !starts.is_empty() {
        effects.extend(schedule_foreground_transition_if_needed_locked(record, services, service_id, config,
        ));
    }
    effects.push(ServiceEffect::StartArgs {
        record: Arc::clone(record),
        args: starts,
    });
    effects
}

fn request_binding_locked(
    record: &Arc<ServiceRecordOomReference>,
    _services: &mut ActiveServicesState,
    _service_id: ServiceId,
    binding: &Arc<IntentBindRecord>,
    rebind: bool,
    execute_foreground: bool,
) -> Vec<ServiceEffect> {
    vec![ServiceEffect::Bind { record: Arc::clone(record), binding: Arc::clone(binding),
        rebind, execute_foreground }]
}

fn remove_connection_routing_locked(
    services: &mut ActiveServicesState,
    connection: &Arc<ConnectionRecord>,
) {
    let removed = services.connections.remove(&connection.id);
    debug_assert!(removed.as_ref().map_or(true, |old| Arc::ptr_eq(old, connection)));
    // Keep the original connection root through removeConnection's complete tail.
    drop(removed);
    if let Some(ids) = services.connections_by_callback.get_mut(&connection.callback) {
        ids.retain(|id| *id != connection.id);
        if ids.is_empty() { services.connections_by_callback.remove(&connection.callback); }
    }
    // The existing debug-association projection is not the original gated
    // AMS.mAssociations consumer; do not count it as stopAssociationLocked.
    if lock_unpoisoned(&connection.app_binding.connections).is_empty() {
        connection.binding.fields().apps.retain(|app| !Arc::ptr_eq(app, &connection.app_binding));
    }
}
fn has_auto_create_connections(services: &ActiveServicesState, service_id: ServiceId) -> bool {
    services.services.reference(&service_id).map_or(false, |record| record.has_auto_create())
}

fn unschedule_service_restart_locked(
    record: &Arc<ServiceRecordOomReference>,
    services: &mut ActiveServicesState,
    service_id: ServiceId,
    calling_uid: u32,
    force: bool,
) -> Option<ServiceEffect> {
    let service = record.fields();
    if !force && service.restart_delay_millis == 0 {
        return None;
    }
    let token = service.restart_token;
    let service_uid = service.info.uid;
    drop(service);
    let removed = services.restarting_services.contains(&service_id);
    services.restarting_services.retain(|id| *id != service_id);
    if removed { clear_restarting_if_needed_locked(record, services, service_id); }
    if removed || calling_uid != service_uid {
        {
            let mut service = record.fields();
            service.restart_count = 0;
            service.restart_delay_millis = 0;
            service.restart_time_uptime_millis = 0;
            service.next_restart_uptime_millis = 0;
        }
    }
    Some(ServiceEffect::CancelRestart { token })
}

fn clear_restarting_if_needed_locked(record: &Arc<ServiceRecordOomReference>, services: &mut ActiveServicesState,
    _service_id: ServiceId) {
    let service = record.fields();
    if !service.tracked_restarting { return; }
    let package = service.info.package_name.clone();
    let uid = service.info.uid;
    let version = service.info.long_version_code;
    let class_name = service.info.component.class_name().to_owned();
    drop(service);
    let still_tracking = services.restarting_services.iter().any(|other_id| {
        services.services.get(other_id).map_or(false, |other| {
            other.tracked_restarting && other.info.package_name == package
                && other.info.uid == uid && other.info.long_version_code == version
                && other.info.component.class_name() == class_name
        })
    });
    if !still_tracking {
        {
            let mut service = record.fields();
            service.set_restarting_tracker(false, uptime_millis());
        }
    }
}

fn should_cancel_foreground_notification_locked(
    record: &Arc<ServiceRecordOomReference>,
    services: &ActiveServicesState,
    service_id: ServiceId,
) -> bool {
    let service = record.fields();
    if service.foreground_notification.is_none() || service.foreground_id == 0 {
        return false;
    }
    let user_id = service.user_id;
    let package = service.info.package_name.clone();
    let notification_id = service.foreground_id;
    drop(service);
    !services.services.iter().any(|(other_id, other)| {
        *other_id != service_id
            && other.user_id == user_id
            && other.info.package_name == package
            && other.oom.is_foreground()
            && other.foreground_id == notification_id
    })
}


fn remove_delivered_start(service: &mut ServiceRecord, start_id: i32, task_removed: bool) {
    if let Some(index) = service
        .delivered_starts
        .iter()
        .position(|start| start.id == start_id && start.task_removed == task_removed)
    {
        service.delivered_starts.remove(index);
    }
}

fn service_snapshot(
    services: &ActiveServicesState,
    service_id: ServiceId,
) -> Option<ServiceSnapshot> {
    let service = services.services.get(&service_id)?;
    let connections = service.oom.connections.ids()
        .into_iter()
        .filter_map(|id| services.connections.get(&id))
        .map(|connection| {
            let attributed_client = connection.attributed_client_record.as_ref()
                .map(|record| record.key().clone());
            ServiceConnectionSnapshot {
                callback: connection.callback.clone(),
                flags: connection.flags,
                client: connection.client.clone(),
                client_uid: connection.client_uid,
                client_process_name: connection.client_process_name.clone(),
                client_package_name: connection.client_package_name.clone(),
                client_label: connection.client_label,
                client_intent: connection.client_intent.clone(),
                attributed_client,
                service_dead: connection.service_dead(),
            }
        })
        .collect::<Vec<_>>();
    Some(ServiceSnapshot {
        service: ServiceToken(service.token.clone()),
        component: service.name.clone(),
        package_name: service.info.package_name.clone(),
        defining_uid: service.defining_uid,
        process: service.process.clone(),
        user_id: service.user_id,
        running: service.running_process.is_some(),
        start_requested: service.oom.start_requested(),
        pending_start_count: service.pending_starts.len(),
        delivered_start_count: service.delivered_starts.len(),
        execute_nesting: service.execute_nesting,
        execute_foreground: service.execute_foreground,
        executing_start_uptime_millis: service.executing_start_uptime_millis,
        foreground_required: service.foreground_required,
        foreground_waiting: service.foreground_waiting,
        is_foreground: service.oom.is_foreground(),
        foreground_id: service.foreground_id,
        foreground_service_type: service.oom.foreground_service_type(),
        allow_start_foreground: service.allow_start_foreground,
        allow_while_in_use_permission_in_fgs: service.oom.allow_while_in_use_permission_in_fgs(),
        start_foreground_count: service.start_foreground_count,
        short_fgs_start_uptime_millis: service.short_fgs_info.map(|info| info.start_uptime_millis),
        short_fgs_proc_state_demote_uptime_millis: service
            .short_fgs_info
            .map(|info| info.proc_state_demote_uptime_millis),
        short_fgs_start_id: service.short_fgs_info.map(|info| info.start_id),
        connection_count: connections.len(),
        connections,
        crash_count: service.crash_count,
        restart_count: service.restart_count,
        restart_delay_millis: service.restart_delay_millis,
        next_restart_uptime_millis: service.next_restart_uptime_millis,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::process::{ProcessSpawnRequest, ProcessSpawnResult, ProcessSpawner};
    use binder::{binder_impl::Binder as RawBinder, Interface};
    use native_handler_runtime::{HandlerThread, THREAD_PRIORITY_DEFAULT};
    use std::collections::VecDeque;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::{Duration, Instant};

    fn test_binder() -> SpIBinder {
        RawBinder::new(()).as_binder()
    }

    #[test]
    fn background_restricted_fgs_uses_applied_process_state_not_current_computation() {
        use super::super::process::{ProcessStateSnapshot, PROCESS_STATE_BOUND_TOP,
            PROCESS_STATE_FOREGROUND_SERVICE, PROCESS_STATE_SERVICE};
        let mut state = ProcessStateSnapshot::default();
        assert!(background_restricted_process_allows_fgs(&state));
        state.background_restricted = true;
        state.cur_proc_state = PROCESS_STATE_BOUND_TOP;
        state.cur_bound_by_non_bg_restricted_app = true;
        assert!(!background_restricted_process_allows_fgs(&state));
        state.set_proc_state = PROCESS_STATE_BOUND_TOP;
        assert!(background_restricted_process_allows_fgs(&state));
        state.set_proc_state = PROCESS_STATE_FOREGROUND_SERVICE;
        assert!(!background_restricted_process_allows_fgs(&state));
        state.set_bound_by_non_bg_restricted_app = true;
        state.cur_bound_by_non_bg_restricted_app = false;
        assert!(background_restricted_process_allows_fgs(&state));
        state.set_proc_state = PROCESS_STATE_SERVICE;
        assert!(!background_restricted_process_allows_fgs(&state));
    }

    #[test]
    fn system_exempted_fgs_preserves_reason_short_circuit_and_query_failures() {
        use native_framework::native_fgs_type_policy_client::{Caller, CustomPermission};
        struct Sources {
            reasons: [i32; 3],
            installer: bool,
            fail_at: Option<usize>,
            calls: Mutex<Vec<usize>>,
        }
        impl Sources {
            fn query(&self, index: usize) -> Result<(), String> {
                self.calls.lock().unwrap().push(index);
                if self.fail_at == Some(index) { Err("query failed".into()) } else { Ok(()) }
            }
        }
        impl AppRestrictionControllerExemptions for Sources {
            fn potential_system_exemption_reason(&self, _: i32) -> Result<i32, String> {
                self.query(0)?;
                Ok(self.reasons[0])
            }
            fn potential_system_exemption_reason_for_package(&self, _: i32, _: &str)
                -> Result<i32, String> {
                self.query(1)?;
                Ok(self.reasons[1])
            }
            fn potential_user_allowed_exemption_reason(&self, _: i32, _: &str)
                -> Result<i32, String> {
                self.query(2)?;
                Ok(self.reasons[2])
            }
        }
        impl ServiceKnownInstallerSource for Sources {
            fn system_user_installer_package_names(&self) -> Result<Vec<String>, String> {
                self.query(3)?;
                Ok(if self.installer { vec!["test.package".into()] } else { Vec::new() })
            }
        }
        let caller = Caller { uid: 10001, pid: 42, package: "test.package", allow_while_in_use: false };
        let verify = |reasons, installer, expected, calls: &[usize]| {
            let source = Arc::new(Sources {
                reasons, installer, fail_at: None, calls: Mutex::new(Vec::new()),
            });
            let permission = SystemExemptedFgsTypePermission {
                restrictions: source.clone(), installers: source.clone(),
            };
            assert_eq!(permission.check(&caller).unwrap(), expected);
            assert_eq!(source.calls.lock().unwrap().as_slice(), calls);
        };
        for reason in [10, 11, 51, 55, 56, 63, 65, 300, 319, 320, 321, 322, 323, 324, 326, 327] {
            verify([reason, -1, -1], false, true, &[0]);
        }
        verify([99, -1, -1], true, false, &[0]);
        verify([-1, 51, -1], false, true, &[0, 1]);
        verify([-1, 99, -1], true, false, &[0, 1]);
        verify([-1, -1, 51], false, true, &[0, 1, 2]);
        verify([-1, -1, 99], true, false, &[0, 1, 2]);
        verify([-1, -1, -1], true, true, &[0, 1, 2, 3]);
        verify([-1, -1, -1], false, false, &[0, 1, 2, 3]);
        for index in 0..4 {
            let source = Arc::new(Sources {
                reasons: [-1; 3], installer: true, fail_at: Some(index),
                calls: Mutex::new(Vec::new()),
            });
            let permission = SystemExemptedFgsTypePermission {
                restrictions: source.clone(), installers: source.clone(),
            };
            assert_eq!(permission.check(&caller), Err("query failed".into()));
            assert_eq!(*source.calls.lock().unwrap(), (0..=index).collect::<Vec<_>>());
        }
    }

    #[test]
    fn media_projection_custom_permission_tracks_exact_uid_and_live_binder_tokens() {
        use super::super::media_projection::{ActivityManagerMediaProjectionTokens,
            MEDIA_PROJECTION_TOKEN_EVENT_CREATED as CREATED,
            MEDIA_PROJECTION_TOKEN_EVENT_DESTROYED as DESTROYED};
        use native_framework::native_fgs_type_policy_client::{Caller, CustomPermission};
        let tokens = Arc::new(ActivityManagerMediaProjectionTokens::new());
        let permission = MediaProjectionFgsTypeCustomPermission { tokens: Arc::clone(&tokens) };
        let allowed = |uid| permission.check(&Caller {
            uid, pid: 42, package: "test.package", allow_while_in_use: false,
        }).unwrap();
        let first = test_binder();
        let second = test_binder();
        let uid = 10001;
        assert!(!allowed(uid));
        tokens.notify_media_projection_event(uid, &first, CREATED);
        tokens.notify_media_projection_event(uid, &first, CREATED);
        assert!(allowed(uid));
        assert!(!allowed(uid + 100000));
        tokens.notify_media_projection_event(uid, &second, DESTROYED);
        tokens.notify_media_projection_event(uid, &first, 77);
        assert!(allowed(uid));
        tokens.notify_media_projection_event(uid, &second, CREATED);
        tokens.notify_media_projection_event(uid, &first, DESTROYED);
        assert!(allowed(uid));
        tokens.notify_media_projection_event(uid, &second, DESTROYED);
        assert!(!allowed(uid));
        tokens.notify_media_projection_event(uid, &second, DESTROYED);
        assert!(!allowed(uid));
    }

    fn test_instruction_set() -> PackageProcessInstructionSet {
        super::super::process::tests::test_instruction_set()
    }

    struct ScriptedSpawner {
        results: Mutex<VecDeque<Result<ProcessSpawnResult, String>>>,
        starts: Mutex<Vec<ProcessSpawnRequest>>,
        kills: Mutex<Vec<(i32, u32, String)>>,
    }

    impl ScriptedSpawner {
        fn new(results: impl IntoIterator<Item = Result<ProcessSpawnResult, String>>) -> Arc<Self> {
            Arc::new(Self {
                results: Mutex::new(results.into_iter().collect()),
                starts: Mutex::new(Vec::new()),
                kills: Mutex::new(Vec::new()),
            })
        }
    }

    impl ProcessSpawner for ScriptedSpawner {
        fn spawn(&self, request: &ProcessSpawnRequest) -> Result<ProcessSpawnResult, ProcessStartError> {
            lock_unpoisoned(&self.starts).push(request.clone());
            lock_unpoisoned(&self.results)
                .pop_front()
                .unwrap_or_else(|| Err("no scripted process result".to_owned()))
                .map_err(ProcessStartError::NativeSpawnFailed)
        }

        fn kill(&self, pid: i32, uid: u32, reason: &str) -> Result<(), String> {
            lock_unpoisoned(&self.kills).push((pid, uid, reason.to_owned()));
            Ok(())
        }
    }

    struct TestOwners {
        resolved: Mutex<ResolvedService>,
        permission_allowed: AtomicBool,
        appop_allowed: AtomicBool,
        user_running: AtomicBool,
        association_allowed: AtomicBool,
        firewall_allowed: AtomicBool,
        package_unstops: Mutex<Vec<(String, bool, u32)>>,
        service_usage_events: Mutex<Vec<(String, u32)>>,
    }

    impl TestOwners {
        fn new() -> Arc<Self> {
            Arc::new(Self {
                resolved: Mutex::new(resolved_service()),
                permission_allowed: AtomicBool::new(true),
                appop_allowed: AtomicBool::new(true),
                user_running: AtomicBool::new(true),
                association_allowed: AtomicBool::new(true),
                firewall_allowed: AtomicBool::new(true),
                package_unstops: Mutex::new(Vec::new()),
                service_usage_events: Mutex::new(Vec::new()),
            })
        }
    }

    impl ServicePermissionReviewStateSource for TestOwners {
        fn is_permissions_review_required(&self, _uid: u32, target_sdk: i32)
            -> Result<bool, String> {
            // These existing service scenarios select the ordinary API-34 fixture, not a
            // legacy application awaiting runtime-permission review or a UI review flow.
            assert_eq!(target_sdk, 34);
            Ok(false)
        }
    }

    impl ServicePackageSource for TestOwners {
        fn notify_package_use_for_service(&self, _package_name: &str) -> Result<(), CallbackFailure> {
            Ok(())
        }
        fn is_device_provisioning_package(&self, _package_name: &str) -> Result<bool, String> {
            Ok(false) // This existing fixture contains only its ordinary test service package.
        }

        fn package_belongs_to_uid(&self, _package_name: &str, _uid: u32) -> Result<bool, String> {
            Ok(true)
        }

        fn package_uid_for_user(
            &self,
            _package_name: &str,
            _user_id: u32,
        ) -> Result<Option<u32>, String> {
            Ok(Some(lock_unpoisoned(&self.resolved).uid))
        }

        fn resolve_service(
            &self,
            _intent: &Intent,
            _user_id: u32,
            _calling_uid: u32,
            _allow_instant: bool,
        ) -> Result<Option<ResolvedService>, String> {
            Ok(Some(lock_unpoisoned(&self.resolved).clone()))
        }

        fn set_package_stopped_state_for_service(
            &self,
            package_name: &str,
            stopped: bool,
            user_id: u32,
        ) -> Result<(), ServicePackageStoppedStateError> {
            lock_unpoisoned(&self.package_unstops).push((
                package_name.to_owned(),
                stopped,
                user_id,
            ));
            Ok(())
        }
    }

    impl ServicePermissionSource for TestOwners {
        fn check_component_permission(
            &self,
            _permission: Option<&str>,
            _calling_pid: i32,
            _calling_uid: u32,
            _owning_uid: u32,
            _exported: bool,
        ) -> Result<bool, String> {
            Ok(self.permission_allowed.load(Ordering::SeqCst))
        }

        fn check_uid_permission(&self, _permission: &str, _uid: u32) -> Result<bool, String> {
            Ok(self.permission_allowed.load(Ordering::SeqCst))
        }
    }

    impl ServiceCompatSource for TestOwners {
        fn is_change_enabled_for_uid(&self, _change_id: i64, _uid: u32) -> Result<bool, String> {
            Ok(true)
        }
    }

    impl ServiceUidStateSource for TestOwners {
        fn uid_process_state(&self, _uid: u32) -> Result<i32, String> {
            Ok(PROCESS_STATE_TOP)
        }

        fn uid_process_capability(&self, _uid: u32) -> Result<i32, String> {
            Ok(0)
        }

        fn is_temp_allowlisted_for_fgs_while_in_use(&self, _uid: u32) -> Result<bool, String> {
            Ok(false)
        }
    }

    impl ServiceAppOpsSource for TestOwners {
        fn is_permission_operation_allowed(
            &self,
            _permission: &str,
            _calling_uid: u32,
            _calling_package: &str,
        ) -> Result<bool, String> {
            Ok(self.appop_allowed.load(Ordering::SeqCst))
        }

        fn check_start_foreground(&self, _uid: u32, _package_name: &str) -> Result<i32, String> {
            Ok(if self.appop_allowed.load(Ordering::SeqCst) {
                MODE_ALLOWED
            } else {
                MODE_ERRORED
            })
        }

        fn check_instant_app_start_foreground(
            &self,
            uid: u32,
            package_name: &str,
        ) -> Result<i32, String> {
            self.check_start_foreground(uid, package_name)
        }

        fn start_foreground_operation(&self, _uid: u32, _package_name: &str) -> Result<(), String> {
            Ok(())
        }

        fn finish_foreground_operation(
            &self,
            _uid: u32,
            _package_name: &str,
        ) -> Result<(), String> {
            Ok(())
        }
    }

    impl ServiceUserSource for TestOwners {
        fn current_user_id(&self) -> u32 { 0 }
        fn has_started_user_state(&self, _user_id: u32) -> bool {
            self.user_running.load(Ordering::SeqCst)
        }
        fn is_current_profile(&self, user_id: u32) -> bool { user_id == 0 }
        fn handle_incoming_user(
            &self,
            _calling_pid: i32,
            _calling_uid: u32,
            requested_user_id: i32,
            _allow_mode: IncomingUserMode,
            _calling_package: &str,
        ) -> Result<u32, String> {
            u32::try_from(requested_user_id)
                .map_err(|_| format!("unsupported special test user {requested_user_id}"))
        }

        fn is_user_running(&self, _user_id: u32) -> Result<bool, String> {
            Ok(self.user_running.load(Ordering::SeqCst))
        }
    }
    impl ServiceKeepWarmConstants for TestOwners {
        fn minimum_crash_interval(&self)->i32 {120_000}
        fn bound_service_max_crash_retry(&self)->i32 {16}
        fn keep_warming_services_contains(&self, _service: &ComponentName) -> bool { false }
    }

    impl ServiceAssociationSource for TestOwners {
        fn is_association_allowed(
            &self,
            _calling_package: &str,
            _calling_uid: u32,
            _target_package: &str,
            _target_uid: u32,
        ) -> Result<bool, String> {
            Ok(self.association_allowed.load(Ordering::SeqCst))
        }

        fn firewall_allows(
            &self,
            _component: &ComponentName,
            _intent: &Intent,
            _calling_pid: i32,
            _calling_uid: u32,
            _receiving_uid: u32,
        ) -> Result<bool, CallbackFailure> {
            Ok(self.firewall_allowed.load(Ordering::SeqCst))
        }

        fn require_allowed_associations(&self, _package_name: &str) -> Result<(), String> {
            Ok(())
        }
    }

    impl ServiceAnrSource for TestOwners {
        fn app_not_responding_for_service(
            &self,
            _process: ProcessAnrReference,
            _component: ComponentName,
            _timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>,
        ) -> Result<(), native_handler_runtime::CallbackFailure> {
            Ok(())
        }

        fn crash_foreground_service_did_not_start(
            &self,
            _process: ProcessSnapshot,
            _component: ComponentName,
        ) -> Result<(), native_handler_runtime::CallbackFailure> {
            Ok(())
        }

        fn crash_bad_foreground_service_notification(
            &self,
            _process: ProcessSnapshot,
            _component: ComponentName,
            _message: String,
        ) -> Result<(), native_handler_runtime::CallbackFailure> {
            Ok(())
        }

        fn app_not_responding_for_short_fgs(
            &self,
            _process: ProcessAnrReference,
            _component: ComponentName,
            _timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>,
        ) -> Result<(), native_handler_runtime::CallbackFailure> {
            Ok(())
        }
    }

    impl ServiceOomAdjusterSource for TestOwners {
        fn update_process(&self, _process: ProcessKey) {}
        fn update_service_process(&self, _process: &ProcessServiceReference, _reason: i32)
            -> Result<(), CallbackFailure> { Ok(()) }
        fn enqueue_service_process(&self, _process: &ProcessServiceReference) {}
        fn update_pending_service_targets(&self, _reason: i32)
            -> Result<(), CallbackFailure> { Ok(()) }

        fn demote_short_foreground_service(&self, _process: ProcessSnapshot) {}
    }

    impl ForegroundServiceNotificationSource for TestOwners {
        fn post_foreground_notification(
            &self,
            _notification: ForegroundServiceNotification,
        ) -> Result<(), String> {
            Ok(())
        }

        fn cancel_foreground_notification(
            &self,
            _package_name: &str,
            _uid: u32,
            _user_id: u32,
            _notification_id: i32,
        ) -> Result<(), String> {
            Ok(())
        }

        fn detach_foreground_notification(
            &self,
            _package_name: &str,
            _uid: u32,
            _user_id: u32,
            _notification_id: i32,
        ) -> Result<(), String> {
            Ok(())
        }
    }

    #[derive(Clone, Debug, Eq, PartialEq)]
    enum ApplicationEvent {
        Create {
            application_thread: SpIBinder,
            service: ServiceToken,
            component: ComponentName,
            loaded_package: Box<ResolvedServicePackage>,
        },
        Start {
            application_thread: SpIBinder,
            service: ServiceToken,
            starts: Vec<(i32, u32, Option<String>)>,
        },
        Bind {
            application_thread: SpIBinder,
            service: ServiceToken,
            action: Option<String>,
            rebind: bool,
            sequence: u64,
        },
        Unbind {
            application_thread: SpIBinder,
            service: ServiceToken,
            action: Option<String>,
        },
        Stop {
            application_thread: SpIBinder,
            service: ServiceToken,
        },
    }

    #[derive(Default)]
    struct TestApplicationThreads {
        events: Mutex<Vec<ApplicationEvent>>,
    }

    impl ApplicationThreadTransport for TestApplicationThreads {
        fn schedule_create_service(
            &self,
            application_thread: &SpIBinder,
            service: ServiceToken,
            info: &ResolvedService,
            _process_state: i32,
        ) -> Result<(), ApplicationThreadCallError> {
            lock_unpoisoned(&self.events).push(ApplicationEvent::Create {
                application_thread: application_thread.clone(),
                service,
                component: info.component.clone(),
                loaded_package: Box::new(info.loaded_package.clone()),
            });
            Ok(())
        }

        fn schedule_service_args(
            &self,
            application_thread: &SpIBinder,
            service: ServiceToken,
            args: &[ServiceStartArgs],
        ) -> Result<(), ApplicationThreadCallError> {
            lock_unpoisoned(&self.events).push(ApplicationEvent::Start {
                application_thread: application_thread.clone(),
                service,
                starts: args
                    .iter()
                    .map(|arg| {
                        (
                            arg.start_id,
                            arg.flags,
                            arg.intent.as_ref().and_then(|intent| intent.action.clone()),
                        )
                    })
                    .collect(),
            });
            Ok(())
        }

        fn schedule_bind_service(
            &self,
            application_thread: &SpIBinder,
            service: ServiceToken,
            intent: &Intent,
            rebind: bool,
            _process_state: i32,
            bind_sequence: u64,
        ) -> Result<(), ApplicationThreadCallError> {
            lock_unpoisoned(&self.events).push(ApplicationEvent::Bind {
                application_thread: application_thread.clone(),
                service,
                action: intent.action.clone(),
                rebind,
                sequence: bind_sequence,
            });
            Ok(())
        }

        fn schedule_unbind_service(
            &self,
            application_thread: &SpIBinder,
            service: ServiceToken,
            intent: &Intent,
        ) -> Result<(), ApplicationThreadCallError> {
            lock_unpoisoned(&self.events).push(ApplicationEvent::Unbind {
                application_thread: application_thread.clone(),
                service,
                action: intent.action.clone(),
            });
            Ok(())
        }

        fn schedule_stop_service(
            &self,
            application_thread: &SpIBinder,
            service: ServiceToken,
        ) -> Result<(), ApplicationThreadCallError> {
            lock_unpoisoned(&self.events).push(ApplicationEvent::Stop {
                application_thread: application_thread.clone(),
                service,
            });
            Ok(())
        }

        fn schedule_timeout_service(
            &self,
            _application_thread: &SpIBinder,
            _service: ServiceToken,
            _start_id: i32,
        ) -> Result<(), ApplicationThreadCallError> {
            Ok(())
        }
    }

    #[derive(Clone, Debug, Eq, PartialEq)]
    struct ConnectionEvent {
        connection: SpIBinder,
        component: ComponentName,
        endpoint: Option<ServiceEndpoint>,
        dead: bool,
    }

    #[derive(Default)]
    struct TestConnections {
        events: Mutex<Vec<ConnectionEvent>>,
    }

    impl ServiceConnectionTransport for TestConnections {
        fn connected(
            &self,
            connection: &SpIBinder,
            component: &ComponentName,
            service: Option<&ServiceEndpoint>,
            dead: bool,
        ) -> Result<(), CallbackFailure> {
            lock_unpoisoned(&self.events).push(ConnectionEvent {
                connection: connection.clone(),
                component: component.clone(),
                endpoint: service.cloned(),
                dead,
            });
            Ok(())
        }
        fn binder_to_string_utf16(&self, _connection: &SpIBinder) -> Result<Vec<u16>, CallbackFailure> {
            Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "test connection diagnostic has no original Binder class")))
        }
    }

    struct Runtime {
        main: HandlerThread,
        proc_start: HandlerThread,
    }

    impl Runtime {
        fn new() -> Self {
            Self {
                main: HandlerThread::start("ActivityManager", THREAD_PRIORITY_DEFAULT).unwrap(),
                proc_start: HandlerThread::start(
                    "ActivityManager:procStart",
                    THREAD_PRIORITY_DEFAULT,
                )
                .unwrap(),
            }
        }

        fn authorities(
            &self,
            spawner: Arc<dyn ProcessSpawner>,
            owners: Arc<TestOwners>,
            applications: Arc<TestApplicationThreads>,
            connections: Arc<TestConnections>,
            config: ActiveServicesConfig,
        ) -> (ProcessListAuthority, ActiveServicesAuthority) {
            let processes = ProcessListAuthority::new_with_timeout(
                &self.proc_start.thread_handler().unwrap(),
                &self.main.thread_handler().unwrap(),
                spawner,
                1_000,
            );
            processes
                .attach_compat_source(Arc::new(|_: &ProcessStartSpec| Ok(Vec::new())))
                .unwrap();
            processes
                .attach_permission_projection(Arc::new(
                    super::super::permission::ActivityManagerPermissionAuthority::new(i32::MIN),
                ))
                .unwrap();
            processes
                .attach_storage_source(Arc::new(super::super::process::tests::TestStorage))
                .unwrap();
            processes.attach_package_startability_source(Arc::new(
                super::super::process::tests::StartablePackage("example.service"))).unwrap();
            // ActiveServices tests exercise the post-systemReady component-start path.
            processes.mark_processes_ready().unwrap();
            let services = ActiveServicesAuthority::new_with_config(
                processes.clone(),
                &self.main.thread_handler().unwrap(),
                owners.clone(),
                owners.clone(),
                owners.clone(),
                owners.clone(),
                owners.clone(),
                owners.clone(),
                owners.clone(),
                applications,
                connections,
                owners.clone(),
                owners.clone(),
                Some(owners.clone()),
                config,
            );
            services.attach_service_restart_policy(Arc::new(||
                Ok((true, [0, 10_000, 20_000, 30_000], 0)))).unwrap();
            services.attach_constants(owners.clone()).unwrap();
            services.attach_boot_phase(Default::default()).unwrap();
            services.attach_shutting_down_source(Arc::new(|| Ok(false))).unwrap();
            let usage_owners = owners.clone();
            services.attach_service_usage_reporter(Arc::new(move |package, user| {
                lock_unpoisoned(&usage_owners.service_usage_events).push((package.to_owned(), user));
                Ok(())
            })).unwrap();
            services.attach_permission_review_state_source(owners).unwrap();
            (processes, services)
        }

        fn shutdown(self) {
            self.proc_start.quit(false).unwrap();
            self.main.quit(false).unwrap();
            self.proc_start.join().unwrap().unwrap();
            self.main.join().unwrap().unwrap();
        }
    }

    fn resolved_service() -> ResolvedService {
        ResolvedService {
            application_code_path: None,
            application_label_fields: Default::default(),
            loaded_package: ResolvedServicePackage {
                native_libraries: native_framework::native_application_thread_client::native_library_paths::NativeLibraryNamespaceInfo{library_search_paths:vec!["/system/lib64".into()],data_dir:"/data/user/0/example.service".into(),target_sdk:34,..Default::default()},
                network_security: ResolvedNetworkSecurityConfig {
                    flags: 1 << 27, target_sdk: 34, process_name: "example.service".to_owned(),
                    ..Default::default()
                },
                application_classes: ResolvedApplicationClasses {
                    class_name: Some("example.service.App".to_owned()),
                    by_process: BTreeMap::from([("example.service".to_owned(), "example.service.ProcessApp".to_owned())]),
                    component_factory: Some("example.service.Factory".to_owned()),
                },
                shared_uid: false,
                base_code_path: "/system/app/Example/Example.apk".to_owned(),
                split_code_paths: BTreeMap::from([("config.en".to_owned(),
                    "/system/app/Example/split_config.en.apk".to_owned())]),
                data_dir: "/data/user/0/example.service".to_owned(),
                credential_protected_data_dir: Some("/data/user/0/example.service".to_owned()),
                device_protected_data_dir: Some("/data/user_de/0/example.service".to_owned()),
                default_to_device_protected_storage: false,
                native_image: Some(ResolvedServiceNativeImage {
                    canonical_image_path: "/system/lib64/example.service.so".to_owned(),
                    image_id: [7; 32],
                }),
                base_resource_path: "/system/app/Example/Example.apk".to_owned(),
                split_resource_paths: vec!["/system/app/Example/split_config.en.apk".to_owned()],
                shared_library_resource_paths: vec!["/system/framework/example-res.apk".to_owned()],
                overlay_paths: vec!["/product/overlay/Example/Example.apk".to_owned()],
                base_configuration_split_indices: Some(vec![1]),
            },
            application_info_flags: super::super::process::ProcessApplicationInfoFlags { public: 0, private: 0 },
            component: ComponentName::new("example.service", "example.service.ExampleService"),
            package_generation: 1,
            long_version_code: 1,
            alias_component: None,
            defining_package_name: "example.service".to_owned(),
            defining_uid: 10_123,
            package_name: "example.service".to_owned(),
            uid: 10_123,
            process_name: "example.service".to_owned(),
            runtime_path: "/system/bin/native-app/example.package".to_owned(),
            target_sdk_version: 34,
            service_flags: 0,
            foreground_service_type: FOREGROUND_SERVICE_TYPE_NONE,
            permission: Some("example.permission.USE_SERVICE".to_owned()),
            exported: true,
            instant_app: false,
            persistent: false,
            debuggable: false,
            profileable_from_shell: false,
            system_app: false,
            gwp_asan_mode: -1,
            memtag_mode: -1,
            allows_native_heap_pointer_tagging: true,
            target_instruction_set: test_instruction_set(),
            native_heap_zero_initialized: -1,
            denied_permissions: Vec::new(),
            gids: Some(vec![10_123]),
            se_info: "default:targetSdkVersion=34".to_owned(),
        }
    }

    fn system_caller() -> ServiceCaller {
        ServiceCaller {
            pid: 100,
            uid: 1_000,
            process: None,
            package_name: "android".to_owned(),
            user_id: 0,
            system: true,
        }
    }

    fn process_spec(key: ProcessKey, package_name: &str) -> ProcessStartSpec {
        ProcessStartSpec {
            application_code_path: None,
            application_label_fields: Default::default(),
            application_info_flags: super::super::process::ProcessApplicationInfoFlags { public: 0, private: 0 },
            start_uid: key.uid,
            package_uid: key.uid,
            memory_safety_uid: key.uid,
            user_id: key.uid / 100_000,
            target_sdk_version: 34,
            long_version_code: Some(1),
            disabled_compat_changes: Vec::new(),
            gids: vec![key.uid],
            se_info: "default:targetSdkVersion=34".to_owned(),
            mount_external: 0,
            debuggable: false,
            profileable_from_shell: false,
            system_app: false,
            gwp_asan_mode: -1,
            memtag_mode: -1,
            allows_native_heap_pointer_tagging: true,
            target_instruction_set: test_instruction_set(),
            native_heap_zero_initialized: -1,
            native_memory_safety_flags: 0,
            denied_permissions: Vec::new(),
            persistent: false,
            isolated: false,
            sdk_sandbox: false,
            key,
            package_name: package_name.to_owned(),
            memory_safety_package_name: package_name.to_owned(),
            runtime_path: format!("/system/bin/native-app/{package_name}"),
        }
    }

    #[test]
    fn external_service_memory_safety_identity_remains_the_defining_application() {
        let mut service = resolved_service();
        service.package_name = "external.client".to_owned();
        service.uid = 10_456;
        service.service_flags = SERVICE_FLAG_EXTERNAL_SERVICE | SERVICE_FLAG_ISOLATED_PROCESS;
        let spec =
            service.process_start_spec(0, ProcessKey::new("external.client:service", 99_001), None);
        assert_eq!(spec.package_name, "external.client");
        assert_eq!(spec.package_uid, 10_456);
        assert_eq!(spec.memory_safety_package_name, "example.service");
        assert_eq!(spec.memory_safety_uid, 10_123);
    }

    fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + timeout;
        while !condition() {
            assert!(Instant::now() < deadline, "condition timed out");
            thread::yield_now();
        }
    }

    fn attach_service_process(
        processes: &ProcessListAuthority,
        key: &ProcessKey,
        application_thread: &SpIBinder,
    ) -> ProcessSnapshot {
        wait_until(Duration::from_secs(1), || {
            processes
                .snapshot(key)
                .map(|process| process.pid > 0)
                .unwrap_or(false)
        });
        let pending = processes.snapshot(key).unwrap();
        processes
            .attach_application(
                pending.pid,
                pending.key.uid,
                pending.start_seq,
                application_thread.clone(),
                false,
            )
            .unwrap();
        processes
            .complete_bind_application(
                pending.pid,
                pending.key.uid,
                pending.start_seq,
                application_thread,
            )
            .unwrap();
        processes
            .finish_attach_application(pending.pid, pending.key.uid, pending.start_seq)
            .unwrap()
    }

    #[test]
    fn start_attach_create_and_args_preserve_aosp_order_and_destroy_completion() {
        let runtime = Runtime::new();
        let spawner = ScriptedSpawner::new([Ok(ProcessSpawnResult {
            pid: 5_101,
            using_wrapper: false,
        })]);
        let owners = TestOwners::new();
        let applications = Arc::new(TestApplicationThreads::default());
        let connections = Arc::new(TestConnections::default());
        let (processes, services) = runtime.authorities(
            spawner,
            owners,
            applications.clone(),
            connections,
            ActiveServicesConfig::default(),
        );
        let intent = Intent::with_action("example.START");
        let started = services
            .start_service(&system_caller(), intent.clone())
            .unwrap();
        assert!(lock_unpoisoned(&applications.events).is_empty());

        let process_key = ProcessKey::new("example.service", 10_123);
        let application_thread = test_binder();
        attach_service_process(&processes, &process_key, &application_thread);
        assert_eq!(
            *lock_unpoisoned(&applications.events),
            vec![
                ApplicationEvent::Create {
                    application_thread: application_thread.clone(),
                    service: started.service.clone(),
                    component: started.component.clone(),
                    loaded_package: Box::new(resolved_service().loaded_package),
                },
                ApplicationEvent::Start {
                    application_thread,
                    service: started.service.clone(),
                    starts: vec![(started.start_id, 0, Some("example.START".to_owned()))],
                },
            ]
        );
        assert_eq!(
            services.snapshot(&started.service).unwrap().execute_nesting,
            2
        );
        services
            .service_done_executing_anonymous(&process_key, &started.service)
            .unwrap();
        services
            .service_done_executing_start(
                &process_key,
                &started.service,
                started.start_id,
                START_STICKY,
            )
            .unwrap();
        assert_eq!(
            services.snapshot(&started.service).unwrap().execute_nesting,
            0
        );

        assert!(services.stop_service(&system_caller(), &intent).unwrap());
        assert!(matches!(
            lock_unpoisoned(&applications.events).last(),
            Some(ApplicationEvent::Stop { service, .. }) if service == &started.service
        ));
        assert!(services.snapshot(&started.service).is_some());
        services
            .service_done_executing_stop(&process_key, &started.service)
            .unwrap();
        assert!(services.snapshot(&started.service).is_none());

        processes.remove_process(&process_key, true);
        drop(services);
        drop(processes);
        runtime.shutdown();
    }

    #[test]
    fn auto_create_bind_publish_unbind_keeps_identity_and_completion_order() {
        let runtime = Runtime::new();
        let spawner = ScriptedSpawner::new([Ok(ProcessSpawnResult {
            pid: 5_102,
            using_wrapper: false,
        })]);
        let owners = TestOwners::new();
        let applications = Arc::new(TestApplicationThreads::default());
        let connection_callbacks = Arc::new(TestConnections::default());
        let (processes, services) = runtime.authorities(
            spawner,
            owners,
            applications.clone(),
            connection_callbacks.clone(),
            ActiveServicesConfig::default(),
        );
        let client_key = ProcessKey::new("example.client", 10_222);
        let client_thread = test_binder();
        processes
            .install_system_process(
                process_spec(client_key.clone(), "example.client"),
                1,
                HostingRecord::new(HostingType::AddedApplication, None),
                6_001,
                client_thread,
            )
            .unwrap();
        let caller = ServiceCaller {
            pid: 6_001,
            uid: client_key.uid,
            process: Some(client_key.clone()),
            package_name: "example.client".to_owned(),
            user_id: 0,
            system: false,
        };
        let intent = Intent::with_action("example.BIND");
        let attributed = ProcessKey::new("example.attributed", 10_333);
        let connection = test_binder();
        assert_eq!(
            services
                .bind_service(
                    &caller,
                    intent.clone(),
                    connection.clone(),
                    BIND_AUTO_CREATE,
                    Some(attributed.clone()),
                )
                .unwrap(),
            1
        );
        let component = resolved_service().component;
        let before_attach = services.snapshot_by_component(0, &component).unwrap();
        assert_eq!(before_attach.connections[0].client_uid, caller.uid);
        assert_eq!(
            before_attach.connections[0].attributed_client,
            Some(attributed)
        );

        let service_key = ProcessKey::new("example.service", 10_123);
        let service_thread = test_binder();
        attach_service_process(&processes, &service_key, &service_thread);
        let token = services
            .snapshot_by_component(0, &component)
            .unwrap()
            .service;
        assert!(matches!(
            lock_unpoisoned(&applications.events).as_slice(),
            [
                ApplicationEvent::Create { .. },
                ApplicationEvent::Bind {
                    rebind: false,
                    sequence: 0,
                    ..
                }
            ]
        ));
        services
            .service_done_executing_anonymous(&service_key, &token)
            .unwrap();
        let endpoint = ServiceEndpoint(test_binder());
        services
            .publish_service(&service_key, &token, &intent, Some(endpoint.clone()))
            .unwrap();
        assert_eq!(
            *lock_unpoisoned(&connection_callbacks.events),
            vec![ConnectionEvent {
                connection: connection.clone(),
                component,
                endpoint: Some(endpoint),
                dead: false,
            }]
        );
        assert!(services.unbind_service(&connection).unwrap());
        assert!(matches!(
            &lock_unpoisoned(&applications.events)[2..],
            [
                ApplicationEvent::Unbind { .. },
                ApplicationEvent::Stop { .. }
            ]
        ));
        services
            .unbind_finished(&service_key, &token, &intent, false)
            .unwrap();
        services
            .service_done_executing_stop(&service_key, &token)
            .unwrap();
        assert!(services.snapshot(&token).is_none());

        processes.remove_process(&client_key, true);
        processes.remove_process(&service_key, true);
        drop(services);
        drop(processes);
        runtime.shutdown();
    }

    #[test]
    fn permission_export_and_appop_rejections_precede_service_or_process_mutation() {
        let runtime = Runtime::new();
        let spawner = ScriptedSpawner::new([]);
        let owners = TestOwners::new();
        let applications = Arc::new(TestApplicationThreads::default());
        let connections = Arc::new(TestConnections::default());
        let (processes, services) = runtime.authorities(
            spawner.clone(),
            owners.clone(),
            applications,
            connections,
            ActiveServicesConfig::default(),
        );
        let intent = Intent::with_action("example.DENIED");
        let component = resolved_service().component;

        owners.permission_allowed.store(false, Ordering::SeqCst);
        assert_eq!(
            services.start_service(&system_caller(), intent.clone()),
            Err(ActiveServicesError::PermissionDenied(
                "example.permission.USE_SERVICE".to_owned()
            ))
        );
        lock_unpoisoned(&owners.resolved).exported = false;
        assert_eq!(
            services.start_service(&system_caller(), intent.clone()),
            Err(ActiveServicesError::NotExported { owning_uid: 10_123 })
        );
        {
            let mut resolved = lock_unpoisoned(&owners.resolved);
            resolved.exported = true;
        }
        owners.permission_allowed.store(true, Ordering::SeqCst);
        owners.appop_allowed.store(false, Ordering::SeqCst);
        assert_eq!(
            services.start_service(&system_caller(), intent),
            Err(ActiveServicesError::AppOpDenied(
                "example.permission.USE_SERVICE".to_owned()
            ))
        );
        assert!(services.snapshot_by_component(0, &component).is_none());
        assert!(lock_unpoisoned(&spawner.starts).is_empty());
        assert!(lock_unpoisoned(&owners.package_unstops).is_empty());

        drop(services);
        drop(processes);
        runtime.shutdown();
    }

    #[test]
    fn process_death_requeues_redelivery_and_restarts_on_ams_main_handler() {
        let runtime = Runtime::new();
        let spawner = ScriptedSpawner::new([
            Ok(ProcessSpawnResult {
                pid: 5_103,
                using_wrapper: false,
            }),
            Ok(ProcessSpawnResult {
                pid: 5_104,
                using_wrapper: false,
            }),
        ]);
        let owners = TestOwners::new();
        let applications = Arc::new(TestApplicationThreads::default());
        let connections = Arc::new(TestConnections::default());
        let (processes, services) = runtime.authorities(
            spawner.clone(),
            owners,
            applications.clone(),
            connections,
            ActiveServicesConfig {
                restart_duration_millis: 5,
                reset_run_duration_millis: 100,
                restart_duration_factor: 4,
                min_restart_time_between_millis: 0,
                ..ActiveServicesConfig::default()
            },
        );
        let intent = Intent::with_action("example.REDELIVER");
        let started = services
            .start_service(&system_caller(), intent.clone())
            .unwrap();
        let process_key = ProcessKey::new("example.service", 10_123);
        let first_thread = test_binder();
        let first = attach_service_process(&processes, &process_key, &first_thread);
        services
            .service_done_executing_anonymous(&process_key, &started.service)
            .unwrap();
        services
            .service_done_executing_start(
                &process_key,
                &started.service,
                started.start_id,
                START_REDELIVER_INTENT,
            )
            .unwrap();
        lock_unpoisoned(&applications.events).clear();

        processes.note_process_died(first.pid).unwrap().unwrap();
        wait_until(Duration::from_secs(1), || {
            lock_unpoisoned(&spawner.starts).len() == 2
                && processes
                    .snapshot(&process_key)
                    .map(|process| process.pid == 5_104)
                    .unwrap_or(false)
        });
        let restarted_thread = test_binder();
        attach_service_process(&processes, &process_key, &restarted_thread);
        assert!(matches!(
            lock_unpoisoned(&applications.events).as_slice(),
            [
                ApplicationEvent::Create { application_thread: create_thread, .. },
                ApplicationEvent::Start { application_thread: start_thread, starts, .. }
            ] if create_thread == &restarted_thread
                && start_thread == &restarted_thread
                && starts == &vec![(started.start_id, 1, Some("example.REDELIVER".to_owned()))]
        ));
        assert_eq!(
            services.snapshot(&started.service).unwrap().restart_count,
            1
        );

        services
            .service_done_executing_anonymous(&process_key, &started.service)
            .unwrap();
        services
            .service_done_executing_start(
                &process_key,
                &started.service,
                started.start_id,
                START_NOT_STICKY,
            )
            .unwrap();
        assert!(services.stop_service(&system_caller(), &intent).unwrap());
        services
            .service_done_executing_stop(&process_key, &started.service)
            .unwrap();
        processes.remove_process(&process_key, true);
        drop(services);
        drop(processes);
        runtime.shutdown();
    }
}
