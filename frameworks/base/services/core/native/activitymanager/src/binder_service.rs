// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 ActivityManager Binder entry used by mature Native platform clients.
//!
//! This facade owns Binder identity and the frozen
//! transaction prefix. Process, permission, AppOps, User, ContentProvider and ActiveServices
//! state remain with their AOSP owners. Calls execute synchronously on Binder pool threads;
//! UID callbacks continue to be dispatched by `UidObserverController` on shared `android.ui`.

#[cfg(not(native_services_image))]
extern crate self as native_activity_manager_service;
#[cfg(not(native_services_image))]
extern crate native_activity_manager_process_launcher;
#[cfg(not(native_services_image))]
extern crate native_activity_task_manager;
#[cfg(not(native_services_image))]
extern crate native_network_policy_device_idle;
#[cfg(not(native_services_image))]
extern crate native_usage_stats_service;

pub mod anr_traces;
mod procfs_memory;
mod core_settings_observer;
mod activity_launch;
pub mod attach_policy;
pub mod backup_record;
pub mod boot_finalization;
pub mod clear_application_user_data;
mod cleartext_network;
mod render_thread;
mod incoming_user;
pub mod cross_profile_apps;
pub mod domain_verification;
pub mod gentle_update;
pub mod local_service;
pub use local_service::ActivityManagerLocalServiceLease;
mod managed_crash_ingress;
mod hang;
mod hang_shell;
pub mod native_crash_listener_service;
pub mod owner;
pub mod package_install_broadcast;
pub mod package_removal;
pub mod package_session_commit_broadcast;
mod permission_controller_route;
mod permission_controller;
pub mod process_owner;
pub mod query_package_restart;
mod role_controller_route;
mod sdk_sandbox_route;
pub mod shutdown;
mod storage_session_route;
mod system_service_route;
mod strict_mode_callbacks;
mod strict_mode_reporting;

use native_strictmode_callback_aidl::aidl::android::app::nativestrictmode::INativeUnsafeIntentStrictModeCallback::INativeUnsafeIntentStrictModeCallback;
use native_framework::native_activity_thread_runtime;

pub use managed_crash_ingress::{
    ManagedCrashPreludeEffects,
    ManagedCrashPreludeRequest,
};
#[cfg(not(native_services_image))]
pub use managed_crash_ingress::{
    ManagedCrashCaller,
    ManagedCrashInfo,
};
pub use permission_controller_route::NativePermissionControllerActiveServicesRoute;
pub use role_controller_route::NativeRoleControllerActiveServicesRoute;
pub use sdk_sandbox_route::{
    NativeSdkSandboxActiveServicesRoute,
};
#[cfg(not(native_services_image))]
pub use sdk_sandbox_route::{
    NativeSdkSandboxBindingCallbacks,
    NativeSdkSandboxServiceRequest,
};
pub use storage_session_route::{
    NativeExternalStorageServiceActiveServicesRoute,
    NativeExternalStorageServiceBindingRequest,
    NativeExternalStorageServiceResetAttachmentReceipt,
    EXTERNAL_STORAGE_SERVICE_BIND_FLAGS,
};
#[cfg(not(native_services_image))]
pub use storage_session_route::{
    NativeExternalStorageServiceBindingReceipt,
    NativeExternalStorageServiceResetProjection,
    EXTERNAL_STORAGE_SERVICE_BIND_PERMISSION,
    EXTERNAL_STORAGE_SERVICE_INTERFACE,
};
pub use system_service_route::{
    NativeSystemServiceActiveServicesRoute, NativeSystemServiceBindingCallbacks,
    NativeSystemServiceBindingRequest,
};

use binder::{
    BinderFeatures, ExceptionCode, Interface, ParcelFileDescriptor,
    SpIBinder, Status, StatusCode, Strong,
};
use binder::binder_impl::IBinderInternal;
use binder::unstable_api::new_spibinder;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeApplicationClassInfo::NativeApplicationClassInfo;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeNetworkSecurityConfigInfo::NativeNetworkSecurityConfigInfo;
use native_activity_manager_compat_aidl::aidl::android::app::IActivityManager::{
    BnActivityManager, IActivityManager,
};
use native_activity_manager_compat_aidl::aidl::android::app::IUidObserver::IUidObserver;
use native_framework::native_activity_manager_framework_client::INativeActivityManager;
use native_framework::native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::INativePendingIntent::{
    BnNativePendingIntent, INativePendingIntent,
};
use native_framework::native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::INativePendingIntentCancelListener::INativePendingIntentCancelListener;
use native_framework::native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::NativePendingIntentInfo::NativePendingIntentInfo as WirePendingIntentInfo;
use native_framework::native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::NativePendingIntentItem::NativePendingIntentItem as WirePendingIntentItem;
use native_framework::native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::NativePendingIntentOptions::NativePendingIntentOptions as WirePendingIntentOptions;
use native_framework::native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::NativePendingIntentRequest::NativePendingIntentRequest as WirePendingIntentRequest;
use native_framework::native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::NativePendingIntentSendRequest::NativePendingIntentSendRequest as WirePendingIntentSendRequest;
use native_framework::native_activity_manager_component_aidl::aidl::android::app::nativeactivitymanager::NativeContentProviderAppProcessHandoff::NativeContentProviderAppProcessHandoff as WireContentProviderAppProcessHandoff;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::INativeApplicationThread::INativeApplicationThread;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::INativeIntentReceiver::{
    BnNativeIntentReceiver, INativeIntentReceiver,
};
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::INativeServiceConnection::INativeServiceConnection;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeBindApplicationData::NativeBindApplicationData;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeApplicationService::NativeApplicationService;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeApplicationStorageData::NativeApplicationStorageData;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativePermissionControllerBinders::NativePermissionControllerBinders;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeBroadcastDelivery::NativeBroadcastDelivery as WireBroadcastDelivery;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeBroadcastRequest::NativeBroadcastRequest as WireBroadcastRequest;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeBroadcastResult::NativeBroadcastResult as WireBroadcastResult;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeComponentName::NativeComponentName as WireComponentName;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeContentProviderBindBatch::NativeContentProviderBindBatch as WireContentProviderBindBatch;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeReceiverInfo::NativeReceiverInfo as WireReceiverInfo;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeReceiverRegistration::NativeReceiverRegistration as WireReceiverRegistration;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeServiceBindingRequest::NativeServiceBindingRequest as WireServiceBindingRequest;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeServiceForegroundRequest::NativeServiceForegroundRequest as WireServiceForegroundRequest;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeServiceInfo::NativeServiceInfo;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeServicePackageInfo::NativeServicePackageInfo;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeServiceRequest::NativeServiceRequest as WireServiceRequest;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeServiceStartArgs::NativeServiceStartArgs;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeStickyResult::NativeStickyResult;
use native_framework::native_application_thread_client::{
    attach_permission_controller_binders_to_aidl, attach_provider_bind_batch_to_aidl,
    component_from_aidl, component_to_aidl, intent_filter_from_aidl, intent_from_aidl,
    intent_to_aidl, ContentProviderBindBatchCarrier, PermissionControllerBindersCarrier,
    BOUND_PACKAGE_APPLICATION_FLAGS_PRESENT_V2,
};
use crate::native_activity_manager_runtime::broadcast::{
    BroadcastApplicationThreadTransport, BroadcastCaller, BroadcastDelivery, BroadcastError,
    BroadcastLocalResultReceiver,
    BroadcastOptions, BroadcastPayload, BroadcastQueueAuthority, BroadcastRequest, BroadcastResult,
    ReceiverRegistration, ResolvedBroadcastReceiver, ROOT_UID, SYSTEM_UID,
};
use crate::native_activity_manager_runtime::app_errors::{
    AppErrorsAuthority, ApplicationErrorCallError, ApplicationErrorTransport,
};
use crate::native_activity_manager_runtime::content_provider::{
    ActivityManagerContentProviderAuthority, ProviderCallingIdentity,
};
use crate::native_activity_manager_runtime::oom_adjuster::OomAdjusterApplicationThreadSource;
use crate::native_activity_manager_runtime::permission::ActivityManagerPermissionAuthority;
use crate::native_activity_manager_runtime::pending_intent::{
    PendingIntentCallbackTransport, PendingIntentControllerAuthority, PendingIntentError,
    PendingIntentInfo, PendingIntentItem, PendingIntentKind, PendingIntentOptions,
    PendingIntentRequest, PendingIntentSendRequest,
};
use crate::native_activity_manager_runtime::process::{
    ContentProviderAppProcessHandoffError, ProcessListAuthority, ProcessPackageVisibilitySource,
    ProcessSnapshot,
};
use crate::native_activity_manager_runtime::services::{
    ActiveServicesAuthority, ActiveServicesError, ApplicationThreadCallError,
    ApplicationThreadTransport, ResolvedService, ServiceCaller, ServiceConnectionTransport,
    ServiceEndpoint, ServiceStartArgs, ServiceToken,
};
use crate::native_activity_manager_runtime::uid_observer::{
    UidObserverConfig, UidObserverController, UidStateAuthority,
};
use crate::native_activity_manager_runtime::user_controller::{
    IncomingUserMode, UserControllerAuthority,
};
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_content_adapter::{
    EmbeddedContentProviderDispatch, NativeAcquiredExternalProviderWire,
    NativeContentProviderAcquireResultWire, NativeContentProviderInfoWireCodec,
    NativePublishedContentProviderWire,
};
use native_content_aidl::aidl::android::content::nativecontent::INativeContentProviderConnection::INativeContentProviderConnection;
use native_content_aidl::aidl::android::content::nativecontent::INativeContentProviderLifecycle::INativeContentProviderLifecycle;
use native_content_aidl::aidl::android::content::nativecontent::INativeContentProviderPublication::INativeContentProviderPublication;
use native_content_aidl::aidl::android::content::nativecontent::INativeExternalProviderToken::INativeExternalProviderToken;
use native_framework::native_content_runtime::ContentProviderProcessToken;
use self::backup_record::ActivityManagerBackupRecordAuthority;
use self::managed_crash_ingress::{ManagedCrashBridgeContext, ManagedCrashIngressAttachment};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::c_void;
use std::fmt;
use std::path::{Component, Path};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

extern "C" {
    fn native_activity_manager_managed_crash_binder_create(
        context: *mut c_void,
        generated_prefix: *mut binder::unstable_api::AIBinder,
        extension: *mut binder::unstable_api::AIBinder,
    ) -> *mut binder::unstable_api::AIBinder;
}

const PERMISSION_GRANTED: i32 = 0;
const PERMISSION_DENIED: i32 = -1;
const MODE_ALLOWED: i32 = 0;
const MODE_DEFAULT: i32 = 3;
const PER_USER_RANGE: i32 = 100_000;
const FIRST_APP_ZYGOTE_ISOLATED_APP_ID: u32 = 90_000;
const LAST_ISOLATED_APP_ID: u32 = 99_999;
const AID_APP_START: u32 = 10_000;
const PERMISSION_CONTROLLER_PACKAGE: &str = "com.android.permissioncontroller";

const PACKAGE_PERMISSION_CONTROLLER_DESCRIPTOR: &str =
    "com.android.server.pm.nativepackage.INativePackagePermissionController";
const PERMISSION_CONTROLLER_BACKEND_DESCRIPTOR: &str =
    "com.android.server.pm.nativepermission.INativePermissionControllerBackend";
const PERMISSION_MANAGER_DESCRIPTOR: &str =
    "com.android.server.pm.nativepermission.INativePermissionManager";
const APP_OPS_PERMISSION_CONTROLLER_DESCRIPTOR: &str =
    "com.android.server.appop.nativeappops.INativeAppOpsPermissionController";
const ROLE_DESCRIPTOR: &str = "com.android.role.nativerole.INativeRole";

const PACKAGE_USAGE_STATS: &str = "android.permission.PACKAGE_USAGE_STATS";
const INTERACT_ACROSS_USERS_FULL: &str = "android.permission.INTERACT_ACROSS_USERS_FULL";
const LOG_FOREGROUND_RESOURCE_USE: &str = "android.permission.LOG_FOREGROUND_RESOURCE_USE";
const BROADCAST_SUCCESS: i32 = 0;
const BROADCAST_STICKY_CANT_HAVE_PERMISSION: i32 = -1;
const BROADCAST_FAILED_USER_STOPPED: i32 = -2;

// The system_server image does not install a Rust `log` facade. Keep AMS Binder failures
// observable through the same platform log buffer as their AOSP Slog counterparts.
macro_rules! am_error {
    ($($arg:tt)*) => {
        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "ActivityManager", &format!($($arg)*))
    };
}
macro_rules! am_warn {
    ($($arg:tt)*) => {
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager", &format!($($arg)*))
    };
}
macro_rules! am_info {
    ($($arg:tt)*) => {
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "ActivityManager", &format!($($arg)*))
    };
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// AppOps-owned `OP_GET_USAGE_STATS` note used by AMS's access gate.
pub trait ActivityManagerUsageStatsSource: Send + Sync {
    /// Returns the AppOps mode after performing the API-34 note operation for this package.
    fn note_get_usage_stats(
        &self,
        calling_uid: u32,
        calling_pid: i32,
        calling_package: Option<&str>,
    ) -> Result<i32, String>;
}

/// UserController-owned incoming-user validation for UID state queries.
pub trait ActivityManagerIncomingUserSource: Send + Sync {
    /// Original UserController current/target query with the live caller's permission check.
    fn current_user_id_checked(&self, calling_pid: i32, calling_uid: u32) -> binder::Result<i32>;
    /// Mirrors `handleIncomingUser(..., allowAll=false, ALLOW_FULL_ONLY, ...)`.
    fn can_access_user(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        target_user_id: i32,
        calling_package: &str,
    ) -> Result<bool, String>;
}

impl ActivityManagerIncomingUserSource for UserControllerAuthority {
    fn current_user_id_checked(&self, calling_pid: i32, calling_uid: u32) -> binder::Result<i32> {
        use crate::native_activity_manager_runtime::user_controller::ActivityManagerIncomingUserError;
        self.current_or_target_user_id_checked(calling_pid, calling_uid).map_err(|error| {
            let code = match &error {
                ActivityManagerIncomingUserError::Security(_) => ExceptionCode::SECURITY,
                ActivityManagerIncomingUserError::IllegalArgument(_) => ExceptionCode::ILLEGAL_ARGUMENT,
                ActivityManagerIncomingUserError::Unavailable(_) => ExceptionCode::ILLEGAL_STATE,
            };
            Status::new_exception_str(code, Some(&error.to_string()))
        })
    }
    fn can_access_user(
        &self,
        calling_pid: i32,
        calling_uid: u32,
        target_user_id: i32,
        calling_package: &str,
    ) -> Result<bool, String> {
        match self.handle_incoming_user(
            calling_pid,
            calling_uid,
            target_user_id,
            false,
            IncomingUserMode::FullOnly,
            "getUidProcessState",
            calling_package,
        ) {
            Ok(resolved_user_id) => Ok(resolved_user_id == target_user_id),
            Err(message) if message.starts_with("Permission Denial:") => Ok(false),
            Err(message) => Err(message),
        }
    }
}

/// D05 ContentProvider owner projection for the legacy Native URI-open transaction.
pub trait ActivityManagerContentUriSource: Send + Sync {
    /// Performs provider acquisition, package/system-image validation, open and final release.
    fn open_content_uri(
        &self,
        calling_uid: u32,
        uri: &str,
    ) -> Result<Option<ParcelFileDescriptor>, String>;
}

/// Projects the exact AMS-owned ProcessRecord identity token for a just-accepted attachment.
///
/// The returned token is not trusted by the Binder facade: `register_publication_process`
/// resolves it back through the same ContentProvider authority and compares PID, UID, startSeq,
/// attached ApplicationThread Binder and attached state before installing the D05 guard.
pub trait ActivityManagerContentProviderProcessTokenSource: Send + Sync {
    /// Returns the live ProcessRecord token matching the accepted process and ApplicationThread.
    fn token_for_attached_process(
        &self,
        process: &ProcessSnapshot,
        application_thread: &SpIBinder,
    ) -> Result<Arc<dyn ContentProviderProcessToken>, String>;
}

/// Live ActivityManagerConstants gate for the two-phase API-34 attach handshake.
pub trait ActivityManagerAttachPolicy: Send + Sync {
    /// Mirrors `mEnableWaitForFinishAttachApplication` at the instant of each Binder call.
    fn wait_for_finish_attach_application(&self) -> bool;
}

/// One consumption-only receipt issued by AMS for a just-spawned Native app generation.
///
/// The two Binder handles are views over the one AMS ContentProvider authority. ProcessList owns
/// the replay bit; this carrier deliberately owns no PID map, ProviderMap, or connection state.
pub struct NativeActivityManagerContentProviderAppProcessHandoff {
    process_generation: u64,
    lifecycle: Strong<dyn INativeContentProviderLifecycle>,
    publication: Strong<dyn INativeContentProviderPublication>,
}

impl NativeActivityManagerContentProviderAppProcessHandoff {
    pub(crate) fn new(
        process_generation: u64,
        lifecycle: Strong<dyn INativeContentProviderLifecycle>,
        publication: Strong<dyn INativeContentProviderPublication>,
    ) -> Self {
        Self {
            process_generation,
            lifecycle,
            publication,
        }
    }

    /// Consumes the one-shot receipt into its typed wire fields.
    pub fn into_binders(
        self,
    ) -> (
        u64,
        Strong<dyn INativeContentProviderLifecycle>,
        Strong<dyn INativeContentProviderPublication>,
    ) {
        (self.process_generation, self.lifecycle, self.publication)
    }
}

/// Rejection from the one-shot AMS ContentProvider app-process handoff transaction.
///
/// Owner attachment failures remain distinguishable from ProcessRecord identity/generation
/// failures so the existing `activity` Binder extension can preserve its AOSP status mapping.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ActivityManagerContentProviderAppProcessHandoffError {
    /// A required AMS-owned ContentProvider dependency was absent, duplicated, or not ready.
    OwnerNotReady(String),
    /// ProcessList rejected the Binder caller PID/UID or start-sequence handoff claim.
    Process(ContentProviderAppProcessHandoffError),
}

impl fmt::Display for ActivityManagerContentProviderAppProcessHandoffError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OwnerNotReady(message) => write!(
                formatter,
                "AMS ContentProvider app-process handoff is not ready: {message}"
            ),
            Self::Process(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for ActivityManagerContentProviderAppProcessHandoffError {}

/// Owner-local issuance edge used only by the typed extension of the existing `activity` Binder.
pub trait ActivityManagerContentProviderAppProcessHandoffSource: Send + Sync {
    /// Issues the one typed lifecycle/publication Binder receipt for the verified attaching app
    /// process, consuming that ProcessRecord generation's replay claim on success.
    fn issue_content_provider_app_process_handoff(
        &self,
        caller_pid: i32,
        caller_uid: u32,
        start_seq: u64,
    ) -> Result<
        NativeActivityManagerContentProviderAppProcessHandoff,
        ActivityManagerContentProviderAppProcessHandoffError,
    >;
}

/// Exact ProcessRecord identity against which Package/Storage produce bind data.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActivityManagerApplicationStorageRequest {
    /// Kernel process ID recorded by the attaching `ProcessRecord`.
    pub pid: i32,
    /// Monotonic process-start sequence that distinguishes this launch from PID reuse.
    pub start_seq: u64,
    /// Process name selected from the live Package process definition for this launch.
    pub process_name: String,
    /// Package whose application context and app-data directories are being bound.
    pub package_name: String,
    /// Full per-user UID of the process, including an isolated or SDK-sandbox UID when applicable.
    pub process_uid: u32,
    /// Full per-user UID assigned to the package whose storage is projected.
    pub package_uid: u32,
    /// Nonzero Package generation required for this exact Package/Storage join. Primary attach
    /// uses ProcessRecord's launch receipt; cross-package LoadedApk uses that package's receipt.
    pub expected_package_generation: u64,
    /// Android user derived from both the process and package UIDs.
    pub user_id: u32,
    /// Exact ISA selected for this ProcessRecord before process creation.
    pub selected_isa: String,
    /// Whether this launch uses an isolated UID and therefore cannot inherit package app data.
    pub isolated: bool,
    /// Whether this launch is an SDK-sandbox process with its owner-defined storage treatment.
    pub sdk_sandbox: bool,
}

/// Package's semantic classification for the selected application instruction set.
///
/// This owner-neutral carrier preserves the distinction needed to reconstruct the exact Package
/// receipt without making AMS an ABI authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityManagerPackageInstructionSetKind {
    /// Package retained the system-default instruction set rather than selecting a concrete ABI.
    SystemDefault,
    /// Package selected an ABI whose Android instruction set is `arm64`.
    Arm64,
    /// Package selected another concrete Android instruction set.
    Other,
}

/// Package-authoritative bitness of the selected application instruction set.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ActivityManagerPackageInstructionSetBitness {
    /// A 32-bit instruction set.
    Bit32,
    /// A 64-bit instruction set.
    Bit64,
}

