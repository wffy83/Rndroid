// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/AppErrors.java
// Copyright (C) 2016 The Android Open Source Project

//! Android 14 AppErrors/AnrHelper process-error owner.
//!
//! Component owners enqueue only a typed error. Remote crashes are delivered through the app's
//! application-thread Binder and therefore execute on its main Looper. ANR collection is serialized
//! by the on-demand `AnrConsumer` thread; the queued original Record PID is checked once before processing.

#![allow(missing_docs)]

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::broadcast::{BroadcastAnrSource, BroadcastReceiverTimeout};
use super::process::{
    ProcessListAuthority, ProcessListManagedCrashExitClassification,
    ProcessListManagedCrashReceipt, ProcessListNativeCrashReceipt, ProcessSnapshot,
    ProcessAnrReference, ProcessAnrFields,
};
use super::services::{ActiveServicesAuthority, ServiceAnrSource};
use binder::SpIBinder;
use native_framework::native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_framework::native_handler_runtime::{CallbackFailure, Handler, MessageOptions, TypedEventDispatcher, TypedHandler};
use native_framework::native_intent::{ComponentName, Intent};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
#[cfg(native_services_image)]
pub(crate) use native_framework::native_thread_pool_executor::RustThreadPool as AnrExecutor;
#[cfg(native_services_image)]
use native_framework::native_thread_pool_executor::{CoreTimeoutOutcome, RunnableTask, RustThreadFactory};
#[cfg(native_services_image)]
use native_future_task_abi::RustCallable;
#[cfg(not(native_services_image))]
pub(crate) use native_thread_pool_executor_client::FixedThreadPool as AnrExecutor;
#[cfg(not(native_services_image))]
use native_thread_pool_executor_client::{ThreadFactory, FactoryOutcome, Task};
#[cfg(native_services_image)]
use native_framework::native_future_task::{Completion, FutureTask, Value};
#[cfg(not(native_services_image))]
use native_future_task_client::{Callable, Completion, Done, FutureTask, Value};
use native_file_path_client::FilePath;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, RwLock, Weak};

// Preserve unavailable Native dependencies as failures, never as a process-kill policy.
// These diagnostics do not claim an original Java exception class or captured stack.
fn anr_unavailable(message: impl Into<String>) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message.into()))
}
#[cfg(target_os = "android")]
fn note_anr_ui_action(action:i32)->Result<(),CallbackFailure> {
    let mut entry=native_framework::native_metrics_logger_client::LogMaker::new(317);
    entry.set_type(4).set_subtype(action);
    native_framework::native_metrics_logger_client::MetricsLogger::action(&mut entry)
        .map_err(|error|unsafe{CallbackFailure::from_uncaught(
            native_framework::native_metrics_logger_client::into_uncaught(error))})
}

// API: M:java.lang.Thread#run()
#[cfg(not(native_services_image))]
unsafe extern "C" fn release_anr_run(context: *mut std::ffi::c_void) {
    drop(Box::from_raw(context.cast::<Arc<AppErrorsInner>>()));
}

// API: M:java.lang.Thread#run()
#[cfg(not(native_services_image))]
unsafe extern "C" fn run_anr(context: *mut std::ffi::c_void, _: *const std::ffi::c_void)
    -> native_thread_client::UncaughtFailure {
    match AppErrorsInner::consume_anrs(&*context.cast::<Arc<AppErrorsInner>>()) {
        Ok(()) => native_thread_client::UncaughtFailure::success(),
        Err(error) => anr_uncaught_failure(error),
    }
}
#[cfg(native_services_image)]
struct AnrConsumer(Arc<AppErrorsInner>);

#[cfg(native_services_image)]
impl native_thread_client::RustRun for AnrConsumer {
    unsafe fn run(&self, _: *const std::ffi::c_void) -> native_thread_client::UncaughtFailure {
        match AppErrorsInner::consume_anrs(&self.0) {
            Ok(()) => native_thread_client::UncaughtFailure::success(),
            Err(error) => anr_uncaught_failure(error),
        }
    }
}

/// Shared original AMS worker uncaught boundary, preserving a producer Throwable when present.
pub fn anr_uncaught_failure(error: CallbackFailure) -> native_thread_client::UncaughtFailure {
            if let Some(original) = error.uncaught() { return original; }
            native_thread_client::UncaughtFailure {
                error: native_thread_client::Failure {
                    payload: Box::into_raw(Box::new(error)).cast(),
                    destroy: Some(release_anr_error), describe: Some(describe_anr_error),
                },
                thread_death: false, print_stack: Some(print_anr_error),
                readout: native_throwable_print_abi::BorrowedException::UNAVAILABLE,
            }

}
// API: M:java.lang.Thread#run()
unsafe extern "C" fn release_anr_error(context: *mut std::ffi::c_void) {
    drop(Box::from_raw(context.cast::<CallbackFailure>()));
}
// API: M:java.lang.Thread#run()
unsafe extern "C" fn describe_anr_error(context: *const std::ffi::c_void,
    output: *mut std::ffi::c_void,
    emit: unsafe extern "C" fn(*mut std::ffi::c_void, *const u8, usize)) {
    let text = (*context.cast::<CallbackFailure>()).to_string();
    emit(output, text.as_ptr(), text.len());
}
// API: M:java.lang.Thread#run()
unsafe extern "C" fn print_anr_error(_: *const std::ffi::c_void,
    _: *const native_throwable_print_abi::PrintStreamOrWriter)
    -> native_throwable_print_abi::CallResult {
    native_throwable_print_abi::CallResult::FormatCode(
        native_throwable_print_abi::FormatCode::UnsupportedReadout)
}

pub const FOREGROUND_SERVICE_DID_NOT_START_EXCEPTION_TYPE: i32 = 1;
pub const CANNOT_POST_FOREGROUND_SERVICE_NOTIFICATION_EXCEPTION_TYPE: i32 = 2;
const FORCE_CRASH_DELAY_MILLIS: u64 = 5_000;
const PER_USER_RANGE: u32 = 100_000;
const PER_USER_RANGE_I32: i32 = 100_000;
const USER_ALL: i32 = -1;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ApplicationErrorCallError {
    DeadObject(String),
    Remote(String),
}

impl fmt::Display for ApplicationErrorCallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DeadObject(message) | Self::Remote(message) => formatter.write_str(message),
        }
    }
}

pub trait ApplicationErrorTransport: Send + Sync + 'static {
    fn schedule_crash(
        &self,
        application_thread: &SpIBinder,
        message: &str,
        exception_type: i32,
        owner_payload: &[u8],
    ) -> Result<(), ApplicationErrorCallError>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AnrKind {
    InputDispatching,
    JobService,
    ExecutingService,
    ShortForegroundService,
    BroadcastReceiver,
    ContentProvider,
}

/// Original owner-specific timeout subject carried through AppErrors without manufacturing a
/// component for registered receivers or collapsing a broadcast Intent into a service name.
#[derive(Clone, Debug)]
pub enum AnrSubject {
    /// Actual input-dispatch caller fields retained by the same AnrRecord.
    InputDispatching(InputAnrContext),
    /// SAME original TimeoutRecord, including the timestamp taken before AMS.
    JobService(Arc<native_framework::native_timeout_record::TimeoutRecord>),
    Service(ComponentName),
    ContentProvider(String),
    BroadcastReceiver {
        intent: Box<Intent>,
        receiver_package: String,
        receiver_class: Option<String>,
    },
}

/// Original AnrHelper's input-dispatch arguments. Nulls from other callers stay null.
#[derive(Clone, Debug)]
pub struct InputAnrContext {
    pub activity: Option<String>,
    pub application_info: Option<native_framework::native_application_info_client::ApplicationInfoReference>,
    pub parent_activity: Option<String>,
    pub parent_process: Option<ProcessAnrReference>,
    pub above_system: bool,
    pub continuous: bool,
}

#[derive(Clone)]
pub struct AnrReport {
    pub process: ProcessAnrFields,
    pub process_root: ProcessAnrReference,
    pub subject: AnrSubject,
    pub kind: AnrKind,
    pub reason: Vec<u16>,
    pub timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>,
    pub collection: AnrTraceResult,
    pub cpu_update: Option<FutureTask>,
    pub anr_time: i64,
    pub error_id: Option<String>,
    /// Original AnrHelper ten-second queue-expiry decision, not a readiness gate.
    pub only_dump_self: bool,
    /// Original pre-collection predicate; policy re-evaluates it after collection.
    pub silent_at_collection: bool,
    /// Same selected AnrController and its SECOND delay read before PSI/stack collection.
    pub controller: Option<Arc<dyn native_framework::native_activity_manager_internal_client::AnrController>>,
    pub dialog_delay_ms: i64,
    /// Original frozen-field read before AnrController/PSI/stack callbacks.
    pub frozen_at_report_header: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AnrAction {
    /// Error UI/controller retained the process while the user or debugger decides.
    Wait,
    /// AppErrors must perform the normal ANR process kill and death cleanup.
    Kill,
}

impl AnrReport {
    pub fn input_context(&self) -> Option<&InputAnrContext> {
        match &self.subject { AnrSubject::InputDispatching(context) => Some(context), _ => None }
    }
}

/// D04/controller boundary for the final ANR action after D03 owns detection and collection.
pub trait AnrPolicySource: Send + Sync + 'static {
    /// ATMS's original list selection, outside the AMS monitor.
    fn anr_controller(&self, info: Option<&native_framework::native_application_info_client::ApplicationInfoReference>)
        -> Result<Option<Arc<dyn native_framework::native_activity_manager_internal_client::AnrController>>, CallbackFailure>;
    /// WPC's original early controller call, before taking AMS's monitor.
    fn app_early_not_responding(&self, root: &ProcessAnrReference, reason: &[u16])
        -> Result<(), CallbackFailure>;
    /// Reads the same ATMS shutdown flag while the caller owns AMS's monitor.
    fn is_shutting_down(&self) -> Result<bool, CallbackFailure>;
    /// Original current Settings/ProcessRecord predicate; callers must not reuse a
    /// pre-dump value for the post-dump silent-kill decision.
    fn is_silent_anr(&self, root: &ProcessAnrReference) -> Result<bool, CallbackFailure>;
    fn start_cpu_update(&self, executor: &AnrExecutor, latency: Arc<native_framework::native_timeout_record::AnrLatencyTracker>) -> Result<Option<FutureTask>, CallbackFailure>;
    fn anr_marked(&self, process: &ProcessAnrFields, reason: &[u16]) -> Result<Option<String>, CallbackFailure>;
    fn on_anr(&self, report: &AnrReport) -> Result<AnrAction, CallbackFailure>;
    /// Outward captures retain the SAME AMS, not the policy's inward weak member.
    #[cfg(target_os = "android")]
    fn original_service_root(&self) -> Result<Arc<dyn Send + Sync>,CallbackFailure>;
    #[cfg(target_os = "android")]
    fn ensure_boot_completed(&self) -> Result<(),CallbackFailure>;
    #[cfg(target_os = "android")]
    fn can_show_error_dialogs(&self) -> Result<bool,CallbackFailure>;
    #[cfg(target_os = "android")]
    fn show_background_anr_for_current_user(&self) -> Result<bool,CallbackFailure>;
    #[cfg(target_os = "android")]
    fn error_dialog_ui_context(&self) -> native_framework::native_context_impl::NativeApplicationContext;
    #[cfg(all(target_os = "android", native_services_image))]
    fn error_dialog_window_manager(&self) -> Option<Arc<crate::window_manager::window_manager_local_service::WindowManagerInternal>>;
    #[cfg(target_os = "android")]
    fn note_anr_package_failure(&self, packages: Vec<(String,i64)>) -> Result<(),CallbackFailure>;
    #[cfg(target_os = "android")]
    fn schedule_anr_service_timeout(&self, process: &ProcessAnrReference) -> Result<(),CallbackFailure>;
    #[cfg(target_os = "android")]
    fn current_profile_ids(&self) -> Result<Vec<i32>,CallbackFailure>;
    #[cfg(target_os = "android")]
    fn error_report_receiver(&self, package:&str, flags:i32)
        -> Result<Option<native_framework::native_intent::component_reference::ComponentReference>,CallbackFailure>;
    #[cfg(target_os = "android")]
    fn on_application_problem(&self, process:&ProcessAnrReference) -> Result<(),CallbackFailure>;
    #[cfg(target_os="android")]
    fn minimum_crash_interval(&self)->Result<i64,CallbackFailure>;
    #[cfg(target_os="android")]
    fn crash_count_reset_interval(&self)->Result<i64,CallbackFailure>;
    #[cfg(target_os="android")]
    fn crash_count_limit(&self)->Result<i32,CallbackFailure>;
    #[cfg(target_os="android")]
    fn increment_service_crash_count(&self,process:&ProcessAnrReference,now:i64)->Result<bool,CallbackFailure>;
    #[cfg(target_os="android")]
    fn resume_top_activities_after_crash(&self)->Result<(),CallbackFailure>;
    #[cfg(target_os="android")]
    fn restrict_buggy_app_after_crash(&self,process:&ProcessAnrReference)->Result<(),CallbackFailure>;

}

