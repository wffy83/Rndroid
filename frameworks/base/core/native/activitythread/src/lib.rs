// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! Native application-process half of Android 14 `ActivityThread`.
//!
//! The app-process construction boundary starts libbinder before entering this owner. Binder
//! callbacks only validate typed payloads and enqueue work on the process' one unquittable main
//! Looper. Application, Service, and ServiceConnection callbacks are never invoked by Binder
//! pool threads.

#![allow(missing_docs)]


#[cfg(native_framework_libcore)]
use crate::native_binder_process_owner as native_binder_process;

#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[cfg(native_framework_libcore)]
use crate::{native_process_uid, native_trace_client};
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
const ACTIVITY_THREAD_LOG_TAG: &[u16] = &native_utf16::ascii_utf16(b"ActivityThread");
mod app_image_components;
#[cfg(target_os = "android")]
mod graphics_cache;
mod activity_client_record;
mod activity_configuration;
mod size_configuration_buckets;
mod activity_config_callback;
mod activity_idle;
mod activity_main_dispatcher;
mod activity_lifecycle;
mod activity_relaunch;
mod activity_launch;
mod activity_handle_launch;
mod activity_launch_item;
mod activity_transaction_actions;
mod activity_transaction_helper;
mod activity_transaction;
mod activity_transaction_executor;
mod activity_transaction_items;
mod activity_paused_listener;
mod application_publication;
pub(crate) use application_publication::declared_class_name as application_declared_class_name;
pub(crate) use application_publication::object_to_string as application_object_to_string;
mod backup_agent;
mod backup_agent_process_adapters;
mod content_provider_context;
mod content_resolver_scheduler;
mod configuration_controller;
pub use crate::native_application_thread_client::configuration_transport;
pub use crate::native_application_thread_client::launch_bundle_transport;
mod context_receiver_integration;
mod context_service_integration;
use crate::native_context_impl as context;
mod loaded_package;
mod loaded_package_resources;
mod managed_crash;
mod native_image;
pub mod native_library;
mod permission_controller_bind;
mod startup_error;
mod service_delivery;
mod receiver_delivery;
mod receiver_sources;
mod service_window_context;
mod activity_process_state;
mod network_policy;
#[cfg(target_os = "android")]
mod font_map;
pub use startup_error::ActivityThreadStartupError;

pub use backup_agent::{
    NativeBackupAgentLoadedPackage, NativeBackupAgentPackageAuthority,
    NativeBackupAgentProcessProjection, NativeBackupAgentRuntimeDependencies,
    NativeBackupAgentScheduleRequest,
};
pub use backup_agent_process_adapters::{
    ActivityThreadBackupAgentCallingIdentity, ActivityThreadBackupAgentProcessFailure,
};
pub use context::{
    ApplicationDataPaths, ApplicationStorageData, ContextFilesDirectoryFacts, ContextStorageKind,
    ContextStorageReceipt,
    EnsurePrivateDirectoryReceipt, EnsurePrivateDirectoryRequest, NativeApplicationContext,
    NativeContextActivityManager, NativeContextAppOpsManager, NativeAppOpsConstructionError,
    NativeContextAccountManager, NativeContextAlarmManager, NativeContextTetheringManager,
    NativeContextDevicePolicyManager,
    NativeContextAppWidgetManager,
    NativeContextBatteryManager, NativeContextDisplayManager, NativeContextPackageManager,
    NativeContextConnectivityManager, NativeContextNetworkInfo,
    NativeContextNetworkPolicyManager,
    NativeContextPermissionManager, NativeContextNotificationManager,
    NativeContextPowerManager, NativeContextRoleManager, NativeContextUiModeManager,
    NativeContextUserManager, NativeContextVirtualDeviceManager,
    NativeContextAppDataEffects,
    StrictModeVmOperations,
    PRIVATE_FILES_DIRECTORY_MODE,
};
pub use crate::native_context_impl::LocalContextAppDataEffects;
// Provider wire facts are translated at ActivityThread's installation boundary; ContextImpl
// consumes ApplicationInfo data paths without depending on the Content service adapter.
fn provider_data_paths(
    info: &crate::native_content_adapter::ContentProviderPublicationInfo,
    user_id: u32,
) -> ApplicationDataPaths {
    let app = &info.application_info;
    ApplicationDataPaths {
        package_name: info.package_name.clone(),
        uid: info.uid,
        user_id,
        package_generation: info.package_generation,
        data_dir: Some(PathBuf::from(&app.data_dir)),
        credential_protected_data_dir: app.credential_protected_data_dir.as_ref().map(PathBuf::from),
        device_protected_data_dir: app.device_protected_data_dir.as_ref().map(PathBuf::from),
        default_to_device_protected_storage: app.default_to_device_protected_storage,
    }
}
use managed_crash::{NativeActivityThreadExactCrash, NativeActivityThreadManagedCrashInput};

use binder::binder_impl::{Binder as RawBinder, IBinderInternal};
use binder::{
    BinderFeatures, DeathRecipient, ExceptionCode, IBinder, Interface, SpIBinder, Status,
    StatusCode, Strong,
};
use crate::native_activity_manager_framework_client::INativeActivityManager;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::INativeApplicationThread::{
    BnNativeApplicationThread, INativeApplicationThread,
};
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::INativeServiceConnection::{
    BnNativeServiceConnection, INativeServiceConnection,
};
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeBindApplicationData::NativeBindApplicationData as WireBindApplicationData;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeApplicationStorageData::NativeApplicationStorageData as WireApplicationStorageData;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeBroadcastDelivery::NativeBroadcastDelivery as WireBroadcastDelivery;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeBroadcastOptions::NativeBroadcastOptions as WireBroadcastOptions;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeBroadcastRequest::NativeBroadcastRequest as WireBroadcastRequest;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeBroadcastResult::NativeBroadcastResult as WireBroadcastResult;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeComponentName::NativeComponentName as WireComponentName;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeIntent::NativeIntent as WireIntent;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeReceiverInfo::NativeReceiverInfo as WireReceiverInfo;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeReceiverRegistration::NativeReceiverRegistration as WireReceiverRegistration;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeServiceBindingRequest::NativeServiceBindingRequest as WireServiceBindingRequest;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeServiceForegroundRequest::NativeServiceForegroundRequest as WireServiceForegroundRequest;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeServiceInfo::NativeServiceInfo as WireServiceInfo;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeServiceRequest::NativeServiceRequest as WireServiceRequest;
use native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeServiceStartArgs::NativeServiceStartArgs as WireServiceStartArgs;
use native_backup_agent_aidl::aidl::com::android::server::backup::nativeagent::INativeBackupAgentConnectionCallback::INativeBackupAgentConnectionCallback;
use native_backup_agent_aidl::aidl::com::android::server::backup::nativeagent::NativeBackupAgentBindRequest::NativeBackupAgentBindRequest as WireBackupAgentBindRequest;
use crate::native_application_thread_client::{
    ApplicationClassInfo,
    bound_package_from_aidl, component_from_aidl, component_to_aidl, intent_filter_to_aidl,
    intent_from_aidl, intent_to_aidl, provider_bind_batch_from_aidl,
    ProviderBindBatchWireError,
};
use native_handler_runtime::Executor;
use native_binder_process::{BinderProcess, BinderTransactionContext};
use crate::native_content_adapter::{
    connect_content_provider_lifecycle_transactions,
    connect_content_provider_publication_transactions, export_content_provider,
    ContentProviderAcquireResult, ContentProviderBinderAdapter,
    ContentProviderLifecycleBinderClient, ContentProviderLifecycleClientTransactions,
    ContentProviderPublicationBinderClient, ContentProviderPublicationClientTransactions,
    ContentProviderPublicationInfo, INativeContentProviderConnection,
    INativeExternalProviderToken, LocalContentProviderAcquireResult,
    NativeAcquiredExternalProviderWire, NativeContentProviderAcquireResultWire,
    NativeContentProviderInfoWireCodec, NativePublishedContentProviderWire,
    PublishedContentProviderBinder,
};
use native_content_aidl::aidl::android::content::nativecontent::INativeContentProvider::INativeContentProvider;
use native_content_aidl::aidl::android::content::nativecontent::NativeContentProviderInfo::NativeContentProviderInfo as WireContentProviderInfo;
use crate::native_content_runtime::{
    AcquiredExternalProvider, AcquiredProvider, ContentAttribution, ContentError,
    NativeContentResolver, ContentProviderConnection,
    ContentProviderEndpoint, ContentProviderLifecycleAuthority, ExternalProviderToken,
    ProviderDeathAuthority, ProviderDeathRegistration, ProviderReference,
};
use native_handler_runtime::{
    CallbackToken, Handler, HandlerExecutor, Looper, LooperError, MessageOptions, TypedEventDispatcher,
    LocalTypedHandler as TypedHandler,
};
use crate::native_intent::{ComponentName, Intent, IntentFilter};
use crate::native_app_compat_callbacks::install_app_compat_callbacks;
use native_compatibility_client::is_change_enabled;
use crate::native_runtimeinit_managed_crash::RuntimeInitManagedCrashReport;
use crate::native_zip_path_validator_abi as zip_path_validator;
use self::native_image::{NativeAppImageHandle, NativeAppImageIdentity, PlatformNativeAppImageHost};
pub use self::native_image::NativeSettingsProviderImage;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

const SERVICE_DONE_EXECUTING_ANON: i32 = 0;
const SERVICE_DONE_EXECUTING_START: i32 = 1;
const SERVICE_DONE_EXECUTING_STOP: i32 = 2;
const START_TASK_REMOVED_COMPLETE: i32 = 1_000;
const FOREGROUND_SERVICE_TYPE_MANIFEST: i32 = -1;
const AID_SYSTEM: u32 = 1_000;
const ANDROID_USER_RANGE: u32 = 100_000;
const SETTINGS_PROVIDER_PACKAGE: &str = "com.android.providers.settings";
const SETTINGS_PROVIDER_CLASS: &str = "com.android.providers.settings.SettingsProvider";
const SETTINGS_PROVIDER_AUTHORITY: &str = "settings";
const ICONS_PROVIDER_PACKAGE: &str = "android";
const ICONS_PROVIDER_CLASS: &str = "com.android.server.textclassifier.IconsContentProvider";
const ICONS_PROVIDER_AUTHORITY: &str = "com.android.textclassifier.icons";
const VALIDATE_ZIP_PATH_FOR_PATH_TRAVERSAL: i64 = 242_716_250;

extern "C" {
    fn native_safe_zip_path_validator_install();
}

#[cfg(target_os = "android")]
extern "C" {
    // Existing bionic entry used by ActivityThread's original nInit JNI implementation.
    fn android_mallopt(opcode: i32, arg: *mut std::ffi::c_void, arg_size: usize) -> bool;
}

/// Returns the action of the manifest broadcast currently executing on this OS thread.
///
/// This is ActivityThread's narrow Native equivalent of `getIntentBeingBroadcast()` for the only
/// field consumed by StrictMode. It does not manufacture a broadcast when no callback is active.
pub fn current_broadcast_intent_action() -> Option<String> {
    crate::native_activity_thread_broadcast_context_client::current_action()
}

struct CurrentBroadcastIntentActionGuard;

impl CurrentBroadcastIntentActionGuard {
    fn enter(action: Option<String>) -> Self {
        crate::native_activity_thread_broadcast_context_client::set_current_action(action.as_deref());
        Self
    }
}

fn clear_current_broadcast_intent_action() {
    // ActivityThread.handleReceiver clears rather than restores a predecessor after onReceive.
    // The exact native crash sink uses the same operation before entering RuntimeInit's
    // non-returning report/kill path, where this guard would otherwise never be dropped.
    crate::native_activity_thread_broadcast_context_client::set_current_action(None);
}

impl Drop for CurrentBroadcastIntentActionGuard {
    fn drop(&mut self) {
        clear_current_broadcast_intent_action();
    }
}

pub const STOP_FOREGROUND_REMOVE: u32 = 1 << 0;
pub const STOP_FOREGROUND_DETACH: u32 = 1 << 1;

extern "C" {
    fn getpid() -> i32;
    fn getuid() -> u32;
    fn _exit(status: i32) -> !;
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn arc_data_ptr_eq<T: ?Sized>(left: &Arc<T>, right: &Arc<T>) -> bool {
    std::ptr::eq(
        Arc::as_ptr(left) as *const (),
        Arc::as_ptr(right) as *const (),
    )
}

fn illegal_state(message: impl AsRef<str>) -> Status {
    Status::new_exception_str(ExceptionCode::ILLEGAL_STATE, Some(message.as_ref()))
}

fn terminate_after_fatal() -> ! {
    unsafe {
        // The actual Process owner performs its log-before-signal sequence. This existing
        // terminal carrier is NOT yet RuntimeInit's complete finally block: Runtime.exit may
        // return or throw, and cannot be replaced by _exit or forced into this ->! contract.
        // Keep that exit-protocol gap explicit until the uncaught return carrier is paired.
        crate::native_process_signal_client::kill_process(getpid());
        _exit(10)
    }
}

fn fatal(stage: &str, message: impl fmt::Display) -> ! {
    let thread = std::thread::current();
    let thread_name = thread.name().unwrap_or("main");
    // A launched app has no `log` facade logger before its first bind. The original
    // RuntimeInit.LoggingHandler writes to LOG_ID_CRASH before killing the process;
    // dropping this line hides every startup failure behind an unexplained SIGKILL.
    crate::native_log_output::error(4 /* LOG_ID_CRASH */, "AndroidRuntime", &format!(
        "FATAL EXCEPTION: {thread_name}\nPID: {}\n{stage}: {message}", unsafe { getpid() }
    ));
    // Every current caller has only a local string/internal construction failure. It has no
    // original Throwable projection, so reporting it as ParcelableCrashInfo would be fabricated.
    terminate_after_fatal()
}

// This is only the terminal Looper callback path. The original CF remains the
// outer source/code root through printing AND release of its independent lease.
fn fatal_looper_callback(stage: &str, failure: native_handler_runtime::CallbackFailure) -> ! {
    // ActivityThread.main: a failure escaping Looper.loop() leaves main() and reaches
    // Thread.dispatchUncaughtException, i.e. RuntimeInit's LoggingHandler and then
    // KillApplicationHandler, which reports handleApplicationCrash before killing the process.
    if native_thread_client::default_uncaught_handler_name().is_some() {
        unsafe { native_thread_client::report_uncaught(failure.clone().into_uncaught()); }
        // KillApplicationHandler's finally exits; its already-closing return falls through here.
        drop(failure);
        terminate_after_fatal()
    }
    let thread = std::thread::current();
    let thread_name = thread.name().unwrap_or("main");
    let header = format!("FATAL EXCEPTION: {thread_name}\nPID: {}\n{stage}", unsafe { getpid() });
    let original = failure.clone().into_uncaught();
    if !original.readout.context.is_null() {
        let tag: Vec<u16> = "AndroidRuntime".to_utf16_vec();
        let text: Vec<u16> = header.to_utf16_vec();
        // Use the producer's readout.context, not the possibly different owning
        // payload. The same original Throwable supplies cause/suppressed/stack.
        if let Err(completion) = unsafe {
            crate::native_log_output::write_exception_utf16(4, 6, &tag, &text, original.readout)
        } {
            // Thread's pre-handler may fail without replacing the original fatal.
            // Retain/release the complete output/formatter outcome, including any
            // suppressed failures, before releasing the original printing lease.
            let secondary = crate::native_log_wtf::LogPrintFailure::from(completion);
            crate::native_log_output::error(4, "AndroidRuntime", &format!(
                "{header}: {failure}\nOriginal Throwable print incomplete: {secondary}"));
            drop(secondary);
        }
    } else if let Some(print) = original.print_stack {
        let tag = "AndroidRuntime".to_utf16_vec();
        let text = format!("{header}: {failure}").to_utf16_vec();
        if let Err(completion) = unsafe {
            crate::native_log_output::printlns_native_with(4, 6, Some(&tag), Some(&text),
                |target| print(original.error.payload, target))
        } {
            let secondary = crate::native_log_wtf::LogPrintFailure::from(completion);
            crate::native_log_output::error(4, "AndroidRuntime", &format!(
                "{header}: {failure}\nNative origin print incomplete: {secondary}"));
        }
    } else {
        crate::native_log_output::error(4, "AndroidRuntime", &format!("{header}: {failure}"));
        crate::native_handler_runtime_owner::log_terminal_failure_native_stack("main Looper callback",
            |line| crate::native_log_output::error(4, "AndroidRuntime", line));
    }
    unsafe { original.release(); }
    // failure still owns its complete source until the existing terminal path;
    // no new CrashInfo/reporting/Runtime.exit policy or extra early root drop.
    terminate_after_fatal()
}

/// Terminates an uncaught native component callback failure through ActivityThread's existing
/// terminal path. This is not a fabricated ParcelableCrashInfo/managed exception projection.
pub fn terminate_after_native_callback_failure(stage: &str, detail: &str) -> ! {
    fatal(stage, detail)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum NativeInstrumentationDecision {
    Declined,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum NativeProfilerState {
    /// Null before handleBindApplication and in ActivityThread.attach(true).
    Absent,
    /// The current bind carrier contains no `ProfilerInfo`; API-34's concrete `Profiler` exists
    /// but `stopProfiling()` is a no-op in this state.
    Inactive,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum NativeInstrumentationState {
    AwaitingBind,
    /// API-34's `new Instrumentation().onException(...)` implementation returns false.
    FrameworkDefault,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct NativeCrashRuntimeBinding {
    user_id: u32,
    uid: u32,
}

struct NativeActivityThreadCrashRuntime {
    profiler: Mutex<NativeProfilerState>,
    instrumentation: Mutex<NativeInstrumentationState>,
    binding: Mutex<Option<NativeCrashRuntimeBinding>>,
}

impl NativeActivityThreadCrashRuntime {
    fn new() -> Self {
        Self {
            profiler: Mutex::new(NativeProfilerState::Absent),
            instrumentation: Mutex::new(NativeInstrumentationState::AwaitingBind),
            binding: Mutex::new(None),
        }
    }

    fn for_system_process() -> Self {
        let uid = unsafe { getuid() };
        Self {
            profiler: Mutex::new(NativeProfilerState::Absent),
            instrumentation: Mutex::new(NativeInstrumentationState::FrameworkDefault),
            binding: Mutex::new(Some(NativeCrashRuntimeBinding { user_id: uid / ANDROID_USER_RANGE, uid })),
        }
    }

    /// Installs default Instrumentation's image ingress binding before component callbacks.
    /// The validated carrier has no instrumentationName image tuple; mProfiler's separate
    /// construction belongs immediately after mBoundApplication, not to this image validation.
    fn bind_default_instrumentation(
        &self,
        origin: &app_image_components::NativeImageCrashOrigin,
    ) -> Result<(), String> {
        origin.revalidate()?;
        let image = origin.image_identity();
        let mut binding = lock_unpoisoned(&self.binding);
        if binding.is_some() {
            return Err("ActivityThread crash runtime was bound more than once".to_owned());
        }
        *binding = Some(NativeCrashRuntimeBinding {
            user_id: image.user_id,
            uid: image.uid,
        });
        *lock_unpoisoned(&self.instrumentation) = NativeInstrumentationState::FrameworkDefault;
        Ok(())
    }

    fn validate_bound_producer(
        &self,
        origin: &app_image_components::NativeImageCrashOrigin,
    ) -> Result<(), String> {
        origin.revalidate()?;
        let bound = lock_unpoisoned(&self.binding)
            .clone()
            .ok_or_else(|| "component exception arrived before crash runtime bind".to_owned())?;
        let image = origin.image_identity();
        // A shared-UID process may host another generation-bound package image. Instrumentation
        // remains process-wide, so only the process user/UID must agree with the primary bind;
        // each producer's own package/image generation was revalidated above.
        if image.user_id != bound.user_id || image.uid != bound.uid {
            return Err(
                "component crash producer does not belong to the bound process UID".to_owned(),
            );
        }
        Ok(())
    }

    fn instrumentation_on_exception(
        &self,
        origin: &app_image_components::NativeImageCrashOrigin,
        target: app_image_components::NativeImageExceptionTarget,
        _crash: &native_image::NativeAppImageParcelableCrashInfo,
    ) -> Result<NativeInstrumentationDecision, String> {
        self.validate_bound_producer(origin)?;
        if target == app_image_components::NativeImageExceptionTarget::DirectUncaught {
            // ActivityThread's ComponentCallbacks low/trim paths have no Instrumentation catch;
            // their exception proceeds directly to RuntimeInit.
            return Ok(NativeInstrumentationDecision::Declined);
        }
        match &*lock_unpoisoned(&self.instrumentation) {
            NativeInstrumentationState::FrameworkDefault => {
                Ok(NativeInstrumentationDecision::Declined)
            }
            NativeInstrumentationState::AwaitingBind => {
                Err("Instrumentation.onException called before bind initialization".to_owned())
            }
        }
    }

    fn stop_profiling(&self) {
        // ActivityThread.java6411/Profiler.java984: null or !profiling does nothing, including
        // before bind. Do not introduce a 'Stopped' transition or an image-authorization gate.
        // Active ProfilerInfo/trace flushing is not represented by the current bind carrier.
        match &*lock_unpoisoned(&self.profiler) {
            NativeProfilerState::Absent | NativeProfilerState::Inactive => {}
        }
    }
}

fn fatal_after_exact_uncaught_crash(
    crash_input: NativeActivityThreadManagedCrashInput,
    _stage: &str,
    crash_info: native_image::NativeAppImageParcelableCrashInfo,
) -> ! {
    // Thread.dispatchUncaughtException suppresses pre-handler failures, then still reaches
    // KillApplicationHandler. Logging branch/count belong to RuntimeInit, not ActivityThread.
    let _ = crash_input.log_captured_crash(&crash_info.stack_trace);
    let Some(report) = crash_input.begin_uncaught_crash() else {
        terminate_after_fatal()
    };
    // KillApplicationHandler reads the actual process-current ActivityThread only after its
    // mCrashing guard. The image's own authorization already happened at ingress, not here.
    crash_input.stop_current_profiling();
    // RuntimeInit selects ActivityManager and mApplicationObject before constructing the
    // report, retaining both across the constructor rather than looking them up afterwards.
    match report.report_with(|| {
        NativeActivityThreadExactCrash::from_native_app_image_exact_crash(crash_info)
            .map(NativeActivityThreadExactCrash::into_crash_info)
    }) {
        Err(error) => crash_input.log_reporting_failure(&error),
        Ok(RuntimeInitManagedCrashReport::Failed(error)) if !error.is_dead_object() => {
            // RuntimeInit's outer handler logs non-DeadObject reporting failures and still enters
            // its finally termination path. A dead activity service is intentionally ignored.
            crash_input.log_reporting_failure(&error);
        }
        Ok(RuntimeInitManagedCrashReport::Reported | RuntimeInitManagedCrashReport::Failed(_)) => {}
    }
    // This runs for every report outcome, including RuntimeInit's re-entrancy guard and all
    // synchronous Binder/remote failures, matching KillApplicationHandler's finally block.
    terminate_after_fatal()
}

/// The app-image V2 response adapter for ActivityThread's already-complete exact-crash ingress.
///
/// It owns no exception state or transport: a package image has already supplied the complete
/// V2-decoded raw UTF-16 projection, which RuntimeInit validates before this adapter invokes the
/// exact report-before-final-kill consumer.
struct NativeActivityThreadImageCrashSink {
    main_handler: Handler,
    crash_input: NativeActivityThreadManagedCrashInput,
    crash_runtime: Arc<NativeActivityThreadCrashRuntime>,
}

impl app_image_components::NativeImageUncaughtCrashSink for NativeActivityThreadImageCrashSink {
    fn fatal_after_exact_uncaught_crash(
        &self,
        origin: &app_image_components::NativeImageCrashOrigin,
        target: app_image_components::NativeImageExceptionTarget,
        stage: &'static str,
        crash_info: native_image::NativeAppImageParcelableCrashInfo,
    ) -> ! {
        if !self.main_handler.is_current_thread() {
            fatal(
                stage,
                "Native application image exact crash outcome arrived off the ActivityThread main Looper",
            );
        }
        match self
            .crash_runtime
            .instrumentation_on_exception(origin, target, &crash_info)
            .unwrap_or_else(|error| fatal(stage, error))
        {
            NativeInstrumentationDecision::Declined => {}
        }
        fatal_after_exact_uncaught_crash(
            self.crash_input, stage, crash_info,
        )
    }
}

/// ActivityThread exists before ActivityManagerService in system_server, but launched app
/// processes attach to an already-published AMS. Keep one endpoint shape while preserving both
/// AOSP construction orders; the system process may attach the endpoint exactly once before
/// `setSystemProcess`, and no component callback may observe an unattached endpoint.
#[derive(Clone, Default)]
struct ActivityManagerConnection {
    endpoint: Arc<Mutex<Option<Strong<dyn INativeActivityManager>>>>,
}

mod context_broadcast_integration;

impl ActivityManagerConnection {
    fn attach(&self, endpoint: Strong<dyn INativeActivityManager>) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.endpoint);
        if slot.is_some() {
            return Err(
                "ActivityThread ActivityManager endpoint was attached more than once".to_owned(),
            );
        }
        *slot = Some(endpoint);
        Ok(())
    }

    fn ensure_attached(&self, operation: &str) -> Result<(), String> {
        if lock_unpoisoned(&self.endpoint).is_some() {
            Ok(())
        } else {
            Err(format!(
                "{operation} requires the ActivityManager typed extension"
            ))
        }
    }

    fn attached_endpoint(
        &self,
        operation: &str,
    ) -> Result<Strong<dyn INativeActivityManager>, String> {
        lock_unpoisoned(&self.endpoint)
            .clone()
            .ok_or_else(|| format!("{operation} requires the ActivityManager typed extension"))
    }

    fn require(&self, operation: &str) -> Strong<dyn INativeActivityManager> {
        lock_unpoisoned(&self.endpoint).clone().unwrap_or_else(|| {
            fatal(
                operation,
                "ActivityManager callback endpoint is not attached",
            )
        })
    }
}

/// D05 is constructed after `ActivityThread.systemMain()` in system_server. Keep that AOSP
/// ordering without manufacturing app-process Provider authorities during early boot. Launched
/// applications use the same write-once attachment before `attachApplication`; the system process
/// attaches later after AMS exists.
#[derive(Clone, Default)]
struct ContentProviderRuntimeConnection {
    dependencies: Arc<Mutex<Option<NativeContentProviderRuntimeDependencies>>>,
}

impl ContentProviderRuntimeConnection {
    fn attach(&self, dependencies: NativeContentProviderRuntimeDependencies) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.dependencies);
        if slot.is_some() {
            return Err(
                "ActivityThread ContentProvider runtime was attached more than once".to_owned(),
            );
        }
        *slot = Some(dependencies);
        Ok(())
    }

    fn require(&self, operation: &str) -> Result<NativeContentProviderRuntimeDependencies, String> {
        lock_unpoisoned(&self.dependencies).clone().ok_or_else(|| {
            format!("{operation} requires the D05 ContentProvider runtime before it is attached")
        })
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BindApplicationData {
    #[cfg(target_os = "android")]
    serialized_system_font_map: Option<font_map::BindFontMap>,
    content_capture_options: Option<crate::native_content_capture_options::ContentCaptureOptionsValue>,
    configuration: configuration_transport::BindConfiguration,
    // Original generated AppBindData.appInfo.flags, not NetworkSecurity's old raw setting flags.
    application_info_flags: u32,
    // Named projection of ApplicationInfo.isOnBackInvokedCallbackEnabled from the
    // same bind snapshot; this is not a partial privateFlagsExt bitmask.
    application_on_back_invoked_callback_enabled: bool,
    // Original ApplicationInfo.isProfileable from this same Package bind snapshot.
    application_is_profileable: bool,
    network_security: crate::native_network_security_config::ApplicationInfo,
    application_classes: ApplicationClassInfo,
    pub process_name: String,
    pub package_name: String,
    pub uid: u32,
    pub user_id: u32,
    pub target_sdk_version: i32,
    /// Exact Package-owned `ApplicationInfo.FLAG_SYSTEM` fact for this bind's Package generation.
    /// StrictMode may consume it with `package_name`; ActivityThread never derives it from either
    /// the package name or a code path.
    pub is_system_app: bool,
    /// Exact Package-owned `ApplicationInfo.FLAG_DEBUGGABLE` fact for this bind's Package
    /// generation. ActivityThread never derives it from process flags, UID, paths, or build type.
    pub is_debuggable: bool,
    pub disabled_compat_changes: Vec<i64>,
    pub persistent: bool,
    pub isolated: bool,
    pub sdk_sandbox: bool,
    /// Actual AMS bind fact for a process launched in the restricted full-backup/full-restore
    /// environment. Backup requests cannot set or revise this after bindApplication.
    pub restricted_backup_mode: bool,
    pub storage: ApplicationStorageData,
    /// Exact generation-bound AMS/Package batch carried by this bindApplication transaction.
    /// An explicit empty batch is valid; absence is not.
    pub content_providers: ContentProviderBindBatch,
    /// Exact private owner Binders accepted only for PermissionController. ActivityThread removes
    /// this from the retained bound snapshot and gives it once to Application construction.
    permission_controller_binders: Option<permission_controller_bind::PermissionControllerBinders>,
    /// Complete Package/Storage facts retained only by ActivityThread's process-local registry.
    ///
    /// This stays private so neither app_process nor an Application can replace the immutable
    /// transaction projection after the owner-specific Binder decoder accepted it.
    bound_loaded_package: loaded_package::LoadedPackageFacts,
    /// Same-generation Package ApplicationInfo assets for initial LoadedApk.getAssets.
    bound_resource_assets: native_framework_resources::PackageResourcesAssetFacts,
    bound_base_configuration_split_indices: Option<Vec<usize>>,
    /// Same original generated bind ApplicationInfo retained by Service Context fallback.
    bound_application_info: context::EmbeddedResourceApplicationInfo,
    /// The authoritative image identity carried by Package/AMS for this launched process.
    /// Framework-loaded system-process state uses a separate public installation carrier.
    bound_code: NativeAppImageIdentity,
}

/// Package facts used by `installSystemApplicationInfo` in system_server.
///
/// API 34 updates the already framework-loaded `android` LoadedApk. It does not perform an
/// application-process bind or create a package class loader, so this carrier intentionally has
/// no selected ISA, application-image path, image ID, or Storage/AppData receipt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SystemApplicationInfo {
    pub package_name: String,
    pub uid: u32,
    pub user_id: u32,
    pub package_generation: u64,
    pub target_sdk_version: i32,
    /// Original same-generation ApplicationInfo fields installed into LoadedApk.
    pub application_flags: u32,
    pub application_on_back_invoked_callback_enabled: bool,
    pub application_process_name: String,
    pub is_debuggable: bool,
    pub shared_uid: bool,
    pub base_code_path: PathBuf,
    pub split_code_paths: BTreeMap<String, PathBuf>,
    /// Original ApplicationInfo.sharedLibraryFiles from the accepted Package generation.
    pub shared_library_files: Vec<String>,
    /// Authoritative executable path for the already-running system process.
    pub native_runtime_path: PathBuf,
}

impl SystemApplicationInfo {
    fn validate(&self) -> Result<(), String> {
        if self.package_name != "android"
            || self.uid != AID_SYSTEM
            || self.user_id != 0
            || self.package_generation == 0
            || self.target_sdk_version < 0
        {
            return Err("invalid Android system application Package identity".to_owned());
        }
        if !canonical_absolute_path(&self.base_code_path)
            || !canonical_absolute_path(&self.native_runtime_path)
            || self.split_code_paths.iter().any(|(name, path)| {
                name.is_empty() || !canonical_absolute_path(path) || path == &self.base_code_path
            })
        {
            return Err("invalid Android system application code/runtime paths".to_owned());
        }
        let mut paths = BTreeSet::new();
        paths.insert(self.base_code_path.clone());
        if self
            .split_code_paths
            .values()
            .any(|path| !paths.insert(path.clone()))
        {
            return Err("duplicated Android system application code path".to_owned());
        }
        Ok(())
    }

}

fn canonical_absolute_path(path: &Path) -> bool {
    let mut components = path.components();
    matches!(components.next(), Some(Component::RootDir))
        && components.all(|component| matches!(component, Component::Normal(_)))
}

/// ActivityThread form of AMS's generation-bound `ContentProviderBindBatch`.
///
/// The cross-owner wire maps the fields mechanically. ActivityThread must never re-query Package
/// or derive a replacement generation after this carrier has been accepted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentProviderBindBatch {
    pub process_generation: u64,
    pub package_generation: u64,
    pub providers: Vec<ContentProviderPublicationInfo>,
}

/// Immutable identity supplied by the no-Zygote process constructor.
///
/// ActivityManager owns the corresponding `bindApplication` data.  Keeping both copies until the
/// main Handler consumes that callback closes the same start-sequence/UID boundary that Zygote
/// specialization provides: an executable installed for one package cannot silently accept a
/// bind intended for another process or for stale launch parameters.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExpectedProcessIdentity {
    pub process_name: String,
    pub package_name: String,
    pub uid: u32,
    pub user_id: u32,
    pub target_sdk_version: i32,
    pub persistent: bool,
    pub isolated: bool,
    pub sdk_sandbox: bool,
}

impl ExpectedProcessIdentity {
    fn validate(&self) -> Result<(), String> {
        validate_process_identity(
            &self.process_name,
            &self.package_name,
            self.uid,
            self.user_id,
            self.target_sdk_version,
        )
    }

    fn validate_bind(&self, data: &BindApplicationData) -> Result<(), String> {
        let actual = Self {
            process_name: data.process_name.clone(),
            package_name: data.package_name.clone(),
            uid: data.uid,
            user_id: data.user_id,
            target_sdk_version: data.target_sdk_version,
            persistent: data.persistent,
            isolated: data.isolated,
            sdk_sandbox: data.sdk_sandbox,
        };
        if actual == *self {
            Ok(())
        } else {
            Err(format!(
                "ActivityManager bind identity {actual:?} does not match launcher identity {self:?}"
            ))
        }
    }
}

fn validate_process_identity(
    process_name: &str,
    package_name: &str,
    uid: u32,
    user_id: u32,
    target_sdk_version: i32,
) -> Result<(), String> {
    if process_name.is_empty() || package_name.is_empty() {
        return Err("application process and package names must not be empty".to_owned());
    }
    if uid < AID_SYSTEM {
        return Err(format!("application UID {uid} is below AID_SYSTEM"));
    }
    let derived_user_id = uid / ANDROID_USER_RANGE;
    if user_id != derived_user_id {
        return Err(format!(
            "application user {user_id} does not match UID {uid} user {derived_user_id}"
        ));
    }
    if target_sdk_version < 0 {
        return Err(format!(
            "negative application target SDK {target_sdk_version}"
        ));
    }
    Ok(())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ServiceInfo {
    pub network_security: crate::native_network_security_config::ApplicationInfo,
    pub application_classes: ApplicationClassInfo,
    // Original ServiceInfo.applicationInfo, retained independently of the bound package.
    loaded_package: loaded_package::LoadedPackageFacts,
    native_image: Option<NativeAppImageIdentity>,
    resource_assets: native_framework_resources::PackageResourcesAssetFacts,
    base_configuration_split_indices: Option<Vec<usize>>,
    pub is_system_app: bool,
    pub is_debuggable: bool,
    pub component: ComponentName,
    pub package_name: String,
    pub defining_uid: u32,
    pub process_name: String,
    pub target_sdk_version: i32,
    pub service_flags: u32,
    pub foreground_service_type: u32,
    pub permission: Option<String>,
    pub exported: bool,
    pub instant_app: bool,
    pub persistent: bool,
}

/// Context attached to one Native Service before `on_create`, retaining its unforgeable AMS token.
#[derive(Clone)]
pub struct NativeServiceContext {
    manager: Strong<dyn INativeActivityManager>,
    service_token: Arc<Mutex<Option<SpIBinder>>>,
    component: ComponentName,
    application_context: NativeApplicationContext,
    // Service/ContextWrapper.mBase is unset throughout instantiateService. Clones handed to
    // the image retain this one attachment slot, not the Application's Context-local caches.
    base_context: Arc<Mutex<Option<Arc<NativeApplicationContext>>>>,
    foreground_trace_title: Arc<Mutex<Option<String>>>,
    identity_hash_code: Arc<AtomicI32>,
}

impl NativeServiceContext {
    /// The bound package's general non-UI Application Context/LoadedApk data view.
    pub fn application_context(&self) -> NativeApplicationContext {
        self.application_context.clone()
    }

    /// ContextWrapper.getBaseContext: null before the post-constructor attachment point.
    /// This is distinct from getApplicationContext and retains this Service's Context caches.
    pub fn base_context(&self) -> Option<NativeApplicationContext> {
        lock_unpoisoned(&self.base_context).as_ref().map(|base| base.as_ref().clone())
    }

    /// Original Service.startForeground on the reached typed Notification owner. The outgoing
    /// same-version Binder value is captured at this call, after the image's argument evaluation.
    pub fn start_foreground_notification(
        &self, notification_id: i32, notification: &crate::native_notification::NotificationLease,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.set_foreground(notification_id, Some(notification), 0,
            FOREGROUND_SERVICE_TYPE_MANIFEST)
    }

    /// Original three-argument Service.startForeground, with an explicitly selected type.
    pub fn start_foreground_notification_with_type(
        &self, notification_id: i32, notification: &crate::native_notification::NotificationLease,
        foreground_service_type: i32,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.set_foreground(notification_id, Some(notification), 0, foreground_service_type)
    }

    /// Service.stopForeground(flags).
    pub fn stop_foreground(&self, flags: u32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.set_foreground(0, None, flags, 0)
    }

    fn set_foreground(
        &self,
        notification_id: i32,
        notification: Option<&crate::native_notification::NotificationLease>,
        flags: u32,
        foreground_service_type: i32,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        let result = self.manager
            .r#setServiceForeground(&WireServiceForegroundRequest {
                component: component_to_aidl(&self.component),
                serviceToken: lock_unpoisoned(&self.service_token).clone(),
                notificationId: notification_id,
                notificationPayload: notification.map(|value| value.to_native_value()
                    .map_err(|error| native_binder_death::failure::status_to_callback_failure(
                        error.into_binder_status()))).transpose()?,
                flags: flags as i32,
                foregroundServiceType: foreground_service_type,
            });
        match result {
            Err(status) if native_binder_death::is_remote_aidl_exception_status(&status) =>
                return Ok(()), // Original Service catches RemoteException only.
            Err(status) => return Err(native_binder_death::failure::status_to_callback_failure(status)),
            Ok(()) => {}
        }
        let mut title = lock_unpoisoned(&self.foreground_trace_title);
        if notification.is_some() {
            if let Some(current_title) = title.as_deref() {
                if native_trace_client::is_tag_enabled(native_trace_client::TAG_ACTIVITY_MANAGER) {
                    const TRACK: &[u16] = &native_utf16::ascii_utf16(b"FGS");
                    let mut buffer = [0; 64];
                    let name = native_utf16::encode_utf16_in(current_title, &mut buffer);
                    native_trace_client::instant_for_track_utf16(native_trace_client::TAG_ACTIVITY_MANAGER,
                        Some(TRACK), Some(&name));
                }
            } else {
                let name = format!("comp={} type={:x}", self.component.to_short_string(),
                    foreground_service_type as u32);
                *title = Some(name);
                native_trace_client::async_trace_for_track_begin(native_trace_client::TAG_ACTIVITY_MANAGER,
                    Some("FGS"), title.as_deref(), self.identity_hash_code.load(Ordering::Relaxed));
            }
        } else if title.is_some() {
            native_trace_client::async_trace_for_track_end(native_trace_client::TAG_ACTIVITY_MANAGER,
                Some("FGS"), self.identity_hash_code.load(Ordering::Relaxed));
            *title = None;
        }
        Ok(())
    }

    fn detach_and_clean_up(&self) {
        // Service.detachAndCleanUp commits mToken=null before its trace cleanup.
        let previous = lock_unpoisoned(&self.service_token).take();
        drop(previous);
        let mut title = lock_unpoisoned(&self.foreground_trace_title);
        if title.is_some() {
            native_trace_client::async_trace_for_track_end(native_trace_client::TAG_ACTIVITY_MANAGER,
                Some("FGS"), self.identity_hash_code.load(Ordering::Relaxed));
            *title = None;
        }
    }
}

pub type ServiceStartArgs = crate::native_service_lifecycle::ServiceStartArgs<Intent>;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct BroadcastResult {
    pub code: i32,
    pub data: Option<String>,
    pub payload: Vec<u8>,
    pub abort: bool,
}

#[derive(Clone, Debug)]
pub struct ReceiverRegistrationSpec {
    pub filter: IntentFilter,
    pub package_name: String,
    pub feature_id: Option<String>,
    pub receiver_id: Option<String>,
    pub required_permission: Option<String>,
    pub user_id: i32,
    pub flags: u32,
}

#[derive(Clone, Debug)]
pub struct StartServiceRequest {
    pub intent: Intent,
    pub owner_payload: Vec<u8>,
    pub calling_package: String,
    pub calling_feature_id: Option<String>,
    pub user_id: i32,
    pub require_foreground: bool,
}

#[derive(Clone, Debug)]
pub struct StopServiceRequest {
    pub intent: Intent,
    pub calling_package: String,
    pub user_id: i32,
}

#[derive(Clone, Debug)]
pub struct BindServiceRequest {
    pub intent: Intent,
    pub user_id: i32,
    pub flags: u64,
    pub instance_name: Option<String>,
}

/// Context binding failure categories. ManagedServices catches SecurityException only;
/// stringifying the Binder result at this boundary would change its partial-state behavior.
#[derive(Debug)]
pub enum ContextBindError {
    Local(String),
    IllegalArgument(String),
    Security(String),
    Binder(binder::Status),
}
impl ContextBindError {
    pub fn is_security(&self) -> bool {
        matches!(self, Self::Security(_)) || matches!(self, Self::Binder(status)
            if status.exception_code() == binder::ExceptionCode::SECURITY)
    }

    /// Propagates a Context exception through Handler without erasing Binder's original
    /// captured operations. Incomplete local/NDK producers retain their actual error, not
    /// an inferred exception class or a replacement capture at this adapter.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::Binder(status) => match native_binder_death::proxy::into_uncaught_exception(status) {
                Ok(original) => unsafe { native_handler_runtime::CallbackFailure::from_uncaught(original) },
                Err(status) => native_handler_runtime::CallbackFailure::new(Self::Binder(status)),
            },
            error => native_handler_runtime::CallbackFailure::new(error),
        }
    }
}
impl std::fmt::Display for ContextBindError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Local(message) | Self::IllegalArgument(message) | Self::Security(message) => f.write_str(message),
            Self::Binder(status) => write!(f, "bindService failed: {status:?}"),
        }
    }
}
impl std::error::Error for ContextBindError {}

/// The two Context.unbindService failure branches; callers must not treat a Binder failure
/// as LoadedApk's not-registered IllegalArgumentException.
#[derive(Debug)]
pub enum ContextUnbindError {
    /// LoadedApk rejected the registration lookup before any AMS call.
    IllegalArgument(String),
    /// The real AMS call failed after the local dispatcher had been forgotten.
    Binder(binder::Status),
}

impl std::fmt::Display for ContextUnbindError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::IllegalArgument(message) => formatter.write_str(message),
            Self::Binder(status) => write!(formatter, "unbindService failed: {status:?}"),
        }
    }
}

impl std::error::Error for ContextUnbindError {}
impl ContextUnbindError {
    /// Same original exception transfer as bind; the caller must first apply its original
    /// IllegalArgumentException catch, without consuming unrelated Binder failures.
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::Binder(status) => match native_binder_death::proxy::into_uncaught_exception(status) {
                Ok(original) => unsafe { native_handler_runtime::CallbackFailure::from_uncaught(original) },
                Err(status) => native_handler_runtime::CallbackFailure::new(Self::Binder(status)),
            },
            error => native_handler_runtime::CallbackFailure::new(error),
        }
    }
}

#[derive(Clone, Debug)]
pub struct StickyBroadcast {
    pub intent: Intent,
    pub owner_payload: Vec<u8>,
}

/// Registration failures retain the actual Context exception. Native wire/lifetime gaps
/// are distinct diagnostics, not invented Android exception classes or successful results.
#[derive(Debug)]
pub enum ContextReceiverError {
    Framework(Status),
    Native(String),
    Original(native_handler_runtime::CallbackFailure),
}
impl From<Status> for ContextReceiverError {
    fn from(status: Status) -> Self {
        Self::Framework(if native_binder_death::is_remote_aidl_exception_status(&status) {
            native_binder_death::remote_exception::rethrow_from_system_server(status)
        } else { status })
    }
}
impl From<String> for ContextReceiverError {
    fn from(message: String) -> Self { Self::Native(message) }
}
impl std::fmt::Display for ContextReceiverError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Framework(status) => write!(output, "registerReceiver failed: {status:?}"),
            Self::Native(message) => output.write_str(message),
            Self::Original(failure) => std::fmt::Display::fmt(failure, output),
        }
    }
}
impl std::error::Error for ContextReceiverError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Framework(status) => Some(status), Self::Native(_) => None,
            Self::Original(failure) => Some(failure) }
    }
}
impl ContextReceiverError {
    pub fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self {
            Self::Original(failure) => failure,
            Self::Framework(status) => match native_binder_death::proxy::into_uncaught_exception(status) {
                Ok(original) => unsafe { native_handler_runtime::CallbackFailure::from_uncaught(original) },
                Err(status) => native_handler_runtime::CallbackFailure::new(Self::Framework(status)),
            },
            error => native_handler_runtime::CallbackFailure::new(error),
        }
    }
}

// ContextImpl.registerReceiverInternal's common AMS request/returned-sticky path. Building
// or obtaining the LoadedApk dispatcher precedes this call. Neither a failed Binder request
// nor malformed Native reply forgets it or unregisters filters already accepted by AMS.
fn register_receiver_with_feature(manager: &Strong<dyn INativeActivityManager>,
    caller: SpIBinder, receiver: Option<SpIBinder>, registration: ReceiverRegistrationSpec)
    -> Result<Option<StickyBroadcast>, ContextReceiverError> {
    let wire = WireReceiverRegistration {
        caller: Some(caller), receiver, filter: intent_filter_to_aidl(&registration.filter),
        packageName: registration.package_name, featureId: registration.feature_id,
        receiverId: registration.receiver_id, requiredPermission: registration.required_permission,
        userId: registration.user_id, flags: registration.flags as i32,
    };
    let sticky = manager.r#registerReceiver(&wire)?;
    match (sticky.hasSticky, sticky.intent.as_ref()) {
        (false, None) if sticky.ownerPayload.is_empty() => Ok(None),
        (true, Some(intent)) => Ok(Some(StickyBroadcast {
            intent: intent_from_aidl(intent).map_err(|message|
                format!("invalid sticky broadcast from ActivityManager: {message}"))?,
            owner_payload: sticky.ownerPayload,
        })),
        _ => Err(ContextReceiverError::Native(
            "inconsistent sticky broadcast result from ActivityManager".to_owned())),
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SendBroadcastOptions {
    /// Raw BroadcastOptions delivery grouping preference, transported to the AMS owner.
    pub delivery_group_policy: i32,
    pub delivery_group_extras_merger: Option<crate::native_bundle_merger::BundleMerger>,
    pub delivery_group_matching_namespace: Option<String>,
    pub delivery_group_matching_key: Option<String>,
    pub defer_until_active: bool,
    pub urgent: bool,
    /// Original BroadcastOptions interactive flag, not a renamed urgent hint.
    pub interactive: bool,
    pub temporary_allowlist_duration_millis: i64,
    pub temporary_allowlist_type: i32,
    pub temporary_allowlist_reason_code: i32,
    pub temporary_allowlist_reason: Option<String>,
    pub alarm_broadcast: bool,
    pub background_activity_launch_allowed: Option<bool>,
    pub background_activity_launch_allowed_by_permission: bool,
    pub minimum_target_sdk: i32,
    pub maximum_target_sdk: i32,
    /// `(changeId, requiredEnabledState)` from `BroadcastOptions.setRequireCompatChange`.
    pub required_compat_change: Option<(u64, bool)>,
}

impl Default for SendBroadcastOptions {
    fn default() -> Self {
        Self {
            delivery_group_policy: 0,
            delivery_group_extras_merger: None,
            delivery_group_matching_namespace: None,
            delivery_group_matching_key: None,
            defer_until_active: false,
            urgent: false,
            interactive: false,
            temporary_allowlist_duration_millis: 0,
            temporary_allowlist_type: -1,
            temporary_allowlist_reason_code: 0,
            temporary_allowlist_reason: None,
            alarm_broadcast: false,
            background_activity_launch_allowed: None,
            background_activity_launch_allowed_by_permission: false,
            minimum_target_sdk: 0,
            maximum_target_sdk: i32::MAX,
            required_compat_change: None,
        }
    }
}

impl From<crate::native_broadcast_options::Snapshot> for SendBroadcastOptions {
    fn from(options: crate::native_broadcast_options::Snapshot) -> Self {
        Self {
            delivery_group_policy: options.delivery_group_policy,
            delivery_group_extras_merger: options.delivery_group_extras_merger,
            delivery_group_matching_namespace: options.delivery_group_matching_namespace,
            delivery_group_matching_key: options.delivery_group_matching_key,
            defer_until_active: options.deferral_policy == 2,
            minimum_target_sdk: options.minimum_target_sdk,
            maximum_target_sdk: options.maximum_target_sdk,
            temporary_allowlist_duration_millis: options.temporary_allowlist_duration_millis,
            temporary_allowlist_type: options.temporary_allowlist_type,
            temporary_allowlist_reason_code: options.temporary_allowlist_reason_code,
            temporary_allowlist_reason: options.temporary_allowlist_reason,
            alarm_broadcast: options.alarm_broadcast,
            interactive: options.interactive,
            background_activity_launch_allowed: options.background_activity_launch_allowed,
            background_activity_launch_allowed_by_permission: options.background_activity_launch_allowed_by_permission,
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug)]
pub struct SendBroadcastRequest {
    pub calling_package: String,
    pub calling_feature_id: Option<String>,
    pub intent: Intent,
    pub owner_payload: Vec<u8>,
    pub resolved_type: Option<String>,
    pub required_permissions: Vec<String>,
    pub excluded_permissions: Vec<String>,
    pub excluded_packages: Vec<String>,
    pub app_op: Option<i32>,
    pub options: SendBroadcastOptions,
    pub result_to: Option<SpIBinder>,
    pub initial_result: BroadcastResult,
    pub ordered: bool,
    pub sticky: bool,
    pub user_id: i32,
    /// Package AppsFilter appIds for this concrete user. `None` is unrestricted and an empty
    /// vector excludes every application-space receiver.
    pub broadcast_allow_list: Option<Vec<i32>>,
    pub timeout_exempt: bool,
    pub share_identity: bool,
}

/// Context keeps the original Binder failure, not only its diagnostic string.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BroadcastSendError {
    InvalidArgument(String),
    /// RemoteException.rethrowFromSystemServer with original transport status retained.
    RemoteFromSystemServer(Arc<binder::Status>),
    /// Server runtime exception, including SecurityException; not a RemoteException.
    Exception(Arc<binder::Status>),
}
impl std::fmt::Display for BroadcastSendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidArgument(message) => f.write_str(message),
            Self::RemoteFromSystemServer(status) | Self::Exception(status) =>
                write!(f, "broadcastIntent failed: {status:?}"),
        }
    }
}
impl std::error::Error for BroadcastSendError {}

#[derive(Clone, Debug)]
pub struct BroadcastDelivery {
    pub intent: Intent,
    pub owner_payload: Vec<u8>,
    // Same Args/received Intent owner, present after common prepare. Native
    // payload readers keep its policy with the original bytes and typed values;
    // retaining/forwarding those values does not turn opaque extras into empty.
    pub received_state: Option<native_context_sdk_abi::ReceivedIntentState>,
    pub result: BroadcastResult,
    pub ordered: bool,
    pub initial_sticky: bool,
    pub assume_delivered: bool,
    pub sending_user_id: i32,
    pub sending_uid: Option<u32>,
    pub sending_package: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReceiverInfo {
    pub component: ComponentName,
    pub package_name: String,
    pub defining_uid: u32,
    pub process_name: String,
    pub target_sdk_version: i32,
    pub permission: Option<String>,
    pub exported: bool,
    pub visible_to_instant_app: bool,
    pub instant_app: bool,
    pub priority: i32,
    pub persistent: bool,
}

/// One app-owned BroadcastReceiver. Registered receivers use their original selected Handler;
/// manifest receivers run on ActivityThread's main Looper.
pub trait NativeBroadcastReceiver: Send + 'static {
    fn on_receive(
        &mut self,
        delivery: &BroadcastDelivery,
        pending_result: &mut BroadcastPendingResult,
    ) -> Result<(), ReceiverCallbackError>;
    /// Original Object.toString for a resident subclass at the receiving-error
    /// catch. Unprojected class metadata is not replaced by a guessed name.
    fn object_to_string_utf16(&self, class_name: Option<&str>, identity_hash: i32)
        -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        let class_name = class_name.ok_or_else(|| native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "resident receiver Object.toString class metadata is not paired")))?;
        Ok(format!("{class_name}@{:x}", identity_hash as u32).to_utf16_vec())
    }
}

/// Callback failures carry the producer's captured exception through the original Handler.
/// Legacy diagnostic producers remain explicit; their strings are not fabricated Throwables.
#[derive(Debug)]
pub enum ReceiverCallbackError {
    Diagnostic(String),
    Original(native_handler_runtime::CallbackFailure),
}
impl From<String> for ReceiverCallbackError {
    fn from(message: String) -> Self { Self::Diagnostic(message) }
}
impl From<&str> for ReceiverCallbackError {
    fn from(message: &str) -> Self { Self::Diagnostic(message.to_owned()) }
}
impl From<native_handler_runtime::CallbackFailure> for ReceiverCallbackError {
    fn from(failure: native_handler_runtime::CallbackFailure) -> Self { Self::Original(failure) }
}
impl From<Status> for ReceiverCallbackError {
    fn from(status: Status) -> Self {
        Self::Original(match native_binder_death::proxy::into_uncaught_exception(status) {
            Ok(original) => unsafe { native_handler_runtime::CallbackFailure::from_uncaught(original) },
            Err(status) => native_handler_runtime::CallbackFailure::new(status),
        })
    }
}
impl std::fmt::Display for ReceiverCallbackError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Diagnostic(message) => output.write_str(message),
            Self::Original(error) => std::fmt::Display::fmt(error, output) }
    }
}
impl std::error::Error for ReceiverCallbackError {}
impl ReceiverCallbackError {
    fn into_callback_failure(self) -> native_handler_runtime::CallbackFailure {
        match self { Self::Original(error) => error,
            error => native_handler_runtime::CallbackFailure::new(error) }
    }
}

/// One BroadcastReceiver object, independently of its Context-specific Binder dispatchers.
/// Clones retain that object; re-registration does not allocate a new receiver identity.
#[derive(Clone)]
pub struct NativeBroadcastReceiverObject {
    identity: context::ReceiverIdentity,
    // Only an outward publication owns its original enclosing object. Release
    // this foreign lease before the body retires its independent code source.
    outward_root: Option<native_application_abi::SharedReference>,
    receiver: RegisteredReceiverBody,
    native_class_name: Option<Arc<str>>,
    // Constructor-issued actual resident enclosing allocation. The body and
    // inward members never keep its outward root or an extra metadata mutex.
    resident_enclosing: Option<Weak<dyn Send + Sync>>,
    // Keep the real enclosing allocation through the receiver body's release.
    // Resident fields remain the actual strong Rust fields of that allocation.
    resident_outward: Option<Arc<dyn Send + Sync>>,
}
#[derive(Clone)]
enum RegisteredReceiverBody {
    Native(Arc<Mutex<Box<dyn NativeBroadcastReceiver>>>),
    // SDK receivers have shared immutable dispatch and interior state in their actual owner.
    // Never hold an extra Framework receiver Mutex across an APP callback or release.
    Sdk {
        dispatch: native_context_sdk_abi::ReceiverDispatch,
        class_name: Arc<str>,
        // Resident independent Application/image root. Drop the foreign dispatch
        // completely before retiring this root; no APP Drop protects its own return.
        _source: Option<native_application_abi::SharedReference>,
    },
}
/// An inward resident receiver member. LoadedApk/queued Args retain the real callback;
/// this binding does not create a callback→owner→cleaner→callback strong ring.
pub struct NativeBroadcastReceiverBinding {
    identity: context::ReceiverIdentity,
    body: Weak<Mutex<Box<dyn NativeBroadcastReceiver>>>,
    class_name: Option<Arc<str>>,
    resident_enclosing: Option<Weak<dyn Send + Sync>>,
}
impl NativeBroadcastReceiverBinding {
    pub fn class_name(&self) -> Option<&str> { self.class_name.as_deref() }
    pub fn identity_hash_code(&self) -> i32 { self.identity.identity_hash_code() }
    pub fn rooted(&self) -> Option<NativeBroadcastReceiverObject> {
        self.body.upgrade().map(|body| NativeBroadcastReceiverObject {
            identity: self.identity.clone(), outward_root: None, receiver: RegisteredReceiverBody::Native(body),
            native_class_name: self.class_name.clone(),
            resident_enclosing: self.resident_enclosing.clone(), resident_outward: None,
        })
    }
}
impl NativeBroadcastReceiverObject {
    pub fn new(receiver: Box<dyn NativeBroadcastReceiver>) -> Self {
        Self { identity: Default::default(), outward_root: None,
            receiver: RegisteredReceiverBody::Native(Arc::new(Mutex::new(receiver))),
            native_class_name: None, resident_enclosing: None, resident_outward: None }
    }
    /// Read-only class metadata of the actual resident subclass, assigned by its constructor.
    /// This does not change receiver identity or use a requesting package/component alias.
    pub fn new_with_class(class_name: &str, receiver: Box<dyn NativeBroadcastReceiver>) -> Self {
        let mut value = Self::new(receiver);
        value.native_class_name = Some(Arc::from(class_name));
        value
    }
    /// Declares a resident Native inner receiver's SAME enclosing allocation.
    /// This is the existing inward-body/outward-publication protocol, not an
    /// APP declaration or permanent outward source member.
    /// # Safety
    /// Owner, receiver, all retain/release code and operations are permanently
    /// resident in this same platform process. Owner's real strong Rust fields
    /// preserve its mutable graph; this is not admission of APP code or MAIN Rc.
    /// The receiver's enclosing edge is weak; owner retains this same receiver
    /// as its original strong member. Expiry is exceptional, never a skip.
    pub unsafe fn new_with_resident_owner<T:Send+Sync+'static>(class_name:&str,
        owner:&Arc<T>,receiver:Box<dyn NativeBroadcastReceiver>)->Self{
        let erased:Arc<dyn Send+Sync>=owner.clone();
        let mut value=Self::new_with_class(class_name,receiver);
        value.resident_enclosing=Some(Arc::downgrade(&erased));
        value
    }
    pub fn class_name(&self) -> Option<&str> {
        self.native_class_name.as_deref().or_else(|| self.sdk_class())
    }
    pub fn resident_binding(&self) -> Option<NativeBroadcastReceiverBinding> {
        match &self.receiver {
            RegisteredReceiverBody::Native(body) => Some(NativeBroadcastReceiverBinding {
                identity: self.identity.clone(), body: Arc::downgrade(body),
                class_name: self.native_class_name.clone(),
                resident_enclosing: self.resident_enclosing.clone(),
            }),
            RegisteredReceiverBody::Sdk { .. } => None,
        }
    }
    fn sdk_class(&self) -> Option<&str> {
        match &self.receiver { RegisteredReceiverBody::Sdk { class_name, .. } => Some(class_name),
            RegisteredReceiverBody::Native(_) => None }
    }

    /// Stable System.identityHashCode counterpart for this exact receiver object. Clones and
    /// Context-specific dispatcher registrations retain the same ReceiverIdentity.
    pub fn identity_hash_code(&self) -> i32 { self.identity.identity_hash_code() }

}

/// Platform Service extension: only its Context-specific construction dispatch remains here.
pub use app_image_components::ServiceImageCallbackReference;
/// Worker-safe virtual fields of the same actual WallpaperService image object.
pub use app_image_components::WallpaperServiceImageCallbackReference;

/// Platform Service extension: only its Context-specific construction dispatch remains here.
pub trait NativeService: crate::native_service_lifecycle::ServiceLifecycle<Intent> {
    /// Constructor-issued WallpaperService superclass, absent only for actual
    /// non-Wallpaper Services. The allocating image supplies the paired virtuals.
    fn wallpaper_service(&self) -> Option<Arc<crate::native_wallpaper_service::WallpaperService>> { None }
    /// Worker callbacks do not borrow the main-thread Service lifecycle object.
    fn wallpaper_image_callback(&self) -> Option<WallpaperServiceImageCallbackReference> { None }
    /// Native callback/code root of this actual image's InputMethodService
    /// subclass. Ordinary framework Services have no image subclass capability.
    fn input_method_image_callback(&self) -> Option<ServiceImageCallbackReference> { None }
    /// Constructor-issued actual superclass capability. Ordinary Service allocations
    /// return None; InputMethodService returns its same Framework superclass, never
    /// a classification inferred from ServiceInfo, a class name or an opaque layout.
    fn abstract_input_method_service(&self)
        -> Option<Arc<crate::native_abstract_input_method_service::AbstractInputMethodService>>;

    /// Actual virtual Service ComponentCallbacks delivery from its WindowToken.
    /// The platform-only argument never asks the Service SDK client to interpret
    /// an opaque Rust Configuration layout. Image adapters invoke their own object.
    fn window_configuration_changed(&mut self, configuration: &crate::native_configuration::ConfigurationReference)
        -> Result<(), native_handler_runtime::CallbackFailure>;
    /// ContextWrapper's inherited virtual isUiContext over its same attached mBase.
    /// A Service subclass's actual override belongs to that instance, not AT.
    fn is_ui_context(&self, base: &NativeApplicationContext)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        Ok(base.is_ui_context())
    }

    /// ContextWrapper's inherited updateDeviceId, on its original attached base.
    fn update_device_id(&mut self, base: &NativeApplicationContext, device_id: i32)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        base.update_device_id(device_id)
    }

    /// Service.createServiceBaseContext's default, called on the constructed instance.
    /// The original Service subclass owns any override; ActivityThread must not replace this
    /// dispatch with an unconditional ContextImpl factory call of its own.
    fn create_service_base_context(
        &mut self,
        loaded_package_context: &NativeApplicationContext,
    ) -> Result<NativeApplicationContext, native_handler_runtime::CallbackFailure> {
        loaded_package_context.create_application_context()
    }

}

/// services.jar's construction of its original framework-manifest SyncJobService class.
/// This is a same-platform finite constructor, retained by its actual service code owner.
/// ActivityThread invokes it only during the real H CREATE_SERVICE delivery.
pub trait NativeSystemSyncJobServiceConstructor: Send + Sync + 'static {
    fn instantiate_sync_job_service(&self, info: &ServiceInfo, context: NativeServiceContext,
        main_handler: &Handler) -> Result<Box<dyn NativeService>, native_handler_runtime::CallbackFailure>;
}

/// Package/Resources/AppData result used for one provider attachment.
///
/// The supplying owner must build this from the same Package generation as `info`, including the
/// selected split and first attribution tag. ActivityThread validates the receipt before invoking
/// app code; it never derives APK paths, Resources, or storage roots itself.
#[derive(Clone)]
pub struct NativeContentProviderContext {
    pub application_context: NativeApplicationContext,
    pub package_name: String,
    pub process_name: String,
    pub uid: u32,
    pub user_id: u32,
    pub package_generation: u64,
    pub resources_package_generation: u64,
    pub split_name: Option<String>,
    pub attribution_tag: Option<String>,
    pub direct_boot_aware: bool,
}

/// Narrow Package/LoadedApk/Resources seam needed by `installProvider`.
///
/// Implementations may return the already-bound Application context for the primary package or a
/// real generation-bound loaded-package context for a shared-UID package. Missing split,
/// Resources, AppData, or current-generation facts must be an error.
pub trait NativeContentProviderContextAuthority: Send + Sync + 'static {
    fn create_system_provider_context(
        &self,
        system_context: &NativeApplicationContext,
        system: &SystemApplicationInfo,
        info: &ContentProviderPublicationInfo,
    ) -> Result<NativeContentProviderContext, ActivityThreadStartupError>;

    fn create_provider_context(
        &self,
        application_context: &NativeApplicationContext,
        bound: &BindApplicationData,
        info: &ContentProviderPublicationInfo,
    ) -> Result<NativeContentProviderContext, ActivityThreadStartupError>;
}

/// Saved StrictMode thread-policy lease for bind-time provider startup.
pub trait NativeContentProviderStartupPolicyLease: 'static {
    /// Applies API-34's target-SDK/changed-policy restore rule after provider attachment.
    fn finish(self: Box<Self>) -> Result<(), String>;
}

/// Existing StrictMode owner seam. It changes policy on the current ActivityThread main thread;
/// it must not dispatch work or create a thread.
pub trait NativeContentProviderStartupPolicy: Send + Sync + 'static {
    fn allow_bind_time_disk_writes(
        &self,
        target_sdk_version: i32,
    ) -> Result<Box<dyn NativeContentProviderStartupPolicyLease>, String>;
}

/// Product-owned API-34 Runtime initialization used by a launched ActivityThread.
///
/// The two defaults methods carry
/// `StrictMode.initThreadDefaults(data.appInfo)` and `StrictMode.initVmDefaults(data.appInfo)` at
/// `handleBindApplication`. `data.is_system_app` and `data.is_debuggable` are Package's exact
/// generation-bound `ApplicationInfo` facts; the StrictMode adapter, not ActivityThread, owns
/// API-34's package-name rules for deciding whether it is bundled. This seam owns no Runtime
/// policy, thread, queue, or fallback.
pub trait NativeActivityThreadRuntimeInitializer: Send + Sync + 'static {
    fn init_thread_defaults(&self, data: &BindApplicationData) -> Result<(), String>;
    fn init_vm_defaults(&self, data: &BindApplicationData) -> Result<(), String>;
}

/// One real Native ContentProvider component. The returned endpoint is its Transport; it remains
/// callable from Binder threads while lifecycle callbacks stay on ActivityThread's main Looper.
pub trait NativeContentProvider: Send + 'static {
    fn transport(&self) -> Arc<dyn ContentProviderEndpoint>;
    /// Installs Context, complete ProviderInfo permissions/authorities and AppOps transport state.
    /// Includes the original base attachInfo's virtual onCreate call. Overrides retain their
    /// own work before/after super; ActivityThread must not invoke onCreate separately.
    fn attach_info(
        &mut self,
        context: &NativeContentProviderContext,
        info: &ContentProviderPublicationInfo,
    ) -> Result<(), native_handler_runtime::CallbackFailure>;

    fn on_low_memory(&mut self) -> Result<(), native_handler_runtime::CallbackFailure> {
        Ok(())
    }

    fn on_trim_memory(&mut self, _level: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        Ok(())
    }
    /// Base ContentProvider ComponentCallbacks.onConfigurationChanged is empty.
    fn on_configuration_changed(&mut self, _configuration: &crate::native_configuration::Configuration)
        -> Result<(), String> { Ok(()) }

    /// Owner acknowledgement after AMS accepted the exact provider Binder. Ordinary image-backed
    /// providers have no extra gate. The Settings system-process adapter uses this edge to expose
    /// its already-created endpoint only after `publishContentProviders` succeeds.
    fn acknowledge_activity_thread_publication(&mut self, _endpoint_id: u64) -> Result<(), String> {
        Ok(())
    }

    /// Exact pre-removal release edge for a local provider record. Implementations must be
    /// one-shot and make the endpoint fail closed before returning, even if later resource release
    /// reports an error. Ordinary image components are released by record destruction.
    fn detach_from_activity_thread(&mut self, _endpoint_id: u64) -> Result<(), String> {
        Ok(())
    }
}

/// Real generation-bound Native `LoadedApk`/`AppComponentFactory` provider constructor.
///
/// This is deliberately separate from the primary `Application`: API-34 can run a provider from
/// another package in the caller process when the packages share a UID and `multiprocess` permits
/// it. The implementation must therefore select the factory and native image from `context`, not
/// from the bound application's package.
pub trait NativeContentProviderComponentFactory: Send + Sync + 'static {
    fn instantiate_content_provider(
        &self,
        context: &NativeContentProviderContext,
        info: &ContentProviderPublicationInfo,
    ) -> Result<Box<dyn NativeContentProvider>, ActivityThreadStartupError>;
}

/// Integration-owned constructor for one Package/AMS-selected cross-package system provider.
///
/// This is not a process capability registry. Each factory is consumed only by the exact frozen
/// component registration supplied to
/// [`NativeSystemActivityThread::register_settings_system_provider`].
/// Integration may retain typed owner dependencies; ActivityThread receives only the resulting
/// provider lifecycle object and never receives Settings data/state APIs.
pub trait NativeSettingsSystemProviderHostFactory: Send + Sync + 'static {
    fn instantiate_settings_provider(
        &self,
        endpoint_id: u64,
        context: &NativeContentProviderContext,
        info: &ContentProviderPublicationInfo,
        image: NativeSettingsProviderImage,
    ) -> Result<Box<dyn NativeContentProvider>, ActivityThreadStartupError>;
}

/// Complete one-shot tuple for SettingsProvider selected into API-34's `system` process.
///
/// Package/Storage/AMS and the build graph supply every field. ActivityThread validates the tuple
/// byte-for-byte, loads the exact read-only Native image before registration, and never derives an
/// image identity or storage path. `provider` must be the exact
/// `com.android.providers.settings/.SettingsProvider` value later present in
/// `installSystemProviders`; `endpoint_id` is allocated by Integration before the factory runs.
pub struct NativeSettingsSystemProviderRegistration {
    pub native_libraries: crate::native_application_thread_client::native_library_paths::NativeLibraryNamespaceInfo,
    pub provider: ContentProviderPublicationInfo,
    pub selected_isa: String,
    pub native_image_path: PathBuf,
    pub native_image_id: [u8; crate::native_application_thread_client::NATIVE_APP_IMAGE_ID_SIZE],
    pub endpoint_id: u64,
    pub host_factory: Arc<dyn NativeSettingsSystemProviderHostFactory>,
}

/// Constructor for API-34's framework-loaded Icons ContentProvider.
///
/// The provider class belongs to the already-bound `android` package and is therefore constructed
/// by the system process's framework component host, not a Native application image. This seam is
/// exact to the manifest component and carries no TextClassifier state into ActivityThread.
pub trait NativeIconsSystemProviderHostFactory: Send + Sync + 'static {
    /// Returns the exact endpoint identity reserved by Integration. The resulting provider uses
    /// the ordinary ActivityThread attach/onCreate/publication/detach lifecycle; its detach hook
    /// must make the endpoint fail closed before releasing provider-owned resources.
    fn instantiate_icons_provider(
        &self,
        endpoint_id: u64,
        context: &NativeContentProviderContext,
        info: &ContentProviderPublicationInfo,
    ) -> Result<Box<dyn NativeContentProvider>, ActivityThreadStartupError>;
}

/// One frozen factory registration for
/// `android/com.android.server.textclassifier.IconsContentProvider`.
///
/// `provider` must be byte-for-byte equal to the entry later supplied in the ordered
/// `installSystemProviders` batch. No code path, image identity or duplicate LoadedPackage is
/// accepted because the component uses ActivityThread's existing framework loader.
pub struct NativeIconsSystemProviderRegistration {
    pub provider: ContentProviderPublicationInfo,
    pub endpoint_id: u64,
    pub host_factory: Arc<dyn NativeIconsSystemProviderHostFactory>,
}

/// Required D05 endpoints and existing owner seams injected before `attachApplication`.
#[derive(Clone)]
pub struct NativeContentProviderRuntimeDependencies {
    pub lifecycle: Arc<ContentProviderLifecycleBinderClient>,
    pub publication: Arc<ContentProviderPublicationBinderClient>,
    pub remote_death: Arc<dyn ProviderDeathAuthority>,
    pub contexts: Arc<dyn NativeContentProviderContextAuthority>,
    pub component_factory: Arc<dyn NativeContentProviderComponentFactory>,
    pub startup_policy: Arc<dyn NativeContentProviderStartupPolicy>,
    pub provider_info_codec: NativeContentProviderInfoWireCodec,
}

/// System-process ContentProvider owners attached after ActivityThread and AMS exist.
///
/// Lifecycle, publication, provider-Binder import/death, LoadedPackage contexts and component
/// construction are deliberately absent: `NativeSystemActivityThread` derives all of them from
/// its already-attached `activity` Binder and its one process-local LoadedPackage registry. This
/// carrier supplies only the existing StrictMode owner used around provider startup.
#[derive(Clone)]
pub struct NativeSystemContentProviderRuntimeDependencies {
    pub startup_policy: Arc<dyn NativeContentProviderStartupPolicy>,
}

struct ActivityManagerContentProviderTransactions {
    manager: Strong<dyn INativeActivityManager>,
}

impl ContentProviderLifecycleClientTransactions for ActivityManagerContentProviderTransactions {
    fn get_mime_type_filter(&self, uri: &Arc<crate::native_uri::Uri>,
        user_id: i32, callback: &SpIBinder) -> binder::Result<()> {
        self.manager.r#getMimeTypeFilterAsync(uri, user_id, callback)
    }

    fn acquire_provider(
        &self,
        calling_package: &str,
        authority: &str,
        user_id: i32,
        reference_kind: i32,
        ready_timeout_millis: i64,
    ) -> binder::Result<NativeContentProviderAcquireResultWire> {
        self.manager.r#acquireProvider(
            calling_package,
            authority,
            user_id,
            reference_kind,
            ready_timeout_millis,
        )
    }

    fn adjust_provider_refs(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
        stable_delta: i32,
        unstable_delta: i32,
    ) -> binder::Result<bool> {
        self.manager
            .r#adjustProviderRefs(connection, stable_delta, unstable_delta)
    }

    fn remove_provider(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
        stable: bool,
    ) -> binder::Result<()> {
        self.manager.r#removeProvider(connection, stable)
    }

    fn unstable_provider_died(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
    ) -> binder::Result<()> {
        self.manager.r#unstableProviderDied(connection)
    }

    fn acquire_external_provider(
        &self,
        authority: &str,
        user_id: i32,
        calling_tag: &str,
        token: &Strong<dyn INativeExternalProviderToken>,
        ready_timeout_millis: i64,
    ) -> binder::Result<Option<NativeAcquiredExternalProviderWire>> {
        self.manager.r#acquireExternalProvider(
            authority,
            user_id,
            calling_tag,
            token,
            ready_timeout_millis,
        )
    }

    fn remove_external_provider(
        &self,
        token: &Strong<dyn INativeExternalProviderToken>,
        authority: &str,
        user_id: i32,
        generation: i64,
    ) -> binder::Result<bool> {
        self.manager
            .r#removeExternalProvider(token, authority, user_id, generation)
    }

    fn app_not_responding_via_provider(
        &self,
        connection: &Strong<dyn INativeContentProviderConnection>,
    ) -> binder::Result<()> {
        self.manager.r#appNotRespondingViaProvider(connection)
    }
}

impl ContentProviderPublicationClientTransactions for ActivityManagerContentProviderTransactions {
    fn publish_content_providers(
        &self,
        caller: &SpIBinder,
        process_generation: i64,
        package_generation: i64,
        providers: Option<&[Option<NativePublishedContentProviderWire>]>,
    ) -> binder::Result<()> {
        self.manager.r#publishContentProviders(
            caller,
            process_generation,
            package_generation,
            providers,
        )
    }
}

/// Real app-process ContentProvider endpoints excluding ActivityThread's private LoadedPackage
/// context and component-construction owners. `NativeActivityThread` creates both from its one
/// registry, so product composition cannot inject a process-global factory or a second context
/// source.
#[derive(Clone)]
pub struct NativeAppProcessContentProviderRuntimeDependencies {
    pub lifecycle: Arc<ContentProviderLifecycleBinderClient>,
    pub publication: Arc<ContentProviderPublicationBinderClient>,
    pub remote_death: Arc<dyn ProviderDeathAuthority>,
    pub startup_policy: Arc<dyn NativeContentProviderStartupPolicy>,
    pub provider_info_codec: NativeContentProviderInfoWireCodec,
}

impl NativeAppProcessContentProviderRuntimeDependencies {
    fn from_activity_manager(
        manager: Strong<dyn INativeActivityManager>,
        startup_policy: Arc<dyn NativeContentProviderStartupPolicy>,
    ) -> Self {
        // API-34 app ActivityThread's ContentResolver and publication calls use the same
        // ActivityManager Binder accepted by attachApplication. The shared provider adapter
        // carries Binder identity and death for both acquisition and publication.
        let transactions = Arc::new(ActivityManagerContentProviderTransactions { manager });
        let provider_binders = ContentProviderBinderAdapter::new();
        let lifecycle_transactions: Arc<dyn ContentProviderLifecycleClientTransactions> =
            transactions.clone();
        let publication_transactions: Arc<dyn ContentProviderPublicationClientTransactions> =
            transactions;
        Self {
            lifecycle: connect_content_provider_lifecycle_transactions(
                lifecycle_transactions, provider_binders.clone()),
            publication: Arc::new(connect_content_provider_publication_transactions(
                publication_transactions)),
            remote_death: Arc::new(provider_binders),
            startup_policy,
            provider_info_codec: NativeContentProviderInfoWireCodec::new(),
        }
    }

    fn with_activity_thread_owners(
        self,
        loaded_packages: Arc<loaded_package::LoadedPackageRegistry>,
        crash_sink: Arc<dyn app_image_components::NativeImageUncaughtCrashSink>,
    ) -> NativeContentProviderRuntimeDependencies {
        let contexts: Arc<dyn NativeContentProviderContextAuthority> = Arc::new(
            content_provider_context::ActivityThreadContentProviderContextAuthority::new(
                loaded_packages.clone(),
            ),
        );
        let component_factory: Arc<dyn NativeContentProviderComponentFactory> = Arc::new(
            content_provider_context::ActivityThreadNativeImageContentProviderFactory::new(
                loaded_packages,
                Some(crash_sink),
            ),
        );
        NativeContentProviderRuntimeDependencies {
            lifecycle: self.lifecycle,
            publication: self.publication,
            remote_death: self.remote_death,
            contexts,
            component_factory,
            startup_policy: self.startup_policy,
            provider_info_codec: self.provider_info_codec,
        }
    }
}

/// LoadedApk/Context facts passed to a package Application factory and Application.attach.
/// This is not the process bind transaction: it has no providers, storage-preparation receipt,
/// process-default mutation or initial-Application selection. The same shape serves another
/// package in an existing process; its paths come from that package's own LoadedApk.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ApplicationCreationData {
    /// The original ApplicationInfo/LoadedApk selection for this actual process.
    pub application_class_name: String,
    /// Kept independent of forceDefaultAppClass; the selected package image owns its behavior.
    pub app_component_factory: Option<String>,
    pub process_name: String,
    pub package_name: String,
    pub uid: u32,
    pub user_id: u32,
    pub target_sdk_version: i32,
    pub is_system_app: bool,
    pub is_debuggable: bool,
    pub persistent: bool,
    pub isolated: bool,
    pub sdk_sandbox: bool,
    pub restricted_backup_mode: bool,
    pub disabled_compat_changes: Vec<i64>,
    pub data_paths: context::ApplicationDataPaths,
}

/// Application/component behavior after selecting the package's original factory and class.
/// Framework owns default construction and final base attachment; subclass/component behavior
/// comes from the verified package image. The system Application uses the same Framework base.
pub trait NativeApplication: Send + Sync + 'static {
    /// Independent code root for this derived Application's issuing image.
    /// Source metadata may retain it without retaining the Application object.
    fn application_code_source(&self) -> Option<native_application_abi::SourceLease>;
    /// The actual Application's inherited ContextWrapper.mBase. DecorContext retains
    /// both this base and the same published derived Application object.
    fn application_base_context(&self)
        -> Result<Arc<dyn crate::native_context_theme_wrapper::BaseContext>,
            native_handler_runtime::CallbackFailure>;
    /// Constructor declarations from the class loader used by this Application and its services.
    fn declared_view_constructors(&self) -> Option<Arc<dyn crate::native_view::DeclaredViewConstructors>> {
        None
    }
    /// The original derived Application retained by Activity.attach. This projection keeps
    /// the same image/component allocation alive; it does not construct another base.
    fn activity_application(self: Arc<Self>) -> Arc<dyn crate::native_application::ActivityApplication>;
    /// Attaches the already constructed Application, without invoking `Application.onCreate`.
    ///
    /// ActivityThread installs/publishes bind-time providers after this returns, then invokes
    /// `on_create`. This split is required by API-34 lifecycle order.
    fn attach(&self, data: &ApplicationCreationData)
        -> Result<(), native_handler_runtime::CallbackFailure>;
    /// Reads the same Application base Context's original nullable options.
    fn autofill_options(&self)
        -> Result<Option<Arc<crate::native_autofill_options::AutofillOptions>>,
            native_handler_runtime::CallbackFailure>;
    /// handleBindApplication writes the actual AMS input after makeApplicationInner.
    fn set_autofill_options(&self, value: Option<Arc<crate::native_autofill_options::AutofillOptions>>)
        -> Result<(), native_handler_runtime::CallbackFailure>;
    /// Reads the same Application base Context's original nullable capture options.
    fn content_capture_options(&self)
        -> Result<Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>,
            native_handler_runtime::CallbackFailure>;
    /// Does not copy or separately cache the options on ActivityThread/Application.
    fn set_content_capture_options(&self,
        value: Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>)
        -> Result<(), native_handler_runtime::CallbackFailure>;
    /// Invokes Application.onCreate after every bind-time provider completed `attachInfo` and
    /// `onCreate` and the one ordered publication transaction succeeded. Base Application is
    /// empty, which is the correct default for consumers without an Application subclass.
    fn on_create(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        Ok(())
    }
    /// Original selected class identity, needed by the observable startup catch message.
    fn application_class_name(&self) -> &str { "android.app.Application" }
    /// Updates the Application image's process-local LoadedApk identity after ActivityThread has
    /// atomically accepted a storage-only generation. Package code/image replacement is not part
    /// of this callback and remains fail-closed without the Package owner's complete tuple.
    fn application_storage_changed(&self, _storage: &ApplicationStorageData) -> Result<(), String> {
        Ok(())
    }
    fn instantiate_service(
        &self,
        info: &ServiceInfo,
        context: NativeServiceContext,
    ) -> Result<Box<dyn NativeService>, native_handler_runtime::CallbackFailure>;
    fn instantiate_receiver(
        &self,
        info: &ReceiverInfo,
    ) -> Result<Box<dyn NativeBroadcastReceiver>, native_handler_runtime::CallbackFailure>;

    /// Explicit core-recovery exception for this one independent Settings receiver.
    /// The image Application validates its SAME LoadedApk/image before allowing
    /// deferral; other Application owners leave the original constructor path intact.
    /// This does not construct a receiver or report its callback as successful.
    fn defer_settings_battery_receiver_for_core_diagnostic(&self, _info: &ReceiverInfo)
        -> Result<bool, native_handler_runtime::CallbackFailure> { Ok(false) }
    fn on_terminate(&self) -> Result<(), String>;

    /// Native counterpart of `Application.onLowMemory()`.
    fn on_low_memory(&self) -> Result<(), String> {
        Ok(())
    }

    /// Native counterpart of `Application.onTrimMemory(int)`.
    fn on_trim_memory(&self, _level: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        Ok(())
    }
    /// Base Application.onConfigurationChanged is empty; image subclasses override here.
    fn on_configuration_changed(&self, _configuration: &crate::native_configuration::Configuration)
        -> Result<(), String> { Ok(()) }
}

/// API-34 framework package's default `android.app.Application` in system_server.
///
/// The framework manifest does not name an Application subclass, so its process-level lifecycle
/// callbacks are empty. Component construction is deliberately rejected until the owning Native
/// product consumer supplies its real factory; this prevents an unmigrated framework component
/// from being reported as successfully instantiated.
struct FrameworkSystemApplication {
    application: native_application_client::Application,
    sync_job_constructor: Arc<Mutex<Option<Arc<dyn NativeSystemSyncJobServiceConstructor>>>>,
    main_handler: Handler,
}

impl FrameworkSystemApplication {
    fn new(context: &NativeApplicationContext, main_handler: &Handler,
        sync_job_constructor: Arc<Mutex<Option<Arc<dyn NativeSystemSyncJobServiceConstructor>>>>)
        -> Result<Self, ActivityThreadStartupError> {
        let application = native_application_client::Application::new();
        crate::native_application::attach_with_context(&application, context)
            .map_err(ActivityThreadStartupError::from)
            .map_err(|failure| failure.at_exception_catch(
                "Unable to instantiate application android.app.Application package android: ".to_owned()))?;
        Ok(Self { application, sync_job_constructor, main_handler: main_handler.clone() })
    }
}

impl crate::native_application::ActivityApplication for FrameworkSystemApplication {
    fn context_reference(&self)
        -> Result<native_application_abi::Context, native_handler_runtime::CallbackFailure> {
        crate::native_application::application_context_reference(&self.application)
    }

    fn application_reference(&self) -> native_application_context_sdk::ApplicationReference {
        self.application.clone().into()
    }

    unsafe fn application_context(&self)
        -> Result<Option<Arc<dyn crate::native_application::ActivityApplication>>,
            native_handler_runtime::CallbackFailure> {
        crate::native_application::application_context(&self.application)
    }

    fn application_resources(&self)
        -> Result<Option<native_system_resources_client::Resources>,
            native_handler_runtime::CallbackFailure> {
        // The default Application inherits ContextWrapper.getResources from its actual
        // attached mBase. Do not replace this with the process-global System Resources.
        // This immutable SDK owner handle retains the original Arc<Application>;
        // its mBase lock selects the same attached Context resource reader.
        crate::native_application::application_resources(&self.application)
    }
    fn application_debuggable(&self) -> Result<bool, native_handler_runtime::CallbackFailure> {
        // Read the attached same Application's real Context/LoadedApk metadata,
        // not an ActivityInfo or constructor snapshot of FLAG_DEBUGGABLE.
        crate::native_application::application_debuggable(&self.application)
    }

    fn autofill_options(&self)
        -> Result<Option<Arc<crate::native_autofill_options::AutofillOptions>>,
            native_handler_runtime::CallbackFailure> {
        NativeApplication::autofill_options(self)
    }

    fn content_capture_options(&self)
        -> Result<Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>,
            native_handler_runtime::CallbackFailure> {
        NativeApplication::content_capture_options(self)
    }

    unsafe fn dispatch_activity_lifecycle_callbacks(&self,
        event: native_application_abi::ActivityEvent,
        activity: &native_application_abi::Reference,
        state: Option<&mut native_application_abi::Reference>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        // Application collects its original callback snapshot under its own lock and
        // invokes it synchronously. This same Arc retains its Application throughout;
        // neither the Activity object nor a Bundle is copied into an AT-owned registry.
        crate::native_application::dispatch_activity_lifecycle_callbacks(&self.application, event, activity, state)
    }
}

impl NativeApplication for FrameworkSystemApplication {
    fn application_code_source(&self) -> Option<native_application_abi::SourceLease> {
        // Framework's resident system Application has no foreign APP image.
        None
    }
    fn application_base_context(&self)
        -> Result<Arc<dyn crate::native_context_theme_wrapper::BaseContext>,
            native_handler_runtime::CallbackFailure> {
        crate::native_application::attached_base_context(&self.application)
    }
    fn activity_application(self: Arc<Self>) -> Arc<dyn crate::native_application::ActivityApplication> {
        self
    }

    fn attach(&self, _data: &ApplicationCreationData)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        Err(ActivityThreadStartupError::from(
            "the system Application is attached by systemMain, not an image factory")
            .into_callback_failure())
    }

    fn autofill_options(&self)
        -> Result<Option<Arc<crate::native_autofill_options::AutofillOptions>>,
            native_handler_runtime::CallbackFailure> {
        crate::native_application::autofill_options(&self.application)
    }

    fn set_autofill_options(&self, value: Option<Arc<crate::native_autofill_options::AutofillOptions>>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        crate::native_application::set_autofill_options(&self.application, value)
    }

    fn content_capture_options(&self)
        -> Result<Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>,
            native_handler_runtime::CallbackFailure> {
        crate::native_application::content_capture_options(&self.application)
    }

    fn set_content_capture_options(&self,
        value: Option<Arc<crate::native_content_capture_options::ContentCaptureOptions>>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        crate::native_application::set_content_capture_options(&self.application, value)
    }

    fn on_create(&self) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.application.on_create();
        Ok(())
    }

    fn on_low_memory(&self) -> Result<(), String> {
        self.application.on_low_memory().map_err(|error| error.to_string())
    }

    fn on_trim_memory(&self, level: i32) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.application.on_trim_memory(level)
    }

    fn instantiate_service(
        &self,
        info: &ServiceInfo,
        context: NativeServiceContext,
    ) -> Result<Box<dyn NativeService>, native_handler_runtime::CallbackFailure> {
        if info.package_name == "android"
            && info.component.class_name() == "com.android.server.content.SyncJobService" {
            let constructor = lock_unpoisoned(&self.sync_job_constructor).clone();
            if let Some(constructor) = constructor {
                return constructor.instantiate_sync_job_service(info, context, &self.main_handler);
            }
        }
        Err(ReceiverCallbackError::Diagnostic(format!(
            "no Native framework Service factory is registered for {}",
            info.component
        )).into_callback_failure())
    }

    fn instantiate_receiver(
        &self,
        info: &ReceiverInfo,
    ) -> Result<Box<dyn NativeBroadcastReceiver>, native_handler_runtime::CallbackFailure> {
        Err(ReceiverCallbackError::Diagnostic(format!(
            "no Native framework BroadcastReceiver factory is registered for {}",
            info.component
        )).into_callback_failure())
    }

    fn on_terminate(&self) -> Result<(), String> {
        self.application.on_terminate();
        Ok(())
    }
}

pub use context::{NativeServiceConnection, NativeServiceConnectionCallbacks};

#[derive(Debug)]
pub enum ActivityThreadError {
    BinderPoolNotStarted,
    MainLooper(LooperError),
    ActivityServiceUnavailable,
    ActivityExtension(StatusCode),
    ActivityExtensionMissing,
    ActivityExtensionType(StatusCode),
    StartSequenceMissing,
    StartSequenceOverflow(u64),
    ExpectedProcessIdentity(String),
    RuntimeInitialization(String),
    ContentProvider(String),
    SystemApplication(String),
    Startup(ActivityThreadStartupError),
    BackupAgent(String),
    MissingProviderBindBatch,
    Attach(Status),
}

impl fmt::Display for ActivityThreadError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BinderPoolNotStarted => {
                formatter.write_str("app_process Binder pool was not started before ActivityThread")
            }
            Self::MainLooper(error) => write!(formatter, "application main Looper failed: {error}"),
            Self::ActivityServiceUnavailable => {
                formatter.write_str("AOSP activity Binder service is unavailable")
            }
            Self::ActivityExtension(status) => {
                write!(
                    formatter,
                    "activity Binder extension lookup failed: {status:?}"
                )
            }
            Self::ActivityExtensionMissing => {
                formatter.write_str("activity Binder has no Native component extension")
            }
            Self::ActivityExtensionType(status) => {
                write!(
                    formatter,
                    "activity Binder extension has the wrong type: {status:?}"
                )
            }
            Self::StartSequenceMissing => {
                formatter.write_str("Native app-process start sequence must be non-zero")
            }
            Self::StartSequenceOverflow(sequence) => {
                write!(
                    formatter,
                    "process start sequence {sequence} exceeds Android long"
                )
            }
            Self::ExpectedProcessIdentity(message) => {
                write!(formatter, "invalid Native app-process identity: {message}")
            }
            Self::RuntimeInitialization(message) => {
                write!(formatter, "ActivityThread Runtime initialization failed: {message}")
            }
            Self::ContentProvider(message) => {
                write!(formatter, "ContentProvider runtime attachment failed: {message}")
            }
            Self::SystemApplication(message) => {
                write!(formatter, "system Application construction failed: {message}")
            }
            Self::Startup(error) => fmt::Display::fmt(error, formatter),
            Self::BackupAgent(message) => {
                write!(formatter, "BackupAgent endpoint setup failed: {message}")
            }
            Self::MissingProviderBindBatch => formatter.write_str(
                "bindApplication wire is missing the mandatory generation-bound ContentProviderBindBatch",
            ),
            Self::Attach(status) => write!(formatter, "attachApplication failed: {status:?}"),
        }
    }
}

impl std::error::Error for ActivityThreadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Startup(error) => Some(error), _ => None }
    }
}

// The original nested RemoteException catch rethrowsFromSystemServer before the
// surrounding Service callback catch. Local original failures retain their own root.
fn service_manager_failure(status: binder::Status) -> native_handler_runtime::CallbackFailure {
    let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
        native_binder_death::remote_exception::rethrow_from_system_server(status)
    } else { status };
    native_binder_death::failure::status_to_callback_failure(status)
}

struct ServiceRecord {
    info: ServiceInfo,
    // Constructor-issued inward edge. Outward Context/Window references promote
    // this same complete allocation, including its component/Application/image.
    self_reference: Weak<ServiceRecord>,
    // collectComponentCallbacks retains the Service object while its ArrayMap remains live.
    // The callback snapshot must not remove the entry just to obtain mutable access.
    instance: Arc<Mutex<Box<dyn NativeService>>>,
    // Constructor-issued Framework superclass of this actual Service. Store the
    // same capability before any APP onCreate can reenter a Context query; looking
    // it up by locking the callback instance from such a query would self-deadlock.
    abstract_input_method: Option<Arc<crate::native_abstract_input_method_service::AbstractInputMethodService>>,
    // Actual image virtual callbacks can reenter this same Context while a
    // lifecycle call is active; no mutable instance storage borrow spans them.
    input_method_image: Option<ServiceImageCallbackReference>,
    // Immutable actual constructor fact, not the requested manifest class or a
    // lookup requiring the mutable lifecycle instance during its own callback.
    input_method_class: Option<native_service_context_client::ServiceClassIdentity>,
    // These are the actual constructor-issued superclass and worker virtuals.
    // Their resident binding points inward weakly; accepted work roots this
    // complete record separately, including its Application and image.
    wallpaper_service: Option<Arc<crate::native_wallpaper_service::WallpaperService>>,
    wallpaper_image: Option<WallpaperServiceImageCallbackReference>,
    wallpaper_class: Option<native_service_context_client::ServiceClassIdentity>,
    // One inward facet of the same Service, not an outward root stored back into it.
    window_context: once_cell::sync::OnceCell<Arc<service_window_context::ServiceWindowContext>>,
    // Keep Service.mBase/token/manager through the Service lifetime even for a static
    // component factory which does not retain its context argument. Image adapters share it.
    _context: NativeServiceContext,
    // Service.mApplication keeps the selected package owner alive, not just its code image.
    _application: Arc<dyn NativeApplication>,
}

impl ServiceRecord {
    fn shared_reference(self: &Arc<Self>) -> native_application_abi::SharedReference {
        // The record's original component leases retire the APP payload on its owner.
        unsafe { native_application_abi::SharedReference::from_owned(self.reference()) }
    }

    fn reference(self: &Arc<Self>) -> native_application_abi::Reference {
        // Constructor-issued SDK object lease. Receiver onReceive's Context and
        // the existing opaque Service SDK reference keep this complete allocation.
        // API: C:android.app.Service#<init>()
        unsafe extern "C" fn retain(data: *const std::ffi::c_void) {
            Arc::increment_strong_count(data.cast::<ServiceRecord>());
        }
        // API: C:android.app.Service#<init>()
        unsafe extern "C" fn release(data: *const std::ffi::c_void) {
            drop(Arc::from_raw(data.cast::<ServiceRecord>()));
        }
        unsafe { native_application_abi::Reference::from_raw_parts( Arc::into_raw(self.clone()).cast(),
            retain, release ) }
    }
}

impl crate::native_context_impl::ServiceOuterContext for ServiceRecord {
    fn context_reference(self: Arc<Self>) -> native_application_abi::Reference {
        self.reference()
    }
}

fn service_failure_prefix(service: &Arc<ServiceRecord>, operation: &str,
    intent: Option<&crate::native_intent::ParcelledIntent>) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
    let mut text: Vec<u16> = operation.to_utf16_vec();
    // This is the actual virtual text, not ServiceInfo's component/class or the
    // resident NativeImageService envelope. It is evaluated only in the catch.
    text.extend(lock_unpoisoned(&service.instance).object_to_string_utf16()?);
    if let Some(intent) = intent {
        text.extend(" with ".encode_utf16());
        text.extend(service_delivery::intent_text(intent));
    }
    text.extend(": ".encode_utf16());
    Ok(text)
}

fn service_token_text(token: &SpIBinder) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
    native_binder_death::binder_proxy_object_to_string_utf16(token).ok_or_else(||
        native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "actual local ServiceRecord.toString diagnostic is not paired")))
}

struct RegisteredReceiverRecord {
    receiver: NativeBroadcastReceiverObject,
    dispatch: RegisteredReceiverDispatch,
    // Original ReceiverDispatcher captures mInstrumentation when first registered,
    // rather than looking up ActivityThread's possibly changed field during delivery.
    instrumentation: Option<Arc<crate::native_activity::Instrumentation>>,
    // Same ContextImpl supplied to getReceiverDispatcher. Attribution is read at
    // Args.run, not captured from Application or queried during registration.
    context: NativeApplicationContext,
    // Only the original registration facts survive the normal path. The
    // diagnostic Throwable is constructed if this registration actually leaks.
    location: Option<native_thread_client::StackTrace>,
    // LoadedApk.ReceiverDispatcher.mForgotten. Queued Args retain this same dispatcher
    // even after LoadedApk removes its registration; they do not look it up by token again.
    forgotten: AtomicBool,
    // Original ReceiverDispatcher.mContext. Declared last so the receiver and
    // pending delivery data retire before their actual enclosing Context.
    outer: native_application_abi::SharedReference,
}

fn registered_receiver_exception(original: &native_handler_runtime::CallbackFailure) -> bool {
    startup_error::is_exception(original)
}

fn registered_receiver_error_text(receiver: &NativeBroadcastReceiverObject, intent: &Intent,
    owner_payload_present: bool)
    -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
    // The actual broadcast DTO projects each selected Bundle entry's presence.
    // Intent.toString prints only the marker, never those extra values.
    let has_extras = registered_intent_has_extras(intent) || owner_payload_present;
    let fields = intent.to_short_string();
    let mut text: Vec<u16> = format!("Error receiving broadcast Intent {{ {fields}")
        .to_utf16_vec();
    if has_extras {
        if !fields.is_empty() { text.push(' ' as u16); }
        text.extend("(has extras)".encode_utf16());
    }
    text.extend(" } in ".encode_utf16());
    text.extend(receiver_object_text(receiver)?);
    Ok(text)
}

fn registered_intent_has_extras(intent: &Intent) -> bool {
    intent.client_label.is_some() || intent.client_intent.is_some()
        || intent.alarm_count.is_some() || intent.reboot_nowait.is_some()
        || intent.time_zone.is_some() || intent.extra_uid.is_some()
        || intent.extra_user_handle.is_some() || intent.extra_user.is_some()
        || intent.extra_replacing.is_some() || intent.extra_removed_for_all_users.is_some()
        || intent.extra_dock_state.is_some() || intent.extra_hdmi_plugged_state.is_some()
        || intent.extra_phone_state.is_some() || intent.extra_distraction_restrictions.is_some()
        || intent.extra_setting_name.is_some() || intent.extra_setting_new_value.is_some()
        || intent.extra_setting_restored_from_sdk_int.is_some()
        || intent.extra_subscription_index.is_some() || intent.extra_slot_index.is_some()
        || intent.extra_device_type.is_some() || intent.extra_is_active.is_some()
        || intent.extra_realtime_ns.is_some() || intent.extra_start_reason.is_some()
        || intent.extra_from_home_key.is_some()
        || intent.extra_text.is_some() || intent.extra_time.is_some()
        || intent.extra_condition_id.is_some() || intent.extra_key.is_some()
        || intent.extra_user_id.is_some() || intent.extra_automatic_zen_rule_id.is_some()
        || intent.extra_automatic_zen_rule_status.is_some() || intent.extra_input_method_id.is_some()
        || intent.extra_packages.is_some() || intent.extra_changed_package_list.is_some()
        || intent.extra_changed_component_name_list.is_some()
        || intent.extra_changed_component_name.is_some() || intent.extra_dont_kill_app.is_some()
        || intent.extra_reason.is_some() || intent.extra_changed_uid_list.is_some()
        || intent.extra_from_foreground_app.is_some()
        || intent.extra_app_widget_ids.is_some()
        || intent.extra_app_widget_id.is_some()
        || intent.extra_resource_type.is_some()
        || intent.extra_account_name.is_some() || intent.extra_account_type.is_some()
}

// Same virtual Object.toString in LoadedApk's receiving-error and unregister-miss
// expressions. The receiver owns its actual data through this synchronous call;
// any escaping CallbackFailure owns its own payload, without retaining a source.
pub(crate) fn receiver_object_text(receiver: &NativeBroadcastReceiverObject)
    -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
    match &receiver.receiver {
        RegisteredReceiverBody::Native(body) => lock_unpoisoned(body)
            .object_to_string_utf16(receiver.class_name(), receiver.identity_hash_code()),
        RegisteredReceiverBody::Sdk { dispatch, class_name, _source } => {
            // API: M:java.lang.Object#toString()
            unsafe extern "C" fn receive(output: *mut std::ffi::c_void,
                units: *const u16, length: usize) {
                (*output.cast::<Vec<u16>>()).extend_from_slice(
                    std::slice::from_raw_parts(units, length));
            }
            let mut result = Vec::new();
            let failure = unsafe { (dispatch.object_to_string)(dispatch.object.as_ptr(),
                class_name.as_ptr(), class_name.len(), receiver.identity_hash_code(),
                (&mut result as *mut Vec<u16>).cast(), receive) };
            if !failure.is_null() {
                let failure = unsafe {
                    native_handler_runtime::CallbackFailure::from_owned_handle(failure) };
                return Err(failure);
            }
            Ok(result)
        }
    }
}

pub(crate) fn unregistered_receiver_failure(receiver: &NativeBroadcastReceiverObject)
    -> native_handler_runtime::CallbackFailure {
    let mut text: Vec<u16> = "Receiver not registered: ".to_utf16_vec();
    match receiver_object_text(receiver) {
        Ok(receiver) => {
            text.extend(receiver);
            native_throwable_sdk::illegal_argument_message(Some(&text))
        }
        Err(failure) => failure,
    }
}

// Original InnerReceiver.mDispatcher lives with the Binder, not a second token registry.
// A queued Args may keep the dispatcher alive after unregister; later receipts must still
// resolve that same forgotten dispatcher and post to its original Handler.
struct RegisteredReceiverToken(Weak<RegisteredReceiverRecord>);
impl binder::binder_impl::Remotable for RegisteredReceiverToken {
    fn get_descriptor() -> &'static str { "android.content.IIntentReceiver" }
    fn get_class() -> binder::binder_impl::InterfaceClass {
        static INIT: std::sync::Once = std::sync::Once::new();
        static mut CLASS: Option<binder::binder_impl::InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            CLASS = Some(binder::binder_impl::InterfaceClass::new::<RawBinder<Self>>());
        });
        unsafe { CLASS.expect("LoadedApk InnerReceiver class") }
    }
    fn on_transact(&self, code: u32, _: &binder::binder_impl::BorrowedParcel<'_>,
        _: &mut binder::binder_impl::BorrowedParcel<'_>) -> Result<(), binder::StatusCode> {
        if code == 1 {
            // API-34 delivery through ApplicationThread is paired below. The legacy raw
            // performReceive wire path still lacks Intent/Bundle decoding; never ack it as
            // an unknown/empty successful callback or route it through a made-up wire format.
            log::error!("Native LoadedApk raw IIntentReceiver.performReceive is not implemented");
            Err(binder::StatusCode::UNKNOWN_ERROR)
        } else { Err(binder::StatusCode::UNKNOWN_TRANSACTION) }
    }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> Result<(), binder::StatusCode> {
        Ok(()) // InnerReceiver inherits Binder's empty dump implementation.
    }
}

fn new_registered_receiver(receiver: &NativeBroadcastReceiverObject, dispatch: RegisteredReceiverDispatch,
    outer: native_application_abi::Reference,
    instrumentation: Option<Arc<crate::native_activity::Instrumentation>>,
    context: &NativeApplicationContext)
    -> (SpIBinder, Arc<RegisteredReceiverRecord>) {
    let mut token = None;
    let record = Arc::new_cyclic(|record| {
        // Original InnerReceiver exists before mLocation construction; its
        // inward weak target is not upgradeable until this constructor returns.
        token = Some(RawBinder::new(RegisteredReceiverToken(record.clone())).as_binder());
        RegisteredReceiverRecord {
            receiver: receiver.clone(), dispatch, instrumentation, context: context.clone(),
            // The Java ctor capture immediately overwritten by fillInStackTrace
            // is unpublished and redundant. Keep only the final registration site.
            location: native_thread_client::StackTrace::capture(),
            forgotten: AtomicBool::new(false),
            outer: unsafe { native_application_abi::SharedReference::from_owned(outer) },
        }
    });
    (token.expect("same constructor created the original InnerReceiver"), record)
}

// LoadedApk owns this dispatcher; Binder keeps only its weak reference to the same record.
struct ContextReceiverDispatcher { token: SpIBinder, record: Arc<RegisteredReceiverRecord> }
impl context::LoadedApkReceiverDispatcher for ContextReceiverDispatcher {
    fn as_binder(&self) -> SpIBinder { self.token.clone() }
    fn set_forgotten(&self, forgotten: bool) { self.record.forgotten.store(forgotten, Ordering::Release); }
    fn outer_reference(&self) -> native_application_abi::Reference { self.record.outer.as_reference().clone() }
    fn as_any(&self) -> &dyn std::any::Any { self }
    fn report_registration_leak(&self, who: &[u16], what: &str, strict_mode: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let mut message: Vec<u16> = what.to_utf16_vec();
        message.push(' ' as u16);
        message.extend_from_slice(who);
        message.extend(" has leaked IntentReceiver ".encode_utf16());
        message.extend(receiver_object_text(&self.record.receiver)?);
        message.extend(" that was originally registered here. Are you missing a call to unregisterReceiver()?".encode_utf16());
        let leak = framework_registration_leaked("android.app.IntentReceiverLeaked",
            Some(&message), &self.record.location)?;
        let readout = native_throwable_sdk::borrowed_readout(&leak)
            .expect("same fresh IntentReceiverLeaked producer has its original readout");
        let tag = ACTIVITY_THREAD_LOG_TAG;
        let mut written = -1;
        // Slog.e preformats the Throwable, then one SYSTEM record. It must
        // not use Log.printlns' segmented writer or change its catch timing.
        let failure = unsafe { crate::native_log_output::native_slog_sdk_error_cause(
            tag.as_ptr(), tag.len(), message.as_ptr(), message.len(), readout, &mut written) };
        if !failure.is_null() {
            return Err(unsafe { native_handler_runtime::CallbackFailure::from_owned_handle(failure) });
        }
        if strict_mode {
            let stack = unsafe {
                crate::native_strictmode_runtime::NativeStrictMode::registration_stack_from_readout(readout)
            }.map_err(crate::native_strictmode_runtime::NativeStrictModeVmError::into_callback_failure)?;
            crate::native_strictmode_runtime::NativeStrictMode::note_registration_leaked(
                crate::native_strictmode_runtime::NativeStrictModeRegistrationKind::IntentReceiver, stack)
                .map_err(crate::native_strictmode_runtime::NativeStrictModeVmError::into_callback_failure)?;
        }
        Ok(())
    }
}

// The same Framework leak class and original registration stack become a
// Throwable only at the actual report. No new capture occurs at this late site.
fn framework_registration_leaked(class: &'static str, message: Option<&[u16]>,
    location: &Option<native_thread_client::StackTrace>)
    -> Result<native_handler_runtime::CallbackFailure, native_handler_runtime::CallbackFailure> {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    let trace = match location {
        Some(location) => location.try_clone()
            .ok_or_else(native_throwable_sdk::out_of_memory_failure)?.into_raw(),
        None => std::ptr::null_mut(),
    };
    let description = native_throwable_text_abi::Description::utf16(
        class, message);
    let root = unsafe { leaf::native_throwable_leaf_create(description, trace) };
    Ok(unsafe { native_handler_runtime::CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
        error: native_thread_abi::Failure { payload: root,
            destroy: Some(leaf::native_throwable_leaf_release), describe: None },
        thread_death: false, print_stack: Some(leaf::native_throwable_leaf_print),
        readout: BorrowedException { context: root, operations: LocalExceptionReadout { print_no_args: None,
            describe: None, print_stack: Some(leaf::native_throwable_leaf_print),
            leaf_view: Some(leaf::native_throwable_leaf_view), root_view: None, get_cause: None,
            unknown_host: false, dead_system: false, thread_death: false,
            runtime_exception: true, java_error: false,
        } },
    }) })
}

#[derive(Clone)]
enum RegisteredReceiverDispatch {
    Main,
    Handler(HandlerExecutor),
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct LocalProviderComponentKey {
    package_name: String,
    class_name: String,
    user_id: i32,
}

impl From<&ContentProviderPublicationInfo> for LocalProviderComponentKey {
    fn from(info: &ContentProviderPublicationInfo) -> Self {
        Self {
            package_name: info.package_name.clone(),
            class_name: info.class_name.clone(),
            user_id: info.user_id,
        }
    }
}

fn validate_content_provider_bind_batch(
    start_seq: u64,
    data: &BindApplicationData,
) -> Result<(), String> {
    let batch = &data.content_providers;
    if batch.process_generation != start_seq
        || batch.package_generation == 0
        || batch.package_generation != data.storage.package_generation
    {
        return Err(
            "ContentProvider bind batch does not match process/Package generation".to_owned(),
        );
    }
    if (data.isolated || data.sdk_sandbox) && !batch.providers.is_empty() {
        return Err(
            "isolated or SDK-sandbox process received a ContentProvider bind batch".to_owned(),
        );
    }
    let expected_user_id =
        i32::try_from(data.user_id).map_err(|_| "bound user ID exceeds Android int".to_owned())?;
    let mut previous_init_order = None;
    let mut components = BTreeMap::new();
    for info in &batch.providers {
        let component = LocalProviderComponentKey::from(info);
        let same_package = info.package_name == data.package_name;
        if info.package_generation != batch.package_generation
            || (!same_package && (!info.application_info.shared_uid || info.loaded_package.is_none()))
            || (same_package && info.loaded_package.is_some())
            || info.process_name != data.process_name
            || info.uid != data.uid
            || info.user_id != expected_user_id
            || info.process.package_name != info.package_name
            || info.process.process_name != data.process_name
            || info.process.uid != data.uid
            || info.process.user_id != data.user_id
            || (same_package
                && (info.process.target_sdk_version != data.target_sdk_version
                    || info.process.persistent != data.persistent))
            || previous_init_order.map_or(false, |previous| previous < info.init_order)
            || components.insert(component, ()).is_some()
        {
            return Err(
                "ContentProvider bind batch is not one stable initOrder/process snapshot"
                    .to_owned(),
            );
        }
        previous_init_order = Some(info.init_order);
    }
    Ok(())
}

fn validate_system_provider_batch(
    start_seq: u64,
    system: &SystemApplicationInfo,
    batch: &ContentProviderBindBatch,
) -> Result<(), String> {
    system.validate()?;
    if start_seq != 0 || batch.process_generation != start_seq
        || batch.package_generation != system.package_generation {
        return Err("system Provider batch has a stale process or Package generation".into());
    }
    let mut components = BTreeSet::new();
    let mut previous_order = None;
    for info in &batch.providers {
        let same_package = info.package_name == system.package_name;
        if info.package_generation != batch.package_generation
            || info.process_name != "system" || info.uid != system.uid
            || info.user_id != system.user_id as i32
            || info.process.package_name != info.package_name
            || info.process.process_name != "system" || info.process.uid != system.uid
            || info.process.user_id != system.user_id
            || (same_package && (info.process.target_sdk_version != system.target_sdk_version
                || !info.process.persistent))
            || previous_order.map_or(false, |previous| previous < info.init_order)
            || !components.insert(LocalProviderComponentKey::from(info)) {
            return Err("system Provider batch changed identity, initOrder or component uniqueness".into());
        }
        previous_order = Some(info.init_order);
    }
    Ok(())
}

fn validate_local_content_provider_acquire(
    start_seq: u64,
    bound: &BindApplicationData,
    authority: &str,
    requested_user_id: i32,
    local: &LocalContentProviderAcquireResult,
) -> Result<(), ContentError> {
    let info = &local.info;
    if local.process_generation != start_seq
        || local.package_generation == 0
        || local.package_generation != info.package_generation
        || info.uid != bound.uid
        || (info.user_id != requested_user_id && !(info.single_user && info.user_id == 0))
        || info.user_id != i32::try_from(bound.user_id).unwrap_or(-1)
        || (!info.multiprocess && info.process_name != bound.process_name)
        || bound.isolated
        || bound.sdk_sandbox
        || !info
            .registered_authority_segments
            .iter()
            .any(|candidate| candidate == authority)
    {
        return Err(ContentError::PermissionDenied(
            "local provider does not match caller generation/UID/user/process/canRunHere"
                .to_owned(),
        ));
    }
    if info.package_name == bound.package_name
        && local.package_generation != bound.storage.package_generation
    {
        return Err(ContentError::Operation(
            "local provider Package generation is stale against LoadedApk".to_owned(),
        ));
    }
    Ok(())
}

struct LocalContentProviderRecord {
    info: ContentProviderPublicationInfo,
    endpoint: Arc<dyn ContentProviderEndpoint>,
    endpoint_id: u64,
    binder: Strong<dyn INativeContentProvider>,
    instance: Arc<Mutex<Box<dyn NativeContentProvider>>>,
    publication_phase: LocalProviderPublicationPhase,
    system_registration: Option<LocalProviderComponentKey>,
}

/// ActivityThread's Binder-keyed ArrayMap, not a dictionary-ordered projection of one.
/// ArrayMap.valueAt traverses signed key.hashCode order and appends a new key after every
/// existing collision. The Binder owner supplies the same object identity hash for every
/// wrapper of one IBinder; retaining keys here also retains the original Binder lifetime.
struct BinderArrayMap<V> {
    entries: Vec<BinderArrayMapEntry<V>>,
}

struct BinderArrayMapEntry<V> {
    hash: i32,
    key: SpIBinder,
    value: V,
}

impl<V> Default for BinderArrayMap<V> {
    fn default() -> Self { Self { entries: Vec::new() } }
}

impl<V> BinderArrayMap<V> {
    fn same_binder(left: &SpIBinder, right: &SpIBinder) -> bool {
        // SpIBinder::Ord compares the underlying platform Binder; its PartialEq compares
        // AIBinder wrappers, which may be distinct for the same Binder object.
        left.cmp(right) == std::cmp::Ordering::Equal
    }

    fn contains_key(&self, key: &SpIBinder) -> bool { self.get(key).is_some() }

    fn get(&self, key: &SpIBinder) -> Option<&V> {
        self.entries.iter().find(|entry| Self::same_binder(&entry.key, key))
            .map(|entry| &entry.value)
    }

    fn get_mut(&mut self, key: &SpIBinder) -> Option<&mut V> {
        self.entries.iter_mut().find(|entry| Self::same_binder(&entry.key, key))
            .map(|entry| &mut entry.value)
    }

    fn insert(&mut self, key: SpIBinder, value: V) -> Option<V> {
        let hash = native_binder_death::object_identity_hash_code(&key);
        if let Some(entry) = self.entries.iter_mut().find(|entry| Self::same_binder(&entry.key, &key)) {
            return Some(std::mem::replace(&mut entry.value, value));
        }
        let index = self.entries.partition_point(|entry| entry.hash <= hash);
        self.entries.insert(index, BinderArrayMapEntry { hash, key, value });
        None
    }

    fn remove(&mut self, key: &SpIBinder) -> Option<V> {
        let index = self.entries.iter().position(|entry| Self::same_binder(&entry.key, key))?;
        Some(self.entries.remove(index).value)
    }

    fn values(&self) -> impl Iterator<Item = &V> {
        self.entries.iter().map(|entry| &entry.value)
    }

    fn iter(&self) -> impl Iterator<Item = (&SpIBinder, &V)> {
        self.entries.iter().map(|entry| (&entry.key, &entry.value))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LocalProviderPublicationPhase {
    AwaitingAmsPublication,
    Acknowledging,
    Published,
    Detaching,
}

#[derive(Clone)]
enum RegisteredSystemProviderFactory {
    SettingsCrossPackageImage {
        loaded_identity: loaded_package::LoadedPackageIdentity,
        image: Arc<NativeAppImageHandle>,
        host_factory: Arc<dyn NativeSettingsSystemProviderHostFactory>,
    },
    FrameworkIcons {
        host_factory: Arc<dyn NativeIconsSystemProviderHostFactory>,
    },
}

impl RegisteredSystemProviderFactory {
    fn loaded_identity(&self) -> Option<loaded_package::LoadedPackageIdentity> {
        match self {
            Self::SettingsCrossPackageImage {
                loaded_identity, ..
            } => Some(*loaded_identity),
            Self::FrameworkIcons { .. } => None,
        }
    }

    fn instantiate(
        &self,
        endpoint_id: u64,
        context: &NativeContentProviderContext,
        info: &ContentProviderPublicationInfo,
    ) -> Result<Box<dyn NativeContentProvider>, ActivityThreadStartupError> {
        match self {
            Self::SettingsCrossPackageImage { image, host_factory, .. } => {
                host_factory.instantiate_settings_provider(endpoint_id, context, info,
                    NativeSettingsProviderImage::new(Arc::clone(image))?)
            }
            Self::FrameworkIcons { host_factory } => {
                host_factory.instantiate_icons_provider(endpoint_id, context, info)
            }
        }
    }
}

struct RegisteredSystemProvider {
    info: ContentProviderPublicationInfo,
    endpoint_id: u64,
    factory: RegisteredSystemProviderFactory,
    factory_consumed: bool,
}

#[derive(Clone)]
struct InstalledLocalContentProvider {
    info: ContentProviderPublicationInfo,
    endpoint: Arc<dyn ContentProviderEndpoint>,
    endpoint_id: u64,
    binder: Strong<dyn INativeContentProvider>,
    binder_key: SpIBinder,
    newly_installed: bool,
}

#[derive(Default)]
struct ActivityThreadState {
    bound: Option<BindApplicationData>,
    // Original mCompatibilityInfo supplied by AMS, separate from the same RM value.
    compatibility_info: Option<crate::native_default_compatibility_info_client::CompatibilityInfo>,
    // Original ActivityThread fields; ConfigurationController does not own a second density.
    density_compat_mode: bool,
    current_default_display_dpi: i32,
    /// API-34's framework-loaded system package exists before any D05 AppData projection.
    /// `bound` is populated only if a later D05 consumer needs provider/backup storage facts.
    system_application: Option<SystemApplicationInfo>,
    system_providers_installing: bool,
    system_providers_started: bool,
    services: BinderArrayMap<Arc<ServiceRecord>>,
    provider_by_authority: BTreeMap<crate::native_content_runtime::ProviderKey, SpIBinder>,
    local_providers: BinderArrayMap<LocalContentProviderRecord>,
    local_providers_by_component: BTreeMap<LocalProviderComponentKey, SpIBinder>,
    registered_system_providers: BTreeMap<LocalProviderComponentKey, RegisteredSystemProvider>,
}

struct BackupAgentRuntimeConnectionState {
    controller: Option<Arc<backup_agent::ActivityThreadBackupAgentController>>,
    bound: Option<BindApplicationData>,
}

/// Backup is another post-`systemMain` owner in system_server. This slot retains only
/// ActivityThread's process-local bind facts until the real Package/Backup/application-host
/// dependencies are attached exactly once. Agent callbacks never receive a placeholder runtime.
#[derive(Clone)]
struct BackupAgentRuntimeConnection {
    start_seq: u64,
    loaded_packages: Arc<loaded_package::LoadedPackageRegistry>,
    main_handler: Arc<Mutex<Option<TypedHandler<ActivityThreadEvent>>>>,
    state: Arc<Mutex<BackupAgentRuntimeConnectionState>>,
}

impl BackupAgentRuntimeConnection {
    fn unattached(
        start_seq: u64,
        loaded_packages: Arc<loaded_package::LoadedPackageRegistry>,
    ) -> Self {
        Self {
            start_seq,
            loaded_packages,
            main_handler: Arc::new(Mutex::new(None)),
            state: Arc::new(Mutex::new(BackupAgentRuntimeConnectionState {
                controller: None,
                bound: None,
            })),
        }
    }

    fn attach_main_handler(
        &self,
        main_handler: TypedHandler<ActivityThreadEvent>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.main_handler);
        if slot.is_some() {
            return Err("BackupAgent main Handler was attached more than once".to_owned());
        }
        *slot = Some(main_handler);
        Ok(())
    }

    fn attach(&self, dependencies: NativeBackupAgentRuntimeDependencies) -> Result<(), String> {
        let mut state = lock_unpoisoned(&self.state);
        if state.controller.is_some() {
            return Err(
                "ActivityThread BackupAgent runtime was attached more than once".to_owned(),
            );
        }
        let main_handler = lock_unpoisoned(&self.main_handler)
            .clone()
            .ok_or_else(|| "BackupAgent main Handler was not attached".to_owned())?;
        let controller = backup_agent::ActivityThreadBackupAgentController::new(
            self.start_seq,
            dependencies,
            self.loaded_packages.clone(),
        );
        controller.attach_main_handler(main_handler)?;
        if let Some(bound) = state.bound.as_ref() {
            controller.bind(bound)?;
        }
        state.controller = Some(controller);
        Ok(())
    }

    fn bind(&self, data: &BindApplicationData) -> Result<(), String> {
        let mut state = lock_unpoisoned(&self.state);
        if state.bound.is_some() {
            return Err("BackupAgent bind facts were installed more than once".to_owned());
        }
        if let Some(controller) = state.controller.as_ref() {
            controller.bind(data)?;
        }
        state.bound = Some(data.clone());
        Ok(())
    }

    fn update_bound_storage(&self, storage: &ApplicationStorageData) -> Result<(), String> {
        let mut state = lock_unpoisoned(&self.state);
        let controller = state.controller.clone();
        let bound = state.bound.as_mut().ok_or_else(|| {
            "BackupAgent storage update arrived before bindApplication".to_owned()
        })?;
        if storage.package_name != bound.package_name
            || storage.uid != bound.uid
            || storage.user_id != bound.user_id
        {
            return Err("BackupAgent storage update changed bound process identity".to_owned());
        }
        if let Some(controller) = controller.as_ref() {
            controller.update_bound_storage(storage)?;
        }
        bound
            .bound_loaded_package
            .update_storage(storage)
            .map_err(|error| error.to_string())?;
        bound.storage = storage.clone();
        Ok(())
    }

    fn require(
        &self,
        operation: &str,
    ) -> Result<Arc<backup_agent::ActivityThreadBackupAgentController>, String> {
        lock_unpoisoned(&self.state)
            .controller
            .clone()
            .ok_or_else(|| {
                format!("{operation} requires the BackupAgent runtime before it is attached")
            })
    }
}

struct ContextCleanupInfo {
    context: NativeApplicationContext,
    who: Vec<u16>,
    what: String,
    // Fold the Context's original mMainThread edge back into this outward message.
    // Its same dispatcher remains alive through queue retirement.
    _main_thread: Arc<ActivityThreadDispatcher>,
    // Same getOuterContext allocation/image: the Context field points weakly inward,
    // while this original queued cleanup is an outward consumer after mActivities removal.
    _outer: native_application_abi::SharedReference,
}

struct ServiceCreateData { token: SpIBinder, info: ServiceInfo }
struct ServiceBindingData {
    token: SpIBinder,
    intent: Mutex<crate::native_intent::ParcelledIntent>,
    rebind: bool,
    // Original BindServiceData holds the sequence through Message recycle.
    #[allow(dead_code)]
    bind_sequence: u64,
}

enum ActivityThreadEvent {
    SetCoreSettings(Arc<Option<crate::native_bundle_object::BundleReference>>),
    SetContentCaptureOptionsCallback(String),
    ExecuteClientTransaction(activity_transaction::ClientTransaction),
    RelaunchActivity(SpIBinder),
    EnterAnimationComplete(Option<SpIBinder>),
    CleanUpSystemUiContext(NativeApplicationContext),
    CleanUpContext(Arc<ContextCleanupInfo>),
    ExecuteConfigurationTransaction(Arc<configuration_controller::ConfigurationChangeItem>),
    BindApplication(BindApplicationData),
    UpdateApplicationStorage(ApplicationStorageData),
    #[cfg(target_os = "android")]
    ApplicationInfoChanged(Arc<crate::native_package_client::ApplicationResources>),
    LowMemory,
    TrimMemory(i32),
    Exit,
    Crash {
        message: String,
        type_id: i32,
        // API-34 carries Bundle extras here, not ParcelableCrashInfo. The current Native
        // transport preserves its opaque owner bytes for ordering only; ActivityThread must not
        // reinterpret them as a Throwable or an exact RuntimeInit crash projection.
        _opaque_owner_payload: Vec<u8>,
    },
    CreateService(Arc<ServiceCreateData>),
    ServiceArgs {
        token: SpIBinder,
        // The original H.SERVICE_ARGS owns one message payload. Indirection
        // changes only Rust enum storage, not the token/Intent/image identities
        // or their queue, cancellation and dispatch ownership.
        args: Box<ServiceStartArgs>,
    },
    BindService(Arc<ServiceBindingData>),
    UnbindService(Arc<ServiceBindingData>),
    StopService(Arc<SpIBinder>),
    TimeoutService {
        token: SpIBinder,
        start_id: i32,
    },
    RegisteredReceiver {
        receiver: Arc<RegisteredReceiverRecord>,
        delivery: Arc<receiver_delivery::RegisteredReceiverArgs>,
    },
    ManifestReceiver {
        info: ReceiverInfo,
        delivery: Arc<receiver_delivery::RegisteredReceiverArgs>,
    },
    PackageBroadcast {
        command: i32,
        packages: Vec<String>,
    },
    InstallProvider(ContentProviderPublicationInfo),
    UnstableProviderDied(Strong<dyn INativeContentProvider>),
    CreateBackupAgent {
        request: NativeBackupAgentScheduleRequest,
        callback: Strong<dyn INativeBackupAgentConnectionCallback>,
    },
    DestroyBackupAgent {
        target_user_id: i32,
        package_name: String,
        connection_generation: u64,
    },
    BackupAgentTask(Box<dyn FnOnce() + Send + 'static>),
    Connection {
        connection: Arc<ServiceConnectionInner>,
        component: Arc<ComponentName>,
        endpoint: Option<SpIBinder>,
        dead: bool,
    },
    ConnectionDied {
        connection: Arc<ServiceConnectionInner>,
        component: Arc<ComponentName>,
        endpoint: SpIBinder,
    },
    Fatal(String),
}

struct BroadcastPendingResultState {
    result: BroadcastResult,
    finished: bool,
    // PendingResult.mReceiverClassName is null until a traced goAsync assigns it.
    receiver_class_name: Option<Arc<str>>,
}

struct BroadcastPendingResultInner {
    manager: Strong<dyn INativeActivityManager>,
    component: bool,
    ordered: bool,
    initial_sticky: bool,
    assume_delivered: bool,
    sending_user_id: i32,
    sending_uid: Option<u32>,
    sending_package: Option<String>,
    finish_on_return: AtomicBool,
    state: parking_lot::ReentrantMutex<std::cell::RefCell<BroadcastPendingResultState>>,
}

impl BroadcastPendingResultInner {
    fn finish(self: &Arc<Self>) -> Result<(), ReceiverCallbackError> {
        if native_trace_client::is_tag_enabled(native_trace_client::TAG_ACTIVITY_MANAGER) {
            let class = self.state.lock().borrow().receiver_class_name.clone();
            let name = format!("PendingResult#finish#ClassName:{}", class.as_deref().unwrap_or("null"));
            native_trace_client::trace_counter(native_trace_client::TAG_ACTIVITY_MANAGER,
                Some(&name), 1);
        }
        if self.component && crate::native_queued_work::has_pending_work() {
            let pending = self.clone();
            return crate::native_queued_work::queue(crate::native_queued_work::Work::new(move || {
                pending.send_finished().map_err(|status| {
                    match native_binder_death::proxy::into_uncaught_exception(status) {
                        Ok(original) => unsafe { native_handler_runtime::CallbackFailure::from_uncaught(original) },
                        Err(status) => native_handler_runtime::CallbackFailure::new(status),
                    }
                })
            }), false).map_err(Into::into);
        }
        self.send_finished().map_err(Into::into)
    }

    /// Mirrors `BroadcastReceiver.PendingResult.sendFinished()` from ActivityThread's component
    /// callback exception catch block.
    ///
    /// This is deliberately distinct from [`Self::finish`].  API 34 calls `sendFinished()`
    /// directly when `BroadcastReceiver.onReceive()` throws, so it neither waits for nor queues
    /// application `QueuedWork`; it also ignores an ActivityManager `RemoteException`.  The
    /// caller needs the `already finished` result because source would throw that local state
    /// error before it could propagate the component exception.
    fn finish_after_callback_exception(&self) -> Result<(), String> {
        self.send_finished().map_err(|status| format!("sendFinished failed: {status:?}"))
    }

    fn send_finished(&self) -> binder::Result<()> {
        // PendingResult.this remains held across the Binder call; no RefCell borrow crosses it.
        let monitor = self.state.lock();
        let result = {
            let mut state = monitor.borrow_mut();
            if state.finished {
                return Err(illegal_state("Broadcast already finished"));
            }
            state.finished = true;
            if self.ordered {
                state.result.clone()
            } else {
                BroadcastResult::default()
            }
        };
        if !self.assume_delivered {
            // Original catch covers RemoteException only, not an unchecked owner exception.
            if let Err(status) = self.manager.r#finishReceiver(&broadcast_result_to_wire(&result)) {
                if !native_binder_death::is_remote_aidl_exception_status(&status) {
                    return Err(status);
                }
            }
        }
        Ok(())
    }

    fn result(&self) -> BroadcastResult {
        self.state.lock().borrow().result.clone()
    }

    fn set_result(&self, result: BroadcastResult) -> Result<(), String> {
        let monitor = self.state.lock();
        let mut state = monitor.borrow_mut();
        state.result = result;
        Ok(())
    }

    fn abort(&self, abort: bool) -> Result<(), String> {
        let monitor = self.state.lock();
        let mut state = monitor.borrow_mut();
        state.result.abort = abort;
        Ok(())
    }
}

/// PendingResult installed for one BroadcastReceiver callback.
pub struct BroadcastPendingResult {
    inner: Arc<BroadcastPendingResultInner>,
    callback_class_name: Option<Arc<str>>,
}

impl BroadcastPendingResult {
    fn new(
        manager: Strong<dyn INativeActivityManager>,
        delivery: &BroadcastDelivery,
        component: bool,
    ) -> Self {
        Self {
            inner: Arc::new(BroadcastPendingResultInner {
                manager,
                component,
                ordered: delivery.ordered,
                initial_sticky: delivery.initial_sticky,
                assume_delivered: delivery.assume_delivered,
                sending_user_id: delivery.sending_user_id,
                sending_uid: delivery.sending_uid,
                sending_package: delivery.sending_package.clone(),
                finish_on_return: AtomicBool::new(true),
                state: parking_lot::ReentrantMutex::new(std::cell::RefCell::new(BroadcastPendingResultState {
                    result: delivery.result.clone(),
                    finished: false,
                    receiver_class_name: None,
                })),
            }),
            callback_class_name: None,
        }
    }

    pub fn result(&self) -> BroadcastResult {
        self.inner.result()
    }

    pub fn set_result(&self, result: BroadcastResult) -> Result<(), String> {
        self.inner.set_result(result)
    }

    pub fn abort_broadcast(&self) -> Result<(), String> {
        self.inner.abort(true)
    }

    pub fn clear_abort_broadcast(&self) -> Result<(), String> {
        self.inner.abort(false)
    }

    pub fn is_ordered(&self) -> bool {
        self.inner.ordered
    }

    pub fn is_initial_sticky(&self) -> bool {
        self.inner.initial_sticky
    }

    pub fn sending_user_id(&self) -> i32 {
        self.inner.sending_user_id
    }

    pub fn sending_uid(&self) -> Option<u32> {
        self.inner.sending_uid
    }

    pub fn sending_package(&self) -> Option<&str> {
        self.inner.sending_package.as_deref()
    }

    /// Detaches this delivery from the receiver return path like BroadcastReceiver.goAsync().
    pub fn go_async(&mut self) -> Result<Option<BroadcastAsyncResult>, String> {
        if !self.inner.finish_on_return.swap(false, Ordering::AcqRel) {
            return Ok(None);
        }
        if native_trace_client::is_tag_enabled(native_trace_client::TAG_ACTIVITY_MANAGER) {
            let class = self.callback_class_name.clone().ok_or_else(||
                "goAsync receiver's actual class metadata is not paired".to_owned())?;
            self.inner.state.lock().borrow_mut().receiver_class_name = Some(class.clone());
            let name = format!("BroadcastReceiver#goAsync#ClassName:{class}");
            native_trace_client::trace_counter(native_trace_client::TAG_ACTIVITY_MANAGER,
                Some(&name), 1);
        }
        Ok(Some(BroadcastAsyncResult {
            inner: Arc::clone(&self.inner),
        }))
    }

    fn finish_after_callback(&self) -> Result<(), ReceiverCallbackError> {
        if self.inner.finish_on_return.load(Ordering::Acquire) {
            self.inner.finish()
        } else {
            Ok(())
        }
    }
}

/// Detached ordered-broadcast result returned by `go_async`; callers must finish it explicitly.
pub struct BroadcastAsyncResult {
    inner: Arc<BroadcastPendingResultInner>,
}

impl BroadcastAsyncResult {
    pub fn result(&self) -> BroadcastResult {
        self.inner.result()
    }

    pub fn set_result(&self, result: BroadcastResult) -> Result<(), String> {
        self.inner.set_result(result)
    }

    pub fn abort_broadcast(&self) -> Result<(), String> {
        self.inner.abort(true)
    }

    pub fn clear_abort_broadcast(&self) -> Result<(), String> {
        self.inner.abort(false)
    }

    pub fn finish(&self) -> Result<(), String> {
        self.inner.finish().map_err(|error| error.to_string())
    }
}

#[derive(Clone, Copy)]
enum ProviderHost<'a> {
    Application(&'a BindApplicationData),
    System(&'a SystemApplicationInfo),
}

/// Owner-specific view of a registered original SplashScreenManagerGlobal. This is
/// not constructed by ActivityThread; only the original lazy SplashScreen constructor
/// registers its same object. Nonnull manager production remains outside this Home input.
pub trait SplashScreenManagerGlobal: Send + Sync + 'static {
    /// Removes the first matching original SplashScreenImpl under its own global monitor.
    /// # Safety
    /// Called synchronously on this ActivityThread's actual main H.
    unsafe fn token_destroyed(&self, token: Option<&SpIBinder>) -> Result<(), native_handler_runtime::CallbackFailure>;
    /// Reads the original listener on the same manager and token, not a default false.
    /// # Safety
    /// Called synchronously on this ActivityThread's actual main H.
    unsafe fn contains_exit_listener(&self, token: Option<&SpIBinder>) -> Result<bool, native_handler_runtime::CallbackFailure>;
}

struct ActivityThreadDispatcher {
    // Original mH, installed alongside its one local dispatcher. This is a same-identity
    // producer reference, not another Handler or an event/Activity map.
    main_handler: Mutex<Option<TypedHandler<ActivityThreadEvent>>>,
    // Original one mExecutor over the SAME H, not an executor per getter.
    main_executor:Mutex<Option<Arc<HandlerExecutor>>>,
    // Original mSystemThread, assigned by the two attach paths before current publication.
    system_thread: bool,
    // The same original mLastProcessState as ApplicationThread's direct Binder update.
    process_state: Arc<activity_process_state::ActivityProcessState>,
    // Original mNetworkPolicyLock/mNetworkBlockSeq, distinct from mAppThread and H.
    network_policy: Arc<network_policy::NetworkPolicyState>,
    // Original AtomicInteger; LaunchActivityItem pre/postExecute update this process field.
    num_launching_activities: AtomicI32,
    // Original synchronized ArrayMap mActivitiesToBeDestroyed, including its null key.
    activities_to_be_destroyed: Mutex<(BinderArrayMap<Arc<dyn activity_transaction::ClientTransactionItem>>,
        Option<Arc<dyn activity_transaction::ClientTransactionItem>>)>,
    activities_to_be_destroyed_monitor: native_monitor_client::Monitor,
    // Original independently synchronized mOnPauseListeners; keys retain the actual
    // Activity component capability, not a Binder/token lookup or copied lifecycle.
    on_pause_listeners: activity_paused_listener::OnPauseListeners,
    // Original nullable mSplashScreenGlobal. Activity ctor/superCreate/FallbackHome
    // do not call getSplashScreen; its lazy class constructor alone registers here.
    // This is a nullable original field, not a successful manager substitute.
    splash_screen_global: Mutex<Option<Arc<dyn SplashScreenManagerGlobal>>>,
    // Original mInstrumentation is one process object, constructed at attach(true) or
    // the default handleBindApplication point, never lazily by a Launch/Resume receiver.
    instrumentation: Mutex<Option<Arc<crate::native_activity::Instrumentation>>>,
    // Opaque ownership projection of this same mH's main Rc. Foreign threads may only
    // retain/release it; Activity/Instrumentation dereference it on the original main owner.
    main_thread_reference: Mutex<Option<crate::native_handler_runtime_owner::MainQueueLocalLease<
        dyn crate::native_activity::ActivityMainThread>>>,
    configuration_controller: Mutex<configuration_controller::State>,
    // Original mPendingOverrideConfigs is shared with Binder-thread preExecute;
    // it is not a second main-Rc map or an Activity/token payload registry.
    pending_activity_configurations: Mutex<BinderArrayMap<crate::native_configuration::ConfigurationReference>>,
    relaunching_activities: Mutex<BinderArrayMap<crate::native_application_thread_client::launch_activity_transport::ActivityRelaunchData>>,
    // Original ActivityThread.this monitor for system Context getters and per-display UI cache.
    // It is distinct from the dispatcher event-state lock and from ResourcesManager.mLock.
    system_contexts: parking_lot::ReentrantMutex<std::cell::RefCell<std::collections::BTreeMap<i32, Arc<NativeApplicationContext>>>>,
    // Original mSystemContext, not the bind application's Context or the per-display
    // mSystemUiContexts map. The existing ActivityThread.this monitor guards publication.
    system_context: Mutex<Option<NativeApplicationContext>>,
    // The original mCoreSettings Bundle and mCoreSettingsLock, shared by H and the
    // AppGlobals readers; not a second, int-only projection of the same settings.
    core_settings: crate::native_activity_thread_package_manager::CoreSettingsState,
    // Original mGetProviderKeys: shared by every Context resolver and the direct
    // ApplicationThread publication callback, not by ContentResolver's local cache.
    provider_request_keys: Mutex<BTreeMap<crate::native_content_runtime::ProviderKey, Arc<ProviderRequestKey>>>,
    manager: ActivityManagerConnection,
    // systemMain installs the framework default Application at construction. A launched process
    // installs exactly one object from its verified package image during bindApplication.
    application_context: NativeApplicationContext,
    // Native's early process Context is not a completed ContextImpl. Retain the
    // same AT routes until LoadedApk supplies this Context's ApplicationInfo;
    // the real resolver is constructed there, before Application publication.
    content_resolver_authorities: Mutex<Option<NativeContentProviderResolverAuthorities>>,
    loaded_packages: Arc<loaded_package::LoadedPackageRegistry>,
    system_sync_job_constructor: Arc<Mutex<Option<Arc<dyn NativeSystemSyncJobServiceConstructor>>>>,
    content_providers: ContentProviderRuntimeConnection,
    backup_agents: BackupAgentRuntimeConnection,
    // Launched applications require the product StrictMode owner. systemMain deliberately has no
    // initializer because API 34 does not run application-bind defaults for system_server.
    runtime_initializer: Option<Arc<dyn NativeActivityThreadRuntimeInitializer>>,
    // Installed once for a launched process after its main Handler exists and before
    // attachApplication. Package-image lifecycle callbacks use it only for a complete V2 exact
    // managed-uncaught-crash outcome; systemMain deliberately has no application crash sink.
    native_image_crash_sink:
        Mutex<Option<Arc<dyn app_image_components::NativeImageUncaughtCrashSink>>>,
    // Concrete process-local Instrumentation/Profiler state used by the exact app-image crash
    // path. Launched applications bind it to their retained LoadedPackage/image tuple before any
    // image component constructor runs; systemMain has no managed app-image crash ingress.
    crash_runtime: Option<Arc<NativeActivityThreadCrashRuntime>>,
    // Launched applications always enter API-34's bind-time disk-write lease, even when the
    // provider list is empty. systemMain never enters bindApplication and therefore has none.
    startup_policy: Option<Arc<dyn NativeContentProviderStartupPolicy>>,
    application_thread_binder: Mutex<Option<SpIBinder>>,
    expected_identity: Option<ExpectedProcessIdentity>,
    state: Mutex<ActivityThreadState>,
    start_seq: u64,
}

/// Original ActivityThread.isSystem; a not-yet-attached current ActivityThread is legal false.
pub fn is_system() -> Result<bool, native_handler_runtime::CallbackFailure> {
    Ok(crate::native_activity_thread_package_manager::is_system())
}

impl context::ActivityThreadContext for ActivityThreadDispatcher{
    fn main_executor(&self)->Result<Arc<HandlerExecutor>,native_handler_runtime::CallbackFailure>{
        lock_unpoisoned(&self.main_executor).clone().ok_or_else(||
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "NativeBoundary: original ActivityThread.mExecutor has not been initialized")))
    }
    fn application_thread(&self)->Result<SpIBinder,native_handler_runtime::CallbackFailure>{
        lock_unpoisoned(&self.application_thread_binder).clone().ok_or_else(||
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "NativeBoundary: original ActivityThread.mAppThread has not been constructed")))
    }
}
impl ActivityThreadDispatcher {
    fn set_content_capture_options_callback(&self, _package: String)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        // The currently selected startup does not publish this service. Preserve the actual
        // ServiceManager lookup: neither null bind options nor a core UID implies absent Binder.
        let service = native_framework_service_manager::get_service("content_capture")
            .map_err(|error| native_binder_death::failure::status_to_callback_failure(
                Status::from_ndk_fields(error.exception_code, error.transaction_error,
                    error.service_specific_error, Some(&error.message), None)))?;
        if service.is_none() { return Ok(()); }
        Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "ActivityThread ContentCapture options callback non-null service receiver is unpaired")))
    }
    fn system_context(&self) -> Result<NativeApplicationContext, native_handler_runtime::CallbackFailure> {
        let _monitor = self.system_contexts.lock();
        if let Some(context) = lock_unpoisoned(&self.system_context).clone() {
            return Ok(context);
        }
        let authorities = lock_unpoisoned(&self.content_resolver_authorities).clone()
            .ok_or_else(|| ActivityThreadStartupError::from(
                "ActivityThread ContentResolver constructor authorities are not attached")
                .into_callback_failure())?;
        let main_handler = lock_unpoisoned(&self.main_handler).clone()
            .ok_or_else(|| ActivityThreadStartupError::from(
                "ActivityThread H is not attached for Context construction")
                .into_callback_failure())?;
        // getSystemContext constructs its own LoadedApk/ApplicationInfo and resolver.
        // The bind application's Context is still unfinished at this original point.
        extern "C" { fn getuid() -> u32; }
        let context = self.application_context.create_system_context_for_activity_thread(
            |context| construct_application_content_resolver(context, &authorities,
                main_handler.handler(), unsafe { getuid() }, "android".to_owned())
                .map_err(ActivityThreadStartupError::into_callback_failure))?;
        *lock_unpoisoned(&self.system_context) = Some(context.clone());
        Ok(context)
    }

    fn count_launching_activities(&self, count: i32) {
        self.num_launching_activities.fetch_add(count, Ordering::SeqCst);
    }

    fn update_process_state(&self, state: i32, from_ipc: bool) {
        self.process_state.update(state, from_ipc);
    }

    fn activity_destroy_item(&self, token: &SpIBinder)
        -> Option<Arc<dyn activity_transaction::ClientTransactionItem>> {
        let _monitor = self.activities_to_be_destroyed_monitor.enter();
        lock_unpoisoned(&self.activities_to_be_destroyed).0.get(token).cloned()
    }

    fn put_activity_destroy_item(&self, token: Option<&SpIBinder>,
        item: Arc<dyn activity_transaction::ClientTransactionItem>) {
        let _monitor = self.activities_to_be_destroyed_monitor.enter();
        let previous = {
            let mut map = lock_unpoisoned(&self.activities_to_be_destroyed);
            match token { Some(token) => map.0.insert(token.clone(), item),
                None => map.1.replace(item) }
        };
        // Keep the original map monitor, but never retire an item/Binder lease while
        // holding the extra Rust field guard.
        drop(previous);
    }

    fn remove_activity_destroy_item(&self, token: &SpIBinder)
        -> Option<Arc<dyn activity_transaction::ClientTransactionItem>> {
        let _monitor = self.activities_to_be_destroyed_monitor.enter();
        lock_unpoisoned(&self.activities_to_be_destroyed).0.remove(token)
    }

    fn main_thread_reference(&self) -> crate::native_handler_runtime_owner::MainQueueLocalLease<
        dyn crate::native_activity::ActivityMainThread> {
        lock_unpoisoned(&self.main_thread_reference).as_ref()
            .expect("attach installed the actual main H before Instrumentation or Activity")
            .clone()
    }

    fn instrumentation(&self) -> Option<Arc<crate::native_activity::Instrumentation>> {
        lock_unpoisoned(&self.instrumentation).clone()
    }

    fn initialize_default_instrumentation(&self) {
        let instrumentation = crate::native_activity::Instrumentation::new();
        instrumentation.basic_init(self.main_thread_reference());
        // Publish only after original basicInit. No field guard spans the constructor or
        // a lease operation; replacing a previous object retires it outside the field lock.
        let previous = lock_unpoisoned(&self.instrumentation).replace(instrumentation);
        drop(previous);
    }

    fn current_package_name(&self) -> Option<String> {
        // Synthetic system provider/backup facts are not mBoundApplication. Only the
        // original application's bind point establishes that field.
        self.expected_identity.as_ref()?;
        lock_unpoisoned(&self.state).bound.as_ref()
            .map(|bound| bound.bound_application_info.package_name.clone())
    }

    fn provider_request_key(&self, authority: &str, user_id: i32) -> Arc<ProviderRequestKey> {
        let key = crate::native_content_runtime::ProviderKey { authority: authority.to_owned(), user_id };
        lock_unpoisoned(&self.provider_request_keys).entry(key)
            .or_insert_with(|| Arc::new(ProviderRequestKey::default())).clone()
    }

    fn clean_up_system_ui_context(&self, context: NativeApplicationContext)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        context.remove_context_registrations_for_cleanup().map_err(|message|
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, message)))?;
        self.on_system_ui_context_cleanup(&context);
        Ok(())
    }
    fn on_system_ui_context_cleanup(&self, context: &NativeApplicationContext) {
        let monitor = self.system_contexts.lock();
        let key = monitor.borrow().iter().find_map(|(id, value)|
            value.same_context(context).then_some(*id));
        if let Some(key) = key { monitor.borrow_mut().remove(&key); }
    }

    unsafe fn schedule_context_cleanup(self: &Arc<Self>, context: &NativeApplicationContext,
        who: &[u16], what: &str) -> Result<(), native_handler_runtime::CallbackFailure> {
        let cleanup = Arc::new(ContextCleanupInfo { context: context.clone(),
            who: who.to_vec(), what: what.to_owned(), _main_thread: self.clone(),
            _outer: native_application_abi::SharedReference::from_owned(context.outer_context_reference()?) });
        let handler = lock_unpoisoned(&self.main_handler).as_ref()
            .expect("attach installed the same ActivityThread H before Context publication").clone();
        // Typed dispatch takes its event before returning. Original Message.obj must
        // still retain this same cleanup/Context/outer image until Looper recycle:
        // the escaping same-H view puts that Arc in MessageRecord.handler_source.
        // Never store this outward view back in the resident mH field.
        let owned_handler = crate::native_handler_runtime_owner::handler_with_source_lease(
            handler.handler().clone().into_owned_native_handle(),
            native_application_abi::SourceLease::Rust(cleanup.clone()));
        let handler = Handler::from_owned_native_handle(owned_handler).typed(self.clone());
        match handler.send(ActivityThreadEvent::CleanUpContext(cleanup.clone()),
            MessageOptions { what: 119, ..MessageOptions::default() }) {
            Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_handler_runtime::HandlerError::CallbackFailed(error)) =>
                Err(error),
            Err(error) => Err(native_handler_runtime::CallbackFailure::new(error)),
        }
    }

    fn clean_up_context(&self, cleanup: Arc<ContextCleanupInfo>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        // Same original H invocation and same queued whole Context/component root.
        unsafe { cleanup.context.perform_final_cleanup(&cleanup.who, &cleanup.what) }
    }
    fn remove_context_registrations(&self, context: &NativeApplicationContext,
        who: &[u16], what: &str) -> Result<(), native_handler_runtime::CallbackFailure> {
        // Original policy read precedes the LoadedApk receiver monitor/remove.
        let report_leaks = crate::native_strictmode_runtime::NativeStrictMode::vm_detection_enabled(
            crate::native_strictmode_runtime::DETECT_VM_REGISTRATION_LEAKS)
            .map_err(crate::native_strictmode_runtime::NativeStrictModeVmError::into_callback_failure)?;
        context.remove_receiver_registrations(|receiver| {
            receiver.report_registration_leak(who, what, report_leaks)?;
            self.manager.require("removeContextRegistrations").r#unregisterReceiver(&receiver.as_binder())
                .map_err(|status| ContextReceiverError::from(status).into_callback_failure())
        })?;
        context.remove_service_registrations(|dispatcher| {
            dispatcher.report_registration_leak(who, what, report_leaks)?;
            self.manager.require("removeContextRegistrations").r#unbindService(&dispatcher.as_binder())
                .map_err(|status| {
                    let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
                        native_binder_death::remote_exception::rethrow_from_system_server(status)
                    } else { status };
                    native_binder_failure_sdk::status_to_callback_failure(status)
                })?;
            // Original final cleanup orders AMS unbind before doForget,
            // unlike explicit Context.unbindService's forget-before-IPC.
            dispatcher.forget(); Ok(())
        })
    }
    fn receiver_dispatcher(self: &Arc<Self>, context: &NativeApplicationContext,
        receiver: &NativeBroadcastReceiverObject, handler: &Handler,
        dispatch: RegisteredReceiverDispatch) -> Result<NativeRegisteredReceiver, ContextReceiverError> {
        let instrumentation = self.instrumentation();
        let entry = context.receiver_dispatcher(&receiver.identity, handler, |outer| {
            let receiver = receiver.for_registration()?;
            let (token, record) = new_registered_receiver(&receiver, dispatch, outer, instrumentation, context);
            Ok(Arc::new(ContextReceiverDispatcher { token, record }) as Arc<dyn context::LoadedApkReceiverDispatcher>)
        }).map_err(ContextReceiverError::Original)?;
        let outer = entry.outer_reference();
        Ok(NativeRegisteredReceiver {
            token: entry.as_binder(), context: context.clone(),
            receiver: entry.as_any().downcast_ref::<ContextReceiverDispatcher>()
                .ok_or_else(|| ContextReceiverError::Native(
                    "LoadedApk receiver dispatcher has a different declaring Runtime allocation".into()))?
                .record.receiver.clone(),
            dispatcher: Arc::downgrade(self), manager: self.manager.require("broadcastReceiver"),
            _outer: Some(unsafe { native_application_abi::SharedReference::from_owned(outer) }),
        })
    }
    fn publish_current(self: &Arc<Self>) {
        use crate::native_activity_thread_current_abi as current;
        unsafe fn system_thread(object: *const std::ffi::c_void) -> bool {
            (*object.cast::<ActivityThreadDispatcher>()).system_thread
        }
        unsafe fn package_name(object: *const std::ffi::c_void) -> Option<String> {
            (*object.cast::<ActivityThreadDispatcher>()).current_package_name()
        }
        unsafe fn core_setting(object: *const std::ffi::c_void, key: &str, default: i32)
            -> Result<i32, native_handler_runtime::CallbackFailure> {
            (*object.cast::<ActivityThreadDispatcher>()).core_settings.get_int(key, default)
        }
        unsafe fn core_setting_float(object: *const std::ffi::c_void, key: &str, default: f32)
            -> Result<f32, native_handler_runtime::CallbackFailure> {
            (*object.cast::<ActivityThreadDispatcher>()).core_settings.get_float(key, default)
        }
        unsafe fn main_handler(object: *const std::ffi::c_void) -> (Handler,
            Weak<dyn std::any::Any + Send + Sync>) {
            // publish_current transfers this constructor-issued Dispatcher Arc;
            // Current's retained Reference roots it through this synchronous read.
            // The transient owner is rooted by Current through this read. Return
            // an inward constructor binding, never a source-bearing resident H.
            Arc::increment_strong_count(object.cast::<ActivityThreadDispatcher>());
            let owner = Arc::from_raw(object.cast::<ActivityThreadDispatcher>());
            let resident = lock_unpoisoned(&owner.main_handler).as_ref()
                .expect("constructed ActivityThread publishes its original H")
                .handler().clone();
            let source: Arc<dyn std::any::Any + Send + Sync> = owner;
            (resident, Arc::downgrade(&source))
        }
        unsafe fn instrumentation(object: *const std::ffi::c_void) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
            lock_unpoisoned(&(*object.cast::<ActivityThreadDispatcher>()).instrumentation).clone()
                .map(|instrumentation| instrumentation as Arc<dyn std::any::Any + Send + Sync>)
        }
        unsafe fn activity(object: *const std::ffi::c_void, token: Option<&SpIBinder>)
            -> Option<native_application_abi::Reference> {
            let owner = &*object.cast::<ActivityThreadDispatcher>();
            owner.main_thread_reference().borrow_on_owner().activity(token)
        }
        unsafe fn task_fragment(object: *const std::ffi::c_void, token: Option<&SpIBinder>)
            -> Option<SpIBinder> {
            let owner = &*object.cast::<ActivityThreadDispatcher>();
            owner.main_thread_reference().borrow_on_owner().activity_task_fragment_token(token)
        }
        unsafe extern "C" fn release(object: *const std::ffi::c_void) {
            drop(Arc::from_raw(object.cast::<ActivityThreadDispatcher>()));
        }
        unsafe extern "C" fn process_name(object: *const std::ffi::c_void,
            context: *mut std::ffi::c_void, report: current::ProcessName) {
            let owner = &*object.cast::<ActivityThreadDispatcher>();
            // System's later synthetic provider/backup facts in State.bound are not Java's
            // mBoundApplication. Only the application's actual bind establishes that field.
            let name = if owner.expected_identity.is_none() { None } else {
                lock_unpoisoned(&owner.state).bound.as_ref().map(|data| data.process_name.clone())
            };
            let units = name.as_ref().map(|name| name.to_utf16_vec());
            match units {
                Some(units) => report(context, true, units.as_ptr(), units.len()),
                None => report(context, false, std::ptr::null(), 0),
            }
        }
        unsafe extern "C" fn stop_profiling(object: *const std::ffi::c_void) {
            let owner = &*object.cast::<ActivityThreadDispatcher>();
            owner.crash_runtime.as_ref().expect("constructed ActivityThread profiler field")
                .stop_profiling();
        }
        unsafe {
            crate::native_activity_thread_package_manager::publish_current_activity_thread(current::Reference {
                object: Arc::into_raw(self.clone()).cast(), release, process_name, stop_profiling,
            }, system_thread, package_name, core_setting, core_setting_float, main_handler, instrumentation, activity, task_fragment);
        }
    }
    fn context_bind_service(&self, handler: &TypedHandler<ActivityThreadEvent>,
        connection: &NativeServiceConnection, request: BindServiceRequest) -> Result<bool, String> {
        self.bind_service_in_context(&self.application_context,
            context::ServiceDispatcherTarget::Handler(handler.handler().clone()),
            ServiceConnectionDispatch::Handler(handler.handler().clone()), connection, request)
            .map_err(|error| error.to_string())
    }

    fn bind_service_in_context(&self, context: &NativeApplicationContext,
        target: context::ServiceDispatcherTarget, dispatch: ServiceConnectionDispatch,
        connection: &NativeServiceConnection, request: BindServiceRequest) -> Result<bool, ContextBindError> {
        let dispatcher = self.service_dispatcher_in_context(context, target, dispatch, connection, request.flags)?;
        self.bind_service_with_dispatcher(context, dispatcher, request, || Ok(()))
    }

    fn service_dispatcher_in_context(&self, context: &NativeApplicationContext,
        target: context::ServiceDispatcherTarget, dispatch: ServiceConnectionDispatch,
        connection: &NativeServiceConnection, flags: u64)
        -> Result<Arc<dyn context::LoadedApkServiceDispatcher>, ContextBindError> {
        let callbacks = connection.callbacks().clone();
        context.service_dispatcher(connection, target, flags, || {
                let (inner, binder) = new_service_connection_dispatcher(dispatch, callbacks);
                Arc::new(ContextServiceDispatcher { inner, binder })
            }).map_err(ContextBindError::Local)
    }

    fn start_service(&self, request: StartServiceRequest) -> binder::Result<Option<ComponentName>> {
        let wire = WireServiceRequest {
            intent: intent_to_aidl(&request.intent),
            ownerPayload: request.owner_payload,
            callingPackage: request.calling_package,
            callingFeatureId: request.calling_feature_id,
            userId: request.user_id,
            requireForeground: request.require_foreground,
        };
        self.manager
            .require("startService")
            .r#startService(&wire)
            .map(|component| component.as_ref().map(component_from_aidl))
    }

    fn bind_service_with_dispatcher(&self, context: &NativeApplicationContext,
        dispatcher: Arc<dyn context::LoadedApkServiceDispatcher>, mut request: BindServiceRequest,
        prepare: impl FnOnce() -> Result<(), ContextBindError>)
        -> Result<bool, ContextBindError> {
        // getServiceDispatcher precedes intent validation. Even a failed bind retains that entry.
        let target_sdk = {
            let state = lock_unpoisoned(&self.state);
            state.bound.as_ref().map(|app| app.target_sdk_version)
                .or_else(|| state.system_application.as_ref().map(|app| app.target_sdk_version))
                .ok_or_else(|| ContextBindError::Local("Context ApplicationInfo is not installed".to_owned()))?
        };
        if request.intent.component.is_none() && request.intent.package_name.is_none() {
            if target_sdk >= 21 {
                return Err(ContextBindError::IllegalArgument("Service Intent must be explicit".to_owned()));
            }
            log::warn!("Implicit intents with bindService are not safe: {:?}\n{}", request.intent,
                std::backtrace::Backtrace::force_capture());
        }
        let token = context.activity_token();
        if token.is_none() && request.flags & 1 == 0 && target_sdk < 14 {
            request.flags |= 0x20;
        }
        prepare()?;
        // ContextImpl.bindServiceCommon uses this Context's original operation-package getter,
        // including its existing constructor/ContentResolver identity and error boundary.
        let wire = WireServiceBindingRequest {
            // Original bindServiceInstance evaluates getActivityToken again.
            token: context.activity_token(),
            intent: intent_to_aidl(&request.intent), connection: Some(dispatcher.as_binder()),
            flags: request.flags as i64, instanceName: request.instance_name,
            callingPackage: context.op_package_name().map_err(ContextBindError::Binder)?,
            userId: request.user_id,
        };
        match self.manager.require("bindService").r#bindService(&wire)
            .map_err(ContextBindError::Binder)? {
            value if value < 0 => Err(ContextBindError::Security(format!("ActivityManager denied bindService for {:?}", request.intent.component))),
            0 => Ok(false),
            _ => Ok(true),
        }
    }

    fn context_unbind_service(&self, connection: &NativeServiceConnection) -> Result<(), String> {
        self.unbind_service_in_context(&self.application_context, connection)
            .map_err(|error| error.to_string())
    }

    fn unbind_service_in_context(&self, context: &NativeApplicationContext,
        connection: &NativeServiceConnection) -> Result<(), ContextUnbindError> {
        let endpoint = context.forget_service_dispatcher(connection)
            .map_err(ContextUnbindError::IllegalArgument)?;
        self.manager.require("unbindService").r#unbindService(&endpoint)
            .map(|_| ()).map_err(ContextUnbindError::Binder)
    }

    fn context_update_service_group(&self, connection: &NativeServiceConnection,
        group: i32, importance: i32) -> Result<(), String> {
        let dispatcher = self.application_context.lookup_service_dispatcher(connection)
            .ok_or_else(|| "ServiceConnection not currently bound".to_owned())?;
        self.manager.require("updateServiceGroup")
            .r#updateServiceGroup(&dispatcher.as_binder(), group, importance)
            .map_err(|status| format!("updateServiceGroup failed: {status:?}"))
    }

    fn application(&self, operation: &str) -> Arc<dyn NativeApplication> {
        application_publication::current()
            .unwrap_or_else(|| fatal(operation, "Application has not been instantiated"))
    }

    fn ensure_bound(&self, operation: &str) {
        let state = lock_unpoisoned(&self.state);
        if state.bound.is_none() && state.system_application.is_none() {
            fatal(
                operation,
                "component callback arrived before bindApplication",
            );
        }
    }

    fn bound_application(&self, operation: &str) -> BindApplicationData {
        lock_unpoisoned(&self.state)
            .bound
            .clone()
            .unwrap_or_else(|| {
                fatal(
                    operation,
                    "component callback arrived before bindApplication",
                )
            })
    }

    fn validate_component_delivery(
        &self,
        operation: &str,
        component: &ComponentName,
        package_name: &str,
        defining_uid: u32,
        process_name: &str,
    ) {
        let (bound_package_name, bound_uid, bound_process_name, bound_isolated) = {
            let state = lock_unpoisoned(&self.state);
            if let Some(bound) = state.bound.as_ref() {
                (
                    bound.package_name.clone(),
                    bound.uid,
                    bound.process_name.clone(),
                    bound.isolated,
                )
            } else if let Some(system) = state.system_application.as_ref() {
                (
                    system.package_name.clone(),
                    system.uid,
                    "system".to_owned(),
                    false,
                )
            } else {
                fatal(
                    operation,
                    "component callback arrived before bindApplication",
                )
            }
        };
        // ApplicationInfo/receiver package UID is intentionally different from the Linux process
        // UID for an isolated component. The launcher-bound package remains the authority in that
        // case. A same-UID/same-process component from another package is not sufficient: this
        // ActivityThread currently owns only the bound package's generation, LoadedApk and
        // verified application image. Accepting a foreign package here would instantiate its
        // class through the wrong package image. Shared-process cross-package delivery therefore
        // stays fail-closed until Package/AMS carries that component's complete generation-bound
        // LoadedApk/code-image tuple to this owner.
        let package_matches_bound = component.package_name() == bound_package_name.as_str();
        let isolated_package_match = bound_isolated && package_matches_bound;
        if !package_matches_bound
            || (defining_uid != bound_uid && !isolated_package_match)
            || process_name != bound_process_name.as_str()
            || component.package_name() != package_name
        {
            fatal(
                operation,
                format_args!(
                    "component {component} identity package={package_name} uid={defining_uid} process={process_name} does not belong to bound process package={} uid={} process={}",
                    bound_package_name, bound_uid, bound_process_name
                ),
            );
        }
    }

    fn service_callback(&self, token: &SpIBinder) -> Option<Arc<ServiceRecord>> {
        lock_unpoisoned(&self.state).services.get(token)
            .cloned()
    }

    fn service_callbacks(&self) -> Vec<Arc<ServiceRecord>> {
        lock_unpoisoned(&self.state)
            .services
            .values()
            .cloned()
            .collect()
    }

    fn validate_provider_bind_batch(&self, data: &BindApplicationData) -> Result<(), String> {
        validate_content_provider_bind_batch(self.start_seq, data)
    }

    fn validate_provider_context(
        &self,
        host: ProviderHost<'_>,
        info: &ContentProviderPublicationInfo,
        context: &NativeContentProviderContext,
    ) -> Result<(), String> {
        let expected_tag = info.attribution_tags.first().cloned();
        let process_name = match host {
            ProviderHost::Application(bound) => bound.process_name.as_str(),
            ProviderHost::System(_) => "system",
        };
        if context.package_name != info.package_name
            || context.process_name != process_name
            || context.uid != info.uid
            || context.user_id != u32::try_from(info.user_id).unwrap_or(u32::MAX)
            || context.package_generation != info.package_generation
            || context.resources_package_generation != info.package_generation
            || context.split_name != info.split_name
            || context.attribution_tag != expected_tag
            || context.direct_boot_aware != info.direct_boot_aware
        {
            return Err(
                "Package/Resources returned a mismatched ContentProvider context".to_owned(),
            );
        }
        if let ProviderHost::System(system) = host {
            if info.package_name == system.package_name {
                // The original system LoadedApk never receives data/CE/DE directory fields.
                // Context authority validates this exact system identity and shared Resources.
                return Ok(());
            }
        }
        if context.application_context.data_paths_snapshot()?
            != provider_data_paths(info, context.user_id) {
            return Err("ContentProvider context has mismatched ApplicationInfo paths".to_owned());
        }
        Ok(())
    }

    fn existing_local_provider(
        state: &ActivityThreadState,
        component: &LocalProviderComponentKey,
        expected_info: &ContentProviderPublicationInfo,
    ) -> Result<Option<InstalledLocalContentProvider>, String> {
        let Some(binder_key) = state.local_providers_by_component.get(component) else {
            return Ok(None);
        };
        let record = state.local_providers.get(binder_key).ok_or_else(|| {
            "local ContentProvider component map points at a missing Binder record".to_owned()
        })?;
        if state.registered_system_providers.contains_key(component)
            && &record.info != expected_info {
            return Err(
                "local ContentProvider acquire raced with a different Package generation"
                    .to_owned(),
            );
        }
        Ok(Some(InstalledLocalContentProvider {
            info: record.info.clone(),
            endpoint: record.endpoint.clone(),
            endpoint_id: record.endpoint_id,
            binder: record.binder.clone(),
            binder_key: binder_key.clone(),
            newly_installed: false,
        }))
    }

    fn take_system_provider_factory(
        &self,
        component: &LocalProviderComponentKey,
        info: &ContentProviderPublicationInfo,
    ) -> Result<Option<(u64, RegisteredSystemProviderFactory)>, String> {
        let mut state = lock_unpoisoned(&self.state);
        let Some(registration) = state.registered_system_providers.get_mut(component) else {
            return Ok(None);
        };
        if registration.info != *info {
            return Err(
                "installSystemProviders component differs from its frozen registration".to_owned(),
            );
        }
        if registration.factory_consumed {
            return Err("system ContentProvider host factory was already consumed".to_owned());
        }
        registration.factory_consumed = true;
        Ok(Some((
            registration.endpoint_id,
            registration.factory.clone(),
        )))
    }

    fn release_system_provider_registration(
        &self,
        component: &LocalProviderComponentKey,
    ) -> Result<(), String> {
        let (package_name, user_id, identity, remove_loaded_package, factory) = {
            let mut state = lock_unpoisoned(&self.state);
            let registration = state
                .registered_system_providers
                .remove(component)
                .ok_or_else(|| {
                    "system ContentProvider registration is already removed".to_owned()
                })?;
            let package_name = registration.info.package_name;
            let user_id = u32::try_from(registration.info.user_id)
                .map_err(|_| "registered system provider user is negative".to_owned())?;
            let identity = registration.factory.loaded_identity();
            let remove_loaded_package = identity.is_some()
                && !state.registered_system_providers.values().any(|other| {
                    other.info.package_name == package_name
                        && other.info.user_id == component.user_id
                        && other.factory.loaded_identity().is_some()
                });
            (
                package_name,
                user_id,
                identity,
                remove_loaded_package,
                registration.factory,
            )
        };
        drop(factory);
        if remove_loaded_package {
            drop(
                self.loaded_packages
                    .unregister_component(
                        &package_name,
                        user_id,
                        identity
                            .expect("cross-package registration retains LoadedPackage identity"),
                    )
                    .map_err(|error| error.to_string())?,
            );
        }
        Ok(())
    }

    fn release_unconsumed_system_provider_registrations(&self) -> Result<(), String> {
        let components = {
            let state = lock_unpoisoned(&self.state);
            state
                .registered_system_providers
                .iter()
                .filter_map(|(component, registration)| {
                    (!registration.factory_consumed).then_some(component.clone())
                })
                .collect::<Vec<_>>()
        };
        let mut errors = Vec::new();
        for component in components {
            if let Err(error) = self.release_system_provider_registration(&component) {
                errors.push(error);
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("; "))
        }
    }

    fn install_local_provider(
        &self,
        host: ProviderHost<'_>,
        info: &ContentProviderPublicationInfo,
    ) -> Result<InstalledLocalContentProvider, ActivityThreadStartupError> {
        let content_providers = self.content_providers.require("installContentProvider")?;
        let component = LocalProviderComponentKey::from(info);
        {
            let state = lock_unpoisoned(&self.state);
            // The registered system adapter supplies one already-owned component, rather than
            // an ordinary AppComponentFactory constructor. Keep its one-shot factory contract.
            if state.registered_system_providers.contains_key(&component) {
                if let Some(existing) = Self::existing_local_provider(&state, &component, info)? {
                    return Ok(existing);
                }
            }
        }

        let candidate = (|| {
            let context = match host {
                ProviderHost::Application(bound) => content_providers.contexts.create_provider_context(
                    &self.application_context, bound, info)?,
                ProviderHost::System(system) => content_providers.contexts.create_system_provider_context(
                    &self.application_context, system, info)?,
            };
            self.validate_provider_context(host, info, &context)?;
            let system_factory = self.take_system_provider_factory(&component, info)?;
            let constructed = if let Some((endpoint_id, factory)) = &system_factory {
                factory.instantiate(*endpoint_id, &context, info)
            } else {
                content_providers
                    .component_factory
                    .instantiate_content_provider(&context, info)
            }.map_err(|error| error.at_exception_catch(
                format!("Unable to get provider {}: ", info.class_name)))?;
            let mut instance = constructed;
            let endpoint = instance.transport();
            let endpoint_id = endpoint.endpoint_id();
            if endpoint_id == 0
                || !endpoint.is_alive()
                || system_factory
                    .as_ref()
                    .map_or(false, |(expected, _)| *expected != endpoint_id)
            {
                let detach_id = system_factory
                    .as_ref()
                    .map(|(expected, _)| *expected)
                    .unwrap_or(endpoint_id);
                let detach = instance.detach_from_activity_thread(detach_id);
                return Err(ActivityThreadStartupError::from(match detach {
                    Ok(()) => {
                        "ContentProvider factory returned a dead/zero/mismatched Transport"
                            .to_owned()
                    }
                    Err(detach) => format!(
                        "ContentProvider factory returned a dead/zero/mismatched Transport; detach also failed: {detach}"
                    ),
                }));
            }
            if crate::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
                crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                    &format!("attach enter process_gen={} package_gen={} package={} class={} authorities={:?}",
                        self.start_seq, info.package_generation, info.package_name, info.class_name, info.declared_raw_authority));
            }
            if let Err(error) = instance.attach_info(&context, info) {
                crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                    &format!("attach fail process_gen={} package_gen={} class={}",
                        self.start_seq, info.package_generation, info.class_name));
                let detach = instance.detach_from_activity_thread(endpoint_id);
                let error = startup_error::wrap_exception(
                    format!("Unable to get provider {}: ", info.class_name), error);
                return Err(ActivityThreadStartupError::from(error).after_cleanup(detach));
            }
            if crate::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
                crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                    &format!("attach returned process_gen={} package_gen={} class={} endpoint={endpoint_id}",
                        self.start_seq, info.package_generation, info.class_name));
            }
            let binder = export_content_provider(endpoint.clone());
            if !binder.as_binder().is_binder_alive() {
                let detach = instance.detach_from_activity_thread(endpoint_id);
                if let Err(detach) = detach {
                    return Err(format!(
                        "ContentProvider exported Binder is dead; detach also failed: {detach}"
                    ).into());
                }
                return Err("ContentProvider exported Binder is dead".into());
            }
            Ok::<_, ActivityThreadStartupError>((
                endpoint,
                binder,
                Arc::new(Mutex::new(instance)),
                system_factory.map(|_| component.clone()),
            ))
        })();

        let (endpoint, binder, instance, system_registration) = match candidate {
            Ok(candidate) => candidate,
            Err(message) => {
                if lock_unpoisoned(&self.state)
                    .registered_system_providers
                    .get(&component)
                    .map_or(false, |registration| registration.factory_consumed)
                {
                    if let Err(release) = self.release_system_provider_registration(&component) {
                        return Err(message.after_cleanup(Err(release)));
                    }
                }
                return Err(message);
            }
        };
        let endpoint_id = endpoint.endpoint_id();
        let binder_key = binder.as_binder();
        let mut state = lock_unpoisoned(&self.state);
        if let Some(existing) = Self::existing_local_provider(&state, &component, info)? {
            // attachInfo/onCreate run outside mProviderMap, including concurrent installs.
            // The losing local provider is not published or detached: only its temporary roots
            // retire here; any work already escaped from onCreate keeps its original roots.
            drop(state);
            return Ok(existing);
        }
        let binder_collision = state.local_providers.contains_key(&binder_key);
        let endpoint_collision = state
            .local_providers
            .values()
            .any(|record| record.endpoint_id == endpoint_id)
            || state.registered_system_providers.iter().any(
                |(registered_component, registration)| {
                    registration.endpoint_id == endpoint_id
                        && system_registration.as_ref() != Some(registered_component)
                },
            );
        if binder_collision || endpoint_collision {
            drop(state);
            let detach = lock_unpoisoned(&instance).detach_from_activity_thread(endpoint_id);
            let registration_release = match system_registration.as_ref() {
                Some(component) => self.release_system_provider_registration(component),
                None => Ok(()),
            };
            let collision = if binder_collision {
                "two local ContentProviders returned the same Binder identity"
            } else {
                "two local ContentProviders used the same endpoint identity"
            };
            return Err(ActivityThreadStartupError::from(match (detach, registration_release) {
                (Ok(()), Ok(())) => collision.to_owned(),
                (Err(detach), Ok(())) => format!("{collision}; detach failed: {detach}"),
                (Ok(()), Err(release)) => {
                    format!("{collision}; registration release failed: {release}")
                }
                (Err(detach), Err(release)) => format!(
                    "{collision}; detach failed: {detach}; registration release failed: {release}"
                ),
            }));
        }
        let installed = InstalledLocalContentProvider {
            info: info.clone(),
            endpoint: endpoint.clone(),
            endpoint_id,
            binder: binder.clone(),
            binder_key: binder_key.clone(),
            newly_installed: true,
        };
        for authority in &info.registered_authority_segments {
            let key = crate::native_content_runtime::ProviderKey {
                authority: authority.clone(),
                user_id: info.user_id,
            };
            // API-34 authority installation is first-wins. The later component and Binder remain
            // installed and publishable, but may not replace the earlier authority owner.
            state
                .provider_by_authority
                .entry(key)
                .or_insert_with(|| binder_key.clone());
        }
        state
            .local_providers_by_component
            .insert(component, binder_key.clone());
        state.local_providers.insert(
            binder_key,
            LocalContentProviderRecord {
                info: info.clone(),
                endpoint,
                endpoint_id,
                binder,
                instance,
                publication_phase: LocalProviderPublicationPhase::AwaitingAmsPublication,
                system_registration,
            },
        );
        Ok(installed)
    }

    fn acknowledge_local_provider_publication(&self, binder_key: &SpIBinder) -> Result<(), String> {
        let (instance, endpoint_id) = {
            let mut state = lock_unpoisoned(&self.state);
            let record = state
                .local_providers
                .get_mut(binder_key)
                .ok_or_else(|| "published local ContentProvider record disappeared".to_owned())?;
            if record.publication_phase != LocalProviderPublicationPhase::AwaitingAmsPublication {
                return Err(
                    "local ContentProvider publication acknowledgement is not exact-once"
                        .to_owned(),
                );
            }
            record.publication_phase = LocalProviderPublicationPhase::Acknowledging;
            (record.instance.clone(), record.endpoint_id)
        };
        lock_unpoisoned(&instance).acknowledge_activity_thread_publication(endpoint_id)?;
        let mut state = lock_unpoisoned(&self.state);
        let record = state
            .local_providers
            .get_mut(binder_key)
            .ok_or_else(|| "acknowledged local ContentProvider record disappeared".to_owned())?;
        if record.publication_phase != LocalProviderPublicationPhase::Acknowledging
            || record.endpoint_id != endpoint_id
        {
            return Err(
                "local ContentProvider changed during publication acknowledgement".to_owned(),
            );
        }
        record.publication_phase = LocalProviderPublicationPhase::Published;
        Ok(())
    }

    fn detach_local_provider_before_record_removal(
        &self,
        binder_key: &SpIBinder,
    ) -> Result<(), String> {
        let (instance, endpoint_id, component, system_registration) = {
            let mut state = lock_unpoisoned(&self.state);
            let record = state
                .local_providers
                .get_mut(binder_key)
                .ok_or_else(|| "local ContentProvider record is already removed".to_owned())?;
            if record.publication_phase == LocalProviderPublicationPhase::Detaching {
                return Err("local ContentProvider detach is already in progress".to_owned());
            }
            record.publication_phase = LocalProviderPublicationPhase::Detaching;
            (
                record.instance.clone(),
                record.endpoint_id,
                LocalProviderComponentKey::from(&record.info),
                record.system_registration.clone(),
            )
        };

        // The record deliberately remains addressable while its owner makes the endpoint dead
        // and releases provider-owned resources. No ActivityThread/AMS record-removal callback
        // can observe a forgotten but live system-provider endpoint.
        let detach = lock_unpoisoned(&instance).detach_from_activity_thread(endpoint_id);
        let removed = {
            let mut state = lock_unpoisoned(&self.state);
            let current = state.local_providers.get(binder_key).ok_or_else(|| {
                "local ContentProvider record disappeared during exact detach".to_owned()
            })?;
            if current.publication_phase != LocalProviderPublicationPhase::Detaching
                || current.endpoint_id != endpoint_id
            {
                return Err("local ContentProvider changed during exact detach".to_owned());
            }
            state.local_providers_by_component.remove(&component);
            state
                .provider_by_authority
                .retain(|_, owner| owner != binder_key);
            state
                .local_providers
                .remove(binder_key)
                .expect("validated local provider record remains installed")
        };
        drop(removed);
        let registration_release = match system_registration {
            Some(component) => self.release_system_provider_registration(&component),
            None => Ok(()),
        };
        match (detach, registration_release) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(error), Ok(())) => Err(error),
            (Ok(()), Err(error)) => Err(error),
            (Err(detach), Err(release)) => Err(format!(
                "{detach}; system-provider registration release also failed: {release}"
            )),
        }
    }

    fn detach_system_provider_endpoint(&self, endpoint_id: u64) -> Result<(), String> {
        if endpoint_id == 0 {
            return Err("system ContentProvider detach endpoint is zero".to_owned());
        }
        let binder_key = {
            let state = lock_unpoisoned(&self.state);
            let mut matches = state.local_providers.iter().filter_map(|(binder, record)| {
                if record.system_registration.is_some() && record.endpoint_id == endpoint_id {
                    Some(binder.clone())
                } else {
                    None
                }
            });
            let binder = matches.next().ok_or_else(|| {
                "system ContentProvider endpoint has no live ActivityThread record".to_owned()
            })?;
            if matches.next().is_some() {
                return Err(
                    "system ContentProvider endpoint identity aliases multiple local records"
                        .to_owned(),
                );
            }
            binder
        };
        self.detach_local_provider_before_record_removal(&binder_key)
    }

    fn install_bind_content_providers(
        &self,
        data: &BindApplicationData,
    ) -> Result<Vec<InstalledLocalContentProvider>, ActivityThreadStartupError> {
        self.validate_provider_bind_batch(data)?;
        self.install_provider_batch(ProviderHost::Application(data), &data.content_providers)
    }

    fn install_provider_batch(
        &self,
        host: ProviderHost<'_>,
        batch: &ContentProviderBindBatch,
    ) -> Result<Vec<InstalledLocalContentProvider>, ActivityThreadStartupError> {
        let content_providers = self.content_providers.require("installContentProviders")?;
        if crate::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                &format!("batch enter process_gen={} package_gen={} count={}",
                    batch.process_generation, batch.package_generation, batch.providers.len()));
        }
        let mut published = Vec::with_capacity(batch.providers.len());
        let mut installed_batch = Vec::with_capacity(batch.providers.len());
        for info in &batch.providers {
            let installed = match self.install_local_provider(host, info) {
                Ok(installed) => installed,
                Err(error) => {
                    crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                        &format!("install fail process_gen={} package_gen={} class={} installed={}",
                            batch.process_generation, info.package_generation, info.class_name, installed_batch.len()));
                    // Earlier installProvider calls already committed their local maps and
                    // attachInfo/onCreate side effects. A later failure does not undo them.
                    return Err(error);
                }
            };
            if crate::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
                crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                    &format!("install returned process_gen={} package_gen={} class={} new={}",
                        batch.process_generation, info.package_generation, info.class_name, installed.newly_installed));
            }
            // The exact incoming ProviderInfo is retained. Existing records are accepted only
            // when their complete value is equal, so no local reconstruction enters the wire.
            published.push(PublishedContentProviderBinder {
                info: installed.info.clone(),
                provider: installed.binder.clone(),
            });
            installed_batch.push(installed);
        }
        let caller = lock_unpoisoned(&self.application_thread_binder)
            .clone()
            .ok_or_else(|| "application-thread Binder is not installed".to_owned())?;
        if crate::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                &format!("publish enter process_gen={} package_gen={} count={}",
                    batch.process_generation, batch.package_generation, published.len()));
        }
        if let Err(error) = content_providers.publication.publish_content_providers(
            &caller,
            batch.process_generation,
            batch.package_generation,
            &published,
        ) {
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                &format!("publish fail process_gen={} package_gen={} count={}",
                    batch.process_generation, batch.package_generation, published.len()));
            // AMS publication failure leaves every successfully installed local record.
            return Err(format!("publishContentProviders failed: {error}").into());
        }
        if crate::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                &format!("publish returned process_gen={} package_gen={} count={}",
                    batch.process_generation, batch.package_generation, published.len()));
        }
        for installed in &installed_batch {
            if let Err(error) = self.acknowledge_local_provider_publication(&installed.binder_key) {
                crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                    &format!("ack fail process_gen={} package_gen={} class={}",
                        batch.process_generation, installed.info.package_generation, installed.info.class_name));
                // Keep AMS publication and all preceding local acknowledgement effects.
                return Err(format!("post-publish ContentProvider acknowledgement failed: {error}").into());
            }
            if crate::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
                crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                    &format!("ack returned process_gen={} package_gen={} class={}",
                        batch.process_generation, installed.info.package_generation, installed.info.class_name));
            }
        }
        if crate::native_log_output::is_debug_loggable(c"NativeProviderDiag") {
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeProviderDiag",
                &format!("batch complete process_gen={} package_gen={} count={}",
                    batch.process_generation, batch.package_generation, installed_batch.len()));
        }
        Ok(installed_batch)
    }

    fn validate_scheduled_content_provider(
        &self,
        bound: &BindApplicationData,
        info: &ContentProviderPublicationInfo,
    ) -> Result<(), String> {
        let user_id = i32::try_from(bound.user_id)
            .map_err(|_| "bound ContentProvider user exceeds Android int".to_owned())?;
        if self.start_seq == 0 && bound.process_name != "system" {
            return Err("scheduled ContentProvider has no live process generation".to_owned());
        }
        if bound.isolated
            || bound.sdk_sandbox
            || info.package_generation == 0
            || info.uid != bound.uid
            || info.user_id != user_id
            || info.process.uid != bound.uid
            || info.process.user_id != bound.user_id
            || info.process.process_name != bound.process_name
            || (!info.multiprocess && info.process_name != bound.process_name)
        {
            return Err(
                "scheduled ContentProvider does not match the bound process generation".to_owned(),
            );
        }
        if info.package_name == bound.package_name
            && info.package_generation != bound.storage.package_generation
        {
            return Err(
                "scheduled ContentProvider Package generation is stale against LoadedApk"
                    .to_owned(),
            );
        }
        Ok(())
    }

    /// API-34 `handleInstallProvider`: one main-Handler turn installs the exact ProviderInfo,
    /// publishes its original provider Binder to AMS, then acknowledges the local owner.
    fn install_scheduled_content_provider(&self, info: ContentProviderPublicationInfo)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let bound = self.bound_application("scheduleInstallProvider");
        let content_providers = self
            .content_providers
            .require("scheduleInstallProvider")
            .unwrap_or_else(|message| fatal("scheduleInstallProvider", message));
        self.validate_scheduled_content_provider(&bound, &info)
            .unwrap_or_else(|message| fatal("scheduleInstallProvider", message));
        let policy = content_providers
            .startup_policy
            .allow_bind_time_disk_writes(bound.target_sdk_version)
            .unwrap_or_else(|message| fatal("scheduleInstallProvider StrictMode", message));
        let installation = (|| {
            let installed = self.install_local_provider(ProviderHost::Application(&bound), &info)?;
            let caller = lock_unpoisoned(&self.application_thread_binder)
                .clone()
                .ok_or_else(|| "application-thread Binder is not installed".to_owned())?;
            let published = [PublishedContentProviderBinder {
                info: installed.info.clone(),
                provider: installed.binder.clone(),
            }];
            if let Err(error) = content_providers.publication.publish_content_providers(
                &caller,
                self.start_seq,
                info.package_generation,
                &published,
            ) {
                // handleInstallProvider uses the same committed installProvider prefix.
                return Err(format!("publishContentProviders failed: {error}").into());
            }
            if installed.newly_installed {
                self.acknowledge_local_provider_publication(&installed.binder_key)?;
            }
            Ok::<_, ActivityThreadStartupError>(installed)
        })();
        match installation {
            Ok(_installed) => {
                // The original StrictMode finally restores policy without removing providers.
                if let Err(message) = Self::finish_provider_startup_policy(policy, Ok(())) {
                    return Err(message.into_callback_failure());
                }
            }
            Err(message) => {
                let message = Self::finish_provider_startup_policy(policy, Err(message))
                    .expect_err(
                        "provider installation failure remains an error after policy restore",
                    );
                return Err(message.into_callback_failure());
            }
        }
        Ok(())
    }

    /// Host-side death never calls AMS back. The exact Binder key is used for every alias; an
    /// unknown or already-removed Binder is the same harmless no-op as API-34 ActivityThread.
    fn unstable_provider_died(&self, provider: Strong<dyn INativeContentProvider>) {
        let provider = provider.as_binder();
        let mut state = lock_unpoisoned(&self.state);
        state
            .provider_by_authority
            .retain(|_, candidate| candidate != &provider);
    }

    fn finish_provider_startup_policy(
        policy: Box<dyn NativeContentProviderStartupPolicyLease>,
        startup: Result<(), ActivityThreadStartupError>,
    ) -> Result<(), ActivityThreadStartupError> {
        let restore = policy.finish();
        match (startup, restore) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(message), Ok(())) => Err(message),
            (Ok(()), Err(message)) => Err(format!(
                "restoring StrictMode after ContentProvider startup failed: {message}"
            ).into()),
            (Err(startup), Err(restore)) => Err(startup.after_cleanup(Err(restore))),
        }
    }

    /// ActivityThread.acquireExistingProvider's already-installed local branch. Consult the
    /// same authority map populated by installProvider, on the calling thread under its lock,
    /// before asking AMS to acquire anything. Local records have no ProviderRefCount/connection.
    fn acquire_existing_local_provider(
        &self,
        authority: &str,
        user_id: i32,
    ) -> Result<Option<AcquiredProvider>, ContentError> {
        let key = crate::native_content_runtime::ProviderKey { authority: authority.to_owned(), user_id };
        let mut state = lock_unpoisoned(&self.state);
        let Some(binder_key) = state.provider_by_authority.get(&key).cloned() else {
            return Ok(None);
        };
        let record = state.local_providers.get(&binder_key).ok_or_else(||
            ContentError::Operation("installed provider authority has no Binder record".into()))?;
        if !binder_key.is_binder_alive() {
            // Same map cleanup as handleUnstableProviderDiedLocked. A local Binder normally
            // lives with this process; never retain a dead authority or invent an AMS reference.
            state.provider_by_authority.retain(|_, owner| owner != &binder_key);
            return Ok(None);
        }
        // Preserve first-wins authority installation, including when another local component
        // declared a colliding alias. Do not let the resolver adapter reassign that alias.
        let authorities = record.info.registered_authority_segments.iter().filter(|authority| {
            state.provider_by_authority.get(&crate::native_content_runtime::ProviderKey {
                authority: (*authority).clone(), user_id,
            }) == Some(&binder_key)
        }).cloned().collect();
        Ok(Some(AcquiredProvider {
            endpoint: record.endpoint.clone(), authorities,
            connection: None, no_release_needed: true,
        }))
    }

    fn acquire_local_provider(
        &self,
        authority: &str,
        user_id: i32,
        local: LocalContentProviderAcquireResult,
    ) -> Result<AcquiredProvider, ContentError> {
        let (bound, system) = {
            let state = lock_unpoisoned(&self.state);
            (state.bound.clone(), state.system_application.clone())
        };
        let host = if let Some(system) = system.as_ref() {
            system.validate().map_err(ContentError::Operation)?;
            let info = &local.info;
            if self.start_seq != 0 || local.process_generation != 0
                || local.package_generation == 0 || local.package_generation != info.package_generation
                || info.uid != system.uid || info.user_id != system.user_id as i32
                || (info.user_id != user_id && !(info.single_user && info.user_id == 0))
                || (!info.multiprocess && info.process_name != "system")
                || !info.registered_authority_segments.iter().any(|name| name == authority)
                || (info.package_name == system.package_name
                    && info.package_generation != system.package_generation) {
                return Err(ContentError::PermissionDenied(
                    "local system Provider acquire has a stale or mismatched identity".into()));
            }
            ProviderHost::System(system)
        } else {
            let bound = bound.as_ref().ok_or_else(|| ContentError::Operation(
                "local ContentProvider acquire arrived before application installation".into()))?;
            validate_local_content_provider_acquire(self.start_seq, bound, authority, user_id, &local)?;
            ProviderHost::Application(bound)
        };
        let info = &local.info;
        let installed = self
            .install_local_provider(host, info)
            .map_err(|error| ContentError::Original(error.into_callback_failure()))?;
        Ok(AcquiredProvider {
            endpoint: installed.endpoint,
            authorities: installed.info.registered_authority_segments.clone(),
            connection: None,
            no_release_needed: true,
        })
    }
    fn local_provider_callbacks(&self) -> Vec<Arc<Mutex<Box<dyn NativeContentProvider>>>> {
        lock_unpoisoned(&self.state)
            .local_providers
            .values()
            .map(|provider| Arc::clone(&provider.instance))
            .collect()
    }

    fn is_local_provider_endpoint(&self, endpoint: &Arc<dyn ContentProviderEndpoint>) -> bool {
        let endpoint_id = endpoint.endpoint_id();
        lock_unpoisoned(&self.state)
            .local_providers
            .values()
            .any(|provider| {
                provider.endpoint_id == endpoint_id && arc_data_ptr_eq(&provider.endpoint, endpoint)
            })
    }

    /// D03's non-UI slice of ActivityThread.handleLowMemory.
    ///
    /// Applications precede Service and local ContentProvider callbacks. Context registration
    /// must use its original Application/CallbacksController, never a second process-wide list.
    /// D04 Activities/UI remain attached by their own owner.
    fn low_memory(&self) {
        self.ensure_bound("scheduleLowMemory");
        let (applications, services) = crate::native_resources_manager::with_object_monitor(|| {
            (application_publication::all(), self.service_callbacks())
        });
        let providers = self.local_provider_callbacks();
        for application in applications {
            application.on_low_memory()
                .unwrap_or_else(|message| fatal("Application.onLowMemory", message));
        }
        for service in services {
            let callback_result = lock_unpoisoned(&service.instance).on_low_memory();
            callback_result.unwrap_or_else(|message| {
                fatal("Service.onLowMemory", format_args!("{}: {message}", service.info.component))
            });
        }
        for provider in providers {
            lock_unpoisoned(&provider)
                .on_low_memory()
                .unwrap_or_else(|message| fatal("ContentProvider.onLowMemory", message));
        }
    }

    fn manager_call(&self, stage: &str, result: binder::Result<()>) {
        if let Err(status) = result {
            fatal(
                stage,
                format_args!("ActivityManager call failed: {status:?}"),
            );
        }
    }

    fn construct_bound_app_context(&self, data: &BindApplicationData)
        -> Result<(), ActivityThreadStartupError> {
        // ActivityThread.java6879: complete createAppContext from this bind's actual
        // LoadedApk/ApplicationInfo, before NetworkSecurity.install or loading APP code.
        self.application_context
            .bind(data.storage.clone())
            .map_err(|message| format!("binding LoadedApk storage failed: {message}"))?;
        self.application_context.set_application_info_with_back_callback(
            data.target_sdk_version, data.is_debuggable,
            data.application_on_back_invoked_callback_enabled, data.application_info_flags,
            data.network_security.process_name.as_deref());
        self.application_context.set_activity_resource_policy(
            data.network_security.private_flags, data.configuration.compatibility);
        self.application_context.set_application_instant_app(data.network_security.instant_app);
        self.application_context.set_bound_application_info(
            data.bound_application_info.clone());
        self.application_context.initialize_context_service_cache()?;
        let authorities = lock_unpoisoned(&self.content_resolver_authorities).clone()
            .ok_or_else(|| ActivityThreadStartupError::from(
                "ActivityThread ContentResolver constructor authorities are not attached"))?;
        let main_handler = lock_unpoisoned(&self.main_handler).clone()
            .ok_or_else(|| ActivityThreadStartupError::from(
                "ActivityThread H is not attached for Context construction"))?;
        let identity = self.expected_identity.as_ref().ok_or_else(||
            ActivityThreadStartupError::from("launched ActivityThread identity is not attached"))?;
        construct_application_content_resolver(&self.application_context, &authorities,
            main_handler.handler(), identity.uid, identity.package_name.clone())
    }

    fn construct_bound_application(
        &self,
        data: &BindApplicationData,
        permission_controller_binders: Option<
            permission_controller_bind::PermissionControllerBinders,
        >,
    ) -> Result<(), ActivityThreadStartupError> {
        // ActivityThread installs this before any package image can run static constructors.
        // It is not performed by systemMain and must not be repeated for another package.
        // ActivityThread's isolated branch precedes NetworkSecurity installation
        // and never obtains a display for ProcessInitializer.initDisplayInfo.
        #[cfg(target_os = "android")]
        if native_process_uid::is_isolated_uid(native_process_uid::my_uid()) {
            crate::native_hardware_renderer::HardwareRenderer::set_isolated_process(true);
        } else {
            self.initialize_bound_hardware_renderer_cache()?;
        }
        data.network_security.install();
        // Original default branch follows NetworkSecurityConfigProvider.install/TrafficStats
        // initialization, before any Application-owned image constructor can execute.
        self.initialize_default_instrumentation();
        let image_identity = data.bound_code.clone();
        let native_image_crash_sink = lock_unpoisoned(&self.native_image_crash_sink)
            .clone()
            .ok_or_else(|| {
                "launched ActivityThread lacks its exact Native application image crash sink"
                    .to_owned()
            })?;
        // This is the Native equivalent of LoadedApk.makeApplicationInner. DSO load can execute
        // package-owned constructors, so the caller must already hold the bind-time StrictMode
        // disk-write lease before entering this method.
        let image = NativeAppImageHandle::load(&PlatformNativeAppImageHost, image_identity)
            .map_err(ActivityThreadStartupError::from)?;
        let loaded = self.loaded_packages
            .register_bound(
                data.bound_loaded_package.clone(),
                self.application_context.clone(),
                image.clone(),
            )
            .map_err(|error| format!("registering the bound LoadedApk failed: {error}"))?;
        // Original handleBindApplication after getPackageInfo, before component construction.
        // These are the retained ApplicationInfo flags, not CompatibilityInfo override flags.
        self.initialize_bound_application_density(data.application_info_flags,
            data.configuration.configuration.density_dpi);
        // LoadedApk.makeApplicationInner obtains getAssets before attaching Application.
        // Bind on the retained Context subsequently observed by bind-time Providers.
        loaded.bind_resources(&data.bound_resource_assets,
            data.bound_base_configuration_split_indices.as_deref())?;
        self.backup_agents
            .bind(data)
            .map_err(|message| format!("binding BackupAgent facts failed: {message}"))?;
        // mBoundApplication/mProfiler already exist at their earlier handleBindApplication
        // points. Only the image-origin/default-Instrumentation binding needs this loaded tuple.
        let crash_origin = app_image_components::NativeImageCrashOrigin::new(
            self.loaded_packages.clone(),
            image,
        );
        self.crash_runtime
            .as_ref()
            .ok_or_else(|| "launched ActivityThread lacks its crash runtime".to_owned())?
            .bind_default_instrumentation(&crash_origin)
            .map_err(|message| {
                format!("binding Instrumentation crash state failed: {message}")
            })?;
        let application = application_publication::make_initial(
            self.application_context.clone(), &data.bound_loaded_package.package_name, || {
        let process_name = crate::native_process_name_client::my_process_name()?
            .ok_or_else(|| "Process name is unavailable before Application construction".to_owned())?;
        let creation = ApplicationCreationData {
            application_class_name: data.application_classes.application_class_for_process(
                &process_name, data.restricted_backup_mode).to_owned(),
            app_component_factory: data.application_classes.component_factory.clone(),
            process_name,
            package_name: data.package_name.clone(),
            uid: data.uid,
            user_id: data.user_id,
            target_sdk_version: data.target_sdk_version,
            is_system_app: data.is_system_app,
            is_debuggable: data.is_debuggable,
            persistent: data.persistent,
            isolated: data.isolated,
            sdk_sandbox: data.sdk_sandbox,
            restricted_backup_mode: data.restricted_backup_mode,
            disabled_compat_changes: data.disabled_compat_changes.clone(),
            data_paths: loaded.facts().paths.clone(),
        };
        // LoadedApk.makeApplicationInner: a cache miss constructs this Context after assets
        // and before handleNewApplication/newApplication. Attach and publication keep it.
        let app_context = self.application_context.create_application_context()
            .map_err(|failure| ActivityThreadStartupError::from(failure).at_exception_catch(
                format!("Unable to instantiate application {} package {}: ",
                    creation.application_class_name, creation.package_name)))?;
        data.network_security.handle_new_application()?;
        let application = app_image_components::NativeImageApplication::instantiate(
            loaded,
            self.loaded_packages.clone(),
            app_context.clone(),
            &creation,
            permission_controller_binders,
            native_image_crash_sink,
        )
        .map_err(|failure| failure.at_exception_catch(format!(
            "Unable to instantiate application {} package {}: ",
            creation.application_class_name, creation.package_name)))?;
        // LoadedApk.makeApplicationInner calls Instrumentation.newApplication, which attaches
        // the base Context before returning. ActivityThread.mInitialApplication must remain
        // unset during Application.attach, and on attachment failure. Providers and onCreate
        // observe the successfully attached initial Application below.
        application
            .attach(&creation)
            .map_err(ActivityThreadStartupError::from)
            .map_err(|failure| failure.at_exception_catch(format!(
                "Unable to instantiate application {} package {}: ",
                creation.application_class_name, creation.package_name)))?;
        if application_publication::current().is_some() {
            return Err("launched process already owns an Application instance".to_owned().into());
        }

        Ok((application, app_context))
        }, |application| {
            // ActivityThread.java6965–6966, before mInitialApplication publication even on
            // LoadedApk cache hits. The same Application's base Context owns this options slot.
            application.set_content_capture_options(data.content_capture_options.clone()
                .map(crate::native_content_capture_options::ContentCaptureOptions::from_binding))?;
            let handler = lock_unpoisoned(&self.main_handler).clone()
                .expect("attach installed this ActivityThread.H before bindApplication");
            match handler.send(ActivityThreadEvent::SetContentCaptureOptionsCallback(
                data.package_name.clone()), MessageOptions { what: 164, ..Default::default() }) {
                Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
                Err(error) => Err(native_handler_runtime::CallbackFailure::new(error).into()),
            }
        })?;

        // API-34's full-backup/full-restore process receives the base application in its
        // restricted environment and omits bind-time providers. The fact is carried by AMS's
        // actual bindApplication transaction, never inferred from a later agent request.
        if !data.restricted_backup_mode && !data.content_providers.providers.is_empty() {
            self.install_bind_content_providers(data)?;
        }
        application.on_create().map_err(|failure| startup_error::wrap_exception(
            format!("Unable to create application {}: ", application.application_class_name()),
            failure).into())
    }

    fn bind_application(&self, mut data: BindApplicationData)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        if self.start_seq == 0 {
            fatal(
                "bindApplication",
                "system ActivityThread must not enter the launched-application bind path",
            );
        }
        if let Some(expected) = self.expected_identity.as_ref() {
            if let Err(message) = expected.validate_bind(&data) {
                fatal("bindApplication identity", message);
            }
        }
        if let Err(message) = self.validate_provider_bind_batch(&data) {
            fatal("bindApplication ContentProvider batch", message);
        }
        if data.restricted_backup_mode && !data.content_providers.providers.is_empty() {
            fatal(
                "bindApplication restricted backup mode",
                "restricted full-backup/full-restore bind carried ContentProviders",
            );
        }
        let permission_controller_binders = data.permission_controller_binders.take();
        if let Some(binders) = permission_controller_binders.as_ref() {
            if !binders.matches_bind(
                self.start_seq,
                data.storage.package_generation,
                &data.package_name,
                data.uid,
                data.user_id,
            ) {
                fatal(
                    "bindApplication PermissionController capability",
                    "private Binder identity changed after wire validation",
                );
            }
            binders.validate_descriptors().unwrap_or_else(|message| {
                fatal("bindApplication PermissionController capability", message)
            });
        }
        // ActivityThread.handleBindApplication installs AppCompatCallbacks before publishing
        // mBoundApplication or invoking any application/component code. The reporter derives its
        // identity afresh from Process.myUid at each report, as in AppCompatCallbacks.
        install_app_compat_callbacks(&data.disabled_compat_changes);
        // Keep API-34's specialization order: RuntimeI18n observes the installed app compat
        // delegate and may clear its inherited ICU path property before the ZIP policy query.
        // Neither operation is a Zygote preload task, and mBoundApplication remains unpublished.
        crate::native_app_specialization_hooks::handle_compat_changes_before_binding_application(
            is_change_enabled,
        )
        .unwrap_or_else(|error| {
            fatal(
                "bindApplication i18n specialization",
                format_args!("RuntimeI18n hook failed: SystemPropertyAccess({error})"),
            )
        });
        if is_change_enabled(VALIDATE_ZIP_PATH_FOR_PATH_TRAVERSAL) {
            unsafe { native_safe_zip_path_validator_install() };
        } else {
            unsafe { zip_path_validator::native_zip_path_validator_clear() };
        }
        // ActivityThread.java6718/6724: after compat/ZIP policy, before the process-name,
        // StrictMode and package-loading work. Crash readers use this original field directly.
        {
            let mut state = lock_unpoisoned(&self.state);
            if state.bound.is_some() {
                drop(state); // fatal/logging may read currentProcessName; never keep this lock.
                fatal("bindApplication", "application process was bound more than once");
            }
            state.bound = Some(data.clone());
        }
        // Original handleBindApplication after mBoundApplication, before Profiler.
        // Neither ResourcesManager's current config nor DEFAULT_COMPAT fills this.
        self.set_bind_configuration(&mut data.configuration.configuration,
            data.configuration.compatibility)?;
        // The validated bind carrier explicitly selects no ProfilerInfo. Null-before-bind and
        // allocated-but-not-profiling are distinct original states; neither needs image loading.
        *lock_unpoisoned(&self.crash_runtime.as_ref()
            .expect("launched ActivityThread profiler field").profiler) = NativeProfilerState::Inactive;
        crate::native_process_name_client::set_arg_v0(&data.process_name)
            .unwrap_or_else(|error| fatal("bindApplication Process.setArgV0", error));
        crate::native_util_config::set_throw_exception_for_upper_array_out_of_bounds(
            data.target_sdk_version >= 29);
        // ActivityThread.java6769: graphics' original process field, then Canvas's own
        // compatibility flag, before the resource/configuration and application work.
        #[cfg(target_os = "android")]
        crate::native_graphics_compatibility::set_target_sdk_version(data.target_sdk_version);
        // ActivityThread.java6783-6792, after process graphics compatibility and
        // before the ResourcesManager bind configuration. H owns this same input.
        #[cfg(target_os = "android")]
        font_map::initialize(data.serialized_system_font_map.as_ref())?;
        // Original bind config/compat update precedes StrictMode defaults and package loading.
        self.apply_bind_configuration_to_resources(&data.configuration.configuration,
            &data.configuration.compatibility)
            .map_err(ActivityThreadStartupError::from)
            .map_err(ActivityThreadStartupError::into_callback_failure)?;
        // API-34 initializes both StrictMode default policies from data.appInfo before creating
        // application code or entering the bind-time provider disk-write lease. The initializer
        // is mandatory for launched apps; only systemMain lacks it and that path cannot bind.
        let runtime_initializer = self.runtime_initializer.as_ref().unwrap_or_else(|| {
            fatal(
                "bindApplication StrictMode defaults",
                "launched application has no product Runtime initializer",
            )
        });
        runtime_initializer
            .init_thread_defaults(&data)
            .unwrap_or_else(|message| fatal("bindApplication StrictMode thread defaults", message));
        runtime_initializer
            .init_vm_defaults(&data)
            .unwrap_or_else(|message| fatal("bindApplication StrictMode VM defaults", message));
        // ActivityThread.java6854: after StrictMode defaults, before HardwareRenderer.
        // As in nInitZygoteChildHeapProfiling, ignore android_mallopt's bool result.
        #[cfg(target_os = "android")]
        if data.is_debuggable || data.application_is_profileable
            || crate::native_build_time_owner::is_debuggable()? {
            // Binding of the existing bionic/malloc.h opcode, not an allocator policy.
            const M_INIT_ZYGOTE_CHILD_PROFILING: i32 = 1;
            unsafe { android_mallopt(M_INIT_ZYGOTE_CHILD_PROFILING, std::ptr::null_mut(), 0); }
        }
        // Original debug flag and package writers precede getSystemContext.
        #[cfg(target_os = "android")]
        crate::native_hardware_renderer::set_debugging_enabled(data.is_debuggable
            || crate::native_build_time_owner::is_debuggable()?);
        #[cfg(target_os = "android")]
        crate::native_hardware_renderer::HardwareRenderer::set_package_name(Some(
            data.package_name.to_utf16_vec()));
        // ActivityThread.java6864 first obtains getSystemContext after StrictMode defaults,
        // before creating the app Context or entering the later disk-write startup lease.
        // ContextImpl.createServiceCache completes the selected Registry registrations here;
        // Binder lookup and Manager construction still occur only at getSystemService.
        {
            let _context_monitor = self.system_contexts.lock();
            let context = self.system_context()?;
            context.initialize_context_service_cache()?;
            #[cfg(target_os = "android")]
            crate::native_hardware_renderer::HardwareRenderer::set_context_for_init(Some(context));
        }
        #[cfg(target_os = "android")]
        if data.persistent { crate::native_hardware_renderer::set_is_system_or_persistent(); }
        self.construct_bound_app_context(&data)
            .map_err(ActivityThreadStartupError::into_callback_failure)?;
        let startup_policy = self.startup_policy.as_ref().unwrap_or_else(|| {
            fatal(
                "bindApplication StrictMode",
                "launched application has no bind-time startup policy",
            )
        });
        let policy = startup_policy
            .allow_bind_time_disk_writes(data.target_sdk_version)
            .unwrap_or_else(|message| fatal("bindApplication StrictMode", message));
        let startup = self.construct_bound_application(&data, permission_controller_binders);
        Self::finish_provider_startup_policy(policy, startup)
            .map_err(ActivityThreadStartupError::into_callback_failure)?;
        let start_seq = i64::try_from(self.start_seq)
            .unwrap_or_else(|_| fatal("finishAttachApplication", "start sequence overflow"));
        let manager = self.manager.require("finishAttachApplication");
        self.manager_call(
            "finishAttachApplication",
            manager.r#finishAttachApplication(start_seq),
        );
        Ok(())
    }

    fn update_application_storage(&self, storage: ApplicationStorageData) {
        self.ensure_bound("scheduleApplicationStorageChanged");
        let bound = self.bound_application("scheduleApplicationStorageChanged");
        if storage.package_name != bound.package_name
            || storage.uid != bound.uid
            || storage.user_id != bound.user_id
            || storage.package_generation != bound.storage.package_generation
            || storage.storage_generation <= bound.storage.storage_generation
        {
            fatal(
                "scheduleApplicationStorageChanged",
                "updated LoadedApk storage identity/generation does not match bound application",
            );
        }
        if let Err(message) = self.backup_agents.update_bound_storage(&storage) {
            fatal("scheduleApplicationStorageChanged BackupAgent", message);
        }
        if let Err(message) = self.application_context.update(storage.clone()) {
            fatal("scheduleApplicationStorageChanged", message);
        }
        self.loaded_packages
            .update_bound_storage(&storage)
            .unwrap_or_else(|error| fatal("scheduleApplicationStorageChanged LoadedApk", error));
        self.application("scheduleApplicationStorageChanged")
            .application_storage_changed(&storage)
            .unwrap_or_else(|message| {
                fatal("scheduleApplicationStorageChanged Application", message)
            });
        // Keep mBoundApplication's ApplicationInfo projection in the same main-Handler turn as
        // LoadedApk.updateApplicationInfo.
        let mut state = lock_unpoisoned(&self.state);
        let bound = state
            .bound
            .as_mut()
            .unwrap_or_else(|| fatal("scheduleApplicationStorageChanged", "bound state vanished"));
        bound
            .bound_loaded_package
            .update_storage(&storage)
            .unwrap_or_else(|error| fatal("scheduleApplicationStorageChanged bound state", error));
        bound.storage = storage;
    }

    fn load_service_package(&self, info: &ServiceInfo, process_uid: u32)
        -> Result<Arc<loaded_package::ProcessLoadedPackage>, ActivityThreadStartupError> {
        // Existing LoadedApk wins. A global Package snapshot generation is not an APK
        // replacement signal, and must not invalidate a retained Application on this hit.
        match self.loaded_packages.service_package(&info.package_name,
            process_uid / ANDROID_USER_RANGE, process_uid) {
            Ok(loaded) => return Ok(loaded),
            Err(loaded_package::LoadedPackageRegistryError::ComponentPackageNotRegistered { .. }) => {},
            Err(error) => return Err(error.to_string().into()),
        }
        if info.loaded_package.uid != process_uid {
            return Err("new Service LoadedApk does not match its hosting process UID".into());
        }
        let identity = info.native_image.clone().ok_or_else(|| ActivityThreadStartupError::from(
            "Service requires an independently installed APP image".to_owned()))?;
        let image = NativeAppImageHandle::load(&PlatformNativeAppImageHost, identity)
            .map_err(ActivityThreadStartupError::from)?;
        let context = self.application_context
            .create_package_context_from_paths(info.loaded_package.paths.clone(),
                info.target_sdk_version, info.is_debuggable)?;
        // No process defaults, initial Application, Storage preparation or bind state changes.
        // Image I/O and Context construction take place outside the registry lock.
        let loaded = self.loaded_packages.register_component(info.loaded_package.clone(), context, image)
            .map_err(|error| error.to_string())?;
        // First makeApplicationInner calls getAssets/getResources before Application.attach.
        // Reuse the original LoadedApk/ResourcesManager owner; no process rebind or app cache.
        loaded.bind_resources(&info.resource_assets, info.base_configuration_split_indices.as_deref())?;
        Ok(loaded)
    }

    fn create_service(&self, token: SpIBinder, info: ServiceInfo)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.ensure_bound("scheduleCreateService");
        let class_name = info.component.class_name().to_owned();
        let mut created = None;
        let mut diagnostic_phase = "LoadedApk/Application/Context";
        let result = (|| {
        let (uid, process_name, isolated_package) = {
            let state = lock_unpoisoned(&self.state);
            if let Some(bound) = &state.bound {
                (bound.uid, bound.process_name.clone(),
                    bound.isolated.then(|| bound.package_name.clone()))
            } else {
                let system = state.system_application.as_ref().expect("ensure_bound");
                (system.uid, "system".to_owned(), None)
            }
        };
        let isolated_match = isolated_package.as_deref() == Some(info.package_name.as_str());
        if info.process_name != process_name || (!isolated_match && info.defining_uid != uid)
            || (isolated_package.is_some() && !isolated_match)
            || info.component.package_name() != info.package_name {
            fatal("scheduleCreateService", "ServiceInfo does not belong to this process");
        }
        // AOSP getPackageInfoNoCheck selects the service's own LoadedApk, including services
        // sharing system_server or a shared-UID process. Never use mInitialApplication's factory
        // or Context for a different package. Resource/Application initialization follows this
        // code/data registration; it must not be replaced by a second bindApplication.
        // The bound LoadedApk retains AMS's process/storage UID, including isolated processes;
        // the package exception above must not be undone by comparing it with the carrier UID.
        let framework_system_package = info.package_name == "android"
            && lock_unpoisoned(&self.state).bound.is_none();
        let (context, application) = if framework_system_package {
            // The framework LoadedApk/Application were constructed by attach(true). They do
            // not have an APP image. Reuse them, including their resources and class loader;
            // the component constructor still runs below on the normal main-H Service path.
            (self.application_context.clone(), self.application("system Service Application"))
        } else {
        let loaded = self.load_service_package(&info, uid)
            .map_err(ActivityThreadStartupError::into_callback_failure)?;
        let context = loaded.context();
        let application = application_publication::make(&context, &info.package_name,
            true, || {
                let application_process_name = crate::native_process_name_client::my_process_name()?
                    .ok_or_else(|| "Process name is unavailable before Service Application construction".to_owned())?;
                let (isolated, sdk_sandbox, restricted_backup_mode, disabled_compat_changes) = {
                    let state = lock_unpoisoned(&self.state);
                    match &state.bound {
                        Some(bound) => (bound.isolated, bound.sdk_sandbox,
                            bound.restricted_backup_mode, bound.disabled_compat_changes.clone()),
                        // SystemServer.java installs AppCompatCallbacks with an empty list;
                        // system attach has no app bind/backup or isolated/sandbox specialization.
                        None => (false, false, false, Vec::new()),
                    }
                };
                let creation = ApplicationCreationData {
                    application_class_name: info.application_classes
                        .application_class_for_process(&application_process_name, false).to_owned(),
                    app_component_factory: info.application_classes.component_factory.clone(),
                    process_name: application_process_name, package_name: info.package_name.clone(),
                    uid, user_id: uid / ANDROID_USER_RANGE,
                    target_sdk_version: info.target_sdk_version,
                    is_system_app: info.is_system_app, is_debuggable: info.is_debuggable,
                    persistent: info.persistent, isolated, sdk_sandbox, restricted_backup_mode,
                    disabled_compat_changes, data_paths: loaded.facts().paths.clone(),
                };
                let crash_sink = lock_unpoisoned(&self.native_image_crash_sink).clone()
                    .ok_or_else(|| "ActivityThread lacks its process image crash sink".to_owned())?;
                let app_context = context.create_application_context()
                    .map_err(|failure| ActivityThreadStartupError::from(failure).at_exception_catch(
                        format!("Unable to instantiate application {} package {}: ",
                            creation.application_class_name, creation.package_name)))?;
                info.network_security.handle_new_application()?;
                let application = app_image_components::NativeImageApplication::instantiate(
                    loaded, self.loaded_packages.clone(), app_context.clone(), &creation, None, crash_sink)
                    .map_err(|failure| failure.at_exception_catch(format!(
                        "Unable to instantiate application {} package {}: ",
                        creation.application_class_name, creation.package_name)))?;
                application.attach(&creation)
                    .map_err(ActivityThreadStartupError::from)
                    .map_err(|failure| failure.at_exception_catch(format!(
                        "Unable to instantiate application {} package {}: ",
                        creation.application_class_name, creation.package_name)))?;
                Ok((application, app_context))
            }).map_err(ActivityThreadStartupError::into_callback_failure)?;
        (context, application)
        };
        if lock_unpoisoned(&self.state).services.contains_key(&token) {
            fatal(
                "createService",
                format_args!("duplicate ServiceRecord for {}", info.component),
            );
        }
        let manager = self.manager.require("scheduleCreateService");
        let service_context = NativeServiceContext {
            manager: manager.clone(),
            service_token: Arc::new(Mutex::new(None)),
            component: info.component.clone(),
            application_context: context.clone(),
            base_context: Arc::new(Mutex::new(None)),
            foreground_trace_title: Arc::new(Mutex::new(None)),
            identity_hash_code: Arc::new(AtomicI32::new(0)),
        };
        diagnostic_phase = "instantiateService";
        let instance = application
            .instantiate_service(
                &info,
                service_context.clone(),
            )?;
        // Service.createServiceBaseContext defaults to ContextImpl.createAppContext.
        // It runs after the component constructor, even when the same LoadedApk already has
        // an Application. Reuse its Resources/LoadedApk, never its Context service cache.
        // Split/attribution variants remain their own actual constructor branches.
        service_context.identity_hash_code.store(instance.identity_hash_code(), Ordering::Relaxed);
        let abstract_input_method = instance.abstract_input_method_service();
        let input_method_image = instance.input_method_image_callback();
        let input_method_class = input_method_image.as_ref()
            .map(|_| instance.constructor_class_identity());
        let wallpaper_service = instance.wallpaper_service();
        let wallpaper_image = instance.wallpaper_image_callback();
        let wallpaper_class = wallpaper_service.as_ref()
            .map(|_| instance.constructor_class_identity());
        if wallpaper_service.is_some() != wallpaper_image.is_some() {
            return Err(crate::native_context_impl::context_broadcasts::context_failure(
                "WallpaperService constructor omitted its paired worker virtuals/superclass".into()));
        }
        let service = Arc::new_cyclic(|this| ServiceRecord {
                info,
                self_reference: this.clone(),
                instance: Arc::new(Mutex::new(instance)),
                abstract_input_method,
                input_method_image,
                input_method_class,
                wallpaper_service,
                wallpaper_image,
                wallpaper_class,
                window_context: once_cell::sync::OnceCell::new(),
                _context: service_context,
                _application: application,
            });
        // Java's local Service exists even if its later base/attach/onCreate throws.
        // Retain that same complete object through Instrumentation.
        created = Some(service.clone());
        diagnostic_phase = "createServiceBaseContext";
        let base_context = lock_unpoisoned(&service.instance)
            .create_service_base_context(&context)?;
        // Move this newly constructed Context once; mBase and outward WM leases
        // retain the same allocation while its cached manager keeps only Weak.
        let base_context = Arc::new(base_context);
        // Original resources receiver is read before the Application's virtual
        // getResources/getLoaders argument; addLoaders belongs to that same base.
        diagnostic_phase = "baseResources/ApplicationLoaders";
        let resources = crate::native_context_theme_wrapper::BaseContext::resources(base_context.as_ref())?;
        let application_resources = service._application.clone().activity_application()
            .application_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let loaders = unsafe { crate::native_system_resources::reference_loaders(
            application_resources.borrowed_handle())? };
        let resources = resources.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        unsafe { crate::native_system_resources::reference_add_loaders(resources.borrowed_handle(), loaders)?; }
        *lock_unpoisoned(&service._context.base_context) = Some(base_context.clone());
        let outer: Arc<dyn crate::native_context_impl::ServiceOuterContext> = service.clone();
        base_context.set_outer_service(Arc::downgrade(&outer));
        // ContextWrapper.attachBaseContext commits mBase before the inherited
        // WindowProviderService suffix. The facets are this same whole Service
        // allocation, never the ContextImpl used by its inherited getters.
        diagnostic_phase = "attachBaseContext/WindowProviderService";
        if let Some(superclass) = &service.abstract_input_method {
            let manager_context: Arc<dyn crate::native_window_manager_impl::WindowManagerContext> = service.clone();
            superclass.attach_base_context(&base_context,
                crate::native_window_token_client::WeakContextReference::new(&service), manager_context)?;
        }
        *lock_unpoisoned(&service._context.service_token) = Some(token.clone());
        // Original AT4645: even default device 0 first obtains this same base
        // Context's cached VDM. Only then does the ID comparison short circuit;
        // UI contexts skip the whole query, not merely the update.
        diagnostic_phase = "isUiContext/VirtualDeviceContext";
        if !lock_unpoisoned(&service.instance).is_ui_context(&base_context)? {
            let manager = base_context.virtual_device_manager()?;
            let device_id = || lock_unpoisoned(&self.configuration_controller)
                .last_reported_device_id();
            if device_id() == 0 || manager.as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .is_valid_virtual_device_id(device_id())? {
                lock_unpoisoned(&service.instance)
                    .update_device_id(&base_context, device_id())?;
            }
        }
        diagnostic_phase = "bindServiceFacets";
        if let Some(input_method) = service.abstract_input_method.as_ref()
            .and_then(|base| base.concrete_input_method_service()) {
            if service.input_method_image.is_none() {
                return Err(crate::native_context_impl::context_broadcasts::context_failure(
                    "actual InputMethodService constructor has no image virtual callback root".into()));
            }
            let callbacks: Arc<dyn crate::native_abstract_input_method_service::service::InputMethodServiceCallbacks> =
                service.window_context();
            input_method.bind_callbacks(&callbacks);
        }
        if let Some(wallpaper) = &service.wallpaper_service {
            let callbacks: Arc<dyn crate::native_wallpaper_service::wrappers::WallpaperServiceCallbacks> =
                service.window_context();
            wallpaper.bind_callbacks(&callbacks);
        }
        diagnostic_phase = "Service.onCreate";
        lock_unpoisoned(&service.instance).on_create_typed()?;
        lock_unpoisoned(&self.state).services.insert(token.clone(), service);
        diagnostic_phase = "serviceDoneExecuting";
        manager.r#serviceDoneExecuting(&token, SERVICE_DONE_EXECUTING_ANON, 0, 0)
            .map_err(service_manager_failure)?;
        Ok(())
        })();
        if result.is_err() {
            crate::native_log_output::warning_record(crate::native_log_output::MAIN, "NativeStartupDiag",
                &format!("DIAG createService_error_before_Instrumentation class={class_name:?} phase={diagnostic_phase} uid={} provider_at_this_hop=N/A failure_class=UNKNOWN original_failure_preserved",
                    native_process_uid::my_uid()));
        }
        result.or_else(|failure| self.service_exception(created.as_ref(), failure, None, || {
            Ok(format!("Unable to create service {class_name}: ").to_utf16_vec())
        }))
    }

    fn service_args(&self, token: SpIBinder, args: ServiceStartArgs) {
        self.ensure_bound("scheduleServiceArgs");
        let Some(service) = self.service_callback(&token) else {
            // ActivityThread ignores a start delivery for a token no longer in mServices.
            return;
        };
        // User callbacks may synchronously register receivers or bindings. Never hold the
        // ActivityThread state mutex across them, or a same-main-thread Context operation would
        // self-deadlock.
        let callback_result = if args.task_removed {
            lock_unpoisoned(&service.instance)
                .on_task_removed(&args)
                .map(|()| START_TASK_REMOVED_COMPLETE)
        } else {
            lock_unpoisoned(&service.instance).on_start_command(&args)
        };
        let result =
            callback_result.unwrap_or_else(|message| fatal("service start callback", message));
        if let Err(message) = crate::native_queued_work::wait_to_finish() {
            fatal("QueuedWork after service start", message);
        }
        let manager = self.manager.require("serviceDoneExecuting(start)");
        self.manager_call(
            "serviceDoneExecuting(start)",
            manager.r#serviceDoneExecuting(
                &token,
                SERVICE_DONE_EXECUTING_START,
                args.start_id,
                result,
            ),
        );
    }

    fn bind_service(&self, data: Arc<ServiceBindingData>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.ensure_bound("scheduleBindService");
        let Some(service) = self.service_callback(&data.token) else { return Ok(()); };
        let result = (|| {
        let mut intent = lock_unpoisoned(&data.intent);
        let base = service._context.base_context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service_delivery::prepare(&mut intent, &service.info, &base)?;
        // Keep this actual Service and its allocating APP image across callback/publication.
        if data.rebind {
            lock_unpoisoned(&service.instance).on_rebind(&intent.value)?;
            let manager = self.manager.attached_endpoint("scheduleBindService")
                .map_err(crate::native_context_impl::context_broadcasts::context_failure)?;
            manager.r#serviceDoneExecuting(&data.token, SERVICE_DONE_EXECUTING_ANON, 0, 0)
                .map_err(service_manager_failure)?;
        } else {
            let endpoint = lock_unpoisoned(&service.instance).on_bind(&intent.value)?;
            let manager = self.manager.attached_endpoint("scheduleBindService")
                .map_err(crate::native_context_impl::context_broadcasts::context_failure)?;
            let wire_intent = intent_to_aidl(&intent.value);
            manager.r#publishService(&data.token, &wire_intent, endpoint.as_ref())
                .map_err(service_manager_failure)?;
        }
        Ok(())
        })();
        result.or_else(|failure| self.service_exception(Some(&service), failure, None, || {
            service_failure_prefix(&service, "Unable to bind to service ",
                Some(&lock_unpoisoned(&data.intent)))
        }))
    }

    fn unbind_service(&self, data: Arc<ServiceBindingData>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.ensure_bound("scheduleUnbindService");
        let Some(service) = self.service_callback(&data.token) else { return Ok(()); };
        let result = (|| {
        let mut intent = lock_unpoisoned(&data.intent);
        let base = service._context.base_context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        service_delivery::prepare(&mut intent, &service.info, &base)?;
        let do_rebind = lock_unpoisoned(&service.instance).on_unbind(&intent.value)?;
        let manager = self.manager.attached_endpoint("scheduleUnbindService")
            .map_err(crate::native_context_impl::context_broadcasts::context_failure)?;
        if do_rebind {
            let wire_intent = intent_to_aidl(&intent.value);
            manager.r#unbindFinished(&data.token, &wire_intent, true)
                .map_err(service_manager_failure)?;
        } else {
            manager.r#serviceDoneExecuting(&data.token, SERVICE_DONE_EXECUTING_ANON, 0, 0)
                .map_err(service_manager_failure)?;
        }
        Ok(())
        })();
        result.or_else(|failure| self.service_exception(Some(&service), failure, None, || {
            service_failure_prefix(&service, "Unable to unbind to service ",
                Some(&lock_unpoisoned(&data.intent)))
        }))
    }

    fn stop_service(&self, token: SpIBinder)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.ensure_bound("scheduleStopService");
        // Original handleStopService removes the maps before invoking onDestroy.
        let Some(service) = lock_unpoisoned(&self.state).services.remove(&token) else {
            let mut text: Vec<u16> = "handleStopService: token=".to_utf16_vec();
            text.extend(service_token_text(&token)?);
            text.extend(" not found.".encode_utf16());
            crate::native_log_output::record_utf16(crate::native_log_output::SYSTEM, 4,
                ACTIVITY_THREAD_LOG_TAG, &text);
            return Ok(());
        };
        let result = (|| {
        lock_unpoisoned(&service.instance).on_destroy()?;
        // detachAndCleanUp is normal-only; throwing onDestroy retains its prior attachment.
        service._context.detach_and_clean_up();
        if let Some(base) = service._context.base_context() {
            // All admitted createServiceBaseContext implementations return their
            // actual ContextImpl, including the service's distinct default base.
            // H119 captures its real outer Service reference through Message recycle.
            let who: Vec<u16> = service.info.component.class_name().to_utf16_vec();
            unsafe { base.schedule_final_cleanup(&who, "Service")?; }
        }
        crate::native_queued_work::wait_to_finish()?;
        let manager = self.manager.attached_endpoint("serviceDoneExecuting(stop)")
            .map_err(crate::native_context_impl::context_broadcasts::context_failure)?;
        manager.r#serviceDoneExecuting(&token, SERVICE_DONE_EXECUTING_STOP, 0, 0)
            .map_err(service_manager_failure)
        })();
        result.or_else(|failure| self.service_exception(Some(&service), failure, Some(&token), || {
            service_failure_prefix(&service, "Unable to stop service ", None)
        }))
    }

    fn service_exception(&self, service: Option<&Arc<ServiceRecord>>,
        failure: native_handler_runtime::CallbackFailure,
        log_handled_stop: Option<&SpIBinder>,
        prefix: impl FnOnce() -> Result<Vec<u16>, native_handler_runtime::CallbackFailure>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let rooted = |failure: native_handler_runtime::CallbackFailure| failure;
        // The original catch is Exception, not Throwable and not all Native errors.
        if !startup_error::is_exception(&failure) { return Err(rooted(failure)); }
        let instrumentation = self.instrumentation()
            .ok_or_else(native_throwable_sdk::null_pointer_failure).map_err(rooted)?;
        let object = service.map(ServiceRecord::reference);
        if instrumentation.on_exception(object.as_ref(), &failure) {
            if let Some(token) = log_handled_stop {
                let mut text: Vec<u16> = "handleStopService: exception for ".to_utf16_vec();
                text.extend(service_token_text(token).map_err(rooted)?);
                let readout = native_throwable_sdk::borrowed_readout(&failure)
                    .ok_or_else(|| rooted(failure.clone()))?;
                unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::SYSTEM,
                    4, ACTIVITY_THREAD_LOG_TAG, &text, readout) }
                    .map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
                    .map_err(rooted)?;
            }
            return Ok(());
        }
        let prefix = prefix().map_err(rooted)?;
        Err(rooted(startup_error::wrap_exception_utf16(prefix, failure)))
    }

    fn timeout_service(&self, token: SpIBinder, start_id: i32) {
        self.ensure_bound("scheduleTimeoutService");
        let component = {
            let state = lock_unpoisoned(&self.state);
            let Some(service) = state.services.get(&token) else {
                // ActivityThread uses Slog.wtf for this stale callback, but it does not create a
                // service or acknowledge normal execution.
                log::error!("scheduleTimeoutService ignored unknown token {token:?}");
                return;
            };
            service.info.component.clone()
        };
        // Service.callOnTimeout performs this synchronous AMS check immediately before invoking
        // app code. A RemoteException is deliberately ignored and the callback still runs.
        let manager = self.manager.require("shouldServiceTimeOut");
        match manager.r#shouldServiceTimeOut(&component_to_aidl(&component), &token) {
            Ok(false) => return,
            Ok(true) => {}
            Err(status) => {
                log::warn!("shouldServiceTimeOut failed for {component}: {status:?}");
            }
        }
        let Some(service) = self.service_callback(&token) else {
            return;
        };
        let callback_result = lock_unpoisoned(&service.instance).on_timeout(start_id);
        callback_result.unwrap_or_else(|message| fatal("service.onTimeout", message));
        // Unlike ordinary service callbacks, Android does not call serviceDoneExecuting here.
    }

    fn registered_receiver(&self, receiver: Arc<RegisteredReceiverRecord>, args: Arc<receiver_delivery::RegisteredReceiverArgs>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let result: Result<(), native_handler_runtime::CallbackFailure> = (|| {
        // LoadedApk.Args.run uses the retained receiver/Context, not a bindApplication gate.
        // Registration itself already supplied the actual receiver and its selected Handler.
        let mut pending = BroadcastPendingResult::new(
            self.manager.require("scheduleRegisteredReceiver"),
            &args.delivery,
            false,
        );
        pending.callback_class_name = receiver.receiver.class_name().map(Arc::from);
        if receiver.forgotten.load(Ordering::Acquire) {
            // Args.run retains its original dispatcher but does not invoke a forgotten receiver.
            pending.inner.send_finished().map_err(|status|
                ReceiverCallbackError::from(status).into_callback_failure())?;
            return Ok(());
        }
        if native_trace_client::is_tag_enabled(native_trace_client::TAG_ACTIVITY_MANAGER) {
            let intent = lock_unpoisoned(&args.intent);
            let name = format!("broadcastReceiveReg: {}", intent.value.action.as_deref()
                .unwrap_or("null"));
            native_trace_client::trace_begin(native_trace_client::TAG_ACTIVITY_MANAGER, Some(&name));
        }
        let callback_result = (|| -> Result<(), native_handler_runtime::CallbackFailure> {
            // Original evaluation order: StrictMode bit, then the retained process
            // PM, then action, then this registration's Context attribution.
            let protected = args.is_protected_broadcast()?;
            let source = receiver.context.attribution_source()?;
            args.prepare(|intent| intent.prepare_to_enter_process(protected, &source))?;
            // This existing Native callback protocol projects read-only fields.
            // The one prepared ParcelledIntent/Bundle remains rooted by Args;
            // no lock or mutable owner borrow spans a foreign onReceive.
            let delivery = args.callback_delivery();
            match &receiver.receiver.receiver {
                RegisteredReceiverBody::Native(callback) =>
                    lock_unpoisoned(callback).on_receive(&delivery, &mut pending),
                RegisteredReceiverBody::Sdk { dispatch, .. } =>
                    context_receiver_integration::sdk_receiver_delivery(
                        dispatch, &delivery, &mut pending, receiver.outer.as_reference(), &receiver.receiver),
            }.map_err(ReceiverCallbackError::into_callback_failure)
        })();
        if let Err(original) = callback_result {
            if !registered_receiver_exception(&original) {
                // Original catch(Exception) does not finish or end the trace for Error.
                // An opaque Native boundary likewise supplies no Exception catch fact.
                return Err(original);
            }
            // API-34 LoadedApk.Args calls sendFinished here, including unordered delivery.
            // A throwing sendFinished supersedes the callback Exception and skips traceEnd.
            pending.inner.send_finished().map_err(|status|
                ReceiverCallbackError::from(status).into_callback_failure())?;
            let handled = receiver.instrumentation.as_ref().map_or(false, |instrumentation| {
                let object = context_receiver_integration::receiver_reference(&receiver.receiver);
                instrumentation.on_exception(Some(&object), &original)
            });
            if !handled {
                // This explicit traceEnd precedes message evaluation/constructor; it is
                // not a finally, and neither virtual toString error is swallowed.
                native_trace_client::trace_end(native_trace_client::TAG_ACTIVITY_MANAGER);
                let intent = lock_unpoisoned(&args.intent).value.clone();
                let text = registered_receiver_error_text(&receiver.receiver, &intent,
                    !args.delivery.owner_payload.is_empty())?;
                let Some(cause) = native_throwable_sdk::retained_cause(&original) else {
                    return Err(original);
                };
                return Err(native_throwable_sdk::runtime_exception_message_cause(Some(&text), cause));
            }
        }
        pending.finish_after_callback().map_err(ReceiverCallbackError::into_callback_failure)?;
        native_trace_client::trace_end(native_trace_client::TAG_ACTIVITY_MANAGER);
        Ok(())
        })();
        // Preserve the registration's actual target and independent image/code root
        // through every early error, including forgotten/sendFinished/trace paths.
        result
    }

    fn manifest_receiver(&self, info: ReceiverInfo, args: Arc<receiver_delivery::RegisteredReceiverArgs>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        self.ensure_bound("scheduleReceiver");
        self.validate_component_delivery(
            "scheduleReceiver",
            &info.component,
            &info.package_name,
            info.defining_uid,
            &info.process_name,
        );
        let mut pending = BroadcastPendingResult::new(
            self.manager.require("scheduleReceiver"),
            &args.delivery,
            true,
        );
        let application = self.application("instantiateReceiver");
        if application.defer_settings_battery_receiver_for_core_diagnostic(&info)? {
            crate::native_log_output::warning(crate::native_log_output::MAIN, "ActivityThread",
                "Core recovery diagnosis defers com.android.settings.fuelgauge.batteryusage.BatteryUsageBroadcastReceiver before construction/onReceive; normal receiver behavior remains unfinished");
            // Retire this real delivery once through its original owner. This
            // is an explicit diagnostic skip, NOT an executed APP callback:
            // no receiver, goAsync, QueuedWork wait or fabricated result exists.
            // sendFinished preserves token/result/ordered/user/flags, commits
            // finished before Binder, ignores only original RemoteException,
            // and returns a real unchecked failure to the same H/Thread path.
            pending.inner.send_finished().map_err(|status|
                ReceiverCallbackError::from(status).into_callback_failure())?;
            return Ok(());
        }
        let mut receiver = None;
        let result: Result<(), native_handler_runtime::CallbackFailure> = (|| {
        // ActivityThread.handleReceiver catches Exception only. A known original Exception
        // sends the result before wrapping; Error and unclassified Native failures escape
        // unchanged without entering that catch. sendFinished itself keeps its typed failure
        // and supersedes the constructor Exception before any wrapper is constructed.
        let constructed = match (|| {
            // Current component admission requires this SAME bound package/LoadedApk.
            // Its original constructor Context is also the Application.attach base;
            // no currentApplication/getApplicationContext lookup substitutes another owner.
            args.prepare_manifest(&info, &self.application_context)?;
            application.instantiate_receiver(&info)
        })()
        {
            Ok(receiver) => receiver,
            Err(original) => {
                if startup_error::is_exception(&original) {
                    pending.inner.send_finished().map_err(|status|
                        ReceiverCallbackError::from(status).into_callback_failure())?;
                    return Err(startup_error::wrap_exception(
                        format!("Unable to instantiate receiver {}: ",
                            info.component.class_name()), original));
                }
                return Err(original);
            }
        };
        receiver = Some(Arc::new(NativeBroadcastReceiverObject::new_with_class(
            info.component.class_name(), constructed)));
        let actual = receiver.as_ref().expect("successful original receiver constructor");
        let callback_result: Result<(), native_handler_runtime::CallbackFailure> = {
            let _current_broadcast =
                CurrentBroadcastIntentActionGuard::enter(lock_unpoisoned(&args.intent).value.action.clone());
            let delivery = args.callback_delivery();
            pending.callback_class_name = actual.class_name().map(Arc::from);
            let result = match &actual.receiver {
                RegisteredReceiverBody::Native(body) => lock_unpoisoned(body).on_receive(&delivery, &mut pending),
                RegisteredReceiverBody::Sdk { .. } => unreachable!("manifest factory returned its concrete native body"),
            }.map_err(ReceiverCallbackError::into_callback_failure);
            match result {
                Ok(()) => Ok(()),
                Err(original) if startup_error::is_exception(&original) => {
                    // sendFinished is inside the catch and before Instrumentation. Its
                    // unchecked failure supersedes the callback Exception; Remote alone
                    // is ignored by the original PendingResult body. TLS clears in finally.
                    pending.inner.send_finished().map_err(|status|
                        ReceiverCallbackError::from(status).into_callback_failure())?;
                    let instrumentation = self.instrumentation()
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    let object = context_receiver_integration::receiver_reference(actual);
                    if instrumentation.on_exception(Some(&object), &original) { Ok(()) }
                    else { Err(startup_error::wrap_exception(format!(
                        "Unable to start receiver {}: ", info.component.class_name()), original)) }
                }
                // Error/unknown Native failure does not acknowledge the broadcast,
                // enter Instrumentation, or stringify/reconstruct its original cause.
                Err(original) => Err(original),
            }
        };
        callback_result?;
        pending.finish_after_callback().map_err(ReceiverCallbackError::into_callback_failure)?;
        // Manifest receiver object is intentionally dropped immediately after onReceive, matching
        // ActivityThread's component lifetime. A detached PendingResult retains only result state.
        Ok(())
        })();
        // One ordered holder covers normal retirement and every owned CF. Destruction
        // of the actual receiver returns before its enclosing Application data retires.
        let _guard = (receiver, application, args, pending.inner.clone());
        result
    }

    fn dispatch_package_broadcast(&self, command: i32, packages: Vec<String>) {
        // ActivityThread.java6452 owns mPackages/mResourcePackages, LoadedApk/resource updates
        // and the ApplicationPackageManager cache notification. Application has no such hook.
        // Those effects remain incomplete; never delegate authority to an APP or ACK a no-op.
        fatal("dispatchPackageBroadcast", format_args!(
            "ActivityThread package-cache broadcast is not implemented: command={command}, packages={packages:?}"));
    }

    fn create_backup_agent(
        &self,
        request: NativeBackupAgentScheduleRequest,
        callback: Strong<dyn INativeBackupAgentConnectionCallback>,
    ) {
        self.backup_agents
            .require("scheduleCreateBackupAgent")
            .unwrap_or_else(|message| fatal("scheduleCreateBackupAgent", message))
            .create_on_main(request, callback);
    }

    fn destroy_backup_agent(
        &self,
        target_user_id: i32,
        package_name: String,
        connection_generation: u64,
    ) {
        self.backup_agents
            .require("scheduleDestroyBackupAgent")
            .unwrap_or_else(|message| fatal("scheduleDestroyBackupAgent", message))
            .destroy_on_main(target_user_id, package_name, connection_generation)
            .unwrap_or_else(|message| fatal("scheduleDestroyBackupAgent", message));
    }
}

impl ActivityThreadDispatcher {
    fn execute_configuration_change_item(&self,item:Arc<configuration_controller::ConfigurationChangeItem>)
        ->Result<(),native_handler_runtime::CallbackFailure>{
        item.execute(self)?;
        // ActivityThread.H EXECUTE_TRANSACTION recycles only after successful
        // execution in the original system process. Errors skip this suffix.
        if self.start_seq==0{item.recycle();}
        Ok(())
    }
}

impl TypedEventDispatcher<ActivityThreadEvent> for ActivityThreadDispatcher {
    fn try_dispatch(&self, event: ActivityThreadEvent) -> Result<(), native_handler_runtime::CallbackFailure> {
        match event {
            ActivityThreadEvent::SetContentCaptureOptionsCallback(package) =>
                self.set_content_capture_options_callback(package),
            ActivityThreadEvent::BindApplication(data) => self.bind_application(data),
            #[cfg(target_os = "android")]
            ActivityThreadEvent::ApplicationInfoChanged(info) => {
                crate::native_resources_manager::with_object_monitor(|| self.loaded_packages.refresh_package_resources(&info))?;
                context::application_package_manager_configuration_changed();
                Ok(())
            },
            ActivityThreadEvent::ExecuteConfigurationTransaction(item)=>self.execute_configuration_change_item(item),
            ActivityThreadEvent::InstallProvider(info) => self.install_scheduled_content_provider(info),
            ActivityThreadEvent::CleanUpSystemUiContext(context) =>
                self.clean_up_system_ui_context(context),
            ActivityThreadEvent::CleanUpContext(cleanup) => self.clean_up_context(cleanup),
            ActivityThreadEvent::CreateService(data) => self.create_service(data.token.clone(),
                data.info.clone()),
            ActivityThreadEvent::BindService(data) => self.bind_service(data),
            ActivityThreadEvent::UnbindService(data) => self.unbind_service(data),
            ActivityThreadEvent::StopService(token) => self.stop_service((*token).clone()),
            ActivityThreadEvent::RegisteredReceiver { receiver, delivery } =>
                self.registered_receiver(receiver, delivery),
            ActivityThreadEvent::ManifestReceiver { info, delivery } =>
                self.manifest_receiver(info, delivery),
            ActivityThreadEvent::Connection { connection, component, endpoint, dead } =>
                connection.do_connected(component, endpoint, dead),
            ActivityThreadEvent::ConnectionDied { connection, component, endpoint } =>
                connection.do_death(component, endpoint),
            event => { self.dispatch(event); Ok(()) },
        }
    }
    fn dispatch(&self, event: ActivityThreadEvent) {
        match event {
            ActivityThreadEvent::SetCoreSettings(_) => unreachable!("SET_CORE_SETTINGS is delivered to the original main H"),
            ActivityThreadEvent::SetContentCaptureOptionsCallback(package) =>
                self.set_content_capture_options_callback(package)
                    .unwrap_or_else(|error| fatal("setContentCaptureOptionsCallback", error)),
            ActivityThreadEvent::CleanUpSystemUiContext(context) =>
                self.clean_up_system_ui_context(context)
                    .unwrap_or_else(|error| fatal("ContextImpl.performFinalCleanup", error)),
            ActivityThreadEvent::CleanUpContext(cleanup) => self.clean_up_context(cleanup)
                .unwrap_or_else(|error| fatal("ContextImpl.performFinalCleanup", error)),
            ActivityThreadEvent::ExecuteConfigurationTransaction(item)=>self.execute_configuration_change_item(item)
                .unwrap_or_else(|error|fatal("ConfigurationChangeItem.execute",error)),
            ActivityThreadEvent::ExecuteClientTransaction(_) =>
                unreachable!("Activity transactions execute on the original main-Rc H target"),
            ActivityThreadEvent::RelaunchActivity(_) =>
                unreachable!("Activity.recreate executes on the original main H"),
            ActivityThreadEvent::EnterAnimationComplete(_) =>
                unreachable!("Activity completion notifications use the same main-Rc H target"),
            ActivityThreadEvent::BindApplication(data) => self.bind_application(data)
                .unwrap_or_else(|error| fatal("bindApplication", error)),
            ActivityThreadEvent::UpdateApplicationStorage(storage) => {
                self.update_application_storage(storage)
            }
            #[cfg(target_os = "android")]
            ActivityThreadEvent::ApplicationInfoChanged(_) => unreachable!("ApplicationInfo changes use the original main H"),
            ActivityThreadEvent::LowMemory => self.low_memory(),
            ActivityThreadEvent::TrimMemory(_) => unreachable!("trimMemory belongs to main-local H"),
            ActivityThreadEvent::Exit => {
                if let Err(message) = self.application("Application.onTerminate").on_terminate() {
                    fatal("Application.onTerminate", message);
                }
                // The process main MessageQueue is deliberately unquittable. ActivityThread's
                // EXIT_APPLICATION path therefore terminates the application process rather
                // than returning from its main loop.
                fatal("scheduleExit", "application main Looper may not quit");
            }
            ActivityThreadEvent::Crash {
                message,
                type_id,
                _opaque_owner_payload: _,
            } => fatal(
                "scheduleCrash",
                format_args!("remote service exception type {type_id}: {message}"),
            ),
            ActivityThreadEvent::CreateService(_) =>
                unreachable!("Service creation executes through the same H typed dispatcher"),
            ActivityThreadEvent::ServiceArgs { token, args } => self.service_args(token, *args),
            ActivityThreadEvent::BindService(_) =>
                unreachable!("Service binding executes through the same H typed dispatcher"),
            ActivityThreadEvent::UnbindService(_) | ActivityThreadEvent::StopService(_) =>
                unreachable!("Service teardown executes through the same H typed dispatcher"),
            ActivityThreadEvent::TimeoutService { token, start_id } => {
                self.timeout_service(token, start_id)
            }
            ActivityThreadEvent::RegisteredReceiver { receiver, delivery } => {
                self.registered_receiver(receiver, delivery)
                    .unwrap_or_else(|error| fatal("registered receiver direct dispatch", error))
            }
            ActivityThreadEvent::ManifestReceiver { .. } =>
                unreachable!("Manifest receiver construction executes through the same H typed dispatcher"),
            ActivityThreadEvent::PackageBroadcast { command, packages } => {
                self.dispatch_package_broadcast(command, packages)
            }
            ActivityThreadEvent::InstallProvider(provider) => {
                self.install_scheduled_content_provider(provider)
                    .unwrap_or_else(|error| fatal("scheduleInstallProvider", error))
            }
            ActivityThreadEvent::UnstableProviderDied(provider) => {
                self.unstable_provider_died(provider)
            }
            ActivityThreadEvent::CreateBackupAgent { request, callback } => {
                self.create_backup_agent(request, callback)
            }
            ActivityThreadEvent::DestroyBackupAgent {
                target_user_id,
                package_name,
                connection_generation,
            } => self.destroy_backup_agent(target_user_id, package_name, connection_generation),
            ActivityThreadEvent::BackupAgentTask(task) => task(),
            ActivityThreadEvent::Connection {
                connection,
                component,
                endpoint,
                dead,
            } => { if let Err(error) = connection.do_connected(component, endpoint, dead) {
                fatal("ServiceConnection callback", error.to_string());
            } },
            ActivityThreadEvent::ConnectionDied {
                connection,
                component,
                endpoint,
            } => { if let Err(error) = connection.do_death(component, endpoint) {
                fatal("ServiceConnection death callback", error.to_string());
            } },
            ActivityThreadEvent::Fatal(message) => fatal("application-thread Binder", message),
        }
    }
}

#[derive(Default)]
struct ProviderRequestKey {
    request: parking_lot::ReentrantMutex<()>,
    // Original key.mLock/mHolder. Notification never takes the request monitor.
    holder: Mutex<Option<Arc<native_content_aidl::aidl::android::content::nativecontent::
        NativeAcquiredProvider::NativeAcquiredProvider>>>,
    published: native_monitor_client::Monitor,
}

struct ProviderHolderCleanup(Arc<ProviderRequestKey>);
impl Drop for ProviderHolderCleanup {
    fn drop(&mut self) {
        let monitor = self.0.published.enter();
        let holder = lock_unpoisoned(&self.0.holder).take();
        drop(monitor);
        drop(holder);
    }
}

struct ActivityThreadContentProviderResolverBridge {
    dispatcher: Weak<ActivityThreadDispatcher>,
    // Retain the original H, but not its strong typed dispatcher: every Context resolver
    // retains this bridge and a permanent typed handler would cycle back into its Context.
    handler: Handler,
    // The runtime's Context/factory authorities retain LoadedApk -> Context -> resolver.
    // Borrow the original ActivityThread-owned attachment, rather than closing that cycle.
    content_providers: Weak<Mutex<Option<NativeContentProviderRuntimeDependencies>>>,
}

impl ActivityThreadContentProviderResolverBridge {
    fn provider_runtime(&self, operation: &str)
        -> Result<NativeContentProviderRuntimeDependencies, ContentError> {
        let dependencies = self.content_providers.upgrade().ok_or(ContentError::ProviderDead)?;
        let retained = { lock_unpoisoned(&dependencies).clone() };
        retained.ok_or_else(|| ContentError::Operation(format!(
            "{operation} requires the D05 ContentProvider runtime before it is attached")))
    }

    fn local_acquire(
        &self,
        authority: &str,
        user_id: i32,
        local: LocalContentProviderAcquireResult,
    ) -> Result<AcquiredProvider, ContentError> {
        let dispatcher = self
            .dispatcher
            .upgrade()
            .ok_or(ContentError::ProviderDead)?;
        // ActivityThread.acquireProvider calls installProvider on its caller after the
        // request monitor/finally, not through an extra posted-and-waited main-H hop.
        dispatcher.acquire_local_provider(authority, user_id, local)
    }
}

impl ContentProviderLifecycleAuthority for ActivityThreadContentProviderResolverBridge {
    #[cfg(target_os = "android")]
    fn get_mime_type_filter(&self, uri: &Arc<crate::native_uri::Uri>, user_id: i32,
        timeout: std::time::Duration) -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        self.provider_runtime("getMimeTypeFilterAsync").map_err(ContentError::into_callback_failure)?
            .lifecycle.get_mime_type_filter(uri, user_id, timeout)
    }

    fn acquire(
        &self,
        calling_package: &str,
        authority: &str,
        user_id: i32,
        reference: ProviderReference,
        ready_timeout_millis: u64,
    ) -> Result<Option<AcquiredProvider>, ContentError> {
        let dispatcher = self.dispatcher.upgrade().ok_or(ContentError::ProviderDead)?;
        if let Some(provider) = dispatcher.acquire_existing_local_provider(authority, user_id)? {
            return Ok(Some(provider));
        }
        let key = dispatcher.provider_request_key(authority, user_id);
        let cleanup = ProviderHolderCleanup(key.clone());
        let (content_providers, result) = {
        let _request = key.request.lock();
        // The original Singleton lookup precedes getContentProvider. The Native typed
        // extension attachment is not evidence that the activity Binder is null.
        #[cfg(target_os = "android")]
        if crate::native_activity_manager_framework_client::get_service()
            .map_err(|error| ContentError::Original(
                native_binder_failure_sdk::status_to_callback_failure(error)))?.is_none() {
            // ART common_throws.cc's interface-invoke diagnostic at this actual dereference.
            // Keep the original NPE object/trace instead of turning it into Native text.
            let message = "Attempt to invoke interface method 'android.app.ContentProviderHolder android.app.IActivityManager.getContentProvider(android.app.IApplicationThread, java.lang.String, java.lang.String, int, boolean)' on a null object reference";
            return Err(ContentError::Original(native_throwable_sdk::null_pointer_message(
                Some(&message.to_utf16_vec()))));
        }
        #[cfg(not(target_os = "android"))]
        if lock_unpoisoned(&dispatcher.manager.endpoint).is_none() {
            return Err(ContentError::NullPointer(
                "ActivityManager.getService() is null in ActivityThread.acquireProvider".to_owned()));
        }
        let content_providers = self.provider_runtime("ContentResolver.acquireProvider")?;
        let result = content_providers.lifecycle.acquire_provider(
            calling_package,
            authority,
            user_id,
            reference,
            ready_timeout_millis,
        )?;
        let result = if let ContentProviderAcquireResult::Pending(_pending) = result {
            // The initial holder retains the counted connection for this complete wait.
            let monitor = key.published.enter();
            let holder_missing = lock_unpoisoned(&key.holder).is_none();
            if holder_missing {
                let timeout = i64::try_from(ready_timeout_millis).map_err(|_| {
                    ContentError::Operation("provider ready timeout does not fit AIDL long".to_owned())
                })?;
                // The shared Thread monitor consumes interruption before reacquiring mLock.
                // Original InterruptedException catch returns null, even if publish raced it.
                match monitor.wait(timeout, 0) {
                    Ok(()) => lock_unpoisoned(&key.holder).clone(),
                    Err(native_monitor_client::WaitError::Interrupted) => None,
                    Err(native_monitor_client::WaitError::InvalidTimeout) =>
                        unreachable!("nonnegative provider ready timeout"),
                }
            } else {
                lock_unpoisoned(&key.holder).clone()
            }
        } else {
            // Ready and local results never wait, but still use the original request monitor.
            return {
                drop(_request);
                drop(cleanup);
                match result {
                    ContentProviderAcquireResult::NotFound => Ok(None),
                    ContentProviderAcquireResult::Remote(remote) => Ok(Some(remote.acquired)),
                    ContentProviderAcquireResult::Local(local) =>
                        self.local_acquire(authority, user_id, local).map(Some),
                    ContentProviderAcquireResult::Pending(_) => unreachable!("handled pending holder"),
                }
            };
        };
        (content_providers, result)
        };
        // Original finally runs after the request monitor, including a timeout/null holder.
        drop(cleanup);
        let Some(holder) = result.filter(|holder| holder.r#provider.is_some()) else {
            return Ok(None);
        };
        match content_providers.lifecycle.published_holder(
            crate::native_content_adapter::retain_provider_holder(&holder), reference)? {
            ContentProviderAcquireResult::NotFound => Ok(None),
            ContentProviderAcquireResult::Remote(remote) => Ok(Some(remote.acquired)),
            ContentProviderAcquireResult::Pending(_) => Ok(None),
            ContentProviderAcquireResult::Local(local) => {
                self.local_acquire(authority, user_id, local).map(Some)
            }
        }
    }

    fn adjust_refs(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
        stable_delta: i32,
        unstable_delta: i32,
    ) -> Result<bool, ContentError> {
        let content_providers = self.provider_runtime("ContentResolver.adjustProviderRefs")?;
        ContentProviderLifecycleAuthority::adjust_refs(
            &*content_providers.lifecycle,
            connection,
            stable_delta,
            unstable_delta,
        )
    }

    fn remove(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
        stable: bool,
    ) -> Result<(), ContentError> {
        let content_providers = self.provider_runtime("ContentResolver.removeProvider")?;
        ContentProviderLifecycleAuthority::remove(&*content_providers.lifecycle, connection, stable)
    }

    fn unstable_provider_died(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
    ) -> Result<(), ContentError> {
        let content_providers = self.provider_runtime("ContentResolver.unstableProviderDied")?;
        ContentProviderLifecycleAuthority::unstable_provider_died(
            &*content_providers.lifecycle,
            connection,
        )
    }

    fn acquire_external(
        &self,
        authority: &str,
        user_id: i32,
        calling_tag: &str,
        token: &Arc<dyn ExternalProviderToken>,
        ready_timeout_millis: u64,
    ) -> Result<Option<AcquiredExternalProvider>, ContentError> {
        let content_providers = self.provider_runtime("ContentResolver.acquireExternalProvider")?;
        ContentProviderLifecycleAuthority::acquire_external(
            &*content_providers.lifecycle,
            authority,
            user_id,
            calling_tag,
            token,
            ready_timeout_millis,
        )
    }

    fn remove_external(
        &self,
        token: &Arc<dyn ExternalProviderToken>,
        authority: &str,
        user_id: i32,
        generation: u64,
    ) -> Result<bool, ContentError> {
        let content_providers = self.provider_runtime("ContentResolver.removeExternalProvider")?;
        ContentProviderLifecycleAuthority::remove_external(
            &*content_providers.lifecycle,
            token,
            authority,
            user_id,
            generation,
        )
    }

    fn app_not_responding_via_provider(
        &self,
        connection: &Arc<dyn ContentProviderConnection>,
    ) -> Result<(), ContentError> {
        let content_providers = self.provider_runtime("ContentResolver.appNotRespondingViaProvider")?;
        ContentProviderLifecycleAuthority::app_not_responding_via_provider(
            &*content_providers.lifecycle,
            connection,
        )
    }
}

impl ProviderDeathAuthority for ActivityThreadContentProviderResolverBridge {
    fn link_endpoint_death(
        &self,
        endpoint: Arc<dyn ContentProviderEndpoint>,
        callback: Arc<dyn Fn() + Send + Sync>,
    ) -> Result<Option<Box<dyn ProviderDeathRegistration>>, ContentError> {
        let dispatcher = self
            .dispatcher
            .upgrade()
            .ok_or(ContentError::ProviderDead)?;
        if dispatcher.is_local_provider_endpoint(&endpoint) {
            // A local provider shares this process lifetime and must not be represented by a
            // remote Binder death recipient or an AMS connection.
            return Ok(None);
        }
        self.provider_runtime("ContentResolver.linkProviderDeath")?
            .remote_death
            .link_endpoint_death(endpoint, callback)
    }
}

/// Pair supplied to the shared D05 `NativeContentResolver`. Both handles reference one bridge so
/// Local remains no-release while Remote keeps the frozen stable/unstable/death implementation.
#[derive(Clone)]
pub struct NativeContentProviderResolverAuthorities {
    bridge: Arc<ActivityThreadContentProviderResolverBridge>,
}

impl NativeContentProviderResolverAuthorities {
    pub fn lifecycle(&self) -> Arc<dyn ContentProviderLifecycleAuthority> {
        self.bridge.clone()
    }

    pub fn death(&self) -> Arc<dyn ProviderDeathAuthority> {
        self.bridge.clone()
    }
}

// ContextImpl's ApplicationContentResolver constructor. The ActivityThread bridge already
// exists, but its provider runtime may still be unattached; construction acquires no provider.
// systemMain and handleBindApplication complete this before publishing Applications.
fn construct_application_content_resolver(context: &NativeApplicationContext,
    authorities: &NativeContentProviderResolverAuthorities, main_handler: &Handler,
    uid: u32, package: String) -> Result<(), ActivityThreadStartupError> {
    let hardware_timeout_multiplier = rustutils::system_properties::read("ro.hw_timeout_multiplier")
        .map_err(|error| ActivityThreadStartupError::from(format!(
            "reading ro.hw_timeout_multiplier failed: {error}")))?
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0).unwrap_or(1);
    let mut attribution = ContentAttribution {
            calling_pid: i32::try_from(std::process::id())
                .map_err(|_| ActivityThreadStartupError::from("process ID exceeds int"))?,
            calling_uid: uid, calling_package: package,
            attribution_tag: context.attribution_tag().map(str::to_owned),
            attribution_source: None,
        };
    // These are this exact ContextImpl/ApplicationContentResolver constructor's fields,
    // including its already-owned original default Binder token. No receiving process
    // manufactures a replacement token when a source later crosses Binder.
    attribution.attribution_source = Some(crate::native_attribution_source_client::StateObject::new(
        attribution.calling_pid, attribution.calling_uid as i32,
        Some(attribution.calling_package.clone()), attribution.attribution_tag.clone(),
        Some(context.attribution_source_token()), None, Vec::new()));
    let resolver = NativeContentResolver::new(attribution, authorities.lifecycle(), authorities.death(),
        Arc::new(content_resolver_scheduler::MainContentResolverScheduler::new(main_handler)),
        Arc::new(content_resolver_scheduler::AppContentResolverDiagnostics),
        hardware_timeout_multiplier, context.registration_user_id(),
        context.application_target_sdk()?, context.content_package_name_reader())
        .map_err(|error| ActivityThreadStartupError::from(error.into_callback_failure()))?;
    context.bind_content_resolver(resolver).map_err(ActivityThreadStartupError::from)
}

fn send_configuration_item_on(handler:&TypedHandler<ActivityThreadEvent>,
    item:Arc<configuration_controller::ConfigurationChangeItem>)->Result<(),native_handler_runtime::HandlerError>{
    // Message keeps the same item allocation. Successful system recycling clears
    // its Configuration field before Message itself is recycled; this root does
    // not keep that retired field alive. Failure/discard do not simulate recycle.
    handler.send_with_retirement(ActivityThreadEvent::ExecuteConfigurationTransaction(item.clone()),
        MessageOptions{what:159,..MessageOptions::default()},item.clone()).map_err(|error|match error{
            native_handler_runtime::HandlerError::CallbackFailed(failure)=>native_handler_runtime::HandlerError::CallbackFailed(
                failure),
            native_handler_runtime::HandlerError::QueueClosed=>native_handler_runtime::HandlerError::QueueClosed,
            other=>native_handler_runtime::HandlerError::CallbackFailed(native_handler_runtime::CallbackFailure::new(other)),
        })
}

// Only inspect the already-retained receiver when its real delivery failed. This
// neither queries a remote descriptor nor invokes Object.toString or receiver code.
fn registered_receiver_ingress_failure(stage: &str, receiver: &SpIBinder,
    delivery: &WireBroadcastDelivery, status: &Status) {
    let class = receiver.clone().get_class().map(|class| class.get_descriptor());
    let record = RawBinder::<RegisteredReceiverToken>::try_from(receiver.clone()).ok()
        .and_then(|inner| inner.0.upgrade());
    let receiver_class = record.as_ref().and_then(|record| record.receiver.class_name());
    crate::native_log_output::error_record(crate::native_log_output::SYSTEM, "NativeBroadcastDiag",
        &format!("registered_receiver failure owner=ActivityThread stage={stage} receiver=0x{:x} receiver_remote={} binder_class={class:?} receiver_class={receiver_class:?} action={:?} user={} ordered={} assume_delivered={} exception={:?} transaction={:?} service_specific={} payload=REDACTED",
            native_binder_death::object_identity(receiver), receiver.is_remote(),
            delivery.intent.action, delivery.sendingUserId, delivery.ordered,
            delivery.assumeDelivered, status.exception_code(), status.transaction_error(),
            status.service_specific_error()));
}

#[derive(Clone)]
struct NativeApplicationThreadBinder {
    handler: TypedHandler<ActivityThreadEvent>,
    receiver_dispatcher: Weak<ActivityThreadDispatcher>,
    process_state: Arc<activity_process_state::ActivityProcessState>,
    network_policy: Arc<network_policy::NetworkPolicyState>,
    start_seq: u64,
    provider_info_codec: NativeContentProviderInfoWireCodec,
}

impl NativeApplicationThreadBinder {
    fn schedule_transaction(&self, transaction: activity_transaction::ClientTransaction)
        -> binder::Result<()> {
        let target = transaction.lifecycle_request().map(|item| item.target_state());
        activity_transaction_executor::activity_window_diag("IApplicationThread.scheduleTransaction.enter", None,
            format_args!("token_present={} lifecycle_target={target:?}", transaction.activity_token().is_some()), None);
        let result = (|| {
        let owner = self.receiver_dispatcher.upgrade().ok_or_else(||
            native_binder_death::failure::callback_failure_to_status(
                native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::NotConnected, "same ApplicationThread owner was released"))))?;
        // Original ApplicationThread.scheduleTransaction prepares on the calling Binder
        // thread before posting to H. A closed queue does not undo this prefix.
        transaction.pre_execute(&owner)
            .map_err(native_binder_death::failure::callback_failure_to_status)?;
        self.send_configuration_transaction(ActivityThreadEvent::ExecuteClientTransaction(transaction))
        })();
        match &result {
            Ok(()) => activity_transaction_executor::activity_window_diag("IApplicationThread.scheduleTransaction.return", None,
                format_args!("lifecycle_target={target:?} ok=true"), None),
            Err(status) => activity_transaction_executor::activity_window_diag("IApplicationThread.scheduleTransaction.status", None,
                format_args!("lifecycle_target={target:?} exception={:?} service={} transport={:?} local_lease={}",
                    status.exception_code(), status.service_specific_error(), status.transaction_error(),
                    status.local_exception().is_some()), None),
        }
        result
    }

    fn send_configuration_transaction(&self, event: ActivityThreadEvent) -> binder::Result<()> {
        let result=match event {
            ActivityThreadEvent::ExecuteConfigurationTransaction(item)=>send_configuration_item_on(&self.handler,item),
            event=>self.handler.send(event,MessageOptions::default()),
        };
        match &result {
            Ok(()) => activity_transaction_executor::activity_window_diag("transaction.H_enqueue.accepted", None,
                format_args!(""), None),
            Err(native_handler_runtime::HandlerError::QueueClosed) =>
                activity_transaction_executor::activity_window_diag("transaction.H_enqueue.closed_ignored", None,
                    format_args!("original_send_false_ignored"), None),
            Err(native_handler_runtime::HandlerError::CallbackFailed(failure)) =>
                activity_transaction_executor::activity_window_diag("transaction.H_enqueue.callback_failed", None,
                    format_args!(""), Some(failure)),
            Err(_) => activity_transaction_executor::activity_window_diag("transaction.H_enqueue.handler_error", None,
                format_args!("kind=UNKNOWN"), None),
        }
        match result {
            // Original scheduleTransaction ignores sendMessage(false); preExecute
            // has already committed its pending value even if the queue closed.
            Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_handler_runtime::HandlerError::CallbackFailed(failure)) =>
                Err(native_binder_death::failure::callback_failure_to_status(failure)),
            Err(error) => Err(native_binder_death::failure::callback_failure_to_status(
                native_handler_runtime::CallbackFailure::new(error))),
        }
    }

    fn schedule_activity_configuration_transaction(&self, token: &SpIBinder,
        wire: &native_application_thread_aidl::aidl::android::app::nativeactivitythread::
            NativeConfigurationData::NativeConfigurationData,
        display_id: i32) -> binder::Result<()> {
        let configuration = configuration_transport::configuration_from_aidl(wire)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        let configuration = crate::native_configuration::ConfigurationReference::copy_of(&configuration);
        let item: Arc<dyn activity_transaction::ClientTransactionItem> = Arc::new(
            activity_transaction_items::ActivityConfigurationChangeItem { configuration, display_id });
        self.schedule_transaction(activity_transaction::ClientTransaction::new(
            Some(token.clone()), Some(vec![Some(item)]), None))
    }

    fn send(&self, event: ActivityThreadEvent) -> binder::Result<()> {
        self.handler
            .send(event, MessageOptions::default())
            .map_err(|error| {
                illegal_state(format!("application main queue rejected callback: {error}"))
            })
    }

    fn send_service<T: Send + Sync + 'static>(&self, event: ActivityThreadEvent,
        what: i32, data: Arc<T>) -> binder::Result<()> {
        let dispatcher = self.receiver_dispatcher.upgrade().ok_or_else(||
            native_binder_death::failure::callback_failure_to_status(
                native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::NotConnected, "same ApplicationThread owner was released"))))?;
        // Original Message.obj survives typed event.take through Looper recycle.
        // Use an outward view of the SAME mH, not another Handler or queue. The
        // independent source is also retired on rejection/cancel/error discard.
        // SAFETY: the SDK clone transfers one owned handle for the same resident
        // mH. data is the original outgoing Service message's Arc, retained in
        // MessageRecord until recycle/discard; this escaping view is not stored
        // back into the resident Handler and cannot form an inward source cycle.
        let handler = unsafe { crate::native_handler_runtime_owner::handler_with_source_lease(
            self.handler.handler().clone().into_owned_native_handle(),
            native_application_abi::SourceLease::Rust(data.clone())) };
        let handler = unsafe { Handler::from_owned_native_handle(handler) }.typed(dispatcher);
        match handler.send(event, MessageOptions { what, ..MessageOptions::default() }) {
            Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_handler_runtime::HandlerError::CallbackFailed(failure)) => Err(
                native_binder_death::failure::callback_failure_to_status(failure)),
            Err(error) => Err(native_binder_death::failure::callback_failure_to_status(native_handler_runtime::CallbackFailure::new(error))),
        }
    }

    fn send_fatal(&self, message: impl Into<String>) -> binder::Result<()> {
        self.send(ActivityThreadEvent::Fatal(message.into()))
    }
}

impl Interface for NativeApplicationThreadBinder {}

impl INativeApplicationThread for NativeApplicationThreadBinder {
    fn r#scheduleApplicationInfoChanged(&self, resources: &crate::native_package_client::ApplicationResources)
        -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        #[cfg(target_os = "android")]
        {
            let info = Arc::new(resources.clone());
            self.send_service(ActivityThreadEvent::ApplicationInfoChanged(info.clone()), 156, info)
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = resources;
            Err(StatusCode::UNKNOWN_TRANSACTION.into())
        }
    }
    fn r#scheduleEnterAnimationComplete(&self, token: Option<&SpIBinder>) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        match self.handler.send(ActivityThreadEvent::EnterAnimationComplete(token.cloned()),
            MessageOptions { what: 149, ..MessageOptions::default() }) {
            // ApplicationThread ignores Handler.sendMessage(false); no APP callback ran.
            Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_handler_runtime::HandlerError::CallbackFailed(failure)) =>
                Err(native_binder_death::failure::callback_failure_to_status(failure)),
            Err(error) => Err(native_binder_death::failure::callback_failure_to_status(
                native_handler_runtime::CallbackFailure::new(error))),
        }
    }

    fn r#scheduleTransaction(&self,
        wire: &native_application_thread_aidl::aidl::android::app::nativeactivitythread::
            NativeActivityClientTransaction::NativeActivityClientTransaction) -> binder::Result<()> {
        use native_application_thread_aidl::aidl::android::app::nativeactivitythread::{
            NativeActivityLifecycleItem::NativeActivityLifecycleItem,
            NativeActivityCallbackItem::NativeActivityCallbackItem,
        };
        let _transaction = BinderTransactionContext::capture();
        let request = wire.lifecycleRequest.as_ref().map(|request|
            -> binder::Result<Arc<dyn activity_transaction::ActivityLifecycleItem>> { Ok(match request {
            NativeActivityLifecycleItem::Pause(item) => Arc::new(activity_transaction_items::PauseActivityItem {
                finished: item.finished, user_leaving: item.userLeaving,
                config_changes: item.configChanges, dont_report: item.dontReport,
                auto_entering_pip: item.autoEnteringPip,
            }),
            NativeActivityLifecycleItem::Destroy(item) => Arc::new(activity_transaction_items::DestroyActivityItem {
                finished: item.finished, config_changes: item.configChanges,
            }),
            NativeActivityLifecycleItem::Resume(item) => Arc::new(activity_transaction_items::ResumeActivityItem {
                process_state: item.processState, update_process_state: item.updateProcessState,
                is_forward: item.isForward, should_send_compat_fake_focus: item.shouldSendCompatFakeFocus,
            }),
            NativeActivityLifecycleItem::Stop(item) => Arc::new(activity_transaction_items::StopActivityItem {
                config_changes: item.configChanges,
            }),
            NativeActivityLifecycleItem::Start(item) => Arc::new(activity_transaction_items::StartActivityItem {
                activity_options: item.activityOptions.as_ref().map(
                    crate::native_application_thread_client::launch_activity_transport::read_options).transpose()?,
            }),
        }) }).transpose()?;
        let callbacks = wire.callbacks.as_ref().map(|callbacks| callbacks.iter().map(|callback|
            callback.as_ref().map(|callback| -> binder::Result<Arc<dyn activity_transaction::ClientTransactionItem>> {
                match callback {
                    NativeActivityCallbackItem::Launch(item) => Ok(Arc::new(
                        activity_launch_item::LaunchActivityItem::from_read(
                            crate::native_application_thread_client::launch_activity_transport::
                                launch_from_aidl(item,crate::native_application_info_parcel::read_activity_member)?))),
                    NativeActivityCallbackItem::TopResumed(on_top) => Ok(Arc::new(
                        activity_transaction_items::TopResumedActivityChangeItem { on_top: *on_top })),
                    NativeActivityCallbackItem::Relaunch(item) => Ok(Arc::new(
                        activity_relaunch::ActivityRelaunchItem::new(
                            crate::native_application_thread_client::launch_activity_transport::relaunch_from_aidl(item)?))),
                    NativeActivityCallbackItem::NewIntent(item) => Ok(Arc::new(
                        activity_transaction_items::NewIntentItem {
                            intents: crate::native_application_thread_client::launch_activity_transport::
                                read_new_intents(item.intents.as_deref())?,
                            resume: item.resume,
                        })),
                }
            }).transpose()).collect::<binder::Result<Vec<_>>>()).transpose()?;
        // Decoding creates precisely one original item allocation. The same Arc is
        // preExecuted on this invoking thread and subsequently queued in ClientTransaction.
        self.schedule_transaction(activity_transaction::ClientTransaction::new(
            wire.activityToken.clone(), callbacks, request))
    }

    fn r#bindApplication(&self, data: &WireBindApplicationData) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        crate::native_framework_service_manager::init_application_service_cache(
            data.commonServices.iter().map(|entry|
                (entry.name.as_bytes().to_vec(), entry.service.clone())))
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        // Original ApplicationThread.bindApplication posts SET_CORE_SETTINGS
        // before constructing/posting AppBindData. No early Bundle map decode
        // or synchronous assignment on this Binder thread replaces that H work.
        self.r#setCoreSettings(data.coreSettings.as_ref())?;
        match bind_application_from_wire(data, self.start_seq, &self.provider_info_codec) {
            Ok(mut data) => {
                // Original ApplicationThread.bindApplication, on the transaction
                // thread before H: set the shared process scale, then scale config.
                crate::native_default_compatibility_info_client::update_override_scale(&data.configuration.compatibility);
                crate::native_default_compatibility_info_client::apply_override_scale_if_needed(
                    &mut data.configuration.configuration);
                self.send(ActivityThreadEvent::BindApplication(data))
            }
            Err(ActivityThreadStartupError::NativeBoundary(message)) => self.send_fatal(message),
            Err(original) => Err(native_binder_failure_sdk::callback_failure_to_status(
                original.into_callback_failure())),
        }
    }

    fn r#setCoreSettings(&self, wire: Option<&native_application_thread_aidl::aidl::android::app::
        nativeactivitythread::NativeLaunchBundle::NativeLaunchBundle>) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let value = wire.map(|wire| launch_bundle_transport::resident_bundle_from_holder(&wire.payload))
            .transpose().map_err(Status::from)?.flatten();
        let value = Arc::new(value);
        // The same original H dispatches 138. Retain the nullable message value
        // through invocation; the handler adds it to a thrown failure's lease,
        // or stores that same Bundle in mCoreSettings before any later getter.
        match self.handler.send(ActivityThreadEvent::SetCoreSettings(value.clone()),
            MessageOptions { what: 138, ..MessageOptions::default() }) {
            Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
            Err(native_handler_runtime::HandlerError::CallbackFailed(failure)) => Err(
                native_binder_failure_sdk::callback_failure_to_status(failure)),
            Err(error) => Err(native_binder_failure_sdk::callback_failure_to_status(native_handler_runtime::CallbackFailure::new(error))),
        }
    }

    fn r#scheduleConfigurationChange(&self,
        wire: &native_application_thread_aidl::aidl::android::app::nativeactivitythread::
            NativeConfigurationData::NativeConfigurationData,
        device_id: i32) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let configuration=configuration_transport::configuration_from_aidl(wire)
            .map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        // Parcel created this receiving Configuration; only local sends retain the sender fields.
        let configuration:Arc<dyn crate::native_configuration::ConfigurationFieldAccess+Send+Sync>=
            Arc::new(crate::native_configuration::ConfigurationReference::from_value(configuration));
        let item=Arc::new(configuration_controller::ConfigurationChangeItem::obtain(configuration,device_id));
        let owner=self.receiver_dispatcher.upgrade()
            .ok_or_else(||illegal_state("ApplicationThread configuration owner is released"))?;
        item.pre_execute(&owner).map_err(native_binder_failure_sdk::callback_failure_to_status)?;
        self.send_configuration_transaction(ActivityThreadEvent::ExecuteConfigurationTransaction(item))
    }

    fn r#scheduleActivityConfigurationChange(&self, token: &SpIBinder,
        wire: &native_application_thread_aidl::aidl::android::app::nativeactivitythread::
            NativeConfigurationData::NativeConfigurationData) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.schedule_activity_configuration_transaction(token, wire, -1)
    }

    fn r#scheduleActivityMovedToDisplay(&self, token: &SpIBinder, display_id: i32,
        wire: &native_application_thread_aidl::aidl::android::app::nativeactivitythread::
            NativeConfigurationData::NativeConfigurationData) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.schedule_activity_configuration_transaction(token, wire, display_id)
    }

    fn r#scheduleApplicationStorageChanged(
        &self,
        storage_data: &WireApplicationStorageData,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        match application_storage_from_wire(storage_data) {
            Ok(storage) => self.send(ActivityThreadEvent::UpdateApplicationStorage(storage)),
            Err(message) => self.send_fatal(message),
        }
    }

    fn r#scheduleExit(&self) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.send(ActivityThreadEvent::Exit)
    }

    fn r#scheduleCrash(
        &self,
        message: &str,
        type_id: i32,
        owner_payload: &[u8],
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        // API-34 schedules a message/type/Bundle and constructs a RemoteServiceException only
        // after this reaches the main Looper. These opaque native owner bytes are not an exact
        // Throwable-derived ParcelableCrashInfo, so they stay on the existing fail-closed fatal
        // path rather than being projected into a fabricated RuntimeInit report.
        self.send(ActivityThreadEvent::Crash {
            message: message.to_owned(),
            type_id,
            _opaque_owner_payload: owner_payload.to_vec(),
        })
    }

    fn r#setProcessState(&self, state: i32) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        // API-34 ApplicationThread.setProcessState updates runtime process state synchronously
        // on the incoming Binder thread. It is not an application component callback and must
        // not be reordered behind main-Looper lifecycle work.
        self.process_state.update(state, true);
        Ok(())
    }

    fn r#setNetworkBlockSeq(&self, sequence: i64) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.network_policy.set(sequence);
        Ok(())
    }

    fn r#updateTimeZone(&self) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        // ApplicationThread.updateTimeZone runs here, not through H. No bind/readiness gate,
        // explicit zone ID or ICU4C global default: invalidate the original process-local owner.
        #[cfg(native_framework_libcore)]
        crate::native_core_oj::native_time_zone::clear_default();
        #[cfg(not(native_framework_libcore))]
        native_time_zone_client::clear_default();
        Ok(())
    }

    fn r#scheduleCreateService(
        &self,
        service_token: &SpIBinder,
        info: &WireServiceInfo,
        process_state: i32,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.process_state.update(process_state, false);
        match service_info_from_wire(info) {
            Ok(info) => {
                let data = Arc::new(ServiceCreateData { token: service_token.clone(), info });
                self.send_service(ActivityThreadEvent::CreateService(data.clone()), 114, data)
            },
            Err(message) => self.send_fatal(message),
        }
    }

    fn r#scheduleServiceArgs(
        &self,
        service_token: &SpIBinder,
        args: &[WireServiceStartArgs],
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        // Binder unmarshals the complete typed array before ApplicationThread is invoked. Mirror
        // that all-or-nothing entry boundary so a malformed later element cannot make an earlier
        // start callback observable before this transaction is rejected.
        let args = args
            .iter()
            .map(service_args_from_wire)
            .collect::<Result<Vec<_>, _>>();
        let args = match args {
            Ok(args) => args,
            Err(message) => return self.send_fatal(message),
        };
        // ActivityThread posts one H.SERVICE_ARGS message per ServiceStartArgs, retaining list
        // order and allowing other Binder transactions to queue only after this transaction.
        for args in args {
            self.send(ActivityThreadEvent::ServiceArgs {
                token: service_token.clone(),
                args: Box::new(args),
            })?;
        }
        Ok(())
    }

    fn r#scheduleBindService(
        &self,
        service_token: &SpIBinder,
        intent: &WireIntent,
        rebind: bool,
        process_state: i32,
        bind_sequence: i64,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.process_state.update(process_state, false);
        match intent_from_aidl(intent) {
            Ok(intent) => {
                let intent = service_delivery::received(intent)
                    .map_err(native_binder_death::failure::callback_failure_to_status)?;
                let data = Arc::new(ServiceBindingData { token: service_token.clone(),
                    intent: Mutex::new(intent), rebind, bind_sequence: bind_sequence as u64 });
                self.send_service(ActivityThreadEvent::BindService(data.clone()), 121, data)
            },
            Err(message) => self.send_fatal(message),
        }
    }

    fn r#scheduleUnbindService(
        &self,
        service_token: &SpIBinder,
        intent: &WireIntent,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        match intent_from_aidl(intent) {
            Ok(intent) => {
                let intent = service_delivery::received(intent)
                    .map_err(native_binder_death::failure::callback_failure_to_status)?;
                let data = Arc::new(ServiceBindingData { token: service_token.clone(),
                    intent: Mutex::new(intent), rebind: false, bind_sequence: 0 });
                self.send_service(ActivityThreadEvent::UnbindService(data.clone()), 122, data)
            },
            Err(message) => self.send_fatal(message),
        }
    }

    fn r#scheduleStopService(&self, service_token: &SpIBinder) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let token = Arc::new(service_token.clone());
        self.send_service(ActivityThreadEvent::StopService(token.clone()), 116, token)
    }

    fn r#scheduleTimeoutService(
        &self,
        service_token: &SpIBinder,
        start_id: i32,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.send(ActivityThreadEvent::TimeoutService {
            token: service_token.clone(),
            start_id,
        })
    }

    fn r#scheduleRegisteredReceiver(
        &self,
        receiver: &SpIBinder,
        delivery: &WireBroadcastDelivery,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let mut stage = "custom_receiver_projection";
        let result = (|| {
        // Original custom IIntentReceiver branch: unlike LoadedApk's InnerReceiver this
        // invokes the callback on the receiving thread. A local system result arrives via
        // SameProcessApplicationThread on android.fg, not ActivityThread's main Handler.
        use native_application_thread_aidl::aidl::android::app::nativeactivitythread::INativeIntentReceiver::INativeIntentReceiver;
        let mut receiver_binder = receiver.clone();
        let custom_receiver: Option<Strong<dyn INativeIntentReceiver>> = match receiver_binder.get_class() {
            Some(class) if class.get_descriptor() == "android.app.nativeactivitythread.INativeIntentReceiver" =>
                Some(receiver_binder.into_interface().map_err(Status::from)?),
            Some(_) => None, // Existing LoadedApk/registered token; dispatch below.
            None => match receiver_binder.into_interface() {
                Ok(receiver) => Some(receiver),
                Err(binder::StatusCode::BAD_TYPE) => None,
                Err(status) => return Err(Status::from(status)),
            },
        };
        if let Some(callback) = custom_receiver {
            stage = "custom_receiver_call";
            if !delivery.assumeDelivered {
                crate::native_log_wtf::wtf(crate::native_log_wtf::MAIN, "ActivityThread",
                    "scheduleRegisteredReceiver() called for custom IIntentReceiver without mechanism to finish delivery", None);
            }
            if delivery.sendingUid != -1 || delivery.sendingPackage.is_some() {
                crate::native_log_wtf::wtf(crate::native_log_wtf::MAIN, "ActivityThread",
                    "scheduleRegisteredReceiver() called for custom IIntentReceiver without mechanism to propagate the sender's identity", None);
            }
            return callback.r#performReceive(delivery);
        }
        stage = "delivery_from_wire";
        match broadcast_delivery_from_wire(delivery) {
            Ok(delivery) => {
                stage = "dispatcher_owner";
                let dispatcher = self.receiver_dispatcher.upgrade().ok_or_else(||
                    illegal_state("Native registered receiver lost its ActivityThread owner"))?;
                stage = "inner_receiver_projection";
                let inner = RawBinder::<RegisteredReceiverToken>::try_from(receiver.clone())
                    .map_err(Status::from)?;
                let record = inner.0.upgrade();
                let Some(record) = record else {
                    // InnerReceiver's dispatcher was released BEFORE performReceive. Complete
                    // on this receiving thread, preserving result values even when unordered;
                    // only abort is forced false. This is not PendingResult.sendFinished's catch.
                    if delivery.assume_delivered { return Ok(()); }
                    let mut result = delivery.result;
                    result.abort = false;
                    stage = "finish_unregistered_receiver";
                    return dispatcher.manager.require("finish unregistered receiver")
                        .r#finishReceiver(&broadcast_result_to_wire(&result)).map_err(|status| {
                            if native_binder_death::is_remote_aidl_exception_status(&status) {
                                native_binder_death::remote_exception::rethrow_from_system_server(status)
                            } else { status }
                        });
                };
                stage = "received_args";
                let delivery = Arc::new(receiver_delivery::RegisteredReceiverArgs::received(delivery)
                    .map_err(native_binder_death::failure::callback_failure_to_status)?);
                let posted_delivery = delivery.clone();
                // Keep the local Args receiver alive through an enqueue rejection and its
                // synchronous finishReceiver call, even if the queue drops its task first.
                let posted_record = record.clone();
                stage = "enqueue_args";
                let posted = match record.dispatch.clone() {
                    RegisteredReceiverDispatch::Handler(executor) => {
                        let owner = dispatcher.clone();
                        executor.execute_fallible(move || owner.registered_receiver(posted_record, posted_delivery))
                    }
                    RegisteredReceiverDispatch::Main => {
                        self.handler.send(ActivityThreadEvent::RegisteredReceiver {
                            receiver: posted_record, delivery: posted_delivery,
                        }, MessageOptions::default())
                    }
                };
                match posted {
                    Ok(()) => Ok(()),
                    Err(native_handler_runtime::HandlerError::QueueClosed) => {
                        // Original Handler.post returned false. Args.sendFinished is immediate,
                        // not another main-queue message, and catches only RemoteException.
                        stage = "finish_rejected_receiver";
                        BroadcastPendingResult::new(dispatcher.manager.require("finish rejected receiver"),
                            &delivery.delivery, false).inner.send_finished()
                    }
                    Err(error) => Err(illegal_state(format!(
                        "Native registered receiver enqueue failed: {error}"))),
                }
            }
            Err(message) => self.send_fatal(message),
        }
        })();
        if let Err(status) = &result {
            registered_receiver_ingress_failure(stage, receiver, delivery, status);
        }
        result
    }

    fn r#scheduleReceiver(
        &self,
        receiver: &WireReceiverInfo,
        delivery: &WireBroadcastDelivery,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        match receiver_info_from_wire(receiver).and_then(|info| {
            broadcast_delivery_from_wire(delivery).map(|delivery| (info, delivery))
        }) {
            Ok((info, delivery)) => {
                let delivery = Arc::new(receiver_delivery::RegisteredReceiverArgs::received(delivery)
                    .map_err(native_binder_death::failure::callback_failure_to_status)?);
                self.send(ActivityThreadEvent::ManifestReceiver { info, delivery })
            }
            Err(message) => self.send_fatal(message),
        }
    }

    fn r#dispatchPackageBroadcast(&self, command: i32, packages: &[String]) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        // Keep this on ActivityThread's same normal main Handler. All calls on the canonical
        // application-thread Binder are oneway, so Binder's per-object ordering places this
        // invalidation relative to bind/component callbacks before the Handler enqueue.
        self.send(ActivityThreadEvent::PackageBroadcast {
            command,
            packages: packages.to_vec(),
        })
    }

    fn r#scheduleInstallProvider(&self, provider: &WireContentProviderInfo) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        match self.provider_info_codec.decode(provider) {
            Ok(provider) => self.send(ActivityThreadEvent::InstallProvider(provider)),
            Err(error) => self.send_fatal(format!(
                "scheduleInstallProvider rejected ProviderInfo: {error}"
            )),
        }
    }

    fn r#notifyContentProviderPublishStatus(&self,
        holder: &native_content_aidl::aidl::android::content::nativecontent::
            NativeAcquiredProvider::NativeAcquiredProvider,
        authorities: &str, user_id: i32, _published: bool) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let dispatcher = self.receiver_dispatcher.upgrade()
            .ok_or_else(|| Status::from(StatusCode::DEAD_OBJECT))?;
        // One callback holder is shared by every original authority key, not copied per key.
        let holder = Arc::new(crate::native_content_adapter::retain_provider_holder(holder));
        for authority in crate::native_content_adapter::java_provider_authority_split(authorities) {
            let key = dispatcher.provider_request_key(&authority, user_id);
            let monitor = key.published.enter();
            let mut retained = lock_unpoisoned(&key.holder);
            let previous = retained.replace(holder.clone());
            monitor.notify_all();
            drop(retained);
            drop(monitor);
            drop(previous);
        }
        Ok(())
    }

    fn r#unstableProviderDied(
        &self,
        provider: &Strong<dyn INativeContentProvider>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.send(ActivityThreadEvent::UnstableProviderDied(provider.clone()))
    }

    fn r#scheduleCreateBackupAgent(
        &self,
        request: &WireBackupAgentBindRequest,
        callback: &Strong<dyn INativeBackupAgentConnectionCallback>,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        match NativeBackupAgentScheduleRequest::from_wire(request) {
            Ok(request) => self.send(ActivityThreadEvent::CreateBackupAgent {
                request,
                callback: callback.clone(),
            }),
            Err(message) => self.send_fatal(message),
        }
    }

    fn r#scheduleDestroyBackupAgent(
        &self,
        target_user_id: i32,
        package_name: &str,
        connection_generation: i64,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        match backup_agent::destroy_request_from_wire(
            target_user_id,
            package_name,
            connection_generation,
        ) {
            Ok((target_user_id, package_name, connection_generation)) => {
                self.send(ActivityThreadEvent::DestroyBackupAgent {
                    target_user_id,
                    package_name,
                    connection_generation,
                })
            }
            Err(message) => self.send_fatal(message),
        }
    }

    fn r#scheduleLowMemory(&self) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        self.send(ActivityThreadEvent::LowMemory)
    }

    fn r#notifyCleartextNetwork(&self, first_packet: &[u8]) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        // Borrow this process root's existing Runtime operations through its Context; never
        // link another StrictMode policy owner into ActivityThread or post this call to H.
        let dispatcher = self.receiver_dispatcher.upgrade()
            .ok_or_else(|| illegal_state("ActivityThread dispatcher is unavailable"))?;
        let operations = dispatcher.application_context.strict_mode_vm_operations()?;
        if !unsafe { (operations.vm_cleartext_network_enabled)() } { return Ok(()); }
        let failure = unsafe {
            (operations.on_cleartext_network_detected)(first_packet.as_ptr(), first_packet.len())
        };
        if failure.is_null() { Ok(()) } else {
            Err(native_binder_death::failure::callback_failure_to_status(unsafe {
                native_handler_runtime::CallbackFailure::from_owned_handle(failure)
            }))
        }
    }

    fn r#scheduleTrimMemory(&self, level: i32) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let Some(choreographer)=crate::native_choreographer::Choreographer::get_main_thread_instance() else {
            return self.send(ActivityThreadEvent::TrimMemory(level));
        };
        let handler=self.handler.clone();
        let callback=crate::native_choreographer::RunnableCallback::new(move||{
            handler.execute_or_send(ActivityThreadEvent::TrimMemory(level),MessageOptions::default())
                .map_err(|error|match error {
                    native_handler_runtime::HandlerError::CallbackFailed(failure)=>failure,
                    error=>native_handler_runtime::CallbackFailure::new(error),
                })
        });
        choreographer.post_callback(4 /* CALLBACK_COMMIT */,&callback)
            .map_err(native_binder_death::failure::callback_failure_to_status)?;
        Ok(())
    }
}

fn bind_application_from_wire(
    data: &WireBindApplicationData,
    expected_process_generation: u64,
    provider_info_codec: &NativeContentProviderInfoWireCodec,
) -> Result<BindApplicationData, ActivityThreadStartupError> {
    if data.crashRuntimePresenceVersion != 1 {
        return Err(format!(
            "bindApplication lacks the mandatory ActivityThread crash-runtime attachment v1 (got {})",
            data.crashRuntimePresenceVersion
        ).into());
    }
    if data.instrumentationMode != 0 {
        return Err(format!(
            "bindApplication selected unsupported non-default Instrumentation mode {} without a generation-bound instrumentation image",
            data.instrumentationMode
        ).into());
    }
    if data.profilerMode != 0 {
        return Err(format!(
            "bindApplication selected active Profiler mode {} without its real control owner",
            data.profilerMode
        ).into());
    }
    let provider_batch =
        provider_bind_batch_from_aidl(data, expected_process_generation, provider_info_codec)
            .map_err(|error| match error {
                ProviderBindBatchWireError::MissingProviderBindBatch => {
                    ActivityThreadError::MissingProviderBindBatch.to_string()
                }
                error => format!("invalid bindApplication ContentProvider batch: {error}"),
            })?;
    let uid = u32::try_from(data.uid)
        .map_err(|_| format!("negative bindApplication UID {}", data.uid))?;
    let user_id = u32::try_from(data.userId)
        .map_err(|_| format!("negative bindApplication user ID {}", data.userId))?;
    let storage = application_storage_from_wire(&data.storageData)?;
    if storage.package_name != data.packageName || storage.uid != uid || storage.user_id != user_id
    {
        return Err(
            "bindApplication storage identity does not match its process/package carrier"
                .into(),
        );
    }
    validate_process_identity(
        &data.processName,
        &data.packageName,
        uid,
        user_id,
        data.targetSdkVersion,
    )?;
    let bound_package = bound_package_from_aidl(data)
        .map_err(|error| format!("invalid bindApplication bound Package facts: {error}"))?;
    let permission_controller_binders =
        permission_controller_bind::PermissionControllerBinders::from_wire(
            &data.permissionControllerBinders,
            expected_process_generation,
            &data.packageName,
            &data.processName,
            uid,
            user_id,
            bound_package.package_generation,
            bound_package.is_system_app,
            data.persistent,
            data.isolated,
            data.sdkSandbox,
            data.restrictedBackupMode,
        )?;
    let bound_native_image = NativeAppImageIdentity {
        native_libraries: Arc::new(bound_package.native_libraries),
        namespace_own_package: true,
        package_name: data.packageName.clone(),
        user_id,
        uid: storage.uid,
        package_generation: bound_package.package_generation,
        selected_isa: bound_package.selected_isa.clone(),
        canonical_image_path: PathBuf::from(&bound_package.native_image_path),
        image_id: bound_package.native_image_id,
    };
    let bound_loaded_package = loaded_package::LoadedPackageFacts {
        package_name: data.packageName.clone(),
        user_id,
        // `storageData.uid` is deliberately the Linux process UID.  For an isolated or SDK
        // sandbox process it differs from Package's carrier UID, and LoadedApk/Context must
        // retain the process identity selected by AMS rather than reconstructing a package UID.
        uid: storage.uid,
        shared_uid: bound_package.shared_uid,
        base_code_path: PathBuf::from(bound_package.base_code_path),
        split_code_paths: bound_package
            .split_code_paths
            .into_iter()
            .map(|(name, path)| (name, PathBuf::from(path)))
            .collect(),
        native_runtime_path: PathBuf::from(bound_package.native_runtime_path),
        package_generation: bound_package.package_generation,
        paths: ApplicationDataPaths::from_storage(&storage),
        storage: Some(storage.clone()),
    };
    if data.boundPackageResourcesPresenceVersion != 2
        || (!data.boundPackageHasBaseConfigurationSplits
            && !data.boundPackageBaseConfigurationSplitIndices.is_empty())
        || (!data.boundPackageOverlayPathsPresent && !data.boundPackageOverlayPaths.is_empty()) {
        return Err("bindApplication lacks valid Package Resources facts".into());
    }
    let bound_resource_assets = native_framework_resources::PackageResourcesAssetFacts::new(
        data.packageName.clone(), user_id, bound_package.package_generation,
        Some(PathBuf::from(&data.boundPackageBaseResourcePath)),
        data.boundPackageSplitResourcePaths.iter().map(PathBuf::from).collect(),
        data.boundPackageSharedLibraryResourcePaths.iter().map(PathBuf::from).collect(),
        data.boundPackageOverlayPaths.iter().map(PathBuf::from).collect(),
    ).map_err(|error| format!("invalid bindApplication Package Resources: {error}"))?;
    let bound_base_configuration_split_indices = if data.boundPackageHasBaseConfigurationSplits {
        Some(data.boundPackageBaseConfigurationSplitIndices.iter().map(|index|
            usize::try_from(*index).map_err(|_| "negative base configuration split index".to_owned()))
            .collect::<Result<Vec<_>, _>>()?)
    } else { None };
    let bound_application_info = context::EmbeddedResourceApplicationInfo {
        package_name: data.packageName.clone(), uid: data.boundPackageUid,
        target_sdk: data.targetSdkVersion, debuggable: bound_package.is_debuggable,
        create_timestamp: data.boundPackageApplicationInfoCreateTimestamp,
        package_generation: data.boundPackageGeneration,
        data_dir: storage.app_data_allowed.then(||
            storage.data_dir.to_string_lossy().into_owned()),
        credential_protected_data_dir: storage.app_data_allowed.then(||
            storage.credential_protected_data_dir.to_string_lossy().into_owned()),
        device_protected_data_dir: storage.app_data_allowed.then(||
            storage.device_protected_data_dir.to_string_lossy().into_owned()),
        default_to_device_protected_storage: storage.default_to_device_protected_storage,
        base_resource_path: data.boundPackageBaseResourcePath.clone(),
        source_directory: Some(data.boundPackageBaseCodePath.clone()),
        split_resource_paths: data.boundPackageSplitResourcePaths.clone(),
        shared_library_files: data.boundPackageSharedLibraryResourcePaths.clone(),
        overlay_paths: data.boundPackageOverlayPathsPresent.then(||
            data.boundPackageOverlayPaths.iter().cloned().map(Some).collect()),
        base_configuration_splits: data.boundPackageHasBaseConfigurationSplits.then(||
            data.boundPackageBaseConfigurationSplitIndices.clone()),
    };
    Ok(BindApplicationData {
        serialized_system_font_map: data.serializedSystemFontMap.as_ref()
            .map(font_map::BindFontMap::from_wire),
        content_capture_options: data.contentCaptureOptions.as_ref().map(|options| {
            if !options.whitelistedComponentsPresent && !options.whitelistedComponents.is_empty() {
                return Err("invalid bind ContentCaptureOptions whitelist".to_owned());
            }
            Ok(crate::native_content_capture_options::ContentCaptureOptionsValue {
                lite: options.lite, logging_level: options.loggingLevel,
                max_buffer_size: options.maxBufferSize,
                idle_flushing_frequency_ms: options.idleFlushingFrequencyMs,
                text_change_flushing_frequency_ms: options.textChangeFlushingFrequencyMs,
                log_history_size: options.logHistorySize,
                disable_flush_for_view_tree_appearing: options.disableFlushForViewTreeAppearing,
                whitelisted_components: options.whitelistedComponentsPresent.then(||
                    options.whitelistedComponents.iter().map(|component|
                        crate::native_intent::Utf16ComponentName::from_utf16(
                            component.packageName.clone(), component.className.clone())).collect()),
            })
        }).transpose()?,
        application_info_flags: data.applicationInfoFlags as u32,
        application_on_back_invoked_callback_enabled: data.applicationOnBackInvokedCallbackEnabled,
        application_is_profileable: data.applicationProfileable,
        configuration: configuration_transport::BindConfiguration {
            configuration: configuration_transport::
                configuration_from_aidl(&data.configuration)?,
            compatibility: configuration_transport::
                compatibility_from_aidl(&data.compatibilityInfo),
        },
        network_security: network_security_from_wire(&data.networkSecurity),
        application_classes: bound_package.application_classes,
        process_name: data.processName.clone(),
        package_name: data.packageName.clone(),
        uid,
        user_id,
        target_sdk_version: data.targetSdkVersion,
        is_system_app: bound_package.is_system_app,
        is_debuggable: bound_package.is_debuggable,
        disabled_compat_changes: data.disabledCompatChanges.clone(),
        persistent: data.persistent,
        isolated: data.isolated,
        sdk_sandbox: data.sdkSandbox,
        restricted_backup_mode: data.restrictedBackupMode,
        storage,
        content_providers: ContentProviderBindBatch {
            process_generation: provider_batch.process_generation,
            package_generation: provider_batch.package_generation,
            providers: provider_batch.providers,
        },
        permission_controller_binders,
        bound_loaded_package,
        bound_resource_assets,
        bound_base_configuration_split_indices,
        bound_application_info,
        bound_code: bound_native_image,
    })
}

fn network_security_from_wire(
    info: &native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeNetworkSecurityConfigInfo::NativeNetworkSecurityConfigInfo,
) -> crate::native_network_security_config::ApplicationInfo {
    crate::native_network_security_config::ApplicationInfo {
        flags: info.flags as u32, private_flags: info.privateFlags as u32,
        target_sdk: info.targetSdk, config_resource: info.configResource as u32,
        instant_app: info.instantApp, process_name: info.processName.clone(),
    }
}

fn application_storage_from_wire(
    data: &WireApplicationStorageData,
) -> Result<ApplicationStorageData, String> {
    let uid = u32::try_from(data.uid)
        .map_err(|_| format!("negative LoadedApk application UID {}", data.uid))?;
    let user_id = u32::try_from(data.userId)
        .map_err(|_| format!("negative LoadedApk application user ID {}", data.userId))?;
    let package_generation = u64::try_from(data.packageGeneration).map_err(|_| {
        format!(
            "negative LoadedApk package generation {}",
            data.packageGeneration
        )
    })?;
    let storage_generation = u64::try_from(data.storageGeneration).map_err(|_| {
        format!(
            "negative LoadedApk storage generation {}",
            data.storageGeneration
        )
    })?;
    let result = ApplicationStorageData {
        package_name: data.packageName.clone(),
        uid,
        user_id,
        package_generation,
        storage_generation,
        data_dir: PathBuf::from(&data.dataDir),
        credential_protected_data_dir: PathBuf::from(&data.credentialProtectedDataDir),
        device_protected_data_dir: PathBuf::from(&data.deviceProtectedDataDir),
        default_to_device_protected_storage: data.defaultToDeviceProtectedStorage,
        app_data_allowed: data.appDataAllowed,
        app_data_paths_verified: data.appDataPathsVerified,
        credential_encrypted_storage_unlocked: data.credentialEncryptedStorageUnlocked,
        credential_protected_data_prepared: data.credentialProtectedDataPrepared,
        device_protected_data_prepared: data.deviceProtectedDataPrepared,
    };
    result.validate()?;
    Ok(result)
}

fn service_info_from_wire(info: &WireServiceInfo) -> Result<ServiceInfo, String> {
    let defining_uid = u32::try_from(info.definingUid)
        .map_err(|_| format!("negative service defining UID {}", info.definingUid))?;
    if info.targetSdkVersion < 0 {
        return Err(format!(
            "negative service target SDK {}",
            info.targetSdkVersion
        ));
    }
    if info.foregroundServiceType < 0 {
        return Err(format!(
            "negative manifest foreground service type {}",
            info.foregroundServiceType
        ));
    }
    if info.component.packageName.is_empty()
        || info.component.className.is_empty()
        || info.packageName.is_empty()
        || info.processName.is_empty()
    {
        return Err("service component, package and process names must not be empty".to_owned());
    }
    if info.component.packageName != info.packageName {
        return Err(format!(
            "service component package {} does not match package {}",
            info.component.packageName, info.packageName
        ));
    }
    let application = &info.applicationInfo;
    let package_generation = u64::try_from(application.packageGeneration)
        .map_err(|_| "negative Service Package generation".to_owned())?;
    if application.splitNames.len() != application.splitCodePaths.len() {
        return Err("Service ApplicationInfo split arrays differ in length".to_owned());
    }
    let mut split_code_paths = BTreeMap::new();
    for (name, path) in application.splitNames.iter().zip(&application.splitCodePaths) {
        if split_code_paths.insert(name.clone(), PathBuf::from(path)).is_some() {
            return Err("Service ApplicationInfo contains duplicate split names".to_owned());
        }
    }
    let paths = ApplicationDataPaths {
        package_name: info.packageName.clone(),
        uid: defining_uid,
        user_id: defining_uid / ANDROID_USER_RANGE,
        package_generation,
        data_dir: Some(PathBuf::from(&application.dataDir)),
        credential_protected_data_dir: application.credentialProtectedDataDir.as_ref().map(PathBuf::from),
        device_protected_data_dir: application.deviceProtectedDataDir.as_ref().map(PathBuf::from),
        default_to_device_protected_storage: application.defaultToDeviceProtectedStorage,
    };
    let loaded_package = loaded_package::LoadedPackageFacts {
        package_name: info.packageName.clone(),
        uid: defining_uid,
        user_id: paths.user_id,
        package_generation,
        shared_uid: application.sharedUid,
        base_code_path: PathBuf::from(&application.baseCodePath),
        split_code_paths,
        native_runtime_path: PathBuf::from(&application.nativeRuntimePath),
        paths,
        storage: None,
    };
    loaded_package.validate().map_err(|error| error.to_string())?;
    let native_image = match (&application.nativeImagePath, &application.nativeImageId) {
        (Some(path), Some(id)) => Some(NativeAppImageIdentity {
            native_libraries: Arc::new(crate::native_application_thread_client::native_library_paths::NativeLibraryNamespaceInfo::from_wire(&application.nativeLibraries)?),
            namespace_own_package: false,
            package_name: info.packageName.clone(),
            uid: defining_uid,
            user_id: loaded_package.user_id,
            package_generation,
            selected_isa: application.selectedIsa.clone(),
            canonical_image_path: PathBuf::from(path),
            image_id: id.as_slice().try_into()
                .map_err(|_| "Service Native image identity must be 32 bytes".to_owned())?,
        }),
        (None, None) if info.packageName == "android"
            && info.processName == "system" && defining_uid == AID_SYSTEM
            && application.systemApp && info.serviceFlags & 0x0002 == 0 => None,
        _ => return Err("Service Native image identity is missing or inconsistent".to_owned()),
    };
    let resource_assets = native_framework_resources::PackageResourcesAssetFacts::new(
        info.packageName.clone(), loaded_package.user_id, package_generation,
        Some(PathBuf::from(&application.baseResourcePath)),
        application.splitResourcePaths.iter().map(PathBuf::from).collect(),
        application.sharedLibraryResourcePaths.iter().map(PathBuf::from).collect(),
        application.overlayPaths.iter().map(PathBuf::from).collect())
        .map_err(|error| error.to_string())?;
    let base_configuration_split_indices = if application.hasBaseConfigurationSplits {
        Some(application.baseConfigurationSplitIndices.iter().map(|index| {
            usize::try_from(*index).ok().filter(|index|
                *index > 0 && *index <= application.splitResourcePaths.len())
                .ok_or_else(|| "Service base configuration split index is invalid".to_owned())
        }).collect::<Result<Vec<_>, _>>()?)
    } else {
        if !application.baseConfigurationSplitIndices.is_empty() {
            return Err("Service supplied base configuration splits without isolated selection".to_owned());
        }
        None
    };
    Ok(ServiceInfo {
        network_security: network_security_from_wire(&application.networkSecurity),
        application_classes: ApplicationClassInfo::from_aidl(&application.applicationClasses)?,
        loaded_package,
        native_image,
        resource_assets,
        base_configuration_split_indices,
        is_system_app: application.systemApp,
        is_debuggable: application.debuggable,
        component: component_from_aidl(&info.component),
        package_name: info.packageName.clone(),
        defining_uid,
        process_name: info.processName.clone(),
        target_sdk_version: info.targetSdkVersion,
        service_flags: info.serviceFlags as u32,
        foreground_service_type: info.foregroundServiceType as u32,
        permission: info.permission.clone(),
        exported: info.exported,
        instant_app: info.instantApp,
        persistent: info.persistent,
    })
}

fn service_args_from_wire(args: &WireServiceStartArgs) -> Result<ServiceStartArgs, String> {
    if args.startId <= 0 {
        return Err(format!("invalid service start ID {}", args.startId));
    }
    Ok(ServiceStartArgs {
        task_removed: args.taskRemoved,
        start_id: args.startId,
        flags: args.flags as u32,
        intent: args.intent.as_ref().map(intent_from_aidl).transpose()?,
        owner_payload: args.ownerPayload.clone(),
    })
}

fn broadcast_result_from_wire(result: &WireBroadcastResult) -> BroadcastResult {
    BroadcastResult {
        code: result.resultCode,
        data: result.resultData.clone(),
        payload: result.resultPayload.clone(),
        abort: result.abort,
    }
}

fn broadcast_result_to_wire(result: &BroadcastResult) -> WireBroadcastResult {
    WireBroadcastResult {
        resultCode: result.code,
        resultData: result.data.clone(),
        resultPayload: result.payload.clone(),
        abort: result.abort,
    }
}

fn broadcast_delivery_from_wire(
    delivery: &WireBroadcastDelivery,
) -> Result<BroadcastDelivery, String> {
    let sending_uid = match delivery.sendingUid {
        -1 => None,
        value if value >= 0 => Some(value as u32),
        value => return Err(format!("invalid broadcast sending UID {value}")),
    };
    if delivery.sendingUserId < -1 {
        return Err(format!(
            "invalid broadcast sending user {}",
            delivery.sendingUserId
        ));
    }
    Ok(BroadcastDelivery {
        intent: intent_from_aidl(&delivery.intent)?,
        owner_payload: delivery.ownerPayload.clone(),
        received_state: None,
        result: broadcast_result_from_wire(&delivery.result),
        ordered: delivery.ordered,
        initial_sticky: delivery.sticky,
        assume_delivered: delivery.assumeDelivered,
        sending_user_id: delivery.sendingUserId,
        sending_uid,
        sending_package: delivery.sendingPackage.clone(),
    })
}

fn receiver_info_from_wire(info: &WireReceiverInfo) -> Result<ReceiverInfo, String> {
    let defining_uid = u32::try_from(info.definingUid)
        .map_err(|_| format!("negative receiver defining UID {}", info.definingUid))?;
    if info.targetSdkVersion < 0 {
        return Err(format!(
            "negative receiver target SDK {}",
            info.targetSdkVersion
        ));
    }
    if info.component.packageName.is_empty()
        || info.component.className.is_empty()
        || info.packageName.is_empty()
        || info.processName.is_empty()
    {
        return Err("receiver component, package and process names must not be empty".to_owned());
    }
    if info.component.packageName != info.packageName {
        return Err(format!(
            "receiver component package {} does not match package {}",
            info.component.packageName, info.packageName
        ));
    }
    Ok(ReceiverInfo {
        component: component_from_aidl(&info.component),
        package_name: info.packageName.clone(),
        defining_uid,
        process_name: info.processName.clone(),
        target_sdk_version: info.targetSdkVersion,
        permission: info.permission.clone(),
        exported: info.exported,
        visible_to_instant_app: info.visibleToInstantApp,
        instant_app: info.instantApp,
        priority: info.priority,
        persistent: info.persistent,
    })
}

struct ConnectionInfo {
    endpoint: SpIBinder,
    death_recipient: Option<DeathRecipient>,
}

#[derive(Default)]
struct ServiceConnectionState {
    forgotten: bool,
    active: BTreeMap<Arc<ComponentName>, ConnectionInfo>,
}

struct ServiceConnectionInner {
    dispatch: ServiceConnectionDispatch,
    callbacks: Arc<dyn NativeServiceConnectionCallbacks>,
    state: Mutex<ServiceConnectionState>,
    location: once_cell::sync::OnceCell<Option<native_thread_client::StackTrace>>,
}

enum ServiceConnectionDispatch {
    Handler(Handler),
    Executor(Arc<dyn Executor>),
}

// LoadedApk's posted RunConnection owns its ServiceDispatcher and enclosing callback owner.
// The canonical dispatcher/callback allocation is unchanged; this is one outward Runnable root.
// Handler Pending retains it through recycle, not merely until doConnected returns.
struct ServiceConnectionMessageDispatcher {
    connection: Arc<ServiceConnectionInner>,
    owner: Option<Arc<dyn std::any::Any + Send + Sync>>,
}

impl TypedEventDispatcher<ActivityThreadEvent> for ServiceConnectionMessageDispatcher {
    fn dispatch(&self, _: ActivityThreadEvent) { unreachable!("fallible RunConnection dispatch") }
    fn try_dispatch(&self, event: ActivityThreadEvent)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        match event {
            ActivityThreadEvent::Connection { component, endpoint, dead, .. } =>
                self.connection.do_connected(component, endpoint, dead),
            ActivityThreadEvent::ConnectionDied { component, endpoint, .. } =>
                self.connection.do_death(component, endpoint),
            _ => unreachable!("ServiceDispatcher Runnable event"),
        }
    }
}

impl ServiceConnectionInner {
    fn dispatch_root(self: &Arc<Self>)
        -> Result<Arc<ServiceConnectionMessageDispatcher>, native_handler_runtime::CallbackFailure> {
        let owner = self.callbacks.retain_owner_for_dispatch()?;
        Ok(Arc::new(ServiceConnectionMessageDispatcher { connection: self.clone(), owner }))
    }

    fn enqueue_connected(
        self: &Arc<Self>,
        component: Arc<ComponentName>,
        endpoint: Option<SpIBinder>,
        dead: bool,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        // Binder's promoted dispatcher stays alive while acquiring its enclosing original owner,
        // through post/execute and rejected submission. No state guard spans that owner callback.
        let source = self.dispatch_root()?;
        match &self.dispatch {
            ServiceConnectionDispatch::Handler(handler) => {
                // LoadedApk.connected, like death, ignores Handler.post's boolean result.
                // Executor rejection remains a different error path below.
                let _ = handler.typed(source).send(
                    ActivityThreadEvent::Connection {
                        connection: Arc::clone(self),
                        component,
                        endpoint,
                        dead,
                    },
                    MessageOptions { callback_token: Some(CallbackToken::new()),
                        ..MessageOptions::default() },
                );
                Ok(())
            },
            ServiceConnectionDispatch::Executor(executor) => {
                let runnable = source.clone();
                executor
                    .execute(Box::new(move || {
                        if let Err(error) = runnable.connection.do_connected(component, endpoint, dead) {
                            fatal("ServiceConnection executor callback", error.to_string());
                        }
                    }))
                    .map_err(|error| error.into_callback_failure())
            }
        }
    }

    fn enqueue_death(
        self: &Arc<Self>,
        component: Arc<ComponentName>,
        endpoint: SpIBinder,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        let source = self.dispatch_root()?;
        match &self.dispatch {
            ServiceConnectionDispatch::Handler(handler) => {
                // LoadedApk's Handler path ignores Handler.post's boolean result. Preserve that
                // behavior: a queue which is already exiting does not turn Binder death into an
                // Executor-style rejection, and the process teardown releases this state.
                let _ = handler.typed(source).send(
                    ActivityThreadEvent::ConnectionDied {
                        connection: Arc::clone(self),
                        component,
                        endpoint,
                    },
                    MessageOptions { callback_token: Some(CallbackToken::new()),
                        ..MessageOptions::default() },
                );
                Ok(())
            }
            ServiceConnectionDispatch::Executor(executor) => {
                let runnable = source.clone();
                executor
                    .execute(Box::new(move || {
                        if let Err(error) = runnable.connection.do_death(component, endpoint) {
                            fatal("ServiceConnection executor death callback", error.to_string());
                        }
                    }))
                    .map_err(|error| error.into_callback_failure())
            }
        }
    }

    fn do_connected(
        self: &Arc<Self>,
        component: Arc<ComponentName>,
        endpoint: Option<SpIBinder>,
        dead: bool,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        let had_old = {
            let mut state = lock_unpoisoned(&self.state);
            if state.forgotten {
                return Ok(());
            }
            if state
                .active
                .get(&component)
                .map(|current| Some(&current.endpoint) == endpoint.as_ref())
                .unwrap_or(false)
            {
                return Ok(());
            }

            let new_info = endpoint.as_ref().and_then(|endpoint| {
                let mut binder = endpoint.clone();
                let death_recipient = if binder.is_remote() {
                    let weak = Arc::downgrade(self);
                    let dead_component = component.clone();
                    let dead_endpoint = endpoint.clone();
                    let mut recipient = DeathRecipient::new(move || {
                        if let Some(connection) = weak.upgrade() {
                            if let Err(error) = connection
                                .enqueue_death(dead_component.clone(), dead_endpoint.clone())
                            {
                                // API-34 BinderProxy.sendDeathNotice catches the
                                // RejectedExecutionException escaping
                                // LoadedApk.ServiceDispatcher.death() and logs it as an uncaught
                                // death-notification exception. Do not run doDeath locally: the
                                // rejected Runnable was never accepted, so Java retains the same
                                // active ConnectionInfo and death ordering.
                                log::warn!(
                                    "Uncaught exception from ServiceConnection death notification: {error}"
                                );
                            }
                        }
                    });
                    if binder.link_to_death(&mut recipient).is_err() {
                        return None;
                    }
                    Some(recipient)
                } else {
                    None
                };
                Some(ConnectionInfo {
                    endpoint: binder,
                    death_recipient,
                })
            });

            let old = if let Some(new_info) = new_info {
                // ArrayMap.put retains its first equal key. BTreeMap.insert
                // likewise preserves that SAME canonical ComponentName; remove
                // then insert would prematurely replace the original key.
                state.active.insert(component.clone(), new_info)
            } else {
                let old = state.active.remove(&component);
                if endpoint.is_some() {
                    // Existing dead-before-link path still returns before
                    // old-endpoint unlink/callback; no new recovery is invented.
                    return Ok(());
                }
                old
            };
            let had_old = old.is_some();
            unlink_connection(old);
            had_old
        };
        // Callback order below matches LoadedApk.ServiceDispatcher.doConnected: disconnect the
        // replaced endpoint first, then binding-died/connected/null-binding for the new result.
        if had_old {
            self.callbacks.on_service_disconnected_original(&component)?;
        }
        if dead {
            self.callbacks.on_binding_died_original(&component)?;
        } else if let Some(endpoint) = endpoint.as_ref() {
            self.callbacks.on_service_connected_original(&component, endpoint)?;
        } else {
            self.callbacks.on_null_binding_original(&component)?;
        }
        Ok(())
    }

    fn do_death(&self, component: Arc<ComponentName>, endpoint: SpIBinder)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        {
            let mut state = lock_unpoisoned(&self.state);
            let matches = state
                .active
                .get(&component)
                .map(|active| active.endpoint == endpoint)
                .unwrap_or(false);
            if !matches {
                return Ok(());
            }
            let old = state.active.remove(&component);
            unlink_connection(old);
        }
        self.callbacks.on_service_disconnected_original(&component)
    }

    fn forget(&self) {
        let mut state = lock_unpoisoned(&self.state);
        for (_, info) in std::mem::take(&mut state.active) {
            unlink_connection(Some(info));
        }
        state.forgotten = true;
    }
}

fn unlink_connection(connection: Option<ConnectionInfo>) {
    let Some(mut connection) = connection else {
        return;
    };
    if let Some(mut recipient) = connection.death_recipient.take() {
        let _ = connection.endpoint.unlink_to_death(&mut recipient);
    }
}

struct NativeServiceConnectionBinder {
    connection: Weak<ServiceConnectionInner>,
}

/// Original LoadedApk.ServiceDispatcher.InnerConnection's inherited Object diagnostic.
/// Only the same checked local Bn producer or an actual remote BinderProxy is projected.
pub fn service_connection_binder_to_string_utf16(value: &SpIBinder)
    -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
    if let Some(text) = native_binder_death::binder_proxy_object_to_string_utf16(value) {
        return Ok(text);
    }
    let _local = binder::binder_impl::Binder::<BnNativeServiceConnection>::try_from(value.clone())
        .map_err(|_| native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, "unpaired local IServiceConnection subclass diagnostic")))?;
    // The sole local Bn constructor below wraps NativeServiceConnectionBinder,
    // corresponding to the original final InnerConnection, with no Object overrides.
    Ok(unsafe { native_binder_death::local_binder_default_object_to_string_utf16(
        value, "android.app.LoadedApk$ServiceDispatcher$InnerConnection") })
}

impl Interface for NativeServiceConnectionBinder {}

impl INativeServiceConnection for NativeServiceConnectionBinder {
    fn r#connected(
        &self,
        component: &WireComponentName,
        endpoint: Option<&SpIBinder>,
        dead: bool,
    ) -> binder::Result<()> {
        let _transaction = BinderTransactionContext::capture();
        let Some(connection) = self.connection.upgrade() else {
            return Ok(());
        };
        connection
            .enqueue_connected(Arc::new(component_from_aidl(component)), endpoint.cloned(), dead)
            .map_err(native_binder_death::failure::callback_failure_to_status)
    }
}

fn new_service_connection_dispatcher(
    dispatch: ServiceConnectionDispatch,
    callbacks: Arc<dyn NativeServiceConnectionCallbacks>,
) -> (
    Arc<ServiceConnectionInner>,
    Strong<dyn INativeServiceConnection>,
) {
    let inner = Arc::new(ServiceConnectionInner {
        dispatch,
        callbacks,
        state: Mutex::new(ServiceConnectionState::default()),
        location: once_cell::sync::OnceCell::new(),
    });
    let binder = BnNativeServiceConnection::new_binder(
        NativeServiceConnectionBinder {
            connection: Arc::downgrade(&inner),
        },
        BinderFeatures::default(),
    );
    // Binder precedes the sole saved registration capture. The initial Java
    // constructor capture was immediately discarded; no exception is exposed here.
    inner.location.set(native_thread_client::StackTrace::capture())
        .unwrap_or_else(|_| unreachable!("same ServiceDispatcher assigns its location once"));
    (inner, binder)
}

/// LoadedApk-style ServiceConnection dispatcher for a Context binding that supplied an Executor.
///
/// The dispatcher owns the current endpoint and its death recipient, runs every callback on the
/// exact executor supplied to `bindService`, and preserves the API-34 replacement ordering:
/// temporary disconnect first, then binding-died/connected/null-binding. The binding owner must
/// call [`forget`](Self::forget) before entering ActivityManager's unbind path.
pub struct NativeExecutorServiceConnectionDispatcher {
    inner: Arc<ServiceConnectionInner>,
    binder: Strong<dyn INativeServiceConnection>,
}

impl NativeExecutorServiceConnectionDispatcher {
    pub fn new(
        executor: Arc<dyn Executor>,
        callbacks: Arc<dyn NativeServiceConnectionCallbacks>,
    ) -> Self {
        let (inner, binder) = new_service_connection_dispatcher(
            ServiceConnectionDispatch::Executor(executor),
            callbacks,
        );
        Self { inner, binder }
    }

    pub fn as_binder(&self) -> SpIBinder {
        self.binder.as_binder()
    }

    pub fn forget(&self) {
        self.inner.forget();
    }
}

impl Drop for NativeExecutorServiceConnectionDispatcher {
    fn drop(&mut self) {
        self.inner.forget();
    }
}

struct ContextServiceDispatcher {
    inner: Arc<ServiceConnectionInner>,
    binder: Strong<dyn INativeServiceConnection>,
}

impl context::LoadedApkServiceDispatcher for ContextServiceDispatcher {
    fn as_binder(&self) -> SpIBinder { self.binder.as_binder() }
    fn forget(&self) { self.inner.forget(); }
    fn report_registration_leak(&self, who: &[u16], what: &str, strict_mode: bool)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let mut message: Vec<u16> = what.to_utf16_vec();
        message.push(' ' as u16); message.extend_from_slice(who);
        message.extend(" has leaked ServiceConnection ".encode_utf16());
        message.extend(self.inner.callbacks.to_string_units()?);
        message.extend(" that was originally bound here".encode_utf16());
        let location = self.inner.location.get()
            .expect("original ServiceDispatcher constructor assigned its location");
        let leak = framework_registration_leaked("android.app.ServiceConnectionLeaked",
            Some(&message), location)?;
        let readout = native_throwable_sdk::borrowed_readout(&leak)
            .expect("same fresh ServiceConnectionLeaked producer has its original readout");
        let tag = ACTIVITY_THREAD_LOG_TAG; let mut written = -1;
        let failure = unsafe { crate::native_log_output::native_slog_sdk_error_cause(
            tag.as_ptr(), tag.len(), message.as_ptr(), message.len(), readout, &mut written) };
        if !failure.is_null() { return Err(unsafe {
            native_handler_runtime::CallbackFailure::from_owned_handle(failure) }); }
        if strict_mode {
            let stack = unsafe { crate::native_strictmode_runtime::NativeStrictMode::registration_stack_from_readout(readout) }
                .map_err(crate::native_strictmode_runtime::NativeStrictModeVmError::into_callback_failure)?;
            crate::native_strictmode_runtime::NativeStrictMode::note_registration_leaked(
                crate::native_strictmode_runtime::NativeStrictModeRegistrationKind::ServiceConnection, stack)
                .map_err(crate::native_strictmode_runtime::NativeStrictModeVmError::into_callback_failure)?;
        }
        Ok(())
    }
}

/// Facade for a receiver object registered in its original Context/LoadedApk.
pub struct NativeRegisteredReceiver {
    token: SpIBinder,
    context: NativeApplicationContext,
    receiver: NativeBroadcastReceiverObject,
    dispatcher: Weak<ActivityThreadDispatcher>,
    manager: Strong<dyn INativeActivityManager>,
    // Protect original action-receiver callback release outside its foreign code as well.
    // SDK registerReceiver returns an Intent, never this facade to an Activity member.
    _outer: Option<native_application_abi::SharedReference>,
}

/// Resident ContextImpl registerReceiver dispatch selection. The Context retains its original
/// weak mMainThread projection; this call roots that same dispatcher until construction ends.
pub fn platform_receiver_in_context(context: &NativeApplicationContext,
    receiver: &NativeBroadcastReceiverObject, handler: Option<&Handler>)
    -> Result<NativeRegisteredReceiver, native_handler_runtime::CallbackFailure> {
    context_receiver_integration::platform_receiver(context, receiver, handler)
}
/// ContextImpl.unregisterReceiver with its actual resident callback identity.
pub fn platform_unregister_receiver(context: &NativeApplicationContext,
    receiver: &NativeBroadcastReceiverObject) -> Result<(), native_handler_runtime::CallbackFailure> {
    context_receiver_integration::platform_unregister(context, receiver)
}

impl NativeRegisteredReceiver {
    /// Projects a published resident-inner receiver to its original member.
    /// Body/identity/Context/Handler are unchanged; only the temporary enclosing
    /// and outward Context roots retire. The actual Record/Args stay outward.
    /// # Safety
    /// Its dispatcher Record is already published, and the same enclosing
    /// resident owner retains this member. Only this proven Native family is
    /// projected; ordinary Native/SDK receivers retain their existing behavior.
    pub unsafe fn into_inward(mut self)->Self{
        if self.receiver.resident_enclosing.is_some(){
            let enclosing=self.receiver.resident_outward.take();
            let outer=self._outer.take();
            drop(enclosing);drop(outer);
        }
        self
    }
    pub fn as_binder(&self) -> SpIBinder {
        self.token.clone()
    }

    /// Adds a Context filter to this exact LoadedApk receiver dispatcher and fixed scheduler.
    /// Registration may originate on any thread. In particular, PackageMonitor registers all
    /// three filters on the same Binder; an unsuccessful additional registration does not remove
    /// filters that AMS already accepted, or forget the existing local dispatcher.
    pub fn register_filter(
        &self,
        registration: ReceiverRegistrationSpec,
    ) -> Result<Option<StickyBroadcast>, ContextReceiverError> {
        let dispatcher = self.dispatcher.upgrade()
            .ok_or_else(|| "receiver ActivityThread was released".to_owned())?;
        let token = self.context.lookup_receiver_dispatcher(&self.receiver.identity)
            .ok_or_else(|| ContextReceiverError::Native("receiver dispatcher was already forgotten".to_owned()))?;
        let caller = context::ActivityThreadContext::application_thread(&*dispatcher)
            .map_err(ContextReceiverError::Original)?;
        register_receiver_with_feature(&self.manager, caller, Some(token), registration)
    }

    /// Removes a process-local result receiver without unregistering it from ActivityManager.
    pub fn forget(&self) -> bool {
        self.context.forget_receiver_dispatcher(&self.receiver.identity).is_some()
    }

    /// Mirrors Context.unregisterReceiver: forget locally first, then unregister from AMS.
    pub fn unregister(&self) -> Result<(), String> {
        self.unregister_typed().map_err(|error| error.to_string())
    }

    /// Preserves Context's original Binder exception after the dispatcher has been forgotten.
    pub fn unregister_typed(&self) -> Result<(), ContextReceiverError> {
        let token = self.context.forget_receiver_dispatcher_or_error(&self.receiver.identity,
            || unregistered_receiver_failure(&self.receiver))
            .map_err(ContextReceiverError::Original)?;
        self.manager
            .r#unregisterReceiver(&token)
            .map_err(ContextReceiverError::from)
    }
}


/// ActivityThread callback endpoint for the already-running system_server process.
///
/// Unlike a launched application this endpoint shares SystemServer's main Looper, does not call
/// `attachApplication`, and is installed into ProcessList only after Package has restored the
/// framework `android` application identity.
pub struct NativeSystemActivityThread {
    _receiver_graph_owner: ActivityThreadReceiverGraphOwner,
    dispatcher: Arc<ActivityThreadDispatcher>,
    main_handler: Handler,
    // Same H sender; never derive a second dispatcher binding on the same Handler identity.
    main_sender: TypedHandler<ActivityThreadEvent>,
    process_state: Arc<activity_process_state::ActivityProcessState>,
    application_thread: Strong<dyn INativeApplicationThread>,
    resolver_authorities: NativeContentProviderResolverAuthorities,
}

/// Exact endpoint-scoped callback retained beside AMS's published system-provider record.
///
/// AMS/Integration must invoke [`Self::detach_before_provider_death_or_record_removal`] before
/// unloading the provider or deleting the record.
/// The callback must run outside AMS's global lock because a provider detach may release blocking
/// owner resources. Dropping an unconsumed receipt is logged as a lifecycle violation; it does
/// not perform potentially blocking owner work from an arbitrary lock context.
#[must_use = "retain beside the AMS provider record and detach before record removal"]
pub struct NativeSystemProviderDetachReceipt {
    dispatcher: Weak<ActivityThreadDispatcher>,
    endpoint_id: u64,
    provider: Strong<dyn INativeContentProvider>,
    consumed: bool,
}

impl NativeSystemProviderDetachReceipt {
    pub fn endpoint_id(&self) -> u64 {
        self.endpoint_id
    }

    /// Original published Binder, not the ActivityThread-local numeric endpoint identity.
    pub fn provider_binder(&self) -> Strong<dyn INativeContentProvider> {
        self.provider.clone()
    }

    pub fn detach_before_provider_death_or_record_removal(&mut self) -> Result<(), String> {
        if self.consumed {
            return Err("system ContentProvider detach receipt was already consumed".to_owned());
        }
        self.consumed = true;
        self.dispatcher
            .upgrade()
            .ok_or_else(|| "system ActivityThread was released before provider detach".to_owned())?
            .detach_system_provider_endpoint(self.endpoint_id)
    }
}

impl Drop for NativeSystemProviderDetachReceipt {
    fn drop(&mut self) {
        if !self.consumed {
            log::error!(
                "system ContentProvider endpoint {} lost its pre-removal detach receipt",
                self.endpoint_id
            );
        }
    }
}

impl NativeSystemActivityThread {
    /// Independent lease held by SystemServer's original main invocation, not
    /// by its Arc-held ActivityThread/Service/receiver graph. Retires only on
    /// that process-owner invocation's exit or explicit Looper terminal tail.
    pub fn receiver_graph_owner_exit_lease(&self) -> ActivityThreadReceiverGraphOwner {
        ActivityThreadReceiverGraphOwner { dispatcher: self.dispatcher.clone(),
            retired: self._receiver_graph_owner.retired.clone() }
    }
    /// Local ClientLifecycleManager.scheduleTransaction of one ConfigurationChangeItem.
    /// preExecute updates ConfigurationController.mPendingConfiguration synchronously on the
    /// sender's thread before the same ApplicationThread H receives EXECUTE_TRANSACTION.
    pub fn schedule_local_configuration_change_from_fields(&self,
        configuration:Arc<dyn crate::native_configuration::ConfigurationFieldAccess+Send+Sync>,device_id:i32)
        ->Result<(),native_handler_runtime::CallbackFailure>{
        let item=Arc::new(configuration_controller::ConfigurationChangeItem::obtain(configuration,device_id));
        item.pre_execute(&self.dispatcher)?;
        let result=send_configuration_item_on(&self.main_sender,item);
        match result {
            // Original sendMessage(false) is ignored; pending still roots the same object.
            Ok(())|Err(native_handler_runtime::HandlerError::QueueClosed)=>Ok(()),
            Err(native_handler_runtime::HandlerError::CallbackFailed(original))=>Err(original),
            Err(error)=>Err(native_handler_runtime::CallbackFailure::new(error)),
        }
    }

    /// Original remote ConfigurationChangeItem serialization, in this allocating Frame owner.
    /// No private field-source/vtable is placed in the APP's Binder payload.
    pub fn schedule_remote_configuration_change_from_fields(&self,thread:&SpIBinder,
        configuration:&dyn crate::native_configuration::ConfigurationFieldAccess,device_id:i32)
        ->Result<(),native_handler_runtime::CallbackFailure>{
        let mut prefix=None;
        configuration.with_configuration_fields(&mut|fields|prefix=Some((fields.font_scale,fields.mcc,fields.mnc)))?;
        let prefix=prefix.ok_or_else(||native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,"Configuration parcel source omitted its field visit")))?;
        // Configuration.writeToParcel: font/mcc/mnc precede fixUpLocaleList.
        crate::native_configuration::fix_up_locale_list_from_fields(configuration)?;
        let mut values=None;
        configuration.with_configuration_fields(&mut|fields|values=Some(fields.clone()))?;
        let mut values=values.ok_or_else(||native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other,"Configuration parcel source omitted its field visit")))?;
        (values.font_scale,values.mcc,values.mnc)=prefix;
        let wire=configuration_transport::configuration_to_aidl(&values).map_err(|error|
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,error)))?;
        crate::native_application_thread_client::schedule_configuration_change_wire(thread,&wire,device_id)
    }

    /// `ActivityThread.applyConfigurationToResources`: keep the same ResourcesManager object
    /// monitor across its private mLock, system Resources, package-manager cache invalidation,
    /// and live ResourcesImpl traversal. This call is synchronous on the invoking thread.
    pub fn apply_configuration_to_resources(
        &self, configuration: &crate::native_configuration::Configuration,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        self.dispatcher.apply_configuration_to_resources(configuration)
    }

    /// Same synchronous ATMS mTempConfig source, with its actual Locale fix-up effects.
    pub fn apply_configuration_to_resources_from_fields(&self,configuration:&dyn crate::native_configuration::ConfigurationFieldAccess)
        ->Result<(),native_handler_runtime::CallbackFailure>{
        self.dispatcher.apply_configuration_to_resources_from_fields(configuration)
    }

    /// ActivityThread.currentPackageName reads mBoundApplication.appInfo.packageName, not the
    /// system Context's package. systemMain/installSystemApplicationInfo never perform a
    /// bindApplication, so their same ActivityThread returns null here.
    pub fn current_package_name(&self) -> Option<String> {
        self.dispatcher.current_package_name()
    }

    /// ContextImpl.createPackageContext(flags=0), for the system Context's default resource
    /// configuration. Null is the original missing-ApplicationInfo/NameNotFound branch; query,
    /// owner and resource failures are not silently converted into an absent package.
    /// The shared PackageManager cache is queried before the ResourcesManager object monitor.
    pub fn create_package_context_resource_only(&self, parent: &NativeApplicationContext,
        package: &str, user_id: i32) -> Result<Option<NativeApplicationContext>, native_handler_runtime::CallbackFailure> {
        context::ResourceApplicationContextAuthority::create_for_package(
            &*self.dispatcher.loaded_packages, parent, package, user_id)
    }
    /// Finishes the selected system provider's original LoadedApk resources before creating
    /// its Native component. The registry lock is released before resource I/O/Binder.
    pub fn bind_system_provider_resources(&self, uid: u32,
        facts: &native_framework_resources::PackageResourcesAssetFacts,
        base_configuration_splits: Option<&[usize]>) -> Result<(), ActivityThreadStartupError> {
        self.ensure_system_main_thread("LoadedApk.getResources")?;
        let loaded = self.dispatcher.loaded_packages.registered_system_component(
            facts.package_name(), facts.user_id(), uid, facts.package_generation())
            .map_err(|e| e.to_string())?;
        loaded.bind_resources(facts, base_configuration_splits)
    }

    /// Context.bindService with the caller's actual derived Context and Executor. Registration
    /// belongs exclusively to that Context's shared LoadedApk, including failed bind attempts.
    pub fn bind_service_with_executor(&self, context: &NativeApplicationContext,
        executor: Arc<dyn Executor>, connection: &NativeServiceConnection,
        request: BindServiceRequest) -> Result<bool, ContextBindError> {
        self.dispatcher.bind_service_in_context(context,
            context::ServiceDispatcherTarget::Executor(executor.clone()),
            ServiceConnectionDispatch::Executor(executor), connection, request)
    }

    /// Context.bindServiceAsUser on this process's original main H, preserving exception kind.
    pub fn bind_service_from_context(&self, context: &NativeApplicationContext,
        connection: &NativeServiceConnection, request: BindServiceRequest) -> Result<bool, ContextBindError> {
        let handler = self.main_sender.clone();
        self.dispatcher.bind_service_in_context(context,
            context::ServiceDispatcherTarget::Handler(handler.handler().clone()),
            ServiceConnectionDispatch::Handler(handler.handler().clone()), connection, request)
    }

    /// Context.bindServiceAsUser's supplied-Handler overload, using the same LoadedApk
    /// dispatcher admission and original Handler.post path, never an Executor adapter.
    pub fn bind_service_from_context_with_handler(&self, context: &NativeApplicationContext,
        handler: &Handler, connection: &NativeServiceConnection, request: BindServiceRequest)
        -> Result<bool, ContextBindError> {
        self.dispatcher.bind_service_in_context(context,
            context::ServiceDispatcherTarget::Handler(handler.clone()),
            ServiceConnectionDispatch::Handler(handler.clone()), connection, request)
    }

    /// Uses the identical derived Context and forgets its dispatcher before entering AMS.
    pub fn unbind_service_from_context(&self, context: &NativeApplicationContext,
        connection: &NativeServiceConnection) -> Result<(), ContextUnbindError> {
        self.dispatcher.unbind_service_in_context(context, connection)
    }

    /// Same callback object and LoadedApk dispatch implementation as application Contexts.
    pub fn service_connection(&self, callbacks: Arc<dyn NativeServiceConnectionCallbacks>)
        -> NativeServiceConnection { NativeServiceConnection::new(callbacks) }

    /// System Context binding uses this ActivityThread's original H Handler and Context cache.
    pub fn bind_service(&self, connection: &NativeServiceConnection, request: BindServiceRequest)
        -> Result<bool, String> {
        let handler = self.main_sender.clone();
        self.dispatcher.context_bind_service(&handler, connection, request)
    }

    /// Explicit Context unbind; the callback object's destructor does not perform Binder work.
    pub fn unbind_service(&self, connection: &NativeServiceConnection) -> Result<(), String> {
        self.dispatcher.context_unbind_service(connection)
    }

    /// Shares the same LoadedApk lookup-only update path as application Contexts.
    pub fn update_service_group(&self, connection: &NativeServiceConnection,
        group: i32, importance: i32) -> Result<(), String> {
        self.dispatcher.context_update_service_group(connection, group, importance)
    }

    /// System Context uses the same Context broadcast implementation as application contexts.
    pub fn send_broadcast(&self, request: SendBroadcastRequest) -> Result<i32, BroadcastSendError> {
        self.dispatcher.send_broadcast(request)
    }

    /// ContextImpl.sendStickyBroadcastAsUser for Policy's HDMI_PLUGGED broadcast, through this
    /// ActivityThread's existing AMS Binder. The caller supplies the original Intent flags and
    /// `state` extra; the Context supplies its same resolver and package identity.
    pub fn send_sticky_broadcast_in_context(&self, context: &NativeApplicationContext,
        intent: Intent, user_id: i32) -> Result<i32, BroadcastSendError> {
        // Java evaluates getContentResolver before resolveTypeIfNeeded even for an action-only
        // Intent. This reached HDMI form has neither MIME nor data, so resolvedType is null.
        context.content_resolver().map_err(BroadcastSendError::InvalidArgument)?;
        if intent.action.as_deref() != Some("android.intent.action.HDMI_PLUGGED")
            || intent.extra_hdmi_plugged_state.is_none()
            || intent.data_uri.is_some() || intent.mime_type.is_some()
            || intent.component.is_some() || user_id != -1 {
            return Err(BroadcastSendError::InvalidArgument(
                "sendStickyBroadcastAsUser reached a non-HDMI/unsupported Intent form".to_owned()));
        }
        self.dispatcher.send_broadcast(SendBroadcastRequest {
            calling_package: context.package_name(), calling_feature_id: None, intent,
            owner_payload: Vec::new(), resolved_type: None,
            required_permissions: Vec::new(), excluded_permissions: Vec::new(),
            excluded_packages: Vec::new(), app_op: None, options: SendBroadcastOptions::default(),
            result_to: None,
            initial_result: BroadcastResult { code: -1, ..BroadcastResult::default() },
            ordered: false, sticky: true, user_id, broadcast_allow_list: None,
            timeout_exempt: false, share_identity: false,
        })
    }

    /// Context.getMainThreadHandler returns this ActivityThread's existing H Handler identity.
    pub fn main_thread_handler(&self) -> Handler {
        self.resolver_authorities.bridge.handler.clone()
    }

    /// Same nullable Bundle, under ActivityThread's original mCoreSettingsLock.
    pub fn get_int_core_setting(&self, key: &str, default: i32)
        -> Result<i32, native_handler_runtime::CallbackFailure> {
        self.dispatcher.core_settings.get_int(key, default)
    }
    /// Original AppGlobals float reader on that same process-current state.
    pub fn get_float_core_setting(&self, key: &str, default: f32)
        -> Result<f32, native_handler_runtime::CallbackFailure> {
        self.dispatcher.core_settings.get_float(key, default)
    }

    /// Context.getMainExecutor uses this ActivityThread's existing H Handler identity.
    pub fn main_executor(&self) -> HandlerExecutor {
        (**lock_unpoisoned(&self.dispatcher.main_executor).as_ref().expect("same original AT mExecutor initialized with H")).clone()
    }

    fn ensure_system_main_thread(&self, operation: &str) -> Result<(), String> {
        if self
            .resolver_authorities
            .bridge
            .handler
            .is_current_thread()
        {
            Ok(())
        } else {
            Err(format!(
                "{operation} must run on the system_server main Looper thread"
            ))
        }
    }

    /// Creates ActivityThread's distinct Handler identity on SystemServer's unquittable main
    /// Looper. The caller retains publication and system-process installation ownership.
    pub fn prepare_on_system_server_main(
        system_server_main_handler: &Handler,
        application_context: NativeApplicationContext,
    ) -> Result<Self, ActivityThreadError> {
        if !BinderProcess::thread_pool_started() {
            return Err(ActivityThreadError::BinderPoolNotStarted);
        }
        let process_state = Arc::new(activity_process_state::ActivityProcessState::new());
        let loaded_packages = Arc::new(loaded_package::LoadedPackageRegistry::new());
        let content_providers = ContentProviderRuntimeConnection::default();
        let backup_agents = BackupAgentRuntimeConnection::unattached(0, loaded_packages.clone());
        // ActivityThread.attach(true): default Instrumentation, null mProfiler, no bindApplication.
        let crash_runtime = Arc::new(NativeActivityThreadCrashRuntime::for_system_process());
        let dispatcher = Arc::new(ActivityThreadDispatcher {
            main_handler: Mutex::new(None),
            main_executor:Mutex::new(None),
            system_thread: true,
            process_state: process_state.clone(),
            network_policy: Arc::new(network_policy::NetworkPolicyState::new()),
            num_launching_activities: AtomicI32::new(0),
            activities_to_be_destroyed: Mutex::new((BinderArrayMap::default(), None)),
            activities_to_be_destroyed_monitor: native_monitor_client::Monitor::new(),
            on_pause_listeners: activity_paused_listener::OnPauseListeners::new(),
            splash_screen_global: Mutex::new(None),
            instrumentation: Mutex::new(None),
            main_thread_reference: Mutex::new(None),
            configuration_controller: Mutex::new(configuration_controller::State::default()),
            pending_activity_configurations: Mutex::new(BinderArrayMap::default()),
            relaunching_activities: Mutex::new(BinderArrayMap::default()),
            system_contexts: Default::default(),
            system_context: Mutex::new(Some(application_context.clone())),
            core_settings: crate::native_activity_thread_package_manager::CoreSettingsState::default(),
            provider_request_keys: Mutex::new(BTreeMap::new()),
            manager: ActivityManagerConnection::default(),
            application_context,
            content_resolver_authorities: Mutex::new(None),
            loaded_packages,
            system_sync_job_constructor: Arc::new(Mutex::new(None)),
            content_providers: content_providers.clone(),
            backup_agents: backup_agents.clone(),
            runtime_initializer: None,
            native_image_crash_sink: Mutex::new(None),
            crash_runtime: Some(crash_runtime.clone()),
            startup_policy: None,
            application_thread_binder: Mutex::new(None),
            expected_identity: None,
            state: Mutex::new(ActivityThreadState::default()),
            start_seq: 0,
        });
        // Local owner lease also retires on any subsequent attach-constructor
        // failure. Successful construction transfers it to the external owner.
        let receiver_graph_owner = ActivityThreadReceiverGraphOwner::new(&dispatcher);
        let main_dispatcher = activity_main_dispatcher::MainActivityThreadDispatcher::new(
            dispatcher.clone());
        let main_thread: std::rc::Rc<dyn crate::native_activity::ActivityMainThread> = main_dispatcher.clone();
        *lock_unpoisoned(&dispatcher.main_thread_reference) = Some(unsafe {
            crate::native_handler_runtime_owner::MainQueueLocalLease::from_main_rc(main_thread)
        });
        let event_dispatcher: std::rc::Rc<dyn native_handler_runtime::LocalTypedEventDispatcher<ActivityThreadEvent>> =
            main_dispatcher;
        let handler = system_server_main_handler
            .create_handler(false, false)
            .typed_local(event_dispatcher).map_err(ActivityThreadError::MainLooper)?;
        *lock_unpoisoned(&dispatcher.main_executor)=Some(Arc::new(HandlerExecutor::with_original_class_name(handler.handler(),"android.app.ActivityThread$H")));
        dispatcher.application_context.attach_main_thread_handler(handler.handler());
        let typed:Arc<dyn context::ActivityThreadContext>=dispatcher.clone();
        dispatcher.application_context.attach_activity_thread_context(Arc::downgrade(&typed));
        let owner: Arc<dyn std::any::Any + Send + Sync> = dispatcher.clone();
        dispatcher.application_context.attach_activity_thread_owner(&owner);
        *lock_unpoisoned(&dispatcher.main_handler) = Some(handler.clone());
        let resource_authority: Arc<dyn context::ResourceApplicationContextAuthority> =
            dispatcher.loaded_packages.clone();
        dispatcher.application_context.attach_resource_context_authority(&resource_authority);
        dispatcher.application_context.attach_ordered_broadcast_sender(
            context_broadcast_integration::sender(&dispatcher.manager));
        dispatcher.application_context.attach_registered_receiver_registrar(
            context_receiver_integration::registrar(&dispatcher));
        *lock_unpoisoned(&dispatcher.native_image_crash_sink) =
            Some(Arc::new(NativeActivityThreadImageCrashSink {
                main_handler: handler.handler().clone(),
                crash_input: NativeActivityThreadManagedCrashInput::for_process(),
                crash_runtime,
            }));
        // Deliberately do NOT set RuntimeInit.mApplicationObject in system_server.
        backup_agents
            .attach_main_handler(handler.clone())
            .map_err(ActivityThreadError::BackupAgent)?;
        let application_thread = BnNativeApplicationThread::new_binder(
            NativeApplicationThreadBinder {
                handler: handler.clone(),
                receiver_dispatcher: Arc::downgrade(&dispatcher),
                process_state: Arc::clone(&process_state),
                network_policy: dispatcher.network_policy.clone(),
                start_seq: 0,
                provider_info_codec: NativeContentProviderInfoWireCodec::new(),
            },
            BinderFeatures::default(),
        );
        *lock_unpoisoned(&dispatcher.application_thread_binder) =
            Some(application_thread.as_binder());
        let main_handler = handler.handler().clone();
        let bridge = Arc::new(ActivityThreadContentProviderResolverBridge {
            dispatcher: Arc::downgrade(&dispatcher),
            handler: main_handler.clone(),
            content_providers: Arc::downgrade(&content_providers.dependencies),
        });
        // Original attach(true) assigns sCurrentActivityThread before system Application work.
        dispatcher.publish_current();
        dispatcher.initialize_default_instrumentation();
        let resolver_authorities = NativeContentProviderResolverAuthorities { bridge };
        *lock_unpoisoned(&dispatcher.content_resolver_authorities) = Some(resolver_authorities.clone());
        extern "C" { fn getuid() -> u32; }
        // ActivityThread.attach(true) constructs the framework default Application and invokes
        // onCreate before systemMain returns. This is independent of the later PackageManager
        // ApplicationInfo update and therefore cannot require an application image.
        // LoadedApk(ActivityThread)/ContextImpl retain the system Resources before Application
        // publication, including the original ResourcesManager display/configuration update.
        // Any real query/update failure prevents Application publication; it is not a null display.
        {
            let _context_monitor = dispatcher.system_contexts.lock();
            // LoadedApk(ActivityThread) creates ApplicationInfo(target=0, flags=0)
            // before ContextImpl's resolver constructor reads this same input.
            dispatcher.application_context.set_application_info_with_back_callback(
                0, false, false, 0, None);
            // Original ContextImpl field initialization completes Registry registration after
            // LoadedApk argument construction, before its resolver/Resources and publication.
            // Preserve an actual registration failure, not a VM class-initialization wrapper.
            dispatcher.application_context.initialize_context_service_cache()
                .map_err(|failure| ActivityThreadError::Startup(failure.into()))?;
            construct_application_content_resolver(&dispatcher.application_context,
                &resolver_authorities, &main_handler, unsafe { getuid() }, "android".to_owned())
                .map_err(ActivityThreadError::Startup)?;
            dispatcher.application_context.bind_system_resources()
                .map_err(|failure| ActivityThreadError::Startup(failure.into()))?;
        }
        // installSystemApplicationInfo later replaces the LoadedApk input, not the
        // constructor-captured target SDK in this existing Context's resolver.
        application_publication::make_initial(dispatcher.application_context.clone(), "android",
            || {
                let app_context = dispatcher.application_context.create_application_context()
                    .map_err(|failure| ActivityThreadStartupError::from(failure).at_exception_catch(
                        "Unable to instantiate application android.app.Application package android: ".to_owned()))?;
                crate::native_network_security_config::ApplicationInfo::default()
                    .handle_new_application()?;
                let application: Arc<dyn NativeApplication> = Arc::new(
                    FrameworkSystemApplication::new(&app_context, &main_handler,
                        dispatcher.system_sync_job_constructor.clone())?);
                Ok((application, app_context))
            }, |_| Ok(())).map_err(ActivityThreadError::Startup)?;
        dispatcher
            .application("system Application.onCreate")
            .on_create()
            .map_err(|error| ActivityThreadError::Startup(error.into()))?;
        Ok(Self {
            _receiver_graph_owner: receiver_graph_owner,
            dispatcher,
            main_handler,
            main_sender: handler,
            process_state,
            application_thread,
            resolver_authorities,
        })
    }

    /// Attaches the AMS extension created later in SystemServer bootstrap. AOSP constructs the
    /// system ActivityThread first and does not expose component callbacks until this point.
    pub fn attach_activity_manager(
        &self,
        manager: Strong<dyn INativeActivityManager>,
    ) -> Result<(), String> {
        self.ensure_system_main_thread("attachActivityManager")?;
        self.dispatcher.manager.attach(manager)
    }

    /// Attaches the services.jar class constructor without constructing any Service. The
    /// same default android Application remains published; only its class-loader capability
    /// is completed. A second registration is a composition error, not a replacement.
    pub fn attach_sync_job_service_constructor(&self,
        constructor: Arc<dyn NativeSystemSyncJobServiceConstructor>) -> Result<(), String> {
        self.ensure_system_main_thread("attach SyncJobService class constructor")?;
        let mut slot = lock_unpoisoned(&self.dispatcher.system_sync_job_constructor);
        if slot.is_some() { return Err("SyncJobService class constructor attached twice".to_owned()); }
        *slot = Some(constructor);
        Ok(())
    }

    /// Attaches D05's real system-process ContentProvider runtime exactly once.
    ///
    /// Lifecycle and publication are bound internally to the same `INativeActivityManager`
    /// endpoint previously accepted by [`Self::attach_activity_manager`]. This method never
    /// consumes an app-process handoff and never creates or accepts standalone lifecycle or
    /// publication Binders. Until it succeeds, resolver/provider callbacks return an
    /// owner-not-attached error or terminate at the canonical application-thread boundary.
    pub fn attach_content_provider_runtime(
        &self,
        dependencies: NativeSystemContentProviderRuntimeDependencies,
    ) -> Result<(), String> {
        self.ensure_system_main_thread("attachContentProviderRuntime")?;
        let manager = self
            .dispatcher
            .manager
            .attached_endpoint("attachContentProviderRuntime")?;
        let transactions = Arc::new(ActivityManagerContentProviderTransactions { manager });
        let provider_binders = ContentProviderBinderAdapter::new();
        let lifecycle_transactions: Arc<dyn ContentProviderLifecycleClientTransactions> =
            transactions.clone();
        let publication_transactions: Arc<dyn ContentProviderPublicationClientTransactions> =
            transactions;
        let lifecycle = connect_content_provider_lifecycle_transactions(
            lifecycle_transactions,
            provider_binders.clone(),
        );
        let publication = Arc::new(connect_content_provider_publication_transactions(
            publication_transactions,
        ));
        let contexts: Arc<dyn NativeContentProviderContextAuthority> = Arc::new(
            content_provider_context::ActivityThreadContentProviderContextAuthority::new(
                self.dispatcher.loaded_packages.clone(),
            ),
        );
        let component_factory: Arc<dyn NativeContentProviderComponentFactory> = Arc::new(
            content_provider_context::ActivityThreadNativeImageContentProviderFactory::new(
                self.dispatcher.loaded_packages.clone(),
                lock_unpoisoned(&self.dispatcher.native_image_crash_sink).clone(),
            ),
        );
        let remote_death: Arc<dyn ProviderDeathAuthority> = Arc::new(provider_binders);
        self.dispatcher
            .content_providers
            .attach(NativeContentProviderRuntimeDependencies {
                lifecycle,
                publication,
                remote_death,
                contexts,
                component_factory,
                startup_policy: dependencies.startup_policy,
                provider_info_codec: NativeContentProviderInfoWireCodec::new(),
            })
    }

    /// Attaches the real Package/Backup/application-host agent dependencies exactly once.
    /// System application facts may be installed first; this connection transfers that one
    /// generation-bound snapshot into the controller when Backup becomes available.
    pub fn attach_backup_agent_runtime(
        &self,
        dependencies: NativeBackupAgentRuntimeDependencies,
    ) -> Result<(), String> {
        self.dispatcher.backup_agents.attach(dependencies)
    }

    /// Updates the framework-loaded `android` package without a launched-app bind handshake.
    ///
    /// This mirrors `ActivityThread.installSystemApplicationInfo`: the Application was already
    /// created by `systemMain`, and system providers are installed by the later, separate
    /// `installSystemProviders` lifecycle method. Success returns the exact ApplicationThread
    /// Binder which AMS must retain in the system ProcessRecord.
    pub fn install_system_application(
        &self,
        info: SystemApplicationInfo,
    ) -> Result<SpIBinder, String> {
        self.ensure_system_main_thread("installSystemApplicationInfo")?;
        self.dispatcher
            .manager
            .ensure_attached("installSystemApplicationInfo")?;
        info.validate()?;
        // Original synchronized(ActivityThread) covers installation into the
        // same LoadedApk shared by SystemContext and cached SystemUiContexts.
        let _context_monitor = self.dispatcher.system_contexts.lock();
        let mut state = lock_unpoisoned(&self.dispatcher.state);
        if state.bound.is_some() || state.system_application.is_some() {
            return Err("Android system application was installed more than once".to_owned());
        }
        // This system receipt stores ApplicationInfo and the existing native Framework code. The
        // system LoadedApk's data/CE/DE fields remain null, so no Storage receipt is consumed or
        // made visible on the Context during AMS.setSystemProcess.
        self.dispatcher.application_context.set_application_info_with_back_callback(
            info.target_sdk_version, info.is_debuggable,
            info.application_on_back_invoked_callback_enabled, info.application_flags,
            Some(&info.application_process_name));
        self.dispatcher.application_context.set_system_application_resource_info(
            info.package_generation, info.shared_library_files.clone());
        state.system_application = Some(info);
        // This is the exact local Binder retained by this ActivityThread and its dispatcher.
        // Lead passes this successful-installation receipt directly to AMS's system ProcessRecord.
        Ok(self.application_thread.as_binder())
    }

    /// Pre-registers exactly one Package/AMS-selected cross-package system provider.
    ///
    /// The complete Package/Storage/image tuple is validated and the read-only application image
    /// is loaded before any provider factory runs. The registration is one-shot and can only be
    /// consumed by an equal ProviderInfo in the subsequent `installSystemProviders` batch.
    pub fn register_settings_system_provider(
        &self,
        registration: NativeSettingsSystemProviderRegistration,
    ) -> Result<(), ActivityThreadStartupError> {
        self.ensure_system_main_thread("registerSettingsSystemProvider")?;
        let NativeSettingsSystemProviderRegistration {
            native_libraries,
            provider,
            selected_isa,
            native_image_path,
            native_image_id,
            endpoint_id,
            host_factory,
        } = registration;
        // The same Package ApplicationInfo travels with this provider through install and
        // publication; the host cannot independently supply different code/shared-UID facts.
        let application_info = &provider.application_info;
        let shared_uid = application_info.shared_uid;
        let base_code_path = PathBuf::from(&application_info.base_code_path);
        let split_code_paths = application_info.split_code_paths.iter()
            .map(|(name, path)| (name.clone(), PathBuf::from(path)))
            .collect::<BTreeMap<_, _>>();
        let component = LocalProviderComponentKey::from(&provider);
        let bound = {
            let state = lock_unpoisoned(&self.dispatcher.state);
            if state.system_providers_started || state.system_providers_installing {
                return Err(
                    "system provider registration arrived after installation started".to_owned().into(),
                );
            }
            if state.registered_system_providers.contains_key(&component)
                || state
                    .registered_system_providers
                    .values()
                    .any(|registered| registered.endpoint_id == endpoint_id)
                || state
                    .local_providers
                    .values()
                    .any(|record| record.endpoint_id == endpoint_id)
            {
                return Err(
                    "system provider component or endpoint identity was registered more than once"
                        .to_owned().into(),
                );
            }
            state.system_application.clone().ok_or_else(|| {
                "system provider registration requires installSystemApplicationInfo".to_owned()
            })?
        };
        self.dispatcher
            .content_providers
            .require("registerSystemProvider")?;
        let user_id = u32::try_from(provider.user_id)
            .map_err(|_| "system provider user ID is negative".to_owned())?;
        let paths = provider_data_paths(&provider, user_id);
        paths.validate()?;
        if bound.package_name != "android"
            || bound.uid != AID_SYSTEM
            || bound.user_id != 0
            || provider.package_name != SETTINGS_PROVIDER_PACKAGE
            || provider.class_name != SETTINGS_PROVIDER_CLASS
            || provider.process_name != "system"
            || provider.uid != AID_SYSTEM
            || user_id != 0
            || provider.package_generation == 0
            || provider.loaded_package.is_some()
            || !provider.system_app
            || !shared_uid
            || provider.multiprocess
            || !provider.direct_boot_aware
            || !provider.single_user
            || provider.process.package_name != provider.package_name
            || provider.process.process_name != provider.process_name
            || provider.process.uid != provider.uid
            || provider.process.user_id != user_id
            || Path::new(&provider.process.runtime_path)
                != bound.native_runtime_path
            || endpoint_id == 0
            || provider.declared_raw_authority != SETTINGS_PROVIDER_AUTHORITY
            || provider.declared_authority_segments != [SETTINGS_PROVIDER_AUTHORITY.to_owned()]
            || provider.registered_authority.as_deref() != Some(SETTINGS_PROVIDER_AUTHORITY)
            || provider.registered_authority_segments != [SETTINGS_PROVIDER_AUTHORITY.to_owned()]
        {
            return Err(
                "cross-package system provider does not match system process/UID/user/Package generation"
                    .to_owned().into(),
            );
        }
        if provider
            .split_name
            .as_ref()
            .map_or(false, |split| !split_code_paths.contains_key(split))
        {
            return Err("system provider split is absent from its Package image tuple".to_owned().into());
        }
        let facts = loaded_package::LoadedPackageFacts {
            package_name: provider.package_name.clone(),
            user_id,
            uid: provider.uid,
            shared_uid,
            base_code_path,
            split_code_paths,
            native_runtime_path: PathBuf::from(&provider.process.runtime_path),
            package_generation: provider.package_generation,
            paths: paths.clone(),
            storage: None,
        };
        facts.validate().map_err(|error| error.to_string())?;
        let image_identity = NativeAppImageIdentity {
            native_libraries: Arc::new(native_libraries),
            namespace_own_package: false,
            package_name: provider.package_name.clone(),
            user_id,
            uid: provider.uid,
            package_generation: provider.package_generation,
            selected_isa,
            canonical_image_path: native_image_path,
            image_id: native_image_id,
        };
        let image = NativeAppImageHandle::load(&PlatformNativeAppImageHost, image_identity)
            .map_err(ActivityThreadStartupError::from)?;
        let context = self
            .dispatcher
            .application_context
            .create_package_context_from_paths(paths, provider.process.target_sdk_version,
                provider.process.debuggable)?;
        let loaded = self
            .dispatcher
            .loaded_packages
            .register_component(facts, context, image)
            .map_err(|error| error.to_string())?;
        let loaded_identity = loaded.identity();
        let provider_image = loaded.image().map_err(|error| error.to_string())?;
        let provider_user_id = provider.user_id;
        let insertion = {
            let mut state = lock_unpoisoned(&self.dispatcher.state);
            if state.system_providers_started
                || state.system_providers_installing
                || state.registered_system_providers.contains_key(&component)
                || state
                    .registered_system_providers
                    .values()
                    .any(|registered| registered.endpoint_id == endpoint_id)
            {
                Err("system provider registration raced installation or a duplicate".to_owned())
            } else {
                assert!(
                    state
                        .registered_system_providers
                        .insert(
                            component,
                            RegisteredSystemProvider {
                                info: provider,
                                endpoint_id,
                                factory:
                                    RegisteredSystemProviderFactory::SettingsCrossPackageImage {
                                        loaded_identity,
                                        image: provider_image,
                                        host_factory,
                                    },
                                factory_consumed: false,
                            },
                        )
                        .is_none(),
                    "pre-checked system provider registration was replaced"
                );
                Ok(())
            }
        };
        if let Err(error) = insertion {
            let retained_by_winner = lock_unpoisoned(&self.dispatcher.state)
                .registered_system_providers
                .values()
                .any(|registered| {
                    registered.info.package_name == loaded.facts().package_name
                        && registered.info.user_id == provider_user_id
                        && registered.factory.loaded_identity() == Some(loaded_identity)
                });
            if !retained_by_winner {
                drop(
                    self.dispatcher
                        .loaded_packages
                        .unregister_component(
                            loaded.facts().package_name.as_str(),
                            loaded.facts().user_id,
                            loaded_identity,
                        )
                        .map_err(|release| {
                            format!("{error}; LoadedPackage release failed: {release}")
                        })?,
                );
            }
            return Err(error.into());
        }
        Ok(())
    }

    /// Pre-registers API-34's sole framework-loaded same-package system provider.
    ///
    /// Unlike Settings this consumes no Package image tuple and never adds or removes a
    /// LoadedPackage entry. The exact manifest component is bound to one endpoint identity and
    /// one factory, then consumed by an equal ProviderInfo in `installSystemProviders`.
    pub fn register_icons_system_provider(
        &self,
        registration: NativeIconsSystemProviderRegistration,
    ) -> Result<(), String> {
        self.ensure_system_main_thread("registerIconsSystemProvider")?;
        let NativeIconsSystemProviderRegistration {
            provider,
            endpoint_id,
            host_factory,
        } = registration;
        let component = LocalProviderComponentKey::from(&provider);
        let bound = {
            let state = lock_unpoisoned(&self.dispatcher.state);
            if state.system_providers_started || state.system_providers_installing {
                return Err(
                    "Icons system provider registration arrived after installation started"
                        .to_owned(),
                );
            }
            if state.registered_system_providers.contains_key(&component)
                || state
                    .registered_system_providers
                    .values()
                    .any(|registered| registered.endpoint_id == endpoint_id)
                || state
                    .local_providers
                    .values()
                    .any(|record| record.endpoint_id == endpoint_id)
            {
                return Err(
                    "Icons system provider component or endpoint identity was registered more than once"
                        .to_owned(),
                );
            }
            state.system_application.clone().ok_or_else(|| {
                "Icons system provider registration requires installSystemApplicationInfo".to_owned()
            })?
        };
        self.dispatcher
            .content_providers
            .require("registerIconsSystemProvider")?;
        let user_id = u32::try_from(provider.user_id)
            .map_err(|_| "Icons system provider user ID is negative".to_owned())?;
        if bound.package_name != ICONS_PROVIDER_PACKAGE
            || bound.uid != AID_SYSTEM
            || bound.user_id != 0
            || provider.package_name != ICONS_PROVIDER_PACKAGE
            || provider.class_name != ICONS_PROVIDER_CLASS
            || provider.process_name != "system"
            || provider.uid != AID_SYSTEM
            || user_id != 0
            || provider.package_generation == 0
            || provider.package_generation != bound.package_generation
            || provider.loaded_package.is_some()
            || provider.split_name.is_some()
            || !provider.system_app
            || !provider.exported
            || provider.multiprocess
            || !provider.single_user
            || provider.process.package_name != provider.package_name
            || provider.process.process_name != provider.process_name
            || provider.process.uid != provider.uid
            || provider.process.user_id != user_id
            || provider.process.target_sdk_version != bound.target_sdk_version
            || !provider.process.persistent
            || Path::new(&provider.process.runtime_path)
                != bound.native_runtime_path
            || endpoint_id == 0
            || provider.declared_raw_authority != ICONS_PROVIDER_AUTHORITY
            || provider.declared_authority_segments != [ICONS_PROVIDER_AUTHORITY.to_owned()]
            || provider.registered_authority.as_deref() != Some(ICONS_PROVIDER_AUTHORITY)
            || provider.registered_authority_segments != [ICONS_PROVIDER_AUTHORITY.to_owned()]
        {
            return Err(
                "Icons system provider does not match the framework-loaded system package/process/component generation"
                    .to_owned(),
            );
        }
        let insertion = {
            let mut state = lock_unpoisoned(&self.dispatcher.state);
            if state.system_providers_started
                || state.system_providers_installing
                || state.registered_system_providers.contains_key(&component)
                || state
                    .registered_system_providers
                    .values()
                    .any(|registered| registered.endpoint_id == endpoint_id)
                || state
                    .local_providers
                    .values()
                    .any(|record| record.endpoint_id == endpoint_id)
            {
                Err(
                    "Icons system provider registration raced installation or a duplicate"
                        .to_owned(),
                )
            } else {
                assert!(
                    state
                        .registered_system_providers
                        .insert(
                            component,
                            RegisteredSystemProvider {
                                info: provider,
                                endpoint_id,
                                factory: RegisteredSystemProviderFactory::FrameworkIcons {
                                    host_factory,
                                },
                                factory_consumed: false,
                            },
                        )
                        .is_none(),
                    "pre-checked Icons system provider registration was replaced"
                );
                Ok(())
            }
        };
        insertion
    }

    /// Installs the Package/AMS-selected system providers at API-34's later lifecycle gate.
    ///
    /// The real D05 runtime must already be attached. This does not invoke Application.onCreate,
    /// which completed during `systemMain`, and it does not manufacture an application image for
    /// framework-loaded package code.
    pub fn install_system_providers(
        &self,
        providers: ContentProviderBindBatch,
    ) -> Result<Vec<NativeSystemProviderDetachReceipt>, ActivityThreadStartupError> {
        self.ensure_system_main_thread("installSystemProviders")?;
        let data = {
            let mut state = lock_unpoisoned(&self.dispatcher.state);
            if state.system_providers_started {
                return Err("Android system providers were installed more than once".into());
            }
            if state.system_providers_installing {
                return Err("Android system providers are already being installed".into());
            }
            let data = state.system_application.clone().ok_or_else(|| {
                "installSystemProviders arrived before installSystemApplicationInfo".to_owned()
            })?;
            data.validate()?;
            let selected = providers
                .providers
                .iter()
                .map(LocalProviderComponentKey::from)
                .collect::<BTreeSet<_>>();
            for (component, registration) in &state.registered_system_providers {
                if !selected.contains(component)
                    || providers
                        .providers
                        .iter()
                        .find(|info| LocalProviderComponentKey::from(*info) == *component)
                        != Some(&registration.info)
                {
                    return Err(
                        "installSystemProviders differs from a frozen system-provider registration"
                            .to_owned().into(),
                    );
                }
            }
            for info in providers
                .providers
                .iter()
                .filter(|info| info.package_name != data.package_name)
            {
                let component = LocalProviderComponentKey::from(info);
                if state
                    .registered_system_providers
                    .get(&component)
                    .map(|registration| &registration.info)
                    != Some(info)
                {
                    return Err(
                        "cross-package system provider was not pre-registered with an equal Package/Storage/image tuple"
                            .to_owned().into(),
                    );
                }
            }
            for info in providers.providers.iter().filter(|info| {
                info.package_name == ICONS_PROVIDER_PACKAGE
                    && info.class_name == ICONS_PROVIDER_CLASS
            }) {
                let component = LocalProviderComponentKey::from(info);
                if state
                    .registered_system_providers
                    .get(&component)
                    .map(|registration| &registration.info)
                    != Some(info)
                {
                    return Err(
                        "framework Icons provider was not pre-registered with its equal ProviderInfo"
                            .to_owned().into(),
                    );
                }
            }
            state.system_providers_installing = true;
            data
        };
        let installation = (|| {
            validate_system_provider_batch(self.dispatcher.start_seq, &data, &providers)?;
            // ActivityThread.installSystemProviders calls installContentProviders directly;
            // only launched APP bindApplication owns the temporary disk-write policy lease.
            self.dispatcher.install_provider_batch(ProviderHost::System(&data), &providers)
        })();
        let mut state = lock_unpoisoned(&self.dispatcher.state);
        state.system_providers_installing = false;
        match installation {
            Ok(installed) => {
                state.system_providers_started = true;
                drop(state);
                Ok(installed
                    .into_iter()
                    .filter(|provider| {
                        lock_unpoisoned(&self.dispatcher.state)
                            .local_providers
                            .get(&provider.binder_key)
                            .map_or(false, |record| record.system_registration.is_some())
                    })
                    .map(|provider| NativeSystemProviderDetachReceipt {
                        dispatcher: Arc::downgrade(&self.dispatcher),
                        endpoint_id: provider.endpoint_id,
                        provider: provider.binder,
                        consumed: false,
                    })
                    .collect())
            }
            Err(error) => {
                drop(state);
                let release = self
                    .dispatcher
                    .release_unconsumed_system_provider_registrations();
                Err(error.after_cleanup(release))
            }
        }
    }

    /// Last process state published by OomAdjuster for system_server.
    pub fn process_state(&self) -> i32 {
        self.process_state.get()
    }

    /// Original getApplicationThread for this Context. This does not publish a ProcessRecord or
    /// replace the successful installSystemApplicationInfo receipt used by AMS.
    pub fn application_thread(&self) -> Strong<dyn INativeApplicationThread> {
        self.application_thread.clone()
    }

    pub fn application_context(&self) -> NativeApplicationContext {
        let _monitor = self.dispatcher.system_contexts.lock();
        self.dispatcher.application_context.clone()
    }

    /// Original per-display System UI Context cache. Construction happens under the same
    /// reentrant ActivityThread monitor as getSystemContext; only success enters the cache.
    /// This first constructor path is before WMS/DMS and framework ApplicationInfo installation.
    pub fn system_ui_context(&self, display_id: i32)
        -> Result<NativeApplicationContext, native_handler_runtime::CallbackFailure> {
        let monitor = self.dispatcher.system_contexts.lock();
        let existing = monitor.borrow().get(&display_id).cloned();
        if let Some(context) = existing {
            return Ok(NativeApplicationContext::retained_system_ui_handle(&context));
        }
        let same_thread: Arc<dyn std::any::Any + Send + Sync> = self.dispatcher.clone();
        let context = self.application_context().create_system_ui_context_before_services(
            &self.main_handler, Arc::downgrade(&same_thread), display_id)?;
        let weak_context = Arc::downgrade(&context);
        let dispatcher = Arc::downgrade(&self.dispatcher);
        let handler = self.main_handler.clone();
        context.install_system_ui_cleanup_scheduler(Arc::new(move || {
            let Some(dispatcher) = dispatcher.upgrade() else { return Ok(()); };
            let Some(context) = weak_context.upgrade() else { return Ok(()); };
            let messages = handler.typed(dispatcher);
            match messages.send(ActivityThreadEvent::CleanUpSystemUiContext(
                NativeApplicationContext::retained_system_ui_handle(&context)),
                MessageOptions { what: 119, ..MessageOptions::default() }) {
                Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => Ok(()),
                Err(native_handler_runtime::HandlerError::CallbackFailed(error)) => Err(error),
                Err(error) => Err(native_handler_runtime::CallbackFailure::new(error)),
            }
        }));
        monitor.borrow_mut().insert(display_id, context.clone());
        Ok(NativeApplicationContext::retained_system_ui_handle(&context))
    }

    /// ActivityThread.onSystemUiContextCleanup removes by Context identity, not by resource or
    /// LoadedApk identity. The final-cleanup caller must first remove Context registrations.
    pub fn release_system_ui_context(&self, context: &NativeApplicationContext) {
        let monitor = self.dispatcher.system_contexts.lock();
        let key = monitor.borrow().iter().find_map(|(id, value)|
            value.same_context(context).then_some(*id));
        if let Some(key) = key { monitor.borrow_mut().remove(&key); }
    }

    pub fn content_provider_resolver_authorities(
        &self,
    ) -> NativeContentProviderResolverAuthorities {
        self.resolver_authorities.clone()
    }

    /// Creates the app-side dispatcher for a receiver owned by the framework system
    /// Application.  The receiver is retained by this same ActivityThread dispatcher and all
    /// callbacks therefore run on system_server's existing main Looper.
    pub fn broadcast_receiver(
        &self,
        receiver: Box<dyn NativeBroadcastReceiver>,
    ) -> NativeRegisteredReceiver {
        self.broadcast_receiver_with_dispatch(receiver, &self.main_handler, RegisteredReceiverDispatch::Main)
    }

    /// Creates one receiver dispatcher bound to an existing scheduler, independently of the
    /// registration caller's thread. Retain it when registering multiple Context filters.
    pub fn broadcast_receiver_on_handler(
        &self,
        receiver: Box<dyn NativeBroadcastReceiver>,
        handler: &Handler,
    ) -> NativeRegisteredReceiver {
        self.broadcast_receiver_with_dispatch(
            receiver, handler, RegisteredReceiverDispatch::Handler(HandlerExecutor::new(handler)),
        )
    }

    /// ContextImpl/LoadedApk dispatcher selection, before the subsequent AMS registration.
    /// Repeated use of one object in one Context reuses its Binder and validates the Handler;
    /// a different Context creates a separate dispatcher for that same receiver object.
    pub fn broadcast_receiver_in_context(&self, context: &NativeApplicationContext,
        receiver: &NativeBroadcastReceiverObject, handler: Option<&Handler>)
        -> Result<NativeRegisteredReceiver, ContextReceiverError> {
        let handler = match handler {
            Some(handler) => handler.clone(),
            None => context.main_thread_handler()?,
        };
        self.dispatcher.receiver_dispatcher(context, receiver, &handler,
            RegisteredReceiverDispatch::Handler(HandlerExecutor::new(&handler)))
    }

    fn broadcast_receiver_with_dispatch(
        &self,
        receiver: Box<dyn NativeBroadcastReceiver>,
        handler: &Handler,
        dispatch: RegisteredReceiverDispatch,
    ) -> NativeRegisteredReceiver {
        self.dispatcher.receiver_dispatcher(&self.application_context(),
            &NativeBroadcastReceiverObject::new(receiver), handler, dispatch)
            .expect("new receiver object has no previous dispatcher to validate")
    }

    /// `Context.registerReceiverAsUser` counterpart for system_server's framework Application.
    /// This uses the already-installed system ProcessRecord/ApplicationThread and the canonical
    /// AMS BroadcastQueue; it does not introduce a host callback bus.
    pub fn register_receiver(
        &self,
        receiver: Option<Box<dyn NativeBroadcastReceiver>>,
        registration: ReceiverRegistrationSpec,
    ) -> Result<(Option<NativeRegisteredReceiver>, Option<StickyBroadcast>), ContextReceiverError> {
        let receiver = receiver.map(|receiver| self.broadcast_receiver(receiver));
        let manager = self.dispatcher.manager.require("registerReceiver");
        let sticky = register_receiver_with_feature(&manager, self.application_thread.as_binder(),
            receiver.as_ref().map(NativeRegisteredReceiver::as_binder), registration)?;
        Ok((receiver, sticky))
    }

    /// `Context.registerReceiver(..., scheduler)` counterpart for a framework system receiver.
    ///
    /// AMS still owns registration and delivery. The incoming Binder callback is posted directly
    /// to the supplied existing Handler, matching LoadedApk.ReceiverDispatcher; it does not pass
    /// through system_server's main Looper and does not create a thread or executor pool.
    pub fn register_receiver_on_handler(
        &self,
        receiver: Box<dyn NativeBroadcastReceiver>,
        registration: ReceiverRegistrationSpec,
        handler: &Handler,
    ) -> Result<(NativeRegisteredReceiver, Option<StickyBroadcast>), ContextReceiverError> {
        let receiver = self.broadcast_receiver_on_handler(receiver, handler);
        let sticky = receiver.register_filter(registration)?;
        Ok((receiver, sticky))
    }

    /// Adds another `Context.registerReceiverAsUser` filter for the same app-side receiver
    /// identity. API-34 `LoadedApk` reuses one `ReceiverDispatcher` Binder when the same
    /// `BroadcastReceiver` and Handler are registered more than once; DevicePolicy relies on
    /// that construction shape for its three filters. This method creates neither another
    /// callback object nor another Handler/Looper.
    pub fn register_additional_receiver_filter(
        &self,
        receiver: &NativeRegisteredReceiver,
        registration: ReceiverRegistrationSpec,
    ) -> Result<Option<StickyBroadcast>, ContextReceiverError> {
        let Some(receiver_dispatcher) = receiver.dispatcher.upgrade() else {
            return Err(ContextReceiverError::Native("registered receiver dispatcher is no longer live".to_owned()));
        };
        if !Arc::ptr_eq(&receiver_dispatcher, &self.dispatcher) {
            return Err(ContextReceiverError::Native(
                "registered receiver belongs to a different ActivityThread dispatcher".to_owned()));
        }
        receiver.register_filter(registration)
    }

}

/// Prepared application main thread. It is thread-affine and must be run on its creator thread.
pub struct NativeActivityThread {
    receiver_graph_owner: ActivityThreadReceiverGraphOwner,
    main_looper: Looper,
    handler: TypedHandler<ActivityThreadEvent>,
    dispatcher: Arc<ActivityThreadDispatcher>,
    process_state: Arc<activity_process_state::ActivityProcessState>,
    _application_thread: Strong<dyn INativeApplicationThread>,
    resolver_authorities: NativeContentProviderResolverAuthorities,
}

/// ActivityThread-owned state prepared before the one attach attempt.
struct PreparedMainLooperAttach {
    main_looper: Looper,
    start_seq: u64,
    start_seq_long: i64,
    expected_identity: ExpectedProcessIdentity,
    application_context: NativeApplicationContext,
    loaded_packages: Arc<loaded_package::LoadedPackageRegistry>,
}

impl NativeActivityThread {
    /// Prepares the one application main Looper and only then constructs and attaches the
    /// ApplicationThread.
    ///
    /// Provider and Backup dependencies are installed before `attachApplication` only when their
    /// real owners supplied them. A non-empty provider bind or later owner callback still fails
    /// closed when the corresponding dependency is absent. If construction fails, dropping the
    /// prepared Looper disposes its queue while the Handler runtime continues to reject a second
    /// main-Looper preparation; the caller must terminate the failed process.
    pub fn prepare_main_and_attach_with_identity(
        start_seq: u64,
        expected_identity: ExpectedProcessIdentity,
        application_context: NativeApplicationContext,
        runtime_initializer: Arc<dyn NativeActivityThreadRuntimeInitializer>,
        startup_policy: Arc<dyn NativeContentProviderStartupPolicy>,
        content_provider_dependencies: Option<NativeAppProcessContentProviderRuntimeDependencies>,
        backup_agent_dependencies: Option<NativeBackupAgentRuntimeDependencies>,
    ) -> Result<Self, ActivityThreadError> {
        if start_seq == 0 {
            return Err(ActivityThreadError::StartSequenceMissing);
        }
        expected_identity
            .validate()
            .map_err(ActivityThreadError::ExpectedProcessIdentity)?;
        let start_seq_long = i64::try_from(start_seq)
            .map_err(|_| ActivityThreadError::StartSequenceOverflow(start_seq))?;
        if !BinderProcess::thread_pool_started() {
            return Err(ActivityThreadError::BinderPoolNotStarted);
        }

        // ActivityThread.main prepares the application main Looper before any ActivityManager
        // call. Provider/Backup owners do not participate in this ordering unless the process has
        // an actual component dependency on them.
        // Original ActivityThread.main disables CloseGuard before main-Looper preparation;
        // StrictMode selectively enables it later during application binding.
        native_core_libart::native_close_guard::set_enabled(false);
        // Original Environment.initForCurrentUser follows CloseGuard in ActivityThread.main.
        // Replace only its shared UserEnvironment selector after process specialization.
        #[cfg(target_os = "android")]
        crate::native_environment_root::init_for_current_user();
        crate::native_activity_thread_package_manager::initialize_bluetooth_mainline_module()
            .map_err(|failure| ActivityThreadError::Startup(failure.into()))?;
        crate::native_process_name_client::set_arg_v0("<pre-initialized>")
            .map_err(ActivityThreadError::SystemApplication)?;
        let main_looper = Looper::prepare_main_thread().map_err(ActivityThreadError::MainLooper)?;
        let loaded_packages = Arc::new(loaded_package::LoadedPackageRegistry::new());
        let prepared = PreparedMainLooperAttach {
            main_looper,
            start_seq,
            start_seq_long,
            expected_identity,
            application_context,
            loaded_packages,
        };
        Self::attach_with_prepared_main_looper(
            prepared,
            content_provider_dependencies,
            runtime_initializer,
            startup_policy,
            backup_agent_dependencies,
        )
    }

    fn attach_with_prepared_main_looper(
        prepared: PreparedMainLooperAttach,
        content_provider_dependencies: Option<NativeAppProcessContentProviderRuntimeDependencies>,
        runtime_initializer: Arc<dyn NativeActivityThreadRuntimeInitializer>,
        startup_policy: Arc<dyn NativeContentProviderStartupPolicy>,
        backup_agent_dependencies: Option<NativeBackupAgentRuntimeDependencies>,
    ) -> Result<Self, ActivityThreadError> {
        let PreparedMainLooperAttach {
            main_looper,
            start_seq,
            start_seq_long,
            expected_identity,
            application_context,
            loaded_packages,
        } = prepared;
        let process_state = Arc::new(activity_process_state::ActivityProcessState::new());
        let content_providers = ContentProviderRuntimeConnection::default();
        let backup_agents =
            BackupAgentRuntimeConnection::unattached(start_seq, loaded_packages.clone());
        let managed_crash_input = NativeActivityThreadManagedCrashInput::for_process();
        let crash_runtime = Arc::new(NativeActivityThreadCrashRuntime::new());
        let dispatcher = Arc::new(ActivityThreadDispatcher {
            main_handler: Mutex::new(None),
            main_executor:Mutex::new(None),
            system_thread: false,
            process_state: process_state.clone(),
            network_policy: Arc::new(network_policy::NetworkPolicyState::new()),
            num_launching_activities: AtomicI32::new(0),
            activities_to_be_destroyed: Mutex::new((BinderArrayMap::default(), None)),
            activities_to_be_destroyed_monitor: native_monitor_client::Monitor::new(),
            on_pause_listeners: activity_paused_listener::OnPauseListeners::new(),
            splash_screen_global: Mutex::new(None),
            instrumentation: Mutex::new(None),
            main_thread_reference: Mutex::new(None),
            configuration_controller: Mutex::new(configuration_controller::State::default()),
            pending_activity_configurations: Mutex::new(BinderArrayMap::default()),
            relaunching_activities: Mutex::new(BinderArrayMap::default()),
            system_contexts: Default::default(),
            system_context: Mutex::new(None),
            core_settings: crate::native_activity_thread_package_manager::CoreSettingsState::default(),
            provider_request_keys: Mutex::new(BTreeMap::new()),
            manager: ActivityManagerConnection::default(),
            application_context,
            content_resolver_authorities: Mutex::new(None),
            loaded_packages,
            system_sync_job_constructor: Arc::new(Mutex::new(None)),
            content_providers: content_providers.clone(),
            backup_agents: backup_agents.clone(),
            runtime_initializer: Some(runtime_initializer.clone()),
            native_image_crash_sink: Mutex::new(None),
            crash_runtime: Some(crash_runtime.clone()),
            startup_policy: Some(startup_policy),
            application_thread_binder: Mutex::new(None),
            expected_identity: Some(expected_identity),
            state: Mutex::new(ActivityThreadState::default()),
            start_seq,
        });
        let receiver_graph_owner = ActivityThreadReceiverGraphOwner::new(&dispatcher);
        let main_dispatcher = activity_main_dispatcher::MainActivityThreadDispatcher::new(
            dispatcher.clone());
        let main_thread: std::rc::Rc<dyn crate::native_activity::ActivityMainThread> = main_dispatcher.clone();
        *lock_unpoisoned(&dispatcher.main_thread_reference) = Some(unsafe {
            crate::native_handler_runtime_owner::MainQueueLocalLease::from_main_rc(main_thread)
        });
        let event_dispatcher: std::rc::Rc<dyn native_handler_runtime::LocalTypedEventDispatcher<ActivityThreadEvent>> =
            main_dispatcher;
        let handler = Handler::new(&main_looper).typed_local(event_dispatcher)
            .map_err(ActivityThreadError::MainLooper)?;
        *lock_unpoisoned(&dispatcher.main_executor)=Some(Arc::new(HandlerExecutor::with_original_class_name(handler.handler(),"android.app.ActivityThread$H")));
        dispatcher.application_context.attach_main_thread_handler(handler.handler());
        let typed:Arc<dyn context::ActivityThreadContext>=dispatcher.clone();
        dispatcher.application_context.attach_activity_thread_context(Arc::downgrade(&typed));
        let owner: Arc<dyn std::any::Any + Send + Sync> = dispatcher.clone();
        dispatcher.application_context.attach_activity_thread_owner(&owner);
        *lock_unpoisoned(&dispatcher.main_handler) = Some(handler.clone());
        let resource_authority: Arc<dyn context::ResourceApplicationContextAuthority> =
            dispatcher.loaded_packages.clone();
        dispatcher.application_context.attach_resource_context_authority(&resource_authority);
        dispatcher.application_context.attach_ordered_broadcast_sender(
            context_broadcast_integration::sender(&dispatcher.manager));
        dispatcher.application_context.attach_registered_receiver_registrar(
            context_receiver_integration::registrar(&dispatcher));
        backup_agents
            .attach_main_handler(handler.clone())
            .map_err(ActivityThreadError::BackupAgent)?;
        if let Some(backup_agent_dependencies) = backup_agent_dependencies {
            backup_agents
                .attach(backup_agent_dependencies)
                .map_err(ActivityThreadError::BackupAgent)?;
        }
        let application_thread = BnNativeApplicationThread::new_binder(
            NativeApplicationThreadBinder {
                handler: handler.clone(),
                receiver_dispatcher: Arc::downgrade(&dispatcher),
                process_state: Arc::clone(&process_state),
                network_policy: dispatcher.network_policy.clone(),
                start_seq,
                provider_info_codec: NativeContentProviderInfoWireCodec::new(),
            },
            BinderFeatures::default(),
        );
        // Original attach(false) publishes the ActivityThread before RuntimeInit/AMS calls.
        dispatcher.publish_current();
        // API-34 ActivityThread.attach installs the actual mAppThread Binder in RuntimeInit
        // before attachApplication. Do this immediately after this owner creates the native
        // ApplicationThread and before publishing/using it for any component callback.
        managed_crash_input.install_application_thread(application_thread.as_binder());
        // ActivityThread.attach: RuntimeInit first, then ActivityManager.getService. Reuse the
        // original Framework Singleton; do not independently wait for ServiceManager here.
        let manager = crate::native_activity_manager_framework_client::get_component_service()
            .map_err(ActivityThreadError::Attach)?;
        dispatcher.manager.attach(manager.clone()).map_err(|message|
            ActivityThreadError::Attach(binder::Status::new_exception_str(
                binder::ExceptionCode::ILLEGAL_STATE, Some(&message))))?;
        *lock_unpoisoned(&dispatcher.application_thread_binder) =
            Some(application_thread.as_binder());
        let native_image_crash_sink: Arc<dyn app_image_components::NativeImageUncaughtCrashSink> =
            Arc::new(NativeActivityThreadImageCrashSink {
                main_handler: handler.handler().clone(),
                crash_input: managed_crash_input,
                crash_runtime,
            });
        *lock_unpoisoned(&dispatcher.native_image_crash_sink) = Some(native_image_crash_sink);
        let content_provider_dependencies = content_provider_dependencies.unwrap_or_else(|| {
            NativeAppProcessContentProviderRuntimeDependencies::from_activity_manager(
                manager.clone(),
                dispatcher.startup_policy.as_ref()
                    .expect("launched ActivityThread startup policy")
                    .clone(),
            )
        });
        content_providers
            .attach(
                content_provider_dependencies.with_activity_thread_owners(
                    dispatcher.loaded_packages.clone(),
                    lock_unpoisoned(&dispatcher.native_image_crash_sink)
                        .clone()
                        .expect("launched crash sink was installed above"),
                ),
            )
            .map_err(ActivityThreadError::ContentProvider)?;
        let bridge = Arc::new(ActivityThreadContentProviderResolverBridge {
            dispatcher: Arc::downgrade(&dispatcher),
            handler: handler.handler().clone(),
            content_providers: Arc::downgrade(&content_providers.dependencies),
        });
        let resolver_authorities = NativeContentProviderResolverAuthorities { bridge };
        *lock_unpoisoned(&dispatcher.content_resolver_authorities) = Some(resolver_authorities.clone());
        // attach(false) has no ApplicationInfo/ContextImpl yet. The same routes
        // complete this Native envelope in handleBindApplication, not with a
        // process/platform target SDK substituted before AMS supplies LoadedApk.
        manager
            .r#attachApplication(&application_thread, start_seq_long)
            .map_err(ActivityThreadError::Attach)?;
        Ok(Self {
            receiver_graph_owner,
            main_looper,
            handler,
            dispatcher,
            process_state,
            _application_thread: application_thread,
            resolver_authorities,
        })
    }

    /// Last process state published by OomAdjuster to this application Runtime.
    pub fn process_state(&self) -> i32 {
        self.process_state.get()
    }

    /// Bound LoadedApk/Application Context view shared with component Contexts.
    pub fn application_context(&self) -> NativeApplicationContext {
        self.dispatcher.application_context.clone()
    }

    pub fn content_provider_resolver_authorities(
        &self,
    ) -> NativeContentProviderResolverAuthorities {
        self.resolver_authorities.clone()
    }

    /// Typed bindApplication carrier used by the AIDL integration after it unmarshals the
    /// mandatory D05 batch. It preserves normal main-queue ordering with every component event.
    pub fn enqueue_bind_application(&self, data: BindApplicationData) -> Result<(), String> {
        self.handler
            .send(
                ActivityThreadEvent::BindApplication(data),
                MessageOptions::default(),
            )
            .map_err(|error| format!("application main queue rejected bindApplication: {error}"))
    }

    /// Mirrors `ActivityManager.addPackageDependency` for a package loaded into this process.
    pub fn add_package_dependency(&self, package_name: &str) -> Result<(), String> {
        if package_name.is_empty() {
            return Err("package dependency cannot be empty".to_owned());
        }
        self.dispatcher
            .manager
            .require("addPackageDependency")
            .r#addPackageDependency(package_name)
            .map_err(|status| format!("addPackageDependency failed: {status:?}"))
    }

    /// Creates only the callback object. LoadedApk allocates its dispatcher when binding.
    pub fn service_connection(&self, callbacks: Arc<dyn NativeServiceConnectionCallbacks>)
        -> NativeServiceConnection { NativeServiceConnection::new(callbacks) }

    /// Context.startService/startForegroundService counterpart on the one ActivityManager owner.
    pub fn start_service(
        &self,
        request: StartServiceRequest,
    ) -> Result<Option<ComponentName>, String> {
        if request.calling_package.is_empty() {
            return Err("calling package cannot be empty".to_owned());
        }
        self.dispatcher.start_service(request)
            .map_err(|status| format!("startService failed: {status:?}"))
    }

    /// Context.stopService counterpart with Android's false/not-found result.
    pub fn stop_service(&self, request: StopServiceRequest) -> Result<bool, String> {
        if request.calling_package.is_empty() {
            return Err("calling package cannot be empty".to_owned());
        }
        let wire = WireServiceRequest {
            intent: intent_to_aidl(&request.intent),
            ownerPayload: Vec::new(),
            callingPackage: request.calling_package,
            callingFeatureId: None,
            userId: request.user_id,
            requireForeground: false,
        };
        let result = self
            .dispatcher
            .manager
            .require("stopService")
            .r#stopService(&wire)
            .map_err(|status| format!("stopService failed: {status:?}"))?;
        match result {
            value if value < 0 => Err(format!(
                "ActivityManager denied stopService for {:?}",
                request.intent.component
            )),
            0 => Ok(false),
            _ => Ok(true),
        }
    }

    /// Context.bindService uses the same LoadedApk cache as the system Context path.
    pub fn bind_service(&self, connection: &NativeServiceConnection, request: BindServiceRequest)
        -> Result<bool, String> {
        self.dispatcher.context_bind_service(&self.handler, connection, request)
    }

    /// Explicit Context.unbindService; dropping a callback handle does not unbind.
    pub fn unbind_service(&self, connection: &NativeServiceConnection) -> Result<(), String> {
        self.dispatcher.context_unbind_service(connection)
    }

    /// Context.updateServiceGroup counterpart for a currently bound ServiceConnection.
    pub fn update_service_group(
        &self,
        connection: &NativeServiceConnection,
        group: i32,
        importance: i32,
    ) -> Result<(), String> {
        self.dispatcher.context_update_service_group(connection, group, importance)
    }

    /// Creates and retains the app-side receiver dispatcher used by Context registration.
    pub fn broadcast_receiver(
        &self,
        receiver: Box<dyn NativeBroadcastReceiver>,
    ) -> NativeRegisteredReceiver {
        self.dispatcher.receiver_dispatcher(&self.dispatcher.application_context,
            &NativeBroadcastReceiverObject::new(receiver), self.handler.handler(),
            RegisteredReceiverDispatch::Main)
            .expect("new receiver object has no previous dispatcher to validate")
    }

    /// Context.registerReceiver counterpart. A null receiver performs only the sticky query.
    pub fn register_receiver(
        &self,
        receiver: Option<Box<dyn NativeBroadcastReceiver>>,
        registration: ReceiverRegistrationSpec,
    ) -> Result<(Option<NativeRegisteredReceiver>, Option<StickyBroadcast>), ContextReceiverError> {
        let receiver = receiver.map(|receiver| self.broadcast_receiver(receiver));
        let manager = self.dispatcher.manager.require("registerReceiver");
        let sticky = register_receiver_with_feature(&manager, self._application_thread.as_binder(),
            receiver.as_ref().map(NativeRegisteredReceiver::as_binder), registration)?;
        Ok((receiver, sticky))
    }

    /// Context sendBroadcast/sendOrderedBroadcast counterpart over the ActivityManager owner.
    pub fn send_broadcast(&self, request: SendBroadcastRequest) -> Result<i32, BroadcastSendError> {
        self.dispatcher.send_broadcast(request)
    }

    /// Enters the application process' unquittable main loop.
    pub fn run(&self) -> ! {
        let result = self.main_looper.run();
        // Looper termination never unwinds through this ->! function. Retire
        // the inward graph at this actual external owner exit before fatal.
        self.receiver_graph_owner.retire();
        match result {
            Ok(()) => fatal("ActivityThread.main", "main Looper unexpectedly exited"),
            Err(LooperError::CallbackFailed(failure)) => fatal_looper_callback("ActivityThread.main", failure),
            Err(error) => fatal("ActivityThread.main", error),
        }
    }
}

// Native-only retirement of the existing LoadedApk receiver graph. APP main
// holds its owner as a stack value. SystemServer additionally holds a separate
// lease on its main stack: the Arc-held wrapper's Drop is not its only trigger.
// Neither external trigger depends on Dispatcher/wrapper's last Arc::drop.
/// Native lifetime-only retirement of the original process receiver graph.
/// Held externally by the actual APP/SystemServer main owner; not Android
/// unregister, an onCreate rollback, or a substitute for H119 finalCleanup.
#[must_use = "retain at the original process-owner entry until its exit"]
pub struct ActivityThreadReceiverGraphOwner {
    dispatcher: Arc<ActivityThreadDispatcher>,
    retired: Arc<AtomicBool>,
}
impl ActivityThreadReceiverGraphOwner {
    fn new(dispatcher: &Arc<ActivityThreadDispatcher>) -> Self {
        Self { dispatcher: dispatcher.clone(), retired: Arc::new(AtomicBool::new(false)) }
    }
    /// Called only at the actual external process-owner exit, before its fatal
    /// tail if that tail does not unwind. Retained Args/calls/errors stay rooted.
    pub fn retire(&self) {
        if self.retired.swap(true, Ordering::AcqRel) { return; }
        self.dispatcher.application_context.release_inward_receiver_graph();
        let system = lock_unpoisoned(&self.dispatcher.system_context).clone();
        if let Some(context) = system { context.release_inward_receiver_graph(); }
        let contexts: Vec<_> = {
            let monitor = self.dispatcher.system_contexts.lock();
            let contexts = monitor.borrow().values().cloned().collect();
            contexts
        };
        for context in contexts { context.release_inward_receiver_graph(); }
        self.dispatcher.loaded_packages.release_inward_receiver_graphs();
        // No Android unregister, mForgotten write, onCreate rollback or change
        // to CURRENT. Actual Binder/accepted Args/call roots remain independent
        // and strong until their original complete release returns.
    }
}
impl Drop for ActivityThreadReceiverGraphOwner {
    fn drop(&mut self) { self.retire(); }
}

impl ActivityThreadDispatcher {
    fn send_broadcast(&self, request: SendBroadcastRequest) -> Result<i32, BroadcastSendError> {
        self.manager.send_broadcast(request)
    }
}

impl ActivityManagerConnection {
    fn send_broadcast(&self, request: SendBroadcastRequest) -> Result<i32, BroadcastSendError> {
        let temporary_allowlist_duration_millis = request.options.temporary_allowlist_duration_millis;
        let required_compat_change = request
            .options
            .required_compat_change
            .map(|(change_id, required_enabled)| {
                i64::try_from(change_id).map(|change_id| (change_id, required_enabled))
            })
            .transpose()
            .map_err(|_| BroadcastSendError::InvalidArgument("required compat change ID exceeds Android long".to_owned()))?
            .unwrap_or((-1, true));
        let app_op = match request.app_op {
            None => -1,
            Some(value) if value >= 0 => value,
            Some(value) => return Err(BroadcastSendError::InvalidArgument(format!("invalid negative broadcast AppOp {value}"))),
        };
        let wire = WireBroadcastRequest {
            callingPackage: request.calling_package,
            callingFeatureId: request.calling_feature_id,
            intent: intent_to_aidl(&request.intent),
            ownerPayload: request.owner_payload,
            resolvedType: request.resolved_type,
            requiredPermissions: request.required_permissions,
            excludedPermissions: request.excluded_permissions,
            excludedPackages: request.excluded_packages,
            appOp: app_op,
            options: WireBroadcastOptions {
                deliveryGroupPolicy: request.options.delivery_group_policy,
                deliveryGroupExtrasMerger: request.options.delivery_group_extras_merger.as_ref()
                    .map(|merger| merger.to_wire()).transpose()
                    .map_err(|error| BroadcastSendError::InvalidArgument(error.to_owned()))?,
                deliveryGroupMatchingNamespace: request.options.delivery_group_matching_namespace,
                deliveryGroupMatchingKey: request.options.delivery_group_matching_key,
                deferUntilActive: request.options.defer_until_active,
                urgent: request.options.urgent,
                interactive: request.options.interactive,
                temporaryAllowlistDurationMillis: temporary_allowlist_duration_millis,
                temporaryAllowlistType: request.options.temporary_allowlist_type,
                temporaryAllowlistReasonCode: request.options.temporary_allowlist_reason_code,
                temporaryAllowlistReason: request.options.temporary_allowlist_reason,
                alarmBroadcast: request.options.alarm_broadcast,
                hasBackgroundActivityLaunchAllowed: request.options.background_activity_launch_allowed.is_some(),
                backgroundActivityLaunchAllowed: request.options.background_activity_launch_allowed.unwrap_or(false),
                backgroundActivityLaunchAllowedByPermission: request.options.background_activity_launch_allowed_by_permission,
                minimumTargetSdk: request.options.minimum_target_sdk,
                maximumTargetSdk: request.options.maximum_target_sdk,
                requiredCompatChange: required_compat_change.0,
                requiredCompatChangeEnabled: required_compat_change.1,
            },
            resultTo: request.result_to,
            initialResult: broadcast_result_to_wire(&request.initial_result),
            ordered: request.ordered,
            sticky: request.sticky,
            userId: request.user_id,
            broadcastAllowList: request.broadcast_allow_list,
            timeoutExempt: request.timeout_exempt,
            shareIdentity: request.share_identity,
        };
        self.require("broadcastIntent")
            .r#broadcastIntent(&wire)
            .map_err(|status| {
                if status.exception_code() == binder::ExceptionCode::TRANSACTION_FAILED {
                    BroadcastSendError::RemoteFromSystemServer(Arc::new(status))
                } else { BroadcastSendError::Exception(Arc::new(status)) }
            })
    }

}

#[cfg(test)]
mod content_provider_tests {
    use super::*;

    const START_SEQ: u64 = 41;
    const PACKAGE_GENERATION: u64 = 7;
    const UID: u32 = 1_001_234;
    const USER_ID: u32 = 10;

    struct RecordingStartupPolicyLease {
        finished: Arc<AtomicBool>,
        fail_restore: bool,
    }

    impl NativeContentProviderStartupPolicyLease for RecordingStartupPolicyLease {
        fn finish(self: Box<Self>) -> Result<(), String> {
            self.finished.store(true, Ordering::Release);
            if self.fail_restore {
                Err("restore rejected".to_owned())
            } else {
                Ok(())
            }
        }
    }

    fn provider_info(
        package_name: &str,
        class_name: &str,
        process_name: &str,
        authority: &str,
        init_order: i32,
        multiprocess: bool,
    ) -> ContentProviderPublicationInfo {
        ContentProviderPublicationInfo {
            package_generation: PACKAGE_GENERATION,
            application_info: crate::native_content_adapter::ContentProviderApplicationInfo {
                native_libraries: crate::native_application_thread_client::native_library_paths::NativeLibraryNamespaceInfo{library_search_paths:vec!["/system/lib64".into()],data_dir:format!("/data/user/{USER_ID}/{package_name}"),target_sdk:34,..Default::default()},
                shared_uid: false,
                base_code_path: format!("/system/app/{package_name}/base.apk"),
                split_code_paths: BTreeMap::new(),
                data_dir: format!("/data/user/{USER_ID}/{package_name}"),
                credential_protected_data_dir: Some(format!("/data/user/{USER_ID}/{package_name}")),
                device_protected_data_dir: Some(format!("/data/user_de/{USER_ID}/{package_name}")),
                default_to_device_protected_storage: false,
            },
            loaded_package: None,
            package_name: package_name.to_owned(),
            class_name: class_name.to_owned(),
            process_name: process_name.to_owned(),
            split_name: None,
            attribution_tags: vec!["provider".to_owned()],
            declared_raw_authority: authority.to_owned(),
            declared_authority_segments: vec![authority.to_owned()],
            registered_authority: Some(authority.to_owned()),
            registered_authority_segments: vec![authority.to_owned()],
            user_id: USER_ID as i32,
            uid: UID,
            installed: true,
            hidden: false,
            stopped: false,
            instant_app: false,
            suspended: false,
            virtual_preload: false,
            component_manifest_enabled: true,
            component_effective_enabled: true,
            application_manifest_enabled: true,
            application_effective_enabled: true,
            exported: true,
            direct_boot_aware: true,
            visible_to_instant_apps: false,
            read_permission: None,
            write_permission: None,
            grant_uri_permissions: false,
            force_uri_permissions: false,
            uri_permission_patterns: Vec::new(),
            path_permissions: Vec::new(),
            multiprocess,
            init_order,
            provider_flags: 0,
            single_user: false,
            syncable: false,
            system_app: false,
            updated_system_app: false,
            safe_mode_eligible: true,
            target_sdk_version: 34,
            application_flags: 0,
            application_private_flags: 0,
            provider_meta_data: BTreeMap::new(),
            application_meta_data: BTreeMap::new(),
            process: crate::native_content_adapter::ContentProviderPublicationProcessSeed {
                package_name: package_name.to_owned(),
                process_name: process_name.to_owned(),
                uid: UID,
                user_id: USER_ID,
                runtime_path: "/system/bin/native-app/com.example".to_owned(),
                target_sdk_version: 34,
                persistent: false,
                debuggable: false,
                profileable_from_shell: false,
                system_app: false,
                gwp_asan_mode: -1,
                memtag_mode: -1,
                native_heap_zero_initialized: -1,
                denied_permissions: Vec::new(),
                se_info: "default:targetSdkVersion=34:complete".to_owned(),
            },
        }
    }

    fn bind_data(providers: Vec<ContentProviderPublicationInfo>) -> BindApplicationData {
        let storage = ApplicationStorageData {
            package_name: "com.example".to_owned(),
            uid: UID,
            user_id: USER_ID,
            package_generation: PACKAGE_GENERATION,
            storage_generation: 9,
            data_dir: PathBuf::from("/data/user/10/com.example"),
            credential_protected_data_dir: PathBuf::from("/data/user/10/com.example"),
            device_protected_data_dir: PathBuf::from("/data/user_de/10/com.example"),
            default_to_device_protected_storage: false,
            app_data_allowed: true,
            app_data_paths_verified: true,
            credential_encrypted_storage_unlocked: true,
            credential_protected_data_prepared: true,
            device_protected_data_prepared: true,
        };
        let bound_loaded_package = loaded_package::LoadedPackageFacts {
            package_name: storage.package_name.clone(),
            user_id: storage.user_id,
            uid: storage.uid,
            shared_uid: false,
            base_code_path: PathBuf::from("/system/app/com.example/base.apk"),
            split_code_paths: BTreeMap::new(),
            native_runtime_path: PathBuf::from("/system/bin/native-app/com.example"),
            package_generation: storage.package_generation,
            paths: ApplicationDataPaths::from_storage(&storage),
            storage: Some(storage.clone()),
        };
        BindApplicationData {
            #[cfg(target_os = "android")]
            serialized_system_font_map: None,
            content_capture_options: None,
            configuration: configuration_transport::BindConfiguration {
                configuration: crate::native_configuration::Configuration::default(),
                compatibility: crate::native_default_compatibility_info_client::CompatibilityInfo {
                    compatibility_flags: 4, application_density: 160,
                    application_scale: 1.0, application_inverted_scale: 1.0,
                },
            },
            application_info_flags: 0,
            application_on_back_invoked_callback_enabled: false,
            application_is_profileable: false,
            network_security: Default::default(),
            application_classes: ApplicationClassInfo::default(),
            process_name: "com.example".to_owned(),
            package_name: "com.example".to_owned(),
            uid: UID,
            user_id: USER_ID,
            target_sdk_version: 34,
            is_system_app: false,
            is_debuggable: true,
            disabled_compat_changes: Vec::new(),
            persistent: false,
            isolated: false,
            sdk_sandbox: false,
            restricted_backup_mode: false,
            storage,
            content_providers: ContentProviderBindBatch {
                process_generation: START_SEQ,
                package_generation: PACKAGE_GENERATION,
                providers,
            },
            permission_controller_binders: None,
            bound_loaded_package,
            bound_resource_assets: native_framework_resources::PackageResourcesAssetFacts::new(
                "com.example".to_owned(), USER_ID, PACKAGE_GENERATION,
                Some(PathBuf::from("/system/app/com.example/base.apk")),
                Vec::new(), Vec::new(), Vec::new()).unwrap(),
            bound_base_configuration_split_indices: None,
            bound_application_info: context::EmbeddedResourceApplicationInfo {
                package_name: "com.example".to_owned(), uid: UID as i32,
                target_sdk: 34, debuggable: true, create_timestamp: 100,
                package_generation: PACKAGE_GENERATION as i64,
                data_dir: Some("/data/user/10/com.example".to_owned()),
                credential_protected_data_dir: Some("/data/user/10/com.example".to_owned()),
                device_protected_data_dir: Some("/data/user_de/10/com.example".to_owned()),
                default_to_device_protected_storage: false,
                base_resource_path: "/system/app/com.example/base.apk".to_owned(),
                source_directory: Some("/system/app/com.example/base.apk".to_owned()),
                split_resource_paths: Vec::new(), shared_library_files: Vec::new(),
                overlay_paths: None, base_configuration_splits: None,
            },
            bound_code: NativeAppImageIdentity {
                native_libraries: Arc::new(crate::native_application_thread_client::native_library_paths::NativeLibraryNamespaceInfo{
                    library_search_paths:vec!["/system/lib64".into()],data_dir:format!("/data/user/{USER_ID}/com.example"),target_sdk:34,..Default::default()}),
                namespace_own_package:true,
                package_name: "com.example".to_owned(),
                user_id: USER_ID,
                uid: UID,
                package_generation: PACKAGE_GENERATION,
                selected_isa: "x86_64".to_owned(),
                canonical_image_path: PathBuf::from("/system/lib64/native-app/com.example.so"),
                image_id: [7; crate::native_application_thread_client::NATIVE_APP_IMAGE_ID_SIZE],
            },
        }
    }

    fn bind_data_to_wire(data: &BindApplicationData) -> WireBindApplicationData {
        let mut wire = WireBindApplicationData::default();
        wire.boundPackageNativeLibraries=data.bound_code.native_libraries.to_wire();
        wire.configuration = configuration_transport::
            configuration_to_aidl(&data.configuration.configuration).unwrap();
        wire.compatibilityInfo = configuration_transport::
            compatibility_to_aidl(&data.configuration.compatibility);
        wire.applicationInfoFlags = data.application_info_flags as i32;
        wire.applicationOnBackInvokedCallbackEnabled = data.application_on_back_invoked_callback_enabled;
        wire.applicationProfileable = data.application_is_profileable;
        wire.applicationClasses = data.application_classes.to_aidl();
        wire.networkSecurity = native_application_thread_aidl::aidl::android::app::nativeactivitythread::NativeNetworkSecurityConfigInfo::NativeNetworkSecurityConfigInfo {
            flags: data.network_security.flags as i32, privateFlags: data.network_security.private_flags as i32,
            targetSdk: data.network_security.target_sdk, configResource: data.network_security.config_resource as i32,
            instantApp: data.network_security.instant_app, processName: data.network_security.process_name.clone(),
        };
        wire.processName = data.process_name.clone();
        wire.packageName = data.package_name.clone();
        wire.uid = i32::try_from(data.uid).unwrap();
        wire.userId = i32::try_from(data.user_id).unwrap();
        wire.targetSdkVersion = data.target_sdk_version;
        wire.boundPackageApplicationFlagsPresenceVersion =
            crate::native_application_thread_client::BOUND_PACKAGE_APPLICATION_FLAGS_PRESENT_V2;
        wire.boundPackageIsSystemApp = data.is_system_app;
        wire.boundPackageIsDebuggable = data.is_debuggable;
        wire.disabledCompatChanges = data.disabled_compat_changes.clone();
        wire.persistent = data.persistent;
        wire.isolated = data.isolated;
        wire.sdkSandbox = data.sdk_sandbox;
        wire.restrictedBackupMode = data.restricted_backup_mode;
        wire.crashRuntimePresenceVersion = 1;
        wire.instrumentationMode = 0;
        wire.profilerMode = 0;
        wire.storageData = WireApplicationStorageData {
            packageName: data.storage.package_name.clone(),
            uid: i32::try_from(data.storage.uid).unwrap(),
            userId: i32::try_from(data.storage.user_id).unwrap(),
            packageGeneration: i64::try_from(data.storage.package_generation).unwrap(),
            storageGeneration: i64::try_from(data.storage.storage_generation).unwrap(),
            dataDir: data.storage.data_dir.to_string_lossy().into_owned(),
            credentialProtectedDataDir: data
                .storage
                .credential_protected_data_dir
                .to_string_lossy()
                .into_owned(),
            deviceProtectedDataDir: data
                .storage
                .device_protected_data_dir
                .to_string_lossy()
                .into_owned(),
            defaultToDeviceProtectedStorage: data.storage.default_to_device_protected_storage,
            appDataAllowed: data.storage.app_data_allowed,
            appDataPathsVerified: data.storage.app_data_paths_verified,
            credentialEncryptedStorageUnlocked: data.storage.credential_encrypted_storage_unlocked,
            credentialProtectedDataPrepared: data.storage.credential_protected_data_prepared,
            deviceProtectedDataPrepared: data.storage.device_protected_data_prepared,
        };
        wire.boundPackageGeneration =
            i64::try_from(data.bound_loaded_package.package_generation).unwrap();
        wire.boundPackageUid = i32::try_from(data.uid).unwrap();
        wire.boundPackageSharedUid = data.bound_loaded_package.shared_uid;
        wire.boundPackageBaseCodePath = data
            .bound_loaded_package
            .base_code_path
            .to_string_lossy()
            .into_owned();
        wire.boundPackageResourcesPresenceVersion = 2;
        wire.boundPackageBaseResourcePath = data.bound_resource_assets.base_apk()
            .unwrap().to_string_lossy().into_owned();
        wire.boundPackageSplitResourcePaths = data.bound_resource_assets.split_apks().iter()
            .map(|path| path.to_string_lossy().into_owned()).collect();
        wire.boundPackageSharedLibraryResourcePaths = data.bound_resource_assets.shared_library_apks().iter()
            .map(|path| path.to_string_lossy().into_owned()).collect();
        wire.boundPackageOverlayPaths = data.bound_resource_assets.overlay_paths().iter()
            .map(|path| path.to_string_lossy().into_owned()).collect();
        wire.boundPackageOverlayPathsPresent = data.bound_application_info.overlay_paths.is_some();
        wire.boundPackageApplicationInfoCreateTimestamp =
            data.bound_application_info.create_timestamp;
        wire.boundPackageHasBaseConfigurationSplits = data.bound_base_configuration_split_indices.is_some();
        wire.boundPackageBaseConfigurationSplitIndices = data.bound_base_configuration_split_indices
            .as_ref().map(|indices| indices.iter().map(|index| *index as i32).collect())
            .unwrap_or_default();
        wire.boundPackageSplitNames = data
            .bound_loaded_package
            .split_code_paths
            .keys()
            .cloned()
            .collect();
        wire.boundPackageSplitCodePaths = data
            .bound_loaded_package
            .split_code_paths
            .values()
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        wire.boundPackageNativeRuntimePath = data
            .bound_loaded_package
            .native_runtime_path
            .to_string_lossy()
            .into_owned();
        let image = &data.bound_code;
        wire.boundPackageSelectedIsa = image.selected_isa.clone();
        wire.boundPackageNativeImagePath =
            image.canonical_image_path.to_string_lossy().into_owned();
        wire.boundPackageNativeImageId = image.image_id.to_vec();
        crate::native_application_thread_client::attach_provider_bind_batch_to_aidl(
            &mut wire,
            data.content_providers.process_generation,
            &crate::native_application_thread_client::ContentProviderBindBatchCarrier {
                process_generation: data.content_providers.process_generation,
                package_generation: data.content_providers.package_generation,
                providers: data.content_providers.providers.clone(),
            },
            &NativeContentProviderInfoWireCodec::new(),
        )
        .unwrap();
        wire
    }

    #[test]
    fn bind_batch_requires_exact_generation_and_stable_descending_init_order() {
        let first = provider_info(
            "com.example",
            "com.example.First",
            "com.example",
            "example.first",
            100,
            false,
        );
        let second = provider_info(
            "com.example",
            "com.example.Second",
            "com.example",
            "example.second",
            10,
            false,
        );
        let data = bind_data(vec![first.clone(), second.clone()]);
        assert!(validate_content_provider_bind_batch(START_SEQ, &data).is_ok());

        let ascending = bind_data(vec![second, first]);
        assert!(validate_content_provider_bind_batch(START_SEQ, &ascending).is_err());
        assert!(validate_content_provider_bind_batch(START_SEQ + 1, &data).is_err());
    }

    #[test]
    fn bind_batch_rejects_duplicate_component_and_isolated_provider_hosting() {
        let provider = provider_info(
            "com.example",
            "com.example.Provider",
            "com.example",
            "example.one",
            10,
            false,
        );
        let mut alias = provider.clone();
        alias.registered_authority = Some("example.two".to_owned());
        alias.registered_authority_segments = vec!["example.two".to_owned()];
        let duplicate = bind_data(vec![provider.clone(), alias]);
        assert!(validate_content_provider_bind_batch(START_SEQ, &duplicate).is_err());

        let mut isolated = bind_data(vec![provider]);
        isolated.isolated = true;
        assert!(validate_content_provider_bind_batch(START_SEQ, &isolated).is_err());
    }

    #[test]
    fn local_acquire_checks_user_authority_generation_and_can_run_here() {
        let bound = bind_data(Vec::new());
        let info = provider_info(
            "com.example",
            "com.example.Provider",
            "com.example",
            "example.provider",
            0,
            false,
        );
        let local = LocalContentProviderAcquireResult {
            process_generation: START_SEQ,
            package_generation: PACKAGE_GENERATION,
            info,
        };
        assert!(validate_local_content_provider_acquire(
            START_SEQ,
            &bound,
            "example.provider",
            USER_ID as i32,
            &local,
        )
        .is_ok());
        assert!(validate_local_content_provider_acquire(
            START_SEQ + 1,
            &bound,
            "example.provider",
            USER_ID as i32,
            &local,
        )
        .is_err());
        assert!(validate_local_content_provider_acquire(
            START_SEQ,
            &bound,
            "wrong.authority",
            USER_ID as i32,
            &local,
        )
        .is_err());
        assert!(validate_local_content_provider_acquire(
            START_SEQ,
            &bound,
            "example.provider",
            USER_ID as i32 + 1,
            &local,
        )
        .is_err());
    }

    #[test]
    fn local_multiprocess_shared_uid_package_may_run_here_but_single_process_may_not() {
        let bound = bind_data(Vec::new());
        let shared = provider_info(
            "com.shared",
            "com.shared.Provider",
            "com.shared:provider",
            "shared.provider",
            0,
            true,
        );
        let mut local = LocalContentProviderAcquireResult {
            process_generation: START_SEQ,
            package_generation: PACKAGE_GENERATION,
            info: shared,
        };
        assert!(validate_local_content_provider_acquire(
            START_SEQ,
            &bound,
            "shared.provider",
            USER_ID as i32,
            &local,
        )
        .is_ok());

        local.info.multiprocess = false;
        assert!(validate_local_content_provider_acquire(
            START_SEQ,
            &bound,
            "shared.provider",
            USER_ID as i32,
            &local,
        )
        .is_err());
    }

    #[test]
    fn local_single_user_provider_accepts_ams_user_zero_remap() {
        let mut bound = bind_data(Vec::new());
        bound.process_name = "system".to_owned();
        bound.package_name = "android".to_owned();
        bound.uid = 1_000;
        bound.user_id = 0;
        bound.persistent = true;
        bound.storage.package_name = "android".to_owned();
        bound.storage.uid = 1_000;
        bound.storage.user_id = 0;

        let mut info = provider_info(
            "android",
            "android.provider.SystemProvider",
            "system",
            "system.provider",
            0,
            false,
        );
        info.uid = 1_000;
        info.user_id = 0;
        info.single_user = true;
        info.provider_flags |= 0x4000_0000;
        info.process.uid = 1_000;
        info.process.user_id = 0;
        info.process.persistent = true;
        let local = LocalContentProviderAcquireResult {
            process_generation: START_SEQ,
            package_generation: PACKAGE_GENERATION,
            info,
        };
        assert!(validate_local_content_provider_acquire(
            START_SEQ,
            &bound,
            "system.provider",
            10,
            &local,
        )
        .is_ok());
    }

    #[test]
    fn legacy_bind_wire_fails_closed_without_provider_batch() {
        let error = bind_application_from_wire(
            &WireBindApplicationData::default(),
            START_SEQ,
            &NativeContentProviderInfoWireCodec::new(),
        )
        .unwrap_err();
        assert!(error.to_string().contains("mandatory generation-bound ContentProviderBindBatch"));
    }

    #[test]
    fn bind_wire_decodes_complete_ordered_provider_batch() {
        let mut data = bind_data(vec![
            provider_info(
                "com.example",
                "com.example.First",
                "com.example",
                "example.first",
                100,
                false,
            ),
            provider_info(
                "com.example",
                "com.example.Second",
                "com.example",
                "example.second",
                10,
                false,
            ),
        ]);
        data.application_on_back_invoked_callback_enabled = true;
        data.application_is_profileable = true;
        let wire = bind_data_to_wire(&data);
        assert!(wire.applicationOnBackInvokedCallbackEnabled);
        assert_eq!(
            bind_application_from_wire(
                &wire,
                START_SEQ,
                &NativeContentProviderInfoWireCodec::new(),
            )
            .unwrap(),
            data
        );
    }

    #[test]
    fn bind_wire_generation_and_codec_errors_remain_fail_closed() {
        let data = bind_data(vec![provider_info(
            "com.example",
            "com.example.Provider",
            "com.example",
            "example.provider",
            0,
            false,
        )]);
        let mut wire = bind_data_to_wire(&data);
        wire.providerBatch.processGeneration += 1;
        assert!(bind_application_from_wire(
            &wire,
            START_SEQ,
            &NativeContentProviderInfoWireCodec::new(),
        )
        .unwrap_err()
        .contains("does not match bind startSeq"));

        wire = bind_data_to_wire(&data);
        wire.providerBatch.packageGeneration += 1;
        assert!(bind_application_from_wire(
            &wire,
            START_SEQ,
            &NativeContentProviderInfoWireCodec::new(),
        )
        .unwrap_err()
        .contains("does not match storage snapshot"));

        wire = bind_data_to_wire(&data);
        wire.providerBatch.processGeneration = 0;
        assert!(bind_application_from_wire(
            &wire,
            START_SEQ,
            &NativeContentProviderInfoWireCodec::new(),
        )
        .unwrap_err()
        .contains("process generation 0 is invalid"));

        wire = bind_data_to_wire(&data);
        wire.providerBatchPresenceVersion = 9;
        assert!(bind_application_from_wire(
            &wire,
            START_SEQ,
            &NativeContentProviderInfoWireCodec::new(),
        )
        .unwrap_err()
        .contains("unsupported provider batch presence/version 9"));

        wire = bind_data_to_wire(&data);
        wire.providerBatch.providers[0].className.clear();
        assert!(bind_application_from_wire(
            &wire,
            START_SEQ,
            &NativeContentProviderInfoWireCodec::new(),
        )
        .unwrap_err()
        .contains("ordered index 0"));
    }

    #[test]
    fn bind_startup_policy_is_restored_after_provider_failure() {
        let finished = Arc::new(AtomicBool::new(false));
        let result = ActivityThreadDispatcher::finish_provider_startup_policy(
            Box::new(RecordingStartupPolicyLease {
                finished: Arc::clone(&finished),
                fail_restore: false,
            }),
            Err("attachInfo failed".to_owned().into()),
        );
        assert_eq!(result.unwrap_err().to_string(), "NativeBoundary: attachInfo failed");
        assert!(finished.load(Ordering::Acquire));

        let combined = ActivityThreadDispatcher::finish_provider_startup_policy(
            Box::new(RecordingStartupPolicyLease {
                finished,
                fail_restore: true,
            }),
            Err("onCreate failed".to_owned().into()),
        )
        .unwrap_err().to_string();
        assert!(combined.contains("onCreate failed"));
        assert!(combined.contains("restore rejected"));
    }
}