/// Package ApplicationInfo plus StorageManager's current user-key observation for bindApplication.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActivityManagerApplicationStorageProjection {
    /// Same PMS generation's Native library paths, declared sonames, target SDK
    /// and partition facts; owned values live through this bind projection.
    /// Namespace policy and loaded-library state remain in the original Native owner.
    pub package_native_libraries: native_framework::native_application_thread_client::native_library_paths::NativeLibraryNamespaceInfo,
    /// Original generated ApplicationInfo public flags from the same Package/User projection.
    pub package_application_info_flags: crate::native_activity_manager_runtime::process::ProcessApplicationInfoFlags,
    /// Same Package ApplicationInfo snapshot's onBackEnabled projection, not a raw ext mask.
    pub package_on_back_invoked_callback_enabled: bool,
    /// Same Package ApplicationInfo snapshot's isProfileable, not profileable-by-shell.
    pub package_profileable: bool,
    /// Original supports-screens required width, not a Context/Resources fallback.
    pub package_requires_smallest_width_dp: i32,
    /// Original supports-screens compatible width limit.
    pub package_compatible_width_limit_dp: i32,
    /// Original supports-screens largest width limit.
    pub package_largest_width_limit_dp: i32,
    /// Copied Package ApplicationInfo source, not AMS network policy.
    pub package_network_security: crate::native_activity_manager_runtime::services::ResolvedNetworkSecurityConfig,
    /// Original Package ApplicationInfo constructor declarations from the same snapshot.
    pub package_application_classes: crate::native_activity_manager_runtime::services::ResolvedApplicationClasses,
    /// Process ID echoed from the exact `ProcessRecord` snapshot used for the join.
    pub pid: i32,
    /// Process-start sequence echoed from the request to reject a recycled PID or stale launch.
    pub start_seq: u64,
    /// Live Package process name joined for this bind and required to match the request.
    pub process_name: String,
    /// Live Package name owning the projected application data.
    pub package_name: String,
    /// Full UID of the attaching process, which may differ for isolated or sandbox processes.
    pub process_uid: u32,
    /// Full UID of the package owner used to verify app-data ownership.
    pub package_uid: u32,
    /// Android user owning the Package and Storage snapshots.
    pub user_id: u32,
    /// Exact `ProcessRecord.isolated` fact echoed from the bind request.
    ///
    /// Package/Storage must carry this raw bit from the original
    /// `ApplicationBindPackageProjection`; AMS must never reconstruct it from a UID range.
    pub isolated: bool,
    /// Exact `ProcessRecord.sdk_sandbox` fact echoed from the bind request.
    ///
    /// This is mutually exclusive with `isolated` and is likewise an owner fact rather than a
    /// UID-derived heuristic.
    pub sdk_sandbox: bool,
    /// Nonzero live Package generation from which identity and package UID were read.
    pub package_generation: u64,
    /// Original generated bind ApplicationInfo object's uptime, not Package generation.
    pub package_application_info_create_timestamp: i64,
    /// Exact nullable `PackageSetting.volumeUuid` from the same Package receipt.
    ///
    /// `None` remains AOSP's internal private-volume selector; it must not be normalized to an
    /// empty string. Integration copies this value unchanged into the Storage request.
    pub package_volume_uuid: Option<String>,
    /// Exact `ApplicationInfo.isSystemApp()` fact from the same Package snapshot/generation.
    /// AMS transports this raw bit and never infers it from persistence, package names, or paths.
    pub package_system_app: bool,
    /// Exact `ApplicationInfo.FLAG_DEBUGGABLE` fact from the same Package snapshot/generation.
    /// This is copied verbatim from Package's `ApplicationBindPackageProjection`; AMS never
    /// derives it from the ProcessRecord, process flags, build type, UID, package name, or path.
    pub package_debuggable: bool,
    /// Whether Package Settings assigns the bound package to a shared UID.
    pub package_shared_uid: bool,
    /// Immutable `ApplicationInfo.sourceDir` from the same Package snapshot.
    pub package_base_code_path: String,
    /// Immutable split-name to split-code-path mapping from the same Package snapshot.
    pub package_split_code_paths: BTreeMap<String, String>,
    /// Package's same-generation ApplicationInfo Resources inputs for initial LoadedApk.
    pub package_base_resource_path: String,
    /// Split APK resource paths in PackageLite order.
    pub package_split_resource_paths: Vec<String>,
    /// Resolved shared-library APK resource paths.
    pub package_shared_library_resource_paths: Vec<String>,
    /// Package user-state overlay/resource-directory paths.
    pub package_overlay_paths: Vec<String>,
    /// ApplicationInfo.overlayPaths null and empty remain distinct through bindApplication.
    pub package_overlay_paths_present: bool,
    /// Optional isolated-split base configuration asset indices.
    pub package_base_configuration_split_indices: Option<Vec<usize>>,
    /// Package-owned Native application runtime selected for this package.
    pub package_native_runtime_path: String,
    /// Package/ABI projection's exact ISA for the independently loadable application image.
    pub package_selected_isa: String,
    /// Semantic selection kind from Package's exact instruction-set receipt.
    pub package_selected_isa_kind: ActivityManagerPackageInstructionSetKind,
    /// Package-authoritative bitness from that exact instruction-set receipt.
    pub package_selected_isa_bitness: ActivityManagerPackageInstructionSetBitness,
    /// Package-selected canonical path of the loadable image, distinct from the launcher.
    pub package_native_image_path: String,
    /// Build-produced immutable identity of that exact image artifact.
    pub package_native_image_id: [u8; 32],
    /// Nonzero Storage owner generation sampled at the bind boundary.
    pub storage_generation: u64,
    /// Effective `ApplicationInfo.dataDir`, selected from the CE or DE directory by package policy.
    pub data_dir: String,
    /// Package ApplicationInfo credential-encrypted data directory.
    pub credential_protected_data_dir: String,
    /// Package ApplicationInfo device-encrypted data directory.
    pub device_protected_data_dir: String,
    /// Whether the package's default application context selects device-protected storage.
    pub default_to_device_protected_storage: bool,
    /// Whether this process is permitted to receive the package's application-data paths.
    pub app_data_allowed: bool,
    /// Whether an independent AppData path receipt exists; AOSP does not require one at bind.
    pub app_data_paths_verified: bool,
    /// Whether the user's CE key is currently unlocked for credential-protected access.
    pub credential_encrypted_storage_unlocked: bool,
    /// Whether installd/AppData preparation for this package's CE directory has completed.
    pub credential_protected_data_prepared: bool,
    /// Whether installd/AppData preparation for this package's DE directory has completed.
    pub device_protected_data_prepared: bool,
}

/// D02 Package ApplicationInfo and StorageManager user-key projection at attach.
///
/// `snapshot_for_bind` must join live owner snapshots without storing either authority in AMS.
/// `is_current` is the final lock-free full-currentness check before the remote bind call. A later
/// owner publish remains responsible for scheduling `scheduleApplicationStorageChanged` in normal
/// AOSP order; AMS must never hold Package/Storage locks across an application Binder transaction.
pub trait ActivityManagerApplicationStorageSource: Send + Sync {
    /// Joins current Package and Storage/AppData facts for exactly this process launch.
    ///
    /// Resolve Package's ApplicationInfo paths and StorageManager.isUserKeyUnlocked. AOSP does not
    /// require boot-completed vold replay or AppData preparation receipts before this Binder call.
    fn snapshot_for_bind(
        &self,
        request: &ActivityManagerApplicationStorageRequest,
    ) -> Result<ActivityManagerApplicationStorageProjection, String>;

    /// Revalidates the full Package receipt, Storage generation and live user-key value without
    /// holding either owner lock across the application Binder transaction.
    fn is_current(
        &self,
        projection: &ActivityManagerApplicationStorageProjection,
    ) -> Result<bool, String>;
}

/// Exact ProcessRecord + final Package receipt that authorizes one private PermissionController
/// capability injection.
///
/// This is intentionally not a service lookup key or a general capability registry. Integration
/// receives it only at the just-before-`bindApplication` edge and must bind its result to every
/// listed value, including the process start sequence and Package generation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActivityManagerPermissionControllerBindersRequest {
    /// Kernel process ID from the attached ProcessRecord; retained to reject PID reuse.
    pub pid: i32,
    /// Exact ProcessRecord generation (`startSeq`) for this launch.
    pub start_seq: u64,
    /// Must be the canonical PermissionController process name.
    pub process_name: String,
    /// Must be the canonical PermissionController package name.
    pub package_name: String,
    /// Full UID of the process, required to be the ordinary package UID.
    pub process_uid: u32,
    /// Full UID of the Package receipt, required to equal `process_uid`.
    pub package_uid: u32,
    /// Android user derived from both UIDs.
    pub user_id: u32,
    /// Final current Package generation joined by Package + Storage/AppData.
    pub package_generation: u64,
    /// Original ProcessRecord isolated fact; it must be false for this capability.
    pub isolated: bool,
    /// Original ProcessRecord SDK-sandbox fact; it must be false for this capability.
    pub sdk_sandbox: bool,
}

/// The fixed five-owner private Binder bundle for one PermissionController bind receipt.
///
/// There is deliberately no optional slot, ServiceManager name, cached authority, or sixth
/// private handle. A missing owner endpoint is represented by source failure and prevents the
/// app bind rather than manufacturing an incomplete carrier.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActivityManagerPermissionControllerBindersBundle {
    /// Private Package owner Binder for this PermissionController process bind.
    pub package_service: SpIBinder,
    /// Private Permission service Binder for this PermissionController process bind.
    pub permission_service: SpIBinder,
    /// Private PermissionManager Binder for this PermissionController process bind.
    pub permission_manager: SpIBinder,
    /// Private AppOps owner Binder for this PermissionController process bind.
    pub app_ops_service: SpIBinder,
    /// Private Role owner Binder for this PermissionController process bind.
    pub role_service: SpIBinder,
}

/// Immutable Integration receipt pairing the fixed owner endpoints with their exact bind identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ActivityManagerPermissionControllerBindersProjection {
    /// Attached ProcessRecord kernel PID, retained to reject PID reuse at injection time.
    pub pid: i32,
    /// Attached ProcessRecord `startSeq` for the exact process receiving the private Binders.
    pub start_seq: u64,
    /// Canonical PermissionController process name verified by the Integration source.
    pub process_name: String,
    /// Canonical PermissionController package name verified by the Integration source.
    pub package_name: String,
    /// Full UID of the target process, required to remain its ordinary package UID.
    pub process_uid: u32,
    /// Full UID from the current Package receipt, required to equal `process_uid`.
    pub package_uid: u32,
    /// Android user derived from the verified process and package UIDs.
    pub user_id: u32,
    /// Current Package generation paired with the endpoint publication.
    pub package_generation: u64,
    /// Original ProcessRecord isolated-process fact, required to remain false for this bind.
    pub isolated: bool,
    /// Original ProcessRecord SDK-sandbox fact, required to remain false for this bind.
    pub sdk_sandbox: bool,
    /// The complete fixed five-owner endpoint bundle for this exact verified launch.
    pub binders: ActivityManagerPermissionControllerBindersBundle,
}

/// One write-once Integration edge for the five real owner endpoints consumed by the Native
/// PermissionController process.
///
/// Implementations must use their already-composed owner Binders directly: they must not query
/// ServiceManager, install a registry/default, or synthesize an endpoint. `snapshot_for_bind`
/// and `is_current` must bind all five local system_server Binders to the precise
/// request/projection receipt; either failure makes the pending `bindApplication` ineligible.
pub trait ActivityManagerPermissionControllerBindersSource: Send + Sync {
    /// Returns the full fixed binder bundle for exactly this launch or fails closed.
    fn snapshot_for_bind(
        &self,
        request: &ActivityManagerPermissionControllerBindersRequest,
    ) -> Result<ActivityManagerPermissionControllerBindersProjection, String>;

    /// Revalidates the source-owned identity, Package generation and endpoint publication after
    /// AMS's final Package + Storage currentness check and immediately before injection.
    fn is_current(
        &self,
        projection: &ActivityManagerPermissionControllerBindersProjection,
    ) -> Result<bool, String>;
}

/// AMS-local write-once attachment for the narrow Integration source above.
///
/// The slot holds no endpoint cache or routing state. It merely preserves the existing AMS
/// construction order while making an omitted/duplicate/poisoned Integration handoff fail closed
/// at the one PermissionController bind that needs it.
struct ActivityManagerPermissionControllerBindersAttachment {
    source: Mutex<Option<Arc<dyn ActivityManagerPermissionControllerBindersSource>>>,
}

impl ActivityManagerPermissionControllerBindersAttachment {
    fn new() -> Self {
        Self {
            source: Mutex::new(None),
        }
    }

    fn attach(
        &self,
        source: Arc<dyn ActivityManagerPermissionControllerBindersSource>,
    ) -> Result<(), String> {
        let mut slot = self.source.lock().map_err(|_| {
            "ActivityManager PermissionController Binder attachment lock is poisoned".to_owned()
        })?;
        if slot.is_some() {
            return Err(
                "ActivityManager PermissionController Binder source is already attached".to_owned(),
            );
        }
        *slot = Some(source);
        Ok(())
    }

    fn source(&self) -> Result<Arc<dyn ActivityManagerPermissionControllerBindersSource>, String> {
        self.source
            .lock()
            .map_err(|_| {
                "ActivityManager PermissionController Binder attachment lock is poisoned".to_owned()
            })?
            .clone()
            .ok_or_else(|| {
                "ActivityManager PermissionController Binder source is not attached".to_owned()
            })
    }
}

fn canonical_absolute_path(value: &str) -> bool {
    if value.is_empty() || value.contains('\0') {
        return false;
    }
    let mut components = Path::new(value).components();
    matches!(components.next(), Some(Component::RootDir))
        && components.all(|component| matches!(component, Component::Normal(_)))
}

fn read_only_system_image_path(value: &str) -> bool {
    [
        "/system",
        "/system_ext",
        "/product",
        "/vendor",
        "/odm",
        "/apex",
    ]
    .iter()
    .any(|root| {
        value
            .strip_prefix(root)
            .map_or(false, |suffix| suffix.starts_with('/') && suffix.len() > 1)
    })
}

fn validate_application_storage_projection(
    request: &ActivityManagerApplicationStorageRequest,
    projection: &ActivityManagerApplicationStorageProjection,
) -> Result<(), String> {
    if request.isolated && request.sdk_sandbox
        || projection.isolated && projection.sdk_sandbox
        || projection.pid != request.pid
        || projection.start_seq != request.start_seq
        || projection.process_name != request.process_name
        || projection.package_name != request.package_name
        || projection.process_uid != request.process_uid
        || projection.package_uid != request.package_uid
        || projection.package_generation != request.expected_package_generation
        || projection.user_id != request.user_id
        || projection.isolated != request.isolated
        || projection.sdk_sandbox != request.sdk_sandbox
        || request.selected_isa.is_empty()
        || request.selected_isa.as_bytes().contains(&0)
        || request.selected_isa.contains('/')
        || projection.package_selected_isa != request.selected_isa
        || projection.process_uid / PER_USER_RANGE as u32 != projection.user_id
        || projection.package_uid / PER_USER_RANGE as u32 != projection.user_id
        || projection.package_generation == 0
        || projection.storage_generation == 0
    {
        return Err("bind storage projection identity/generation mismatch".to_owned());
    }
    let mut code_paths = BTreeSet::new();
    if !canonical_absolute_path(&projection.package_base_code_path)
        || !canonical_absolute_path(&projection.package_base_resource_path)
        || projection.package_split_resource_paths.iter().any(|path| !canonical_absolute_path(path))
        || projection.package_shared_library_resource_paths.iter().any(|path| !canonical_absolute_path(path))
        || projection.package_overlay_paths.iter().any(|path| !canonical_absolute_path(path))
        || !canonical_absolute_path(&projection.package_native_runtime_path)
        || !canonical_absolute_path(&projection.package_native_image_path)
        || !read_only_system_image_path(&projection.package_native_image_path)
        || projection.package_native_image_path == projection.package_native_runtime_path
        || projection
            .package_native_image_id
            .iter()
            .all(|byte| *byte == 0)
        || !code_paths.insert(projection.package_base_code_path.as_str())
        || projection
            .package_split_code_paths
            .iter()
            .any(|(name, path)| {
                name.is_empty()
                    || name.contains('\0')
                    || !canonical_absolute_path(path)
                    || !code_paths.insert(path.as_str())
            })
    {
        return Err("bind Package code/runtime facts are invalid or duplicated".to_owned());
    }
    if !request.isolated && !request.sdk_sandbox && projection.process_uid != projection.package_uid
    {
        return Err("ordinary process UID does not match Package UID".to_owned());
    }
    if (request.isolated || request.sdk_sandbox) && projection.process_uid == projection.package_uid
    {
        return Err("isolated/SDK-sandbox process reused the Package UID".to_owned());
    }
    if (request.isolated || request.sdk_sandbox) && projection.app_data_allowed {
        return Err(
            "isolated/SDK-sandbox process was granted ordinary package app data".to_owned(),
        );
    }
    if !projection.app_data_allowed {
        if !projection.data_dir.is_empty()
            || !projection.credential_protected_data_dir.is_empty()
            || !projection.device_protected_data_dir.is_empty()
            || projection.app_data_paths_verified
            || projection.credential_protected_data_prepared
            || projection.device_protected_data_prepared
        {
            return Err("unavailable app data carried paths or preparation facts".to_owned());
        }
        return Ok(());
    }
    if !canonical_absolute_path(&projection.data_dir)
        || !canonical_absolute_path(&projection.credential_protected_data_dir)
        || !canonical_absolute_path(&projection.device_protected_data_dir)
        || projection.credential_protected_data_dir == projection.device_protected_data_dir
    {
        return Err("bind Package ApplicationInfo paths are not canonical".to_owned());
    }
    let expected_data_dir = if projection.default_to_device_protected_storage {
        &projection.device_protected_data_dir
    } else {
        &projection.credential_protected_data_dir
    };
    if &projection.data_dir != expected_data_dir {
        return Err("bind dataDir does not match default storage selection".to_owned());
    }
    // AOSP bindApplication does not await installd/AppData preparation. The actual file
    // operation retains its original preparation and kernel-permission error boundary.
    Ok(())
}

fn application_storage_to_wire(
    projection: &ActivityManagerApplicationStorageProjection,
) -> Result<NativeApplicationStorageData, String> {
    Ok(NativeApplicationStorageData {
        packageName: projection.package_name.clone(),
        uid: i32::try_from(projection.process_uid)
            .map_err(|_| "bind storage process UID exceeds Android int".to_owned())?,
        userId: i32::try_from(projection.user_id)
            .map_err(|_| "bind storage user ID exceeds Android int".to_owned())?,
        packageGeneration: i64::try_from(projection.package_generation)
            .map_err(|_| "bind Package generation exceeds Android long".to_owned())?,
        storageGeneration: i64::try_from(projection.storage_generation)
            .map_err(|_| "bind Storage generation exceeds Android long".to_owned())?,
        dataDir: projection.data_dir.clone(),
        credentialProtectedDataDir: projection.credential_protected_data_dir.clone(),
        deviceProtectedDataDir: projection.device_protected_data_dir.clone(),
        defaultToDeviceProtectedStorage: projection.default_to_device_protected_storage,
        appDataAllowed: projection.app_data_allowed,
        appDataPathsVerified: projection.app_data_paths_verified,
        credentialEncryptedStorageUnlocked: projection.credential_encrypted_storage_unlocked,
        credentialProtectedDataPrepared: projection.credential_protected_data_prepared,
        deviceProtectedDataPrepared: projection.device_protected_data_prepared,
    })
}

fn application_classes_to_wire(
    classes: &crate::native_activity_manager_runtime::services::ResolvedApplicationClasses,
) -> NativeApplicationClassInfo {
    NativeApplicationClassInfo {
        className: classes.class_name.clone(),
        processNames: classes.by_process.keys().cloned().collect(),
        processClassNames: classes.by_process.values().cloned().collect(),
        componentFactory: classes.component_factory.clone(),
    }
}

fn network_security_to_wire(info: &crate::native_activity_manager_runtime::services::ResolvedNetworkSecurityConfig)
    -> NativeNetworkSecurityConfigInfo {
    NativeNetworkSecurityConfigInfo { flags: info.flags as i32, privateFlags: info.private_flags as i32,
        targetSdk: info.target_sdk, configResource: info.config_resource as i32,
        instantApp: info.instant_app, processName: Some(info.process_name.clone()) }
}

fn empty_permission_controller_binders() -> NativePermissionControllerBinders {
    NativePermissionControllerBinders {
        version: 0,
        processGeneration: 0,
        packageGeneration: 0,
        packageName: String::new(),
        uid: 0,
        userId: 0,
        packageService: None,
        permissionService: None,
        permissionManager: None,
        appOpsService: None,
        roleService: None,
    }
}

fn permission_controller_binders_are_absent(binders: &NativePermissionControllerBinders) -> bool {
    binders.version == 0
        && binders.processGeneration == 0
        && binders.packageGeneration == 0
        && binders.packageName.is_empty()
        && binders.uid == 0
        && binders.userId == 0
        && binders.packageService.is_none()
        && binders.permissionService.is_none()
        && binders.permissionManager.is_none()
        && binders.appOpsService.is_none()
        && binders.roleService.is_none()
}