/// Original StackTracesDumpHelper inputs retained by AnrConsumer. These PID lists
/// are the original per-invocation selection, not a second process authority.
pub struct AnrTraceRequest<'a> {
    /// Executed once after CriticalEventLog.logAnr and before the original PSI read.
    pub prepare_report_before_psi: &'a dyn Fn() -> Result<(), CallbackFailure>,
    pub process: &'a ProcessAnrFields,
    pub root: &'a ProcessAnrReference,
    pub reason: &'a [u16],
    pub first_pids: &'a [i32],
    pub last_pids: &'a BTreeSet<i32>,
    pub silent: bool,
    pub only_dump_self: bool,
    pub anr_time: i64,
    pub latency: &'a Arc<native_framework::native_timeout_record::AnrLatencyTracker>,
}
#[derive(Clone)]
pub struct AnrTraceResult {
    pub trace: Option<FilePath>,
    pub first_pid_end: i64,
    pub creation_exception: String,
    pub report: String,
    pub critical_events: String,
    pub cpu: Arc<native_framework::native_process_cpu_tracker_client::ProcessCpuTracker>,
}
/// Stack collection boundary. The implementation runs only on AnrConsumer, never AMS Handler.
pub trait AnrTraceSource: Send + Sync + 'static {
    fn predump(&self, process: &ProcessAnrFields, latency: &Arc<native_framework::native_timeout_record::AnrLatencyTracker>) -> Result<Option<FilePath>, CallbackFailure>;
    fn collect(&self, request: &AnrTraceRequest<'_>, executor: &AnrExecutor,
        first_pid_dump: &FutureTask) -> Result<AnrTraceResult, CallbackFailure>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AppErrorsDiagnostic {
    DuplicateAnr {
        pid: i32,
    },
    StaleAnr {
        pid: i32,
    },
    AnrConsumerStartFailed {
        message: String,
    },
    TraceCollectionFailed {
        pid: i32,
        message: String,
    },
    AnrPolicyUnavailable {
        pid: i32,
    },
    AnrPolicyFailed {
        pid: i32,
        message: String,
    },
    ScheduleCrashFailed {
        pid: i32,
        message: String,
    },
    ForcedCrashQueueClosed {
        pid: i32,
    },
    ManagedCrashUnavailable {
        process_name: String,
    },
    NativeCrashUnavailable {
        process_name: String,
        message: String,
    },
    RestartTaskFailed {
        task_id: i32,
        message: String,
    },
}

/// Binder caller captured by the IActivityManager bridge before AppErrors clears identity.
/// Actual managed-crash report failure. Native unpaired diagnostics stay Native;
/// original Android failures retain their same carrier to the Binder owner.
#[derive(Debug)]
pub enum AppErrorsManagedCrashError{Native(String),Original(CallbackFailure)}
impl From<String> for AppErrorsManagedCrashError{fn from(value:String)->Self{Self::Native(value)}}
impl From<CallbackFailure> for AppErrorsManagedCrashError{fn from(value:CallbackFailure)->Self{Self::Original(value)}}
impl std::fmt::Display for AppErrorsManagedCrashError{fn fmt(&self,out:&mut std::fmt::Formatter<'_>)->std::fmt::Result{
    match self{Self::Native(value)=>out.write_str(value),Self::Original(value)=>value.fmt(out)}
}}
impl std::error::Error for AppErrorsManagedCrashError{}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppErrorsManagedCrashCaller {
    pub pid: i32,
    pub uid: u32,
}

/// The three API-34 CrashInfo fields consumed by `AppErrors.crashApplication` itself.
///
/// AMS crash event/stats/DropBox logging owns the remaining ParcelableCrashInfo fields and must
/// run before entering this AppErrors boundary, while the inbound Binder identity is still live.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppErrorsManagedCrashInfo {
    pub exception_class_name: Option<String>,
    pub exception_message: Option<String>,
    pub stack_trace: Option<String>,
}

/// The exact `CrashInfo` subset consumed by AppErrors for a non-recoverable debuggerd report.
///
/// This is intentionally distinct from the transaction-13 carrier: NativeCrashListener reaches
/// AppErrors through AMS's local `handleApplicationCrashInner("native_crash", ...)` call and
/// retains its opaque ProcessList native-crash receipt throughout the handoff.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppErrorsNativeCrashInfo {
    pub exception_class_name: Option<String>,
    pub exception_message: Option<String>,
    pub stack_trace: Option<String>,
}

/// The exact current ProcessRecord facts AppErrors needs after ProcessList revalidates a
/// non-recoverable native-crash receipt.
///
/// This carrier is concrete and generation-bound, not an injectable source or ProcessSnapshot.
/// Only the ProcessList module can construct it, and it must embed the fresh opaque receipt used
/// by every later ProcessList mutation. Instrumentation, WPC/Broadcast, PackageWatchdog and D04
/// facts are deliberately absent because ProcessList does not own them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppErrorsNativeCrashProcessFacts {
    receipt: ProcessListNativeCrashReceipt,
    process_name: String,
    pid: i32,
    uid: u32,
    package_uid: u32,
    user_id: u32,
    package_name: String,
    package_names: Vec<String>,
    isolated: bool,
    persistent: bool,
}

impl AppErrorsNativeCrashProcessFacts {
    #[allow(clippy::too_many_arguments, dead_code)]
    pub(crate) fn from_process_list(
        receipt: ProcessListNativeCrashReceipt,
        process_name: String,
        pid: i32,
        uid: u32,
        package_uid: u32,
        user_id: u32,
        package_name: String,
        package_names: Vec<String>,
        isolated: bool,
        persistent: bool,
    ) -> Self {
        Self {
            receipt,
            process_name,
            pid,
            uid,
            package_uid,
            user_id,
            package_name,
            package_names,
            isolated,
            persistent,
        }
    }

    pub fn receipt(&self) -> &ProcessListNativeCrashReceipt {
        &self.receipt
    }

    pub fn process_name(&self) -> &str {
        &self.process_name
    }

    pub fn pid(&self) -> i32 {
        self.pid
    }

    pub fn uid(&self) -> u32 {
        self.uid
    }

    pub fn package_uid(&self) -> u32 {
        self.package_uid
    }

    pub fn user_id(&self) -> u32 {
        self.user_id
    }

    pub fn package_name(&self) -> &str {
        &self.package_name
    }

    pub fn package_names(&self) -> &[String] {
        &self.package_names
    }

    pub fn is_isolated(&self) -> bool {
        self.isolated
    }

    pub fn is_persistent(&self) -> bool {
        self.persistent
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppErrorsManagedCrashReport {
    pub process_name: String,
    pub pid: i32,
    pub uid: u32,
    pub short_message: Option<String>,
    pub long_message: Option<String>,
    pub stack_trace: Option<String>,
}

/// Live API-34 ActivityManagerConstants/Settings/SystemClock projection for one crash.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppErrorsManagedCrashPolicy {
    pub uptime_millis: i64,
    pub minimum_crash_interval_millis: i64,
    pub crash_count_reset_interval_millis: i64,
    pub crash_count_limit: i32,
    pub show_background_errors: bool,
}

pub trait AppErrorsManagedCrashPolicySource: Send + Sync + 'static {
    /// Mirrors crashApplicationInner's initial `System.currentTimeMillis()` read.
    fn wall_clock_millis(&self) -> Result<i64, String>;

    /// Captures uptime, ActivityManagerConstants and show-background Settings at the original
    /// `handleAppCrashLSPB` point, after the process has entered crashing state.
    fn capture_handle_app_crash_policy(&self) -> Result<AppErrorsManagedCrashPolicy, String>;
}

/// Receipt-checked ProcessRecord/ProcessErrorStateRecord operations AppErrors requires.
///
/// Implementations must accept the same non-null application-thread window as ProcessList's
/// managed-crash receipt. They must not add ActivityThread `attached`/component-readiness gates.
pub trait AppErrorsManagedCrashProcessRecordEffects: Send + Sync + 'static {
    fn has_active_instrumentation(
        &self,
        receipt: &ProcessListManagedCrashReceipt,
    ) -> Result<bool, String>;

    /// Executes only the non-ProcessList remainder of `startAppProblemLSP`: the real WPC route,
    /// error-report receiver resolution, and BroadcastQueue application-problem callbacks.
    /// AppErrors has already changed the canonical ProcessRecord through its opaque receipt.
    fn start_problem_after_process_record_mark(
        &self,
        receipt: &ProcessListManagedCrashReceipt,
        report: &AppErrorsManagedCrashReport,
    ) -> Result<(), String>;

    fn post_crash_handler(&self, receipt: &ProcessListManagedCrashReceipt) -> Result<(), String>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppErrorsCrashControllerAction {
    Continue,
    Handled,
    ForceKill,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppErrorsRelaunchReason {
    None,
    FreeResize,
    Other,
}

/// D04 ActivityTaskManager/Window effects used by AppErrors without moving their state here.
pub trait AppErrorsManagedCrashActivityEffects: Send + Sync + 'static {
    fn compute_relaunch_reason(
        &self,
        process: Option<&ProcessSnapshot>,
    ) -> Result<AppErrorsRelaunchReason, String>;

    fn handle_in_activity_controller(
        &self,
        caller: AppErrorsManagedCrashCaller,
        process: Option<&ProcessSnapshot>,
        report: &AppErrorsManagedCrashReport,
        wall_clock_millis: i64,
    ) -> Result<AppErrorsCrashControllerAction, String>;

    fn stop_freezing_activities(&self, process: &ProcessSnapshot) -> Result<(), String>;
    fn on_handle_app_crash(&self, process: &ProcessSnapshot) -> Result<(), String>;
    fn finish_top_crashed_activities(
        &self,
        process: &ProcessSnapshot,
        reason: &str,
    ) -> Result<i32, String>;
    fn resume_top_activities(&self) -> Result<(), String>;

    /// Performs the source condition and clear operation using the real WPC and package flags.
    fn clear_non_system_home_preferred_activities_if_needed(
        &self,
        process: &ProcessSnapshot,
    ) -> Result<(), String>;

    fn restart_task(&self, task_id: i32) -> Result<(), String>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppErrorsCrashDialogAction {
    Timeout,
    Cancel,
    Mute,
    Restart,
    ForceQuit,
    AppInfo,
    ForceQuitAndReport,
    CannotShow,
}

#[derive(Clone, Debug)]
pub struct AppErrorsCrashDialogRequest {
    pub process: ProcessSnapshot,
    pub crash_info: AppErrorsManagedCrashInfo,
    pub wall_clock_millis: i64,
    pub task_id: i32,
    pub repeating: bool,
    pub restartable_for_service: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppErrorsCrashDialogOwnerState {
    pub crash_silenced: bool,
    pub previous_dialog_uptime_millis: Option<i64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AppErrorsCrashDialogResult {
    pub action: AppErrorsCrashDialogAction,
}

/// D04 owns construction/display/waiting; AppErrors owns the response policy below.
///
/// The real D04 implementation calls `read_owner_state` under its ProcessRecord/dialog lock at
/// the source decision point, and calls `on_dialog_shown` before releasing that lock if it shows
/// UI. The callbacks acquire only AppErrors' bad-process lock, preserving API-34's lock order and
/// avoiding a stale pre-dialog suppression/throttle snapshot.
pub trait AppErrorsManagedCrashDialogEffects: Send + Sync + 'static {
    fn resolve(
        &self,
        request: AppErrorsCrashDialogRequest,
        read_owner_state: &mut dyn FnMut() -> Result<AppErrorsCrashDialogOwnerState, String>,
        on_dialog_shown: &mut dyn FnMut(i64) -> Result<(), String>,
    ) -> Result<AppErrorsCrashDialogResult, String>;

    fn note_crash_action(&self, action: AppErrorsCrashDialogAction) -> Result<(), String>;

    /// Performs Context.startActivityAsUser and preserves AppErrors' ActivityNotFound log-and-
    /// continue behavior. Other launch failures remain errors.
    fn launch_application_details(&self, process: &ProcessSnapshot) -> Result<(), String>;

    fn launch_error_report(
        &self,
        process: &ProcessSnapshot,
        wall_clock_millis: i64,
        crash_info: &AppErrorsManagedCrashInfo,
    ) -> Result<(), String>;
}

/// PackageWatchdog/BatteryStats/AppStandby calls retain their distinct external authorities.
pub trait AppErrorsManagedCrashPackageWatchdog: Send + Sync + 'static {
    fn note_app_crash(&self, process: &ProcessSnapshot) -> Result<(), String>;
}

pub trait AppErrorsManagedCrashBatteryStats: Send + Sync + 'static {
    fn note_process_crash(&self, process: &ProcessSnapshot) -> Result<(), String>;
}

pub trait AppErrorsManagedCrashAppStandby: Send + Sync + 'static {
    fn restrict_buggy_app(&self, process: &ProcessSnapshot) -> Result<(), String>;
}

/// Existing ActivityManager EventLog bridge; AppErrors owns the decision and exact emission point.
pub trait AppErrorsManagedCrashEventLog: Send + Sync + 'static {
    fn process_crashed_too_much(
        &self,
        process: &ProcessSnapshot,
        quick_crash: bool,
    ) -> Result<(), String>;

    fn process_marked_bad(&self, process: &ProcessSnapshot) -> Result<(), String>;
}

/// Mandatory non-ActiveServices routes for managed-crash policy.
///
/// Every field retains its original owner and has no no-op/default implementation. D04 supplies
/// activity/dialog effects; D06 supplies PackageWatchdog/BatteryStats/AppStandby. The host cannot
/// supply ProcessList or ActiveServices through this gate.
#[derive(Clone)]
pub struct AppErrorsManagedCrashExternalDependencies {
    policy: Arc<dyn AppErrorsManagedCrashPolicySource>,
    process_record: Arc<dyn AppErrorsManagedCrashProcessRecordEffects>,
    activity: Arc<dyn AppErrorsManagedCrashActivityEffects>,
    dialog: Arc<dyn AppErrorsManagedCrashDialogEffects>,
    package_watchdog: Arc<dyn AppErrorsManagedCrashPackageWatchdog>,
    battery_stats: Arc<dyn AppErrorsManagedCrashBatteryStats>,
    // The Host snapshot policy below still reads these original owner capabilities.
    // Android uses the same-Record rear policy's actual EventLog path and preserves
    // its explicit unpaired AppStandby branch; retaining these captures is not delivery.
    #[cfg_attr(target_os = "android", allow(dead_code))]
    event_log: Arc<dyn AppErrorsManagedCrashEventLog>,
    #[cfg_attr(target_os = "android", allow(dead_code))]
    app_standby: Option<Arc<dyn AppErrorsManagedCrashAppStandby>>,
}