fn permission_controller_binders_request_for_bind(
    storage_request: &ActivityManagerApplicationStorageRequest,
    storage_projection: &ActivityManagerApplicationStorageProjection,
    persistent: bool,
    restricted_backup_mode: bool,
) -> Result<Option<ActivityManagerPermissionControllerBindersRequest>, String> {
    if storage_request.package_name != PERMISSION_CONTROLLER_PACKAGE {
        return Ok(None);
    }
    if storage_request.start_seq == 0
        || storage_request.process_name != PERMISSION_CONTROLLER_PACKAGE
        || storage_request.process_uid != storage_request.package_uid
        || storage_request.process_uid / PER_USER_RANGE as u32 != storage_request.user_id
        || storage_request.process_uid % (PER_USER_RANGE as u32) < AID_APP_START
        || storage_request.expected_package_generation == 0
        || storage_request.isolated
        || storage_request.sdk_sandbox
        || persistent
        || restricted_backup_mode
        || storage_projection.pid != storage_request.pid
        || storage_projection.start_seq != storage_request.start_seq
        || storage_projection.process_name != storage_request.process_name
        || storage_projection.package_name != storage_request.package_name
        || storage_projection.process_uid != storage_request.process_uid
        || storage_projection.package_uid != storage_request.package_uid
        || storage_projection.user_id != storage_request.user_id
        || storage_projection.package_generation != storage_request.expected_package_generation
        || storage_projection.isolated
        || storage_projection.sdk_sandbox
        || !storage_projection.package_system_app
    {
        return Err(
            "PermissionController bind does not match its ordinary current ProcessRecord/Package receipt"
                .to_owned(),
        );
    }
    Ok(Some(ActivityManagerPermissionControllerBindersRequest {
        pid: storage_request.pid,
        start_seq: storage_request.start_seq,
        process_name: storage_request.process_name.clone(),
        package_name: storage_request.package_name.clone(),
        process_uid: storage_request.process_uid,
        package_uid: storage_request.package_uid,
        user_id: storage_request.user_id,
        package_generation: storage_request.expected_package_generation,
        isolated: storage_request.isolated,
        sdk_sandbox: storage_request.sdk_sandbox,
    }))
}

fn validate_permission_controller_binder_descriptor(
    binder: &SpIBinder,
    expected_descriptor: &'static str,
) -> Result<(), String> {
    if !binder.is_binder_alive() {
        return Err(format!(
            "PermissionController {expected_descriptor} Binder is dead"
        ));
    }
    if binder.is_remote() {
        return Err(format!(
            "PermissionController {expected_descriptor} Binder is not a local system_server owner endpoint"
        ));
    }
    // These five Integration endpoints are the already-created Native owner Binders in this
    // system_server process. NDK deliberately disallows issuing the reserved
    // `INTERFACE_TRANSACTION` through its public transaction API, so inspect the actual local
    // interface class instead. A remote/unassociated substitute has no class here and is
    // rejected; AMS never accepts a descriptor supplied as metadata by Integration.
    let mut descriptor_binder = binder.clone();
    let actual = descriptor_binder
        .get_class()
        .map(|class| class.get_descriptor())
        .ok_or_else(|| {
            format!(
                "PermissionController {expected_descriptor} Binder has no local interface class"
            )
        })?;
    if actual != expected_descriptor {
        return Err(format!(
            "PermissionController Binder descriptor mismatch: expected {expected_descriptor}, got {actual}"
        ));
    }
    if !binder.is_binder_alive() {
        return Err(format!(
            "PermissionController {expected_descriptor} Binder died during descriptor validation"
        ));
    }
    Ok(())
}

fn validate_permission_controller_binders_projection(
    request: &ActivityManagerPermissionControllerBindersRequest,
    projection: &ActivityManagerPermissionControllerBindersProjection,
) -> Result<(), String> {
    if request.pid <= 0
        || request.start_seq == 0
        || request.package_generation == 0
        || request.package_name != PERMISSION_CONTROLLER_PACKAGE
        || request.process_name != PERMISSION_CONTROLLER_PACKAGE
        || request.process_uid != request.package_uid
        || request.process_uid / PER_USER_RANGE as u32 != request.user_id
        || request.process_uid % (PER_USER_RANGE as u32) < AID_APP_START
        || request.isolated
        || request.sdk_sandbox
        || projection.pid != request.pid
        || projection.start_seq != request.start_seq
        || projection.process_name != request.process_name
        || projection.package_name != request.package_name
        || projection.process_uid != request.process_uid
        || projection.package_uid != request.package_uid
        || projection.user_id != request.user_id
        || projection.package_generation != request.package_generation
        || projection.isolated != request.isolated
        || projection.sdk_sandbox != request.sdk_sandbox
    {
        return Err(
            "PermissionController Binder source identity/generation does not match bind receipt"
                .to_owned(),
        );
    }

    let binders = [
        (
            &projection.binders.package_service,
            PACKAGE_PERMISSION_CONTROLLER_DESCRIPTOR,
        ),
        (
            &projection.binders.permission_service,
            PERMISSION_CONTROLLER_BACKEND_DESCRIPTOR,
        ),
        (
            &projection.binders.permission_manager,
            PERMISSION_MANAGER_DESCRIPTOR,
        ),
        (
            &projection.binders.app_ops_service,
            APP_OPS_PERMISSION_CONTROLLER_DESCRIPTOR,
        ),
        (&projection.binders.role_service, ROLE_DESCRIPTOR),
    ];
    for (index, (binder, _)) in binders.iter().enumerate() {
        if binders[..index]
            .iter()
            .any(|(previous, _)| *previous == *binder)
        {
            return Err(
                "PermissionController Binder source reused one Binder for multiple owners"
                    .to_owned(),
            );
        }
    }
    for (binder, descriptor) in binders {
        validate_permission_controller_binder_descriptor(binder, descriptor)?;
    }
    Ok(())
}

fn attach_permission_controller_binders_for_bind(
    attachment: &ActivityManagerPermissionControllerBindersAttachment,
    bind_data: &mut NativeBindApplicationData,
    storage_request: &ActivityManagerApplicationStorageRequest,
    storage_projection: &ActivityManagerApplicationStorageProjection,
    persistent: bool,
    restricted_backup_mode: bool,
) -> Result<(), String> {
    if !permission_controller_binders_are_absent(&bind_data.permissionControllerBinders) {
        return Err(
            "bindApplication PermissionController Binder carrier was prepopulated".to_owned(),
        );
    }
    let Some(request) = permission_controller_binders_request_for_bind(
        storage_request,
        storage_projection,
        persistent,
        restricted_backup_mode,
    )? else {
        return Ok(());
    };

    let source = attachment.source()?;
    let projection = source.snapshot_for_bind(&request)?;
    validate_permission_controller_binders_projection(&request, &projection)?;
    match source.is_current(&projection)? {
        true => {}
        false => {
            return Err(
                "PermissionController Binder source receipt became stale before bindApplication"
                    .to_owned(),
            )
        }
    }
    // The source currentness result is not a substitute for a final local Binder death and
    // descriptor check. This is the last external validation before the one-way app transaction.
    validate_permission_controller_binders_projection(&request, &projection)?;
    attach_permission_controller_binders_to_aidl(
        bind_data,
        request.start_seq,
        &PermissionControllerBindersCarrier {
            package_service: projection.binders.package_service,
            permission_service: projection.binders.permission_service,
            permission_manager: projection.binders.permission_manager,
            app_ops_service: projection.binders.app_ops_service,
            role_service: projection.binders.role_service,
        },
    )
}

/// Real Binder transport from ActiveServices to the app-owned application thread.
#[derive(Default)]
pub struct BinderApplicationThreadTransport;

impl BinderApplicationThreadTransport {
    pub(crate) fn interface(
        application_thread: &SpIBinder,
    ) -> Result<Strong<dyn INativeApplicationThread>, String> {
        application_thread
            .clone()
            .into_interface::<dyn INativeApplicationThread>()
            .map_err(|status| format!("invalid Native application-thread Binder: {status:?}"))
    }

    fn call_error(operation: &str, status: Status) -> ApplicationThreadCallError {
        ApplicationThreadCallError::from_status(operation, status)
    }

    fn service_interface(
        application_thread: &SpIBinder,
        operation: &str,
    ) -> Result<Strong<dyn INativeApplicationThread>, ApplicationThreadCallError> {
        application_thread.clone().into_interface::<dyn INativeApplicationThread>()
            .map_err(|status| Self::call_error(operation, Status::from(status)))
    }
}

/// AppErrors transport for `ProcessRecord.scheduleCrashLocked` on the same application thread.
#[derive(Default)]
pub struct BinderApplicationErrorTransport;

impl ApplicationErrorTransport for BinderApplicationErrorTransport {
    fn schedule_crash(
        &self,
        application_thread: &SpIBinder,
        message: &str,
        exception_type: i32,
        owner_payload: &[u8],
    ) -> Result<(), ApplicationErrorCallError> {
        let interface = BinderApplicationThreadTransport::interface(application_thread)
            .map_err(ApplicationErrorCallError::Remote)?;
        interface
            .r#scheduleCrash(message, exception_type, owner_payload)
            .map_err(|status| {
                let message = format!("scheduleCrash failed: {status:?}");
                if status.transaction_error() == StatusCode::DEAD_OBJECT {
                    ApplicationErrorCallError::DeadObject(message)
                } else {
                    ApplicationErrorCallError::Remote(message)
                }
            })
    }
}

impl OomAdjusterApplicationThreadSource for BinderApplicationThreadTransport {
    fn set_process_state_for_oom(&self, application_thread: &SpIBinder,
        process_state: i32) -> binder::Result<()> {
        application_thread.clone().into_interface::<dyn INativeApplicationThread>()
            .map_err(Status::from)?.r#setProcessState(process_state)
    }

    fn set_process_state(
        &self,
        application_thread: &SpIBinder,
        process_state: i32,
    ) -> Result<(), String> {
        Self::interface(application_thread)?
            .r#setProcessState(process_state)
            .map_err(|status| format!("setProcessState failed: {status:?}"))
    }

    fn schedule_low_memory(&self, application_thread: &SpIBinder) -> Result<(), String> {
        Self::interface(application_thread)?
            .r#scheduleLowMemory()
            .map_err(|status| format!("scheduleLowMemory failed: {status:?}"))
    }

    fn schedule_trim_memory(
        &self,
        application_thread: &SpIBinder,
        level: i32,
    ) -> binder::Result<()> {
        application_thread
            .clone()
            .into_interface::<dyn INativeApplicationThread>()
            .map_err(Status::from)?
            .r#scheduleTrimMemory(level)
    }
}

impl ApplicationThreadTransport for BinderApplicationThreadTransport {
    fn schedule_create_service(
        &self,
        application_thread: &SpIBinder,
        service: ServiceToken,
        info: &ResolvedService,
        process_state: i32,
    ) -> Result<(), ApplicationThreadCallError> {
        let defining_uid = i32::try_from(info.uid).map_err(|_| {
            ApplicationThreadCallError::OriginalUnchecked(
                native_framework::native_handler_runtime::CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::InvalidData,
                        format!("service defining UID {} exceeds Android int", info.uid))))
        })?;
        let service_flags = info.service_flags as i32;
        let package_generation = i64::try_from(info.package_generation).map_err(|_| {
            ApplicationThreadCallError::OriginalUnchecked(
                native_framework::native_handler_runtime::CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::InvalidData,
                        "Service Package generation exceeds Android long")))
        })?;
        let base_configuration_split_indices = info.loaded_package.base_configuration_split_indices
            .as_deref().unwrap_or(&[]).iter().map(|index| i32::try_from(*index)
                .map_err(|_| ApplicationThreadCallError::OriginalUnchecked(
                    native_framework::native_handler_runtime::CallbackFailure::new(
                        std::io::Error::new(std::io::ErrorKind::InvalidData,
                            "Service resource split index exceeds Android int")))))
            .collect::<Result<Vec<_>, _>>()?;
        let payload = NativeServiceInfo {
            component: component_to_aidl(&info.component),
            packageName: info.package_name.clone(),
            definingUid: defining_uid,
            processName: info.process_name.clone(),
            targetSdkVersion: info.target_sdk_version,
            serviceFlags: service_flags,
            foregroundServiceType: info.foreground_service_type as i32,
            permission: info.permission.clone(),
            exported: info.exported,
            instantApp: info.instant_app,
            persistent: info.persistent,
            applicationInfo: NativeServicePackageInfo {
                nativeLibraries: info.loaded_package.native_libraries.to_wire(),
                networkSecurity: network_security_to_wire(&info.loaded_package.network_security),
                applicationClasses: application_classes_to_wire(&info.loaded_package.application_classes),
                packageGeneration: package_generation,
                sharedUid: info.loaded_package.shared_uid,
                baseCodePath: info.loaded_package.base_code_path.clone(),
                splitNames: info.loaded_package.split_code_paths.keys().cloned().collect(),
                splitCodePaths: info.loaded_package.split_code_paths.values().cloned().collect(),
                nativeRuntimePath: info.runtime_path.clone(),
                selectedIsa: info.target_instruction_set.instruction_set().to_owned(),
                nativeImagePath: info.loaded_package.native_image.as_ref()
                    .map(|image| image.canonical_image_path.clone()),
                nativeImageId: info.loaded_package.native_image.as_ref()
                    .map(|image| image.image_id.to_vec()),
                dataDir: info.loaded_package.data_dir.clone(),
                credentialProtectedDataDir: info.loaded_package.credential_protected_data_dir.clone(),
                deviceProtectedDataDir: info.loaded_package.device_protected_data_dir.clone(),
                defaultToDeviceProtectedStorage: info.loaded_package.default_to_device_protected_storage,
                systemApp: info.system_app,
                debuggable: info.debuggable,
                baseResourcePath: info.loaded_package.base_resource_path.clone(),
                splitResourcePaths: info.loaded_package.split_resource_paths.clone(),
                sharedLibraryResourcePaths: info.loaded_package.shared_library_resource_paths.clone(),
                overlayPaths: info.loaded_package.overlay_paths.clone(),
                hasBaseConfigurationSplits: info.loaded_package.base_configuration_split_indices.is_some(),
                baseConfigurationSplitIndices: base_configuration_split_indices,
            },
        };
        Self::service_interface(application_thread, "scheduleCreateService")?
            .r#scheduleCreateService(&service.0, &payload, process_state)
            .map_err(|status| Self::call_error("scheduleCreateService", status))
    }

    fn schedule_service_args(
        &self,
        application_thread: &SpIBinder,
        service: ServiceToken,
        args: &[ServiceStartArgs],
    ) -> Result<(), ApplicationThreadCallError> {
        let payload = args
            .iter()
            .map(|args| NativeServiceStartArgs {
                taskRemoved: args.task_removed,
                startId: args.start_id,
                flags: args.flags as i32,
                intent: args.intent.as_ref().map(intent_to_aidl),
                ownerPayload: args.owner_payload.clone(),
            })
            .collect::<Vec<_>>();
        Self::service_interface(application_thread, "scheduleServiceArgs")?
            .r#scheduleServiceArgs(&service.0, &payload)
            .map_err(|status| Self::call_error("scheduleServiceArgs", status))
    }

    fn schedule_bind_service(
        &self,
        application_thread: &SpIBinder,
        service: ServiceToken,
        intent: &native_framework::native_intent::Intent,
        rebind: bool,
        process_state: i32,
        bind_sequence: u64,
    ) -> Result<(), ApplicationThreadCallError> {
        // Original mNextBindSeq is a Java long, including its signed wrapping bits.
        let bind_sequence = bind_sequence as i64;
        Self::service_interface(application_thread, "scheduleBindService")?
            .r#scheduleBindService(&service.0, &intent_to_aidl(intent), rebind,
                process_state, bind_sequence)
            .map_err(|status| Self::call_error("scheduleBindService", status))
    }

    fn schedule_unbind_service(
        &self,
        application_thread: &SpIBinder,
        service: ServiceToken,
        intent: &native_framework::native_intent::Intent,
    ) -> Result<(), ApplicationThreadCallError> {
        Self::service_interface(application_thread, "scheduleUnbindService")?
            .r#scheduleUnbindService(&service.0, &intent_to_aidl(intent))
            .map_err(|status| Self::call_error("scheduleUnbindService", status))
    }

    fn schedule_stop_service(
        &self,
        application_thread: &SpIBinder,
        service: ServiceToken,
    ) -> Result<(), ApplicationThreadCallError> {
        Self::service_interface(application_thread, "scheduleStopService")?
            .r#scheduleStopService(&service.0)
            .map_err(|status| Self::call_error("scheduleStopService", status))
    }

    fn schedule_timeout_service(
        &self,
        application_thread: &SpIBinder,
        service: ServiceToken,
        start_id: i32,
    ) -> Result<(), ApplicationThreadCallError> {
        Self::service_interface(application_thread, "scheduleTimeoutService")?
            .r#scheduleTimeoutService(&service.0, start_id)
            .map_err(|status| Self::call_error("scheduleTimeoutService", status))
    }
}

/// Real Binder transport from BroadcastQueueModernImpl state to the application main thread.
#[derive(Default)]
pub struct BinderBroadcastApplicationThreadTransport;

// Failure-only readout for the actual registered-receiver call. Class metadata and
// canonical identities are local reads of these retained Binders, never descriptor IPC.
fn registered_receiver_transport_failure(stage: &str, application_thread: &SpIBinder,
    receiver: &SpIBinder, delivery: &BroadcastDelivery, status: &Status) {
    let class = application_thread.clone().get_class().map(|class| class.get_descriptor());
    native_framework::native_log_output::error_record(
        native_framework::native_log_output::SYSTEM, "NativeBroadcastDiag",
        &format!("registered_receiver failure owner=AMS stage={stage} thread=0x{:x} thread_remote={} thread_class={class:?} receiver=0x{:x} receiver_remote={} action={:?} user={} ordered={} assume_delivered={} exception={:?} transaction={:?} service_specific={} payload=REDACTED",
            native_framework::native_binder_death::object_identity(application_thread),
            application_thread.is_remote(),
            native_framework::native_binder_death::object_identity(receiver), receiver.is_remote(),
            delivery.intent.action, delivery.sending_user_id, delivery.ordered,
            delivery.assume_delivered, status.exception_code(), status.transaction_error(),
            status.service_specific_error()));
}

impl BroadcastApplicationThreadTransport for BinderBroadcastApplicationThreadTransport {
    fn create_local_result_receiver(&self, callback: Arc<dyn BroadcastLocalResultReceiver>)
        -> SpIBinder {
        BnNativeIntentReceiver::new_binder(LocalIntentReceiver { callback }, BinderFeatures::default())
            .as_binder()
    }
    fn update_time_zone(&self, application_thread: &SpIBinder) -> binder::Result<()> {
        let thread: Strong<dyn INativeApplicationThread> = application_thread.clone()
            .into_interface().map_err(Status::from)?;
        thread.r#updateTimeZone()
    }

    fn schedule_registered_receiver(
        &self,
        application_thread: &SpIBinder,
        receiver: &SpIBinder,
        delivery: &BroadcastDelivery,
    ) -> binder::Result<()> {
        let thread: Strong<dyn INativeApplicationThread> = application_thread.clone()
            .into_interface().map_err(|code| {
                let status = Status::from(code);
                registered_receiver_transport_failure("application_thread_projection",
                    application_thread, receiver, delivery, &status);
                status
            })?;
        let wire = broadcast_delivery_to_wire(delivery).map_err(|message| {
            let status = illegal_argument(message);
            registered_receiver_transport_failure("delivery_to_wire",
                application_thread, receiver, delivery, &status);
            status
        })?;
        thread.r#scheduleRegisteredReceiver(receiver, &wire).map_err(|status| {
            registered_receiver_transport_failure("application_thread_call",
                application_thread, receiver, delivery, &status);
            status
        })
    }

    fn schedule_manifest_receiver(
        &self,
        application_thread: &SpIBinder,
        receiver: &ResolvedBroadcastReceiver,
        delivery: &BroadcastDelivery,
    ) -> binder::Result<()> {
        let thread: Strong<dyn INativeApplicationThread> = application_thread.clone()
            .into_interface().map_err(Status::from)?;
        thread.r#scheduleReceiver(
            &resolved_receiver_to_wire(receiver).map_err(illegal_argument)?,
            &broadcast_delivery_to_wire(delivery).map_err(illegal_argument)?)
    }

    fn dispatch_package_broadcast(
        &self,
        application_thread: &SpIBinder,
        command: i32,
        packages: &[String],
    ) -> Result<(), String> {
        BinderApplicationThreadTransport::interface(application_thread)?
            .r#dispatchPackageBroadcast(command, packages)
            .map_err(|status| format!("dispatchPackageBroadcast failed: {status:?}"))
    }
}