impl AppErrorsManagedCrashExternalDependencies {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        policy: Arc<dyn AppErrorsManagedCrashPolicySource>,
        process_record: Arc<dyn AppErrorsManagedCrashProcessRecordEffects>,
        activity: Arc<dyn AppErrorsManagedCrashActivityEffects>,
        dialog: Arc<dyn AppErrorsManagedCrashDialogEffects>,
        package_watchdog: Arc<dyn AppErrorsManagedCrashPackageWatchdog>,
        battery_stats: Arc<dyn AppErrorsManagedCrashBatteryStats>,
        event_log: Arc<dyn AppErrorsManagedCrashEventLog>,
        app_standby: Option<Arc<dyn AppErrorsManagedCrashAppStandby>>,
    ) -> Self {
        Self {
            policy,
            process_record,
            activity,
            dialog,
            package_watchdog,
            battery_stats,
            event_log,
            app_standby,
        }
    }
}

/// Complete private AppErrors construction after the one AMS owner joins its concrete
/// ActiveServices authority to the external gates above.
#[derive(Clone)]
struct AppErrorsManagedCrashDependencies {
    external: AppErrorsManagedCrashExternalDependencies,
    active_services: ActiveServicesAuthority,
}

impl std::ops::Deref for AppErrorsManagedCrashDependencies {
    type Target = AppErrorsManagedCrashExternalDependencies;

    fn deref(&self) -> &Self::Target {
        &self.external
    }
}

#[derive(Clone)]
struct AnrRecord {
    process_root: ProcessAnrReference,
    process: ProcessAnrFields,
    subject: AnrSubject,
    kind: AnrKind,
    timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>,
    timestamp_uptime_millis: u64,
    first_pid_dump: FutureTask,
}

#[derive(Default)]
struct AnrQueue {
    records: VecDeque<AnrRecord>,
    queued_pids: BTreeSet<i32>,
    processing_pid: Option<i32>,
    running: bool,
}

/// AppErrors' API-34 bad-process-lock state used by crash policy and resetProcessCrashTime.
///
/// AOSP keys every map by process name and full UID. The flat keys retain that exact identity
/// while avoiding a second process/package authority. Only the transient time/count maps are
/// reset by `resetProcessCrashTime`; persistent/dialog/bad/suppression state deliberately is not.
#[derive(Default)]
struct CrashTimeStorage {
    monitor:parking_lot::ReentrantMutex<()>,
    fields:Mutex<CrashTimeState>,
}
struct CrashTimeGuard<'a>{
    fields:MutexGuard<'a,CrashTimeState>,
    _monitor:parking_lot::ReentrantMutexGuard<'a,()>,
}
impl std::ops::Deref for CrashTimeGuard<'_>{type Target=CrashTimeState;
    fn deref(&self)->&CrashTimeState{&self.fields}}
impl std::ops::DerefMut for CrashTimeGuard<'_>{fn deref_mut(&mut self)->&mut CrashTimeState{&mut self.fields}}
impl CrashTimeStorage{fn lock(&self)->CrashTimeGuard<'_>{
    let monitor=self.monitor.lock();
    CrashTimeGuard{fields:lock_unpoisoned(&self.fields),_monitor:monitor}
}}
#[derive(Default)]
struct CrashTimeState {
    /// AOSP `mProcessCrashTimes`: reset by explicit starts and force-stop/user-stop cleanup.
    process_crash_times: BTreeMap<(String, u32), i64>,
    /// AOSP `mProcessCrashCounts`: reset on the same boundary as transient crash times.
    process_crash_counts: BTreeMap<(String, u32), (i64, i32)>,
    /// API-34 `mProcessCrashTimesPersistent`, deliberately not reset by explicit process starts.
    process_crash_times_persistent: BTreeMap<(String, u32), i64>,
    process_crash_show_dialog_times: BTreeMap<(String, u32), i64>,
    apps_not_reporting_crashes: BTreeSet<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppErrorsBadProcessInfo {
    pub crashed_at_uptime_millis: i64,
    pub short_message: Option<String>,
    pub long_message: Option<String>,
    pub stack_trace: Option<String>,
}
type BadProcesses = BTreeMap<(String, u32), Arc<AppErrorsBadProcessInfo>>;

#[derive(Clone)]
struct ForcedCrash {
    process: ProcessSnapshot,
    reason: String,
}

struct ForcedCrashDispatcher {
    inner: Weak<AppErrorsInner>,
}

impl TypedEventDispatcher<ForcedCrash> for ForcedCrashDispatcher {
    fn dispatch(&self, event: ForcedCrash) {
        self.try_dispatch(event).unwrap_or_else(|error| std::panic::panic_any(error));
    }