// The original in-process IIntentReceiver.Stub. ApplicationThread invokes it on the thread
// selected by ProcessRecord.getOnewayThread, without a second registry or main-Looper hop.
struct LocalIntentReceiver { callback: Arc<dyn BroadcastLocalResultReceiver> }
impl Interface for LocalIntentReceiver {}
impl INativeIntentReceiver for LocalIntentReceiver {
    fn r#performReceive(&self, wire: &WireBroadcastDelivery) -> binder::Result<()> {
        let sending_uid = match wire.sendingUid {
            -1 => None,
            uid if uid >= 0 => Some(uid as u32),
            uid => return Err(illegal_argument(format!("invalid broadcast sending UID {uid}"))),
        };
        self.callback.perform_receive(BroadcastDelivery {
            intent: intent_from_aidl(&wire.intent).map_err(illegal_argument)?,
            payload: BroadcastPayload(wire.ownerPayload.clone()),
            result: broadcast_result_from_wire(&wire.result),
            ordered: wire.ordered, sticky: wire.sticky, assume_delivered: wire.assumeDelivered,
            sending_user_id: wire.sendingUserId, sending_uid,
            sending_package: wire.sendingPackage.clone(),
        }).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }
}

/// Binder callbacks owned by PendingIntentController. Controller sequencing remains on the AMS
/// Handler; this transport only performs the already-sequenced oneway transaction.
#[derive(Default)]
pub struct BinderPendingIntentCallbackTransport;

impl PendingIntentCallbackTransport for BinderPendingIntentCallbackTransport {
    fn cancelled(&self, listener: &SpIBinder) -> Result<(), String> {
        listener
            .clone()
            .into_interface::<dyn INativePendingIntentCancelListener>()
            .map_err(|status| {
                format!("invalid Native PendingIntent-cancel-listener Binder: {status:?}")
            })?
            .r#onCancelled()
            .map_err(|status| format!("PendingIntent cancel callback failed: {status:?}"))
    }
}

/// Real Binder transport from ActiveServices to the app-owned ServiceConnection dispatcher.
#[derive(Default)]
pub struct BinderServiceConnectionTransport;

impl ServiceConnectionTransport for BinderServiceConnectionTransport {
    fn connected(
        &self,
        connection: &SpIBinder,
        component: &native_framework::native_intent::ComponentName,
        service: Option<&ServiceEndpoint>,
        dead: bool,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let callback = connection
            .clone()
            .into_interface::<dyn INativeServiceConnection>()
            .map_err(|status| native_framework::native_binder_death::failure::status_to_callback_failure(
                Status::from(status)))?;
        callback
            .r#connected(
                &component_to_aidl(component),
                service.map(|endpoint| &endpoint.0),
                dead,
            )
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)
    }

    fn binder_to_string_utf16(&self, connection: &SpIBinder)
        -> Result<Vec<u16>, native_framework::native_handler_runtime::CallbackFailure> {
        native_activity_thread_runtime::service_connection_binder_to_string_utf16(connection)
    }
}

pub(crate) struct NativeActivityManagerServiceInner {
    activity_usage: crate::native_activity_manager_runtime::activity_usage::ActivityUsageReference,
    cleartext_network_ingress: self::owner::CleartextNetworkIngress,
    memory_trim_query: Arc<dyn Fn() -> i32 + Send + Sync>,
    strict_mode_reporting: strict_mode_reporting::StrictModeReporting,
    strict_mode_callbacks: Arc<strict_mode_callbacks::StrictModeCallbacks>,
    uid_state: Arc<UidStateAuthority>,
    uid_observers: UidObserverController,
    pub(crate) permissions: Arc<ActivityManagerPermissionAuthority>,
    usage_stats: Arc<dyn ActivityManagerUsageStatsSource>,
    incoming_users: Arc<dyn ActivityManagerIncomingUserSource>,
    pub(crate) user_controller: Arc<UserControllerAuthority>,
    package_visibility: Arc<dyn ProcessPackageVisibilitySource>,
    content_uris: Mutex<Option<Arc<dyn ActivityManagerContentUriSource>>>,
    content_provider_dispatch: Arc<EmbeddedContentProviderDispatch>,
    content_provider_authority: ActivityManagerContentProviderAuthority,
    content_provider_process_tokens: Arc<dyn ActivityManagerContentProviderProcessTokenSource>,
    content_provider_app_process_handoff:
        Arc<dyn ActivityManagerContentProviderAppProcessHandoffSource>,
    managed_crash_ingress: ManagedCrashIngressAttachment,
    pub(crate) processes: ProcessListAuthority,
    pub(crate) oom_adjuster: Arc<crate::native_activity_manager_runtime::oom_adjuster::OomAdjusterAuthority>,
    core_settings: Mutex<Option<Arc<self::core_settings_observer::CoreSettingsObserver>>>,
    app_bind_services: OnceLock<Vec<(&'static str, SpIBinder)>>,
    isolated_app_bind_services: OnceLock<Vec<(&'static str, SpIBinder)>>,
    services: ActiveServicesAuthority,
    broadcasts: BroadcastQueueAuthority,
    pending_intents: PendingIntentControllerAuthority,
    attach_policy: Arc<dyn ActivityManagerAttachPolicy>,
    application_storage: Arc<dyn ActivityManagerApplicationStorageSource>,
    permission_controller_binders: ActivityManagerPermissionControllerBindersAttachment,
    backup_records: ActivityManagerBackupRecordAuthority,
}

impl NativeActivityManagerServiceInner {
    /// AMS.getCommonServicesLocked. Both caches are prepared while holding the
    /// AMS owner monitor, once the corresponding kind of app first binds.
    fn common_services(&self, isolated: bool)
        -> Result<Vec<NativeApplicationService>, native_framework::native_handler_runtime::CallbackFailure> {
        const ISOLATED: &[&str] = &["package", "permissionmgr"];
        const REGULAR: &[&str] = &["package", "permissionmgr", "window", "alarm", "display",
            "network_management", "connectivity", "accessibility", "input_method", "input",
            "graphicsstats", "appops", "content", "jobscheduler", "notification", "vibrator",
            "account", "power", "user", "mount", "platform_compat"];
        let (cache, names) = if isolated { (&self.isolated_app_bind_services, ISOLATED) }
            else { (&self.app_bind_services, REGULAR) };
        let services = match cache.get() {
            Some(services) => services,
            None => {
                let mut services = Vec::new();
                for &name in names {
                    if let Some(service) = native_framework::native_framework_service_manager::get_service_original(name)? {
                        services.push((name, service));
                    }
                }
                cache.get_or_init(|| services)
            }
        };
        Ok(services.iter().map(|(name, service)| NativeApplicationService {
            name: (*name).into(), service: Some(service.clone()),
        }).collect())
    }

    pub(crate) fn on_core_settings_change(&self,
        settings: &native_framework::native_bundle_object::BundleReference)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use crate::native_activity_manager_runtime::process::CoreSettingsCallbackError as Failure;
        use native_framework::native_activity_thread_runtime::launch_bundle_transport::{
            resident_bundle_to_holder, BundleTransportError};
        self.processes.update_core_settings(|binder| {
            let payload = resident_bundle_to_holder(settings).map_err(|failure| match failure {
                BundleTransportError::Original(failure) => Failure::Original(failure),
                BundleTransportError::Parcel(status) => Failure::Binder(Status::from(status)),
            })?;
            let wire = native_application_thread_aidl::aidl::android::app::nativeactivitythread::
                NativeLaunchBundle::NativeLaunchBundle { payload };
            let thread: Strong<dyn INativeApplicationThread> = binder.clone().into_interface()
                .map_err(|status| Failure::Binder(Status::from(status)))?;
            thread.r#setCoreSettings(Some(&wire)).map_err(Failure::Binder)
        })
    }
    fn content_uri_source(&self) -> Result<Arc<dyn ActivityManagerContentUriSource>, Status> {
        lock_unpoisoned(&self.content_uris).clone().ok_or_else(|| {
            illegal_state("ActivityManager ContentProvider boundary is not attached")
        })
    }

    fn ensure_usage_stats_access(
        &self,
        transaction: &BinderTransactionContext,
        calling_package: Option<&str>,
        operation: &str,
    ) -> Result<(), Status> {
        let calling_uid = signed_uid(transaction.calling_uid())?;
        let mode = self
            .usage_stats
            .note_get_usage_stats(
                transaction.calling_uid(),
                transaction.calling_pid(),
                calling_package,
            )
            .map_err(illegal_state)?;

        let initially_allowed = match mode {
            MODE_ALLOWED => true,
            MODE_DEFAULT => self
                .permissions
                .check_permission(
                    Some(PACKAGE_USAGE_STATS),
                    transaction.calling_pid(),
                    calling_uid,
                )
                .map_err(illegal_state)?,
            _ => false,
        };
        if initially_allowed {
            return Ok(());
        }

        // AMS calls enforceCallingPermission after hasUsageStatsPermission returns false. This
        // deliberately lets an explicit manifest grant pass even when the noted AppOp is not
        // MODE_ALLOWED, and performs the second check after MODE_DEFAULT denial as AOSP does.
        if self
            .permissions
            .check_permission(
                Some(PACKAGE_USAGE_STATS),
                transaction.calling_pid(),
                calling_uid,
            )
            .map_err(illegal_state)?
        {
            return Ok(());
        }
        Err(security(format!(
            "Permission Denial: {operation} from pid={}, uid={} requires {PACKAGE_USAGE_STATS}",
            transaction.calling_pid(),
            transaction.calling_uid()
        )))
    }

    fn register_observer(
        inner: &Arc<Self>,
        observer: &Strong<dyn IUidObserver>,
        which: i32,
        cutpoint: i32,
        calling_package: Option<&str>,
        uids: Option<Vec<i32>>,
        transaction: &BinderTransactionContext,
    ) -> Result<SpIBinder, Status> {
        inner.ensure_usage_stats_access(transaction, calling_package, "registerUidObserver")?;
        let calling_uid = signed_uid(transaction.calling_uid())?;
        let can_interact_across_users = inner
            .permissions
            .check_permission(Some(INTERACT_ACROSS_USERS_FULL), -1, calling_uid)
            .map_err(illegal_state)?;
        inner.uid_observers.register_binder(
            observer.clone(),
            UidObserverConfig {
                calling_uid,
                calling_package: calling_package.map(str::to_owned),
                which: which as u32,
                cutpoint,
                can_interact_across_users,
                uids,
            },
        ).map_err(|error| illegal_state(error.to_string()))
    }

    fn unregister_observer(&self, observer: &SpIBinder) -> Result<(), Status> {
        self.uid_observers.unregister_binder(observer)
            .map(|_| ())
            .map_err(|error| illegal_state(error.to_string()))
    }

    fn enforce_log_fgs_permission(
        &self,
        transaction: &BinderTransactionContext,
        operation: &str,
    ) -> Result<(), Status> {
        let calling_uid = signed_uid(transaction.calling_uid())?;
        if self
            .permissions
            .check_permission(
                Some(LOG_FOREGROUND_RESOURCE_USE),
                transaction.calling_pid(),
                calling_uid,
            )
            .map_err(illegal_state)?
        {
            return Ok(());
        }
        Err(security(format!(
            "Permission Denial: {operation} from pid={}, uid={} requires {LOG_FOREGROUND_RESOURCE_USE}",
            transaction.calling_pid(),
            transaction.calling_uid()
        )))
    }
}

/// Unpublished ActivityManager Binder service. The system-server host owns final registration.
#[derive(Clone)]
pub struct NativeActivityManagerService {
    inner: Arc<NativeActivityManagerServiceInner>,
}

/// The two Binder handles backed by the same AMS authority. `activity` keeps Android's existing
/// descriptor/transaction prefix, while `components` is installed as its typed Native extension
/// and is also attached directly to system_server's already-created ActivityThread.
#[derive(Clone)]
pub struct NativeActivityManagerBinders {
    /// Existing `android.app.IActivityManager` Binder published as service `activity`.
    pub activity: Strong<dyn IActivityManager>,
    /// Native component Binder installed as `activity`'s extension.
    pub components: Strong<dyn INativeActivityManager>,
    /// Original AMS PermissionController consumed by libbinder, not the PermissionController app.
    pub permission: SpIBinder,
}

/// Typed Rust view of the one C++-published `activity` Binder.
///
/// The C++ object preserves the existing generated prefix as an in-process delegate and owns the
/// API-34 unstructured managed-crash transaction. Returning this wrapper keeps existing Rust
/// callers typed while `as_binder()` always yields the one public Binder handle.
struct ActivityManagerPublicationBinder {
    generated_prefix: Strong<dyn IActivityManager>,
    publication: SpIBinder,
}

impl Interface for ActivityManagerPublicationBinder {
    fn as_binder(&self) -> SpIBinder {
        self.publication.clone()
    }
}

impl IActivityManager for ActivityManagerPublicationBinder {
    fn r#openContentUri(&self, uri: &str) -> binder::Result<Option<ParcelFileDescriptor>> {
        self.generated_prefix.r#openContentUri(uri)
    }

    fn r#registerUidObserver(
        &self,
        observer: &Strong<dyn IUidObserver>,
        which: i32,
        cutpoint: i32,
        calling_package: Option<&str>,
    ) -> binder::Result<()> {
        self.generated_prefix
            .r#registerUidObserver(observer, which, cutpoint, calling_package)
    }

    fn r#unregisterUidObserver(&self, observer: &Strong<dyn IUidObserver>) -> binder::Result<()> {
        self.generated_prefix.r#unregisterUidObserver(observer)
    }

    fn r#registerUidObserverForUids(
        &self,
        observer: &Strong<dyn IUidObserver>,
        which: i32,
        cutpoint: i32,
        calling_package: &str,
        uids: &[i32],
    ) -> binder::Result<SpIBinder> {
        self.generated_prefix.r#registerUidObserverForUids(
            observer,
            which,
            cutpoint,
            calling_package,
            uids,
        )
    }

    fn r#addUidToObserver(
        &self,
        observer_token: &SpIBinder,
        calling_package: &str,
        uid: i32,
    ) -> binder::Result<()> {
        self.generated_prefix
            .r#addUidToObserver(observer_token, calling_package, uid)
    }

    fn r#removeUidFromObserver(
        &self,
        observer_token: &SpIBinder,
        calling_package: &str,
        uid: i32,
    ) -> binder::Result<()> {
        self.generated_prefix
            .r#removeUidFromObserver(observer_token, calling_package, uid)
    }

    fn r#isUidActive(&self, uid: i32, calling_package: &str) -> binder::Result<bool> {
        self.generated_prefix.r#isUidActive(uid, calling_package)
    }

    fn r#getUidProcessState(&self, uid: i32, calling_package: &str) -> binder::Result<i32> {
        self.generated_prefix
            .r#getUidProcessState(uid, calling_package)
    }

    fn r#checkPermission(
        &self,
        permission: Option<&str>,
        pid: i32,
        uid: i32,
    ) -> binder::Result<i32> {
        self.generated_prefix
            .r#checkPermission(permission, pid, uid)
    }

    fn r#logFgsApiBegin(&self, api_type: i32, app_uid: i32, app_pid: i32) -> binder::Result<()> {
        self.generated_prefix
            .r#logFgsApiBegin(api_type, app_uid, app_pid)
    }

    fn r#logFgsApiEnd(&self, api_type: i32, app_uid: i32, app_pid: i32) -> binder::Result<()> {
        self.generated_prefix
            .r#logFgsApiEnd(api_type, app_uid, app_pid)
    }

    fn r#logFgsApiStateChanged(
        &self,
        api_type: i32,
        state: i32,
        app_uid: i32,
        app_pid: i32,
    ) -> binder::Result<()> {
        self.generated_prefix
            .r#logFgsApiStateChanged(api_type, state, app_uid, app_pid)
    }
}

impl NativeActivityManagerService {
    pub(crate) fn start_core_settings(&self,
        context: &native_framework::native_context_impl::NativeApplicationContext,
        settings: crate::native_activity_manager_runtime::NativeActivityManagerSettingsClient,
        service: &Arc<dyn native_framework::native_content_runtime::ContentObserverServiceEndpoint>,
        config: &native_device_config_system_server::SystemServerDeviceConfig,
        (ams_handler, application_main_handler): (
            &native_framework::native_handler_runtime::Handler,
            &native_framework::native_handler_runtime::Handler), target_sdk: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let observer = self::core_settings_observer::CoreSettingsObserver::new(&self.inner,
            context, settings, service, config, (ams_handler, application_main_handler), target_sdk)?;
        // Original assignment occurs only after the complete constructor. Any
        // earlier registration holds that failed constructor's same source.
        let old = lock_unpoisoned(&self.inner.core_settings).replace(observer);
        drop(old);
        Ok(())
    }
    /// Composes the unpublished Binder facade from already restored AOSP owner authorities.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        activity_usage: crate::native_activity_manager_runtime::activity_usage::ActivityUsageReference,
        uid_state: Arc<UidStateAuthority>,
        uid_observers: UidObserverController,
        permissions: Arc<ActivityManagerPermissionAuthority>,
        usage_stats: Arc<dyn ActivityManagerUsageStatsSource>,
        incoming_users: Arc<dyn ActivityManagerIncomingUserSource>,
        user_controller: Arc<UserControllerAuthority>,
        package_visibility: Arc<dyn ProcessPackageVisibilitySource>,
        content_uris: Option<Arc<dyn ActivityManagerContentUriSource>>,
        content_provider_dispatch: Arc<EmbeddedContentProviderDispatch>,
        content_provider_authority: ActivityManagerContentProviderAuthority,
        content_provider_process_tokens: Arc<dyn ActivityManagerContentProviderProcessTokenSource>,
        content_provider_app_process_handoff: Arc<
            dyn ActivityManagerContentProviderAppProcessHandoffSource,
        >,
        app_errors: AppErrorsAuthority,
        processes: ProcessListAuthority,
        oom_adjuster: Arc<crate::native_activity_manager_runtime::oom_adjuster::OomAdjusterAuthority>,
        services: ActiveServicesAuthority,
        broadcasts: BroadcastQueueAuthority,
        pending_intents: PendingIntentControllerAuthority,
        attach_policy: Arc<dyn ActivityManagerAttachPolicy>,
        application_storage: Arc<dyn ActivityManagerApplicationStorageSource>,
        backup_records: ActivityManagerBackupRecordAuthority,
        cleartext_network_ingress: self::owner::CleartextNetworkIngress,
        memory_trim_query: Arc<dyn Fn() -> i32 + Send + Sync>,
    ) -> Self {
        Self {
            inner: Arc::new(NativeActivityManagerServiceInner {
                activity_usage,
                cleartext_network_ingress,
                memory_trim_query,
                strict_mode_reporting: strict_mode_reporting::StrictModeReporting::new(processes.clone()),
                strict_mode_callbacks: Arc::new(strict_mode_callbacks::StrictModeCallbacks::default()),
                uid_state,
                uid_observers,
                permissions,
                usage_stats,
                incoming_users,
                user_controller,
                package_visibility,
                content_uris: Mutex::new(content_uris),
                content_provider_dispatch,
                content_provider_authority,
                content_provider_process_tokens,
                content_provider_app_process_handoff,
                // Transaction 13 is bound to this exact AMS ProcessList/AppErrors pair. Its
                // external Package/logging/D04 prelude remains an explicit one-shot gate.
                managed_crash_ingress: ManagedCrashIngressAttachment::new(
                    processes.clone(),
                    app_errors,
                ),
                processes, oom_adjuster,
                core_settings: Mutex::new(None),
                app_bind_services: OnceLock::new(),
                isolated_app_bind_services: OnceLock::new(),
                services,
                broadcasts,
                pending_intents,
                attach_policy,
                application_storage,
                permission_controller_binders:
                    ActivityManagerPermissionControllerBindersAttachment::new(),
                backup_records,
            }),
        }
    }

    /// ActivityManagerInternal reads the original AMS-owned PID-indexed callback table.
    pub fn registered_strict_mode_callback(&self, pid: i32)
        -> Option<Strong<dyn INativeUnsafeIntentStrictModeCallback>> {
        self.inner.strict_mode_callbacks.get(pid)
    }

    /// ActivityManagerInternal unregisters by PID, without a callback-generation check.
    pub fn unregister_strict_mode_callback(&self, pid: i32) {
        self.inner.strict_mode_callbacks.unregister(pid);
    }

    /// Attaches D05's ContentProvider/URI authority once that later owner is published.
    pub fn attach_content_uri_source(
        &self,
        source: Arc<dyn ActivityManagerContentUriSource>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.content_uris);
        if slot.is_some() {
            return Err("ActivityManager ContentProvider boundary is already attached".into());
        }
        *slot = Some(source);
        Ok(())
    }

    /// Attaches the complete original-owner prelude for canonical transaction 13 exactly once.
    /// ProcessList lookup/revalidation and AppErrors are fixed at construction and cannot be
    /// replaced through this seam.
    pub(crate) fn attach_managed_crash_prelude(
        &self,
        prelude: Arc<dyn ManagedCrashPreludeEffects>,
    ) -> Result<(), String> {
        self.inner.managed_crash_ingress.attach_prelude(prelude)
    }

    /// Attaches the one narrow Integration source for Native PermissionController's fixed
    /// five-owner bindApplication capability. This does not publish or look up any service; a
    /// PermissionController launch fails closed until the real source has been attached.
    pub(crate) fn attach_permission_controller_binders_source(
        &self,
        source: Arc<dyn ActivityManagerPermissionControllerBindersSource>,
    ) -> Result<(), String> {
        self.inner.permission_controller_binders.attach(source)
    }

    /// Creates the one Binder published as AOSP service `activity` and its attached Native path.
    pub(crate) fn into_binders(self) -> binder::Result<NativeActivityManagerBinders> {
        let permission = permission_controller::new_binder(self.clone());
        let managed_crash_ingress = self.inner.managed_crash_ingress.clone();
        let memory_trim_query = Arc::clone(&self.inner.memory_trim_query);
        let incoming_user_controller = Arc::clone(&self.inner.user_controller);
        let inner = Arc::clone(&self.inner);
        let local_inner = Arc::clone(&inner);
        let generated_prefix = BnActivityManager::new_binder(self, BinderFeatures::default());
        let extension = native_framework::native_activity_manager_framework_client::create_component_binder(
            Arc::new(NativeActivityManagerComponentService { inner }));
        let generated_prefix_binder = generated_prefix.as_binder();
        let extension_binder = extension.as_binder();
        let context = Box::into_raw(Box::new(ManagedCrashBridgeContext::new(
            managed_crash_ingress,
            memory_trim_query,
            incoming_user_controller,
            local_inner.processes.clone(),
            Arc::clone(&local_inner.permissions),
            Arc::clone(&local_inner.oom_adjuster),
        )));
        // SAFETY: the bridge promotes both borrowed Binder handles, retains `context` for the
        // lifetime of its one C++ BBinder, and returns one owned AIBinder strong reference.
        let publication = unsafe {
            native_activity_manager_managed_crash_binder_create(
                context.cast(),
                generated_prefix_binder.as_raw(),
                extension_binder.as_raw(),
            )
        };
        if publication.is_null() {
            // SAFETY: a null result means C++ did not accept ownership of the context.
            unsafe { drop(Box::from_raw(context)) };
            return Err(StatusCode::NO_MEMORY.into());
        }
        // SAFETY: the bridge returned exactly one owned AIBinder strong reference.
        let publication = unsafe { new_spibinder(publication) }
            .ok_or_else(|| Status::from(StatusCode::UNKNOWN_ERROR))?;
        if !cleartext_network::attach(&publication, local_inner) {
            return Err(StatusCode::INVALID_OPERATION.into());
        }
        let activity: Strong<dyn IActivityManager> =
            Strong::new(Box::new(ActivityManagerPublicationBinder {
                generated_prefix,
                publication,
            }));
        Ok(NativeActivityManagerBinders {
            activity,
            components: extension,
            permission,
        })
    }
}