    fn try_dispatch(&self, event: ForcedCrash) -> Result<(), CallbackFailure> {
        if let Some(inner) = self.inner.upgrade() {
            inner.force_kill_if_current(&event.process, &event.reason)?;
        }
        Ok(())
    }
}

#[derive(Clone)]
struct ManagedCrashDialogData {
    receipt: ProcessListManagedCrashReceipt,
    process: ProcessSnapshot,
    task_id: i32,
    repeating: bool,
    restartable_for_service: bool,
}

#[cfg(target_os="android")]
struct CrashRearResult{accepted:bool,task_id:i32,repeating:bool,restartable_for_service:bool}
struct ManagedCrashMakeResult {
    accepted: bool,
    dialog_data: Option<ManagedCrashDialogData>,
}

fn managed_crash_key(process: &ProcessSnapshot) -> (String, u32) {
    (process.key.process_name.clone(), process.key.uid)
}

fn managed_crash_report(
    process: Option<&ProcessSnapshot>,
    process_name: &str,
    crash_info: &AppErrorsManagedCrashInfo,
    caller: AppErrorsManagedCrashCaller,
) -> AppErrorsManagedCrashReport {
    let short_message = crash_info.exception_class_name.clone();
    let long_message = match (
        crash_info.exception_class_name.as_deref(),
        crash_info.exception_message.as_deref(),
    ) {
        (Some(class_name), Some(message)) => Some(format!("{class_name}: {message}")),
        (Some(class_name), None) => Some(class_name.to_owned()),
        (None, Some(message)) => Some(message.to_owned()),
        (None, None) => None,
    };
    AppErrorsManagedCrashReport {
        process_name: process_name.to_owned(),
        pid: process.map_or(caller.pid, |process| process.pid),
        // ProcessErrorStateInfo.uid uses ApplicationInfo.uid, not an isolated runtime UID.
        uid: process.map_or(caller.uid, |process| process.package_uid),
        short_message,
        long_message,
        stack_trace: crash_info.stack_trace.clone(),
    }
}

/// AppErrors' sole API-34 choice of the initial AppExitInfo crash classification.
///
/// `crashApplicationInner` uses the exact `CrashInfo.exceptionClassName == "Native crash"`
/// predicate.  ProcessList receives this semantic type rather than a boolean or a raw
/// `ApplicationExitInfo` reason and only captures/queues the current ProcessRecord generation.
fn managed_crash_exit_classification(
    crash_info: &AppErrorsManagedCrashInfo,
) -> ProcessListManagedCrashExitClassification {
    if crash_info.exception_class_name.as_deref() == Some("Native crash") {
        ProcessListManagedCrashExitClassification::Native
    } else {
        ProcessListManagedCrashExitClassification::Managed
    }
}

#[cfg(not(target_os = "android"))]
fn update_managed_crash_count(
    state: &mut CrashTimeState,
    key: &(String, u32),
    policy: &AppErrorsManagedCrashPolicy,
) {
    let next = match state.process_crash_counts.get(key).copied() {
        Some((first_crash, count))
            if crash_deadline_at_or_after(
                first_crash,
                policy.crash_count_reset_interval_millis,
                policy.uptime_millis,
            ) =>
        {
            (first_crash, count.wrapping_add(1))
        }
        Some(_) | None => (policy.uptime_millis, 1),
    };
    state.process_crash_counts.insert(key.clone(), next);
}

#[cfg(not(target_os = "android"))]
fn crash_before_deadline(now: i64, previous: i64, interval_millis: i64) -> bool {
    now < previous.wrapping_add(interval_millis)
}

#[cfg(not(target_os = "android"))]
fn crash_deadline_at_or_after(previous: i64, interval_millis: i64, now: i64) -> bool {
    previous.wrapping_add(interval_millis) >= now
}

struct AppErrorsInner {
    processes: ProcessListAuthority,
    application_errors: Arc<dyn ApplicationErrorTransport>,
    /// AOSP's `mBadProcessLock`-protected transient crash-time/count maps.  This lock is
    /// independent of ProcessList's record lock, so force-stop clears crash history before it
    /// starts ProcessList/Service cleanup and never reaches into their state.
    crash_times: CrashTimeStorage,
    // Original volatile immutable mBadProcesses. Writers still hold mBadProcessLock
    // (crash_times); readers only retain the published snapshot, never that policy lock.
    bad_processes: RwLock<Arc<BadProcesses>>,
    managed_crash: Mutex<Option<AppErrorsManagedCrashDependencies>>,
    anr_policy: Mutex<Option<Arc<dyn AnrPolicySource>>>,
    #[cfg(target_os = "android")]
    ui_handler: Mutex<Option<Handler>>,
    anr_traces: Arc<dyn AnrTraceSource>,
    forced_crashes: Mutex<Option<TypedHandler<ForcedCrash>>>,
    anrs: Mutex<AnrQueue>,
    temp_dumped_pids: Mutex<BTreeSet<i32>>,
    auxiliary_executor: AnrExecutor,
    early_dump_executor: AnrExecutor,
    diagnostics: Mutex<Vec<AppErrorsDiagnostic>>,
}

#[derive(Clone)]
pub struct AppErrorsAuthority {
    inner: Arc<AppErrorsInner>,
}

/// Inward original AMS.mAppErrors capture. Data/Dialog members do not root the owner.
#[cfg(target_os = "android")]
#[derive(Clone)]
pub(crate) struct AppErrorsBinding(Arc<dyn AppErrorsBindingOwner>);
#[cfg(target_os = "android")]
trait AppErrorsBindingOwner: Send + Sync {
    fn rooted(&self) -> Result<AppErrorsAuthority,CallbackFailure>;
}
#[cfg(target_os = "android")]
struct AppErrorsInwardFields(Weak<AppErrorsInner>);
#[cfg(target_os = "android")]
impl AppErrorsBindingOwner for AppErrorsInwardFields {
    fn rooted(&self) -> Result<AppErrorsAuthority,CallbackFailure> {
        self.0.upgrade().map(|inner|AppErrorsAuthority{inner}).ok_or_else(||
            anr_unavailable("ANR dialog lost its original AMS AppErrors source"))
    }
}
#[cfg(target_os = "android")]
impl AppErrorsBinding {
    pub(crate) fn rooted(&self) -> Result<AppErrorsAuthority,CallbackFailure> {self.0.rooted()}
}
/// The original AMS.UiHandler receiver. Its parent field is inward; actual
/// Messages retain their same Data/ProcessRecord and complete outer source.
#[cfg(target_os = "android")]
pub(crate) struct AnrUiDispatcher(once_cell::sync::OnceCell<Weak<AppErrorsInner>>);
#[cfg(target_os = "android")]
impl AnrUiDispatcher {
    pub(crate) fn new() -> Self { Self(once_cell::sync::OnceCell::new()) }
    pub(crate) fn attach(&self, errors: &AppErrorsAuthority, handler: Handler) -> Result<(),String> {
        self.0.set(Arc::downgrade(&errors.inner))
            .map_err(|_| "AMS UiHandler mAppErrors was already attached".to_owned())?;
        errors.inner.processes.attach_error_dialog_handler(handler.clone());
        *lock_unpoisoned(&errors.inner.ui_handler) = Some(handler);
        Ok(())
    }
}
#[cfg(target_os = "android")]
impl native_framework::native_handler_runtime_owner::RustMessageDispatcher for AnrUiDispatcher {
    fn class_name(&self) -> &'static str { "com.android.server.am.ActivityManagerService$UiHandler" }
    unsafe fn handle_message(&self, raw: *const std::ffi::c_void)
        -> Result<(),native_framework::native_handler_runtime_owner::CallbackFailure> {
        (||->Result<(),CallbackFailure>{
        let message = native_framework::native_message_client::Message::from_borrowed(raw);
        match message.scalars().what {
            2 => {
                let inner = self.0.get().and_then(Weak::upgrade)
                    .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
                let errors = AppErrorsAuthority { inner };
                let object = native_framework::native_message::rust_object(raw)
                    .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
                let data = super::app_not_responding_dialog::AnrDialogData::from_message(object.as_ref())
                    .ok_or_else(|| anr_unavailable("AMS UiHandler ANR Data cast is not paired for this original object"))?;
                errors.handle_show_anr_ui(data)?;
                errors.anr_policy()?.ensure_boot_completed()
            }
            // These original UiHandler operations have separate actual Native
            // owners. A new bare Message must not silently stand for that work.
            1 | 6 | 26 | 31 | 32 | 68 | 70 | 80 | 81 =>
                Err(anr_unavailable("AMS UiHandler non-ANR bare Message operation is not paired")),
            _ => Ok(()), // Original switch default has no operation.
        }
        })().map_err(|original|native_framework::native_handler_runtime_owner::CallbackFailure::
            from_owned_runtime_handle(original.into_owned_handle()))
    }
}


// API: M:java.util.concurrent.ThreadFactory#newThread(Runnable)
#[cfg(not(native_services_image))]
unsafe extern "C" fn new_anr_thread(context: *mut std::ffi::c_void,
    run: native_thread_client::ThreadTarget) -> FactoryOutcome {
    let name = &**context.cast::<&'static str>();
    match native_thread_client::Thread::with_target(&name.to_utf16_vec(), 0, run, None) {
        Ok(thread) => FactoryOutcome::Constructed(thread.into_raw()),
        Err(error) => FactoryOutcome::Thrown(error.into_uncaught()),
    }
}
// API: M:java.util.concurrent.ThreadFactory#newThread(Runnable)
#[cfg(not(native_services_image))]
unsafe extern "C" fn release_anr_factory(context: *mut std::ffi::c_void) {
    drop(Box::from_raw(context.cast::<&'static str>()));
}

#[cfg(not(native_services_image))]
fn anr_executor(size: i32, name: &'static str) -> Result<AnrExecutor, CallbackFailure> {
    let factory = ThreadFactory { context: Box::into_raw(Box::new(name)).cast(),
        new_thread: new_anr_thread, release: release_anr_factory };
    let executor = unsafe { AnrExecutor::lbq_with_named_factory(size, size, 10_000_000_000, factory) }
        .map_err(|error| error.into_original().unwrap_or_else(||
            anr_unavailable("Original ANR expiring executor construction failure is unavailable")))?;
    executor.allow_core_thread_timeout(true).map_err(|error| match error {
        native_thread_pool_executor_client::CoreTimeoutError::Original(error) => unsafe {
            CallbackFailure::from_uncaught(error.into_uncaught()) },
        native_thread_pool_executor_client::CoreTimeoutError::InvalidKeepAlive =>
            anr_unavailable("ANR original ten-second keep-alive was rejected"),
    })?;
    Ok(executor)
}

#[cfg(native_services_image)]
struct AnrThreadFactory(&'static str);

#[cfg(native_services_image)]
impl RustThreadFactory for AnrThreadFactory {
    unsafe fn new_thread(&self, body: Arc<dyn native_thread_client::RustRun>)
        -> Result<native_thread_client::Thread, native_thread_client::UncaughtFailure> {
        let thread = native_framework::native_thread::create_named_rust(
            &self.0.to_utf16_vec(), 0, body);
        native_thread_client::Thread::from_construction(thread).map_err(|error| error.into_uncaught())
    }
}

#[cfg(native_services_image)]
fn anr_executor(size: i32, name: &'static str) -> Result<AnrExecutor, CallbackFailure> {
    let executor = AnrExecutor::lbq_with_rust_factory(size, size, 10_000_000_000,
        Arc::new(AnrThreadFactory(name)))?;
    match executor.allow_core_thread_timeout(true) {
        CoreTimeoutOutcome::Updated => Ok(executor),
        CoreTimeoutOutcome::InvalidKeepAlive =>
            Err(anr_unavailable("ANR original ten-second keep-alive was rejected")),
        CoreTimeoutOutcome::Thrown(error) => Err(unsafe { CallbackFailure::from_uncaught(error) }),
    }
}

struct PredumpCall { owner: Arc<AppErrorsInner>, process: ProcessAnrFields, timeout: Arc<native_framework::native_timeout_record::TimeoutRecord> }
impl PredumpCall {
    fn complete(&self) -> Completion {
        match self.owner.anr_traces.predump(&self.process, self.timeout.latency()) {
            Ok(file) => {
                // Original removal follows a normal temp-file helper return, including null.
                lock_unpoisoned(&self.owner.temp_dumped_pids).remove(&self.process.pid);
                Completion::normal(file.map_or_else(Value::null, |file| Value::from_arc(Arc::new(file))))
            }
            Err(failure) => failure.into_future_completion(),
        }
    }
}

#[cfg(native_services_image)]
impl RustCallable for PredumpCall {
    unsafe fn call(&self, _: *const std::ffi::c_void) -> Completion { self.complete() }
}

// API: C:java.util.concurrent.FutureTask#<init>(java.util.concurrent.Callable<V>)
#[cfg(not(native_services_image))]
unsafe extern "C" fn predump_call(context: *mut std::ffi::c_void, _: *const std::ffi::c_void) -> Completion {
    (*context.cast::<PredumpCall>()).complete()
}

// API: C:java.util.concurrent.FutureTask#<init>(java.util.concurrent.Callable<V>)
#[cfg(not(native_services_image))]
unsafe extern "C" fn release_predump_call(context: *mut std::ffi::c_void) {
    drop(Box::from_raw(context.cast::<PredumpCall>()));
}

// API: M:java.util.concurrent.FutureTask#done()
#[cfg(not(native_services_image))]
unsafe extern "C" fn anr_future_done(_: *mut std::ffi::c_void, _: *const Completion)
    -> native_thread_client::UncaughtFailure { native_thread_client::UncaughtFailure::success() }
// API: M:java.util.concurrent.FutureTask#done()
#[cfg(not(native_services_image))]
unsafe extern "C" fn release_anr_done(_: *mut std::ffi::c_void) {}
// API: M:java.util.concurrent.FutureTask#run()
#[cfg(not(native_services_image))]
unsafe extern "C" fn run_anr_future(context: *mut std::ffi::c_void,
    thread: *const std::ffi::c_void) -> native_thread_client::UncaughtFailure {
    (*context.cast::<FutureTask>()).run(thread)
}
// API: M:java.util.concurrent.FutureTask#run()
#[cfg(not(native_services_image))]
unsafe extern "C" fn release_anr_future(context: *mut std::ffi::c_void) {
    drop(Box::from_raw(context.cast::<FutureTask>()));
}

#[cfg(native_services_image)]
fn execute_anr_future(executor: &AnrExecutor, future: &FutureTask) -> Result<(), CallbackFailure> {
    match executor.execute_task(&RunnableTask::from_future(future)) {
        Ok(true) => Ok(()),
        Ok(false) => Err(anr_unavailable("ANR original AbortPolicy exception is unavailable")),
        Err(original) => Err(unsafe { CallbackFailure::from_uncaught(original) }),
    }
}

#[cfg(not(native_services_image))]
pub fn execute_anr_future(executor: &AnrExecutor, future: &FutureTask) -> Result<(), CallbackFailure> {
    let task = unsafe { Task::new(native_thread_client::Run {
        context: Box::into_raw(Box::new(future.clone())).cast(),
        invoke: run_anr_future, release: release_anr_future,
    }) };
    executor.execute(&task).map_err(|error| match error.into_uncaught() {
        Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
        None => anr_unavailable("ANR original AbortPolicy exception is unavailable"),
    })
}

/// Original AbstractExecutorService.submit Callable construction and submission order.
#[cfg(native_services_image)]
pub(crate) fn submit_anr_callable(executor: &AnrExecutor, callable: impl RustCallable + 'static)
    -> Result<FutureTask, CallbackFailure> {
    let task = FutureTask::from_callable(Arc::new(callable));
    execute_anr_future(executor, &task)?;
    Ok(task)
}

#[cfg(not(native_services_image))]
/// Original AbstractExecutorService.submit Callable construction and submission order.
pub fn submit_anr_callable(executor: &AnrExecutor, callable: Callable)
    -> Result<FutureTask, CallbackFailure> {
    let task = unsafe { FutureTask::new(callable, Done { context: std::ptr::null_mut(),
        invoke: anr_future_done, release: release_anr_done }) };
    execute_anr_future(executor, &task)?;
    Ok(task)
}

impl AppErrorsAuthority {
    #[cfg(target_os = "android")]
    pub(crate) fn inward_binding(&self) -> AppErrorsBinding {
        AppErrorsBinding(Arc::new(AppErrorsInwardFields(Arc::downgrade(&self.inner))))
    }
    #[cfg(target_os = "android")]
    fn anr_policy(&self) -> Result<Arc<dyn AnrPolicySource>,CallbackFailure> {
        lock_unpoisoned(&self.inner.anr_policy).clone()
            .ok_or_else(|| anr_unavailable("Original AMS ANR policy is not attached"))
    }
    #[cfg(target_os = "android")]
    pub(crate) fn original_service_root(&self) -> Result<Arc<dyn Send + Sync>,CallbackFailure> {
        self.anr_policy()?.original_service_root()
    }
    #[cfg(target_os="android")]
    pub(crate) fn kill_app_at_user_request(&self,process:&ProcessAnrReference)->Result<(),CallbackFailure>{
        let _source=self.anr_policy()?.original_service_root()?;
        let result=self.inner.processes.with_activity_manager_monitor(||
            self.inner.processes.with_process_monitor(||{
                let debug_wait=process.error_dialog_controller().has_debug_waiting_dialog();
                process.error_dialog_controller().clear_all_error_dialogs(&self.ui_handler()?)?;
                process.clear_error_state_for_user_kill();
                let pid=process.pid();
                if pid>0&&pid!=std::process::id() as i32{
                    let _result=self.inner.handle_app_crash_rear(process,"user-terminated",(None,None,None),None,false)?;
                    self.inner.processes.kill_at_user_request(process,debug_wait)?;
                }
                Ok(())
            }));
        result
    }
    #[cfg(target_os = "android")]
    pub(crate) fn ui_handler(&self) -> Result<Handler,CallbackFailure> {
        lock_unpoisoned(&self.inner.ui_handler).clone()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)
    }

    /// Original AppErrors.handleShowAnrUi. The actual UiHandler dispatches this
    /// before ensureBootCompleted; no fields Mutex survives any callback.
    #[cfg(target_os = "android")]
    fn handle_show_anr_ui(&self, data: Arc<super::app_not_responding_dialog::AnrDialogData>)
        -> Result<(),CallbackFailure> {
        use super::app_not_responding_dialog::{AppNotRespondingDialog,AnrDialogResources,ALREADY_SHOWING,CANT_SHOW};
        use native_framework::native_log_output as log;
        let process = data.process()?.process;
        let policy = self.anr_policy()?;
        let mut packages = None;
        let outcome = self.inner.processes.with_process_monitor(|| {
            process.set_anr_data(Some(data.clone()));
            if !process.is_persistent() { packages = process.versioned_packages()?; }
            let tag = "ActivityManager".to_utf16_vec();
            if process.error_dialog_controller().has_anr_dialogs() {
                let message = format!("App already has anr dialog: {}",process.error_dialog_description())
                    .to_utf16_vec();
                log::error_nullable(log::SYSTEM,Some(&tag),Some(&message))?;
                note_anr_ui_action(ALREADY_SHOWING)?;
                return Ok::<_,CallbackFailure>(None);
            }
            // Original evaluates this Settings call even when ATMS would allow UI.
            let show_background = policy.show_background_anr_for_current_user()?;
            if policy.can_show_error_dialogs()? || show_background {
                let controller = process.error_dialog_controller().anr_controller();
                if let Some(controller) = controller {
                    let fields = process.anr_fields();
                    let show = controller.on_anr_delay_completed(&fields.package_name.to_utf16_vec(),fields.key.uid as i32)?;
                    let message = format!("ANR delay completed. {} ANR dialog for package: {}",
                        if show {"Showing"} else {"Cancelling"},fields.package_name)
                        .to_utf16_vec();
                    log::debug_nullable(log::SYSTEM,Some(&tag),Some(&message))?;
                    if !show {
                        process.clear_not_responding_for_wait();
                        process.clear_not_responding_report();
                        process.error_dialog_controller().clear_anr_dialogs(&self.ui_handler()?)?;
                        return Ok(Some(false));
                    }
                }
                let last_used_only=policy.is_silent_anr(&process)?;
                #[cfg(native_services_image)]
                let window_manager = policy.error_dialog_window_manager();
                let ui_context = policy.error_dialog_ui_context();
                let ui_handler = self.ui_handler()?;
                process.error_dialog_controller().show_anr_dialogs(
                    data.clone(), &process, last_used_only, &ui_handler,
                    || {
                        #[cfg(native_services_image)]
                        if let Some(manager) = window_manager.as_deref() {
                            return manager.get_top_focused_display_ui_context();
                        }
                        Ok(ui_context)
                    },
                    |context, data| unsafe {
                        AppNotRespondingDialog::create(context, data, AnrDialogResources::framework())
                    },
                )?;
                Ok(Some(false))
            } else {
                note_anr_ui_action(CANT_SHOW)?;
                Ok(Some(true))
            }
        })?;
        // A duplicate-dialog return exits before PackageWatchdog, as the original.
        let Some(do_kill) = outcome else { return Ok(()); };
        if do_kill { self.kill_app_at_user_request(&process)?; }
        if let Some(packages) = packages { policy.note_anr_package_failure(packages)?; }
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(crate) fn schedule_anr_service_timeout(&self,process:&ProcessAnrReference)->Result<(),CallbackFailure> {
        self.anr_policy()?.schedule_anr_service_timeout(process)
    }

    /// Original ProcessErrorStateRecord.makeAppNotRespondingLSP and subsequent
    /// UiHandler post, called under AMS after the real silent/debugger decision.
    #[cfg(target_os = "android")]
    pub fn show_foreground_anr(&self,report:&AnrReport,text:&[u16])->Result<(),CallbackFailure> {
        use super::app_not_responding_dialog::AnrDialogData;
        let policy=self.anr_policy()?;
        self.inner.processes.with_process_monitor(|| {
            let process=&report.process_root;
            let activity=report.input_context().and_then(|context|context.activity.clone());
            let mut short="ANR ".to_utf16_vec();
            short.extend_from_slice(&report.reason);
            process.make_not_responding_report(activity,short,text.to_owned());
            process.set_error_report_receiver(None);
            for user in policy.current_profile_ids()? {
                if process.anr_fields().user_id as i32==user {
                    let fields=process.anr_fields();
                    process.set_error_report_receiver(policy.error_report_receiver(&fields.package_name,
                        fields.application_info_flags.map_or(0,|flags|flags.public as i32))?);
                }
            }
            policy.on_application_problem(process)?;
            process.window().stop_freezing_activities_for_error()?;
            process.error_dialog_controller().set_anr_controller(report.controller.clone());
            Ok::<_,CallbackFailure>(())
        })?;
        let context=report.input_context();
        let info=context.and_then(|context|context.application_info.as_ref()).map(|info|info.retain());
        let data=AnrDialogData::new(self,&self.inner.processes,&report.process_root,info,
            context.map_or(false,|context|context.above_system),context.map_or(false,|context|context.continuous));
        self.post_anr_dialog(data,report.dialog_delay_ms)
    }

    /// Original LocalService.rescheduleAnrDialog posts the SAME Data object.
    #[cfg(target_os = "android")]
    pub(crate) fn reschedule_anr_dialog(&self,data:Arc<super::app_not_responding_dialog::AnrDialogData>)
        -> Result<(),CallbackFailure> {
        let multiplier = native_framework::native_build_time::hw_timeout_multiplier()
            .map_err(CallbackFailure::new)?;
        self.post_anr_dialog(data,5000i32.wrapping_mul(multiplier) as i64)
    }

    #[cfg(target_os = "android")]
    fn post_anr_dialog(&self,data:Arc<super::app_not_responding_dialog::AnrDialogData>,delay:i64)
        -> Result<(),CallbackFailure> {
        let message = native_framework::native_message_client::Message::obtain();
        message.set_what(2);
        unsafe {native_framework::native_message::set_rust_object(message.as_raw(),Some(data.message_object()?));}
        let handler = self.ui_handler()?;
        // Negative signed Java delays are clamped by the same mature Message/Handler owner.
        unsafe {native_framework::native_message::send_to_handler_delayed(message.as_raw(),
            handler.into_owned_native_handle(),delay)}
            .map(|_|()).map_err(|failure|unsafe{CallbackFailure::from_owned_handle(failure)})
    }

    /// Original handleDismissAnrDialogs receives the held Record and matches its
    /// SAME stored Data token when cancelling a continuous reschedule.
    #[cfg(target_os = "android")]
    pub fn dismiss_anr_dialogs(&self,process:&ProcessAnrReference)->Result<(),CallbackFailure> {
        self.inner.processes.with_process_monitor(|| {
            let data = process.anr_data();
            self.ui_handler()?.remove_messages_with_token(2,data.as_ref().map(|data|data.object_token()))
                .map_err(|error|match error {
                    native_framework::native_handler_runtime::HandlerError::CallbackFailed(failure)=>failure,
                    other=>CallbackFailure::new(other),
                })?;
            if process.error_dialog_controller().has_anr_dialogs() {
                process.clear_not_responding_for_wait();
                process.clear_not_responding_report();
                process.error_dialog_controller().clear_anr_dialogs(&self.ui_handler()?)?;
            }
            process.set_anr_data(None);
            Ok(())
        })
    }

    /// Original createAppErrorReportLOSP/createAppErrorIntentLOSP for a dialog
    /// already holding this SAME Record. No PID/name-map lookup is performed.
    #[cfg(target_os = "android")]
    pub(crate) fn create_app_error_intent(&self, process: &ProcessAnrReference, time: i64)
        -> Result<Option<native_intent_sdk::Intent>,CallbackFailure> {
        use native_framework::{native_application_error_report::{ApplicationErrorReport,AnrInfo},
            native_intent_sdk_owner, native_bundle_object::{BundleReference,Parcelable}};
        if !process.has_error_report_receiver() { return Ok(None); }
        if !process.is_crashing() && !process.is_not_responding() && !process.is_force_crash_report() {
            return Ok(None);
        }
        let mut report = ApplicationErrorReport::default();
        let fields = process.anr_fields();
        report.package_name = Some(fields.package_name.to_utf16_vec());
        report.installer_package_name = Some(process.error_report_receiver()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?.package_utf16()?);
        report.process_name = Some(process.process_name().to_utf16_vec());
        report.time = time;
        report.system_app = fields.application_info_flags
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?.public & 1 != 0;
        if process.is_crashing() || process.is_force_crash_report() {
            // Original caller supplies null crashInfo for this ANR action.
            report.r#type = 1;
        } else if process.is_not_responding() {
            let Some(anr) = process.not_responding_report() else { return Ok(None); };
            report.r#type = 2;
            report.anr_info = Some(AnrInfo {
                activity: anr.activity.as_ref().map(|value| value.to_utf16_vec()),
                cause: Some(anr.short_message.clone()),
                info: Some(anr.long_message.clone()),
            });
        }
        let report = Arc::new(report);
        let intent = native_intent_sdk::Intent::new_action(Some(
            &"android.intent.action.APP_ERROR".to_utf16_vec()))?;
        let original = unsafe { native_intent_sdk_owner::original(intent.as_reference())? };
        // This is the just-constructed original Intent, not a virtual subclass.
        // setComponent stores the same immutable ComponentName allocation.
        let component=process.error_report_receiver();
        let retired_component = std::mem::replace(&mut original.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).value.component,component);
        drop(retired_component);
        let extras = {
            let mut fields = original.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.extras.get_or_insert_with(BundleReference::new).clone()
        };
        let parcelable = unsafe { Parcelable::from_owned(report.parcelable().into_owned()) };
        extras.put_parcelable(Some("android.intent.extra.BUG_REPORT"),Some(parcelable))?;
        intent.add_flags(0x1000_0000)?;
        Ok(Some(intent))
    }

    #[cfg(target_os = "android")]
    pub(crate) fn start_error_report(&self, _context: &native_framework::native_context_impl::NativeApplicationContext,
        _intent: &native_intent_sdk::Intent) -> Result<(),CallbackFailure> {
        // The actual tx1 server still fails after its prepareStartActivity prefix.
        // Do not manufacture ActivityNotFound or success, or conceal the report
        // button. ContextImpl/Instrumentation/ActivityStarter remains a named,
        // unselected positive path until its real launch owner is supplied.
        Err(anr_unavailable("ANR Report Context.startActivity/ActivityStarter launch chain is not paired"))
    }

    /// Original resource loading replaces (not merges) suppression under mBadProcessLock.
    pub fn load_apps_not_reporting_crashes_from_config(&self, value: Option<&str>) {
        let Some(value) = value else { return; };
        let mut names: Vec<&str> = value.split(',').collect();
        // Java split(",") preserves the singleton empty input, but drops trailing empty matches.
        if !value.is_empty() {
            while names.last() == Some(&"") { names.pop(); }
        }
        if !names.is_empty() {
            self.inner.crash_times.lock().apps_not_reporting_crashes =
                names.into_iter().map(str::to_owned).collect();
        }
    }

    pub fn new(
        activity_manager_main_handler: &Handler,
        processes: ProcessListAuthority,
        application_errors: Arc<dyn ApplicationErrorTransport>,
        anr_policy: Arc<dyn AnrPolicySource>,
        anr_traces: Arc<dyn AnrTraceSource>,
    ) -> Result<Self, CallbackFailure> {
        Self::with_policy(
            activity_manager_main_handler,
            processes,
            application_errors,
            Some(anr_policy),
            anr_traces,
        )
    }

    /// Constructs AppErrors at AMS's early boot point before D04's error UI/controller exists.
    /// ANR collection remains live; an ANR before attachment reports an explicit unfinished
    /// policy failure. Missing Native policy does not authorize killing the target application.
    pub fn new_before_anr_policy(
        activity_manager_main_handler: &Handler,
        processes: ProcessListAuthority,
        application_errors: Arc<dyn ApplicationErrorTransport>,
        anr_traces: Arc<dyn AnrTraceSource>,
    ) -> Result<Self, CallbackFailure> {
        Self::with_policy(
            activity_manager_main_handler,
            processes,
            application_errors,
            None,
            anr_traces,
        )
    }

    fn with_policy(
        activity_manager_main_handler: &Handler,
        processes: ProcessListAuthority,
        application_errors: Arc<dyn ApplicationErrorTransport>,
        anr_policy: Option<Arc<dyn AnrPolicySource>>,
        anr_traces: Arc<dyn AnrTraceSource>,
    ) -> Result<Self, CallbackFailure> {
        let auxiliary_executor = anr_executor(1, "AnrAuxiliaryTaskExecutor")?;
        let early_dump_executor = anr_executor(2, "AnrMainProcessDumpThread")?;
        let inner = Arc::new(AppErrorsInner {
            processes,
            application_errors,
            crash_times: CrashTimeStorage::default(),
            bad_processes: RwLock::new(Arc::new(BTreeMap::new())),
            managed_crash: Mutex::new(None),
            anr_policy: Mutex::new(anr_policy),
            #[cfg(target_os = "android")]
            ui_handler: Mutex::new(None),
            anr_traces,
            forced_crashes: Mutex::new(None),
            anrs: Mutex::new(AnrQueue::default()),
            temp_dumped_pids: Mutex::new(BTreeSet::new()),
            auxiliary_executor, early_dump_executor,
            diagnostics: Mutex::new(Vec::new()),
        });
        *lock_unpoisoned(&inner.forced_crashes) = Some(activity_manager_main_handler.typed(
            Arc::new(ForcedCrashDispatcher {
                inner: Arc::downgrade(&inner),
            }),
        ));
        Ok(Self { inner })
    }

    /// Attaches D04's ANR policy exactly once at its real SystemServer phase.
    pub fn attach_anr_policy(&self, source: Arc<dyn AnrPolicySource>) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.anr_policy);
        if slot.is_some() {
            return Err("AppErrors ANR policy is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    /// Attaches the complete original-owner dependency set for managed application crashes.
    ///
    /// Until this succeeds, the IActivityManager adapter must remain unpublished/unattached.
    pub fn attach_managed_crash_dependencies(
        &self,
        active_services: ActiveServicesAuthority,
        external: AppErrorsManagedCrashExternalDependencies,
    ) -> Result<(), String> {
        if !active_services.belongs_to_process_list(&self.inner.processes) {
            return Err(
                "AppErrors managed-crash ActiveServices belongs to a different ProcessList"
                    .to_owned(),
            );
        }
        let mut slot = lock_unpoisoned(&self.inner.managed_crash);
        if slot.is_some() {
            return Err("AppErrors managed-crash dependencies are already attached".to_owned());
        }
        *slot = Some(AppErrorsManagedCrashDependencies {
            external,
            active_services,
        });
        Ok(())
    }

    /// Construction check retained for the separate, unfinished debuggerd publication path.
    ///
    /// This reads only the once-written construction slot. It performs no policy call, process
    /// lookup, logging, identity change, or state mutation.
    pub fn ensure_managed_crash_dependencies_attached(&self) -> Result<(), String> {
        lock_unpoisoned(&self.inner.managed_crash)
            .as_ref()
            .map(|_| ())
            .ok_or_else(|| {
                "AppErrors managed-crash D03/D04/D06 dependencies are not attached".to_owned()
            })
    }

    /// Publication gate for the debuggerd non-recoverable branch.
    ///
    /// Managed transaction-13 dependencies are necessary but not sufficient: native crashes
    /// retain a different opaque ProcessList receipt and must not be downgraded to the managed
    /// application-thread route. Until the receipt-preserving native AppErrors policy is fully
    /// composed, callers must fail before running the native AMS prelude or binding the socket.
    pub fn ensure_nonrecoverable_native_crash_policy_attached(&self) -> Result<(), String> {
        self.ensure_managed_crash_dependencies_attached()?;
        Err(
            "AppErrors non-recoverable native-crash receipt policy is not attached; managed-crash dependencies cannot substitute"
                .to_owned(),
        )
    }

    /// API-34 `AppErrors.crashApplication` after ProcessList receipt revalidation.
    ///
    /// The AMS event/stats/CriticalEventLog/DropBox prelude remains outside this method and must
    /// execute before entry under the original Binder caller. This method recaptures that caller,
    /// clears identity for the complete AppErrors operation, and restores it on every return.
    pub fn crash_application_after_receipt_revalidation(
        &self,
        caller: AppErrorsManagedCrashCaller,
        receipt: Option<ProcessListManagedCrashReceipt>,
        process_name: &str,
        crash_info: AppErrorsManagedCrashInfo,
    ) -> Result<(), AppErrorsManagedCrashError> {
        let transaction = BinderTransactionContext::capture();
        if transaction.calling_pid() != caller.pid || transaction.calling_uid() != caller.uid {
            return Err(AppErrorsManagedCrashError::Native(format!(
                "managed-crash caller changed before AppErrors: pid/uid={}/{}, expected {}/{}",
                transaction.calling_pid(),
                transaction.calling_uid(),
                caller.pid,
                caller.uid,
            )));
        }
        if let Some(receipt) = receipt.as_ref() {
            let process = receipt.process();
            if process.key.process_name != process_name {
                return Err(AppErrorsManagedCrashError::Native(format!(
                    "managed-crash ProcessList receipt names {}, bridge supplied {process_name}",
                    process.key.process_name
                )));
            }
        }
        // Original AppErrors captures the caller and clears identity before entering its
        // implementation, including error exits. AMS's prelude has already run under the caller.
        let _identity = BinderCallingIdentity::clear();
        let dependencies = lock_unpoisoned(&self.inner.managed_crash)
            .clone()
            .ok_or_else(|| {
                lock_unpoisoned(&self.inner.diagnostics).push(
                    AppErrorsDiagnostic::ManagedCrashUnavailable {
                        process_name: process_name.to_owned(),
                    },
                );
                "AppErrors managed-crash original-owner dependencies are not attached".to_owned()
            })?;

        self.inner
            .crash_application_inner(&dependencies, caller, receipt, process_name, crash_info)
    }

    /// API-34 `AppErrors.crashApplication` entry after AMS has completed the
    /// `handleApplicationCrashInner("native_crash", ...)` prelude.
    ///
    /// The input is ProcessList's original native-crash generation capability. It is never
    /// converted to the managed-crash receipt or a ProcessSnapshot. AppErrors revalidates it
    /// after the potentially blocking AMS prelude, before its identity-clear and policy boundary.
    ///
    /// AppErrors consumes ProcessList's concrete generation-bound facts carrier directly. The
    /// first still-unattached native owner route is PackageWatchdog, which API 34 invokes before
    /// the single ProcessList `noteAppKill`. Consequently this entry clears/restores Binder
    /// identity at the AOSP point and then fails before either mutation; it never substitutes the
    /// managed-crash ProcessRecord effects or reorders a later owner effect ahead of the missing
    /// PackageWatchdog call.
    pub fn crash_nonrecoverable_native_application_after_prelude(
        &self,
        receipt: ProcessListNativeCrashReceipt,
        process_name: &str,
        crash_info: AppErrorsNativeCrashInfo,
    ) -> Result<(), String> {
        if receipt.is_persistent() {
            return Err("AppErrors rejected a persistent native-crash receipt".to_owned());
        }
        if receipt.process_name() != process_name {
            return Err(format!(
                "native-crash ProcessList receipt names {}, AMS supplied {process_name}",
                receipt.process_name(),
            ));
        }
        if crash_info.exception_class_name.as_deref() != Some("Native crash") {
            return Err(
                "non-recoverable native-crash entry requires CrashInfo.exceptionClassName=Native crash"
                    .to_owned(),
            );
        }
        let facts = match self
            .inner
            .processes
            .capture_nonrecoverable_native_crash_process(&receipt)
        {
            Ok(facts) => facts,
            Err(error) => {
                let message = format!(
                    "native-crash ProcessList generation became stale after AMS prelude: {error}"
                );
                lock_unpoisoned(&self.inner.diagnostics).push(
                    AppErrorsDiagnostic::NativeCrashUnavailable {
                        process_name: process_name.to_owned(),
                        message: message.clone(),
                    },
                );
                return Err(message);
            }
        };
        if facts.process_name() != process_name || facts.is_persistent() {
            let message =
                "ProcessList returned invalid non-recoverable native-crash facts".to_owned();
            lock_unpoisoned(&self.inner.diagnostics).push(
                AppErrorsDiagnostic::NativeCrashUnavailable {
                    process_name: process_name.to_owned(),
                    message: message.clone(),
                },
            );
            return Err(message);
        }

        // `AppErrors.crashApplication` clears identity before entering crashApplicationInner and
        // restores it even when the first original-owner effect fails.
        let _identity = BinderCallingIdentity::clear();
        let message = format!(
            "PackageWatchdog native-crash route is not attached for {}/{}; AppErrors refuses to run ProcessList noteAppKill or crash policy out of order",
            facts.package_name(),
            facts.package_uid(),
        );
        lock_unpoisoned(&self.inner.diagnostics).push(
            AppErrorsDiagnostic::NativeCrashUnavailable {
                process_name: process_name.to_owned(),
                message: message.clone(),
            },
        );
        Err(message)
    }

    pub fn is_bad_process(&self, process_name: &str, uid: u32) -> bool {
        let snapshot = self.inner.bad_processes.read()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        snapshot.contains_key(&(process_name.to_owned(), uid))
    }

    pub fn clear_anr(&self, process: &ProcessSnapshot) -> bool {
        self.inner.processes.clear_process_error_state(process)
    }

    /// Mirrors API-34 `AppErrors.resetProcessCrashTime(resetEntireUser, appId, userId)`.
    ///
    /// `reset_entire_user` is used for a user stop and clears every transient crash-time/count
    /// entry for that user. Otherwise, a package force-stop clears one appId for `user_id`, or
    /// that appId across users when `user_id == USER_ALL`.  Like AOSP, this does not clear
    /// persistent crash times, crash-dialog suppression state, bad-process state, ANR/crashing
    /// flags, or make any ProcessList restart/kill decision.
    pub fn reset_process_crash_time(&self, reset_entire_user: bool, app_id: i32, user_id: i32) {
        let mut state = self.inner.crash_times.lock();
        reset_process_crash_map(
            &mut state.process_crash_times,
            reset_entire_user,
            app_id,
            user_id,
        );
        reset_process_crash_map(
            &mut state.process_crash_counts,
            reset_entire_user,
            app_id,
            user_id,
        );
    }

    pub fn drain_diagnostics(&self) -> Vec<AppErrorsDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.inner.diagnostics))
    }

    fn schedule_remote_crash(
        &self,
        process: ProcessSnapshot,
        message: String,
        exception_type: i32,
        owner_payload: Vec<u8>,
        force: bool,
    ) -> Result<(), CallbackFailure> {
        let Some(current) = self.inner.current_process(&process) else {
            return Ok(());
        };
        let Some(application_thread) = current.application_thread.as_ref() else {
            return Ok(());
        };
        if let Err(error) = self.inner.application_errors.schedule_crash(
            application_thread,
            &message,
            exception_type,
            &owner_payload,
        ) {
            lock_unpoisoned(&self.inner.diagnostics).push(
                AppErrorsDiagnostic::ScheduleCrashFailed {
                    pid: current.pid,
                    message: error.to_string(),
                },
            );
            // ProcessRecord.scheduleCrashLocked treats any RemoteException as either already dead
            // or wedged and kills it synchronously.
            self.inner
                .force_kill_if_current(&current, "scheduleCrash Binder failure")?;
            return Ok(());
        }
        if force {
            let event = ForcedCrash {
                process: current.clone(),
                reason: "killed for invalid foreground-service state".to_owned(),
            };
            let accepted = lock_unpoisoned(&self.inner.forced_crashes)
                .as_ref()
                .map(|handler| {
                    handler
                        .send_delayed(event, FORCE_CRASH_DELAY_MILLIS, MessageOptions::default())
                        .is_ok()
                })
                .unwrap_or(false);
            if !accepted {
                lock_unpoisoned(&self.inner.diagnostics)
                    .push(AppErrorsDiagnostic::ForcedCrashQueueClosed { pid: current.pid });
                self.inner
                    .force_kill_if_current(&current, "forced crash queue closed")?;
            }
        }
        Ok(())
    }

    fn enqueue_anr(
        &self, process_root: ProcessAnrReference, subject: AnrSubject, kind: AnrKind,
        timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>,
    ) -> Result<(), CallbackFailure> {
        let latency = timeout.latency().clone();
        latency.app_not_responding_started();
        let result = self.enqueue_anr_inner(process_root, subject, kind, timeout);
        latency.app_not_responding_ended();
        result
    }

    fn enqueue_anr_inner(&self, process_root: ProcessAnrReference, subject: AnrSubject, kind: AnrKind,
        timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>) -> Result<(), CallbackFailure> {
        let current = process_root.anr_fields();
        let should_start = {
            timeout.latency().waiting_on_anr_record_lock_started();
            let mut queue = lock_unpoisoned(&self.inner.anrs);
            timeout.latency().waiting_on_anr_record_lock_ended();
            if current.pid == 0 { return Ok(()); }
            if queue.processing_pid == Some(current.pid) {
                lock_unpoisoned(&self.inner.diagnostics)
                    .push(AppErrorsDiagnostic::DuplicateAnr { pid: current.pid });
                return Ok(());
            }
            if !lock_unpoisoned(&self.inner.temp_dumped_pids).insert(current.pid) {
                return Ok(());
            }
            if queue.queued_pids.contains(&current.pid) { return Ok(()); }
            timeout.latency().early_dump_request_submitted_with_size(
                lock_unpoisoned(&self.inner.temp_dumped_pids).len() as i32);
            let call = PredumpCall { owner: self.inner.clone(), process: current.clone(), timeout: timeout.clone() };
            #[cfg(native_services_image)]
            let first_pid_dump = submit_anr_callable(&self.inner.early_dump_executor, call)?;
            #[cfg(not(native_services_image))]
            let first_pid_dump = submit_anr_callable(&self.inner.early_dump_executor, Callable {
                context: Box::into_raw(Box::new(call)).cast(),
                invoke: predump_call, release: release_predump_call,
            })?;
            timeout.latency().anr_record_placing_on_queue_with_size(queue.records.len() as i32);
            // Original AnrRecord's field initializer samples its timestamp, then the
            // constructor reads the SAME mApp.mPid again. The early dump still uses
            // incomingPid; a concurrent pid change does not rewrite that future.
            let timestamp_uptime_millis=native_framework::native_handler_runtime::uptime_millis();
            let mut recorded=current;
            recorded.pid=process_root.pid();
            queue.queued_pids.insert(recorded.pid);
            queue.records.push_back(AnrRecord { process_root, process: recorded, subject, kind, timeout,
                timestamp_uptime_millis, first_pid_dump });
            if queue.running { false } else { queue.running = true; true }
        };
        if should_start {
            // AnrConsumerThread is an inner Thread retaining its original AnrHelper owner.
            // Constructor/start failure leaves mRunning and the queued records as AOSP does.
            // It does not clear the queue or kill applications to compensate for worker failure.
            let name = "AnrConsumer".to_utf16_vec();
            #[cfg(native_services_image)]
            let thread = unsafe {
                let body = Arc::new(AnrConsumer(self.inner.clone()));
                native_thread_client::Thread::from_construction(
                    native_framework::native_thread::create_named_rust(&name, 0, body))
            };
            #[cfg(not(native_services_image))]
            let thread = {
                let run = native_thread_client::Run {
                    context: Box::into_raw(Box::new(self.inner.clone())).cast(),
                    invoke: run_anr, release: release_anr_run,
                };
                let thread = unsafe { native_thread_client::Thread::create_named(&name, 0, Some(run)) };
                if thread.is_err() {
                    unsafe { release_anr_run(run.context); }
                }
                thread
            };
            let thread = match thread {
                Ok(thread) => thread,
                Err(error) => {
                    let failure = match error.uncaught() {
                        Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                        None => anr_unavailable(format!("AnrConsumer construction: {error:?}")),
                    };
                    lock_unpoisoned(&self.inner.diagnostics).push(
                        AppErrorsDiagnostic::AnrConsumerStartFailed { message: failure.to_string() });
                    return Err(failure);
                }
            };
            let result = unsafe { thread.start() };
            if result.code != 0 {
                let failure = match native_thread_client::start_failure_uncaught(&result) {
                    Some(original) => unsafe { CallbackFailure::from_uncaught(original) },
                    None => anr_unavailable(format!(
                        "AnrConsumer Thread.start: {} (native {})", result.code, result.native_error)),
                };
                lock_unpoisoned(&self.inner.diagnostics).push(
                    AppErrorsDiagnostic::AnrConsumerStartFailed { message: failure.to_string() });
                return Err(failure);
            }
        }
        Ok(())
    }
}

/// Applies API-34's `resetProcessCrashMapLBp` selection to one flattened ProcessMap.
///
/// The process-name portion of the key is intentionally ignored: `resetProcessCrashTime` walks
/// every process-name bucket and selects by full UID/appId exactly as `UserHandle` does.
fn reset_process_crash_map<T>(
    map: &mut BTreeMap<(String, u32), T>,
    reset_entire_user: bool,
    app_id: i32,
    user_id: i32,
) {
    map.retain(|(_, entry_uid), _| {
        !crash_time_entry_matches(*entry_uid, reset_entire_user, app_id, user_id)
    });
}

fn crash_time_entry_matches(
    entry_uid: u32,
    reset_entire_user: bool,
    app_id: i32,
    user_id: i32,
) -> bool {
    if reset_entire_user {
        // `UserHandle.getUserId(entUid) == userId`.
        return i64::from(entry_uid) / i64::from(PER_USER_RANGE) == i64::from(user_id);
    }
    if user_id == USER_ALL {
        // `UserHandle.getAppId(entUid) == appId`.
        return (entry_uid % PER_USER_RANGE) as i32 == app_id;
    }
    // `entUid == UserHandle.getUid(userId, appId)`.  `-1` is the normal unused appId for a user
    // stop, and Java returns it directly rather than composing a UID. The widened calculation
    // preserves the valid Android UID domain without allowing malformed inputs to wrap.
    let target_uid = if app_id >= 0 {
        i64::from(user_id) * i64::from(PER_USER_RANGE) + i64::from(app_id % PER_USER_RANGE_I32)
    } else {
        i64::from(app_id)
    };
    i64::from(entry_uid) == target_uid
}

impl AppErrorsInner {
    fn crash_application_inner(
        &self,
        dependencies: &AppErrorsManagedCrashDependencies,
        caller: AppErrorsManagedCrashCaller,
        receipt: Option<ProcessListManagedCrashReceipt>,
        process_name: &str,
        crash_info: AppErrorsManagedCrashInfo,
    ) -> Result<(), AppErrorsManagedCrashError> {
        let wall_clock_millis = dependencies.policy.wall_clock_millis()?;
        // API-34 calls PackageWatchdog, then `ProcessList.noteAppKill`, before relaunch,
        // controller, ProcessErrorState, dialog, or removal policy. Keep the immutable receipt
        // through that exact boundary; a ProcessSnapshot cannot safely name a recycled
        // application-thread/PID/start-sequence generation.
        let receipt = match receipt {
            Some(receipt) => {
                dependencies
                    .package_watchdog
                    .note_app_crash(receipt.process())?;
                self.processes.note_managed_crash_exit_info_from_receipt(
                    &receipt,
                    managed_crash_exit_classification(&crash_info),
                )
            }
            None => None,
        };
        let process = receipt.as_ref().map(|receipt| receipt.process().clone());
        let report = managed_crash_report(process.as_ref(), process_name, &crash_info, caller);

        let relaunch_reason = dependencies
            .activity
            .compute_relaunch_reason(process.as_ref())?;
        match dependencies.activity.handle_in_activity_controller(
            caller,
            process.as_ref(),
            &report,
            wall_clock_millis,
        )? {
            AppErrorsCrashControllerAction::Handled => return Ok(()),
            AppErrorsCrashControllerAction::ForceKill => {
                if let Some(receipt) = receipt.as_ref() {
                    let result = self.make_app_crashing(dependencies, receipt, &report, false)?;
                    if !result.accepted {
                        // A false result is the non-persistent quick-crash path. The concrete
                        // ProcessList removal has already sent the generation-bound kill before
                        // returning, so a second snapshot-based kill would risk PID reuse.
                    }
                }
                return Ok(());
            }
            AppErrorsCrashControllerAction::Continue => {}
        }

        if relaunch_reason == AppErrorsRelaunchReason::FreeResize {
            return Ok(());
        }
        let Some(receipt) = receipt else {
            return Ok(());
        };
        let Some(receipt) = self
            .processes
            .revalidate_managed_crash_receipt(&receipt)
        else {
            // The D04/controller boundary ran without the AMS lock. Binder death or replacement
            // now owns cleanup; never charge BatteryStats/ActiveServices or mark a new generation.
            return Ok(());
        };
        let process = receipt.process().clone();
        if dependencies
            .process_record
            .has_active_instrumentation(&receipt)?
        {
            return Ok(());
        }
        dependencies.battery_stats.note_process_crash(&process)?;

        let make_result = self.make_app_crashing(dependencies, &receipt, &report, true)?;
        let Some(dialog_data) = make_result.dialog_data else {
            return Ok(());
        };

        let mut read_owner_state = || {
            let state = self.crash_times.lock();
            Ok(AppErrorsCrashDialogOwnerState {
                crash_silenced: state
                    .apps_not_reporting_crashes
                    .contains(&dialog_data.process.package_name),
                previous_dialog_uptime_millis: (!dialog_data.process.isolated)
                    .then(|| {
                        state
                            .process_crash_show_dialog_times
                            .get(&managed_crash_key(&dialog_data.process))
                            .copied()
                    })
                    .flatten(),
            })
        };
        let mut dialog_shown = false;
        let mut on_dialog_shown = |shown_at: i64| {
            if dialog_shown {
                return Err("D04 reported one crash dialog as shown more than once".to_owned());
            }
            dialog_shown = true;
            if !dialog_data.process.isolated {
                self.crash_times.lock()
                    .process_crash_show_dialog_times
                    .insert(managed_crash_key(&dialog_data.process), shown_at);
            }
            Ok(())
        };
        let dialog = dependencies.dialog.resolve(
            AppErrorsCrashDialogRequest {
                process: dialog_data.process.clone(),
                crash_info: crash_info.clone(),
                wall_clock_millis,
                task_id: dialog_data.task_id,
                repeating: dialog_data.repeating,
                restartable_for_service: dialog_data.restartable_for_service,
            },
            &mut read_owner_state,
            &mut on_dialog_shown,
        )?;
        self.apply_crash_dialog_action(
            dependencies,
            &dialog_data,
            &crash_info,
            wall_clock_millis,
            dialog.action,
        ).map_err(Into::into)
    }

    fn make_app_crashing(
        &self,
        dependencies: &AppErrorsManagedCrashDependencies,
        receipt: &ProcessListManagedCrashReceipt,
        report: &AppErrorsManagedCrashReport,
        collect_dialog_data: bool,
    ) -> Result<ManagedCrashMakeResult, AppErrorsManagedCrashError> {
        let receipt = self
            .processes
            .mark_managed_crash_from_receipt(
                receipt,
                super::process::ProcessCrashReport {
                    short_message: report.short_message.clone(),
                    long_message: report.long_message.clone(),
                    stack_trace: report.stack_trace.clone(),
                },
            )
            .ok_or_else(|| "managed-crash ProcessRecord became stale before mark".to_owned())?;
        let marked = receipt.process().clone();
        dependencies
            .process_record
            .start_problem_after_process_record_mark(&receipt, report)?;
        dependencies.activity.stop_freezing_activities(&marked)?;
        #[cfg(target_os="android")]
        {
            let process=self.processes.retained_managed_crash_process(&receipt)
                .ok_or_else(||"managed-crash original receiver disappeared before rear policy".to_owned())?;
            let result=self.handle_app_crash_rear(&process,"force-crash",(report.short_message.clone(),
                report.long_message.clone(),report.stack_trace.clone()),Some(&dependencies.active_services),collect_dialog_data)?;
            Ok(ManagedCrashMakeResult{accepted:result.accepted,
                dialog_data:collect_dialog_data.then_some(ManagedCrashDialogData{receipt,process:marked,
                    task_id:result.task_id,repeating:result.repeating,
                    restartable_for_service:result.restartable_for_service})})
        }
        #[cfg(not(target_os="android"))]
        self.handle_app_crash_rear(dependencies, receipt, report, collect_dialog_data,
            "force-crash", marked).map_err(Into::into)
    }

    #[cfg(not(target_os="android"))]
    /// Original handleAppCrashLSPB rear policy. The crashing-state/startProblem
    /// prefix above is not part of the user-request termination entry.
    fn handle_app_crash_rear(&self, dependencies: &AppErrorsManagedCrashDependencies,
        receipt: ProcessListManagedCrashReceipt, report: &AppErrorsManagedCrashReport,
        collect_dialog_data: bool, reason: &str, marked: ProcessSnapshot)
        -> Result<ManagedCrashMakeResult,String> {
        let policy = dependencies.policy.capture_handle_app_crash_policy()?;
        let restartable_for_service = dependencies
            .active_services
            .increment_service_crash_count_for_managed_crash(
                &receipt,
                u64::try_from(policy.uptime_millis).map_err(|_| {
                    format!("managed-crash uptime {} is negative", policy.uptime_millis)
                })?,
            )?;
        let key = managed_crash_key(&marked);

        // API-34 holds mBadProcessLock across this complete policy. This prevents a concurrent
        // explicit-start reset from splitting the quick-crash decision from its map mutation.
        let mut state = self.crash_times.lock();
        let previous_crash = (!marked.isolated)
            .then(|| state.process_crash_times.get(&key).copied())
            .flatten();
        let previous_persistent_crash = (!marked.isolated)
            .then(|| state.process_crash_times_persistent.get(&key).copied())
            .flatten();
        let quick_crash = previous_crash.map_or(false, |crash| {
            crash_before_deadline(
                policy.uptime_millis,
                crash,
                policy.minimum_crash_interval_millis,
            )
        });
        let over_crash_limit = !marked.isolated
            && state.process_crash_counts.get(&key).map_or(false, |count| {
                crash_before_deadline(
                    policy.uptime_millis,
                    count.0,
                    policy.crash_count_reset_interval_millis,
                ) && count.1 >= policy.crash_count_limit
            });
        let mut task_id = -1;

        if quick_crash || over_crash_limit {
            dependencies
                .event_log
                .process_crashed_too_much(&marked, quick_crash)?;
            dependencies.activity.on_handle_app_crash(&marked)?;
            if !marked.persistent {
                dependencies.event_log.process_marked_bad(&marked)?;
                if !marked.isolated {
                    let previous = self.bad_processes.read()
                        .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                    let mut bad_processes = (*previous).clone();
                    bad_processes.insert(
                        key.clone(),
                        Arc::new(AppErrorsBadProcessInfo {
                            crashed_at_uptime_millis: policy.uptime_millis,
                            short_message: report.short_message.clone(),
                            long_message: report.long_message.clone(),
                            stack_trace: report.stack_trace.clone(),
                        }),
                    );
                    let old = std::mem::replace(&mut *self.bad_processes.write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner), Arc::new(bad_processes));
                    drop(old);
                    state.process_crash_times.remove(&key);
                    state.process_crash_counts.remove(&key);
                }
                let removed_receipt = self
                    .processes
                    .mark_managed_crash_bad_and_removed_from_receipt(&receipt)
                    .ok_or_else(|| {
                        "managed-crash ProcessRecord became stale before bad transition".to_owned()
                    })?;
                let removed = removed_receipt.process().clone();
                if let Some(app_standby) = dependencies.app_standby.as_ref() {
                    app_standby.restrict_buggy_app(&removed)?;
                }
                self.processes
                    .remove_managed_crash_process_from_receipt(
                        &removed_receipt,
                        restartable_for_service,
                    )
                    .ok_or_else(|| {
                        "managed-crash ProcessRecord became stale before removal".to_owned()
                    })?;
                dependencies.activity.resume_top_activities()?;
                if !policy.show_background_errors {
                    return Ok(ManagedCrashMakeResult {
                        accepted: false,
                        dialog_data: None,
                    });
                }
            }
            // AOSP reaches this second resume call for a persistent process and for a non-
            // persistent process when background error UI is enabled.
            dependencies.activity.resume_top_activities()?;
        } else {
            task_id = dependencies
                .activity
                .finish_top_crashed_activities(&marked, reason)?;
        }

        dependencies
            .activity
            .clear_non_system_home_preferred_activities_if_needed(&marked)?;
        if !marked.isolated {
            state
                .process_crash_times
                .insert(key.clone(), policy.uptime_millis);
            state
                .process_crash_times_persistent
                .insert(key.clone(), policy.uptime_millis);
            update_managed_crash_count(&mut state, &key, &policy);
        }
        drop(state);
        dependencies.process_record.post_crash_handler(&receipt)?;

        Ok(ManagedCrashMakeResult {
            accepted: true,
            dialog_data: collect_dialog_data.then_some(ManagedCrashDialogData {
                receipt,
                process: marked,
                task_id,
                repeating: previous_persistent_crash.map_or(false, |crash| {
                    crash_before_deadline(
                        policy.uptime_millis,
                        crash,
                        policy.minimum_crash_interval_millis,
                    )
                }),
                restartable_for_service,
            }),
        })
    }

    #[cfg(target_os="android")]
    fn handle_app_crash_rear(&self,process:&ProcessAnrReference,reason:&str,
        messages:(Option<String>,Option<String>,Option<String>),
        active_services:Option<&ActiveServicesAuthority>,data_present:bool)
        ->Result<CrashRearResult,CallbackFailure>{
        let policy=lock_unpoisoned(&self.anr_policy).clone()
            .ok_or_else(||anr_unavailable("AppErrors production crash policy is not attached"))?;
        let _service = policy.original_service_root()?;
        self.processes.with_activity_manager_monitor(||self.processes.with_process_monitor(||{
            self.handle_app_crash_rear_locked(process,reason,messages,
                active_services,data_present,policy.as_ref())
        }))
    }
    #[cfg(target_os="android")]
    fn handle_app_crash_rear_locked(&self,process:&ProcessAnrReference,reason:&str,
        messages:(Option<String>,Option<String>,Option<String>),
        active_services:Option<&ActiveServicesAuthority>,data_present:bool,policy:&dyn AnrPolicySource)
        ->Result<CrashRearResult,CallbackFailure>{
        let _bad=self.crash_times.monitor.lock();
        let (short_message,long_message,stack_trace)=messages;
        let now=native_framework::native_handler_runtime::uptime_millis() as i64;
        let show_background=policy.show_background_anr_for_current_user()?;
        let key=(process.process_name().to_owned(),process.key().uid);
        let fields=process.anr_fields();
        let isolated=process.is_isolated();
        let persistent=process.is_persistent();
        let (previous,previous_persistent)={let state=self.crash_times.lock();
            if isolated{(None,None)}else{(state.process_crash_times.get(&key).copied(),
                state.process_crash_times_persistent.get(&key).copied())}};
        let restartable=match active_services{
            Some(services)=>services.increment_service_crash_count(&process.service_reference(),now)?,
            None=>policy.increment_service_crash_count(process,now)?,
        };
        let quick=match previous{Some(time)=>now<time.wrapping_add(policy.minimum_crash_interval()?),None=>false};
        let over=if isolated{false}else{
            let count=self.crash_times.lock().process_crash_counts.get(&key).copied();
            match count{Some((time,count))=>now<time.wrapping_add(policy.crash_count_reset_interval()?)
                && count>=policy.crash_count_limit()?,None=>false}};
        let mut task_id=-1;
        let mut repeating=false;
        if quick||over{
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                "ActivityManager",&format!("Process {} has crashed too many times, killing! Reason: {}",
                    process.process_name(),if quick{"crashed quickly"}else{"over process crash limit"}));
            use native_framework::native_event_log_client::EventItem;
            let _=native_framework::native_event_log_client::write_event_array(30_032,Some(&[
                EventItem::Int32(fields.user_id as i32),EventItem::String(process.process_name()),
                EventItem::Int32(process.key().uid as i32)]));
            process.window().on_handle_app_crash()?;
            if !persistent{
                let _=native_framework::native_event_log_client::write_event_array(30_015,Some(&[
                    EventItem::Int32(fields.user_id as i32),EventItem::Int32(process.key().uid as i32),
                    EventItem::String(process.process_name())]));
                if !isolated{
                    let previous=self.bad_processes.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
                    let mut next=(*previous).clone();
                    next.insert(key.clone(),Arc::new(AppErrorsBadProcessInfo{crashed_at_uptime_millis:now,
                        short_message,long_message,stack_trace}));
                    let retired=std::mem::replace(&mut *self.bad_processes.write()
                        .unwrap_or_else(std::sync::PoisonError::into_inner),Arc::new(next));drop(retired);
                    let mut state=self.crash_times.lock();
                    state.process_crash_times.remove(&key);state.process_crash_counts.remove(&key);
                }
                process.mark_bad_and_removed();
                policy.restrict_buggy_app_after_crash(process)?;
                self.processes.remove_process_after_crash(process,restartable)?;
                policy.resume_top_activities_after_crash()?;
                if !show_background{return Ok(CrashRearResult{accepted:false,task_id,repeating,
                    restartable_for_service:restartable});}
            }
            policy.resume_top_activities_after_crash()?;
        }else{
            task_id=process.window().finish_top_crashed_activities(reason)?;
            if data_present{
                repeating=match previous_persistent{Some(time)=>now<time.wrapping_add(policy.minimum_crash_interval()?),None=>false};
            }
        }
        if process.window().is_home_process()&&process.window().has_activities()
            && fields.application_info_flags.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?.public&1==0{
            process.window().clear_package_preferred_for_home_activities()?;
        }
        if !isolated{
            let mut state=self.crash_times.lock();
            state.process_crash_times.insert(key.clone(),now);
            state.process_crash_times_persistent.insert(key.clone(),now);
            let count=state.process_crash_counts.get(&key).copied();
            drop(state);
            let next=match count{Some((time,count))
                if time.wrapping_add(policy.crash_count_reset_interval()?)>=now=>(time,count.wrapping_add(1)),
                _=>(now,1)};
            self.crash_times.lock().process_crash_counts.insert(key,next);
        }
        if process.crash_handler().is_some(){
            let callback=process.crash_handler();
            let handler=lock_unpoisoned(&self.forced_crashes).as_ref().map(|events|events.handler().clone())
                .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            let message=native_framework::native_message::obtain_with_callback(callback);
            unsafe{handler.send_message(message.as_raw())}?;
        }
        Ok(CrashRearResult{accepted:true,task_id,repeating,restartable_for_service:restartable})
    }

    fn apply_crash_dialog_action(
        &self,
        dependencies: &AppErrorsManagedCrashDependencies,
        data: &ManagedCrashDialogData,
        crash_info: &AppErrorsManagedCrashInfo,
        wall_clock_millis: i64,
        action: AppErrorsCrashDialogAction,
    ) -> Result<(), String> {
        dependencies.dialog.note_crash_action(action)?;
        let action = match action {
            AppErrorsCrashDialogAction::Timeout
            | AppErrorsCrashDialogAction::Cancel
            | AppErrorsCrashDialogAction::CannotShow => AppErrorsCrashDialogAction::ForceQuit,
            action => action,
        };
        match action {
            AppErrorsCrashDialogAction::Mute => {
                self.crash_times.lock()
                    .apps_not_reporting_crashes
                    .insert(data.process.package_name.clone());
            }
            AppErrorsCrashDialogAction::Restart => {
                // A process already removed by the quick-crash path is a source-level no-op here.
                // Otherwise remove only the exact receipt generation; never kill by snapshot/PID.
                let _ = self
                    .processes
                    .remove_managed_crash_process_from_receipt(&data.receipt, true);
                if data.task_id >= 0 {
                    if let Err(message) = dependencies.activity.restart_task(data.task_id) {
                        lock_unpoisoned(&self.diagnostics).push(
                            AppErrorsDiagnostic::RestartTaskFailed {
                                task_id: data.task_id,
                                message,
                            },
                        );
                    }
                }
            }
            AppErrorsCrashDialogAction::ForceQuit => {
                // API-34 establishes a second nested clear/restore scope for this response.
                let _force_quit_identity = BinderCallingIdentity::clear();
                dependencies.activity.on_handle_app_crash(&data.process)?;
                if !data.process.persistent {
                    let _ = self
                        .processes
                        .remove_managed_crash_process_from_receipt(&data.receipt, false);
                    dependencies.activity.resume_top_activities()?;
                }
            }
            AppErrorsCrashDialogAction::AppInfo => {
                dependencies
                    .dialog
                    .launch_application_details(&data.process)?;
            }
            AppErrorsCrashDialogAction::ForceQuitAndReport => {
                dependencies.dialog.launch_error_report(
                    &data.process,
                    wall_clock_millis,
                    crash_info,
                )?;
            }
            AppErrorsCrashDialogAction::Timeout
            | AppErrorsCrashDialogAction::Cancel
            | AppErrorsCrashDialogAction::CannotShow => unreachable!(),
        }
        Ok(())
    }