impl Interface for NativeActivityManagerService {}

struct NativeActivityManagerComponentService {
    inner: Arc<NativeActivityManagerServiceInner>,
}

impl Interface for NativeActivityManagerComponentService {}

impl NativeActivityManagerComponentService {
    fn core_settings_for_bind(&self) -> Result<native_application_thread_aidl::aidl::android::app::nativeactivitythread::
        NativeLaunchBundle::NativeLaunchBundle, native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_activity_thread_runtime::launch_bundle_transport::{
            resident_bundle_to_holder, BundleTransportError};
        let observer = lock_unpoisoned(&self.inner.core_settings).clone()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let settings = observer.snapshot()?;
        let payload = resident_bundle_to_holder(&settings).map_err(|failure| match failure {
            BundleTransportError::Original(failure) => failure,
            BundleTransportError::Parcel(status) => native_framework::native_binder_death::failure::status_to_callback_failure(status.into()),
        })?;
        Ok(native_application_thread_aidl::aidl::android::app::nativeactivitythread::
            NativeLaunchBundle::NativeLaunchBundle { payload })
    }
}

struct NativePendingIntentRecordService {
    authority: PendingIntentControllerAuthority,
    record_id: u64,
}

pub(super) fn create_pending_intent(authority: &PendingIntentControllerAuthority,
    pid: i32, uid: u32, request: PendingIntentRequest) -> binder::Result<Option<SpIBinder>> {
    let retained = authority.clone();
    authority.get_intent_sender(pid, uid, request, move |record_id| {
        Ok(BnNativePendingIntent::new_binder(NativePendingIntentRecordService {
            authority: retained, record_id,
        }, BinderFeatures::default()).as_binder())
    }).map_err(pending_intent_status)
}

impl Interface for NativePendingIntentRecordService {}

impl Drop for NativePendingIntentRecordService {
    fn drop(&mut self) {
        self.authority.complete_finalize(self.record_id);
    }
}

impl INativePendingIntent for NativePendingIntentRecordService {
    fn r#send(
        &self,
        caller: Option<&Strong<dyn INativeApplicationThread>>,
        request: &WirePendingIntentSendRequest,
        finished_receiver: Option<&SpIBinder>,
    ) -> binder::Result<i32> {
        let transaction = BinderTransactionContext::capture();
        // Preserve the exact caller ApplicationThread Binder supplied on the PendingIntent
        // transaction. Do not infer it from Binder PID/UID: ProcessList later resolves this raw
        // identity under its own lock at the API-34 resultToApp boundary.
        let caller_application_thread = caller.map(|caller| caller.as_binder());
        let request = pending_intent_send_request_from_wire(
            request,
            caller_application_thread.as_ref(),
            finished_receiver,
        )?;
        self.authority
            .send(
                self.record_id,
                transaction.calling_pid(),
                transaction.calling_uid(),
                request,
            )
            .map_err(pending_intent_status)
    }

    fn r#cancel(&self) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let calling_uid = transaction.calling_uid();
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .cancel(self.record_id, calling_uid)
            .map_err(pending_intent_status)
    }

    fn r#registerCancelListener(&self, listener: &SpIBinder) -> binder::Result<bool> {
        self.authority
            .register_cancel_listener(self.record_id, listener.clone())
            .map_err(pending_intent_status)
    }

    fn r#unregisterCancelListener(&self, listener: &SpIBinder) -> binder::Result<()> {
        self.authority
            .unregister_cancel_listener(self.record_id, listener);
        Ok(())
    }

    fn r#getInfo(&self) -> binder::Result<WirePendingIntentInfo> {
        let transaction = BinderTransactionContext::capture();
        let calling_uid = transaction.calling_uid();
        let _identity = BinderCallingIdentity::clear();
        self.authority
            .get_info(self.record_id, calling_uid)
            .and_then(pending_intent_info_to_wire)
            .map_err(pending_intent_status)
    }

    fn r#getFlags(&self) -> binder::Result<i32> {
        self.authority
            .get_flags(self.record_id)
            .map(|flags| flags as i32)
            .map_err(pending_intent_status)
    }
}