    fn current_process(&self, expected: &ProcessSnapshot) -> Option<ProcessSnapshot> {
        self.processes.snapshot(&expected.key).filter(|current| {
            current.pid == expected.pid
                && current.start_seq == expected.start_seq
                && current.attached
                && current.application_thread == expected.application_thread
        })
    }

    fn force_kill_if_current(&self, expected: &ProcessSnapshot, reason: &str)
        -> Result<(), CallbackFailure> {
        let Some(current) = self.current_process(expected) else {
            return Ok(());
        };
        self.processes
            .kill_and_note_process_died(current.pid, current.key.uid, reason)?;
        Ok(())
    }

    fn consume_anrs(inner: &Arc<Self>) -> Result<(), CallbackFailure> {
        loop {
            let record = {
                let mut queue = lock_unpoisoned(&inner.anrs);
                let Some(record) = queue.records.pop_front() else {
                    queue.processing_pid = None;
                    queue.running = false;
                    return Ok(());
                };
                queue.queued_pids.remove(&record.process.pid);
                queue.processing_pid = Some(record.process.pid);
                record.timeout.latency().anr_records_queue_size_when_popped(queue.records.len() as i32);
                record
            };
            inner.process_anr(record)?;
            let mut queue = lock_unpoisoned(&inner.anrs);
            queue.processing_pid = None;
        }
    }

    fn process_anr(&self, record: AnrRecord) -> Result<(), CallbackFailure> {
        // The queued record is a strong root of the original allocation, independently of
        // ProcessMap/PID-map removal. Moving it into process_anr_record transfers
        // that same ownership; an owned failure does not extend the process lifetime.
        // AnrRecord.appNotResponding starts only after the consumer PID check.
        if record.process_root.pid() != record.process.pid {
            lock_unpoisoned(&self.diagnostics).push(AppErrorsDiagnostic::StaleAnr {pid:record.process.pid});
            return Ok(());
        }
        let only_dump_self=native_framework::native_handler_runtime::uptime_millis()
            .wrapping_sub(record.timestamp_uptime_millis)>10_000;
        let latency = record.timeout.latency().clone();
        latency.anr_processing_started();
        let result = self.process_anr_record(record, only_dump_self);
        latency.anr_processing_ended();
        result
    }

    fn process_anr_record(&self, record: AnrRecord, only_dump_self:bool) -> Result<(), CallbackFailure> {
        let policy = lock_unpoisoned(&self.anr_policy).clone().ok_or_else(|| {
            lock_unpoisoned(&self.diagnostics)
                .push(AppErrorsDiagnostic::AnrPolicyUnavailable { pid: record.process_root.pid() });
            anr_unavailable("ANR process-error policy is not attached")
        })?;
        let latency = record.timeout.latency();
        let reason = record.timeout.reason_units();
        policy.app_early_not_responding(&record.process_root, reason)?;
        let anr_time = native_framework::native_handler_runtime::uptime_millis() as i64;
        let cpu_update = policy.start_cpu_update(&self.auxiliary_executor, latency.clone())?;
        // Original final pid local is read from mApp after early controller/CPU submit,
        // with no second incoming-pid/startSeq/ProcessMap validation.
        let pid = record.process_root.pid();
        latency.waiting_on_ams_lock_started();
        let marked = self.processes.with_activity_manager_monitor(|| {
            latency.waiting_on_ams_lock_ended();
            let shutdown = policy.is_shutting_down()?;
            let Some(marked) = self.processes.begin_anr(&record.process_root, pid, reason, shutdown, latency)
                else { return Ok::<_, CallbackFailure>(None); };
            let error_id = policy.anr_marked(&marked, reason)?;
            let silent = policy.is_silent_anr(&record.process_root)?;
            let parent=match &record.subject { AnrSubject::InputDispatching(context)=>context.parent_process.as_ref(), _=>None };
            let (first, last) = self.processes.anr_trace_pids(&marked, silent, only_dump_self, parent);
            Ok(Some((marked, silent, first, last, error_id)))
        })?;
        let Some((marked, silent, first_pids, last_pids, error_id)) = marked else {
            latency.anr_skipped_process_error_state_record_app_not_responding(); return Ok(()); };
        let selection=std::cell::RefCell::new((None,0,false));
        let prepare_report_before_psi=|| {
            let frozen=record.process_root.with_report_fields(|fields|fields.frozen);
            let info=match &record.subject {AnrSubject::InputDispatching(context)=>context.application_info.as_ref(),_=>None};
            let controller=policy.anr_controller(info)?;
            let mut delay=0;
            if let Some(controller)=controller.as_ref() {
                let info=info.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
                let fields=info.get().generated_fields().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
                let package=&fields.package_name;
                let uid=info.get().uid();
                delay=controller.get_anr_delay_millis(package,uid)?;
                controller.on_anr_delay_started(package,uid)?;
                let mut message=format!("ANR delay of {delay}ms started for ").to_utf16_vec();
                message.extend_from_slice(package);
                native_framework::native_log_output::info_nullable(native_framework::native_log_output::SYSTEM,
                    Some(&"ActivityManager".to_utf16_vec()),Some(&message))?;
            }
            *selection.borrow_mut()=(controller,delay,frozen);
            Ok(())
        };
        let collection = self.anr_traces.collect(&AnrTraceRequest {
            prepare_report_before_psi: &prepare_report_before_psi,
            process: &marked, root: &record.process_root, reason,
            first_pids: &first_pids, last_pids: &last_pids, silent, only_dump_self, anr_time, latency,
        }, &self.auxiliary_executor, &record.first_pid_dump)?;
        let (controller,dialog_delay_ms,frozen_at_report_header)=selection.into_inner();
        let report = AnrReport {
            controller, dialog_delay_ms, frozen_at_report_header,
            process: marked,
            process_root: record.process_root.clone(),
            subject: record.subject,
            kind: record.kind,
            reason: reason.to_owned(),
            timeout: record.timeout.clone(),
            collection, cpu_update, anr_time, error_id,
            only_dump_self,
            silent_at_collection: silent,
        };
        let action = policy.on_anr(&report)?;
        if action == AnrAction::Kill {
            self.processes.with_activity_manager_monitor(|| {
                self.processes.kill_anr_process(&record.process_root)
            })?;
        }
        Ok(())
    }

}