impl INativeActivityManager for NativeActivityManagerComponentService {
    fn r#getMimeTypeFilterAsync(&self, uri: &Arc<native_framework::native_uri::Uri>, user_id: i32,
        callback: &SpIBinder) -> binder::Result<()> {
        use native_framework::native_binder_death::failure::callback_failure_to_status;
        use native_framework::native_bundle_object::BundleReference;
        let transaction = BinderTransactionContext::capture();
        let pid = transaction.calling_pid();
        let uid = signed_uid(transaction.calling_uid())?;
        let callback = native_framework::native_remote_callback::from_binder(callback.clone())?;
        if is_isolated_uid(uid as u32) {
            return callback.send_result(Some(BundleReference::empty()));
        }
        let result = (|| {
            use native_framework::native_content_runtime::ContentError;
            let permissions = &self.inner.permissions;
            let across_users = permissions.check_permission(Some("android.permission.INTERACT_ACROSS_USERS"), pid, uid)
                .map_err(ContentError::PermissionDenied)?
                || permissions.check_permission(Some(INTERACT_ACROSS_USERS_FULL), pid, uid)
                    .map_err(ContentError::PermissionDenied)?;
            let get_any_type = permissions.check_permission(Some("android.permission.GET_ANY_PROVIDER_TYPE"), pid, uid)
                .map_err(ContentError::PermissionDenied)?;
            let caller = ProviderCallingIdentity { pid, uid: transaction.calling_uid() };
            let _identity = BinderCallingIdentity::clear();
            self.inner.content_provider_authority.mime_type_filter(uri, user_id, caller, across_users, get_any_type)
        })();
        match result {
            Ok(Some(mime)) => {
                let result = BundleReference::new();
                result.put_string(Some("result"), Some(&mime)).map_err(callback_failure_to_status)?;
                callback.send_result(Some(result))
            }
            Ok(None) => callback.send_result(Some(BundleReference::empty())),
            Err(error) => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    "ActivityManager", &format!("Failed to get provider type: {error}"));
                callback.send_result(Some(BundleReference::empty()))
            }
        }
    }

    fn r#checkUriPermission(&self, uri: Option<&Arc<native_framework::native_uri::Uri>>, pid: i32, uid: i32,
        mode: i32, user: i32, _caller_token: Option<&SpIBinder>) -> binder::Result<i32> {
        let transaction = BinderTransactionContext::capture();
        if is_isolated_uid(transaction.calling_uid()) {
            return Err(security("Isolated process not allowed to call checkUriPermission"));
        }
        if pid == std::process::id() as i32 { return Ok(0); }
        if uid != 0 && self.inner.package_visibility.filter_app_access_uid(
            uid, transaction.calling_uid() as i32)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)? {
            return Ok(-1);
        }
        let uri = uri.ok_or_else(||
            native_framework::native_binder_death::failure::callback_failure_to_status(
                native_framework::native_throwable_sdk::null_pointer_failure()))?;
        // The current provider-issued URI is content:// and retains its
        // lossless spelling. No lossy replacement or shadow grant state.
        let spelling = String::from_utf16(&uri.spelling()).map_err(|error|
            native_framework::native_binder_death::failure::callback_failure_to_status(
                native_framework::native_handler_runtime::CallbackFailure::new(error)))?;
        let uri = native_framework::native_content_runtime::ContentUri::parse(spelling)
            .map_err(|error| native_framework::native_binder_death::failure::callback_failure_to_status(
                native_framework::native_handler_runtime::CallbackFailure::new(error)))?;
        let grants = crate::native_uri_grants_internal_client::UriGrantsManagerInternal::get()
            .ok_or_else(|| native_framework::native_binder_death::failure::callback_failure_to_status(
                native_framework::native_throwable_sdk::null_pointer_failure()))?;
        grants.check_uri_permission(&uri, user, uid as u32, mode as u32)
            .map(|granted| if granted { 0 } else { -1 })
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)
    }

    fn r#getPackageProcessState(&self, package: &str, calling_package: Option<&str>)
        -> binder::Result<i32> {
        let transaction = BinderTransactionContext::capture();
        self.inner.ensure_usage_stats_access(&transaction, calling_package, "getPackageProcessState")?;
        Ok(self.inner.processes.package_process_state(package))
    }
    fn r#handleApplicationStrictModeViolation(&self, app: Option<&SpIBinder>, penalty_mask: i32,
        info: &native_strictmode_callback_aidl::aidl::android::app::nativestrictmode::NativeViolationReport::NativeViolationReport)
        -> binder::Result<()> {
        let caller = BinderTransactionContext::capture();
        self.inner.strict_mode_reporting.report(app, penalty_mask, info, (caller.calling_uid() / 100000) as i32)
    }
    fn r#registerStrictModeCallback(&self,
        callback: &Strong<dyn INativeUnsafeIntentStrictModeCallback>) -> binder::Result<()> {
        let caller = BinderTransactionContext::capture();
        self.inner.strict_mode_callbacks.register(caller.calling_pid(), callback)
    }
    fn r#getCurrentUserId(&self) -> binder::Result<i32> {
        let caller = BinderTransactionContext::capture();
        self.inner.incoming_users.current_user_id_checked(caller.calling_pid(), caller.calling_uid())
    }
    fn r#registerUserSwitchObserver(&self, observer: Option<&SpIBinder>, name: Option<&str>) -> binder::Result<()> {
        self.inner.user_controller.register_user_switch_observer(observer.cloned(), name)
    }
    fn r#unregisterUserSwitchObserver(&self, observer: Option<&SpIBinder>) -> binder::Result<()> {
        self.inner.user_controller.unregister_user_switch_observer(observer)
    }
    fn r#takeContentProviderAppProcessHandoff(
        &self,
        start_seq: i64,
    ) -> binder::Result<WireContentProviderAppProcessHandoff> {
        let transaction = BinderTransactionContext::capture();
        let pid = transaction.calling_pid();
        let uid = transaction.calling_uid();
        let start_seq = u64::try_from(start_seq)
            .ok()
            .filter(|start_seq| *start_seq != 0)
            .ok_or_else(|| {
                illegal_argument("ContentProvider handoff requires positive startSeq")
            })?;
        let _identity = BinderCallingIdentity::clear();
        let receipt = self
            .inner
            .content_provider_app_process_handoff
            .issue_content_provider_app_process_handoff(pid, uid, start_seq)
            .map_err(content_provider_app_process_handoff_status)?;
        let (process_generation, lifecycle, publication) = receipt.into_binders();
        let process_generation = i64::try_from(process_generation).map_err(|_| {
            illegal_state("ContentProvider handoff process generation exceeds signed Binder long")
        })?;
        Ok(WireContentProviderAppProcessHandoff {
            r#processGeneration: process_generation,
            r#lifecycle: Some(lifecycle),
            r#publication: Some(publication),
        })
    }

    fn r#attachApplication(
        &self,
        application_thread: &Strong<dyn INativeApplicationThread>,
        start_seq: i64,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        // AMS.attachApplication holds synchronized(this) through attachApplicationLocked,
        // including bindApplication, makeActive and the immediate finish-attach callbacks.
        // Keep that owner interval while taking only short state borrows below: otherwise
        // ActiveServices can observe the retained attaching thread and enqueue CREATE_SERVICE
        // before this method has enqueued BIND_APPLICATION on the same ApplicationThread.
        let state = self.inner.processes.shared_state();
        let _owner = state.lock_owner();
        let pid = transaction.calling_pid();
        let uid = transaction.calling_uid();
        let Ok(start_seq) = u64::try_from(start_seq) else {
            self.inner
                .processes
                .kill_and_note_process_died(pid, uid, "negative process startSeq").map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
            am_warn!("Dropping Native process attach with negative startSeq from pid={pid} uid={uid}");
            return Ok(());
        };
        let _identity = BinderCallingIdentity::clear();
        let wait_for_finish = self
            .inner
            .attach_policy
            .wait_for_finish_attach_application();
        let attach = match self.inner.processes.attach_application(
            pid,
            uid,
            start_seq,
            application_thread.as_binder(),
            wait_for_finish,
        ) {
            Ok(attach) => attach,
            Err(crate::native_activity_manager_runtime::process::AttachError::UserKeyState(error)
                | crate::native_activity_manager_runtime::process::AttachError::ProcessStartValidation(error)
                | crate::native_activity_manager_runtime::process::AttachError::ReplacementCleanup(error)) => {
                return Err(native_framework::native_binder_death::failure::callback_failure_to_status(error));
            }
            Err(error) => {
                am_warn!("Dropping rejected Native process attach: {error}");
                return Ok(());
            }
        };
        let process = &attach.process;
        let restricted_backup_mode = match self
            .inner
            .backup_records
            .restricted_backup_mode_for_attach(process)
        {
            Ok(restricted) => restricted,
            Err(message) => {
                am_error!(
                    "BackupRecord attach projection failed for pid={pid} uid={uid} startSeq={start_seq}: {message}"
                );
                self.inner.processes.kill_and_note_process_died(
                    pid,
                    uid,
                    "stale BackupRecord facts during bindApplication",
                ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
                return Ok(());
            }
        };
        let application_thread_binder = application_thread.as_binder();
        let publication_process_token = match self
            .inner
            .content_provider_process_tokens
            .token_for_attached_process(process, &application_thread_binder)
        {
            Ok(token) => token,
            Err(message) => {
                am_error!(
                    "ContentProvider publication token unavailable for pid={pid} uid={uid} startSeq={start_seq}: {message}"
                );
                self.inner.processes.kill_and_note_process_died(
                    pid,
                    uid,
                    "ContentProvider publication identity unavailable during attach",
                ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
                return Ok(());
            }
        };
        if let Err(error) = self
            .inner
            .content_provider_authority
            .register_publication_process(
                &application_thread_binder,
                Arc::clone(&publication_process_token),
                process.start_seq,
                process.pid,
                process.key.uid,
            )
        {
            am_error!(
                "ContentProvider publication registration failed for pid={pid} uid={uid} startSeq={start_seq}: {error}"
            );
            self.inner.processes.kill_and_note_process_died(
                pid,
                uid,
                "ContentProvider publication registration failed during attach",
            ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
            return Ok(());
        }
        let mut provider_bind_batch = match self
            .inner
            .content_provider_authority
            .providers_for_process_bind(&publication_process_token)
        {
            Ok(batch) => batch,
            Err(error) => {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "ActivityManager", &format!(
                    "ContentProvider bind facts unavailable for pid={pid} uid={uid} startSeq={start_seq}: {error}"
                ));
                self.inner.processes.kill_and_note_process_died(
                    pid,
                    uid,
                    "ContentProvider facts unavailable during bindApplication",
                ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
                return Ok(());
            }
        };
        if restricted_backup_mode {
            // API 34 binds the base Application but omits bind-time providers for a newly
            // launched full-backup/full-restore process. Keep the generation carrier while
            // suppressing only the provider rows.
            provider_bind_batch.providers.clear();
        }
        let (Ok(process_uid), Ok(user_id)) = (
            i32::try_from(process.key.uid),
            i32::try_from(process.user_id),
        ) else {
            self.inner.processes.kill_and_note_process_died(
                pid,
                uid,
                "process identity exceeds Android int",
            ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
            return Ok(());
        };
        let (Some(selected_isa), Some(disabled_compat_changes)) =
            (process.selected_isa.clone(), process.disabled_compat_changes.clone()) else {
            self.inner.processes.kill_and_note_process_died(
                pid, uid, "attached ProcessRecord has unresolved launch facts").map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
            return Ok(());
        };
        let storage_request = ActivityManagerApplicationStorageRequest {
            pid: process.pid,
            start_seq: process.start_seq,
            process_name: process.key.process_name.clone(),
            package_name: process.package_name.clone(),
            process_uid: process.key.uid,
            package_uid: process.package_uid,
            expected_package_generation: process.launch_package_generation,
            user_id: process.user_id,
            selected_isa,
            isolated: process.isolated,
            sdk_sandbox: process.sdk_sandbox,
        };
        let storage_projection = match self
            .inner
            .application_storage
            .snapshot_for_bind(&storage_request)
        {
            Ok(projection) => projection,
            Err(message) => {
                am_error!(
                    "Package/Storage bind projection failed for pid={pid} uid={uid} startSeq={start_seq}: {message}"
                );
                self.inner.processes.kill_and_note_process_died(
                    pid,
                    uid,
                    "Package/Storage unavailable during bindApplication",
                ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
                return Ok(());
            }
        };
        if let Err(message) =
            validate_application_storage_projection(&storage_request, &storage_projection)
        {
            am_error!(
                "Rejecting invalid bind storage projection for pid={pid} uid={uid} startSeq={start_seq}: {message}"
            );
            self.inner.processes.kill_and_note_process_died(
                pid,
                uid,
                "invalid Package/Storage facts during bindApplication",
            ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
            return Ok(());
        }
        let storage_data = match application_storage_to_wire(&storage_projection) {
            Ok(data) => data,
            Err(message) => {
                am_error!(
                    "Bind storage projection exceeds wire limits for pid={pid} uid={uid}: {message}"
                );
                self.inner.processes.kill_and_note_process_died(
                    pid,
                    uid,
                    "Package/Storage facts exceed bindApplication wire",
                ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
                return Ok(());
            }
        };
        let (Ok(bound_package_generation), Ok(bound_package_uid)) = (
            i64::try_from(storage_projection.package_generation),
            i32::try_from(storage_projection.package_uid),
        ) else {
            self.inner.processes.kill_and_note_process_died(
                pid,
                uid,
                "Package LoadedApk facts exceed bindApplication wire",
            ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
            return Ok(());
        };
        let base_configuration_split_indices = match storage_projection
            .package_base_configuration_split_indices.as_ref()
            .map(|indices| indices.iter().map(|index| i32::try_from(*index)
                .map_err(|_| "base configuration split index exceeds int"))
                .collect::<Result<Vec<_>, _>>()).transpose() {
            Ok(indices) => indices.unwrap_or_default(),
            Err(message) => {
                am_error!("Rejecting bind resource projection for pid={pid}: {message}");
                self.inner.processes.kill_and_note_process_died(
                    pid, uid, "invalid Package Resources facts during bindApplication").map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
                return Ok(());
            }
        };
        match self.inner.processes.prepare_bind_application_compatibility(process,
            &application_thread_binder,
            native_framework::native_default_compatibility_info_client::ApplicationScreenInfo {
                target_sdk_version: process.target_sdk_version,
                flags: storage_projection.package_application_info_flags.public,
                requires_smallest_width_dp: storage_projection.package_requires_smallest_width_dp,
                compatible_width_limit_dp: storage_projection.package_compatible_width_limit_dp,
                largest_width_limit_dp: storage_projection.package_largest_width_limit_dp,
            }) {
            Some(Ok(_compatibility)) => (),
            Some(Err(failure)) => {
                self.inner.processes.report_bind_initialization_failure(pid, uid, start_seq,
                    &application_thread_binder, failure)
                    .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
                return Ok(());
            }
            // The already-validated generation died/replaced before the original bind read.
            None => return Ok(()),
        }
        // AMS.java4686. AppInfo UID (not an isolated process UID) controls the original
        // local-service read; Settings' actual system UID yields the original null value.
        let content_capture_options = self.inner.activity_usage.content_capture_options_for_bind(
            storage_projection.package_uid, user_id, &process.package_name)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
        // AMS.java4695-4699: this is the actual nullable LocalServices lookup,
        // not a fixed null selected from the package or the diagnostic profile.
        let serialized_system_font_map = crate::native_graphics_fonts_service::font_map_for_bind()
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
        let mut bind_data = NativeBindApplicationData {
            serializedSystemFontMap: serialized_system_font_map,
            contentCaptureOptions: content_capture_options.map(|options| {
                use native_application_thread_aidl::aidl::android::app::nativeactivitythread::
                    NativeContentCaptureOptionsData::NativeContentCaptureOptionsData;
                use native_application_thread_aidl::aidl::android::app::nativeactivitythread::
                    NativeContentCaptureComponentData::NativeContentCaptureComponentData;
                let value = options.binding_value();
                let whitelist = value.whitelisted_components.as_deref().unwrap_or(&[]);
                NativeContentCaptureOptionsData {
                    lite: value.lite, loggingLevel: value.logging_level,
                    maxBufferSize: value.max_buffer_size,
                    idleFlushingFrequencyMs: value.idle_flushing_frequency_ms,
                    textChangeFlushingFrequencyMs: value.text_change_flushing_frequency_ms,
                    logHistorySize: value.log_history_size,
                    disableFlushForViewTreeAppearing: value.disable_flush_for_view_tree_appearing,
                    whitelistedComponentsPresent: value.whitelisted_components.is_some(),
                    whitelistedComponents: whitelist.iter().map(|component|
                        NativeContentCaptureComponentData {
                            packageName: component.package_utf16().to_vec(),
                            className: component.class_utf16().to_vec(),
                        }).collect(),
                }
            }),
            applicationInfoFlags: storage_projection.package_application_info_flags.public as i32,
            applicationOnBackInvokedCallbackEnabled: storage_projection.package_on_back_invoked_callback_enabled,
            applicationProfileable: storage_projection.package_profileable,
            // Private wire storage only, not a data source: both are overwritten at the
            // original final argument-copy point below before any Binder invocation.
            configuration: Default::default(),
            compatibilityInfo: Default::default(),
            coreSettings: None,
            commonServices: Vec::new(),
            networkSecurity: network_security_to_wire(&storage_projection.package_network_security),
            applicationClasses: application_classes_to_wire(&storage_projection.package_application_classes),
            processName: process.key.process_name.clone(),
            packageName: process.package_name.clone(),
            uid: process_uid,
            userId: user_id,
            targetSdkVersion: process.target_sdk_version,
            disabledCompatChanges: disabled_compat_changes,
            persistent: process.persistent,
            isolated: process.isolated,
            sdkSandbox: process.sdk_sandbox,
            restrictedBackupMode: restricted_backup_mode,
            storageData: storage_data,
            providerBatchPresenceVersion: 0,
            providerBatch: WireContentProviderBindBatch {
                processGeneration: 0,
                packageGeneration: 0,
                providers: Vec::new(),
            },
            boundPackageGeneration: bound_package_generation,
            boundPackageUid: bound_package_uid,
            boundPackageSharedUid: storage_projection.package_shared_uid,
            boundPackageBaseCodePath: storage_projection.package_base_code_path.clone(),
            boundPackageResourcesPresenceVersion: 2,
            boundPackageBaseResourcePath: storage_projection.package_base_resource_path.clone(),
            boundPackageSplitResourcePaths: storage_projection.package_split_resource_paths.clone(),
            boundPackageSharedLibraryResourcePaths: storage_projection.package_shared_library_resource_paths.clone(),
            boundPackageOverlayPaths: storage_projection.package_overlay_paths.clone(),
            boundPackageOverlayPathsPresent: storage_projection.package_overlay_paths_present,
            boundPackageApplicationInfoCreateTimestamp:
                storage_projection.package_application_info_create_timestamp,
            boundPackageHasBaseConfigurationSplits: storage_projection.package_base_configuration_split_indices.is_some(),
            boundPackageBaseConfigurationSplitIndices: base_configuration_split_indices,
            boundPackageSplitNames: storage_projection
                .package_split_code_paths
                .keys()
                .cloned()
                .collect(),
            boundPackageSplitCodePaths: storage_projection
                .package_split_code_paths
                .values()
                .cloned()
                .collect(),
            boundPackageNativeRuntimePath: storage_projection.package_native_runtime_path.clone(),
            boundPackageSelectedIsa: storage_projection.package_selected_isa.clone(),
            boundPackageNativeImagePath: storage_projection.package_native_image_path.clone(),
            boundPackageNativeLibraries: storage_projection.package_native_libraries.to_wire(),
            boundPackageNativeImageId: storage_projection.package_native_image_id.to_vec(),
            // This local carrier is not delivered until the final full Package/Storage
            // revalidation below succeeds. Keep the two raw ApplicationInfo flags adjacent and
            // versioned as one complete Package receipt, matching the AOSP bindApplication
            // ApplicationInfo handoff rather than deriving a process-local substitute.
            boundPackageApplicationFlagsPresenceVersion: BOUND_PACKAGE_APPLICATION_FLAGS_PRESENT_V2,
            boundPackageIsSystemApp: storage_projection.package_system_app,
            boundPackageIsDebuggable: storage_projection.package_debuggable,
            // Every non-PermissionController launch carries the explicit v0/all-empty suffix.
            // The exact v1 carrier is filled only at the final currentness boundary below.
            permissionControllerBinders: empty_permission_controller_binders(),
            // This D01-D03 host currently starts the API-34 default Instrumentation and has no
            // active profiler. Non-default instrumentation and profiler control require their
            // own generation-bound owner carriers and must not be inferred by ActivityThread.
            crashRuntimePresenceVersion: 1,
            instrumentationMode: 0,
            profilerMode: 0,
        };
        if let Err(error) = attach_provider_bind_batch_to_aidl(
            &mut bind_data,
            process.start_seq,
            &ContentProviderBindBatchCarrier {
                process_generation: provider_bind_batch.process_generation,
                package_generation: provider_bind_batch.package_generation,
                providers: provider_bind_batch.providers,
            },
            &NativeContentProviderInfoWireCodec::new(),
        ) {
            am_error!(
                "ContentProvider bind carrier rejected for pid={pid} uid={uid} startSeq={start_seq}: {error}"
            );
            self.inner.processes.kill_and_note_process_died(
                pid,
                uid,
                "invalid ContentProvider facts during bindApplication",
            ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
            return Ok(());
        }
        // PlatformCompat resets system_server's per-UID report de-duplication immediately before
        // bindApplication. Failure means the process cannot observe its authoritative change set.
        if let Err(message) = self.inner.processes.reset_compat_reporting(process.key.uid) {
            am_error!(
                "PlatformCompat reset failed before bindApplication for pid={pid} uid={uid}: {message}"
            );
            self.inner.processes.kill_and_note_process_died(
                pid,
                uid,
                "PlatformCompat unavailable during bindApplication",
            ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
            return Ok(());
        }
        match self
            .inner
            .application_storage
            .is_current(&storage_projection)
        {
            Ok(true) => {}
            Ok(false) => {
                am_warn!(
                    "Package/Storage full bind receipt became stale for pid={pid} uid={uid} startSeq={start_seq}"
                );
                self.inner.processes.kill_and_note_process_died(
                    pid,
                    uid,
                    "stale Package/Storage bind receipt before bindApplication",
                ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
                return Ok(());
            }
            Err(message) => {
                am_error!(
                    "Package/Storage full bind receipt check failed for pid={pid} uid={uid}: {message}"
                );
                self.inner.processes.kill_and_note_process_died(
                    pid,
                    uid,
                    "Package/Storage bind receipt unavailable before bindApplication",
                ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
                return Ok(());
            }
        }
        match self
            .inner
            .backup_records
            .restricted_backup_mode_for_attach(process)
        {
            Ok(current) if current == restricted_backup_mode => {}
            Ok(_) | Err(_) => {
                self.inner.processes.kill_and_note_process_died(
                    pid,
                    uid,
                    "stale BackupRecord generation before bindApplication",
                ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
                return Ok(());
            }
        }
        // This is deliberately after the final Package + Storage receipt and immediately before
        // the one-way application transaction. The helper leaves every non-PermissionController
        // bind at v0/all-empty and fails closed on any missing, stale, dead, misdirected or
        // descriptor-mismatched owner endpoint.
        if let Err(message) = attach_permission_controller_binders_for_bind(
            &self.inner.permission_controller_binders,
            &mut bind_data,
            &storage_request,
            &storage_projection,
            process.persistent,
            restricted_backup_mode,
        ) {
            am_error!(
                "PermissionController Binder injection failed for pid={pid} uid={uid} startSeq={start_seq}: {message}"
            );
            self.inner.processes.kill_and_note_process_died(
                pid,
                uid,
                "invalid PermissionController Binder facts during bindApplication",
            ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
            return Ok(());
        }
        let Some(configuration) = self.inner.processes.bind_application_configuration(process,
            &application_thread_binder) else { return Ok(()); };
        bind_data.configuration = native_framework::native_activity_thread_runtime::configuration_transport::
            configuration_to_aidl(&configuration.configuration)
            .map_err(|message| native_framework::native_binder_death::failure::callback_failure_to_status(
                native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other, message))))?;
        bind_data.compatibilityInfo = native_framework::native_activity_thread_runtime::configuration_transport::
            compatibility_to_aidl(&configuration.compatibility);
        bind_data.coreSettings = Some(self.core_settings_for_bind()
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?);
        bind_data.commonServices = self.inner.common_services(process.isolated)
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
        if let Err(status) = application_thread.r#bindApplication(&bind_data) {
            self.inner.processes.report_bind_initialization_failure(
                pid, uid, start_seq, &application_thread_binder,
                native_framework::native_binder_death::failure::status_to_callback_failure(status),
            ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
            return Ok(());
        }
        if let Err(error) = self.inner.processes.complete_bind_application(
            pid,
            uid,
            start_seq,
            &application_thread_binder,
        ) {
            if let crate::native_activity_manager_runtime::process::AttachError::ProcessStats(cause)
                | crate::native_activity_manager_runtime::process::AttachError::WindowProcess(cause) = error {
                self.inner.processes.report_bind_initialization_failure(
                    pid, uid, start_seq, &application_thread_binder, cause,
                ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
                return Ok(());
            }
            // Binder death/replacement can win after the oneway bind transaction was queued.  The
            // matching death path already owns cleanup; never kill a possibly reused PID here.
            am_warn!(
                "Native bindApplication completed for a stale process generation pid={pid} uid={uid} startSeq={start_seq}: {error}"
            );
            return Ok(());
        }
        if !wait_for_finish {
            if let Err(error) = self
                .inner
                .processes
                .finish_attach_application(pid, uid, start_seq)
            {
                if let crate::native_activity_manager_runtime::process::AttachError::FinishAttachFailure(cause) = &error {
                    // Unlike the later finishAttachApplication transaction, this call is still
                    // inside attachApplicationLocked's bind try/catch(Exception). The owner
                    // preserves Error/ThreadDeath escape and reports caught exceptions before
                    // cleaning up this same ProcessRecord generation.
                    self.inner.processes.report_bind_initialization_failure(
                        pid, uid, start_seq, &application_thread_binder, cause.clone(),
                    ).map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
                    return Ok(());
                }
                if let crate::native_activity_manager_runtime::process::AttachError::RuntimeException(status) = &error {
                    // Copy the original Binder status and retained LocalException;
                    // the caller's identity guard still unwinds on this return.
                    return unsafe { native_framework::native_context_abi::StatusRef::borrow(status).copy_result() };
                }
                am_warn!("Native finish-attach rejected after bindApplication: {error}");
            }
        }
        Ok(())
    }

    fn r#finishAttachApplication(&self, start_seq: i64) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        if !self
            .inner
            .attach_policy
            .wait_for_finish_attach_application()
        {
            am_info!(
                "Ignoring finishAttachApplication with disabled gate from uid={} pid={}",
                transaction.calling_uid(),
                transaction.calling_pid()
            );
            return Ok(());
        }
        if transaction.calling_uid() == 1_000
            && u32::try_from(transaction.calling_pid()).ok() == Some(std::process::id())
        {
            return Ok(());
        }
        let pid = transaction.calling_pid();
        let uid = transaction.calling_uid();
        let Ok(start_seq) = u64::try_from(start_seq) else {
            self.inner
                .processes
                .kill_and_note_process_died(pid, uid, "negative finish-attach startSeq").map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?;
            return Ok(());
        };
        let _identity = BinderCallingIdentity::clear();
        if let Err(error) = self
            .inner
            .processes
            .finish_attach_application(pid, uid, start_seq)
        {
            if let crate::native_activity_manager_runtime::process::AttachError::FinishAttachFailure(cause) = &error {
                return Err(native_framework::native_binder_death::failure::callback_failure_to_status(cause.clone()));
            }
            if let crate::native_activity_manager_runtime::process::AttachError::RuntimeException(status) = &error {
                // Preserve the original exception while the identity guard unwinds.
                return unsafe { native_framework::native_context_abi::StatusRef::borrow(status).copy_result() };
            }
            am_warn!("Rejected Native finishAttachApplication: {error}");
        }
        Ok(())
    }

    fn r#publishService(
        &self,
        service_token: &SpIBinder,
        intent: &native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeIntent::NativeIntent,
        endpoint: Option<&SpIBinder>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let process = caller_process(&self.inner, &transaction)?;
        let intent = intent_from_aidl(intent).map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.inner
            .services
            .publish_service_for_process(
                &process,
                &ServiceToken(service_token.clone()),
                &intent,
                endpoint.cloned().map(ServiceEndpoint),
            )
            .map_err(active_services_status)
    }

    fn r#unbindFinished(
        &self,
        service_token: &SpIBinder,
        intent: &native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeIntent::NativeIntent,
        do_rebind: bool,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let process = caller_process(&self.inner, &transaction)?;
        let intent = intent_from_aidl(intent).map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        self.inner
            .services
            .unbind_finished_for_process(
                &process,
                &ServiceToken(service_token.clone()),
                &intent,
                do_rebind,
            )
            .map_err(active_services_status)
    }

    fn r#serviceDoneExecuting(
        &self,
        service_token: &SpIBinder,
        execution_type: i32,
        start_id: i32,
        result: i32,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let process = caller_process(&self.inner, &transaction)?;
        let service_token = ServiceToken(service_token.clone());
        let _identity = BinderCallingIdentity::clear();
        match execution_type {
            0 => self
                .inner
                .services
                .service_done_executing_anonymous_for_process(&process, &service_token),
            1 => self
                .inner
                .services
                .service_done_executing_start_for_process(
                    &process,
                    &service_token,
                    start_id,
                    result,
                ),
            2 => self
                .inner
                .services
                .service_done_executing_stop_for_process(&process, &service_token),
            other => {
                return Err(illegal_argument(format!(
                    "unknown service execution type {other}"
                )))
            }
        }
        .map_err(active_services_status)
    }

    fn r#registerReceiver(
        &self,
        registration: &WireReceiverRegistration,
    ) -> binder::Result<NativeStickyResult> {
        let transaction = BinderTransactionContext::capture();
        // enforceNotIsolatedCaller uses the IPC identity, independently of callerApp.
        if is_isolated_uid(transaction.calling_uid()) {
            return Err(security("Isolated process not allowed to call registerReceiver"));
        }
        let shared = self.inner.processes.shared_state();
        let registration_owner = shared.lock_owner();
        let Some(process_root) = self.inner.processes
            .receiver_registration_process(registration.caller.as_ref())
            .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)? else {
            am_warn!("registerReceiverWithFeature: no app for {:?}", registration.caller);
            return Ok(NativeStickyResult::default());
        };
        // Context's real mAppThread selects ReceiverList/handleIncomingUser attribution.
        // A same-process system Context can be used while the IPC caller is still an APP.
        let uid = process_root.application_uid();
        let caller = BroadcastCaller {
            pid: process_root.pid(), uid, process: Some(process_root.key().clone()),
            package_name: Some(registration.packageName.clone()),
            feature_id: registration.featureId.clone(), instant_app: false,
            instrumented: matches!(uid % PER_USER_RANGE as u32, ROOT_UID | 2_000),
            system: uid == ROOT_UID || uid == SYSTEM_UID,
        };
        let caller_thread = registration.caller.as_ref();
        let registration = ReceiverRegistration {
            callback: registration.receiver.clone(),
            filter: intent_filter_from_aidl(&registration.filter).map_err(illegal_argument)?,
            package_name: registration.packageName.clone(),
            feature_id: registration.featureId.clone(),
            receiver_id: registration.receiverId.clone(),
            required_permission: registration.requiredPermission.clone(),
            user_id: registration.userId,
            flags: registration.flags as u32,
        };
        let sticky = self
            .inner
            .broadcasts
            .register_receiver(&caller, &process_root, caller_thread, transaction.calling_uid(),
                registration, registration_owner)
            .map_err(broadcast_status)?;
        Ok(match sticky {
            Some((intent, payload)) => NativeStickyResult {
                hasSticky: true,
                intent: Some(intent_to_aidl(&intent)),
                ownerPayload: payload.0,
            },
            None => NativeStickyResult::default(),
        })
    }

    fn r#unregisterReceiver(&self, receiver: &SpIBinder) -> binder::Result<()> {
        // AMS unregisterReceiver clears/restores identity and resolves only this receiver
        // Binder's original ReceiverList, including an SS call inside an APP transaction.
        let _identity = BinderCallingIdentity::clear();
        self.inner
            .broadcasts
            .unregister_receiver(receiver)
            .map_err(broadcast_status)
    }

    fn r#broadcastIntent(&self, request: &WireBroadcastRequest) -> binder::Result<i32> {
        let transaction = BinderTransactionContext::capture();
        let process = caller_process(&self.inner, &transaction)?;
        let caller = broadcast_caller(
            &transaction,
            &process,
            &request.callingPackage,
            request.callingFeatureId.clone(),
        );
        let (request, broadcast_allow_list) = broadcast_request_from_wire(request)?;
        // Original public ingress checks option provenance against the real Binder caller,
        // before clearing identity. It must not use a package/creator/system boolean shortcut.
        self.inner.permissions.enforce_broadcast_option_permissions(
            transaction.calling_pid(), transaction.calling_uid(), request.options.alarm_broadcast,
            request.options.interactive).map_err(security)?;
        // API 34 sets BroadcastRecord.resultToApp to the exact caller ProcessRecord. Resolve the
        // canonical application-thread Binder through ProcessList before clearing Binder identity;
        // the queue retains only ProcessList's generation-bound receipt and revalidates it at the
        // final callback. A raw PID/UID or direct result-receiver call is never a substitute.
        let result_to_app = if request.result_to.is_some() {
            let application_thread = process.application_thread.as_ref().ok_or_else(|| {
                illegal_state("broadcast result caller has no attached IApplicationThread")
            })?;
            Some(
                self.inner
                    .processes
                    .find_application_thread_process_for_broadcast_result(application_thread)
                    .ok_or_else(|| {
                        illegal_state(
                            "broadcast result caller has no current ProcessList resultToApp generation",
                        )
                    })?,
            )
        } else {
            None
        };
        let _identity = BinderCallingIdentity::clear();
        let dispatch = match result_to_app {
            Some(result_to_app) => self
                .inner
                .broadcasts
                .send_broadcast_with_allow_list_and_result_to_app(
                    &caller,
                    request,
                    broadcast_allow_list,
                    result_to_app,
                ),
            None => self.inner.broadcasts.send_broadcast_with_allow_list(
                &caller,
                request,
                broadcast_allow_list,
            ),
        };
        match dispatch {
            Ok(_) => Ok(BROADCAST_SUCCESS),
            Err(BroadcastError::StickyCantHavePermission) => {
                Ok(BROADCAST_STICKY_CANT_HAVE_PERMISSION)
            }
            Err(BroadcastError::UserStopped(_)) => Ok(BROADCAST_FAILED_USER_STOPPED),
            Err(error) => Err(broadcast_status(error)),
        }
    }

    fn r#finishReceiver(&self, result: &WireBroadcastResult) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        let process = caller_process(&self.inner, &transaction)?;
        let caller = broadcast_caller(&transaction, &process, &process.package_name, None);
        let result = broadcast_result_from_wire(result);
        let _identity = BinderCallingIdentity::clear();
        self.inner
            .broadcasts
            .finish_receiver(&caller, result)
            .map(|_| ())
            .map_err(broadcast_status)
    }

    fn r#startService(
        &self,
        request: &WireServiceRequest,
    ) -> binder::Result<Option<WireComponentName>> {
        let transaction = BinderTransactionContext::capture();
        let process = caller_process(&self.inner, &transaction)?;
        let caller = service_caller(
            &transaction,
            &process,
            &request.callingPackage,
            request.userId,
        )?;
        let intent = intent_from_aidl(&request.intent).map_err(illegal_argument)?;
        let _identity = BinderCallingIdentity::clear();
        let result = if request.requireForeground {
            self.inner.services.start_foreground_service_with_payload(
                &caller,
                intent,
                request.ownerPayload.clone(),
            )
        } else {
            self.inner.services.start_service_with_payload(
                &caller,
                intent,
                request.ownerPayload.clone(),
            )
        };
        match result {
            Ok(result) => Ok(Some(component_to_aidl(&result.component))),
            Err(ActiveServicesError::ServiceNotFound) => Ok(None),
            Err(
                ActiveServicesError::ForegroundServiceStartSilentlyDenied(_)
                | ActiveServicesError::BackgroundServiceStartSilentlyDenied(_)
                | ActiveServicesError::PermissionReviewRequired(_),
            ) => Ok(None),
            Err(error @ ActiveServicesError::BackgroundServiceStartDenied(_)) => Ok(Some(
                component_to_aidl(&native_framework::native_intent::ComponentName::new("?", error.to_string())),
            )),
            Err(ActiveServicesError::AppOpDenied(_)) if !request.requireForeground => Ok(None),
            Err(error) => Err(active_services_status(error)),
        }
    }

    fn r#stopService(&self, request: &WireServiceRequest) -> binder::Result<i32> {
        let transaction = BinderTransactionContext::capture();
        let process = caller_process(&self.inner, &transaction)?;
        let caller = service_caller(
            &transaction,
            &process,
            &request.callingPackage,
            request.userId,
        )?;
        let intent = intent_from_aidl(&request.intent).map_err(illegal_argument)?;
        match self.inner.services.stop_service(&caller, &intent) {
            Ok(stopped) => Ok(i32::from(stopped)),
            Err(ActiveServicesError::ServiceNotFound | ActiveServicesError::AppOpDenied(_)) => {
                Ok(0)
            }
            Err(
                ActiveServicesError::AssociationDenied
                | ActiveServicesError::FirewallDenied
                | ActiveServicesError::NotExported { .. }
                | ActiveServicesError::PermissionDenied(_)
                | ActiveServicesError::SingleUserPermissionDenied(_),
            ) => Ok(-1),
            Err(error) => Err(active_services_status(error)),
        }
    }

    fn r#setServiceForeground(&self, request: &WireServiceForegroundRequest) -> binder::Result<()> {
        // AIDL first unmarshals the original Notification value. Retain that single inbound
        // object throughout ActiveServices/ServiceRecord; do not reinterpret opaque bytes.
        let notification = request.notificationPayload.as_ref()
            .map(native_framework::native_notification::Notification::from_native_value)
            .transpose().map_err(native_framework::native_notification::NotificationValueError::into_binder_status)?;
        let notification = notification.as_ref().map(native_framework::native_notification::Notification::lease);
        let transaction = BinderTransactionContext::capture();
        let process = caller_process(&self.inner, &transaction)?;
        let component = component_from_aidl(&request.component);
        let service_token = ServiceToken(
            request
                .serviceToken
                .clone()
                .ok_or_else(|| illegal_argument("missing service token"))?,
        );
        let _identity = BinderCallingIdentity::clear();
        self.inner
            .services
            .set_service_foreground_for_process(
                &process,
                &component,
                &service_token,
                request.notificationId,
                notification,
                request.flags as u32,
                request.foregroundServiceType,
            )
            .map_err(active_services_status)
    }

    fn r#shouldServiceTimeOut(
        &self,
        component: &WireComponentName,
        service_token: &SpIBinder,
    ) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        let process = caller_process(&self.inner, &transaction)?;
        let component = component_from_aidl(component);
        let _identity = BinderCallingIdentity::clear();
        Ok(self.inner.services.should_service_time_out_for_process(
            &process,
            &component,
            &ServiceToken(service_token.clone()),
        ))
    }

    fn r#bindService(&self, request: &WireServiceBindingRequest) -> binder::Result<i32> {
        let transaction = BinderTransactionContext::capture();
        let process = caller_process(&self.inner, &transaction)?;
        let flags = u64::try_from(request.flags).map_err(|_| {
            illegal_argument(format!("negative service binding flags {}", request.flags))
        })?;
        let caller = service_caller(
            &transaction,
            &process,
            &request.callingPackage,
            request.userId,
        )?;
        let intent = intent_from_aidl(&request.intent).map_err(illegal_argument)?;
        let connection = request
            .connection
            .as_ref()
            .ok_or_else(|| illegal_argument("service connection cannot be null"))?
            .clone();
        match self.inner.services.bind_service_instance(
            &caller,
            intent,
            connection,
            flags,
            request.instanceName.clone(),
            None,
            request.token.as_ref(),
        ) {
            Ok(result) => Ok(result),
            Err(
                ActiveServicesError::ServiceNotFound
                | ActiveServicesError::AppOpDenied(_)
                | ActiveServicesError::PermissionReviewRequired(_),
            ) => Ok(0),
            Err(
                ActiveServicesError::AssociationDenied
                | ActiveServicesError::FirewallDenied
                | ActiveServicesError::NotExported { .. }
                | ActiveServicesError::PermissionDenied(_)
                | ActiveServicesError::SingleUserPermissionDenied(_),
            ) => Ok(-1),
            Err(error) => Err(active_services_status(error)),
        }
    }

    fn r#unbindService(&self, connection: &SpIBinder) -> binder::Result<bool> {
        // Android does not require an ApplicationThread/ProcessRecord for unbind. ActiveServices
        // resolves the connection under the AMS lock before clearing the Binder identity.
        let _transaction = BinderTransactionContext::capture();
        self.inner
            .services
            .unbind_service(connection)
            .map_err(active_services_status)
    }

    fn r#updateServiceGroup(
        &self,
        connection: &SpIBinder,
        group: i32,
        importance: i32,
    ) -> binder::Result<()> {
        // Like ActivityManagerService.updateServiceGroup, this only serializes on the AMS lock;
        // it neither requires a live caller ProcessRecord nor clears the Binder identity.
        let _transaction = BinderTransactionContext::capture();
        self.inner
            .services
            .update_service_group(connection, group, importance)
            .map_err(active_services_status)
    }

    fn r#getPendingIntent(
        &self,
        request: &WirePendingIntentRequest,
    ) -> binder::Result<Option<SpIBinder>> {
        let transaction = BinderTransactionContext::capture();
        let request = pending_intent_request_from_wire(request)?;
        let calling_pid = transaction.calling_pid();
        let calling_uid = transaction.calling_uid();
        // Original getIntentSender does not clear identity. In particular,
        // SafeActivityOptions construction records this still-active caller.
        create_pending_intent(&self.inner.pending_intents, calling_pid, calling_uid, request)
    }

    fn r#getTagForIntentSender(&self, target: Option<&SpIBinder>, prefix: Option<&str>)
        -> binder::Result<Option<String>>
    {
        let _transaction = BinderTransactionContext::capture();
        Ok(crate::native_activity_manager_runtime::get_tag_for_intent_sender(
            &self.inner.processes, &self.inner.pending_intents, target, prefix))
    }

    fn r#addPackageDependency(&self, package_name: &str) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        if u32::try_from(transaction.calling_pid()).ok() == Some(std::process::id()) {
            return Ok(());
        }
        let calling_uid = transaction.calling_uid();
        let target_user_id = calling_uid / PER_USER_RANGE as u32;
        if self
            .inner
            .package_visibility
            .filter_app_access(package_name, calling_uid, target_user_id)
            .map_err(illegal_state)?
        {
            log::warn!(
                "Ignoring addPackageDependency for filtered package {package_name} from uid={calling_uid}"
            );
            return Ok(());
        }
        self.inner.processes.add_visible_package_dependency(
            transaction.calling_pid(),
            calling_uid,
            package_name,
        );
        Ok(())
    }

    fn r#acquireProvider(
        &self,
        calling_package: &str,
        authority: &str,
        user_id: i32,
        reference_kind: i32,
        ready_timeout_millis: i64,
    ) -> binder::Result<NativeContentProviderAcquireResultWire> {
        self.inner.content_provider_dispatch.acquire_provider(
            calling_package,
            authority,
            user_id,
            reference_kind,
            ready_timeout_millis,
        )
    }

    fn r#adjustProviderRefs(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
        stable_delta: i32,
        unstable_delta: i32,
    ) -> binder::Result<bool> {
        self.inner.content_provider_dispatch.adjust_provider_refs(
            connection,
            stable_delta,
            unstable_delta,
        )
    }

    fn r#removeProvider(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
        stable: bool,
    ) -> binder::Result<()> {
        self.inner
            .content_provider_dispatch
            .remove_provider(connection, stable)
    }

    fn r#unstableProviderDied(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
    ) -> binder::Result<()> {
        self.inner
            .content_provider_dispatch
            .unstable_provider_died(connection)
    }

    fn r#acquireExternalProvider(
        &self,
        authority: &str,
        user_id: i32,
        calling_tag: &str,
        token: &Strong<dyn INativeExternalProviderToken>,
        ready_timeout_millis: i64,
    ) -> binder::Result<Option<NativeAcquiredExternalProviderWire>> {
        self.inner
            .content_provider_dispatch
            .acquire_external_provider(authority, user_id, calling_tag, token, ready_timeout_millis)
    }

    fn r#removeExternalProvider(
        &self,
        token: &Strong<dyn INativeExternalProviderToken>,
        authority: &str,
        user_id: i32,
        generation: i64,
    ) -> binder::Result<bool> {
        self.inner
            .content_provider_dispatch
            .remove_external_provider(token, authority, user_id, generation)
    }

    fn r#appNotRespondingViaProvider(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
    ) -> binder::Result<()> {
        self.inner
            .content_provider_dispatch
            .app_not_responding_via_provider(connection)
    }

    fn r#publishContentProviders(
        &self,
        caller: &SpIBinder,
        process_generation: i64,
        package_generation: i64,
        providers: Option<&[Option<NativePublishedContentProviderWire>]>,
    ) -> binder::Result<()> {
        self.inner
            .content_provider_dispatch
            .publish_content_providers(caller, process_generation, package_generation, providers)
    }
}

impl IActivityManager for NativeActivityManagerService {
    fn r#openContentUri(&self, uri: &str) -> binder::Result<Option<ParcelFileDescriptor>> {
        let transaction = BinderTransactionContext::capture();
        if is_isolated_uid(transaction.calling_uid()) {
            return Err(security(format!(
                "Isolated process not allowed to call openContentUri (uid={})",
                transaction.calling_uid()
            )));
        }
        self.inner
            .content_uri_source()?
            .open_content_uri(transaction.calling_uid(), uri)
            .map_err(illegal_state)
    }

    fn r#registerUidObserver(
        &self,
        observer: &Strong<dyn IUidObserver>,
        which: i32,
        cutpoint: i32,
        calling_package: Option<&str>,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        NativeActivityManagerServiceInner::register_observer(
            &self.inner,
            observer,
            which,
            cutpoint,
            calling_package,
            None,
            &transaction,
        )?;
        Ok(())
    }

    fn r#unregisterUidObserver(&self, observer: &Strong<dyn IUidObserver>) -> binder::Result<()> {
        self.inner.unregister_observer(&observer.as_binder())
    }

    fn r#registerUidObserverForUids(
        &self,
        observer: &Strong<dyn IUidObserver>,
        which: i32,
        cutpoint: i32,
        calling_package: &str,
        uids: &[i32],
    ) -> binder::Result<SpIBinder> {
        let transaction = BinderTransactionContext::capture();
        NativeActivityManagerServiceInner::register_observer(
            &self.inner,
            observer,
            which,
            cutpoint,
            Some(calling_package),
            Some(uids.to_vec()),
            &transaction,
        )
    }

    fn r#addUidToObserver(
        &self,
        observer_token: &SpIBinder,
        calling_package: &str,
        uid: i32,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner.ensure_usage_stats_access(
            &transaction,
            Some(calling_package),
            "registerUidObserver",
        )?;
        self.inner
            .uid_observers
            .add_uid_to_observer_token(observer_token.clone(), uid)
            .map_err(|error| illegal_state(error.to_string()))
    }

    fn r#removeUidFromObserver(
        &self,
        observer_token: &SpIBinder,
        calling_package: &str,
        uid: i32,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner.ensure_usage_stats_access(
            &transaction,
            Some(calling_package),
            "registerUidObserver",
        )?;
        self.inner
            .uid_observers
            .remove_uid_from_observer_token(observer_token.clone(), uid)
            .map_err(|error| illegal_state(error.to_string()))
    }

    fn r#isUidActive(&self, uid: i32, calling_package: &str) -> binder::Result<bool> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .ensure_usage_stats_access(&transaction, Some(calling_package), "isUidActive")?;
        self.inner
            .uid_state
            .is_uid_active(uid)
            .map_err(|error| illegal_state(error.to_string()))
    }

    fn r#getUidProcessState(&self, uid: i32, calling_package: &str) -> binder::Result<i32> {
        let transaction = BinderTransactionContext::capture();
        self.inner.ensure_usage_stats_access(
            &transaction,
            Some(calling_package),
            "getUidProcessState",
        )?;
        let target_user_id = uid / PER_USER_RANGE;
        if !self
            .inner
            .incoming_users
            .can_access_user(
                transaction.calling_pid(),
                transaction.calling_uid(),
                target_user_id,
                calling_package,
            )
            .map_err(illegal_state)?
        {
            return Err(security(format!(
                "Permission Denial: getUidProcessState from pid={}, uid={} requires {INTERACT_ACROSS_USERS_FULL} for user {target_user_id}",
                transaction.calling_pid(),
                transaction.calling_uid()
            )));
        }
        self.inner
            .uid_state
            .uid_process_state(uid)
            .map_err(|error| illegal_state(error.to_string()))
    }

    fn r#checkPermission(
        &self,
        permission: Option<&str>,
        pid: i32,
        uid: i32,
    ) -> binder::Result<i32> {
        self.inner
            .permissions
            .check_permission(permission, pid, uid)
            .map(|granted| {
                if granted {
                    PERMISSION_GRANTED
                } else {
                    PERMISSION_DENIED
                }
            })
            .map_err(illegal_state)
    }

    fn r#logFgsApiBegin(&self, api_type: i32, app_uid: i32, app_pid: i32) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .enforce_log_fgs_permission(&transaction, "logFgsApiBegin")?;
        self.inner
            .services
            // API-34 ActivityManagerService passes these positionally to
            // `logFgsApiBeginLocked(int uid, int pid, int apiType)` in this order. Preserve the
            // baseline behavior, including that method-call ordering, rather than silently fixing
            // it during Native translation.
            .log_fgs_api_begin_locked(api_type, app_uid, app_pid)
            .map_err(illegal_state)
    }

    fn r#logFgsApiEnd(&self, api_type: i32, app_uid: i32, app_pid: i32) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .enforce_log_fgs_permission(&transaction, "logFgsApiEnd")?;
        self.inner
            .services
            .log_fgs_api_end_locked(api_type, app_uid, app_pid)
            .map_err(illegal_state)
    }

    fn r#logFgsApiStateChanged(
        &self,
        api_type: i32,
        state: i32,
        app_uid: i32,
        app_pid: i32,
    ) -> binder::Result<()> {
        let transaction = BinderTransactionContext::capture();
        self.inner
            .enforce_log_fgs_permission(&transaction, "logFgsApiEvent")?;
        self.inner
            .services
            .log_fgs_api_state_changed_locked(api_type, app_uid, app_pid, state)
            .map_err(illegal_state)
    }
}

fn broadcast_caller(
    transaction: &BinderTransactionContext,
    process: &ProcessSnapshot,
    package_name: &str,
    feature_id: Option<String>,
) -> BroadcastCaller {
    let uid = transaction.calling_uid();
    BroadcastCaller {
        pid: transaction.calling_pid(),
        uid,
        process: Some(process.key.clone()),
        package_name: Some(package_name.to_owned()),
        feature_id,
        // These facts are re-read by the injected BroadcastSkipPolicy boundary before delivery.
        // API 34 always treats root/shell broadcast callers as instrumented; a future real
        // instrumentation attachment may extend this fact but must not erase that source rule.
        instant_app: false,
        instrumented: matches!(uid % PER_USER_RANGE as u32, ROOT_UID | 2_000),
        system: uid == ROOT_UID || uid == SYSTEM_UID,
    }
}

fn service_caller(
    transaction: &BinderTransactionContext,
    process: &ProcessSnapshot,
    package_name: &str,
    user_id: i32,
) -> Result<ServiceCaller, Status> {
    if process.isolated {
        return Err(security(format!(
            "Isolated process not allowed to call service lifecycle APIs (uid={})",
            transaction.calling_uid()
        )));
    }
    if package_name.is_empty() {
        return Err(illegal_argument("callingPackage cannot be empty"));
    }
    let uid = transaction.calling_uid();
    Ok(ServiceCaller {
        pid: transaction.calling_pid(),
        uid,
        process: Some(process.key.clone()),
        package_name: package_name.to_owned(),
        user_id,
        system: uid == ROOT_UID || uid == SYSTEM_UID,
    })
}

fn pending_intent_options_from_wire(
    options: &WirePendingIntentOptions,
) -> Result<PendingIntentOptions, Status> {
    // BroadcastOptions(Bundle) preserves a present signed duration, including negatives.
    let temporary_allowlist_duration_millis = options.temporaryAllowlistDurationMillis;
    Ok(PendingIntentOptions {
        activity_options_bundle: options.activityOptionsBundle.clone(),
        splash_screen_style: options.hasSplashScreenStyle.then_some(options.splashScreenStyle),
        pending_intent_launch_flags: options.pendingIntentLaunchFlags as u32,
        background_activity_launch_allowed: options
            .hasBackgroundActivityLaunchAllowed
            .then_some(options.backgroundActivityLaunchAllowed),
        temporary_allowlist_duration_millis,
        temporary_allowlist_type: options.temporaryAllowlistType,
        temporary_allowlist_reason_code: options.temporaryAllowlistReasonCode,
        temporary_allowlist_reason: options.temporaryAllowlistReason.clone(),
        alarm_broadcast: options.alarmBroadcast,
        interactive_broadcast: options.interactiveBroadcast,
    })
}

fn pending_intent_item_from_wire(
    item: &WirePendingIntentItem,
) -> Result<PendingIntentItem, Status> {
    Ok(PendingIntentItem {
        intent: intent_from_aidl(&item.intent).map_err(illegal_argument)?,
        owner_payload: item.ownerPayload.clone(),
        resolved_type: item.resolvedType.clone(),
    })
}

fn pending_intent_request_from_wire(
    request: &WirePendingIntentRequest,
) -> Result<PendingIntentRequest, Status> {
    let kind = PendingIntentKind::from_android(request.r#type).map_err(pending_intent_status)?;
    let intents = request
        .intents
        .iter()
        .map(pending_intent_item_from_wire)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PendingIntentRequest {
        kind,
        package_name: request.packageName.clone(),
        feature_id: request.featureId.clone(),
        activity_token: request.activityToken.clone(),
        result_who: request.resultWho.clone(),
        request_code: request.requestCode,
        intents,
        flags: request.flags as u32,
        options: pending_intent_options_from_wire(&request.options)?,
        user_id: request.userId,
    })
}

fn pending_intent_send_request_from_wire(
    request: &WirePendingIntentSendRequest,
    caller_application_thread: Option<&SpIBinder>,
    finished_receiver: Option<&SpIBinder>,
) -> Result<PendingIntentSendRequest, Status> {
    Ok(PendingIntentSendRequest {
        code: request.code,
        fill_in: request
            .fillIn
            .as_ref()
            .map(pending_intent_item_from_wire)
            .transpose()?,
        allowlist_token: request.allowlistToken.clone(),
        caller_application_thread: caller_application_thread.cloned(),
        finished_receiver: finished_receiver.cloned(),
        required_permission: request.requiredPermission.clone(),
        flags_mask: request.flagsMask as u32,
        flags_values: request.flagsValues as u32,
        options: pending_intent_options_from_wire(&request.options)?,
    })
}

fn pending_intent_info_to_wire(
    info: PendingIntentInfo,
) -> Result<WirePendingIntentInfo, PendingIntentError> {
    let creator_uid = info
        .creator_uid
        .map(|uid| {
            i32::try_from(uid).map_err(|_| {
                PendingIntentError::Dispatch(format!(
                    "PendingIntent creator UID {uid} exceeds Android int"
                ))
            })
        })
        .transpose()?
        .unwrap_or(-1);
    Ok(WirePendingIntentInfo {
        creatorPackage: info.creator_package,
        creatorUid: creator_uid,
        immutable: info.immutable,
        r#type: info.kind.android_value(),
    })
}