impl AppErrorsAuthority {
    /// InputDispatcher's same retained ProcessRecord and TimeoutRecord enter the original queue.
    pub fn app_not_responding_for_input(&self, process: ProcessAnrReference, context: InputAnrContext,
        timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>) -> Result<(),CallbackFailure> {
        self.enqueue_anr(process,AnrSubject::InputDispatching(context),AnrKind::InputDispatching,timeout)
    }
    /// API-34 `AnrHelper.appNotResponding(TimeoutRecord.forContentProvider(...))` using the
    /// same retained ProcessRecord, queue, original PID check and production policy.
    pub fn app_not_responding_for_content_provider(
        &self,
        process_root: ProcessAnrReference,
        component: String,
        timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>,
    ) -> Result<(), CallbackFailure> {
        self.enqueue_anr(
            process_root,
            AnrSubject::ContentProvider(component),
            AnrKind::ContentProvider,
            timeout,
        )
    }

    /// JobServiceContext's AMI call enters this existing queue/trace/policy path.
    /// Keep the record itself alive through queue rejection, processing and report
    /// release rather than replacing it with a newly sampled timeout or a component.
    pub fn app_not_responding_for_job_service(&self, process_root: ProcessAnrReference,
        timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>)
        -> Result<(), CallbackFailure> {
        self.enqueue_anr(process_root, AnrSubject::JobService(timeout.clone()), AnrKind::JobService, timeout)
    }
}

impl ServiceAnrSource for AppErrorsAuthority {
    fn app_not_responding_for_service(&self, process_root: ProcessAnrReference, component: ComponentName,
        timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>)
        -> Result<(), CallbackFailure> {
        self.enqueue_anr(
            process_root,
            AnrSubject::Service(component),
            AnrKind::ExecutingService,
            timeout,
        )
    }

    fn crash_foreground_service_did_not_start(
        &self,
        process: ProcessSnapshot,
        component: ComponentName,
    ) -> Result<(), CallbackFailure> {
        self.schedule_remote_crash(
            process,
            format!(
                "Context.startForegroundService() did not then call Service.startForeground(): {component}"
            ),
            FOREGROUND_SERVICE_DID_NOT_START_EXCEPTION_TYPE,
            component.flatten_to_short_string().into_bytes(),
            false,
        )
    }

    fn crash_bad_foreground_service_notification(
        &self,
        process: ProcessSnapshot,
        _component: ComponentName,
        message: String,
    ) -> Result<(), CallbackFailure> {
        self.schedule_remote_crash(
            process,
            format!("Bad notification for startForeground: {message}"),
            CANNOT_POST_FOREGROUND_SERVICE_NOTIFICATION_EXCEPTION_TYPE,
            Vec::new(),
            true,
        )
    }

    fn app_not_responding_for_short_fgs(&self, process_root: ProcessAnrReference, component: ComponentName,
        timeout: Arc<native_framework::native_timeout_record::TimeoutRecord>)
        -> Result<(), CallbackFailure> {
        self.enqueue_anr(
            process_root,
            AnrSubject::Service(component),
            AnrKind::ShortForegroundService,
            timeout,
        )
    }
}

impl BroadcastAnrSource for AppErrorsAuthority {
    fn app_not_responding(&self, timeout: BroadcastReceiverTimeout) -> Result<(), CallbackFailure> {
        // BroadcastQueue already made the receiver terminal and supplied the exact live process
        // generation. AppErrors performs its own current-generation check before queueing trace
        // collection, then revalidates again on AnrConsumer immediately before policy/effects.
        self.enqueue_anr(
            timeout.process,
            AnrSubject::BroadcastReceiver {
                intent: Box::new(timeout.intent),
                receiver_package: timeout.receiver_package,
                receiver_class: timeout.receiver_class,
            },
            AnrKind::BroadcastReceiver,
            timeout.timeout,
        )
    }
}