fn broadcast_request_from_wire(
    request: &WireBroadcastRequest,
) -> Result<(BroadcastRequest, Option<Vec<i32>>), Status> {
    let extras_merger = request.options.deliveryGroupExtrasMerger.as_deref()
        .map(crate::native_activity_manager_runtime::broadcast::decode_extras_merger)
        .transpose().map_err(illegal_argument)?;
    // Receiving an options payload does not invoke setTemporaryAppAllowlist's reset policy.
    let temporary_allowlist_duration_millis = request.options.temporaryAllowlistDurationMillis;
    let required_compat_change = match request.options.requiredCompatChange {
        -1 => None,
        value if value >= 0 => Some((value as u64, request.options.requiredCompatChangeEnabled)),
        value => {
            return Err(illegal_argument(format!(
                "invalid required compat change {value}"
            )))
        }
    };
    let app_op = match request.appOp {
        -1 => None,
        value if value >= 0 => Some(value),
        value => return Err(illegal_argument(format!("invalid broadcast AppOp {value}"))),
    };
    let broadcast_allow_list = request.broadcastAllowList.clone();
    Ok((
        BroadcastRequest {
            intent: intent_from_aidl(&request.intent).map_err(illegal_argument)?,
            payload: BroadcastPayload(request.ownerPayload.clone()),
            payload_filter: None,
            resolved_type: request.resolvedType.clone(),
            required_permissions: request.requiredPermissions.clone(),
            excluded_permissions: request.excludedPermissions.clone(),
            excluded_packages: request.excludedPackages.clone(),
            app_op,
            options: BroadcastOptions {
                defer_until_active: request.options.deferUntilActive,
                urgent: request.options.urgent,
                temporary_allowlist_duration_millis,
                minimum_target_sdk: request.options.minimumTargetSdk,
                temporary_allowlist_type: request.options.temporaryAllowlistType,
                temporary_allowlist_reason_code: request.options.temporaryAllowlistReasonCode,
                temporary_allowlist_reason: request.options.temporaryAllowlistReason.clone(),
                alarm_broadcast: request.options.alarmBroadcast,
                interactive: request.options.interactive,
                background_activity_launch_allowed: request.options.hasBackgroundActivityLaunchAllowed
                    .then_some(request.options.backgroundActivityLaunchAllowed),
                background_activity_launch_allowed_by_permission: request.options.backgroundActivityLaunchAllowedByPermission,
                maximum_target_sdk: request.options.maximumTargetSdk,
                required_compat_change,
                delivery_group_matching_namespace: request.options.deliveryGroupMatchingNamespace.clone(),
                delivery_group_extras_merger: extras_merger,
                delivery_group_matching_key: request.options.deliveryGroupMatchingKey.clone(),
                delivery_group_policy: match request.options.deliveryGroupPolicy {
                    1 => crate::native_activity_manager_runtime::broadcast::BroadcastDeliveryGroupPolicy::MostRecent,
                    2 => crate::native_activity_manager_runtime::broadcast::BroadcastDeliveryGroupPolicy::Merged,
                    // Original queue ignores unknown policies.
                    _ => crate::native_activity_manager_runtime::broadcast::BroadcastDeliveryGroupPolicy::All,
                },
                ..BroadcastOptions::default()
            },
            result_to: request.resultTo.clone(),
            initial_result: broadcast_result_from_wire(&request.initialResult),
            ordered: request.ordered,
            sticky: request.sticky,
            user_id: request.userId,
            timeout_exempt: request.timeoutExempt,
            share_identity: request.shareIdentity,
            background_start_privileges:
                crate::native_activity_manager_runtime::background_start::BackgroundStartPrivileges::None,
        },
        broadcast_allow_list,
    ))
}

fn broadcast_result_from_wire(result: &WireBroadcastResult) -> BroadcastResult {
    BroadcastResult {
        code: result.resultCode,
        data: result.resultData.clone(),
        payload: BroadcastPayload(result.resultPayload.clone()),
        abort: result.abort,
    }
}

fn broadcast_result_to_wire(result: &BroadcastResult) -> WireBroadcastResult {
    WireBroadcastResult {
        resultCode: result.code,
        resultData: result.data.clone(),
        resultPayload: result.payload.0.clone(),
        abort: result.abort,
    }
}

fn broadcast_delivery_to_wire(
    delivery: &BroadcastDelivery,
) -> Result<WireBroadcastDelivery, String> {
    let sending_uid = delivery
        .sending_uid
        .map(|uid| {
            i32::try_from(uid)
                .map_err(|_| format!("broadcast sending UID {uid} exceeds Android int"))
        })
        .transpose()?
        .unwrap_or(-1);
    Ok(WireBroadcastDelivery {
        intent: intent_to_aidl(&delivery.intent),
        ownerPayload: delivery.payload.0.clone(),
        result: broadcast_result_to_wire(&delivery.result),
        ordered: delivery.ordered,
        sticky: delivery.sticky,
        assumeDelivered: delivery.assume_delivered,
        sendingUserId: delivery.sending_user_id,
        sendingUid: sending_uid,
        sendingPackage: delivery.sending_package.clone(),
    })
}

fn resolved_receiver_to_wire(
    receiver: &ResolvedBroadcastReceiver,
) -> Result<WireReceiverInfo, String> {
    let defining_uid = i32::try_from(receiver.process.package_uid).map_err(|_| {
        format!(
            "receiver defining UID {} exceeds Android int",
            receiver.process.package_uid
        )
    })?;
    Ok(WireReceiverInfo {
        component: component_to_aidl(&receiver.component),
        packageName: receiver.process.package_name.clone(),
        definingUid: defining_uid,
        processName: receiver.process.key.process_name.clone(),
        targetSdkVersion: receiver.process.target_sdk_version,
        permission: receiver.permission.clone(),
        exported: receiver.exported,
        visibleToInstantApp: receiver.visible_to_instant_app,
        instantApp: receiver.instant_app,
        priority: receiver.priority,
        persistent: receiver.persistent,
    })
}

pub(crate) fn broadcast_status(error: BroadcastError) -> Status {
    let message = error.to_string();
    match error {
        BroadcastError::Original(status) => match Arc::try_unwrap(status) {
            Ok(status) => status,
            Err(status) => unsafe { native_framework::native_context_abi::StatusRef::borrow(&status).copy_result() }
                .expect_err("broadcast scheduling returned an error Status"),
        },
        BroadcastError::CallerProcessMissing
        | BroadcastError::CallerProcessMismatch
        | BroadcastError::CallerPackageMismatch(_)
        | BroadcastError::IsolatedCaller
        | BroadcastError::UnorderedResultToDenied(_)
        | BroadcastError::ExplicitExportRequired(_)
        | BroadcastError::ProtectedBroadcastDenied(_)
        | BroadcastError::StickyBroadcastDenied
        | BroadcastError::StickyComponent
        | BroadcastError::TemporaryAllowlistDenied(_)
        | BroadcastError::User(_) => security(message),
        BroadcastError::UserStopped(_) => illegal_state(message),
        BroadcastError::InvalidReceiverFlags
        | BroadcastError::ReceiverIdentityMismatch(_)
        | BroadcastError::PublicBootUpgradeFlagDenied
        | BroadcastError::InvalidExplicitBroadcast(_)
        | BroadcastError::ReceiverNotRegistered
        | BroadcastError::StickyConflict { .. } => illegal_argument(message),
        BroadcastError::PayloadMerge(message) => illegal_state(message),
        BroadcastError::Package(_)
        | BroadcastError::Permission(_)
        | BroadcastError::Compat(_)
        | BroadcastError::TooManyReceivers { .. }
        | BroadcastError::ConflictingResultReceivers
        | BroadcastError::ProcessesNotReady
        | BroadcastError::ExplicitReceiverUnavailable { .. }
        | BroadcastError::PendingIntentResultProcessNotReady
        | BroadcastError::AnrSourceNotReady
        | BroadcastError::IdentifierExhausted => illegal_state(message),
        BroadcastError::StickyCantHavePermission => illegal_state(message),
    }
}

/// AppHibernationService's in-process `IActivityManager.broadcastIntentWithFeature` call.
/// Its null caller/feature projection belongs to the AMS runtime queue, while this service
/// layer retains the original Binder exception mapping. The host passes the same queue returned
/// by its already-created AMS component owner; no second queue or transport is constructed.
pub fn broadcast_intent_for_app_hibernation(
    queue: &BroadcastQueueAuthority,
    intent: native_framework::native_intent::Intent,
    required_permissions: &[String],
    user_id: i32,
) -> binder::Result<()> {
    let request = BroadcastRequest {
        intent,
        payload: BroadcastPayload::default(),
        payload_filter: None,
        resolved_type: None,
        required_permissions: required_permissions.to_vec(),
        excluded_permissions: Vec::new(),
        excluded_packages: Vec::new(),
        app_op: None,
        options: BroadcastOptions::default(),
        result_to: None,
        initial_result: BroadcastResult { code: -1, ..BroadcastResult::default() },
        ordered: false,
        sticky: false,
        user_id,
        timeout_exempt: false,
        share_identity: false,
        background_start_privileges:
            crate::native_activity_manager_runtime::background_start::BackgroundStartPrivileges::None,
    };
    match queue.send_broadcast_from_app_hibernation(request) {
        Ok(_) | Err(BroadcastError::UserStopped(_))
        | Err(BroadcastError::StickyCantHavePermission) => Ok(()),
        Err(error) => Err(broadcast_status(error)),
    }
}

fn caller_process(
    inner: &NativeActivityManagerServiceInner,
    transaction: &BinderTransactionContext,
) -> Result<ProcessSnapshot, Status> {
    let process = inner
        .processes
        .snapshot_for_pid(transaction.calling_pid())
        .ok_or_else(|| {
            security(format!(
                "No attached process for pid={}, uid={}",
                transaction.calling_pid(),
                transaction.calling_uid()
            ))
        })?;
    if process.key.uid != transaction.calling_uid() || !process.attached {
        return Err(security(format!(
            "Process identity mismatch for pid={}, uid={}",
            transaction.calling_pid(),
            transaction.calling_uid()
        )));
    }
    Ok(process)
}

fn pending_intent_status(error: PendingIntentError) -> Status {
    match error {
        PendingIntentError::Original(original) =>
            native_framework::native_binder_death::failure::callback_failure_to_status(original),
        PendingIntentError::Alarm(status) => status,
        PendingIntentError::InvalidArgument(_) => illegal_argument(error.to_string()),
        PendingIntentError::Security(_) | PendingIntentError::User(_) => {
            security(error.to_string())
        }
        PendingIntentError::NotReady(_)
        | PendingIntentError::Package(_)
        | PendingIntentError::Dispatch(_)
        | PendingIntentError::IdentifierExhausted => illegal_state(error.to_string()),
    }
}

fn active_services_status(error: ActiveServicesError) -> Status {
    match error {
        ActiveServicesError::Original(failure)
        | ActiveServicesError::OriginalTransactionTooLarge(failure) =>
            native_framework::native_binder_death::failure::callback_failure_to_status(failure),
        ActiveServicesError::ApplicationThread(error) =>
            native_framework::native_binder_death::failure::callback_failure_to_status(
                error.into_callback_failure()),
        ActiveServicesError::TransactionTooLarge(_) => StatusCode::FAILED_TRANSACTION.into(),
        ActiveServicesError::UnknownService(_)
        | ActiveServicesError::UnknownConnection(_)
        | ActiveServicesError::InvalidStartResult(_)
        | ActiveServicesError::ForegroundNotificationRequired
        | ActiveServicesError::InvalidForegroundServiceTypeValue(_)
        | ActiveServicesError::InvalidForegroundServiceType { .. }
        | ActiveServicesError::MissingServiceRecord => illegal_argument(error.to_string()),
        ActiveServicesError::CallerProcessMissing
        | ActiveServicesError::CallerProcessMismatch
        | ActiveServicesError::CallerPackageMismatch(_)
        | ActiveServicesError::InvalidBindingFlags(_)
        | ActiveServicesError::SharedIsolatedProcessDenied(_)
        | ActiveServicesError::ExternalServiceDenied(_)
        | ActiveServicesError::AssociationDenied
        | ActiveServicesError::FirewallDenied
        | ActiveServicesError::NotExported { .. }
        | ActiveServicesError::PermissionDenied(_)
        | ActiveServicesError::ForegroundServiceTypePermissionDenied { .. }
        | ActiveServicesError::SingleUserPermissionDenied(_)
        | ActiveServicesError::AppOpDenied(_)
        | ActiveServicesError::User(_) => security(error.to_string()),
        ActiveServicesError::InvalidServiceInstance(_) => illegal_argument(error.to_string()),
        ActiveServicesError::MissingForegroundServiceType
        | ActiveServicesError::StartForegroundCalledOnStoppedService(_) => {
            illegal_state(error.to_string())
        }
        _ => illegal_state(error.to_string()),
    }
}

fn content_provider_app_process_handoff_status(
    error: ActivityManagerContentProviderAppProcessHandoffError,
) -> Status {
    let message = error.to_string();
    match error {
        ActivityManagerContentProviderAppProcessHandoffError::OwnerNotReady(_) => {
            illegal_state(message)
        }
        ActivityManagerContentProviderAppProcessHandoffError::Process(
            ContentProviderAppProcessHandoffError::InvalidIdentity { .. }
            | ContentProviderAppProcessHandoffError::MissingProcess { .. }
            | ContentProviderAppProcessHandoffError::MismatchedProcess { .. },
        ) => security(message),
        ActivityManagerContentProviderAppProcessHandoffError::Process(
            ContentProviderAppProcessHandoffError::InvalidProcessState { .. }
            | ContentProviderAppProcessHandoffError::AlreadyClaimed { .. }
            | ContentProviderAppProcessHandoffError::ProcessGenerationPinFailed { .. },
        ) => illegal_state(message),
    }
}

fn signed_uid(uid: u32) -> Result<i32, Status> {
    i32::try_from(uid).map_err(|_| illegal_state(format!("Binder UID {uid} exceeds Android int")))
}

fn is_isolated_uid(uid: u32) -> bool {
    let app_id = uid % PER_USER_RANGE as u32;
    (FIRST_APP_ZYGOTE_ISOLATED_APP_ID..=LAST_ISOLATED_APP_ID).contains(&app_id)
}

fn query_memory_trim_level(query: &(dyn Fn() -> i32 + Send + Sync), uid: u32)
    -> binder::Result<i32> {
    // AMS.java keeps this historical label even for getMemoryTrimLevel.
    if is_isolated_uid(uid) {
        return Err(security("Isolated process not allowed to call getMyMemoryState"));
    }
    Ok(query())
}

fn security(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::SECURITY, Some(message.into()))
}

fn illegal_state(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.into()))
}

fn illegal_argument(message: impl Into<String>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_ARGUMENT, Some(message.into()))
}

#[cfg(test)]
mod bind_storage_tests {
    use super::*;

    fn request() -> ActivityManagerApplicationStorageRequest {
        ActivityManagerApplicationStorageRequest {
            pid: 321,
            start_seq: 44,
            process_name: "com.example".to_owned(),
            package_name: "com.example".to_owned(),
            process_uid: 1_001_234,
            package_uid: 1_001_234,
            expected_package_generation: 9,
            user_id: 10,
            selected_isa: "x86_64".to_owned(),
            isolated: false,
            sdk_sandbox: false,
        }
    }

    fn projection() -> ActivityManagerApplicationStorageProjection {
        ActivityManagerApplicationStorageProjection {
            package_network_security: Default::default(),
            package_application_classes: Default::default(),
            pid: 321,
            start_seq: 44,
            process_name: "com.example".to_owned(),
            package_name: "com.example".to_owned(),
            process_uid: 1_001_234,
            package_uid: 1_001_234,
            user_id: 10,
            isolated: false,
            sdk_sandbox: false,
            package_generation: 9,
            package_application_info_create_timestamp: 100,
            package_volume_uuid: None,
            package_system_app: true,
            package_debuggable: true,
            package_application_info_flags: crate::native_activity_manager_runtime::process::ProcessApplicationInfoFlags {
                public: 0x1 | 0x2, private: 0,
            },
            package_on_back_invoked_callback_enabled: false,
            package_profileable: false,
            package_requires_smallest_width_dp: 0,
            package_compatible_width_limit_dp: 0,
            package_largest_width_limit_dp: 0,
            package_shared_uid: false,
            package_base_code_path: "/data/app/com.example/base.apk".to_owned(),
            package_split_code_paths: BTreeMap::from([(
                "feature".to_owned(),
                "/data/app/com.example/split_feature.apk".to_owned(),
            )]),
            package_base_resource_path: "/data/app/com.example/base.apk".to_owned(),
            package_split_resource_paths: vec!["/data/app/com.example/split_feature.apk".to_owned()],
            package_shared_library_resource_paths: Vec::new(),
            package_overlay_paths: Vec::new(),
            package_overlay_paths_present: false,
            package_base_configuration_split_indices: None,
            package_native_runtime_path: "/system/bin/native-app/com.example".to_owned(),
            package_selected_isa: "x86_64".to_owned(),
            package_selected_isa_kind: ActivityManagerPackageInstructionSetKind::Other,
            package_selected_isa_bitness: ActivityManagerPackageInstructionSetBitness::Bit64,
            package_native_image_path: "/system/lib64/native-app/com.example.so".to_owned(),
            package_native_image_id: [0x5a; 32],
            storage_generation: 12,
            data_dir: "/owner/ce/com.example".to_owned(),
            credential_protected_data_dir: "/owner/ce/com.example".to_owned(),
            device_protected_data_dir: "/owner/de/com.example".to_owned(),
            default_to_device_protected_storage: false,
            app_data_allowed: true,
            app_data_paths_verified: true,
            credential_encrypted_storage_unlocked: true,
            credential_protected_data_prepared: true,
            device_protected_data_prepared: true,
        }
    }

    #[test]
    fn bind_storage_projection_preserves_exact_identity_and_generations() {
        let projection = projection();
        validate_application_storage_projection(&request(), &projection).unwrap();
        let wire = application_storage_to_wire(&projection).unwrap();
        assert_eq!(wire.uid, 1_001_234);
        assert_eq!(wire.userId, 10);
        assert_eq!(wire.packageGeneration, 9);
        assert_eq!(wire.storageGeneration, 12);
        assert_eq!(wire.dataDir, "/owner/ce/com.example");
        assert!(projection.package_system_app);
        assert!(projection.package_debuggable);
    }

    #[test]
    fn stale_start_or_noncanonical_owner_path_is_rejected() {
        let mut projection = projection();
        projection.start_seq -= 1;
        assert!(validate_application_storage_projection(&request(), &projection).is_err());

        projection = projection();
        projection.credential_protected_data_dir = "/owner/ce/../com.example".to_owned();
        projection.data_dir = projection.credential_protected_data_dir.clone();
        assert!(validate_application_storage_projection(&request(), &projection).is_err());
    }

    #[test]
    fn storage_projection_must_echo_raw_isolated_and_sdk_sandbox_facts() {
        let request = request();
        let mut projection = projection();
        projection.isolated = true;
        assert!(validate_application_storage_projection(&request, &projection).is_err());

        projection = projection();
        projection.sdk_sandbox = true;
        assert!(validate_application_storage_projection(&request, &projection).is_err());

        projection = projection();
        projection.isolated = true;
        projection.sdk_sandbox = true;
        assert!(validate_application_storage_projection(&request, &projection).is_err());
    }

    #[test]
    fn native_image_facts_must_match_launch_isa_and_verified_artifact() {
        let mut projection = projection();
        projection.package_selected_isa = "arm64".to_owned();
        assert!(validate_application_storage_projection(&request(), &projection).is_err());

        projection = projection();
        projection.package_native_image_path = "/data/app/com.example/image.so".to_owned();
        assert!(validate_application_storage_projection(&request(), &projection).is_err());

        projection = projection();
        projection.package_native_image_path = projection.package_native_runtime_path.clone();
        assert!(validate_application_storage_projection(&request(), &projection).is_err());

        projection = projection();
        projection.package_native_image_id = [0; 32];
        assert!(validate_application_storage_projection(&request(), &projection).is_err());
    }

    #[test]
    fn isolated_or_sdk_sandbox_process_cannot_receive_ordinary_package_app_data() {
        let mut request = request();
        request.process_uid = 1_099_001;
        request.isolated = true;
        let mut projection = projection();
        projection.process_uid = request.process_uid;
        projection.isolated = true;
        assert!(validate_application_storage_projection(&request, &projection).is_err());

        projection.app_data_allowed = false;
        projection.app_data_paths_verified = false;
        projection.data_dir.clear();
        projection.credential_protected_data_dir.clear();
        projection.device_protected_data_dir.clear();
        projection.credential_protected_data_prepared = false;
        projection.device_protected_data_prepared = false;
        validate_application_storage_projection(&request, &projection).unwrap();

        request.isolated = false;
        request.sdk_sandbox = true;
        projection.isolated = false;
        projection.sdk_sandbox = true;
        projection.app_data_allowed = true;
        assert!(validate_application_storage_projection(&request, &projection).is_err());
        projection.app_data_allowed = false;
        validate_application_storage_projection(&request, &projection).unwrap();
    }
}
