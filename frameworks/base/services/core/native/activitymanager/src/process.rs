// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 `ProcessList` start/attach/death state on AMS's existing lock and Handlers.
//!
//! Native-only process creation replaces the Zygote transport, not ActivityManager semantics:
//! process-name/UID identity, monotonic start sequence, asynchronous `procStart`, PID collision
//! handling, attach validation, timeout, stale-result killing, and persistent restart remain owned
//! here. The injected spawner owns only the final OS create/kill operation.

#![allow(missing_docs)]

#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::app_errors::AppErrorsNativeCrashProcessFacts;
use super::app_exit_info::{
    AppExitInfoAuthority, AppExitInfoError, AppExitInfoInvalidStart, AppExitInfoKill,
    AppExitInfoManagedCrash, AppExitInfoNativeCrash, AppExitInfoProcessDied, AppExitInfoSink,
    SUBREASON_UNKNOWN, SUBREASON_UNDELIVERED_BROADCAST,
};
use super::background_start::{BackgroundStartPrivilegeEntity, BackgroundStartPrivileges,
    ProcessBackgroundStartPrivileges};
use super::broadcast::BroadcastReceiverLaunchSource;
use super::device_idle::{ActivityManagerDeviceIdleAuthority, PendingTempAllowlists};
#[cfg(target_os = "android")]
use super::content_provider::ActivityManagerContentProviderAuthority;
#[cfg(target_os = "android")]
use super::content_provider::{ProviderConnectionReference, ProviderOomReference};
use super::state::{ActivityManagerState, SharedActivityManagerState};
use super::uid_observer::{UidObserverError, UidRecordBinding, UidRecordHandle, UidStateAuthority};
use binder::SpIBinder;
use native_framework::native_throwable_sdk;
use native_framework::native_binder_death::BinderDeathRecipient;
#[cfg(native_services_image)]
use crate::native_activity_task_manager::{ActivityTaskManagerLocalServiceLease as ActivityTaskManagerInternal, WindowProcessHandle};
#[cfg(not(native_services_image))]
use crate::native_activity_task_manager_internal_client::{ActivityTaskManagerInternal, WindowProcessHandle};
use native_framework::native_handler_runtime::{
    uptime_millis, CallbackFailure, Handler, HandlerError, HandlerExecutor, MessageOptions, ObjectToken,
    TypedEventDispatcher, TypedHandler,
};
use crate::native_package_state::abi::{
    AbiBitness, PackageProcessInstructionSet, PackageProcessInstructionSetKind,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

extern "C" {
    fn native_activity_manager_log_uid_running(uid: i32);
    fn native_activity_manager_log_uid_stopped(uid: i32);
}

#[path = "process_names.rs"]
mod process_names;
use process_names::{ProcessNames, ProcessRecordMap};
#[path = "process_pids.rs"]
mod process_pids;
use process_pids::{ProcessPidMap, RemovedRecordLease};
#[path = "process_changes.rs"]
mod process_changes;

pub(crate) type ProcessLifecyclePostAction =
    Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send + 'static>;
pub enum CoreSettingsCallbackError {
    Original(CallbackFailure),
    Binder(binder::Status),
}
type ProcessProviderCleanupAction =
    Box<dyn FnOnce() -> Result<bool, CallbackFailure> + Send + 'static>;

/// Existing Native wiring/input diagnostics have no producer Throwable readout. Keep their
/// owned value distinct from actual ATMS callback failures, without guessing class or stack.
#[derive(Debug)]
struct PermissionChangeKillDiagnostic(String);
impl fmt::Display for PermissionChangeKillDiagnostic {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result { out.write_str(&self.0) }
}
impl std::error::Error for PermissionChangeKillDiagnostic {}
fn permission_change_kill_diagnostic(message: String) -> CallbackFailure {
    CallbackFailure::new(PermissionChangeKillDiagnostic(message))
}

// The original cleanup calls are separate sequence points, not constructor-order
// fanout. All retains the legacy consumers outside ordinary appDied and the
// original PID/thread replacement entries; those select each phase explicitly.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum ProcessDeathPhase {
    All,
    BeforeCleanup,
    Receivers,
    Optimizer,
    Broadcast,
    Services,
    Backup,
    AfterCleanup,
}

// The original cleanUpApplicationRecordLocked arguments for the two replacement
// callers. These are call-local decisions, not another process lifecycle state.
#[derive(Clone, Copy)]
struct ReplacementCleanup {
    restarting: bool,
    allow_restart: bool,
    replacing_pid: bool,
}

/// Original AMS handleProcessStartOrKillTimeout's call-local isKillTimeout arm.
/// A kill timeout cleans the retained successor, even if its name-map row changed.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum ProcessStartTimeoutPhase { Providers, Services, Broadcast }

#[derive(Clone, Copy)]
pub(crate) enum ProcessStartTimeoutTarget<'a> {
    Start(&'a ProcessSnapshot, &'a ProcessServiceReference),
    PredecessorSuccessor(&'a ProcessServiceReference, ProcessStartTimeoutPhase),
}
impl<'a> ProcessStartTimeoutTarget<'a> {
    pub(crate) fn record(self) -> &'a ProcessServiceReference {
        match self { Self::Start(_, record) | Self::PredecessorSuccessor(record, _) => record }
    }
}

pub(crate) trait ProcessLifecycleHooks: Send + Sync + 'static {
    fn process_started_locked(
        &self,
        _state: &mut ActivityManagerState,
        _process: &ProcessSnapshot,
    ) -> Option<ProcessLifecyclePostAction> {
        None
    }

    /// Synchronous finish-attach callback under the caller's AMS owner monitor.
    /// Only borrow mutable data while preparing this owner's work; release that
    /// borrow before executing it or allowing the next owner to observe state.
    fn process_finished_attach(
        &self,
        state: &SharedActivityManagerState,
        process: &ProcessSnapshot,
        record: &ProcessServiceReference,
    ) -> Result<bool, CallbackFailure>;

    /// Runs after ATMS, Services, Broadcast and Backup. Only the original final OOM fallback
    /// consumes `did_something`; component owners do not acquire a second attach authority.
    fn process_finished_attach_post(&self, _did_something: bool) {}

    fn process_died_locked(
        &self,
        state: &mut ActivityManagerState,
        death: &ProcessDeathResult,
        allow_restart: bool,
        phase: ProcessDeathPhase,
    ) -> Option<ProcessLifecyclePostAction>;

    // ProcessProviderRecord.onCleanupApplicationRecordLocked's return value is
    // an AMS cleanup local, not a persistent restart flag or another registry.
    // Other original components do not implement this PPR operation.
    fn process_provider_cleanup_locked(&self, _state: &mut ActivityManagerState,
        _death: &ProcessDeathResult, _allow_restart: bool)
        -> Option<ProcessProviderCleanupAction> { None }

    fn process_provider_restart(&self, _app: &ProcessServiceReference)
        -> Result<(), CallbackFailure> { Ok(()) }

    fn process_start_timed_out_locked(
        &self,
        state: &mut ActivityManagerState,
        target: ProcessStartTimeoutTarget<'_>,
    ) -> Option<ProcessLifecyclePostAction>;
}

/// ProcessList has one AOSP lifecycle fan-out point, but several component owners consume it.
/// Keep the fan-out inside that owner instead of letting the last constructed owner replace the
/// hooks installed by an earlier one.
struct ChainedProcessLifecycleHooks {
    first: Arc<dyn ProcessLifecycleHooks>,
    second: Arc<dyn ProcessLifecycleHooks>,
}

fn chain_post_actions(
    first: Option<ProcessLifecyclePostAction>,
    second: Option<ProcessLifecyclePostAction>,
) -> Option<ProcessLifecyclePostAction> {
    match (first, second) {
        (None, None) => None,
        (Some(action), None) | (None, Some(action)) => Some(action),
        (Some(first), Some(second)) => Some(Box::new(move || {
            first()?;
            second()
        })),
    }
}

impl ProcessLifecycleHooks for ChainedProcessLifecycleHooks {
    fn process_started_locked(
        &self,
        state: &mut ActivityManagerState,
        process: &ProcessSnapshot,
    ) -> Option<ProcessLifecyclePostAction> {
        let first = self.first.process_started_locked(state, process);
        let second = self.second.process_started_locked(state, process);
        chain_post_actions(first, second)
    }

    fn process_finished_attach(
        &self,
        state: &SharedActivityManagerState,
        process: &ProcessSnapshot,
        record: &ProcessServiceReference,
    ) -> Result<bool, CallbackFailure> {
        let first = self.first.process_finished_attach(state, process, record)?;
        let second = self.second.process_finished_attach(state, process, record)?;
        Ok(first || second)
    }

    fn process_finished_attach_post(&self, did_something: bool) {
        self.first.process_finished_attach_post(did_something);
        self.second.process_finished_attach_post(did_something);
    }

    fn process_died_locked(
        &self,
        state: &mut ActivityManagerState,
        death: &ProcessDeathResult,
        allow_restart: bool,
        phase: ProcessDeathPhase,
    ) -> Option<ProcessLifecyclePostAction> {
        let first = self.first.process_died_locked(state, death, allow_restart, phase);
        let second = self.second.process_died_locked(state, death, allow_restart, phase);
        chain_post_actions(first, second)
    }

    fn process_start_timed_out_locked(
        &self,
        state: &mut ActivityManagerState,
        target: ProcessStartTimeoutTarget<'_>,
    ) -> Option<ProcessLifecyclePostAction> {
        let first = self.first.process_start_timed_out_locked(state, target);
        let second = self.second.process_start_timed_out_locked(state, target);
        chain_post_actions(first, second)
    }

    fn process_provider_cleanup_locked(&self, state: &mut ActivityManagerState,
        death: &ProcessDeathResult, allow_restart: bool)
        -> Option<ProcessProviderCleanupAction> {
        let first = self.first.process_provider_cleanup_locked(state, death, allow_restart);
        let second = self.second.process_provider_cleanup_locked(state, death, allow_restart);
        match (first, second) {
            (None, None) => None,
            (Some(action), None) | (None, Some(action)) => Some(action),
            (Some(first), Some(second)) => Some(Box::new(move || {
                let first = first()?;
                let second = second()?;
                Ok(first || second)
            })),
        }
    }

    fn process_provider_restart(&self, app: &ProcessServiceReference)
        -> Result<(), CallbackFailure> {
        self.first.process_provider_restart(app)?;
        self.second.process_provider_restart(app)
    }
}

#[cfg(target_os = "android")]
struct ContentProviderProcessLifecycleHooks {
    authority: Weak<ActivityManagerContentProviderAuthority>,
}

#[cfg(target_os = "android")]
impl ProcessLifecycleHooks for ContentProviderProcessLifecycleHooks {
    fn process_finished_attach(
        &self,
        _state: &SharedActivityManagerState,
        _process: &ProcessSnapshot,
        _record: &ProcessServiceReference,
    ) -> Result<bool, CallbackFailure> { Ok(false) }

    fn process_died_locked(
        &self,
        state: &mut ActivityManagerState,
        death: &ProcessDeathResult,
        allow_restart: bool,
        phase: ProcessDeathPhase,
    ) -> Option<ProcessLifecyclePostAction> {
        if phase != ProcessDeathPhase::All { return None; }
        self.process_provider_cleanup_locked(state, death, allow_restart)
            .map(|action| Box::new(move || action().map(|_| ())) as ProcessLifecyclePostAction)
    }

    fn process_provider_cleanup_locked(&self, _state: &mut ActivityManagerState,
        death: &ProcessDeathResult, allow_restart: bool)
        -> Option<ProcessProviderCleanupAction> {
        let authority = self.authority.clone();
        let process = death.dead_process.clone();
        let record = death.record.clone();
        Some(Box::new(move || {
            let authority = authority.upgrade().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "AMS ContentProviderHelper released before PPR cleanup")))?;
            authority.process_died(&process, &record, allow_restart)
        }))
    }

    fn process_provider_restart(&self, app: &ProcessServiceReference)
        -> Result<(), CallbackFailure> {
        let authority = self.authority.upgrade().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "AMS ContentProviderHelper released before app restart")))?;
        authority.cancel_publish_timeouts_for_restart(app)
    }

    fn process_start_timed_out_locked(
        &self,
        _state: &mut ActivityManagerState,
        target: ProcessStartTimeoutTarget<'_>,
    ) -> Option<ProcessLifecyclePostAction> {
        if matches!(target, ProcessStartTimeoutTarget::PredecessorSuccessor(_, phase)
            if phase != ProcessStartTimeoutPhase::Providers) { return None; }
        let authority = self.authority.clone();
        let record = target.record().clone();
        let process = match target {
            ProcessStartTimeoutTarget::Start(process, _) => Some(process.clone()),
            ProcessStartTimeoutTarget::PredecessorSuccessor(_, _) => None,
        };
        Some(Box::new(move || {
            let authority = authority.upgrade().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "AMS ContentProviderHelper released during process timeout")))?;
            if let Some(process) = process {
                authority.process_died(&process, &record, false)?;
            } else {
                authority.cleanup_launching_providers(&record, true)?;
            }
            Ok(())
        }))
    }
}

/// Android 14 normal process-start timeout (`PROC_START_TIMEOUT`).
pub const PROCESS_START_TIMEOUT_MILLIS: u64 = 10_000;
/// Android 14 process-start timeout when the app is launched through a wrapper.
pub const PROCESS_START_TIMEOUT_WITH_WRAPPER_MILLIS: u64 = 1_200_000;

const PER_USER_RANGE: u32 = 100_000;
const FIRST_APPLICATION_APP_ID: u32 = 10_000;
const LAST_APPLICATION_APP_ID: u32 = 19_999;
const FIRST_SDK_SANDBOX_APP_ID: u32 = 20_000;
const LAST_SDK_SANDBOX_APP_ID: u32 = 29_999;
const AID_SDCARD_RW: u32 = 1_015;
const AID_MEDIA_RW: u32 = 1_023;
const AID_EXTERNAL_STORAGE: u32 = 1_077;
const AID_EXT_DATA_RW: u32 = 1_078;
const AID_EXT_OBB_RW: u32 = 1_079;
const USER_ALL: i32 = -1;
const FIRST_ISOLATED_APP_ID: u32 = 99_000;
const LAST_ISOLATED_APP_ID: u32 = 99_999;
const BINDER_FREEZE_TIMEOUT_MILLIS: u32 = 10;
const EAGAIN: i32 = 11;
/// Private nonzero capability identity for the one `startSeq == 0` system-server
/// ProcessRecord. Ordinary start sequences reserve this value, so a system-provider publication
/// token can never resolve to a later app process generation.
pub const SYSTEM_PROCESS_CONTENT_PROVIDER_TOKEN_ID: u64 = u64::MAX;
const SYSTEM_PROCESS_UID: u32 = 1_000;
const SYSTEM_PROCESS_USER_ID: u32 = 0;

/// Android `ProcessList.SCHED_GROUP_BACKGROUND`.
pub const SCHED_GROUP_BACKGROUND: i32 = 0;
/// Android `ProcessList.SCHED_GROUP_RESTRICTED`.
pub const SCHED_GROUP_RESTRICTED: i32 = 1;
/// Android `ProcessList.SCHED_GROUP_DEFAULT`.
pub const SCHED_GROUP_DEFAULT: i32 = 2;
/// Android `ProcessList.SCHED_GROUP_TOP_APP`.
pub const SCHED_GROUP_TOP_APP: i32 = 3;
/// Android `ProcessList.SCHED_GROUP_TOP_APP_BOUND`.
pub const SCHED_GROUP_TOP_APP_BOUND: i32 = 4;

pub const UNKNOWN_ADJ: i32 = 1001;
pub(crate) const INVALID_ADJ: i32 = -10_000;
pub const CACHED_APP_MAX_ADJ: i32 = 999;
pub const CACHED_APP_MIN_ADJ: i32 = 900;
pub const SERVICE_B_ADJ: i32 = 800;
pub const HEAVY_WEIGHT_APP_ADJ: i32 = 400;
pub const PERCEPTIBLE_RECENT_FOREGROUND_APP_ADJ: i32 = 50;
pub const PREVIOUS_APP_ADJ: i32 = 700;
pub const HOME_APP_ADJ: i32 = 600;
pub const SERVICE_ADJ: i32 = 500;
pub const BACKUP_APP_ADJ: i32 = 300;
pub const PERCEPTIBLE_LOW_APP_ADJ: i32 = 250;
pub const PERCEPTIBLE_MEDIUM_APP_ADJ: i32 = 225;
pub const PERCEPTIBLE_APP_ADJ: i32 = 200;
pub const VISIBLE_APP_ADJ: i32 = 100;
pub const FOREGROUND_APP_ADJ: i32 = 0;
pub const PERSISTENT_SERVICE_ADJ: i32 = -700;
pub const PERSISTENT_PROC_ADJ: i32 = -800;
pub const SYSTEM_ADJ: i32 = -900;

pub const PROCESS_STATE_PERSISTENT: i32 = 0;
pub const PROCESS_STATE_PERSISTENT_UI: i32 = 1;
pub const PROCESS_STATE_TOP: i32 = 2;
pub const PROCESS_STATE_BOUND_TOP: i32 = 3;
pub const PROCESS_STATE_FOREGROUND_SERVICE: i32 = 4;
pub const PROCESS_STATE_BOUND_FOREGROUND_SERVICE: i32 = 5;
pub const PROCESS_STATE_IMPORTANT_FOREGROUND: i32 = 6;
pub const PROCESS_STATE_IMPORTANT_BACKGROUND: i32 = 7;
pub const PROCESS_STATE_TRANSIENT_BACKGROUND: i32 = 8;
pub const PROCESS_STATE_BACKUP: i32 = 9;
pub const PROCESS_STATE_SERVICE: i32 = 10;
pub const PROCESS_STATE_RECEIVER: i32 = 11;
pub const PROCESS_STATE_TOP_SLEEPING: i32 = 12;
pub const PROCESS_STATE_HEAVY_WEIGHT: i32 = 13;
pub const PROCESS_STATE_HOME: i32 = 14;
pub const PROCESS_STATE_LAST_ACTIVITY: i32 = 15;
pub const PROCESS_STATE_CACHED_ACTIVITY: i32 = 16;
pub const PROCESS_STATE_CACHED_ACTIVITY_CLIENT: i32 = 17;
pub const PROCESS_STATE_CACHED_RECENT: i32 = 18;
pub const PROCESS_STATE_CACHED_EMPTY: i32 = 19;
pub const PROCESS_STATE_NONEXISTENT: i32 = 20;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn current_time_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// API-34 `ProcessCpuTracker.getCpuDelayTimeForPid`: the second schedstat field is cumulative
/// runqueue wait time in nanoseconds. Unlike the profile collector, this is a direct per-call
/// kernel read and carries no sampling state or background-thread dependency.
fn read_cpu_delay_time_millis(pid: i32) -> Result<u64, ProcessCpuDelayTimeError> {
    if pid <= 0 {
        return Err(ProcessCpuDelayTimeError::InvalidPid(pid));
    }
    let schedstat = fs::read_to_string(format!("/proc/{pid}/schedstat")).map_err(|error| {
        ProcessCpuDelayTimeError::ReadFailed {
            pid,
            message: error.to_string(),
        }
    })?;
    let delay_nanos = schedstat
        .split_ascii_whitespace()
        .nth(1)
        .ok_or(ProcessCpuDelayTimeError::MalformedSchedstat { pid })?
        .parse::<u64>()
        .map_err(|_| ProcessCpuDelayTimeError::MalformedSchedstat { pid })?;
    Ok(delay_nanos / 1_000_000)
}

fn process_state_to_importance(process_state: i32) -> i32 {
    if process_state == PROCESS_STATE_NONEXISTENT {
        1_000
    } else if process_state >= PROCESS_STATE_HOME {
        400
    } else if process_state == PROCESS_STATE_HEAVY_WEIGHT {
        350
    } else if process_state >= PROCESS_STATE_TOP_SLEEPING {
        325
    } else if process_state >= PROCESS_STATE_SERVICE {
        300
    } else if process_state >= PROCESS_STATE_TRANSIENT_BACKGROUND {
        230
    } else if process_state >= PROCESS_STATE_IMPORTANT_FOREGROUND {
        200
    } else if process_state >= PROCESS_STATE_FOREGROUND_SERVICE {
        125
    } else {
        100
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ProcessKey {
    pub process_name: String,
    pub uid: u32,
}

impl ProcessKey {
    pub fn new(process_name: impl Into<String>, uid: u32) -> Self {
        Self {
            process_name: process_name.into(),
            uid,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostingType {
    System,
    Activity,
    TopActivity,
    NextActivity,
    NextTopActivity,
    Service,
    Broadcast,
    ContentProvider,
    Backup,
    Instrumentation,
    AddedApplication,
    OnHold,
    Restart,
    LinkFail,
    Other,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostingRecord {
    pub hosting_type: HostingType,
    pub name: Option<String>,
    pub action: Option<String>,
    pub defining_package_name: Option<String>,
    pub defining_process_name: Option<String>,
}

impl HostingRecord {
    pub fn new(hosting_type: HostingType, name: Option<String>) -> Self {
        Self {
            hosting_type,
            name,
            action: None,
            defining_package_name: None,
            defining_process_name: None,
        }
    }
}

/// Original ApplicationInfo flag words, supplied by Package rather than reconstructed by AMS.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessApplicationInfoFlags {
    /// ApplicationInfo.flags, including the Package-projected per-user bits.
    pub public: u32,
    /// ApplicationInfo.privateFlags, including instant/hidden/virtual-preload state.
    pub private: u32,
}

/// Package/Permission/Storage-resolved facts passed to the no-Zygote Native process creator.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessStartSpec {
    pub key: ProcessKey,
    /// The ApplicationInfo selected when this canonical ProcessRecord is created.
    pub application_info_flags: ProcessApplicationInfoFlags,
    /// Actual Linux UID passed to specialization. For an isolated process this differs from the
    /// package's `ApplicationInfo.uid`.
    pub start_uid: u32,
    /// Package/ApplicationInfo UID used for attribution, compatibility and shared-isolated lookup.
    pub package_uid: u32,
    pub package_name: String,
    /// Original ApplicationInfo.scanSourceDir returned by getCodePath, from this same query.
    pub application_code_path: Option<String>,
    /// Original label/resources fields of this SAME ApplicationInfo.
    pub application_label_fields: native_framework::native_application_info_client::ApplicationLabelFields,
    /// Defining ApplicationInfo package used only for Native memory-safety properties/compat.
    pub memory_safety_package_name: String,
    /// Defining ApplicationInfo UID paired with `memory_safety_package_name`.
    pub memory_safety_uid: u32,
    /// App-owned executable that statically links the shared ActivityThread Runtime.
    pub runtime_path: String,
    pub user_id: u32,
    pub target_sdk_version: i32,
    /// Original ApplicationInfo.longVersionCode retained for ProcessStats package/version keys.
    pub long_version_code: Option<i64>,
    pub disabled_compat_changes: Vec<i64>,
    pub gids: Vec<u32>,
    pub se_info: String,
    /// API-34 `Zygote.MOUNT_EXTERNAL_*` mode resolved by Package/Permission/Storage owners.
    pub mount_external: i32,
    /// Package manifest `ApplicationInfo.FLAG_DEBUGGABLE`, consumed by specialization.
    pub debuggable: bool,
    /// Package manifest profileable-by-shell bit, consumed by specialization.
    pub profileable_from_shell: bool,
    /// Whether PackageManager marks this as a system application.
    pub system_app: bool,
    /// Effective manifest `ApplicationInfo.GWP_ASAN_*` mode (`-1`, `0`, or `1`).
    pub gwp_asan_mode: i32,
    /// Effective manifest `ApplicationInfo.MEMTAG_*` mode; `-1` retains the platform default.
    pub memtag_mode: i32,
    /// Manifest `ApplicationInfo.allowsNativeHeapPointerTagging()` from Package's generation.
    pub allows_native_heap_pointer_tagging: bool,
    /// Package-selected target ISA, preserving system-default selection and authoritative bitness.
    pub target_instruction_set: PackageProcessInstructionSet,
    /// Effective manifest `ApplicationInfo.ZEROINIT_*` mode (`-1`, `0`, or `1`).
    pub native_heap_zero_initialized: i32,
    /// PlatformCompat-derived Native memory-safety flags consumed only by specialization.
    pub native_memory_safety_flags: u32,
    /// Process-local permissions denied by the manifest `<process>` declaration.
    pub denied_permissions: Vec<String>,
    pub persistent: bool,
    pub isolated: bool,
    pub sdk_sandbox: bool,
}

impl ProcessStartSpec {
    /// ELF class selected by Package's authoritative ABI projection for this process start.
    /// The OS launcher consumes this narrow value without importing or reconstructing Package's
    /// ABI state.
    pub fn target_elf_class(&self) -> i32 {
        match self.target_instruction_set.bitness() {
            AbiBitness::Bit32 => 32,
            AbiBitness::Bit64 => 64,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessSpawnRequest {
    pub spec: ProcessStartSpec,
    pub hosting: HostingRecord,
    pub start_seq: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessSpawnResult {
    pub pid: i32,
    pub using_wrapper: bool,
}

/// Final OS boundary. Production uses the Native app-process launcher; tests use scripted spawn.
pub trait ProcessSpawner: Send + Sync + 'static {
    fn spawn(&self, request: &ProcessSpawnRequest) -> Result<ProcessSpawnResult, ProcessStartError>;
    fn kill(&self, pid: i32, uid: u32, reason: &str) -> Result<(), String>;

    /// Pins an inbound Binder caller before AMS compares its PID/start sequence.
    fn pin_generation(&self, _pid: i32, _uid: u32, _start_seq: u64) -> Result<(), String> {
        Ok(())
    }

    /// Signals only the process generation returned for this exact start sequence.
    fn kill_generation(
        &self,
        pid: i32,
        uid: u32,
        _start_seq: u64,
        reason: &str,
    ) -> Result<(), String> {
        self.kill(pid, uid, reason)
    }

    /// Releases a generation pin after an observed death or non-killing removal.
    fn release_generation(&self, _pid: i32, _uid: u32, _start_seq: u64) {}
}

/// The original live ActivityManagerConstants.mProcessKillTimeoutMs, read at each wait.
pub trait ProcessKillTimeoutSource: Send + Sync + 'static {
    fn process_kill_timeout_millis(&self) -> i64;
}

/// ProcessList's narrow kernel side effects owned by `ActivityManager:kill` and lmkd.
pub trait ProcessKernelSource: Send + Sync + 'static {
    fn kill_process_group(&self, uid: u32, pid: i32) -> Result<(), String>;
    /// Original ProcessList.killProcessGroup asynchronous ingress: post false is ignored,
    /// while a real unchecked failure keeps its original callback carrier.
    fn schedule_kill_process_group(&self, uid: u32, pid: i32) -> Result<(), CallbackFailure>;
    fn kill_process_group_synchronously(&self, uid: u32, pid: i32) -> Result<(), String>;
    fn remove_process_from_lmkd(&self, pid: i32) -> Result<(), String>;
    /// Returns Binder driver's raw status (`0` or negative errno), matching
    /// `CachedAppOptimizer.freezeBinder` and preserving its one `-EAGAIN` retry rule.
    fn freeze_binder(&self, pid: i32, freeze: bool, timeout_millis: u32)
        -> Result<i32, CallbackFailure>;
    fn freeze_uid_cgroup(&self, uid: u32, freeze: bool) -> Result<(), CallbackFailure>;
}

/// AMS's process-local mirror of Package `<process>` permission denials, keyed by live PID.
pub trait ProcessPermissionProjection: Send + Sync + 'static {
    fn process_mapped(&self, pid: i32, denied_permissions: &[String]);
    fn process_unmapped(&self, pid: i32);
}

/// Package-owned visibility decision consumed by API-34 `addPackageDependency`.
pub trait ProcessPackageVisibilitySource: Send + Sync + 'static {
    /// Original UID overload uses SettingBase/shared-user membership, not the
    /// installed-package projection used by unrelated process consumers.
    fn filter_app_access_uid(&self, uid: i32, calling_uid: i32)
        -> Result<bool, CallbackFailure>;

    /// Returns true when PackageManager filters the target package from this caller.
    fn filter_app_access(
        &self,
        package_name: &str,
        calling_uid: u32,
        target_user_id: u32,
    ) -> Result<bool, String>;

    /// Mirrors `PackageManagerInternal.isPackageFrozen` for a dependent process's own package.
    /// Package freezer state is transient Package-owner state; ProcessList must not infer it from
    /// the persisted stopped bit.
    fn is_package_frozen(&self, package_name: &str, uid: u32, user_id: u32) -> bool;
}

/// Opaque Package-owner receipt for one API-34 `checkPackageStartable` decision.
///
/// ProcessList keeps this capability only on the pending ProcessRecord generation.  It cannot
/// inspect Package state or reconstruct the receipt: immediately before either async-spawn or
/// attach-wins PID publication, it re-enters Package's full currentness check. Package owns
/// its original StorageManager helper call; AMS does not inject a separate Storage projection.
pub trait ProcessPackageStartabilityReceipt: Send + Sync + 'static {
    /// The nonzero Package generation that supplied this exact receipt.
    fn package_generation(&self) -> u64;

    /// Repeats Package's complete decision, including its live original Storage query.
    fn revalidate(&self) -> Result<(), CallbackFailure>;
}

/// Narrow D02 Package startability edge at ProcessList's API-34 process-start boundary.
///
/// This is not a Package projection, process registry, or policy implementation.  The concrete
/// AMS service adapter owns only D02's original source and its opaque receipt; ProcessList holds
/// that receipt for the one pending start and asks it to revalidate immediately before PID
/// publication.  It deliberately has no lookup or mutation surface.
pub trait ProcessPackageStartabilitySource: Send + Sync + 'static {
    /// Runs the initial Package check before ProcessList allocates a start sequence.
    fn check_process_package_startable(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Arc<dyn ProcessPackageStartabilityReceipt>, CallbackFailure>;
}

/// PackageManager's security-critical mapping from a live isolated UID to its owning app UID.
pub trait ProcessIsolatedUidSource: Send + Sync + 'static {
    fn isolated_uid_mapped(&self, isolated_uid: u32, owner_uid: u32) -> Result<(), String>;
    fn isolated_uid_unmapped(&self, isolated_uid: u32);
}

/// PlatformCompat projection evaluated at AOSP's ProcessList start boundary.
pub trait ProcessCompatSource: Send + Sync + 'static {
    fn disabled_changes_for_process(&self, spec: &ProcessStartSpec) -> Result<Vec<i64>, CallbackFailure>;
    fn reset_reporting(&self, uid: u32) -> Result<(), CallbackFailure>;

    /// Same original PlatformCompat local owner used by PlatformCompatCache. The
    /// process-start disabled-change carrier is not an OOM cache/query substitute.
    fn oom_change_enabled(&self, _change: i64, _app: &ProcessRecordCreationInfo)
        -> Result<bool, CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "this ProcessCompatSource does not implement the original local OOM cache owner")))
    }
    /// Original CacheItem implements CompatChange.ChangeListener for each of three IDs.
    fn register_oom_change_listener(&self, _change: i64,
        _listener: Arc<dyn Fn(&str) + Send + Sync>) -> Result<(), CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "this ProcessCompatSource has no PlatformCompat change-listener owner")))
    }

    /// Evaluates the Native-relevant subset of `Zygote.getMemorySafetyRuntimeFlags`.
    fn native_memory_safety_flags(&self, _spec: &ProcessStartSpec) -> Result<u32, CallbackFailure> {
        Ok(0)
    }
}

/// StorageManagerInternal policy facts consumed at API-34's ProcessList start boundary.
///
/// Implementations enter the original Storage owner under AMS's monitor and preserve its
/// original Binder/unchecked failure carrier; no AMS-local policy snapshot replaces the query.
pub trait ProcessStorageSource: Send + Sync + 'static {
    /// Original StorageManagerService authority name used by Watchdog's process notifications.
    /// A supplier without this real field cannot synthesize the nullable initial value.
    fn media_store_authority_process_name(&self) -> Result<Option<String>, CallbackFailure> {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
            "StorageManager MediaStore authority process field is not paired")))
    }
    fn storage_profile(&self, spec: &ProcessStartSpec) -> Result<ProcessStorageProfile, CallbackFailure>;

}

/// The existing AMS forceStopPackageLocked edge used by both start-process catch sites.
/// The component owner holds this endpoint; ProcessList's inward member is weak.
pub trait ProcessStartFailureCleanup: Send + Sync + 'static {
    /// Executes the original start-failure selection under AMS's monitor.
    fn force_stop_after_start_failure(&self, package_name: &str, app_id: u32,
        user_id: u32) -> Result<(), CallbackFailure>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProcessStorageProfile {
    pub mount_external: i32,
    pub external_storage_access: bool,
}

impl<F> ProcessStorageSource for F
where
    F: Fn(&ProcessStartSpec) -> Result<ProcessStorageProfile, CallbackFailure> + Send + Sync + 'static,
{
    fn storage_profile(&self, spec: &ProcessStartSpec) -> Result<ProcessStorageProfile, CallbackFailure> {
        self(spec)
    }
}

impl<F> ProcessCompatSource for F
where
    F: Fn(&ProcessStartSpec) -> Result<Vec<i64>, CallbackFailure> + Send + Sync + 'static,
{
    fn disabled_changes_for_process(&self, spec: &ProcessStartSpec) -> Result<Vec<i64>, CallbackFailure> {
        self(spec)
    }

    fn reset_reporting(&self, _uid: u32) -> Result<(), CallbackFailure> {
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProcessStartDisposition {
    AlreadyRunning { pid: i32 },
    AlreadyPending { start_seq: u64 },
    Held,
    Enqueued { start_seq: u64 },
    /// Original RuntimeException recovery completed forceStop and returned false/null.
    StartFailed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProcessStartError {
    InvalidPid(i32),
    DuplicatePid(i32),
    StartSequenceExhausted,
    ProcStartQueueClosed,
    CompatUnavailable(String),
    StorageUnavailable(String),
    PackageStartabilityUnavailable(String),
    /// A published Package source rejected the actual checkPackageStartable call inside
    /// ProcessList.startProcessLocked's RuntimeException catch.
    PackageStartabilityFailed(CallbackFailure),
    PersistentPermissionGidsFailed(String),
    StorageProfileFailed(CallbackFailure),
    CompatQueryFailed(CallbackFailure),
    /// Original logging/forceStop failure superseding the caught start exception.
    StartFailureCleanup(CallbackFailure),
    /// Actual ZygoteProcess.start or handleProcessStarted producer failure in the try block.
    SpawnFailed(CallbackFailure),
    /// Native artifact, protocol identity or owner invariant failure, not an Android exception.
    NativeSpawnFailed(String),
    PackageLaunch(String),
    PermissionProjectionUnavailable,
    InvalidProcessStart(String),
    InvalidIsolatedProcess(String),
    IsolatedUidSourceUnavailable,
    IsolatedUidExhausted(u32),
    IsolatedUidMapping(String),
    WindowProcess(CallbackFailure),
    UidState(UidObserverError),
    /// Native failure to retain the original ProcessRecord.mUidRecord allocation.
    UidRecord(CallbackFailure),
    UidPermission(CallbackFailure),
    UidProcessEffect(CallbackFailure),
}

impl fmt::Display for ProcessStartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPid(pid) => write!(formatter, "invalid process PID {pid}"),
            Self::DuplicatePid(pid) => write!(formatter, "process PID {pid} is already active"),
            Self::StartSequenceExhausted => formatter.write_str("process start sequence exhausted"),
            Self::ProcStartQueueClosed => formatter.write_str(
                "AMS procStart Handler is unavailable or failed before an original post result"),
            Self::CompatUnavailable(message) => {
                write!(
                    formatter,
                    "PlatformCompat process-start state unavailable: {message}"
                )
            }
            Self::StorageUnavailable(message) => {
                write!(
                    formatter,
                    "Storage process-start state unavailable: {message}"
                )
            }
            Self::PackageStartabilityUnavailable(message) => {
                write!(
                    formatter,
                    "Package checkPackageStartable state unavailable: {message}"
                )
            }
            Self::PackageStartabilityFailed(message) => {
                write!(formatter, "Package checkPackageStartable failed: {message}")
            }
            Self::PersistentPermissionGidsFailed(message) => {
                write!(formatter, "persistent process Permission GIDs failed: {message}")
            }
            Self::StorageProfileFailed(message) => {
                write!(formatter, "Storage process-start profile failed: {message}")
            }
            Self::CompatQueryFailed(message) => {
                write!(formatter, "PlatformCompat process-start query failed: {message}")
            }
            Self::StartFailureCleanup(error) => error.fmt(formatter),
            Self::SpawnFailed(error) => error.fmt(formatter),
            Self::NativeSpawnFailed(message) => formatter.write_str(message),
            Self::PackageLaunch(message) => write!(formatter, "Package process launch failed: {message}"),
            Self::PermissionProjectionUnavailable => {
                formatter.write_str("AMS PID-permission projection is not attached")
            }
            Self::InvalidProcessStart(message) => {
                write!(formatter, "invalid process start: {message}")
            }
            Self::InvalidIsolatedProcess(message) => {
                write!(formatter, "invalid isolated process start: {message}")
            }
            Self::IsolatedUidSourceUnavailable => {
                formatter.write_str("Package isolated-UID source is not attached")
            }
            Self::IsolatedUidExhausted(user_id) => {
                write!(formatter, "no isolated UID is available for user {user_id}")
            }
            Self::IsolatedUidMapping(message) => {
                write!(formatter, "Package isolated-UID mapping failed: {message}")
            }
            Self::WindowProcess(error) => write!(formatter, "ATMS WindowProcessController: {error}"),
            Self::UidState(error) => write!(formatter, "AMS UidRecord: {error}"),
            Self::UidRecord(error) => write!(formatter, "AMS UidRecord member: {error}"),
            Self::UidPermission(error) => write!(formatter, "UID INTERNET permission: {error}"),
            Self::UidProcessEffect(error) => write!(formatter, "AMS noteUidProcessState: {error}"),
        }
    }
}

impl std::error::Error for ProcessStartError {}

impl ProcessStartError {
    /// Only these failures arise from live producer calls in the original
    /// `startProcessLocked` try block. Native-only missing sources, launch artifacts and
    /// ProcessRecord invariant failures are not an AOSP RuntimeException recovery case.
    pub fn caught_by_start_runtime_exception(&self) -> bool {
        self.start_try_failure().map_or(false, |failure| {
            native_framework::native_throwable_sdk::borrowed_readout(failure)
                .map_or(false, |readout| !readout.context.is_null()
                    && readout.operations.runtime_exception)
        })
    }

    fn start_try_failure(&self) -> Option<&CallbackFailure> {
        match self {
            Self::PackageStartabilityFailed(failure) | Self::StorageProfileFailed(failure)
                | Self::CompatQueryFailed(failure) | Self::SpawnFailed(failure) => Some(failure),
            _ => None,
        }
    }

    /// Preserves an existing producer carrier, including its Throwable readout and cause,
    /// when an original component caller propagates a failure outside the start catch.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::WindowProcess(error) | Self::UidPermission(error) | Self::UidRecord(error)
                | Self::UidProcessEffect(error) | Self::PackageStartabilityFailed(error)
                | Self::StorageProfileFailed(error) | Self::CompatQueryFailed(error)
                | Self::StartFailureCleanup(error) | Self::SpawnFailed(error) => error,
            error => CallbackFailure::new(error),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AttachError {
    RuntimeException(Arc<binder::Status>),
    /// StorageManager.isUserKeyUnlocked failed at the original ProcessRecord attach boundary.
    UserKeyState(CallbackFailure),
    /// An exception escaping isProcStartValidLocked before application binding, not a null app.
    ProcessStartValidation(CallbackFailure),
    /// Original replacement cleanup failed before the new attachment was published.
    ReplacementCleanup(CallbackFailure),
    ProcessGenerationPinFailed {
        pid: i32,
        uid: u32,
        start_seq: u64,
        message: String,
    },
    MissingProcess {
        pid: i32,
        uid: u32,
        start_seq: u64,
    },
    MismatchedProcess {
        pid: i32,
        expected_uid: u32,
        actual_uid: u32,
        expected_start_seq: u64,
        actual_start_seq: u64,
    },
    ApplicationThreadLinkFailed {
        pid: i32,
        uid: u32,
        start_seq: u64,
        message: String,
    },
    InvalidFinishAttachState {
        pid: i32,
        uid: u32,
        start_seq: u64,
        attached: bool,
        pending: bool,
    },
    PackageStartabilityRejected {
        pid: i32,
        uid: u32,
        start_seq: u64,
        message: String,
    },
    WindowProcess(CallbackFailure),
    ProcessStats(CallbackFailure),
    /// Original ATMS/Services/Broadcast finish-attach failure; no message-derived Status.
    FinishAttachFailure(CallbackFailure),
}

impl fmt::Display for AttachError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RuntimeException(status) => fmt::Display::fmt(status, formatter),
            Self::UserKeyState(error) | Self::ProcessStartValidation(error)
                | Self::ReplacementCleanup(error) =>
                fmt::Display::fmt(error, formatter),
            Self::ProcessGenerationPinFailed {
                pid,
                uid,
                start_seq,
                message,
            } => write!(
                formatter,
                "could not pin process generation pid={pid} uid={uid} startSeq={start_seq}: {message}"
            ),
            Self::MissingProcess {
                pid,
                uid,
                start_seq,
            } => write!(
                formatter,
                "no pending ProcessRecord for pid={pid} uid={uid} startSeq={start_seq}"
            ),
            Self::MismatchedProcess {
                pid,
                expected_uid,
                actual_uid,
                expected_start_seq,
                actual_start_seq,
            } => write!(
                formatter,
                "ProcessRecord mismatch pid={pid}: uid {actual_uid}/{expected_uid}, startSeq {actual_start_seq}/{expected_start_seq}"
            ),
            Self::ApplicationThreadLinkFailed {
                pid,
                uid,
                start_seq,
                message,
            } => write!(
                formatter,
                "application thread died while attaching pid={pid} uid={uid} startSeq={start_seq}: {message}"
            ),
            Self::InvalidFinishAttachState {
                pid,
                uid,
                start_seq,
                attached,
                pending,
            } => write!(
                formatter,
                "invalid finish-attach state for pid={pid} uid={uid} startSeq={start_seq}: attached={attached}, pending={pending}"
            ),
            Self::PackageStartabilityRejected {
                pid,
                uid,
                start_seq,
                message,
            } => write!(
                formatter,
                "Package rejected pending process start pid={pid} uid={uid} startSeq={start_seq}: {message}"
            ),
            Self::WindowProcess(error) => write!(formatter,
                "ATMS WindowProcessController attach callback: {error}"),
            Self::ProcessStats(error) => write!(formatter,
                "ProcessStats tracker activation: {error}"),
            Self::FinishAttachFailure(error) => write!(formatter,
                "finishAttachApplication owner callback: {error}"),
        }
    }
}

impl std::error::Error for AttachError {}

/// Failure while the just-spawned application process claims AMS's ContentProvider endpoints.
///
/// The claim is intentionally part of the existing ProcessRecord generation.  It is neither an
/// attach substitute nor a second PID registry: callers must still perform `attachApplication`
/// with the same kernel Binder identity and start sequence.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ContentProviderAppProcessHandoffError {
    InvalidIdentity {
        pid: i32,
        uid: u32,
        start_seq: u64,
    },
    MissingProcess {
        pid: i32,
        uid: u32,
        start_seq: u64,
    },
    MismatchedProcess {
        pid: i32,
        expected_uid: u32,
        actual_uid: u32,
        expected_start_seq: u64,
        actual_start_seq: u64,
    },
    InvalidProcessState {
        pid: i32,
        uid: u32,
        start_seq: u64,
        pending_start: bool,
        attached: bool,
    },
    AlreadyClaimed {
        pid: i32,
        uid: u32,
        start_seq: u64,
    },
    ProcessGenerationPinFailed {
        pid: i32,
        uid: u32,
        start_seq: u64,
        message: String,
    },
}

impl fmt::Display for ContentProviderAppProcessHandoffError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidIdentity {
                pid,
                uid,
                start_seq,
            } => write!(
                formatter,
                "invalid ContentProvider handoff identity pid={pid} uid={uid} startSeq={start_seq}"
            ),
            Self::MissingProcess {
                pid,
                uid,
                start_seq,
            } => write!(
                formatter,
                "no live ProcessRecord for ContentProvider handoff pid={pid} uid={uid} startSeq={start_seq}"
            ),
            Self::MismatchedProcess {
                pid,
                expected_uid,
                actual_uid,
                expected_start_seq,
                actual_start_seq,
            } => write!(
                formatter,
                "ContentProvider handoff ProcessRecord mismatch pid={pid}: uid {actual_uid}/{expected_uid}, startSeq {actual_start_seq}/{expected_start_seq}"
            ),
            Self::InvalidProcessState {
                pid,
                uid,
                start_seq,
                pending_start,
                attached,
            } => write!(
                formatter,
                "ContentProvider handoff requires a spawned unattached ProcessRecord pid={pid} uid={uid} startSeq={start_seq}: pendingStart={pending_start}, attached={attached}"
            ),
            Self::AlreadyClaimed {
                pid,
                uid,
                start_seq,
            } => write!(
                formatter,
                "ContentProvider handoff was already claimed for pid={pid} uid={uid} startSeq={start_seq}"
            ),
            Self::ProcessGenerationPinFailed {
                pid,
                uid,
                start_seq,
                message,
            } => write!(
                formatter,
                "could not pin ContentProvider handoff process generation pid={pid} uid={uid} startSeq={start_seq}: {message}"
            ),
        }
    }
}

impl std::error::Error for ContentProviderAppProcessHandoffError {}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProcessDiagnostic {
    SpawnFailed {
        key: ProcessKey,
        start_seq: u64,
        message: String,
    },
    StaleSpawnKilled {
        key: ProcessKey,
        start_seq: u64,
        pid: i32,
    },
    InvalidSpawnPid {
        key: ProcessKey,
        start_seq: u64,
        pid: i32,
    },
    PidCollisionReplaced {
        key: ProcessKey,
        occupied_by: ProcessKey,
        pid: i32,
    },
    StartTimedOut {
        key: ProcessKey,
        start_seq: u64,
        pid: i32,
    },
    KillFailed {
        pid: i32,
        uid: u32,
        message: String,
    },
    KillProcessGroupFailed {
        pid: i32,
        uid: u32,
        message: String,
    },
    LmkdRemoveFailed {
        pid: i32,
        message: String,
    },
    BinderFreezeFailed {
        pid: i32,
        status: i32,
    },
    UidCgroupFreezeFailed {
        uid: u32,
        freeze: bool,
        message: String,
    },
    TimeoutQueueClosed {
        key: ProcessKey,
        start_seq: u64,
    },
    PersistentRestartFailed {
        key: ProcessKey,
        message: String,
    },
    AppExitInfoFailed {
        pid: i32,
        start_seq: u64,
        message: String,
    },
    ZygoteSigChldDropped {
        pid: i32,
        uid: u32,
        wait_status: i32,
        message: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessStateSnapshot {
    /// API-34 `ProcessStateRecord.mMaxAdj`, retained under AMS's shared process lock.
    pub max_adj: i32,
    pub cur_raw_adj: i32,
    pub cur_adj: i32,
    pub set_adj: i32,
    pub cur_raw_proc_state: i32,
    pub cur_proc_state: i32,
    pub set_proc_state: i32,
    pub reported_proc_state: i32,
    /// ProcessStateRecord.mProcStateChanged, set by full OOM apply and cleared by AppProfiler's
    /// modern/legacy trim pass after the original process-tracker observation.
    pub proc_state_changed: bool,
    /// Original mSystemNoUi. None means the persistent-process UI facts have not yet been
    /// produced by the current OOM branch; callers must not treat that as false.
    pub system_no_ui: Option<bool>,
    pub cur_capability: i32,
    pub set_capability: i32,
    pub current_scheduling_group: i32,
    pub set_sched_group: i32,
    pub cached: bool,
    /// Original ProcessStateRecord fields; current OOM graph state is not last applied state.
    pub background_restricted: bool,
    pub cur_bound_by_non_bg_restricted_app: bool,
    pub set_bound_by_non_bg_restricted_app: bool,
    pub empty: bool,
    pub has_started_services: bool,
    /// Read projection of original mHasOverlayUi. Scalar snapshot writes do not replace it;
    /// only the real AMS setHasOverlayUi writer updates the canonical ProcessStateRecord.
    pub has_overlay_ui: bool,
    pub adj_type: String,
}

// The canonical setProcState is shared with this ProcessRecord's retained LRU reference.
// Keep every other original field on the same private Record; a public snapshot is only a
// value projection. There is no second stored setProcState hidden in that projection.
#[derive(Clone, Copy)]
pub(crate) struct ProcessActivityOomAdjustment {
    pub(crate) adj: i32,
    pub(crate) foreground_activities: bool,
    pub(crate) visible_activities: bool,
    pub(crate) proc_state: i32,
    pub(crate) scheduling_group: i32,
}

#[derive(Clone, Copy)]
pub(crate) struct ProcessOomServiceFields {
    pub(crate) treat_like_activity: bool,
    pub(crate) has_above_client: bool,
    pub(crate) connection_group: i32,
    pub(crate) connection_importance: i32,
}

// Original ProcessStateRecord's per-computation cache. These are invalidated by
// resetCachedInfo, not independently refreshed by a WM or process-map snapshot.
#[derive(Clone, Copy, Default)]
struct ProcessOomCachedInfo {
    receiving_broadcast: Option<bool>,
    broadcast_sched_group: i32,
    has_activities: Option<bool>,
    heavy_weight: Option<bool>,
    visible_activities: Option<bool>,
    home_process: Option<bool>,
    previous_process: Option<bool>,
    recent_tasks: Option<bool>,
    activity_adjustment: Option<ProcessActivityOomAdjustment>,
}

struct ProcessStateRecord {
    // Original computation markers are members of this same mState, not part
    // of a transport snapshot or a second OomAdjuster process-key registry.
    adj_seq: i64,
    completed_adj_seq: i64,
    contains_cycle: bool,
    reachable: bool,
    oom_cached_info: ProcessOomCachedInfo,
    // Not reset by resetCachedInfo. Original cleanup clears these three entries.
    cached_compat_changes: [Option<bool>; 3],
    foreground_activities: bool,
    has_shown_ui: bool,
    // ProcessStateRecord members not carried by the old scalar snapshot wire.
    // Computation and application must read/write these on the retained mState.
    reported_foreground_activities: bool,
    set_raw_adj: i32,
    verified_adj: i32,
    saved_priority: i32,
    has_top_ui: bool,
    running_remote_animation: bool,
    no_kill_on_bg_restricted_and_idle: bool,
    set_no_kill_on_bg_restricted_and_idle: bool,
    set_cached: bool,
    last_can_kill_on_bg_restricted_and_idle_time: u64,
    last_invisible_time: i64,
    when_unimportant: u64,
    not_cached_since_idle: bool,
    // Original UsageStats interaction members, distinct from PSS/profile timestamps.
    reported_interaction: bool,
    interaction_event_time: i64,
    fg_interaction_time: i64,
    // Original init(now) and applyOomAdjLSP members. These are not ProfileRecord's
    // PSS scheduling timestamp, and scalar transport writes do not reconstruct them.
    last_state_time: u64,
    last_top_time: u64,
    cache_oom_ranker_use_count: i32,
    cache_oom_ranker_rss: i64,
    cache_oom_ranker_rss_time_millis: i64,
    max_adj: i32,
    cur_raw_adj: i32,
    cur_adj: i32,
    set_adj: i32,
    cur_raw_proc_state: i32,
    cur_proc_state: i32,
    reported_proc_state: i32,
    proc_state_changed: bool,
    system_no_ui: Option<bool>,
    cur_capability: i32,
    set_capability: i32,
    current_scheduling_group: i32,
    set_sched_group: i32,
    cached: bool,
    background_restricted: bool,
    cur_bound_by_non_bg_restricted_app: bool,
    set_bound_by_non_bg_restricted_app: bool,
    empty: bool,
    has_started_services: bool,
    has_overlay_ui: bool,
    // Original nullable AMS ImportanceToken retained by mForcingToImportant.
    forcing_to_important: Option<Arc<ProcessImportanceToken>>,
    service_b: bool,
    service_high_ram: bool,
    adj_type_code: i32,
    adj_source: Option<ProcessOomAdjustmentSource>,
    adj_source_proc_state: i32,
    adj_target: Option<String>,
    adj_type: String,
}

#[derive(Clone)]
enum ProcessOomAdjustmentSource {
    // Only the ProcessRecord diagnostic facet is an inward edge here. It owns
    // the same live PID/member store without forming mState -> client.mState cycles.
    Process(ProcessRecordDiagnosticReference),
    Activity(Arc<dyn native_framework::native_activity_manager_internal_client::ActivityServiceConnectionsHolder>),
    Importance(Arc<ProcessImportanceToken>),
}
#[derive(Clone)]
// OOM adjustment-source printing retains the same diagnostic member store.
#[allow(dead_code)]
struct ProcessRecordDiagnosticReference {
    key: ProcessKey,
    application_uid: u32,
    fields: Arc<Mutex<ProcessRecordSharedFields>>,
}

// Original forcing-to-important token fields; its positive Binder loss reader
// remains unpaired. Keep the actual token root rather than a fabricated read.
#[allow(dead_code)]
pub(crate) struct ProcessImportanceToken {
    pub(crate) pid: i32,
    pub(crate) token: SpIBinder,
    pub(crate) reason: String,
}
impl ProcessStateRecord {
    fn from_snapshot(reference: &Arc<ProcessRecordReference>, snapshot: ProcessStateSnapshot)
        -> ProcessStateReference {
        let _process = reference.process_lock.lock();
        reference.set_proc_state.store(snapshot.set_proc_state, Ordering::Release);
        let mut fields = lock_unpoisoned(&reference.process_state);
        let mut replacement = Self::from_values(snapshot);
        // A scalar snapshot write (including original death cleanup) does not
        // reconstruct ProcessStateRecord or reset its traversal markers.
        replacement.adj_seq = fields.adj_seq;
        replacement.completed_adj_seq = fields.completed_adj_seq;
        replacement.contains_cycle = fields.contains_cycle;
        replacement.reachable = fields.reachable;
        replacement.oom_cached_info = fields.oom_cached_info;
        replacement.cached_compat_changes = fields.cached_compat_changes;
        replacement.foreground_activities = fields.foreground_activities;
        replacement.has_shown_ui = fields.has_shown_ui;
        replacement.reported_foreground_activities = fields.reported_foreground_activities;
        replacement.set_raw_adj = fields.set_raw_adj;
        replacement.verified_adj = fields.verified_adj;
        replacement.saved_priority = fields.saved_priority;
        replacement.has_top_ui = fields.has_top_ui;
        replacement.running_remote_animation = fields.running_remote_animation;
        replacement.no_kill_on_bg_restricted_and_idle = fields.no_kill_on_bg_restricted_and_idle;
        replacement.set_no_kill_on_bg_restricted_and_idle = fields.set_no_kill_on_bg_restricted_and_idle;
        replacement.set_cached = fields.set_cached;
        replacement.last_can_kill_on_bg_restricted_and_idle_time = fields.last_can_kill_on_bg_restricted_and_idle_time;
        replacement.last_invisible_time = fields.last_invisible_time;
        replacement.when_unimportant = fields.when_unimportant;
        replacement.not_cached_since_idle = fields.not_cached_since_idle;
        replacement.reported_interaction = fields.reported_interaction;
        replacement.interaction_event_time = fields.interaction_event_time;
        replacement.fg_interaction_time = fields.fg_interaction_time;
        replacement.has_overlay_ui = fields.has_overlay_ui;
        replacement.forcing_to_important = fields.forcing_to_important.clone();
        replacement.service_b = fields.service_b;
        replacement.service_high_ram = fields.service_high_ram;
        replacement.adj_type_code = fields.adj_type_code;
        replacement.adj_source = fields.adj_source.clone();
        replacement.adj_source_proc_state = fields.adj_source_proc_state;
        replacement.adj_target = fields.adj_target.clone();
        replacement.last_state_time = fields.last_state_time;
        replacement.last_top_time = fields.last_top_time;
        replacement.cache_oom_ranker_use_count = fields.cache_oom_ranker_use_count;
        replacement.cache_oom_ranker_rss = fields.cache_oom_ranker_rss;
        replacement.cache_oom_ranker_rss_time_millis = fields.cache_oom_ranker_rss_time_millis;
        *fields = replacement;
        ProcessStateReference(Arc::clone(reference))
    }

    fn from_values(snapshot: ProcessStateSnapshot) -> Self {
        Self {
            adj_seq: 0,
            completed_adj_seq: 0,
            contains_cycle: false,
            reachable: false,
            oom_cached_info: ProcessOomCachedInfo::default(),
            cached_compat_changes: [None; 3],
            foreground_activities: false,
            has_shown_ui: false,
            reported_foreground_activities: false,
            set_raw_adj: INVALID_ADJ,
            verified_adj: INVALID_ADJ,
            saved_priority: 0,
            has_top_ui: false,
            running_remote_animation: false,
            no_kill_on_bg_restricted_and_idle: false,
            set_no_kill_on_bg_restricted_and_idle: false,
            set_cached: false,
            last_can_kill_on_bg_restricted_and_idle_time: 0,
            last_invisible_time: 0,
            when_unimportant: 0,
            not_cached_since_idle: false,
            reported_interaction: false,
            interaction_event_time: 0,
            fg_interaction_time: 0,
            last_state_time: 0,
            last_top_time: 0,
            cache_oom_ranker_use_count: 0,
            cache_oom_ranker_rss: 0,
            cache_oom_ranker_rss_time_millis: 0,
            max_adj: snapshot.max_adj,
            cur_raw_adj: snapshot.cur_raw_adj,
            cur_adj: snapshot.cur_adj,
            set_adj: snapshot.set_adj,
            cur_raw_proc_state: snapshot.cur_raw_proc_state,
            cur_proc_state: snapshot.cur_proc_state,
            reported_proc_state: snapshot.reported_proc_state,
            proc_state_changed: snapshot.proc_state_changed,
            system_no_ui: snapshot.system_no_ui,
            cur_capability: snapshot.cur_capability,
            set_capability: snapshot.set_capability,
            current_scheduling_group: snapshot.current_scheduling_group,
            set_sched_group: snapshot.set_sched_group,
            cached: snapshot.cached,
            background_restricted: snapshot.background_restricted,
            cur_bound_by_non_bg_restricted_app: snapshot.cur_bound_by_non_bg_restricted_app,
            set_bound_by_non_bg_restricted_app: snapshot.set_bound_by_non_bg_restricted_app,
            empty: snapshot.empty,
            has_started_services: snapshot.has_started_services,
            // Original ProcessStateRecord constructor leaves mHasOverlayUi false.
            has_overlay_ui: false,
            forcing_to_important: None,
            service_b: false,
            service_high_ram: false,
            adj_type_code: 0,
            adj_source: None,
            adj_source_proc_state: 0,
            adj_target: None,
            adj_type: snapshot.adj_type,
        }
    }
    fn init(&mut self, now: u64) { self.last_state_time = now; }
    fn snapshot(&self, reference: &ProcessRecordReference) -> ProcessStateSnapshot {
        ProcessStateSnapshot {
            set_proc_state: reference.set_proc_state.load(Ordering::Acquire),
            max_adj: self.max_adj,
            cur_raw_adj: self.cur_raw_adj,
            cur_adj: self.cur_adj,
            set_adj: self.set_adj,
            cur_raw_proc_state: self.cur_raw_proc_state,
            cur_proc_state: self.cur_proc_state,
            reported_proc_state: self.reported_proc_state,
            proc_state_changed: self.proc_state_changed,
            system_no_ui: self.system_no_ui,
            cur_capability: self.cur_capability,
            set_capability: self.set_capability,
            current_scheduling_group: self.current_scheduling_group,
            set_sched_group: self.set_sched_group,
            cached: self.cached,
            background_restricted: self.background_restricted,
            cur_bound_by_non_bg_restricted_app: self.cur_bound_by_non_bg_restricted_app,
            set_bound_by_non_bg_restricted_app: self.set_bound_by_non_bg_restricted_app,
            empty: self.empty,
            has_started_services: self.has_started_services,
            has_overlay_ui: self.has_overlay_ui,
            adj_type: self.adj_type.clone(),
        }
    }
}

// Original ProcessRecord.mState is a member of the retained record, not state discarded
// with its ProcessMap row. Map and escaped readers refer to this same field allocation.
struct ProcessStateReference(Arc<ProcessRecordReference>);
impl ProcessStateReference {
    fn snapshot(&self, reference: &ProcessRecordReference) -> ProcessStateSnapshot {
        debug_assert!(std::ptr::eq(Arc::as_ptr(&self.0), reference));
        lock_unpoisoned(&self.0.process_state).snapshot(&self.0)
    }
    // Callers only read/write native member scalars here, never WPC/Binder/other owners.
    fn values<R>(&self, read: impl FnOnce(&ProcessStateRecord) -> R) -> R {
        read(&lock_unpoisoned(&self.0.process_state))
    }
    fn update(&self, write: impl FnOnce(&mut ProcessStateRecord)) {
        write(&mut lock_unpoisoned(&self.0.process_state));
    }
}

impl Default for ProcessStateSnapshot {
    fn default() -> Self {
        Self {
            max_adj: UNKNOWN_ADJ,
            cur_raw_adj: INVALID_ADJ,
            cur_adj: INVALID_ADJ,
            set_adj: INVALID_ADJ,
            cur_raw_proc_state: PROCESS_STATE_NONEXISTENT,
            cur_proc_state: PROCESS_STATE_NONEXISTENT,
            set_proc_state: PROCESS_STATE_NONEXISTENT,
            reported_proc_state: PROCESS_STATE_NONEXISTENT,
            proc_state_changed: false,
            system_no_ui: Some(false),
            cur_capability: 0,
            set_capability: 0,
            current_scheduling_group: SCHED_GROUP_BACKGROUND,
            set_sched_group: SCHED_GROUP_BACKGROUND,
            cached: false,
            background_restricted: false,
            cur_bound_by_non_bg_restricted_app: false,
            set_bound_by_non_bg_restricted_app: false,
            empty: false,
            has_started_services: false,
            has_overlay_ui: false,
            adj_type: String::new(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessSnapshot {
    pub key: ProcessKey,
    /// Real ProcessRecord ApplicationInfo; absent only for non-record service caller carriers.
    pub application_info_flags: Option<ProcessApplicationInfoFlags>,
    pub package_name: String,
    /// AOSP `ProcessRecord.pkgList` package names in their original insertion order. This is a
    /// generation-bound snapshot used for shared-UID/shared-process component membership.
    pub package_names: Vec<String>,
    pub package_uid: u32,
    /// Nonzero Package snapshot generation which supplied this ProcessRecord's launch facts.
    pub launch_package_generation: u64,
    pub user_id: u32,
    pub target_sdk_version: i32,
    /// Package-selected ISA is null until this ProcessRecord reaches its launch projection.
    pub selected_isa: Option<String>,
    /// AOSP `mDisabledCompatChanges` is null before `startProcessLocked` computes it.
    pub disabled_compat_changes: Option<Vec<i64>>,
    pub pid: i32,
    pub start_seq: u64,
    pub pending_start: bool,
    pub attached: bool,
    pub pending_finish_attach: bool,
    pub application_thread: Option<SpIBinder>,
    pub persistent: bool,
    pub isolated: bool,
    pub sdk_sandbox: bool,
    pub using_wrapper: bool,
    /// Original ProcessRecord.isKilledByAm retained for AppProfiler's LRU trim traversal.
    pub killed_by_am: bool,
    /// ActivityManager's debugger attachment state consumed by timeout policy.
    pub debugging: bool,
    /// `ProcessRecord.isInFullBackup`; BroadcastQueue skips every receiver while this is set.
    pub in_full_backup: bool,
    /// Last scheduling group applied by OomAdjuster. ActiveServices uses this exact
    /// ProcessRecord state for `callerFg`, as Android 14 does.
    pub set_sched_group: i32,
    pub process_state: ProcessStateSnapshot,
    pub hosting: HostingRecord,
    pub background_start_privileges: BackgroundStartPrivileges,
    pub error_state: ProcessErrorStateSnapshot,
}

// ProcessRecord.toShortString: info.uid selects the application/system form; the live
// runtime UID remains distinct for isolated processes. PID changes need no copied cache.
#[allow(dead_code)] // The removed-app trim diagnostic pairs this original reader.
fn process_short_name(process: &ProcessSnapshot) -> String {
    process_short_name_fields(process.pid, process.package_uid, process.key.uid,
        process.user_id, &process.key.process_name)
}
fn process_short_name_fields(pid: i32, package_uid: u32, runtime_uid: u32, user_id: u32,
    process_name: &str) -> String {
    let uid = if package_uid < 10_000 {
        runtime_uid.to_string()
    } else {
        let app_id = package_uid % 100_000;
        let application = if app_id >= 10_000 { format!("a{}", app_id - 10_000) }
            else { format!("s{app_id}") };
        let isolated = if runtime_uid != package_uid {
            format!("i{}", i64::from(runtime_uid % 100_000) - 99_000)
        } else { String::new() };
        format!("u{user_id}{application}{isolated}")
    };
    format!("{pid}:{process_name}/{uid}")
}

// Original ProcessRecord.toString uses System.identityHashCode(this), never
// a pointer/DTO/PID or its outward wrapper's identity.
fn process_record_description(record: &Arc<ProcessRecordReference>) -> String {
    let identity = record.object_identity_hash_code() as u32;
    let info = record.creation();
    format!("ProcessRecord{{{identity:x} {}}}", process_short_name_fields(
        record.pid(), info.package_uid, record.key.uid, info.user_id, &record.key.process_name))
}

/// One raw API-34 `ProcessRecord.getCpuDelayTime()` observation paired with the exact live
/// ProcessRecord generation that survived revalidation on both sides of the kernel read.
///
/// The value is intentionally not cached in `ProcessSnapshot`: AOSP reads
/// `/proc/<pid>/schedstat` at each call, and a cached/defaulted value could turn a receiver
/// timeout into a false ANR decision. The only current consumer is BroadcastQueue's soft-to-hard
/// receiver-timeout calculation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessCpuDelayTime {
    process: ProcessSnapshot,
    milliseconds: u64,
}

impl ProcessCpuDelayTime {
    /// The fresh ProcessRecord generation for which this raw observation was accepted.
    pub fn process(&self) -> &ProcessSnapshot {
        &self.process
    }

    /// Raw kernel runqueue-delay time in milliseconds.
    pub fn milliseconds(&self) -> u64 {
        self.milliseconds
    }
}

/// Failure to obtain an exact, generation-bound raw CPU-delay observation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ProcessCpuDelayTimeError {
    InvalidPid(i32),
    StaleProcessGeneration { pid: i32, start_seq: u64 },
    ReadFailed { pid: i32, message: String },
    MalformedSchedstat { pid: i32 },
}

impl fmt::Display for ProcessCpuDelayTimeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPid(pid) => write!(formatter, "invalid CPU-delay PID {pid}"),
            Self::StaleProcessGeneration { pid, start_seq } => write!(
                formatter,
                "CPU-delay ProcessRecord generation is stale for pid={pid} startSeq={start_seq}"
            ),
            Self::ReadFailed { pid, message } => {
                write!(formatter, "could not read /proc/{pid}/schedstat: {message}")
            }
            Self::MalformedSchedstat { pid } => {
                write!(formatter, "malformed /proc/{pid}/schedstat CPU-delay field")
            }
        }
    }
}

impl std::error::Error for ProcessCpuDelayTimeError {}

/// ProcessList-owned result of API-34 `findAppProcess(app, "Crash")`.
///
/// This is an immutable snapshot of the one ProcessRecord selected while the shared AMS process
/// lock is held.  Only ProcessList can construct it.  A consumer must ask ProcessList to
/// revalidate it immediately before passing it across an owner boundary; it is not a second
/// process registry or a capability to mutate the record.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessListManagedCrashReceipt {
    process: ProcessSnapshot,
}

impl ProcessListManagedCrashReceipt {
    /// The selected ProcessRecord generation for an owner that has already revalidated it.
    pub fn process(&self) -> &ProcessSnapshot {
        &self.process
    }
}

/// ProcessList-owned projection of API-34 `BroadcastRecord.resultToApp`.
///
/// `ActivityManagerInternal.broadcastIntentInPackage` resolves its raw
/// `IApplicationThread resultToThread` to one current `ProcessRecord` while holding the AMS
/// process lock, then retains that record as `resultToApp` until final-result delivery.  Native
/// callers retain this opaque, generation-bound projection instead of copying a PID, app thread,
/// or ProcessRecord into PendingIntent or BroadcastQueue state.  Only ProcessList can create or
/// refresh it.
///
/// The final result consumer retains this exact ProcessRecord/WPC pair and reads its current
/// thread, as scheduleResultTo does. The immutable acceptance snapshot is still available to
/// callers whose separate API boundary requires a generation check; it is not another owner.
#[derive(Clone)]
pub struct ProcessListBroadcastResultReceipt {
    process: ProcessSnapshot,
    root: ProcessServiceReference,
}

impl fmt::Debug for ProcessListBroadcastResultReceipt {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("ProcessListBroadcastResultReceipt")
            .field("process", &self.process).finish()
    }
}

impl PartialEq for ProcessListBroadcastResultReceipt {
    fn eq(&self, other: &Self) -> bool {
        self.process == other.process && self.root.same_record(&other.root)
    }
}

impl Eq for ProcessListBroadcastResultReceipt {}

impl ProcessListBroadcastResultReceipt {
    /// The ProcessRecord facts at acceptance (or an explicit caller's revalidation).
    ///
    /// Result dispatch reads the retained record's current oneway thread, not this snapshot.
    pub fn process(&self) -> &ProcessSnapshot {
        &self.process
    }
}

/// Opaque ProcessList capability for the ProcessRecord selected by API-34 NativeCrashListener's
/// `mPidsSelfLocked.get(pid)` lookup.
///
/// This is neither a general PID registry result nor a managed-crash receipt. It retains only the
/// canonical ProcessRecord key and kernel generation needed for ProcessList to revalidate the
/// same object after debuggerd's potentially blocking dump transfer. NativeCrashListener may read
/// only the two source-level facts it consumes before reporting.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessListNativeCrashReceipt {
    key: ProcessKey,
    pid: i32,
    start_seq: u64,
    persistent: bool,
}

impl ProcessListNativeCrashReceipt {
    /// The exact ProcessRecord process name used by NativeCrashReporter.
    pub fn process_name(&self) -> &str {
        &self.key.process_name
    }

    /// API-34 NativeCrashListener rejects persistent processes before reading the tombstone.
    pub fn is_persistent(&self) -> bool {
        self.persistent
    }
}

/// ProcessList-owned complete raw record for API-34 `noteAppRecoverableCrash`.
///
/// The opaque native receipt remains embedded so the fact cannot be detached from the exact
/// ProcessRecord generation which produced it. AppExitInfo is the only in-crate owner allowed to
/// unwrap the raw record and assign recoverable-crash storage semantics; external callers cannot
/// obtain a general kill record, reason integer, ProcessSnapshot or PID-only lookup result.
pub struct ProcessListRecoverableNativeCrashExitInfoFacts {
    receipt: ProcessListNativeCrashReceipt,
    raw: AppExitInfoKill,
}

impl ProcessListRecoverableNativeCrashExitInfoFacts {
    pub fn receipt(&self) -> &ProcessListNativeCrashReceipt {
        &self.receipt
    }

    pub(crate) fn into_app_exit_info_raw(self) -> AppExitInfoKill {
        self.raw
    }
}

/// ProcessList-produced generation-bound form of one zygote unsolicited SIGCHLD message.
///
/// Zygote supplies only PID/UID/wait-status. ProcessList validates those values against its
/// canonical live ProcessRecord while holding the shared AMS state lock and adds that record's
/// actual start sequence. Callers cannot construct this event, supply an AppExitInfo reason, or
/// substitute package/timestamp facts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessListZygoteSigChldEvent {
    pid: i32,
    real_uid: u32,
    start_seq: u64,
    zygote_generation: u64,
    wait_status: i32,
}

impl ProcessListZygoteSigChldEvent {
    pub fn pid(&self) -> i32 {
        self.pid
    }

    pub fn real_uid(&self) -> u32 {
        self.real_uid
    }

    pub fn start_seq(&self) -> u64 {
        self.start_seq
    }

    pub fn zygote_generation(&self) -> u64 {
        self.zygote_generation
    }

    pub fn wait_status(&self) -> i32 {
        self.wait_status
    }
}

/// Narrow consumer installed on AMS's existing main Looper for the direct-parent Native Zygote.
pub trait ProcessZygoteExitSink: Send + Sync + 'static {
    fn process_exited(
        &self,
        pid: i32,
        uid: u32,
        start_seq: u64,
        zygote_generation: u64,
        wait_status: i32,
    ) -> Result<(), CallbackFailure>;
}

struct ProcessListZygoteExitSink {
    inner: Weak<ProcessListInner>,
}

impl ProcessZygoteExitSink for ProcessListZygoteExitSink {
    fn process_exited(
        &self,
        pid: i32,
        uid: u32,
        start_seq: u64,
        zygote_generation: u64,
        wait_status: i32,
    ) -> Result<(), CallbackFailure> {
        let inner = self
            .inner
            .upgrade()
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotConnected, "ProcessList authority was released")))?;
        ProcessListAuthority { inner }.handle_native_zygote_exit(
            pid,
            uid,
            start_seq,
            zygote_generation,
            wait_status,
        )
    }
}

/// AppErrors' source-level choice for the API-34 `noteAppKill` crash classification.
///
/// This deliberately has no integer `ApplicationExitInfo` representation.  AppErrors selects
/// the variant from its `CrashInfo` before crossing this owner boundary; ProcessList only captures
/// the current ProcessRecord generation and converts it into AppExitInfo's corresponding typed
/// input.  NativeCrashListener has a distinct later SIGCHLD producer path and must not use this
/// AppErrors receipt as a substitute.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProcessListManagedCrashExitClassification {
    Managed,
    Native,
}

/// Exact client ProcessRecord facts consumed by AMS's SDK-sandbox bind route.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SdkSandboxClientProcess {
    /// Exact attached generation selected by the application-thread Binder token.
    pub process: ProcessSnapshot,
    pub debuggable: bool,
    pub profileable_from_shell: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProcessErrorStateSnapshot {
    pub crashing: bool,
    /// API-34 `ProcessErrorStateRecord.mForceCrashReport`, set by NativeCrashListener only for a
    /// non-recoverable native crash after the full debuggerd report has been received.
    pub force_crash_report: bool,
    pub not_responding: bool,
    /// ProcessErrorStateRecord.mAnrAnnotation is assigned before the skip/collection decision.
    pub anr_annotation: Option<Vec<u16>>,
    pub bad: bool,
    pub short_message: Option<String>,
    pub long_message: Option<String>,
    /// API-34 `ProcessErrorStateRecord.mCrashingReport`, without AppErrors policy state.
    pub crashing_report: Option<ProcessCrashReport>,
}

/// Original ProcessErrorStateInfo, sampled at makeAppNotRespondingLSP's constructor point.
#[cfg(target_os = "android")]
pub(crate) struct ProcessAnrReport {
    // Original ProcessErrorStateInfo identity sampled with the report. The selected
    // ApplicationErrorReport.AnrInfo reader uses the messages below; the original
    // stored identity remains intact for the separate process-error-state query.
    #[allow(dead_code)]
    pub process_name:String,
    #[allow(dead_code)]
    pub pid:i32,
    #[allow(dead_code)]
    pub uid:i32,
    pub activity:Option<String>,
    pub short_message:Vec<u16>,pub long_message:Vec<u16>,}

/// The report fields AppErrors supplies to `ProcessErrorStateRecord` for a managed crash.
///
/// ProcessList stores this only on the current ProcessRecord generation. AppErrors remains the
/// owner of message composition, crash-time policy, bad-process state, error UI, and reporting
/// receivers; this value carries none of those decisions.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessCrashReport {
    pub short_message: Option<String>,
    pub long_message: Option<String>,
    pub stack_trace: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessAttachResult {
    pub process: ProcessSnapshot,
    /// A stale ProcessRecord that occupied the inbound PID and must be cleaned by AMS consumers.
    pub replaced_process: Option<ProcessSnapshot>,
    /// The same ProcessRecord already had an application thread and needs app-death cleanup first.
    pub replaced_attachment: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessDeathResult {
    // Original local app held through component cleanup. Neither a PID nor a
    // process-name generation is an alternative source for this same object.
    pub(crate) record: ProcessServiceReference,
    /// Snapshot immediately before AMS detached and cleaned the dead process.
    pub dead_process: ProcessSnapshot,
    /// Persistent non-isolated records remain registered and must restart after component cleanup.
    pub persistent_restart_required: bool,
    /// appDiedLocked writes AppProfiler.allowLower before handleAppDied/OOM only after a live
    /// PID and the exact application-thread generation matched. Other explicit removals do not.
    pub allow_lower_mem_level_update: Option<bool>,
}

/// One immutable API-34 `BackupRecord` projection published under AMS's shared lock.
///
/// Package and process generations are retained together so neither an ActivityThread callback
/// nor a persistent-process restart can substitute a newer Package/process instance.
#[derive(Clone)]
pub struct BackupRecordSnapshot {
    pub connection_generation: u64,
    pub package: BackupRecordPackageFacts,
    pub backup_mode: i32,
    pub backup_destination: i32,
    pub restricted_mode_if_new_process: bool,
    pub platform_or_system_ui_singleton: bool,
    pub target_user_running: bool,
    pub target_user_unlocked: bool,
    pub device_encrypted_storage_ready: bool,
    pub credential_encrypted_storage_ready: bool,
    pub process: ProcessSnapshot,
    // Original BackupRecord.app, independent of the transport's mutable generation receipt.
    process_root: ProcessServiceReference,
    pub connection_callback: Arc<dyn BackupAgentConnectionCallback>,
}

/// Generation-bound Package/ApplicationInfo facts copied into API-34's AMS BackupRecord.
///
/// This is an immutable projection, not a second Package authority. The service facade rebuilds
/// it from Package's current generation before each create/callback route and requires equality.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackupRecordPackageFacts {
    pub package_generation: u64,
    pub target_user_id: u32,
    pub instantiated_user_id: u32,
    /// Exact Package-owned `config_systemUIServiceComponent` projection used for the singleton
    /// decision. The platform-package short-circuit stores `None`, matching API 34.
    pub configured_system_ui_service_component: Option<String>,
    pub app_id: u32,
    pub shared_user_name: Option<String>,
    pub allow_backup: bool,
    pub backup_agent_name: Option<String>,
    pub backup_agent_component_enabled_state: Option<i32>,
    pub application_enabled_state: i32,
    pub application_manifest_enabled: bool,
    pub application_effective_enabled: bool,
    pub installed: bool,
    pub hidden: bool,
    pub stopped: bool,
    pub instant_app: bool,
    pub suspended: bool,
    pub virtual_preload: bool,
    pub direct_boot_aware: bool,
    pub process_start: ProcessStartSpec,
}

impl BackupRecordSnapshot {
    pub fn target_user_id(&self) -> u32 {
        self.package.target_user_id
    }

    pub fn instantiated_user_id(&self) -> u32 {
        self.package.instantiated_user_id
    }

    pub fn package_name(&self) -> &str {
        &self.package.process_start.package_name
    }

    pub fn package_uid(&self) -> u32 {
        self.package.process_start.package_uid
    }
}

/// Validated Package/Backup facts supplied immediately before AMS starts or reuses a process.
pub struct BackupRecordRequest {
    pub package: BackupRecordPackageFacts,
    pub backup_mode: i32,
    pub backup_destination: i32,
    pub restricted_mode_if_new_process: bool,
    pub platform_or_system_ui_singleton: bool,
    pub target_user_running: bool,
    pub target_user_unlocked: bool,
    pub device_encrypted_storage_ready: bool,
    pub credential_encrypted_storage_ready: bool,
    pub connection_callback: Arc<dyn BackupAgentConnectionCallback>,
}

/// Backup-owned, generation-bound result capability retained by the current AMS BackupRecord.
///
/// AMS only validates and routes ActivityThread's asynchronous create result. Backup/UBMS owns
/// connection waiting, cancellation, and its ten-second timeout; none of those states or waits
/// may run under the AMS lock or main Handler.
pub trait BackupAgentConnectionCallback: Send + Sync + 'static {
    fn agent_created(
        &self,
        connection_generation: u64,
        target_user_id: u32,
        package_name: &str,
        agent: SpIBinder,
    );

    fn agent_create_failed(
        &self,
        connection_generation: u64,
        target_user_id: u32,
        package_name: &str,
        detail: String,
    );

    fn agent_disconnected(
        &self,
        connection_generation: u64,
        target_user_id: u32,
        package_name: &str,
    );
}

#[derive(Default)]
pub(crate) struct BackupRecordState {
    targets: BTreeMap<u32, BackupRecordSnapshot>,
    next_connection_generation: u64,
}

impl BackupRecordState {
    pub(crate) fn is_target_process(
        &self,
        process: &ProcessSnapshot,
        hosting_backup: bool,
    ) -> bool {
        self.targets
            .get(&process.user_id)
            .map(|record| {
                record.process.key == process.key
                    && (record.process.pid == process.pid
                        && record.process.start_seq == process.start_seq
                        || record.process.persistent && process.persistent && hosting_backup)
            })
            .unwrap_or(false)
    }

    pub(crate) fn matches_target(
        &self,
        target_user_id: u32,
        package_name: &str,
        expected_connection_generation: Option<u64>,
    ) -> bool {
        self.targets
            .get(&target_user_id)
            .map(|record| {
                record.package_name() == package_name
                    && expected_connection_generation
                        .map(|generation| generation == record.connection_generation)
                        .unwrap_or(true)
            })
            .unwrap_or(false)
    }
}

/// Result of atomically publishing a BackupRecord and selecting its ProcessRecord.
pub struct BackupRecordPublication {
    pub record: BackupRecordSnapshot,
    pub replaced_backup_uid: Option<u32>,
    pub backing_up_uid: Option<u32>,
}

/// Exact data captured while unbinding before cross-process and JobScheduler calls.
pub struct BackupRecordUnbind {
    pub record: BackupRecordSnapshot,
    pub application_thread: Option<SpIBinder>,
}

/// Process lifecycle consumer installed into ProcessList's existing fan-out.
pub trait BackupRecordProcessLifecycleSource: Send + Sync + 'static {
    fn schedule_create_backup_agent(&self, record: BackupRecordSnapshot, process: ProcessSnapshot);

    fn backup_agent_process_disconnected(
        &self,
        record: BackupRecordSnapshot,
        process: ProcessSnapshot,
    );
}

struct BackupRecordProcessLifecycleHooks {
    source: Arc<dyn BackupRecordProcessLifecycleSource>,
}

impl ProcessLifecycleHooks for BackupRecordProcessLifecycleHooks {
    fn process_started_locked(
        &self,
        state: &mut ActivityManagerState,
        process: &ProcessSnapshot,
    ) -> Option<ProcessLifecyclePostAction> {
        // BackupRecord holds the ProcessRecord object in API 34, so PID publication is visible
        // before attach and its start-timeout/death PID comparison observes the new process.
        let hosting_backup = state
            .processes
            .records
            .get(&process.key)
            .map(|record| record.hosting_backup)
            .unwrap_or(false);
        let record = state.backup_records.targets.get_mut(&process.user_id)?;
        if record.process.key != process.key
            || (record.process.start_seq != process.start_seq
                && !(record.process.persistent && process.persistent && hosting_backup))
        {
            return None;
        }
        record.process = process.clone();
        None
    }

    fn process_finished_attach(
        &self,
        shared: &SharedActivityManagerState,
        process: &ProcessSnapshot,
        _record: &ProcessServiceReference,
    ) -> Result<bool, CallbackFailure> {
        let mut state = shared.lock();
        // API 34 indexes mBackupTargets by ProcessRecord.userId here. This deliberately does not
        // scan cross-user SystemUI targets.
        let hosting_backup = state
            .processes
            .records
            .get(&process.key)
            .map(|record| record.hosting_backup)
            .unwrap_or(false);
        let Some(record) = state
            .backup_records
            .targets
            .get_mut(&process.user_id)
            .filter(|record| {
                record.process.key == process.key
                    && (record.process.start_seq == process.start_seq
                        || record.process.persistent && process.persistent && hosting_backup)
            }) else {
                return Ok(false);
            };
        record.process = process.clone();
        let record = record.clone();
        let process = process.clone();
        drop(state);
        self.source.schedule_create_backup_agent(record, process);
        Ok(false)
    }

    fn process_died_locked(
        &self,
        state: &mut ActivityManagerState,
        death: &ProcessDeathResult,
        _allow_restart: bool,
        phase: ProcessDeathPhase,
    ) -> Option<ProcessLifecyclePostAction> {
        if !matches!(phase, ProcessDeathPhase::All | ProcessDeathPhase::Backup) { return None; }
        disconnected_backup_action(state, &death.dead_process, Arc::clone(&self.source))
    }

    fn process_start_timed_out_locked(
        &self,
        state: &mut ActivityManagerState,
        target: ProcessStartTimeoutTarget<'_>,
    ) -> Option<ProcessLifecyclePostAction> {
        let ProcessStartTimeoutTarget::Start(process, _) = target else { return None; };
        disconnected_backup_action(state, process, Arc::clone(&self.source))
    }
}

fn disconnected_backup_action(
    state: &mut ActivityManagerState,
    process: &ProcessSnapshot,
    source: Arc<dyn BackupRecordProcessLifecycleSource>,
) -> Option<ProcessLifecyclePostAction> {
    // Preserve API 34's exact `mBackupTargets.get(app.userId)` and PID comparison.
    let record = state
        .backup_records
        .targets
        .get(&process.user_id)
        .filter(|record| record.process.pid == process.pid)?
        .clone();
    let process = process.clone();
    Some(Box::new(move || {
        source.backup_agent_process_disconnected(record, process);
        Ok(())
    }))
}

/// Generation-scoped D05 publication registration owned by the exact ProcessRecord attachment.
/// Its concrete Binder/death implementation remains in D05; ProcessList only owns its lifetime.
pub trait ProcessProviderPublicationRegistration: Send + 'static {}

impl<T: Send + 'static> ProcessProviderPublicationRegistration for T {}

#[derive(Default)]
struct ProcessProviderRecord {
    /// One-shot receipt state for the pre-attach AMS-to-app-process provider Binder handoff.
    /// This remains on the canonical ProcessRecord so PID reuse and normal process cleanup erase
    /// the capability together with the launch generation.
    app_process_handoff_claimed: bool,
    publication_registration: Option<Box<dyn ProcessProviderPublicationRegistration>>,
    /// Exact client generations currently holding published providers in this process. Multiple
    /// provider records may connect the same pair, so the ProcessRecord projection retains a
    /// count rather than a second ProviderMap.
    oom_clients: BTreeMap<ProviderClientGeneration, u32>,
    /// Number of external (non-ProcessRecord) provider associations currently protecting this
    /// process from cached OOM adjustment.
    external_oom_handles: u32,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct ProviderClientGeneration {
    key: ProcessKey,
    pid: i32,
    start_seq: u64,
}

impl From<&ProcessSnapshot> for ProviderClientGeneration {
    fn from(process: &ProcessSnapshot) -> Self {
        Self {
            key: process.key.clone(),
            pid: process.pid,
            start_seq: process.start_seq,
        }
    }
}

/// ProcessRecord-owned provider dependencies consumed by the one OomAdjuster traversal.
#[derive(Clone, Debug, Default)]
pub(crate) struct ContentProviderOomFacts {
    pub(crate) clients: Vec<ProcessSnapshot>,
    pub(crate) external_handles: u32,
    pub(crate) last_provider_time_uptime_millis: u64,
}

// The LRU list and ProcessRecord.mThread are read under either AMS or mProcLock and
// written under both. Their storage is separate from the AMS data borrow so an original
// mProcLock-only traversal never acquires AMS, nor retains a Rust borrow across Binder.
struct ProcessRecordReference {
    // Same allocation's original Object identity hash, shared across every alias.
    object_hash: AtomicI32,
    // Native projection of this original ProcessRecord's Message.obj identity.
    // Issued once for this allocation, including every retained/on-hold alias.
    message_object_token: ObjectToken,
    set_proc_state: AtomicI32,
    // ProcessRecord.mKilled/mKillTime survive removal from process-name/PID maps with this
    // same record identity. Reads require AMS or mProcLock; writes require both original locks.
    killed: AtomicBool,
    killed_by_am: AtomicBool,
    // Original ProcessErrorStateRecord and mDebugging survive ProcessMap removal with
    // this SAME Record. AMS/mProcLock remain the original serialization; this Mutex
    // is only a short field borrow and never crosses WPC/other callbacks.
    error_state: Mutex<ProcessErrorStateSnapshot>,
    #[cfg(target_os = "android")]
    error_dialogs: super::error_dialog_controller::ErrorDialogController,
    #[cfg(target_os = "android")]
    anr_data: Mutex<Option<Arc<super::app_not_responding_dialog::AnrDialogData>>>,
    #[cfg(target_os = "android")]
    not_responding_report: Mutex<Option<Arc<ProcessAnrReport>>>,
    #[cfg(target_os = "android")]
    error_report_receiver: Mutex<Option<native_framework::native_intent::component_reference::ComponentReference>>,
    #[cfg(target_os="android")]
    crash_handler: Mutex<Option<Arc<dyn native_framework::native_message::RustMessageCallback>>>,
    debugging: AtomicBool,
    // Original mRemoved belongs to this same ProcessRecord after its private map row retires.
    // All original AMS writers/readers keep their existing monitor; WPC reads through mListener.
    removed: AtomicBool,
    // These original members must outlive name/PID removal with a queued killLocked receiver.
    start_seq: AtomicU64,
    start_uptime_millis: AtomicU64,
    pending_start: AtomicBool,
    // Original ProcessRecord.mPendingFinishAttach remains on this same record after removal.
    pending_finish_attach: AtomicBool,
    persistent: AtomicBool,
    creation: Mutex<Option<Arc<ProcessRecordCreationInfo>>>,
    hosting: Mutex<Option<HostingRecord>>,
    // Original nullable ProcessRecord members, retained beyond ProcessMap removal.
    active_instrumentation: Mutex<Option<Arc<super::uid_observer::ActiveInstrumentationRecord>>>,
    isolated_entry_point: Mutex<Option<String>>,
    waiting_to_kill: Mutex<Option<String>>,
    application_death_link: Mutex<Option<Arc<ApplicationDeathLink>>>,
    dying_pid: AtomicI32,
    // Original volatile predecessor/successor fields. The successor is the original strong
    // field (also covering failed construction). The inward predecessor binds the same old
    // record, retained by its PID/dying roots until death clears this edge before retirement.
    predecessor: Mutex<Option<ProcessServiceBinding>>,
    successor: Mutex<Option<ProcessServiceReference>>,
    successor_start: Mutex<Option<Arc<SuccessorStart>>>,
    kill_uptime_millis: AtomicU64,
    package_dependencies: Mutex<BTreeSet<String>>,
    key: ProcessKey,
    application_uid: u32,
    sdk_sandbox: bool,
    isolated: bool,
    base_package_name: String,
    long_version_code: Option<i64>,
    process_lock: Arc<parking_lot::ReentrantMutex<()>>,
    // Original PackageList monitor; never hold the fields storage borrow across
    // its ProcessStats consumer.
    package_monitor: parking_lot::ReentrantMutex<()>,
    fields: Arc<Mutex<ProcessRecordSharedFields>>,
    // Original ProcessRecord.mServices. These lists belong to this retained record,
    // not to a PID/name lookup or a second ActiveServices membership cache.
    services: Mutex<ProcessServiceRecordFields>,
    // Original ProcessReceiverRecord.mCurReceiversSize. Modern BroadcastQueue
    // increments/decrements this same retained record at notifyStarted/StoppedRunning.
    cur_receivers: AtomicI32,
    // ProviderMap owns the outbound connection allocation. Its inward PPR binding
    // avoids connection.client -> mProviders -> connection membership cycles.
    #[cfg(target_os = "android")]
    provider_connections: Mutex<Vec<Weak<ProviderConnectionReference>>>,
    // The original PPR published ArrayMap. Entries retain the very same provider
    // member allocation used by ProviderMap, even before its endpoint publishes.
    #[cfg(target_os = "android")]
    published_providers: Mutex<Vec<(String, Arc<ProviderOomReference>)>>,
    // PPR.mLastProviderTime survives a process-name removal with this record.
    last_provider_time_uptime_millis: AtomicU64,
    process_state: Mutex<ProcessStateRecord>,
    // Original mUidRecord member. The ActiveUids publication and removal-local
    // root retain the same allocation through the original setUidRecord(null).
    uid_record: Mutex<Option<UidRecordBinding>>,
    last_activity_uptime_millis: AtomicU64,
    lru_seq: AtomicU64,
    // WPC strongly retains its AMS listener. The reverse edge is weak to preserve release.
    window_process: Mutex<Option<Arc<dyn ProcessWindowControllerBinding>>>,
}

/// Original activity-calculation callback, consumed through the same AMS WPC adapter.
pub trait ProcessComputeOomAdjCallback {
    /// Visible activity adjustment.
    fn on_visible_activity(&mut self);
    /// Pausing/paused activity adjustment.
    fn on_paused_activity(&mut self);
    /// Stopping activity adjustment with its actual finishing flag.
    fn on_stopping_activity(&mut self, finishing: bool);
    /// Other activity adjustment.
    fn on_other_activity(&mut self);
}

/// The one ATMS WPC retained by AMS ProcessRecord. Implemented by the AMS service adapter,
/// not by AMS runtime; the concrete ATMS owner must not enter the runtime crate dependency graph.
pub trait ProcessWindowController: Send + Sync + 'static {
    /// Inward binding to the same WPC allocation, without rooting the listener member cycle.
    fn binding(&self) -> Arc<dyn ProcessWindowControllerBinding>;
    /// Original ProcessRecord.getWindowProcessController().getConfiguration() bind read.
    fn configuration(&self) -> native_framework::native_configuration::Configuration;
    /// Original ATM LocalService compatibilityInfoForPackage for this generated ApplicationInfo.
    fn compatibility_info(&self, package: &str, uid: i32,
        info: native_framework::native_default_compatibility_info_client::ApplicationScreenInfo,
    ) -> Result<native_framework::native_default_compatibility_info_client::CompatibilityInfo, CallbackFailure>;
    fn handle(&self) -> WindowProcessHandle;
    fn set_persistent(&self, persistent: bool);
    fn set_pid(&self, pid: i32);
    /// Same WPC.getPid, distinct from ProcessRecord.getPid.
    fn pid(&self) -> i32;
    /// Same WPC instrumentation/wrapper timeout under its original Global monitor.
    fn input_dispatching_timeout_millis(&self) -> Result<i64, CallbackFailure>;
    /// Original ProcessErrorStateRecord.setCrashing mirrors this same WPC volatile field.
    fn set_crashing(&self, value: bool);
    /// Original ProcessErrorStateRecord.setNotResponding mirror, not a new error owner.
    fn set_not_responding(&self, value: bool);
    /// Original same-WPC ANR callbacks and visibility predicate, without a copied controller.
    fn app_early_not_responding(&self, annotation: &[u16]) -> Result<(), CallbackFailure>;
    fn app_not_responding(&self, report: &[u16]) -> Result<bool, CallbackFailure>;
    fn is_interesting_to_user_for_anr(&self) -> Result<bool, CallbackFailure>;
    #[cfg(target_os = "android")]
    fn stop_freezing_activities_for_error(&self) -> Result<(),CallbackFailure>;
    #[cfg(target_os="android")]
    fn on_handle_app_crash(&self)->Result<(),CallbackFailure>;
    #[cfg(target_os="android")]
    fn finish_top_crashed_activities(&self,reason:&str)->Result<i32,CallbackFailure>;
    #[cfg(target_os="android")]
    fn clear_package_preferred_for_home_activities(&self)->Result<(),CallbackFailure>;

    /// Same WPC's original error-dialog Context collection under ATMS global lock.
    #[cfg(target_os = "android")]
    fn display_contexts_with_error_dialogs(&self,
        contexts: &mut Vec<native_framework::native_context_impl::NativeApplicationContext>)
        -> Result<(), CallbackFailure>;
    /// Original ProcessRecord setters mirror the same WPC volatile scalar fields.
    fn set_debugging(&self, debugging: bool);
    /// Original wrapper result mirror; no WM monitor or callback in this scalar setter.
    fn set_using_wrapper(&self, using_wrapper: bool);
    /// Original ProcessRecord persistent flag mirror maintained by its actual writer.
    fn is_persistent(&self) -> bool;
    /// Original ProcessRecord activity predicates delegate to the same WPC volatile fields.
    fn has_activities(&self) -> bool;
    /// Original volatile visible bit, distinct from mHasActivities.
    fn has_visible_activities(&self) -> bool;
    /// Original mHasRecentTasks field.
    fn has_recent_tasks(&self) -> bool;
    /// Original ATMS allocation predicates used by ProcessStateRecord's per-pass cache.
    fn is_home_process(&self) -> bool;
    /// The same ATMS mPreviousProcess, without a name/PID lookup.
    fn is_previous_process(&self) -> Result<bool, CallbackFailure>;
    /// The same ATMS mHeavyWeightProcess.
    fn is_heavy_weight_process(&self) -> bool;
    /// Calls the real WM callback and returns its minimum layer rank.
    fn compute_oom_adj_from_activities(&self, callback: &mut dyn ProcessComputeOomAdjCallback) -> i32;
    /// Original recent-task bit is part of ProcessRecord.hasActivitiesOrRecentTasks.
    fn has_activities_or_recent_tasks(&self) -> bool;
    /// Original ProcessServiceRecord setter mirrors its field on this same WPC.
    fn set_has_client_activities(&self, has_client_activities: bool);
    fn set_has_foreground_services(&self, has_foreground_services: bool);
    fn on_service_started(&self, permission: Option<&str>) -> Result<(), CallbackFailure>;
    fn add_or_update_background_start_privileges(&self, entity: SpIBinder,
        source: Arc<dyn std::any::Any + Send + Sync>, allows_background_activity: bool,
        allows_foreground_service: bool, originating_token: Option<SpIBinder>)
        -> Result<(), CallbackFailure>;
    fn remove_background_start_privileges(&self, entity: &SpIBinder);
    fn clear_bound_client_uids(&self);
    fn add_bound_client_uid(&self, uid: i32, package: &str, flags: u64) -> Result<(), CallbackFailure>;
    /// Original ProcessStateRecord writer mirrors the same volatile WPC field.
    fn set_has_overlay_ui(&self, has_overlay_ui: bool);
    /// Original ProcessStateRecord.setHasTopUi mirrors the WPC field.
    fn set_has_top_ui(&self, has_top_ui: bool);
    fn set_reported_proc_state(&self, state: i32) -> Result<(), CallbackFailure>;
    /// Original ProcessStateRecord.setCurProcState updates the same WPC mCurProcState.
    fn set_current_proc_state(&self, state: i32);
    /// Original ProcessStateRecord.setCurAdj updates the same WPC mCurAdj.
    fn set_current_adj(&self, adjustment: i32);
    /// Original setCurRawAdj mirrors perceptibility to this same WPC allocation.
    fn set_perceptible(&self, perceptible: bool);
    /// Original ProcessStateRecord.setCurrentSchedulingGroup's same-WPC mirror.
    fn set_current_scheduling_group(&self, group: i32);
    /// Original WPC VR scheduling callback; it keeps its own mH/global-lock boundary.
    fn on_top_proc_changed(&self) -> Result<(), CallbackFailure>;
    fn set_pending_ui_clean(&self, pending: bool);
    fn set_thread(&self, thread: Option<SpIBinder>) -> Result<(), CallbackFailure>;
}

/// A ProcessRecord member binds its original WPC, not the lifetime of an adapter allocation.
/// Outward users retain the same WPC before leaving the field access interval.
pub trait ProcessWindowControllerBinding: Send + Sync + 'static {
    /// Roots that original WPC. A retired Rust adapter is not a retired WPC.
    fn retain(&self) -> Option<Arc<dyn ProcessWindowController>>;
}

/// Original ProcessRecord constructor's WPC allocation, receiving its already allocated record.
/// The returned controller and owner adapter retain the same canonical ProcessRecord identity.
pub trait ProcessWindowControllerFactory: Send + Sync + 'static {
    fn construct(&self, spec: &ProcessRecordCreationInfo, owner: ProcessRecordReportReference,
        processes: ProcessListAuthority)
        -> Result<Arc<dyn ProcessWindowController>, CallbackFailure>;
}

/// Error provenance at the persistent APP's actual ProcessList launch edge. Package's Native
/// image/invariant error cannot be recovered through AOSP's RuntimeException catch, whereas its
/// real Permission GID producer call runs inside that catch in the original ProcessList.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PersistentApplicationStartError {
    NativeArtifactOrInvariant(String),
    PermissionGidsProducer(String),
}

impl fmt::Display for PersistentApplicationStartError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NativeArtifactOrInvariant(message) | Self::PermissionGidsProducer(message) => {
                formatter.write_str(message)
            }
        }
    }
}

impl std::error::Error for PersistentApplicationStartError {}

/// The already-materialized Package ApplicationInfo retained by one persistent ProcessRecord.
/// Only the actual `startProcessLocked` edge selects its Native image, Permission GIDs and ISA;
/// retries use this same ApplicationInfo rather than an unrelated current Package snapshot.
pub trait ProcessPersistentApplicationSource: Send + Sync + 'static {
    /// Resolves launch facts from the retained original Package query row at the start edge.
    fn resolve_start_spec(&self) -> Result<ProcessStartSpec, PersistentApplicationStartError>;
}

/// The existing Framework `ActivityManager.checkUidPermission` path, evaluated only when
/// ProcessList constructs a new UidRecord. The service adapter calls Package's shared cache DSO.
pub trait ProcessUidPermissionQuery: Send + Sync + 'static {
    fn check_uid_permission(&self, permission: &str, uid: i32)
        -> Result<bool, CallbackFailure>;
}

/// The original BatteryStatsService call made first by AMS.noteUidProcessState.
pub trait ProcessUidBatteryEffects: Send + Sync + 'static {
    fn note_uid_process_state(&self, uid: i32, state: i32) -> Result<(), CallbackFailure>;
    fn note_foreground_event(&self, code: i32, package: &str, uid: i32)
        -> Result<(), CallbackFailure>;
}

/// The original AppOpsService call made after BatteryStatsService, under AMS's monitor.
pub trait ProcessUidAppOpsEffects: Send + Sync + 'static {
    fn update_uid_proc_state(&self, uid: i32, state: i32, capability: i32)
        -> Result<(), CallbackFailure>;
}

#[derive(Clone)]
struct ActivityTaskProcessBinding {
    internal: Option<ActivityTaskManagerInternal>,
    factory: Arc<dyn ProcessWindowControllerFactory>,
    uid_permission: Arc<dyn ProcessUidPermissionQuery>,
}

// These are the canonical fields, not a report-side copy or PID-indexed registry. Keeping
// them with the retained ProcessRecord reference also retains the original object after
// removal from mProcessNames. The start request's ApplicationInfo is only the creation input.
struct ProcessRecordSharedFields {
    // Original mBackgroundStartPrivileges must survive ProcessMap removal with this record.
    background_start_privileges: ProcessBackgroundStartPrivileges,
    thread: Option<SpIBinder>,
    // Native attach's retained method argument, NOT ProcessRecord.mThread. Only the
    // AMS-serialized bind/identity path reads this before makeActive publishes mThread.
    attaching_thread: Option<SpIBinder>,
    // Original ProcessRecord.mCompat, retained with this canonical record through removal.
    compatibility: Option<native_framework::native_default_compatibility_info_client::CompatibilityInfo>,
    // ProcessRecord.mOnewayThread's SameProcessApplicationThread wrapper. The wrapped Binder
    // remains mThread; only the system process retains the original shared FgThread Handler.
    same_process_handler: Option<Handler>,
    pid: i32,
    application_info_flags: ProcessApplicationInfoFlags,
    // Original ProcessRecord.mRenderThreadTid, not a separate scheduler state.
    render_thread_tid: i32,
    package_names: Vec<String>,
    // ProcessRecord.mPkgList maps each package to its own ProcessStateHolder version.
    package_versions: native_framework::native_array_map::ArrayMap<String, Option<i64>>,
    // ProcessRecord.mUnlocked is sampled once from StorageManager during attach, not at unlock.
    unlocked_at_attach: bool,
    // Original ProcessRecord.mOptRecord, retained with this record rather than a report cache.
    cached_optimizer: ProcessCachedOptimizerRecord,
    // ProcessProfileRecord.mCurCpuTime/mLastCpuTime live with the canonical ProcessRecord.
    cur_cpu_time: i64,
    last_cpu_time: i64,
    // ProcessProfileRecord's current/historical hosting type bitmasks share this identity.
    current_hosting_component_types: u32,
    historical_hosting_component_types: u32,
    // ProcessProfileRecord.mPendingUiClean, shared with this record's one WPC.
    pending_ui_clean: bool,
    // ProcessProfileRecord fields retained with this exact ProcessRecord reference after its
    // name/PID mapping is removed. AppProfiler's mProfilerLock serializes their consumers.
    pss: ProcessPssFields,
}

#[derive(Default)]
struct ProcessServiceRecordFields {
    // Original members keep their complete canonical allocations and required
    // attribution leases when routing removal throws. Their activity member
    // binds the actual holder/Activity, not a temporary escaping wrapper. Lifetime
    // ends only at the original remove/removeAllConnections, not a stack return.
    connections: Vec<Arc<ProcessServiceConnectionMember>>,
    running_services: Vec<Arc<super::services::ServiceRecordAllocation>>,
    executing_services: Vec<Arc<super::services::ServiceRecordAllocation>>,
    execute_foreground: bool,
    allowlist_manager: bool,
    bound_client_uids: BTreeSet<i32>,
    has_foreground_services: bool,
    foreground_service_types: u32,
    has_type_none_foreground_service: bool,
    has_reported_foreground_services: bool,
    reported_foreground_service_types: u32,
    has_top_started_almost_perceptible_services: bool,
    last_top_started_almost_perceptible_bind_request_uptime_millis: i64,
    has_client_activities: bool,
    has_above_client: bool,
    treated_like_activity: bool,
    connection_service: Option<super::services::ServiceId>,
    connection_group: i32,
    connection_importance: i32,
}

// One original PSR member, not a second connection or routing table. The canonical
// allocation retains state and its original Activity binding. Do not keep the
// escaping HolderReference here: its snapshot roots include this PSR's client,
// and retaining it from a member would add a holder-source -> PSR -> holder-source
// cycle independent of original activity attachment. The attributed client root
// ends at the actual remove/removeAllConnections.
// A removeConnection failure in killServices must not discard them with a stack local.
struct ProcessServiceConnectionMember {
    allocation: Arc<super::services::ConnectionRecordAllocation>,
    // ConnectionRecord.binding.service is a strong original member, including
    // its current mApp/WPC. Keeping just ServiceRecordAllocation would lose
    // those roots when routing removal throws and the escaping connection exits.
    // This is the same weak-cached service lease updated by setProcess, not a
    // snapshot of mApp or another ServiceRecord. Original member removal clears
    // this edge before a successful process cleanup removes its name/PID roots.
    _service: Arc<super::services::ServiceRecordOomReference>,
    _attributed_client: Option<ProcessServiceReference>,
}

struct ProcessPssFields {
    // Original ProcessProfileRecord.mThread has its own publication/cleanup point
    // under mProfilerLock; it is not the private attach Binder or ProcessRecord.mThread.
    thread: Option<SpIBinder>,
    // ProcessProfileRecord.mBaseProcessTracker exists only from makeActive to makeInactive.
    process_stats_active: bool,
    set_proc_state: i32,
    // Original updateProcState copies all four mState members under mProfilerLock.
    // Their diagnostic/readout consumers remain separate from PSS scheduling.
    #[allow(dead_code)]
    set_adj: i32,
    #[allow(dead_code)]
    cur_raw_adj: i32,
    last_state_time: u64,
    last_pss_time: u64,
    // Original non-forced PSS scheduler reads this field; only the full boot poll is active.
    #[allow(dead_code)]
    next_pss_time: u64,
    pss_proc_state: i32,
    pss_stat_type: i32,
    tracker: ProcStateMemTracker,
    initial_idle_pss: i64,
    last_pss: i64,
    last_swap_pss: i64,
    last_cached_pss: i64,
    last_cached_swap_pss: i64,
    last_rss: i64,
}

// ProcessList.ProcStateMemTracker: the pending calculation is committed only when the
// corresponding PSS request is actually sampled, and is aborted when a pending request
// is replaced. These are the API-34 ProcessList tables, in PROC_MEM order.
struct ProcStateMemTracker {
    highest_mem: [usize; 5],
    scaling_factor: [f32; 5],
    total_highest_mem: usize,
    pending_mem_state: i32,
    pending_highest_mem_state: usize,
    pending_scaling_factor: f32,
}

impl Default for ProcStateMemTracker {
    fn default() -> Self {
        Self { highest_mem: [5; 5], scaling_factor: [1.0; 5],
            total_highest_mem: 4, pending_mem_state: -1,
            pending_highest_mem_state: 4, pending_scaling_factor: 1.0 }
    }
}

fn proc_mem_state(proc_state: i32) -> usize {
    const STATES: [usize; 20] = [0, 0, 1, 2, 1, 2, 2, 2, 2, 2, 3, 4, 1, 2, 4, 4, 4, 4, 4, 4];
    // The original Java array access throws for an invalid process state. An invalid
    // state must never silently enter a valid PSS bucket.
    STATES[usize::try_from(proc_state).expect("invalid process state for PSS")]
}

pub(crate) fn proc_states_differ_for_mem(first: i32, second: i32) -> bool {
    proc_mem_state(first) != proc_mem_state(second)
}

impl ProcStateMemTracker {
    fn compute_next(&mut self, proc_state: i32, test: bool, sleeping: bool, now: u64) -> u64 {
        const FIRST_AWAKE: [u64; 5] = [30_000, 10_000, 20_000, 20_000, 20_000];
        const SAME_AWAKE: [u64; 5] = [600_000, 60_000, 600_000, 300_000, 600_000];
        const FIRST_ASLEEP: [u64; 5] = [60_000, 20_000, 30_000, 30_000, 60_000];
        const SAME_ASLEEP: [u64; 5] = SAME_AWAKE;
        const FIRST_TEST: [u64; 5] = [3_000, 3_000, 5_000, 5_000, 5_000];
        const SAME_TEST: [u64; 5] = [15_000, 10_000, 10_000, 15_000, 15_000];
        let mem_state = proc_mem_state(proc_state);
        let highest = mem_state.min(self.total_highest_mem);
        let first = highest < self.highest_mem[mem_state];
        self.pending_mem_state = mem_state as i32;
        self.pending_highest_mem_state = highest;
        let scale = if first { 1.0 } else { self.scaling_factor[mem_state] };
        self.pending_scaling_factor = if first { 1.0 } else { scale * 1.5 };
        let table = if test {
            if first { &FIRST_TEST } else { &SAME_TEST }
        } else if sleeping {
            if first { &FIRST_ASLEEP } else { &SAME_ASLEEP }
        } else if first { &FIRST_AWAKE } else { &SAME_AWAKE };
        let delay = ((*table.get(mem_state).unwrap() as f32 * scale) as u64).min(3_600_000);
        now.wrapping_add(delay)
    }

    fn commit(&mut self) {
        if self.pending_mem_state >= 0 {
            let mem_state = self.pending_mem_state as usize;
            self.highest_mem[mem_state] = self.pending_highest_mem_state;
            self.scaling_factor[mem_state] = self.pending_scaling_factor;
            self.total_highest_mem = self.pending_highest_mem_state;
            self.pending_mem_state = -1;
        }
    }
}

impl Default for ProcessPssFields {
    fn default() -> Self {
        Self { thread: None, process_stats_active: false,
            set_proc_state: 0, set_adj: 0, cur_raw_adj: 0,
            last_state_time: 0,
            last_pss_time: 0, next_pss_time: 0,
            pss_proc_state: PROCESS_STATE_NONEXISTENT, pss_stat_type: 0,
            tracker: ProcStateMemTracker::default(), initial_idle_pss: 0,
            last_pss: 0, last_swap_pss: 0, last_cached_pss: 0,
            last_cached_swap_pss: 0, last_rss: 0 }
    }
}

impl ProcessPssFields {
    fn init(&mut self, now: u64) {
        self.last_pss_time = now;
        self.next_pss_time = now;
    }
}

#[derive(Clone)]
pub(crate) struct ProcessPssProfile(Arc<ProcessRecordReference>);

pub(crate) struct ProcessPssSnapshot {
    pub(crate) key: ProcessKey,
    pub(crate) application_uid: u32,
    pub(crate) base_package_name: String,
    pub(crate) long_version_code: Option<i64>,
    pub(crate) package_names: Vec<String>,
    pub(crate) package_versions: std::collections::BTreeMap<String, Option<i64>>,
    pub(crate) current_hosting_component_types: u32,
    pub(crate) historical_hosting_component_types: u32,
    pub(crate) pid: i32,
    pub(crate) thread_attached: bool,
    pub(crate) set_proc_state: i32,
    pub(crate) last_state_time: u64,
    pub(crate) last_pss_time: u64,
    pub(crate) pss_proc_state: i32,
    pub(crate) pss_stat_type: i32,
}

impl ProcessPssProfile {
    pub(crate) fn same_profile(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
    pub(crate) fn update_from_oom_state(&self, process: &ProcessServiceReference) {
        assert!(Arc::ptr_eq(&self.0, &process.record.record));
        let (proc_state, adj, raw_adj, last_state_time) = {
            let state = lock_unpoisoned(&process.record.record.process_state);
            (state.cur_proc_state, state.cur_adj, state.cur_raw_adj, state.last_state_time)
        };
        let mut fields = lock_unpoisoned(&self.0.fields);
        fields.pss.set_proc_state = proc_state;
        fields.pss.set_adj = adj;
        fields.pss.cur_raw_adj = raw_adj;
        fields.pss.last_state_time = last_state_time;
    }
    pub(crate) fn next_pss_time(&self) -> u64 {
        lock_unpoisoned(&self.0.fields).pss.next_pss_time
    }
    pub(crate) fn last_pss_time(&self) -> u64 {
        lock_unpoisoned(&self.0.fields).pss.last_pss_time
    }
    pub(crate) fn last_pss(&self) -> i64 {
        lock_unpoisoned(&self.0.fields).pss.last_pss
    }
    pub(crate) fn last_state_time(&self) -> u64 {
        lock_unpoisoned(&self.0.fields).pss.last_state_time
    }
    pub(crate) fn set_single_pss_request(&self, proc_state: i32) {
        let mut fields = lock_unpoisoned(&self.0.fields);
        fields.pss.pss_proc_state = proc_state;
        fields.pss.pss_stat_type = 0; // ProcessStats.ADD_PSS_INTERNAL_SINGLE
    }
    pub(crate) fn compute_and_set_next_pss_time(&self, proc_state: i32,
        test: bool, sleeping: bool, now: u64) {
        let mut fields = lock_unpoisoned(&self.0.fields);
        let pss = &mut fields.pss;
        pss.next_pss_time = pss.tracker.compute_next(proc_state, test, sleeping, now);
    }
    pub(crate) fn process_stats_is_active(&self) -> bool {
        lock_unpoisoned(&self.0.fields).pss.process_stats_active
    }

    pub(crate) fn set_process_stats_active(&self, active: bool) {
        lock_unpoisoned(&self.0.fields).pss.process_stats_active = active;
    }

    pub(crate) fn set_thread(&self, thread: Option<SpIBinder>) {
        let previous = std::mem::replace(&mut lock_unpoisoned(&self.0.fields).pss.thread, thread);
        drop(previous);
    }

    pub(crate) fn snapshot(&self) -> ProcessPssSnapshot {
        let _packages = self.0.package_monitor.lock();
        let fields = lock_unpoisoned(&self.0.fields);
        ProcessPssSnapshot { key: self.0.key.clone(),
            application_uid: self.0.application_uid,
            base_package_name: self.0.base_package_name.clone(),
            long_version_code: self.0.long_version_code,
            package_names: fields.package_names.clone(),
            package_versions: fields.package_versions.iter().map(|(name,version)|(name.clone(),*version)).collect(),
            current_hosting_component_types: fields.current_hosting_component_types,
            historical_hosting_component_types: fields.historical_hosting_component_types,
            pid: fields.pid,
            thread_attached: fields.pss.thread.is_some(),
            set_proc_state: fields.pss.set_proc_state,
            last_state_time: fields.pss.last_state_time,
            last_pss_time: fields.pss.last_pss_time,
            pss_proc_state: fields.pss.pss_proc_state,
            pss_stat_type: fields.pss.pss_stat_type }
    }

    pub(crate) fn with_process_stats_packages(&self,
        consumer: &dyn Fn(&ProcessPssSnapshot) -> Result<(), CallbackFailure>)
        -> Result<(), CallbackFailure> {
        let _packages = self.0.package_monitor.lock();
        consumer(&self.snapshot())
    }

    pub(crate) fn abort_next_pss_time(&self) {
        lock_unpoisoned(&self.0.fields).pss.tracker.pending_mem_state = -1;
    }

    pub(crate) fn request_full_pss(&self, now: u64, stat_type: i32, sleeping: bool) {
        let mut fields = lock_unpoisoned(&self.0.fields);
        let pss = &mut fields.pss;
        pss.pss_proc_state = pss.set_proc_state;
        pss.pss_stat_type = stat_type;
        pss.next_pss_time = pss.tracker.compute_next(pss.set_proc_state, false,
            sleeping, now);
    }

    pub(crate) fn commit_next_pss_time(&self) {
        lock_unpoisoned(&self.0.fields).pss.tracker.commit();
    }

    pub(crate) fn record_sample_fields(&self, now: u64, proc_state: i32,
        pss: i64, swap_pss: i64, rss: i64) {
        let mut fields = lock_unpoisoned(&self.0.fields);
        let profile = &mut fields.pss;
        profile.last_pss_time = now;
        if profile.initial_idle_pss == 0 { profile.initial_idle_pss = pss; }
        profile.last_pss = pss;
        profile.last_swap_pss = swap_pss;
        if proc_state >= PROCESS_STATE_HOME {
            profile.last_cached_pss = pss;
            profile.last_cached_swap_pss = swap_pss;
        }
        profile.last_rss = rss;
    }

    pub(crate) fn skip_pss_due_to_frozen(&self) -> bool {
        let mut fields = lock_unpoisoned(&self.0.fields);
        if !fields.cached_optimizer.frozen { return false; }
        let collected = fields.cached_optimizer.has_collected_frozen_pss;
        fields.cached_optimizer.has_collected_frozen_pss = true;
        collected
    }

    pub(crate) fn update_proc_state(&self, next: i32, now: u64, sleeping: bool) {
        let mut fields = lock_unpoisoned(&self.0.fields);
        let pss = &mut fields.pss;
        let changed = pss.set_proc_state == PROCESS_STATE_NONEXISTENT
            || proc_mem_state(pss.set_proc_state) != proc_mem_state(next);
        if changed { pss.last_state_time = now; }
        pss.set_proc_state = next;
        if changed {
            pss.next_pss_time = pss.tracker.compute_next(next, false, sleeping, now);
        }
    }
}

// Original per-process record. The optimizer updates it under AMS's process monitor.
#[derive(Default)]
struct ProcessCachedOptimizerRecord {
    // Original mLastOomAdjChangeReason: Java int constructor default OOM_ADJ_REASON_NONE=0.
    last_oom_adj_change_reason: i32,
    frozen: bool,
    has_collected_frozen_pss: bool,
    pending_freeze: bool,
    freezer_override: bool,
    freeze_sticky: bool,
    has_pending_compact: bool,
    last_freeze_timeout: u64,
    earliest_freezable: u64,
    last_compaction: Option<(u64, [i64; 4])>,
    // Original Java constructor defaults; ProcessList's INSTALL_PACKAGES
    // exemption writer and OomAdjuster's per-computation writer use this object.
    freeze_exempt: bool,
    should_not_freeze: bool,
    // Original init(now) is its first producer, before the WPC is constructed.
    // Later transitions remain owned by the real freeze/unfreeze producer.
    freeze_unfreeze_time: Option<u64>,
}
impl ProcessCachedOptimizerRecord {
    fn init(&mut self, now: u64) { self.freeze_unfreeze_time = Some(now); }
    fn reset_for_kill(&mut self) {
        self.pending_freeze = false;
        self.frozen = false;
        self.has_collected_frozen_pss = false;
        self.freeze_unfreeze_time = None;
    }
}

/// A retained reference to the ProcessRecord chosen by findAppProcess, not a generation receipt.
/// Reports must keep this object even if its name/PID mapping is subsequently removed or reused.
#[derive(Clone)]
pub struct ProcessRecordReportReference {
    record: Arc<ProcessRecordReference>,
}

/// AnrHelper's retained ProcessRecord and that object's original WPC member. The queue
/// keeps both roots; neither is re-created from a PID at callback time.
#[derive(Clone)]
pub struct ProcessAnrReference {
    record: ProcessRecordReportReference,
    _window: Arc<dyn ProcessWindowController>,
}

/// Inward original ProcessRecord/Data capture used by its error-dialog fields.
/// The object-safe facet bounds the compiler's structural auto-trait proof; it
/// does not change the original weak captures or issue another Android object.
#[cfg(target_os = "android")]
#[derive(Clone)]
pub struct ProcessAnrBinding(Arc<dyn ProcessAnrBindingOwner>);

#[cfg(target_os = "android")]
trait ProcessAnrBindingOwner: Send + Sync {
    fn rooted(&self) -> Result<ProcessAnrRoot, CallbackFailure>;
}

#[cfg(target_os = "android")]
struct ProcessAnrInwardFields {
    record: Weak<ProcessRecordReference>,
    window: Arc<dyn ProcessWindowControllerBinding>,
    owner: ProcessListBinding,
}

/// The original AMS/ProcessRecord/WPC roots retained together through dispatch and release.
/// The object roots retire before the enclosing AMS owner is released.
#[cfg(target_os = "android")]
pub struct ProcessAnrRoot {
    /// Same original ProcessRecord, even after its name/PID row is removed.
    pub process: ProcessAnrReference,
    /// The same original ProcessList/AMS state, not a new process lookup.
    pub owner: ProcessListAuthority,
}

#[cfg(target_os = "android")]
impl ProcessAnrBinding {
    /// Promotes the exact original Record/WPC/AMS; expiration is not a null value.
    pub fn rooted(&self) -> Result<ProcessAnrRoot, CallbackFailure> { self.0.rooted() }
}
#[cfg(target_os = "android")]
impl ProcessAnrBindingOwner for ProcessAnrInwardFields {
    /// Promotes the captured original allocation; expiration is not a nullable ProcessRecord.
    fn rooted(&self) -> Result<ProcessAnrRoot, CallbackFailure> {
        let owner = self.owner.retain().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, "ANR dialog lost its original AMS source")))?;
        let record = self.record.upgrade().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, "ANR dialog lost its original ProcessRecord")))?;
        let window = self.window.retain().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, "ANR dialog lost its same WPC source")))?;
        Ok(ProcessAnrRoot { process: ProcessAnrReference {
            record: ProcessRecordReportReference { record }, _window: window }, owner })
    }
}

/// Selected same-Record field reads used for ANR text/atoms and a captured pid local.
/// This has no Object identity, mutable authority, membership cache or lifetime gate.
#[derive(Clone)]
pub struct ProcessAnrFields {
    pub key:ProcessKey,
    pub application_info_flags:Option<ProcessApplicationInfoFlags>,
    pub package_name:String,
    pub user_id:u32,
    pub pid:i32,
    pub sdk_sandbox:bool,
}

impl fmt::Debug for ProcessAnrReference {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("ProcessAnrReference").field("key", self.record.key())
            .field("pid", &self.record.pid()).finish()
    }
}
impl ProcessAnrReference {
    /// Same original ProcessRecord/WPC already held by a ServiceRecord or provider.
    pub(crate) fn from_service(record: &ProcessServiceReference) -> Self {
        Self {record:record.record.clone(), _window:record.window.clone()}
    }
    /// The producer already holds this same Record; upgrade its actual WPC field
    /// at that original caller, before any later queue/callback retirement.
    pub(crate) fn from_report(record: &ProcessRecordReportReference) -> Result<Self,CallbackFailure> {
        record.retained_service_reference().map(|root| Self::from_service(&root))
    }
    /// Original AnrRecord compares mApp.mPid once immediately before processing.
    pub(crate) fn pid(&self)->i32 { self.record.pid() }
    pub(crate) fn has_thread(&self)->bool { lock_unpoisoned(&self.record.record.fields).thread.is_some() }
    /// Same immutable ProcessRecord key, without a map, new snapshot or extra field lock.
    pub(crate) fn key(&self)->&ProcessKey {self.record.key()}
    /// Same immutable ProcessRecord.processName, without a map or report snapshot.
    pub fn process_name(&self)->&str {self.record.process_name()}
    #[cfg(target_os = "android")]
    pub(crate) fn error_dialog_description(&self)->String {process_record_description(&self.record.record)}
    /// Original isDebugging reads this same Record even after name/PID-map removal.
    pub fn is_debugging(&self)->bool {self.record.record.debugging.load(Ordering::Relaxed)}
    /// Original getActiveInstrumentation on this same retained ProcessRecord.
    pub fn has_active_instrumentation(&self)->bool {
        lock_unpoisoned(&self.record.record.active_instrumentation).is_some()
    }
    #[cfg(target_os = "android")]
    pub(crate) fn is_crashing(&self)->bool {lock_unpoisoned(&self.record.record.error_state).crashing}
    #[cfg(target_os = "android")]
    pub(crate) fn is_not_responding(&self)->bool {lock_unpoisoned(&self.record.record.error_state).not_responding}
    #[cfg(target_os = "android")]
    pub(crate) fn is_force_crash_report(&self)->bool {lock_unpoisoned(&self.record.record.error_state).force_crash_report}
    /// Transient reads for the selected ANR report, never a ProcessMap membership
    /// or generation test. Unrelated launch-only DTO fields are not fabricated.
    pub(crate) fn anr_fields(&self)->ProcessAnrFields {
        let root=&self.record.record;
        let info=root.creation();
        ProcessAnrFields {key:root.key.clone(), application_info_flags:Some(root.application_info_flags()),
            package_name:info.package_name.clone(), user_id:info.user_id, pid:root.pid(),
            sdk_sandbox:root.sdk_sandbox}
    }
    /// Borrows the actual WPC field root retained when this Record entered AnrHelper.
    pub fn window(&self) -> &dyn ProcessWindowController { self._window.as_ref() }
    /// Original ProcessRecord header reads stay under mProcLock, without a storage borrow
    /// crossing Package Binder queries from the caller's composition callback.
    pub fn with_report_fields<R>(&self, compose: impl FnOnce(&ProcessRecordReportFields) -> R) -> R {
        self.record.with_fields(compose)
    }
    /// Original mInfo fields, retained with this Record rather than re-resolved by package name.
    pub fn application_label_fields(&self)
        -> native_framework::native_application_info_client::ApplicationLabelFields {
        self.record.record.creation().application_label_fields.clone()
    }
    /// Original pkgList.size read under its same PackageList monitor.
    pub fn package_count(&self) -> usize {
        let _packages = self.record.record.package_monitor.lock();
        lock_unpoisoned(&self.record.record.fields).package_versions.len()
    }
    /// Original PackageList.valueAt order, under its SAME monitor. Zero packages
    /// returns null rather than an empty list; no unknown version becomes zero.
    #[cfg(target_os = "android")]
    pub fn versioned_packages(&self)->Result<Option<Vec<(String,i64)>>,CallbackFailure> {
        let _packages = self.record.record.package_monitor.lock();
        let fields = lock_unpoisoned(&self.record.record.fields);
        if fields.package_versions.is_empty() { return Ok(None); }
        fields.package_versions.iter().map(|(name,version)| match version {
            Some(version) => Ok((name.clone(),*version)),
            None => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "ProcessList PackageList original ProcessStatsHolder appVersion is not paired"))),
        }).collect::<Result<Vec<_>,_>>().map(Some)
    }
    #[cfg(target_os = "android")]
    pub fn service_reference(&self)->ProcessServiceReference {
        ProcessServiceReference { record:self.record.clone(), window:self._window.clone() }
    }
    #[cfg(target_os = "android")]
    pub fn report_reference(&self)->ProcessRecordReportReference {self.record.clone()}
    /// Original volatile mPersistent, on the same object after process-map removal.
    pub fn is_persistent(&self) -> bool { self.record.record.is_persistent() }
    #[cfg(target_os = "android")]
    pub(crate) fn error_dialog_controller(&self)->&super::error_dialog_controller::ErrorDialogController {
        &self.record.record.error_dialogs
    }
    #[cfg(target_os = "android")]
    pub(crate) fn set_anr_data(&self,data:Option<Arc<super::app_not_responding_dialog::AnrDialogData>>){
        let retired=std::mem::replace(&mut *lock_unpoisoned(&self.record.record.anr_data),data);drop(retired);
    }
    #[cfg(target_os = "android")]
    pub(crate) fn anr_data(&self)->Option<Arc<super::app_not_responding_dialog::AnrDialogData>>{
        lock_unpoisoned(&self.record.record.anr_data).clone()
    }
    #[cfg(target_os = "android")]
    pub(crate) fn set_error_report_receiver(&self,
        receiver:Option<native_framework::native_intent::component_reference::ComponentReference>){
        let retired=std::mem::replace(&mut *lock_unpoisoned(&self.record.record.error_report_receiver),receiver);drop(retired);
    }
    #[cfg(target_os = "android")]
    pub(crate) fn has_error_report_receiver(&self)->bool{lock_unpoisoned(&self.record.record.error_report_receiver).is_some()}
    #[cfg(target_os = "android")]
    pub(crate) fn error_report_receiver(&self)->Option<native_framework::native_intent::component_reference::ComponentReference>{
        lock_unpoisoned(&self.record.record.error_report_receiver).clone()
    }
    #[cfg(target_os = "android")]
    pub(crate) fn make_not_responding_report(&self,activity:Option<String>,short_message:Vec<u16>,long_message:Vec<u16>){
        lock_unpoisoned(&self.record.record.error_state).not_responding=true;
        self._window.set_not_responding(true);
        let report=Arc::new(ProcessAnrReport{process_name:self.process_name().to_owned(),pid:self.pid(),
            uid:self.record.record.application_uid as i32,activity,short_message,long_message});
        let retired=lock_unpoisoned(&self.record.record.not_responding_report).replace(report);drop(retired);
    }
    #[cfg(target_os = "android")]
    pub(crate) fn not_responding_report(&self)->Option<Arc<ProcessAnrReport>>{lock_unpoisoned(&self.record.record.not_responding_report).clone()}
    #[cfg(target_os="android")]
    pub(crate) fn clear_error_state_for_user_kill(&self){
        lock_unpoisoned(&self.record.record.error_state).crashing=false;
        self._window.set_crashing(false);
        let retired=lock_unpoisoned(&self.record.record.error_state).crashing_report.take();drop(retired);
        lock_unpoisoned(&self.record.record.error_state).not_responding=false;
        self._window.set_not_responding(false);
        self.clear_not_responding_report();
    }
    #[cfg(target_os="android")]
    pub(crate) fn mark_bad_and_removed(&self){
        lock_unpoisoned(&self.record.record.error_state).bad=true;
        self.record.record.removed.store(true,Ordering::SeqCst);
    }
    #[cfg(target_os="android")]
    pub(crate) fn crash_handler(&self)->Option<Arc<dyn native_framework::native_message::RustMessageCallback>>{
        lock_unpoisoned(&self.record.record.crash_handler).clone()
    }
    pub(crate) fn is_isolated(&self)->bool{self.record.record.isolated}
    #[cfg(target_os = "android")]
    pub(crate) fn clear_not_responding_for_wait(&self){
        lock_unpoisoned(&self.record.record.error_state).not_responding=false;self._window.set_not_responding(false);
    }
    #[cfg(target_os = "android")]
    pub(crate) fn clear_not_responding_report(&self){
        let retired=lock_unpoisoned(&self.record.record.not_responding_report).take();drop(retired);
    }
    /// Original ProcessRecord.isInterestingToUserLocked, not a cached visibility snapshot.
    pub fn is_interesting_to_user(&self) -> Result<bool, CallbackFailure> {
        if self._window.is_interesting_to_user_for_anr()? { return Ok(true); }
        Ok(lock_unpoisoned(&self.record.record.services).has_foreground_services)
    }
    pub fn is_interesting_for_background_traces(&self) -> Result<bool, CallbackFailure> {
        if self.record.pid() == std::process::id() as i32 { return Ok(true); }
        if self.is_interesting_to_user()? { return Ok(true); }
        if self.record.record.creation().package_name == "com.android.systemui" { return Ok(true); }
        let state = lock_unpoisoned(&self.record.record.process_state);
        Ok(state.has_top_ui || state.has_overlay_ui)
    }
}

/// Original getTopApp's retained ProcessRecord and its actual WPC member. The WPC binding
/// stored inward in the canonical record is not the root of this escaped OOM use.
#[derive(Clone)]
pub struct ProcessTopAppReference {
    record: ProcessRecordReportReference,
    _window_root: Arc<dyn ProcessWindowController>,
}

impl ProcessTopAppReference {
    /// Pairs the already selected original mOwner with its same WPC, inside AMS's adapter.
    pub fn new(record: ProcessRecordReportReference,
        window: Arc<dyn ProcessWindowController>) -> Self {
        Self { record, _window_root: window }
    }
    /// Retains the exact original record, without looking up its UID/name/PID again.
    pub fn record(&self) -> &ProcessRecordReportReference { &self.record }
}

impl ProcessRecordReportReference {
    /// Retains this actual Record and its current WPC before dispatch/queue escape.
    pub fn anr_reference(&self) -> Result<ProcessAnrReference, CallbackFailure> {
        ProcessAnrReference::from_report(self)
    }

    /// Original ProcessRecord.isRemoved, on the same retained object, not a PID/name lookup.
    pub fn is_removed(&self) -> bool { self.record.removed.load(Ordering::SeqCst) }

    /// Original ProcessRecord.toString on this SAME retained record, including
    /// after its PID/name-map entry is removed or replaced.
    pub fn original_description_utf16(&self) -> Vec<u16> {
        process_record_description(&self.record).to_utf16_vec()
    }
    #[cfg(target_os = "android")]
    pub(crate) fn is_bad_for_provider(&self) -> bool {
        lock_unpoisoned(&self.record.error_state).bad
    }
    pub(crate) fn original_description(&self) -> String {
        process_record_description(&self.record)
    }
    pub(crate) fn frozen_for_cleanup(&self) -> bool {
        lock_unpoisoned(&self.record.fields).cached_optimizer.frozen
    }
    /// Original getPid on this retained ProcessRecord, including after map removal.
    pub fn pid(&self) -> i32 { self.record.pid() }
    /// This same record's immutable process name and runtime UID, not a new lookup.
    pub fn key(&self) -> &ProcessKey { &self.record.key }
    pub(crate) fn start_seq(&self) -> u64 { self.record.start_seq() }
    /// Original ProcessRecord package membership, read under the package monitor.
    pub fn has_package(&self, package: &str) -> bool {
        let _packages = self.record.package_monitor.lock();
        lock_unpoisoned(&self.record.fields).package_names.iter().any(|name| name == package)
    }
    pub fn diagnostic(&self) -> String {
        format!("ProcessRecord{{{:p} {}}}", Arc::as_ptr(&self.record.fields),
            process_short_name_fields(self.record.pid(), self.record.application_uid,
                self.record.key.uid, self.record.key.uid / 100_000,
                &self.record.key.process_name))
    }
    pub(crate) fn broadcast_process_freezable(&self) -> bool {
        let _process = self.record.process_lock.lock();
        let fields = lock_unpoisoned(&self.record.fields);
        fields.cached_optimizer.pending_freeze || fields.cached_optimizer.frozen
    }
    pub(crate) fn broadcast_process_instrumented(&self) -> bool {
        lock_unpoisoned(&self.record.active_instrumentation).is_some()
    }
    pub(crate) fn broadcast_process_persistent(&self) -> bool {
        self.record.persistent.load(Ordering::Acquire)
    }
    pub(crate) fn broadcast_set_proc_state(&self) -> i32 {
        self.record.set_proc_state.load(Ordering::Acquire)
    }
    pub(crate) fn broadcast_process_warm(&self) -> bool {
        self.record.get().is_some() && !self.record.killed.load(Ordering::Relaxed)
    }
    pub(crate) fn waiting_to_kill(&self) -> Option<String> {
        lock_unpoisoned(&self.record.waiting_to_kill).clone()
    }
    #[allow(dead_code)]
    pub(crate) fn set_waiting_to_kill(&self, value: Option<String>) {
        let previous = std::mem::replace(&mut *lock_unpoisoned(&self.record.waiting_to_kill), value);
        drop(previous);
    }
    pub(crate) fn raw_exit_info_for_kill(&self, reason: &[u16], subreason: i32) -> AppExitInfoKill {
        self.record.kill_exit_info(reason, subreason)
    }
    pub(crate) fn raw_exit_info_for_death(&self) -> AppExitInfoKill {
        self.record.exit_info_raw(None, SUBREASON_UNKNOWN)
    }
    pub(crate) fn increment_cur_receivers(&self) {
        self.record.cur_receivers.fetch_add(1, Ordering::Relaxed);
    }
    pub(crate) fn decrement_cur_receivers(&self) {
        self.record.cur_receivers.fetch_sub(1, Ordering::Relaxed);
    }
    pub(crate) fn number_of_cur_receivers(&self) -> i32 {
        self.record.cur_receivers.load(Ordering::Relaxed)
    }
}

/// Original ServiceRecord.app/AppBindRecord.client outward ProcessRecord root.
/// Canonical storage binds WPC weakly to avoid its mListener cycle; component
/// consumers retain the same strong ProcessRecord/WPC pair. Fields and construction
/// stay within this owner, including through public same-AMS Rust trait signatures.
#[derive(Clone)]
pub struct ProcessServiceReference {
    record: ProcessRecordReportReference,
    window: Arc<dyn ProcessWindowController>,
}

// Resident ServiceRecord/AppBindRecord links bind the same allocation without
// retaining the outward reference's owner roots. Their escaping references
// promote this pair before invoking any original reader or callback.
#[derive(Clone)]
pub(crate) struct ProcessServiceBinding {
    record: Weak<ProcessRecordReference>,
    // Immutable same-record hash projected while its actual strong source lives;
    // like the original ArrayMap key hash, it adds no later upgrade/liveness gate.
    identity_hash: i32,
    window: Arc<dyn ProcessWindowControllerBinding>,
}

impl ProcessServiceBinding {
    pub(crate) fn retain(&self) -> ProcessServiceReference {
        ProcessServiceReference {
            record: ProcessRecordReportReference {
                record: self.record.upgrade().expect("resident service lost its ProcessRecord source"),
            },
            window: self.window.retain().expect("resident service lost its same WPC source"),
        }
    }
    #[cfg(target_os = "android")]
    pub(crate) fn owns_published_provider(&self, provider: &Arc<ProviderOomReference>) -> bool {
        self.record.upgrade().map_or(false, |record| {
            let members = lock_unpoisoned(&record.published_providers);
            members.iter().any(|(_, member)| Arc::ptr_eq(member, provider))
        })
    }
    pub(crate) fn same_record(&self, other: &ProcessServiceReference) -> bool {
        self.record.as_ptr() == Arc::as_ptr(&other.record.record)
    }
    pub(crate) fn service_identity_hash(&self) -> i32 {
        self.identity_hash
    }
}

impl fmt::Debug for ProcessServiceReference {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("ProcessServiceReference")
            .field("record", &Arc::as_ptr(&self.record.record))
            .field("window", &Arc::as_ptr(&self.window)).finish()
    }
}
impl PartialEq for ProcessServiceReference {
    fn eq(&self, other: &Self) -> bool {
        // The constructor binds one original WPC to this ProcessRecord. An
        // escaping adapter may be recreated without changing either object.
        Arc::ptr_eq(&self.record.record, &other.record.record)
    }
}
impl Eq for ProcessServiceReference {}

impl std::ops::Deref for ProcessServiceReference {
    type Target = ProcessRecordReportReference;
    fn deref(&self) -> &Self::Target { &self.record }
}

impl ProcessServiceReference {
    pub(crate) fn window_handle_for_profile(&self) -> WindowProcessHandle {
        self.window.handle()
    }

    pub(crate) fn resident_binding(&self) -> ProcessServiceBinding {
        ProcessServiceBinding {
            record: Arc::downgrade(&self.record.record),
            identity_hash:self.record.record.object_identity_hash_code(),
            window: self.window.binding(),
        }
    }
    pub(crate) fn reported_process_state_for_service(&self) -> i32 {
        lock_unpoisoned(&self.record.record.process_state).reported_proc_state
    }

    pub(crate) fn add_service_background_start_privileges(&self,
        service: &Arc<super::services::ServiceRecordOomReference>, privileges: BackgroundStartPrivileges)
        -> Result<(), CallbackFailure> {
        let entity = service.binder_entity();
        // Original WPC mutation precedes the original ProcessRecord map mutation.
        self.window.add_or_update_background_start_privileges(entity, service.resident_allocation(),
            privileges.allows_background_activity_starts(), privileges.allows_background_fgs_starts(),
            privileges.originating_token().cloned())?;
        let retired = lock_unpoisoned(&self.record.record.fields).background_start_privileges
            .insert(BackgroundStartPrivilegeEntity::Service(service.resident_allocation()), privileges);
        drop(retired);
        Ok(())
    }
    pub(crate) fn remove_service_background_start_privileges(&self,
        service: &Arc<super::services::ServiceRecordOomReference>) {
        self.window.remove_background_start_privileges(&service.binder_entity());
        let retired = lock_unpoisoned(&self.record.record.fields).background_start_privileges
            .remove_entry(&BackgroundStartPrivilegeEntity::Service(service.resident_allocation()));
        drop(retired);
    }
    /// ServiceRecord.updateProcessStateOnRequest reads this retained app in the original
    /// thread -> killed -> current-state order, never another name/PID map entry.
    pub(crate) fn process_state_on_service_request(&self) -> i32 {
        if self.record.record.get().is_none() || self.record.record.is_killed() {
            PROCESS_STATE_NONEXISTENT
        } else { lock_unpoisoned(&self.record.record.process_state).cur_proc_state }
    }
    pub(crate) fn start_service(&self, service: &Arc<super::services::ServiceRecordOomReference>)
        -> Result<bool, CallbackFailure> {
        let added = self.record.start_service_member(service);
        if added {
            let permission = service.service_permission();
            self.window.on_service_started(permission.as_deref())?;
            self.record.update_hosting_component_type_for_bindings();
        }
        let last = service.last_top_almost_perceptible_bind_request();
        if last > 0 {
            let check = {
                let mut fields = lock_unpoisoned(&self.record.record.services);
                fields.last_top_started_almost_perceptible_bind_request_uptime_millis =
                    fields.last_top_started_almost_perceptible_bind_request_uptime_millis.max(last);
                !fields.has_top_started_almost_perceptible_services
            };
            if check {
                let value = service.is_almost_perceptible();
                lock_unpoisoned(&self.record.record.services)
                    .has_top_started_almost_perceptible_services = value;
            }
        }
        Ok(added)
    }
    pub(crate) fn base_package_for_oom(&self) -> String { self.record.record.creation().package_name.clone() }
    pub(crate) fn oom_frozen_for_optimizer(&self) -> bool {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer.frozen
    }
    pub(crate) fn set_optimizer_frozen(&self, frozen: bool, now: u64) {
        let mut fields = lock_unpoisoned(&self.record.record.fields);
        fields.cached_optimizer.frozen = frozen;
        fields.cached_optimizer.freeze_unfreeze_time = Some(now);
        if frozen {
            fields.cached_optimizer.has_collected_frozen_pss = false;
        }
    }
    pub(crate) fn optimizer_freeze_timeout(&self) -> u64 {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer.last_freeze_timeout
    }
    pub(crate) fn set_optimizer_freeze_timeout(&self, delay: u64) {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer.last_freeze_timeout = delay;
    }
    pub(crate) fn update_optimizer_freeze_delay(&self, now: u64, delay: u64) -> u64 {
        let mut fields = lock_unpoisoned(&self.record.record.fields);
        let record = &mut fields.cached_optimizer;
        record.earliest_freezable = record.earliest_freezable.max(now.saturating_add(delay));
        record.earliest_freezable.saturating_sub(now)
    }
    pub(crate) fn optimizer_last_compaction(&self) -> Option<(u64, [i64; 4])> {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer.last_compaction
    }
    pub(crate) fn set_optimizer_last_compaction(&self, now: u64, rss: [i64; 4]) {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer.last_compaction = Some((now, rss));
    }
    pub(crate) fn optimizer_has_pending_compact(&self) -> bool {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer.has_pending_compact
    }
    pub(crate) fn oom_pending_freeze(&self) -> bool {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer.pending_freeze
    }
    pub(crate) fn set_oom_pending_freeze(&self, value: bool) {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer.pending_freeze = value;
    }
    pub(crate) fn oom_freeze_sticky(&self) -> bool {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer.freeze_sticky
    }
    pub(crate) fn oom_freezer_override(&self) -> bool {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer.freezer_override
    }
    pub(crate) fn set_oom_freezer_override(&self, value: bool) {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer.freezer_override = value;
    }
    pub(crate) fn set_oom_has_pending_compact(&self, value: bool) {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer.has_pending_compact = value;
    }
    pub(crate) fn oom_message_object_token(&self) -> native_framework::native_handler_runtime::ObjectToken {
        // Original Message.obj is this exact ProcessRecord allocation, not PID/name/UID.
        self.record.record.message_object_token
    }
    pub(crate) fn service_identity_hash(&self) -> i32 {
        self.record.record.object_identity_hash_code()
    }
    pub(crate) fn package_names_for_oom(&self) -> Vec<String> { self.record.record.package_names() }
    pub(crate) fn user_id_for_oom(&self) -> i32 { self.record.record.creation().user_id as i32 }
    pub(crate) fn on_top_proc_changed_for_oom(&self) -> Result<(), CallbackFailure> {
        self.window.on_top_proc_changed()
    }
    pub(crate) fn cached_oom_compat_change(&self, index: usize,
        source: &Arc<dyn ProcessCompatSource>) -> Result<bool, CallbackFailure> {
        let cached = lock_unpoisoned(&self.record.record.process_state).cached_compat_changes[index];
        if let Some(cached) = cached { return Ok(cached); }
        let info = self.record.record.creation();
        let enabled = super::platform_compat_cache::is_change_enabled(index, &info, source)?;
        lock_unpoisoned(&self.record.record.process_state).cached_compat_changes[index] = Some(enabled);
        Ok(enabled)
    }
    pub(crate) fn is_top_app_for_oom(&self, top: &ProcessTopAppReference) -> bool {
        self.record.same_record(top.record())
    }
    pub(crate) fn report_reference(&self) -> ProcessRecordReportReference { self.record.clone() }
    pub(crate) fn is_isolated_for_oom(&self) -> bool { self.record.record.isolated }
    pub(crate) fn is_sdk_sandbox_for_oom(&self) -> bool { self.record.record.sdk_sandbox }
    pub(crate) fn pending_finish_attach_for_oom(&self) -> bool {
        self.record.record.pending_finish_attach.load(Ordering::Acquire)
    }
    pub(crate) fn has_active_instrumentation_for_oom(&self) -> bool {
        lock_unpoisoned(&self.record.record.active_instrumentation).is_some()
    }
    pub(crate) fn has_isolated_entry_point_for_oom(&self) -> bool {
        lock_unpoisoned(&self.record.record.isolated_entry_point).is_some()
    }
    pub(crate) fn last_activity_time_for_oom(&self) -> i64 {
        self.record.last_activity_time_for_oom()
    }
    pub(crate) fn application_info_flags_for_oom(&self) -> ProcessApplicationInfoFlags {
        self.record.record.application_info_flags()
    }
    pub(crate) fn uid_record_for_oom(&self) -> Result<Option<UidRecordHandle>, CallbackFailure> {
        self.record.record.uid_record()
    }
    pub(crate) fn same_record(&self, other: &Self) -> bool { self.record.same_record(&other.record) }
    pub(crate) fn has_activities_for_services(&self) -> bool { self.window.has_activities() }
    pub(crate) fn has_activities_or_recent_tasks(&self) -> bool {
        self.window.has_activities_or_recent_tasks()
    }
    pub(crate) fn is_persistent(&self) -> bool { self.window.is_persistent() }
    pub(crate) fn has_above_client_for_oom(&self) -> bool {
        lock_unpoisoned(&self.record.record.services).has_above_client
    }
    pub(crate) fn set_has_above_client(&self, value: bool) {
        lock_unpoisoned(&self.record.record.services).has_above_client = value;
    }
    pub(crate) fn modify_raw_oom_adj(&self, adj: i32) -> i32 {
        if !self.has_above_client_for_oom() || adj < FOREGROUND_APP_ADJ { return adj; }
        if adj < VISIBLE_APP_ADJ { VISIBLE_APP_ADJ }
        else if adj < PERCEPTIBLE_APP_ADJ { PERCEPTIBLE_APP_ADJ }
        else if adj < PERCEPTIBLE_LOW_APP_ADJ { PERCEPTIBLE_LOW_APP_ADJ }
        else if adj < CACHED_APP_MIN_ADJ { CACHED_APP_MIN_ADJ }
        else if adj < CACHED_APP_MAX_ADJ { adj + 1 }
        else { adj }
    }
    pub(crate) fn oom_service_fields(&self) -> ProcessOomServiceFields {
        let fields = lock_unpoisoned(&self.record.record.services);
        ProcessOomServiceFields {
            treat_like_activity: fields.treated_like_activity,
            has_above_client: fields.has_above_client,
            connection_group: fields.connection_group,
            connection_importance: fields.connection_importance,
        }
    }
    pub(crate) fn oom_has_foreground_services(&self) -> bool {
        lock_unpoisoned(&self.record.record.services).has_foreground_services
    }
    pub(crate) fn set_oom_foreground_services(&self, foreground: bool, types: u32,
        has_type_none: bool) {
        {
            let mut services = lock_unpoisoned(&self.record.record.services);
            services.has_foreground_services = foreground;
            services.foreground_service_types = types;
            services.has_type_none_foreground_service = has_type_none;
        }
        self.window.set_has_foreground_services(foreground);
        let mut profile = lock_unpoisoned(&self.record.record.fields);
        if foreground {
            profile.current_hosting_component_types |= 0x0100;
            profile.historical_hosting_component_types |= 0x0100;
        } else { profile.current_hosting_component_types &= !0x0100; }
    }
    pub(crate) fn are_foreground_service_types_same(&self, types: u32, has_none: bool) -> bool {
        let fields = lock_unpoisoned(&self.record.record.services);
        let effective = if fields.has_foreground_services { fields.foreground_service_types } else { 0 };
        effective & types == types && fields.has_type_none_foreground_service == has_none
    }
    pub(crate) fn set_reported_foreground_service_types(&self, types: u32) {
        lock_unpoisoned(&self.record.record.services).reported_foreground_service_types = types;
    }
    pub(crate) fn set_has_reported_foreground_services(&self, foreground: bool) {
        lock_unpoisoned(&self.record.record.services).has_reported_foreground_services = foreground;
    }
    pub(crate) fn oom_has_non_short_foreground_services(&self) -> bool {
        let services = lock_unpoisoned(&self.record.record.services);
        services.has_foreground_services && (services.has_type_none_foreground_service
            || services.foreground_service_types != super::services::FOREGROUND_SERVICE_TYPE_SHORT_SERVICE)
    }
    pub(crate) fn oom_has_top_started_almost_perceptible_services(&self,
        timeout_millis: i64) -> bool {
        let (active, last) = {
            let services = lock_unpoisoned(&self.record.record.services);
            (services.has_top_started_almost_perceptible_services,
                services.last_top_started_almost_perceptible_bind_request_uptime_millis)
        };
        active || (last > 0 && (uptime_millis() as i64).wrapping_sub(last) < timeout_millis)
    }
    pub(crate) fn oom_forcing_to_important(&self) -> Option<Arc<ProcessImportanceToken>> {
        lock_unpoisoned(&self.record.record.process_state).forcing_to_important.clone()
    }
    pub(crate) fn oom_is_service_b(&self) -> bool {
        lock_unpoisoned(&self.record.record.process_state).service_b
    }
    pub(crate) fn set_oom_service_b(&self, value: bool) {
        lock_unpoisoned(&self.record.record.process_state).service_b = value;
    }
    pub(crate) fn set_oom_service_high_ram(&self, value: bool) {
        lock_unpoisoned(&self.record.record.process_state).service_high_ram = value;
    }
    pub(crate) fn oom_state(&self) -> ProcessStateSnapshot {
        lock_unpoisoned(&self.record.record.process_state).snapshot(&self.record.record)
    }
    pub(crate) fn set_background_restricted(&self, restricted: bool) {
        lock_unpoisoned(&self.record.record.process_state).background_restricted = restricted;
    }
    pub(crate) fn oom_computation_sequences(&self) -> (i64, i64) {
        let state = lock_unpoisoned(&self.record.record.process_state);
        (state.adj_seq, state.completed_adj_seq)
    }
    pub(crate) fn set_oom_adj_sequence(&self, value: i64) {
        lock_unpoisoned(&self.record.record.process_state).adj_seq = value;
    }
    pub(crate) fn set_completed_oom_adj_sequence(&self, value: i64) {
        lock_unpoisoned(&self.record.record.process_state).completed_adj_seq = value;
    }
    pub(crate) fn oom_contains_cycle(&self) -> bool {
        lock_unpoisoned(&self.record.record.process_state).contains_cycle
    }
    pub(crate) fn set_oom_contains_cycle(&self, value: bool) {
        lock_unpoisoned(&self.record.record.process_state).contains_cycle = value;
    }
    pub(crate) fn reset_oom_target_info(&self) {
        let mut state = lock_unpoisoned(&self.record.record.process_state);
        state.contains_cycle = false;
        state.proc_state_changed = false;
        state.oom_cached_info = ProcessOomCachedInfo::default();
        state.cur_bound_by_non_bg_restricted_app = false;
    }
    pub(crate) fn reset_oom_reachable_info(&self) {
        let mut state = lock_unpoisoned(&self.record.record.process_state);
        state.contains_cycle = false;
        state.cur_raw_proc_state = PROCESS_STATE_CACHED_EMPTY;
        state.cur_raw_adj = UNKNOWN_ADJ;
        state.set_capability = 0;
        state.oom_cached_info = ProcessOomCachedInfo::default();
        state.cur_bound_by_non_bg_restricted_app = false;
    }
    pub(crate) fn clear_oom_proc_state_changed(&self) {
        lock_unpoisoned(&self.record.record.process_state).proc_state_changed = false;
    }
    pub(crate) fn oom_last_state_time(&self) -> u64 {
        lock_unpoisoned(&self.record.record.process_state).last_state_time
    }
    pub(crate) fn set_oom_last_state_time(&self, now: u64) {
        lock_unpoisoned(&self.record.record.process_state).last_state_time = now;
    }
    pub(crate) fn oom_last_top_time(&self) -> u64 {
        lock_unpoisoned(&self.record.record.process_state).last_top_time
    }
    pub(crate) fn set_oom_last_top_time(&self, now: u64) {
        lock_unpoisoned(&self.record.record.process_state).last_top_time = now;
    }
    #[allow(dead_code)] // Original cached-app ranking input; no synthetic consumer.
    pub(crate) fn oom_ranker_use_count(&self) -> i32 {
        lock_unpoisoned(&self.record.record.process_state).cache_oom_ranker_use_count
    }
    pub(crate) fn oom_pss_profile(&self) -> ProcessPssProfile {
        ProcessPssProfile(Arc::clone(&self.record.record))
    }
    pub(crate) fn set_oom_applied_process_state(&self, value: i32) {
        let previous = self.record.record.set_proc_state.load(Ordering::Acquire);
        if previous >= PROCESS_STATE_CACHED_ACTIVITY && value < PROCESS_STATE_CACHED_ACTIVITY {
            let mut fields = lock_unpoisoned(&self.record.record.process_state);
            fields.cache_oom_ranker_use_count = fields.cache_oom_ranker_use_count.wrapping_add(1);
        }
        self.record.record.set_proc_state.store(value, Ordering::Release);
    }
    pub(crate) fn set_last_oom_adj_change_reason(&self, reason: i32) {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer
            .last_oom_adj_change_reason = reason;
    }
    pub(crate) fn set_oom_current_adj(&self, value: i32) {
        lock_unpoisoned(&self.record.record.process_state).cur_adj = value;
        self.window.set_current_adj(value);
    }
    pub(crate) fn set_oom_current_process_state(&self, value: i32) {
        lock_unpoisoned(&self.record.record.process_state).cur_proc_state = value;
        self.window.set_current_proc_state(value);
    }
    pub(crate) fn oom_current_process_state(&self) -> i32 {
        lock_unpoisoned(&self.record.record.process_state).cur_proc_state
    }
    pub(crate) fn service_applied_process_state(&self) -> i32 {
        self.record.record.set_proc_state.load(Ordering::Acquire)
    }
    pub(crate) fn set_oom_current_scheduling_group(&self, value: i32) {
        lock_unpoisoned(&self.record.record.process_state).current_scheduling_group = value;
        self.window.set_current_scheduling_group(value);
    }
    pub(crate) fn set_oom_raw_adjustment(&self, value: i32) {
        lock_unpoisoned(&self.record.record.process_state).cur_raw_adj = value;
        self.window.set_perceptible(value <= PERCEPTIBLE_APP_ADJ);
    }
    pub(crate) fn set_oom_raw_process_state(&self, value: i32) {
        lock_unpoisoned(&self.record.record.process_state).cur_raw_proc_state = value;
    }
    pub(crate) fn set_oom_capability(&self, value: i32) {
        lock_unpoisoned(&self.record.record.process_state).cur_capability = value;
    }
    pub(crate) fn set_oom_applied_capability(&self, value: i32) {
        lock_unpoisoned(&self.record.record.process_state).set_capability = value;
    }
    /// Original ProcessStateRecord.forceProcessStateUpTo on this exact app/WPC.
    /// Reported state and its WPC notification precede current/raw state writes;
    /// a callback error preserves that original partial update.
    pub(crate) fn force_oom_process_state_up_to(&self, value: i32) -> Result<(), CallbackFailure> {
        if self.reported_process_state_for_service() > value {
            let _process = self.record.record.process_lock.lock();
            self.set_oom_reported_process_state(value)?;
            self.set_oom_current_process_state(value);
            self.set_oom_raw_process_state(value);
        }
        Ok(())
    }

    pub(crate) fn set_oom_reported_process_state(&self, value: i32) -> Result<(), CallbackFailure> {
        lock_unpoisoned(&self.record.record.process_state).reported_proc_state = value;
        self.window.set_reported_proc_state(value)
    }
    pub(crate) fn oom_render_thread_tid(&self) -> i32 {
        lock_unpoisoned(&self.record.record.fields).render_thread_tid
    }
    pub(crate) fn set_oom_when_unimportant(&self, now: u64) {
        lock_unpoisoned(&self.record.record.process_state).when_unimportant = now;
    }
    pub(crate) fn clear_oom_last_cpu_time(&self) {
        lock_unpoisoned(&self.record.record.fields).last_cpu_time = 0;
    }
    pub(crate) fn set_oom_not_cached_since_idle(&self, value: bool) {
        lock_unpoisoned(&self.record.record.process_state).not_cached_since_idle = value;
    }
    pub(crate) fn set_oom_proc_state_changed(&self, value: bool) {
        lock_unpoisoned(&self.record.record.process_state).proc_state_changed = value;
    }
    pub(crate) fn oom_reported_interaction(&self) -> bool {
        lock_unpoisoned(&self.record.record.process_state).reported_interaction
    }
    pub(crate) fn set_oom_reported_interaction(&self, value: bool) {
        lock_unpoisoned(&self.record.record.process_state).reported_interaction = value;
    }
    pub(crate) fn oom_interaction_event_time(&self) -> i64 {
        lock_unpoisoned(&self.record.record.process_state).interaction_event_time
    }
    pub(crate) fn set_oom_interaction_event_time(&self, value: i64) {
        lock_unpoisoned(&self.record.record.process_state).interaction_event_time = value;
    }
    pub(crate) fn oom_fg_interaction_time(&self) -> i64 {
        lock_unpoisoned(&self.record.record.process_state).fg_interaction_time
    }
    pub(crate) fn set_oom_fg_interaction_time(&self, value: i64) {
        lock_unpoisoned(&self.record.record.process_state).fg_interaction_time = value;
    }
    pub(crate) fn set_oom_applied_bound_by_non_bg_restricted_app(&self, value: bool) {
        lock_unpoisoned(&self.record.record.process_state).set_bound_by_non_bg_restricted_app = value;
    }
    pub(crate) fn oom_applied_cached(&self) -> bool {
        lock_unpoisoned(&self.record.record.process_state).set_cached
    }
    pub(crate) fn set_oom_applied_cached(&self, value: bool) {
        lock_unpoisoned(&self.record.record.process_state).set_cached = value;
    }
    pub(crate) fn oom_applied_no_kill_on_bg_restricted_and_idle(&self) -> bool {
        lock_unpoisoned(&self.record.record.process_state).set_no_kill_on_bg_restricted_and_idle
    }
    pub(crate) fn set_oom_applied_no_kill_on_bg_restricted_and_idle(&self, value: bool) {
        lock_unpoisoned(&self.record.record.process_state).set_no_kill_on_bg_restricted_and_idle = value;
    }
    pub(crate) fn set_oom_last_can_kill_on_bg_restricted_and_idle_time(&self, value: u64) {
        lock_unpoisoned(&self.record.record.process_state).last_can_kill_on_bg_restricted_and_idle_time = value;
    }
    pub(crate) fn set_oom_foreground_activities(&self, value: bool) {
        lock_unpoisoned(&self.record.record.process_state).foreground_activities = value;
    }
    pub(crate) fn oom_has_shown_ui(&self) -> bool {
        lock_unpoisoned(&self.record.record.process_state).has_shown_ui
    }
    pub(crate) fn oom_foreground_activities(&self) -> bool {
        lock_unpoisoned(&self.record.record.process_state).foreground_activities
    }
    pub(crate) fn oom_reported_foreground_activities(&self) -> bool {
        lock_unpoisoned(&self.record.record.process_state).reported_foreground_activities
    }
    pub(crate) fn set_oom_reported_foreground_activities(&self, value: bool) {
        lock_unpoisoned(&self.record.record.process_state).reported_foreground_activities = value;
    }
    pub(crate) fn oom_set_raw_adjustment(&self) -> i32 {
        lock_unpoisoned(&self.record.record.process_state).set_raw_adj
    }
    pub(crate) fn set_oom_set_raw_adjustment(&self, value: i32) {
        lock_unpoisoned(&self.record.record.process_state).set_raw_adj = value;
    }
    pub(crate) fn set_oom_applied_adjustment(&self, value: i32) {
        lock_unpoisoned(&self.record.record.process_state).set_adj = value;
    }
    pub(crate) fn oom_verified_adjustment(&self) -> i32 {
        lock_unpoisoned(&self.record.record.process_state).verified_adj
    }
    pub(crate) fn set_oom_verified_adjustment(&self, value: i32) {
        lock_unpoisoned(&self.record.record.process_state).verified_adj = value;
    }
    pub(crate) fn set_oom_applied_scheduling_group(&self, value: i32) {
        lock_unpoisoned(&self.record.record.process_state).set_sched_group = value;
    }
    pub(crate) fn oom_saved_priority(&self) -> i32 {
        lock_unpoisoned(&self.record.record.process_state).saved_priority
    }
    pub(crate) fn set_oom_saved_priority(&self, value: i32) {
        lock_unpoisoned(&self.record.record.process_state).saved_priority = value;
    }
    pub(crate) fn oom_has_top_ui(&self) -> bool {
        lock_unpoisoned(&self.record.record.process_state).has_top_ui
    }
    pub(crate) fn oom_running_remote_animation(&self) -> bool {
        lock_unpoisoned(&self.record.record.process_state).running_remote_animation
    }
    pub(crate) fn set_oom_system_no_ui(&self, value: bool) {
        lock_unpoisoned(&self.record.record.process_state).system_no_ui = Some(value);
    }
    pub(crate) fn set_oom_no_kill_on_bg_restricted_and_idle(&self, value: bool) {
        lock_unpoisoned(&self.record.record.process_state).no_kill_on_bg_restricted_and_idle = value;
    }
    pub(crate) fn oom_no_kill_on_bg_restricted_and_idle(&self) -> bool {
        lock_unpoisoned(&self.record.record.process_state).no_kill_on_bg_restricted_and_idle
    }
    pub(crate) fn oom_last_can_kill_on_bg_restricted_and_idle_time(&self) -> u64 {
        lock_unpoisoned(&self.record.record.process_state)
            .last_can_kill_on_bg_restricted_and_idle_time
    }
    pub(crate) fn update_oom_last_invisible_time(&self, visible: bool) {
        if visible {
            lock_unpoisoned(&self.record.record.process_state).last_invisible_time = i64::MAX;
        } else {
            let previous = lock_unpoisoned(&self.record.record.process_state).last_invisible_time;
            if previous == i64::MAX {
                // Original getter is evaluated only after the separate field test.
                let now = native_framework::native_handler_runtime::elapsed_realtime_millis() as i64;
                lock_unpoisoned(&self.record.record.process_state).last_invisible_time = now;
            }
        }
    }
    pub(crate) fn oom_freeze_exempt(&self) -> bool {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer.freeze_exempt
    }
    #[allow(dead_code)] // Original optimizer exemption producer remains unpaired.
    pub(crate) fn set_oom_freeze_exempt(&self, value: bool) {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer.freeze_exempt = value;
    }
    pub(crate) fn set_oom_should_not_freeze(&self, value: bool) {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer.should_not_freeze = value;
    }
    pub(crate) fn oom_should_not_freeze(&self) -> bool {
        lock_unpoisoned(&self.record.record.fields).cached_optimizer.should_not_freeze
    }
    pub(crate) fn set_oom_cached_and_empty(&self, cached: bool, empty: bool) {
        let mut state = lock_unpoisoned(&self.record.record.process_state);
        state.cached = cached;
        state.empty = empty;
    }
    pub(crate) fn set_oom_cached(&self, cached: bool) {
        lock_unpoisoned(&self.record.record.process_state).cached = cached;
    }
    pub(crate) fn reset_oom_cached_info(&self) {
        lock_unpoisoned(&self.record.record.process_state).oom_cached_info =
            ProcessOomCachedInfo::default();
    }
    pub(crate) fn cached_receiving_broadcast(&self, shared: &SharedActivityManagerState)
        -> (bool, i32) {
        let cached = {
            let state = lock_unpoisoned(&self.record.record.process_state);
            state.oom_cached_info.receiving_broadcast
                .map(|receiving| (receiving, state.oom_cached_info.broadcast_sched_group))
        };
        if let Some(cached) = cached { return cached; }
        let facts = shared.lock().broadcasts.oom_facts_for_process(self.key());
        {
            let mut state = lock_unpoisoned(&self.record.record.process_state);
            state.oom_cached_info.receiving_broadcast = Some(facts.receiving);
            if facts.receiving { state.oom_cached_info.broadcast_sched_group = facts.scheduling_group; }
        }
        let mut profile = lock_unpoisoned(&self.record.record.fields);
        if facts.receiving {
            profile.current_hosting_component_types |= 0x0020;
            profile.historical_hosting_component_types |= 0x0020;
        } else { profile.current_hosting_component_types &= !0x0020; }
        (facts.receiving, facts.scheduling_group)
    }
    pub(crate) fn clear_oom_bound_by_non_bg_restricted_app(&self) {
        lock_unpoisoned(&self.record.record.process_state).cur_bound_by_non_bg_restricted_app = false;
    }
    pub(crate) fn set_provider_hosting(&self, hosting: bool) {
        let mut profile = lock_unpoisoned(&self.record.record.fields);
        if hosting {
            profile.current_hosting_component_types |= 0x0040;
            profile.historical_hosting_component_types |= 0x0040;
        } else { profile.current_hosting_component_types &= !0x0040; }
    }
    pub(crate) fn set_oom_bound_by_non_bg_restricted_app(&self, value: bool) {
        lock_unpoisoned(&self.record.record.process_state).cur_bound_by_non_bg_restricted_app = value;
    }
    pub(crate) fn set_oom_has_started_services(&self, value: bool) {
        lock_unpoisoned(&self.record.record.process_state).has_started_services = value;
    }
    pub(crate) fn oom_has_client_activities(&self) -> bool {
        lock_unpoisoned(&self.record.record.services).has_client_activities
    }
    pub(crate) fn cached_has_activities(&self) -> bool {
        let cached = lock_unpoisoned(&self.record.record.process_state)
            .oom_cached_info.has_activities;
        if let Some(cached) = cached { return cached; }
        let value = self.window.has_activities();
        lock_unpoisoned(&self.record.record.process_state)
            .oom_cached_info.has_activities = Some(value);
        let mut profile = lock_unpoisoned(&self.record.record.fields);
        if value {
            profile.current_hosting_component_types |= 0x0010;
            profile.historical_hosting_component_types |= 0x0010;
        } else { profile.current_hosting_component_types &= !0x0010; }
        value
    }
    pub(crate) fn cached_has_visible_activities(&self) -> bool {
        let cached = lock_unpoisoned(&self.record.record.process_state)
            .oom_cached_info.visible_activities;
        if let Some(cached) = cached { return cached; }
        let value = self.window.has_visible_activities();
        lock_unpoisoned(&self.record.record.process_state)
            .oom_cached_info.visible_activities = Some(value);
        value
    }
    pub(crate) fn cached_has_recent_tasks(&self) -> bool {
        let cached = lock_unpoisoned(&self.record.record.process_state)
            .oom_cached_info.recent_tasks;
        if let Some(cached) = cached { return cached; }
        let value = self.window.has_recent_tasks();
        lock_unpoisoned(&self.record.record.process_state)
            .oom_cached_info.recent_tasks = Some(value);
        value
    }
    pub(crate) fn cached_is_heavy_weight(&self) -> bool {
        let cached = lock_unpoisoned(&self.record.record.process_state)
            .oom_cached_info.heavy_weight;
        if let Some(cached) = cached { return cached; }
        let value = self.window.is_heavy_weight_process();
        lock_unpoisoned(&self.record.record.process_state)
            .oom_cached_info.heavy_weight = Some(value);
        value
    }
    pub(crate) fn cached_is_home_process(&self, profiler: &super::app_profiler::AppProfiler) -> bool {
        let cached = lock_unpoisoned(&self.record.record.process_state)
            .oom_cached_info.home_process;
        if let Some(cached) = cached { return cached; }
        let value = self.window.is_home_process();
        lock_unpoisoned(&self.record.record.process_state)
            .oom_cached_info.home_process = Some(value);
        if value { profiler.note_home_process(); }
        value
    }
    pub(crate) fn cached_is_previous_process(&self, profiler: &super::app_profiler::AppProfiler)
        -> Result<bool, CallbackFailure> {
        let cached = lock_unpoisoned(&self.record.record.process_state)
            .oom_cached_info.previous_process;
        if let Some(cached) = cached { return Ok(cached); }
        let value = self.window.is_previous_process()?;
        lock_unpoisoned(&self.record.record.process_state)
            .oom_cached_info.previous_process = Some(value);
        if value { profiler.note_previous_process(); }
        Ok(value)
    }
    pub(crate) fn cached_activity_adjustment(&self) -> Option<ProcessActivityOomAdjustment> {
        lock_unpoisoned(&self.record.record.process_state).oom_cached_info.activity_adjustment
    }
    pub(crate) fn compute_oom_adj_from_activities(&self,
        callback: &mut dyn ProcessComputeOomAdjCallback) -> i32 {
        self.window.compute_oom_adj_from_activities(callback)
    }
    pub(crate) fn cache_activity_adjustment(&self, value: ProcessActivityOomAdjustment) {
        let mut state = lock_unpoisoned(&self.record.record.process_state);
        state.oom_cached_info.activity_adjustment = Some(value);
        state.oom_cached_info.visible_activities = Some(value.visible_activities);
    }
    pub(crate) fn set_activity_oom_adj_type(&self, value: &str) {
        let replacement = value.to_owned();
        let previous = {
            let mut state = lock_unpoisoned(&self.record.record.process_state);
            std::mem::replace(&mut state.adj_type, replacement)
        };
        drop(previous);
    }
    pub(crate) fn clear_oom_adjustment_reason(&self) {
        let previous = {
            let mut state = lock_unpoisoned(&self.record.record.process_state);
            state.adj_type_code = 0;
            (state.adj_source.take(), state.adj_target.take())
        };
        drop(previous);
    }
    fn set_oom_adjustment_source(&self, source: ProcessOomAdjustmentSource,
        proc_state: i32, target: String, reason: i32) {
        let previous = {
            let mut state = lock_unpoisoned(&self.record.record.process_state);
            state.adj_type_code = reason;
            state.adj_source_proc_state = proc_state;
            (state.adj_source.replace(source), state.adj_target.replace(target))
        };
        drop(previous);
    }
    fn diagnostic_reference(&self) -> ProcessRecordDiagnosticReference {
        ProcessRecordDiagnosticReference { key: self.key().clone(),
            application_uid: self.application_uid(), fields: Arc::clone(&self.record.record.fields) }
    }
    #[cfg(target_os = "android")]
    pub(crate) fn set_oom_provider_adjustment_source(&self, client: &ProcessServiceReference,
        proc_state: i32, provider: &super::content_provider::ProviderOomReference) {
        self.set_oom_adjustment_source(ProcessOomAdjustmentSource::Process(client.diagnostic_reference()),
            proc_state, provider.component().to_owned(), 1);
    }
    #[cfg(target_os = "android")]
    pub(crate) fn set_oom_provider_adjustment_target(&self, provider: &super::content_provider::ProviderOomReference) {
        let old = lock_unpoisoned(&self.record.record.process_state).adj_target
            .replace(provider.component().to_owned());
        drop(old);
    }
    pub(crate) fn set_oom_service_adjustment_source(&self, client: &ProcessServiceReference,
        proc_state: i32, service: &super::services::ServiceRecordOomReference) {
        self.set_oom_adjustment_source(ProcessOomAdjustmentSource::Process(client.diagnostic_reference()),
            proc_state, service.instance_name().flatten_to_short_string(), 2);
    }
    pub(crate) fn set_oom_service_activity_adjustment_source(&self,
        activity: Arc<dyn native_framework::native_activity_manager_internal_client::ActivityServiceConnectionsHolder>,
        proc_state: i32, service: &super::services::ServiceRecordOomReference) {
        self.set_oom_adjustment_source(ProcessOomAdjustmentSource::Activity(activity),
            proc_state, service.instance_name().flatten_to_short_string(), 2);
    }
    pub(crate) fn set_oom_importance_adjustment_source(&self, token: Arc<ProcessImportanceToken>) {
        let old = lock_unpoisoned(&self.record.record.process_state).adj_source
            .replace(ProcessOomAdjustmentSource::Importance(token));
        drop(old);
    }
    pub(crate) fn mark_activity_oom_non_cached(&self) {
        let mut state = lock_unpoisoned(&self.record.record.process_state);
        state.cached = false;
        state.empty = false;
    }
    pub(crate) fn application_thread_for_service(&self) -> Option<SpIBinder> {
        self.record.record.get()
    }
    pub(crate) fn is_killed_for_provider(&self) -> bool { self.record.record.is_killed() }
    pub(crate) fn matches_provider_identity(&self, process: &ProcessSnapshot) -> bool {
        self.key() == &process.key && self.record.record.pid() == process.pid
            && self.record.record.start_seq() == process.start_seq
    }
    pub(crate) fn key(&self) -> &ProcessKey { &self.record.record.key }
    pub(crate) fn set_treated_like_activity(&self, value: bool) {
        lock_unpoisoned(&self.record.record.services).treated_like_activity = value;
    }
    pub(crate) fn set_connection_group(&self, service: super::services::ServiceId,
        group: i32, importance: i32) {
        let mut fields = lock_unpoisoned(&self.record.record.services);
        if group > 0 {
            fields.connection_service = Some(service);
            fields.connection_group = group;
            fields.connection_importance = importance;
        } else {
            fields.connection_service = None;
            fields.connection_group = 0;
            fields.connection_importance = 0;
        }
    }
    pub(crate) fn set_has_client_activities(&self, value: bool) {
        lock_unpoisoned(&self.record.record.services).has_client_activities = value;
        self.window.set_has_client_activities(value);
    }
}

/// Canonical mutable fields selected under the retained record's original process lock.
/// SDK-sandbox Package metadata is still supplied only when that original path is implemented.
pub struct ProcessRecordReportFields {
    /// Original immutable processName/uid, not the identity of a new process with the same PID.
    pub key: ProcessKey,
    /// Current ProcessRecord.mPid, including its normal lifecycle reset to zero.
    pub pid: i32,
    /// This ProcessRecord's ApplicationInfo, not a fresh Package lookup.
    pub application_info_flags: ProcessApplicationInfoFlags,
    /// Original pkgList insertion order, including packages added after findAppProcess.
    pub package_names: Vec<String>,
    /// Current original mOptRecord.mFrozen, not a report-side default or kernel freeze inference.
    pub frozen: bool,
    /// Original ProcessRecord.mStartUptime, assigned at the real launch setup.
    pub start_uptime_millis: u64,
    /// Same original ApplicationInfo codePath, not a fresh Package snapshot.
    pub application_code_path: Option<String>,
    /// Original label/resources fields of this SAME ApplicationInfo.
    pub application_label_fields: native_framework::native_application_info_client::ApplicationLabelFields,
}

/// One original forward-LRU AppProfiler modern-trim visit. It retains the ProcessRecord's
/// canonical Profile/WPC pair across the synchronous application-thread call.
pub(crate) struct ModernTrimRecord {
    pub(crate) proc_state: i32,
    record: ProcessServiceReference,
}
impl ModernTrimRecord {
    pub(crate) fn application_thread(&self) -> Option<SpIBinder> { self.record.record.record.get() }
    pub(crate) fn pending_ui_clean(&self) -> bool { self.record.record.record.pending_ui_clean() }
    pub(crate) fn system_no_ui(&self) -> Option<bool> {
        lock_unpoisoned(&self.record.record.record.process_state).system_no_ui
    }
    pub(crate) fn clear_pending_ui_clean(&self) -> Result<(), CallbackFailure> {
        self.record.record.record.set_pending_ui_clean(false)
    }
}

impl ProcessRecordReportReference {
    pub(crate) fn pid_for_oom(&self) -> i32 { self.record.pid() }
    pub(crate) fn pss_profile_for_association(&self) -> ProcessPssProfile {
        ProcessPssProfile(Arc::clone(&self.record))
    }
    pub(crate) fn add_package_for_process_stats(&self, package: &str, version: i64,
        lease: &super::app_profiler::ProcessStatsDirectLease) -> Result<(), CallbackFailure> {
        let _packages = self.record.package_monitor.lock();
        let active = {
            let fields = lock_unpoisoned(&self.record.fields);
            if fields.package_versions.contains_key(package) { return Ok(()); }
            fields.pss.process_stats_active
        };
        if active {
            // Update the same holder before publishing it; no fields storage borrow
            // spans ProcessStats, and no profiler monitor is added to this call.
            lease.activate_package(package, self.application_uid(), version, self.process_name())?;
        }
        let mut fields = lock_unpoisoned(&self.record.fields);
        fields.package_versions.insert(package.to_owned(), Some(version));
        fields.package_names.push(package.to_owned());
        Ok(())
    }
    pub(crate) fn current_oom_adjustment(&self) -> i32 {
        lock_unpoisoned(&self.record.process_state).cur_adj
    }
    pub(crate) fn last_activity_time_for_oom(&self) -> i64 {
        self.record.last_activity_uptime_millis.load(Ordering::Relaxed) as i64
    }
    pub(crate) fn cache_oom_ranker_use_count(&self) -> i32 {
        lock_unpoisoned(&self.record.process_state).cache_oom_ranker_use_count
    }
    pub(crate) fn cache_oom_ranker_rss(&self) -> (i64, i64) {
        let state = lock_unpoisoned(&self.record.process_state);
        (state.cache_oom_ranker_rss, state.cache_oom_ranker_rss_time_millis)
    }
    pub(crate) fn set_cache_oom_ranker_rss(&self, rss: i64, now: i64) {
        let mut state = lock_unpoisoned(&self.record.process_state);
        state.cache_oom_ranker_rss = rss;
        state.cache_oom_ranker_rss_time_millis = now;
    }
    pub(crate) fn last_profile_rss_for_oom(&self) -> i64 {
        lock_unpoisoned(&self.record.fields).pss.last_rss
    }
    pub(crate) fn set_last_profile_rss_for_oom(&self, rss: i64) {
        lock_unpoisoned(&self.record.fields).pss.last_rss = rss;
    }
    pub(crate) fn is_killed_by_am(&self) -> bool {
        self.record.killed_by_am.load(Ordering::Acquire)
    }
    pub(crate) fn application_thread_for_oom(&self) -> Option<SpIBinder> {
        self.record.get()
    }
    /// Original ProcessRecord.processName, not ApplicationInfo.packageName.
    pub fn process_name(&self) -> &str { &self.record.key.process_name }
    /// Original ProcessRecord.info.uid; an isolated process's runtime UID may differ.
    pub fn application_uid(&self) -> u32 { self.record.application_uid }
    pub(crate) fn is_sdk_sandbox(&self) -> bool { self.record.sdk_sandbox }
    pub(crate) fn max_adj_for_oom(&self) -> i32 {
        lock_unpoisoned(&self.record.process_state).max_adj
    }
    pub(crate) fn reachable_for_oom(&self) -> bool {
        lock_unpoisoned(&self.record.process_state).reachable
    }
    pub(crate) fn set_reachable_for_oom(&self, value: bool) {
        lock_unpoisoned(&self.record.process_state).reachable = value;
    }
    /// Retains this original ProcessRecord together with its same WPC for an escaping
    /// component consumer. A lost Native binding preserves its typed invariant failure.
    pub fn retained_service_reference(&self) -> Result<ProcessServiceReference, CallbackFailure> {
        let binding = lock_unpoisoned(&self.record.window_process).clone();
        let window = binding.and_then(|binding| binding.retain()).ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "escaped ProcessRecord listener lost its same WPC root")))?;
        Ok(ProcessServiceReference { record: self.clone(), window })
    }
    /// The same canonical ProcessRecord identity, including after name/PID map replacement.
    pub fn same_record(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.record, &other.record)
    }

    #[cfg(target_os = "android")]
    pub(crate) fn add_provider_connection(&self, connection: &Arc<ProviderConnectionReference>) {
        lock_unpoisoned(&self.record.provider_connections).push(Arc::downgrade(connection));
    }

    #[cfg(target_os = "android")]
    pub(crate) fn install_published_provider(&self, name: &str, provider: &Arc<ProviderOomReference>,
        owner: ProcessServiceBinding) -> Option<Arc<ProviderOomReference>> {
        let mut providers = lock_unpoisoned(&self.record.published_providers);
        if let Some((_, existing)) = providers.iter_mut().find(|(key, _)| key == name) {
            let retired = std::mem::replace(existing, Arc::clone(provider));
            drop(providers);
            provider.set_ppr_owner(owner);
            return Some(retired);
        }
        // ArrayMap iterates by Java String hash, inserting at the end of the
        // equal-hash run. Preserve that valueAt order, including hash collisions.
        fn hash(name: &str) -> i32 {
            name.encode_utf16().fold(0i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(unit as i32))
        }
        let hash_code = hash(name);
        let index = providers.iter().position(|(key, _)| hash(key) > hash_code).unwrap_or(providers.len());
        providers.insert(index, (name.to_owned(), Arc::clone(provider)));
        drop(providers);
        provider.set_ppr_owner(owner);
        None
    }

    /// Original ProcessProviderRecord.mPubProviders.get(className), retaining
    /// that exact ProviderRecord member rather than resolving another component.
    #[cfg(target_os = "android")]
    pub(crate) fn published_provider_for_class(&self, name: &str)
        -> Option<Arc<ProviderOomReference>> {
        lock_unpoisoned(&self.record.published_providers).iter()
            .find(|(class, _)| class == name).map(|(_, provider)| Arc::clone(provider))
    }

    #[cfg(target_os = "android")]
    pub(crate) fn clear_published_providers(&self) -> Vec<(String, Arc<ProviderOomReference>)> {
        std::mem::take(&mut *lock_unpoisoned(&self.record.published_providers))
    }

    #[cfg(target_os = "android")]
    pub(crate) fn published_provider_count_for_oom(&self) -> usize {
        lock_unpoisoned(&self.record.published_providers).len()
    }

    #[cfg(target_os = "android")]
    pub(crate) fn published_provider_for_oom_at(&self, index: usize)
        -> Result<Arc<ProviderOomReference>, CallbackFailure> {
        lock_unpoisoned(&self.record.published_providers).get(index).map(|(_, provider)| Arc::clone(provider))
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "ProcessProviderRecord published index changed outside its AMS lock")))
    }

    pub(crate) fn oom_last_provider_time(&self) -> u64 {
        self.record.last_provider_time_uptime_millis.load(Ordering::Relaxed)
    }
    pub(crate) fn set_last_provider_time(&self, now: u64) {
        self.record.last_provider_time_uptime_millis.store(now, Ordering::Relaxed);
    }

    #[cfg(target_os = "android")]
    pub(crate) fn remove_provider_connection(&self, connection: &Arc<ProviderConnectionReference>) {
        lock_unpoisoned(&self.record.provider_connections)
            .retain(|candidate| candidate.as_ptr() != Arc::as_ptr(connection));
    }

    #[cfg(target_os = "android")]
    pub(crate) fn provider_connection_count(&self) -> usize {
        lock_unpoisoned(&self.record.provider_connections).len()
    }

    #[cfg(target_os = "android")]
    pub(crate) fn provider_connection_at(&self, index: usize)
        -> Result<Arc<ProviderConnectionReference>, CallbackFailure> {
        let binding = lock_unpoisoned(&self.record.provider_connections).get(index).cloned();
        binding.and_then(|binding| binding.upgrade()).ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "ProcessProviderRecord outbound connection lost its ProviderMap root")))
    }

    pub(crate) fn service_connections(&self) -> Vec<Arc<super::services::ConnectionRecord>> {
        let bindings = lock_unpoisoned(&self.record.services).connections.clone();
        bindings.into_iter().map(|binding| binding.allocation.retain_source()).collect()
    }

    pub(crate) fn service_connection_count(&self) -> usize {
        lock_unpoisoned(&self.record.services).connections.len()
    }

    pub(crate) fn service_connection_at(&self, index: usize)
        -> Option<Arc<super::services::ConnectionRecord>> {
        let binding = lock_unpoisoned(&self.record.services).connections.get(index).cloned();
        binding.map(|binding| binding.allocation.retain_source())
    }

    pub(crate) fn running_services(&self) -> Vec<Arc<super::services::ServiceRecordOomReference>> {
        let members = lock_unpoisoned(&self.record.services).running_services.clone();
        members.into_iter().map(|service| service.retain_source()).collect()
    }
    pub(crate) fn running_service_count_for_oom(&self) -> usize {
        lock_unpoisoned(&self.record.services).running_services.len()
    }
    pub(crate) fn running_service_at(&self, index: usize)
        -> Arc<super::services::ServiceRecordOomReference> {
        let member = Arc::clone(&lock_unpoisoned(&self.record.services).running_services[index]);
        member.retain_source()
    }

    pub(crate) fn executing_service_at(&self, index: usize)
        -> Arc<super::services::ServiceRecordOomReference> {
        let member = Arc::clone(&lock_unpoisoned(&self.record.services).executing_services[index]);
        member.retain_source()
    }
    pub(crate) fn executing_service_count(&self) -> usize {
        lock_unpoisoned(&self.record.services).executing_services.len()
    }
    pub(crate) fn should_execute_services_foreground(&self) -> bool {
        lock_unpoisoned(&self.record.services).execute_foreground
    }
    pub(crate) fn set_execute_services_foreground(&self, value: bool) {
        lock_unpoisoned(&self.record.services).execute_foreground = value;
    }
    pub(crate) fn start_executing_service(&self, service: &Arc<super::services::ServiceRecordOomReference>) {
        let allocation = service.resident_allocation();
        let mut services = lock_unpoisoned(&self.record.services);
        if !services.executing_services.iter().any(|existing| Arc::ptr_eq(existing, &allocation)) {
            let hash = Arc::as_ptr(&allocation) as usize as i32;
            let index = services.executing_services.iter()
                .position(|existing| (Arc::as_ptr(existing) as usize as i32) > hash)
                .unwrap_or(services.executing_services.len());
            services.executing_services.insert(index, allocation);
        }
    }
    pub(crate) fn stop_executing_service(&self, service: &Arc<super::services::ServiceRecordOomReference>) {
        let allocation = service.resident_allocation();
        let removed = {
            let mut fields = lock_unpoisoned(&self.record.services);
            fields.executing_services.iter().position(|existing| Arc::ptr_eq(existing, &allocation))
                .map(|index| fields.executing_services.remove(index))
        };
        drop(removed);
    }
    pub(crate) fn clear_executing_services(&self) {
        let retired = std::mem::take(&mut lock_unpoisoned(&self.record.services).executing_services);
        drop(retired);
    }

    pub(crate) fn add_service_connection(&self, connection: &Arc<super::services::ConnectionRecord>) {
        let allocation = connection.resident_allocation();
        let mut services = lock_unpoisoned(&self.record.services);
        if !services.connections.iter().any(|binding| Arc::ptr_eq(&binding.allocation, &allocation)) {
            let hash = Arc::as_ptr(&allocation) as usize as i32;
            let index = services.connections.iter()
                .position(|existing| (Arc::as_ptr(&existing.allocation) as usize as i32) > hash)
                .unwrap_or(services.connections.len());
            services.connections.insert(index, Arc::new(ProcessServiceConnectionMember {
                allocation,
                _service: connection.service_member_root(),
                // A same-client attribution is rooted by this PSR's original
                // ProcessRecord/WPC owner, not by a new self-owning member edge.
                _attributed_client: connection.attributed_client_for_oom()
                    .filter(|client| !client.record.same_record(self)),
            }));
        }
    }

    pub(crate) fn remove_service_connection(&self, connection: &Arc<super::services::ConnectionRecord>) {
        let allocation = connection.resident_allocation();
        let removed = {
            let mut fields = lock_unpoisoned(&self.record.services);
            fields.connections.iter().position(|binding| Arc::ptr_eq(&binding.allocation, &allocation))
                .map(|index| fields.connections.remove(index))
        };
        drop(removed);
    }

    pub(crate) fn update_has_above_client(&self) {
        let bindings = lock_unpoisoned(&self.record.services).connections.clone();
        let value = bindings.into_iter().rev().any(|binding| binding.allocation.has_above_client_flag());
        lock_unpoisoned(&self.record.services).has_above_client = value;
    }

    pub(crate) fn clear_service_connections(&self) {
        let retired = std::mem::take(&mut lock_unpoisoned(&self.record.services).connections);
        drop(retired);
    }

    fn start_service_member(&self, service: &Arc<super::services::ServiceRecordOomReference>) -> bool {
        let allocation = service.resident_allocation();
        let mut services = lock_unpoisoned(&self.record.services);
        if services.running_services.iter().any(|existing| Arc::ptr_eq(existing, &allocation)) {
            return false;
        }
        let hash = Arc::as_ptr(&allocation) as usize as i32;
        let index = services.running_services.iter()
            .position(|existing| (Arc::as_ptr(existing) as usize as i32) > hash)
            .unwrap_or(services.running_services.len());
        services.running_services.insert(index, allocation);
        true
    }

    pub(crate) fn set_allowlist_manager(&self, value: bool) {
        lock_unpoisoned(&self.record.services).allowlist_manager = value;
    }
    pub(crate) fn service_allowlist_manager(&self) -> bool {
        lock_unpoisoned(&self.record.services).allowlist_manager
    }

    pub(crate) fn clear_bound_client_uids(&self) {
        lock_unpoisoned(&self.record.services).bound_client_uids.clear();
        self.record.window_for_field_read().clear_bound_client_uids();
    }

    pub(crate) fn add_bound_client_uid(&self, uid: i32, package: &str, flags: u64)
        -> Result<(), CallbackFailure> {
        lock_unpoisoned(&self.record.services).bound_client_uids.insert(uid);
        self.record.window_for_field_read().add_bound_client_uid(uid, package, flags)
    }

    pub(crate) fn replace_bound_client_uids(&self, uids: BTreeSet<i32>) {
        lock_unpoisoned(&self.record.services).bound_client_uids = uids;
    }
    pub(crate) fn add_bound_client_uid_to_window(&self, uid: i32, package: &str, flags: u64)
        -> Result<(), CallbackFailure> {
        self.record.window_for_field_read().add_bound_client_uid(uid, package, flags)
    }

    pub(crate) fn stop_service(&self, service: &Arc<super::services::ServiceRecordOomReference>) {
        let allocation = service.resident_allocation();
        let removed = {
            let mut fields = lock_unpoisoned(&self.record.services);
            let position = fields.running_services.iter()
                .position(|existing| Arc::ptr_eq(existing, &allocation));
            position.map(|index| fields.running_services.remove(index))
        };
        if service.last_top_almost_perceptible_bind_request() > 0 {
            self.update_has_top_started_almost_perceptible_services();
        }
        if removed.is_some() { self.update_hosting_component_type_for_bindings(); }
        drop(removed);
    }

    pub(crate) fn stop_all_services(&self) {
        let retired = std::mem::take(&mut lock_unpoisoned(&self.record.services).running_services);
        drop(retired);
        self.update_has_top_started_almost_perceptible_services();
    }

    pub(crate) fn update_hosting_component_type_for_bindings(&self) {
        let count = self.running_service_count_for_oom();
        let mut bound = false;
        for index in (0..count).rev() {
            if self.running_service_at(index).connection_group_count() != 0 {
                bound = true;
                break;
            }
        }
        let mut fields = lock_unpoisoned(&self.record.fields);
        if bound {
            fields.current_hosting_component_types |= 0x0200;
            fields.historical_hosting_component_types |= 0x0200;
        } else { fields.current_hosting_component_types &= !0x0200; }
    }

    fn update_has_top_started_almost_perceptible_services(&self) {
        {
            let mut fields = lock_unpoisoned(&self.record.services);
            fields.has_top_started_almost_perceptible_services = false;
            fields.last_top_started_almost_perceptible_bind_request_uptime_millis = 0;
        }
        let count = self.running_service_count_for_oom();
        for index in (0..count).rev() {
            let service = self.running_service_at(index);
            let last = service.last_top_almost_perceptible_bind_request();
            let check = {
                let mut fields = lock_unpoisoned(&self.record.services);
                fields.last_top_started_almost_perceptible_bind_request_uptime_millis =
                    fields.last_top_started_almost_perceptible_bind_request_uptime_millis.max(last);
                !fields.has_top_started_almost_perceptible_services
            };
            if check && service.is_almost_perceptible() {
                lock_unpoisoned(&self.record.services).has_top_started_almost_perceptible_services = true;
            }
        }
    }

    pub(crate) fn has_client_activities(&self) -> bool {
        lock_unpoisoned(&self.record.services).has_client_activities
    }

    /// WindowProcessListener.setPendingUiClean on this retained ProcessRecord. The original
    /// ProfileRecord setter writes its field before mirroring it to the same WPC object.
    pub fn set_pending_ui_clean(&self, pending: bool) -> Result<(), CallbackFailure> {
        self.record.set_pending_ui_clean(pending)
    }

    /// Original selected ProcessRecord.info.isInstantApp(), read at the caller's use site.
    pub(crate) fn is_instant_app(&self) -> bool {
        self.record.application_info_flags().private & (1 << 7) != 0
    }

    /// Runs header composition under mProcLock. The short Rust storage borrow ends before the
    /// callback, so a Package Binder call never retains it across same-thread re-entry.
    pub fn with_fields<R>(&self, compose: impl FnOnce(&ProcessRecordReportFields) -> R) -> R {
        let _process = self.record.process_lock.lock();
        let fields = {
            let state = lock_unpoisoned(&self.record.fields);
            ProcessRecordReportFields {
                key: self.record.key.clone(), pid: state.pid,
                application_info_flags: state.application_info_flags,
                package_names: state.package_names.clone(),
                frozen: state.cached_optimizer.frozen,
                start_uptime_millis: self.record.start_uptime_millis.load(Ordering::Relaxed),
                application_code_path: self.record.creation().application_code_path.clone(),
                application_label_fields: self.record.creation().application_label_fields.clone(),
            }
        };
        compose(&fields)
    }
}

impl ProcessRecordReference {
    fn object_identity_hash_code(&self)->i32 {
        native_core_oj::native_java_lang_object::identity_hash_code(&self.object_hash)
    }

    fn window_for_field_read(&self) -> Arc<dyn ProcessWindowController> {
        let binding = lock_unpoisoned(&self.window_process).clone();
        binding.and_then(|binding| binding.retain())
            .expect("live ProcessRecord lost its original WPC field root")
    }

    fn has_activities_or_recent_tasks(&self) -> bool {
        // The one implementation reads original WPC volatile scalars; no Binder/callback here.
        self.window_for_field_read().has_activities_or_recent_tasks()
    }

    fn service_lru_fields(&self) -> (bool, bool, i32, i32) {
        let fields = lock_unpoisoned(&self.services);
        (fields.has_client_activities, fields.treated_like_activity,
            fields.connection_group, fields.connection_importance)
    }
    // Keep the original ProcessRecord construction inputs together at this owner boundary.
    #[allow(clippy::too_many_arguments)]
    fn new(key: ProcessKey, application_uid: u32, sdk_sandbox: bool, isolated: bool,
        process_lock: Arc<parking_lot::ReentrantMutex<()>>,
        thread: Option<SpIBinder>, pid: i32, application_info_flags: ProcessApplicationInfoFlags,
        base_package_name: String, long_version_code: Option<i64>,
        package_names: Vec<String>) -> Arc<Self>
    {
        let package_versions = package_names.iter().map(|package|
            (package.clone(), if package == &base_package_name { long_version_code } else { None }))
            .collect();
        let mut pss = ProcessPssFields::default();
        let mut cached_optimizer = ProcessCachedOptimizerRecord::default();
        let mut process_state = ProcessStateRecord::from_values(ProcessStateSnapshot::default());
        // ProcessRecord.java: all three original member init calls share this one
        // uptime read. Every caller constructs its WPC only after this constructor.
        let now = uptime_millis();
        pss.init(now);
        cached_optimizer.init(now);
        process_state.init(now);
        Arc::new(Self { key, application_uid, sdk_sandbox, isolated, base_package_name, long_version_code,
            object_hash: AtomicI32::new(0),
            message_object_token: ObjectToken::new(),
            set_proc_state: AtomicI32::new(PROCESS_STATE_NONEXISTENT),
            killed: AtomicBool::new(false), kill_uptime_millis: AtomicU64::new(0),
            killed_by_am: AtomicBool::new(false),
            error_state: Mutex::new(ProcessErrorStateSnapshot::default()),
            #[cfg(target_os = "android")]
            error_dialogs: super::error_dialog_controller::ErrorDialogController::new(),
            #[cfg(target_os = "android")]
            anr_data: Mutex::new(None),
            #[cfg(target_os = "android")]
            not_responding_report: Mutex::new(None),
            #[cfg(target_os = "android")]
            error_report_receiver: Mutex::new(None),
            #[cfg(target_os="android")]
            crash_handler: Mutex::new(None),
            debugging: AtomicBool::new(false),
            removed: AtomicBool::new(false),
            start_seq: AtomicU64::new(0), start_uptime_millis: AtomicU64::new(0), pending_start: AtomicBool::new(false),
            pending_finish_attach: AtomicBool::new(false),
            persistent: AtomicBool::new(false), creation: Mutex::new(None),
            hosting: Mutex::new(None), application_death_link: Mutex::new(None),
            active_instrumentation: Mutex::new(None), isolated_entry_point: Mutex::new(None),
            waiting_to_kill: Mutex::new(None),
            dying_pid: AtomicI32::new(0),
            predecessor: Mutex::new(None),
            successor: Mutex::new(None),
            successor_start: Mutex::new(None),
            package_dependencies: Mutex::new(BTreeSet::new()),
            process_lock, package_monitor: parking_lot::ReentrantMutex::new(()),
            fields: Arc::new(Mutex::new(ProcessRecordSharedFields {
            background_start_privileges: ProcessBackgroundStartPrivileges::default(),
            thread, attaching_thread: None, pid, application_info_flags, package_names, package_versions,
            render_thread_tid: 0,
            compatibility: None,
            unlocked_at_attach: false,
            same_process_handler: None,
            cached_optimizer,
            cur_cpu_time: 0,
            last_cpu_time: 0,
            current_hosting_component_types: 0,
            historical_hosting_component_types: 0,
            pending_ui_clean: false,
            pss,
        })), services: Mutex::new(ProcessServiceRecordFields::default()),
            cur_receivers: AtomicI32::new(0),
            #[cfg(target_os = "android")]
            provider_connections: Mutex::new(Vec::new()),
            #[cfg(target_os = "android")]
            published_providers: Mutex::new(Vec::new()),
            last_provider_time_uptime_millis: AtomicU64::new(0),
            process_state: Mutex::new(process_state),
            uid_record: Mutex::new(None),
            last_activity_uptime_millis: AtomicU64::new(0),
            lru_seq: AtomicU64::new(0),
            window_process: Mutex::new(None) })
    }

    fn attach_window_process(&self, window: &Arc<dyn ProcessWindowController>) {
        let binding = window.binding();
        let previous = lock_unpoisoned(&self.window_process).replace(binding);
        drop(previous);
    }

    fn uid_record(&self) -> Result<Option<UidRecordHandle>, CallbackFailure> {
        let binding = lock_unpoisoned(&self.uid_record).clone();
        match binding {
            None => Ok(None),
            Some(binding) => binding.retain().map(Some).ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "ProcessRecord mUidRecord lost its original ActiveUids/removal root"))),
        }
    }

    fn set_uid_record(&self, record: Option<&UidRecordHandle>) {
        let replacement = record.map(UidRecordHandle::binding);
        let previous = std::mem::replace(&mut *lock_unpoisoned(&self.uid_record), replacement);
        drop(previous);
    }

    fn pending_ui_clean(&self) -> bool {
        let _process = self.process_lock.lock();
        lock_unpoisoned(&self.fields).pending_ui_clean
    }

    fn set_pending_ui_clean(&self, pending: bool) -> Result<(), CallbackFailure> {
        let _process = self.process_lock.lock();
        lock_unpoisoned(&self.fields).pending_ui_clean = pending;
        let binding = lock_unpoisoned(&self.window_process).clone();
        let window = binding.and_then(|binding| binding.retain())
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other,
                "ProcessRecord WPC released before pendingUiClean update")))?;
        window.set_pending_ui_clean(pending);
        Ok(())
    }

    fn get(&self) -> Option<SpIBinder> {
        lock_unpoisoned(&self.fields).thread.clone()
    }
    fn retained_attachment_thread(&self) -> Option<SpIBinder> {
        let fields = lock_unpoisoned(&self.fields);
        fields.attaching_thread.as_ref().or(fields.thread.as_ref()).cloned()
    }
    fn is_killed(&self) -> bool { self.killed.load(Ordering::Acquire) }
    fn is_killed_by_am(&self) -> bool { self.killed_by_am.load(Ordering::Acquire) }
    fn start_seq(&self) -> u64 { self.start_seq.load(Ordering::Relaxed) }
    fn set_start_seq(&self, value: u64) { self.start_seq.store(value, Ordering::Relaxed); }
    fn pending_start(&self) -> bool { self.pending_start.load(Ordering::Relaxed) }
    fn set_pending_start(&self, value: bool) { self.pending_start.store(value, Ordering::Relaxed); }
    fn is_persistent(&self) -> bool { self.persistent.load(Ordering::Relaxed) }
    fn set_persistent(&self, value: bool) { self.persistent.store(value, Ordering::Relaxed); }
    fn initialize_creation(&self, info: ProcessRecordCreationInfo) -> Arc<ProcessRecordCreationInfo> {
        // Reconstructing a Native private row for a retained/on-hold record does not
        // replace the original ApplicationInfo/immutable creation inputs.
        let mut field = lock_unpoisoned(&self.creation);
        if let Some(existing) = field.as_ref() { return Arc::clone(existing); }
        self.set_persistent(info.persistent);
        let info = Arc::new(info);
        *field = Some(Arc::clone(&info));
        info
    }
    fn creation(&self) -> Arc<ProcessRecordCreationInfo> {
        lock_unpoisoned(&self.creation).as_ref().cloned()
            .expect("published ProcessRecord has no creation members")
    }
    fn hosting(&self) -> HostingRecord {
        lock_unpoisoned(&self.hosting).as_ref().cloned()
            .expect("published ProcessRecord has no hosting members")
    }
    fn set_hosting(&self, hosting: HostingRecord) {
        let previous = lock_unpoisoned(&self.hosting).replace(hosting);
        drop(previous);
    }
    fn death_link(&self) -> Option<Arc<ApplicationDeathLink>> {
        lock_unpoisoned(&self.application_death_link).clone()
    }
    fn set_death_link(&self, link: Option<Arc<ApplicationDeathLink>>) {
        let previous = std::mem::replace(&mut *lock_unpoisoned(&self.application_death_link), link);
        drop(previous);
    }
    fn take_death_link(&self) -> Option<Arc<ApplicationDeathLink>> {
        lock_unpoisoned(&self.application_death_link).take()
    }
    fn kill_exit_info(&self, reason: &[u16], subreason: i32) -> AppExitInfoKill {
        self.exit_info_raw(Some(reason.to_owned()), subreason)
    }
    fn exit_info_raw(&self, description: Option<Vec<u16>>, subreason: i32) -> AppExitInfoKill {
        let info = self.creation();
        let (packages, pss, rss) = {
            let fields = lock_unpoisoned(&self.fields);
            (fields.package_names.clone(), fields.pss.last_pss, fields.pss.last_rss)
        };
        let connection_group = lock_unpoisoned(&self.services).connection_group;
        let importance = process_state_to_importance(lock_unpoisoned(&self.process_state).reported_proc_state);
        AppExitInfoKill { pid: self.pid(), real_uid: info.start_uid,
            package_uid: info.package_uid, defining_uid: info.package_uid,
            start_seq: self.start_seq(), process_name: self.key.process_name.clone(),
            package_name: info.package_name.clone(), package_list: packages, user_id: info.user_id,
            subreason, status: 0, timestamp_millis: current_time_millis(),
            description, connection_group, importance,
            pss_kib: pss, rss_kib: rss }
    }
    fn set_killed_by_am(&self, value: bool) {
        let _process = self.process_lock.lock();
        self.killed_by_am.store(value, Ordering::Release);
    }
    fn kill_uptime_millis(&self) -> u64 { self.kill_uptime_millis.load(Ordering::Acquire) }
    // startProcessLocked/attachApplicationLocked reset mKilled, but not mKillTime.
    fn reset_killed(&self) {
        let _process = self.process_lock.lock();
        self.killed.store(false, Ordering::Release);
    }
    fn reset_freezer_state_for_kill(&self) {
        let _process = self.process_lock.lock();
        lock_unpoisoned(&self.fields).cached_optimizer.reset_for_kill();
    }

    fn set(&self, thread: Option<SpIBinder>) {
        let _process = self.process_lock.lock();
        let mut fields = lock_unpoisoned(&self.fields);
        let handler = if thread.is_none() { fields.same_process_handler.take() } else { None };
        let attaching = fields.attaching_thread.take();
        let previous = std::mem::replace(&mut fields.thread, thread);
        drop(fields);
        drop(previous);
        drop(attaching);
        drop(handler);
    }

    fn retain_attaching_thread(&self, thread: SpIBinder) {
        let _process = self.process_lock.lock();
        let retired = {
            let mut fields = lock_unpoisoned(&self.fields);
            (fields.thread.take(), fields.attaching_thread.replace(thread),
                fields.same_process_handler.take())
        };
        drop(retired);
    }

    fn oneway_thread(&self) -> Option<ProcessOnewayApplicationThread> {
        let fields = lock_unpoisoned(&self.fields);
        Some(ProcessOnewayApplicationThread {
            thread: fields.thread.clone()?, handler: fields.same_process_handler.clone(),
        })
    }

    fn pid(&self) -> i32 { lock_unpoisoned(&self.fields).pid }

    fn set_pid(&self, pid: i32) {
        let _process = self.process_lock.lock();
        lock_unpoisoned(&self.fields).pid = pid;
    }

    fn package_names(&self) -> Vec<String> {
        let _packages = self.package_monitor.lock();
        lock_unpoisoned(&self.fields).package_names.clone()
    }

    fn unlocked_at_attach(&self) -> bool {
        lock_unpoisoned(&self.fields).unlocked_at_attach
    }

    fn set_unlocked_at_attach(&self, unlocked: bool) {
        let _process = self.process_lock.lock();
        lock_unpoisoned(&self.fields).unlocked_at_attach = unlocked;
    }

    fn add_package(&self, package: String, version: Option<i64>) {
        let _process = self.process_lock.lock();
        let _packages = self.package_monitor.lock();
        let mut fields = lock_unpoisoned(&self.fields);
        fields.package_versions.insert(package.clone(), version);
        fields.package_names.push(package);
    }

    fn reset_package_list(&self) {
        // ProcessRecord.resetPackageList keeps only info.packageName and its original version.
        // The caller has already updated the same ProcessStats tracker. Cleanup and the
        // caught bind failure use the same original ProcessRecord.resetPackageList body.
        let _process = self.process_lock.lock();
        let _packages = self.package_monitor.lock();
        let mut fields = lock_unpoisoned(&self.fields);
        fields.package_names.clear();
        fields.package_names.push(self.base_package_name.clone());
        fields.package_versions.clear();
        fields.package_versions.insert(self.base_package_name.clone(), self.long_version_code);
    }

    fn application_info_flags(&self) -> ProcessApplicationInfoFlags {
        lock_unpoisoned(&self.fields).application_info_flags
    }

    fn add_persistent_hosting_component_type(&self) {
        // ProcessMemoryState.HOSTING_COMPONENT_TYPE_PERSISTENT = 0x0002.
        let _process = self.process_lock.lock();
        let mut fields = lock_unpoisoned(&self.fields);
        fields.current_hosting_component_types |= 0x0002;
        fields.historical_hosting_component_types |= 0x0002;
    }
}

/// Original ProcessRecord.getOnewayThread result, captured under the original record locks.
/// Queued same-process calls retain their receiver/Binder arguments even after makeInactive.
pub(crate) struct ProcessOnewayApplicationThread {
    thread: SpIBinder,
    handler: Option<Handler>,
}

fn same_process_call_failure(status: binder::Status) -> CallbackFailure {
    let remote = native_framework::native_binder_death::is_remote_aidl_exception_status(&status);
    let original = native_framework::native_binder_death::failure::status_to_callback_failure(status);
    if remote {
        // SameProcessApplicationThread catches only RemoteException, then throws
        // RuntimeException(the same cause) on its captured android.fg Handler.
        // The shared constructor preserves an unavailable cause as the original
        // failure rather than fabricating a Throwable from Status's diagnostic.
        native_throwable_sdk::runtime_exception_declared_cause("java.lang.RuntimeException", &original)
    } else { original }
}

impl ProcessOnewayApplicationThread {
    /// Original same-process ApplicationThread oneway wrapper posts the local result receiver
    /// to android.fg. Retain its Binder identity through the post, while invoking the already
    /// paired local Stub on that thread so an original CallbackFailure escapes the Handler
    /// instead of being swallowed by two oneway AIDL transports. Remote routes are unchanged.
    pub(crate) fn schedule_local_result_receiver(&self,
        transport: Arc<dyn super::broadcast::BroadcastApplicationThreadTransport>,
        receiver: &SpIBinder,
        callback: Arc<dyn super::broadcast::BroadcastLocalResultReceiver>,
        delivery: &super::broadcast::BroadcastDelivery) -> binder::Result<()> {
        let Some(handler) = self.handler.as_ref() else {
            return transport.schedule_registered_receiver(&self.thread, receiver, delivery);
        };
        let thread_lease = self.thread.clone();
        let receiver_lease = receiver.clone();
        let trace_pre_boot = delivery.intent.action.as_deref()
            == Some("android.intent.action.PRE_BOOT_COMPLETED");
        let callback_local = Arc::as_ptr(&callback) as *const () as usize;
        let user_id = delivery.sending_user_id;
        let delivery = delivery.clone();
        let posted = HandlerExecutor::new(handler).execute_fallible(move || {
            let _keep_binder_identity = (&thread_lease, &receiver_lease);
            if trace_pre_boot {
                if native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
                    native_framework::native_log_output::warning_record(
                        native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                        &format!("DIAG tail phase=preboot.fg.execute_enter callback_local={callback_local} user={user_id} payload=REDACTED"));
                }
            }
            // ApplicationThread's custom-IIntentReceiver branch performs these WTF checks on
            // the receiving thread before invoking the local Stub. Preserve them while avoiding
            // the two one-way AIDL hops which cannot return a local Throwable lease.
            if !delivery.assume_delivered {
                native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::MAIN, "ActivityThread",
                    "scheduleRegisteredReceiver() called for custom IIntentReceiver without mechanism to finish delivery", None);
            }
            if delivery.sending_uid.is_some() || delivery.sending_package.is_some() {
                native_framework::native_log_wtf::wtf(native_framework::native_log_wtf::MAIN, "ActivityThread",
                    "scheduleRegisteredReceiver() called for custom IIntentReceiver without mechanism to propagate the sender's identity", None);
            }
            let result = callback.perform_receive(delivery);
            if trace_pre_boot {
                if result.is_err() || native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
                    native_framework::native_log_output::warning_record(
                        native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                        &format!("DIAG tail phase=preboot.fg.execute_return callback_local={callback_local} user={user_id} ok={} payload=REDACTED",
                            result.is_ok()));
                }
            }
            result
        });
        if trace_pre_boot {
            let outcome = match &posted {
                Ok(()) => "accepted",
                Err(native_framework::native_handler_runtime::HandlerError::QueueClosed) => "queue_closed",
                Err(_) => "failure",
            };
            if outcome != "accepted" || native_framework::native_log_output::is_debug_loggable(c"NativeStartupDiag") {
                native_framework::native_log_output::warning_record(
                    native_framework::native_log_output::SYSTEM, "NativeStartupDiag",
                    &format!("DIAG tail phase=preboot.fg.post_return callback_local={callback_local} user={user_id} outcome={outcome} payload=REDACTED"));
            }
        }
        Ok(())
    }

    pub(crate) fn schedule_registered_receiver(&self,
        transport: Arc<dyn super::broadcast::BroadcastApplicationThreadTransport>,
        receiver: &SpIBinder, delivery: &super::broadcast::BroadcastDelivery) -> binder::Result<()> {
        let Some(handler) = self.handler.as_ref() else {
            return transport.schedule_registered_receiver(&self.thread, receiver, delivery);
        };
        let thread = self.thread.clone();
        let receiver = receiver.clone();
        let delivery = delivery.clone();
        // SameProcessApplicationThread ignores Handler.post's boolean. Execution failures
        // escape on android.fg, not synchronously to BroadcastQueue and not via Rust panic.
        let _posted = HandlerExecutor::new(handler).execute_fallible(move || {
            transport.schedule_registered_receiver(&thread, &receiver, &delivery)
                .map_err(same_process_call_failure)
        });
        Ok(())
    }

    pub(crate) fn schedule_manifest_receiver(&self,
        transport: Arc<dyn super::broadcast::BroadcastApplicationThreadTransport>,
        receiver: &super::broadcast::ResolvedBroadcastReceiver,
        delivery: &super::broadcast::BroadcastDelivery) -> binder::Result<()> {
        let Some(handler) = self.handler.as_ref() else {
            return transport.schedule_manifest_receiver(&self.thread, receiver, delivery);
        };
        let thread = self.thread.clone();
        let receiver = receiver.clone();
        let delivery = delivery.clone();
        let _posted = HandlerExecutor::new(handler).execute_fallible(move || {
            transport.schedule_manifest_receiver(&thread, &receiver, &delivery)
                .map_err(same_process_call_failure)
        });
        Ok(())
    }
}

struct ProcessLru {
    process_lock: Arc<parking_lot::ReentrantMutex<()>>,
    entries: Mutex<Vec<Arc<ProcessRecordReference>>>,
}

impl ProcessLru {
    fn new(process_lock: Arc<parking_lot::ReentrantMutex<()>>) -> Self {
        Self { process_lock, entries: Mutex::new(Vec::new()) }
    }
}

/// Facts present in ProcessRecord immediately after its ApplicationInfo-backed constructor.
/// Zygote/Native image, Permission GIDs, ISA and compat selection belong to the later start edge.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessRecordCreationInfo {
    /// Original ProcessRecord process name and Linux UID.
    pub key: ProcessKey,
    /// Already-materialized ApplicationInfo public/private flag words.
    pub application_info_flags: ProcessApplicationInfoFlags,
    /// Actual process UID, equal to package UID for persistent applications.
    pub start_uid: u32,
    /// ApplicationInfo.uid retained for attribution and WPC construction.
    pub package_uid: u32,
    /// ApplicationInfo.packageName from the original Package query.
    pub package_name: String,
    /// Original ApplicationInfo.scanSourceDir returned by getCodePath, from this same query.
    pub application_code_path: Option<String>,
    /// Original label/resources fields of this SAME ApplicationInfo.
    pub application_label_fields: native_framework::native_application_info_client::ApplicationLabelFields,
    /// UserHandle.getUserId(process UID).
    pub user_id: u32,
    /// ApplicationInfo.targetSdkVersion, available before process launch.
    pub target_sdk_version: i32,
    /// ApplicationInfo.longVersionCode; absent only on older non-persistent launch carriers.
    pub long_version_code: Option<i64>,
    /// ApplicationInfo.FLAG_DEBUGGABLE.
    pub debuggable: bool,
    /// ApplicationInfo.PRIVATE_FLAG_PROFILEABLE_BY_SHELL.
    pub profileable_from_shell: bool,
    /// ProcessRecord.mPersistent state at the constructor boundary.
    pub persistent: bool,
    /// Whether the ProcessRecord has an isolated UID.
    pub isolated: bool,
    /// Whether the ProcessRecord has an SDK sandbox UID.
    pub sdk_sandbox: bool,
}

impl ProcessRecordCreationInfo {
    /// Projects an already-resolved ordinary launch without inventing ApplicationInfo fields.
    pub fn from_launch(spec: &ProcessStartSpec) -> Self {
        Self {
            key: spec.key.clone(),
            application_info_flags: spec.application_info_flags,
            start_uid: spec.start_uid,
            package_uid: spec.package_uid,
            package_name: spec.package_name.clone(),
            application_code_path: spec.application_code_path.clone(),
            application_label_fields: spec.application_label_fields.clone(),
            user_id: spec.user_id,
            target_sdk_version: spec.target_sdk_version,
            long_version_code: spec.long_version_code,
            debuggable: spec.debuggable,
            profileable_from_shell: spec.profileable_from_shell,
            persistent: spec.persistent,
            isolated: spec.isolated,
            sdk_sandbox: spec.sdk_sandbox,
        }
    }
}

// The LRU row refers to these same two members after an original Record leaves ProcessMap.
// It does not create another process identity or inherit a replacement generation's fields.
struct ProcessLruReference(Arc<ProcessRecordReference>);
impl ProcessLruReference {
    fn new(record: &Arc<ProcessRecordReference>, now: u64) -> Self {
        record.last_activity_uptime_millis.store(now, Ordering::Relaxed);
        record.lru_seq.store(0, Ordering::Relaxed);
        Self(Arc::clone(record))
    }
}

struct ProcessRecord {
    spec: Arc<ProcessRecordCreationInfo>,
    /// Null until the original `startProcessLocked` resolves launch-only Package/Compat facts.
    launch_spec: Option<ProcessStartSpec>,
    persistent_application: Option<Arc<dyn ProcessPersistentApplicationSource>>,
    /// A broadcast's query-time Package receipt survives mProcessesOnHold without selecting an
    /// APP image.  The actual launch resolves it at the same gate as startProcessLocked(app).
    broadcast_launch: Option<Arc<dyn BroadcastReceiverLaunchSource>>,
    /// Package generation retained from the outer owner receipt; never inferred from the spec.
    launch_package_generation: u64,
    /// The exact Package `checkPackageStartable` receipt for this pending spawn generation.
    ///
    /// This remains opaque to ProcessList and is cleared at PID publication or record removal.
    /// Retaining it on the canonical ProcessRecord (rather than in a queue-side map) lets the
    /// attach-wins path perform the same final revalidation as the delayed spawn result.
    package_startability_receipt: Option<Arc<dyn ProcessPackageStartabilityReceipt>>,
    /// AOSP `ProcessRecord.pkgDeps`: packages explicitly depended on by this process.
    attached: bool,
    thread: Arc<ProcessRecordReference>,
    /// The exact ATMS controller allocated by this ProcessRecord's constructor.
    window_process: Arc<dyn ProcessWindowController>,
    // AppDeathRecipient retains its original mAppThread independently of ProcessRecord.mThread.
    // makeInactive clears the latter before several death/cleanup consumers take this lease.
    providers: ProcessProviderRecord,
    using_wrapper: bool,
    in_full_backup: bool,
    hosting_backup: bool,
    lru_fields: ProcessLruReference,
    process_state: ProcessStateReference,
    timeout_token: ObjectToken,
}

impl ProcessRecord {
    fn error_state(&self) -> MutexGuard<'_, ProcessErrorStateSnapshot> {
        lock_unpoisoned(&self.thread.error_state)
    }
    fn is_crashing(&self)->bool { self.error_state().crashing }
    fn force_crash_report(&self)->bool { self.error_state().force_crash_report }
    fn has_crashing_report(&self)->bool { self.error_state().crashing_report.is_some() }

    fn is_removed(&self) -> bool { self.thread.removed.load(Ordering::SeqCst) }
    fn set_removed(&self, value: bool) { self.thread.removed.store(value, Ordering::SeqCst); }

    fn service_reference(&self) -> ProcessServiceReference {
        ProcessServiceReference {
            record: ProcessRecordReportReference { record: Arc::clone(&self.thread) },
            window: Arc::clone(&self.window_process),
        }
    }
    fn broadcast_result_receipt(&self) -> ProcessListBroadcastResultReceipt {
        ProcessListBroadcastResultReceipt {
            process: self.snapshot(),
            root: ProcessServiceReference {
                record: ProcessRecordReportReference { record: Arc::clone(&self.thread) },
                window: Arc::clone(&self.window_process),
            },
        }
    }

    fn creation_info(&self) -> ProcessRecordCreationInfo {
        let mut info = self.spec.as_ref().clone();
        // Native launch inputs include mPersistent as well as immutable ApplicationInfo.
        // Project its current original field, not the constructor's earlier input bit.
        info.persistent = self.thread.is_persistent();
        info
    }
    // These AMS-owned rows also carry bind-time identity facts. Retained readers
    // outside the AMS interval use ProcessRecordReference.get(), the canonical mThread.
    fn application_thread(&self) -> Option<SpIBinder> { self.thread.retained_attachment_thread() }
    #[allow(dead_code)] // Same ProcessRecord field; current OOM reads its retained reference.
    fn pending_ui_clean(&self) -> bool { self.thread.pending_ui_clean() }
    fn set_pending_ui_clean(&self, pending: bool) -> Result<(), CallbackFailure> {
        self.thread.set_pending_ui_clean(pending)
    }
    fn pid(&self) -> i32 { self.thread.pid() }
    fn set_pid(&self, pid: i32) {
        self.thread.set_pid(pid);
        self.window_process.set_pid(pid);
    }
    // ProcessRecord.makeInactive clears mThread before invoking the same WPC under mProcLock.
    // An incomplete WPC cleanup must not be silently treated as an ordinary process death.
    fn make_inactive_window_process(&self,
        profiler: Option<&super::app_profiler::AppProfiler>) -> Result<(), CallbackFailure> {
        self.thread.make_inactive_window_process(&self.window_process, profiler)
    }
}

impl ProcessRecordReference {
    fn make_inactive_window_process(self: &Arc<Self>, window: &Arc<dyn ProcessWindowController>,
        profiler: Option<&super::app_profiler::AppProfiler>) -> Result<(), CallbackFailure> {
        self.set(None);
        window.set_thread(None)?;
        if let Some(profiler) = profiler {
            profiler.process_stats_inactive(&ProcessPssProfile(Arc::clone(self)))?;
        }
        let waiting = lock_unpoisoned(&self.waiting_to_kill).take();
        drop(waiting);
        // ProcessStateRecord.onCleanupApplicationRecordLSP assigns only these fields.
        // It does not reconstruct the state or clear PID/startSeq/killedByAm.
        let forcing = {
            let mut state = lock_unpoisoned(&self.process_state);
            state.foreground_activities = false;
            state.has_shown_ui = false;
            let forcing = state.forcing_to_important.take();
            state.cur_raw_adj = INVALID_ADJ;
            state.set_raw_adj = INVALID_ADJ;
            state.cur_adj = INVALID_ADJ;
            state.set_adj = INVALID_ADJ;
            state.verified_adj = INVALID_ADJ;
            state.cur_capability = 0;
            state.set_capability = 0;
            state.current_scheduling_group = SCHED_GROUP_BACKGROUND;
            state.set_sched_group = SCHED_GROUP_BACKGROUND;
            state.cur_proc_state = PROCESS_STATE_NONEXISTENT;
            state.cur_raw_proc_state = PROCESS_STATE_NONEXISTENT;
            self.set_proc_state.store(PROCESS_STATE_NONEXISTENT, Ordering::Release);
            state.cached_compat_changes = [None; 3];
            forcing
        };
        drop(forcing);
        // Both callers are the original onCleanupApplicationRecordLSP interval.
        // PSR cleanup follows makeInactive; no member storage guard crosses WPC.
        {
            let mut services = lock_unpoisoned(&self.services);
            services.treated_like_activity = false;
            services.has_above_client = false;
            services.has_client_activities = false;
        }
        window.set_has_client_activities(false);
        Ok(())
    }
}

impl ProcessRecord {
    fn package_names(&self) -> Vec<String> { self.thread.package_names() }
    fn add_package(&self, package: String, version: Option<i64>) {
        self.thread.add_package(package, version);
    }

    fn snapshot(&self) -> ProcessSnapshot {
        ProcessSnapshot {
            key: self.spec.key.clone(),
            application_info_flags: Some(self.thread.application_info_flags()),
            package_name: self.spec.package_name.clone(),
            package_names: self.package_names(),
            package_uid: self.spec.package_uid,
            launch_package_generation: self.launch_package_generation,
            user_id: self.spec.user_id,
            target_sdk_version: self.spec.target_sdk_version,
            selected_isa: self.launch_spec.as_ref().map(|spec|
                spec.target_instruction_set.instruction_set().to_owned()),
            disabled_compat_changes: self.launch_spec.as_ref().map(|spec|
                spec.disabled_compat_changes.clone()),
            pid: self.pid(),
            start_seq: self.thread.start_seq(),
            pending_start: self.thread.pending_start(),
            attached: self.attached,
            pending_finish_attach: self.thread.pending_finish_attach.load(Ordering::Acquire),
            application_thread: self.application_thread(),
            persistent: self.thread.is_persistent(),
            isolated: self.spec.isolated,
            sdk_sandbox: self.spec.sdk_sandbox,
            using_wrapper: self.using_wrapper,
            killed_by_am: self.thread.is_killed_by_am(),
            debugging: self.thread.debugging.load(Ordering::Relaxed),
            in_full_backup: self.in_full_backup,
            set_sched_group: self.process_state.values(|state| state.set_sched_group),
            process_state: self.process_state.snapshot(&self.thread),
            hosting: self.thread.hosting(),
            background_start_privileges: lock_unpoisoned(&self.thread.fields)
                .background_start_privileges
                .merged(),
            error_state: self.error_state().clone(),
        }
    }

    fn take_application_attachment_cleanup(&mut self, unlink_death: bool)
        -> Option<ApplicationAttachmentCleanup> {
        // Non-Binder appDied keeps the original recipient registered unless isolated.
        let death_link = if unlink_death { self.thread.take_death_link() } else { None };
        let publication_registration = self.providers.publication_registration.take();
        (death_link.is_some() || publication_registration.is_some()).then_some(
            ApplicationAttachmentCleanup {
                death_link,
                publication_registration,
            },
        )
    }

    fn app_exit_info_kill(
        &self,
        description: &str,
        connection_group: i32,
    ) -> Option<AppExitInfoKill> {
        (self.pid() > 0 && self.thread.start_seq() > 0)
            .then(|| self.app_exit_info_raw(Some(description.to_owned()), connection_group))
    }

    /// Captures API-34 `scheduleNoteProcessDied` from this still-live ProcessRecord.
    ///
    /// Unlike an AMS kill note, a natural ProcessRecord death begins without a description or
    /// inferred exit status. AppExitInfo's external-source path is the only owner which may later
    /// refine the unknown reason/status from a real wait status.
    fn app_exit_info_process_died(
        &self,
        connection_group: i32,
    ) -> Result<AppExitInfoProcessDied, AppExitInfoError> {
        AppExitInfoProcessDied::from_process_list(self.app_exit_info_raw(None, connection_group))
    }

    fn app_exit_info_raw(
        &self,
        description: Option<String>,
        connection_group: i32,
    ) -> AppExitInfoKill {
        AppExitInfoKill {
            pid: self.pid(),
            real_uid: self.spec.start_uid,
            package_uid: self.spec.package_uid,
            // ProcessList currently has no defining-UID field. This is the exact API-34 fallback
            // used when HostingRecord does not carry one.
            defining_uid: self.spec.package_uid,
            start_seq: self.thread.start_seq(),
            process_name: self.spec.key.process_name.clone(),
            package_name: self.spec.package_name.clone(),
            package_list: self.package_names(),
            user_id: self.spec.user_id,
            subreason: SUBREASON_UNKNOWN,
            status: 0,
            timestamp_millis: current_time_millis(),
            description: description.map(|value|value.to_utf16_vec()),
            connection_group,
            importance: process_state_to_importance(
                self.process_state.values(|state| state.reported_proc_state)),
            // ProcessProfileRecord is not yet present in the Native ProcessList slice.
            pss_kib: 0,
            rss_kib: 0,
        }
    }
}

/// API-34 `ProcessList.findAppProcessLOSP`'s sole match predicate.
///
/// In particular, `getThread() != null` is enough.  A process between `attachApplication` and
/// `makeActive` has an application thread but is not fully component-ready; managed crash
/// reporting must still find it.  Do not add PID, `attached`, package-UID, SDK-sandbox, or
/// killed-state gates here: none belongs to the source lookup.
fn managed_crash_application_thread_matches(
    record: &ProcessRecord,
    application_thread: &SpIBinder,
) -> bool {
    record.application_thread().as_ref() == Some(application_thread)
}

fn managed_crash_receipt_is_current(
    record: &ProcessRecord,
    receipt: &ProcessListManagedCrashReceipt,
    application_thread: &SpIBinder,
) -> bool {
    let expected = receipt.process();
    expected.application_thread.as_ref() == Some(application_thread)
        && record.pid() == expected.pid
        && record.thread.start_seq() == expected.start_seq
        && record.application_thread() == expected.application_thread
        && managed_crash_application_thread_matches(record, application_thread)
}

/// A managed-crash receipt is usable only for the same still-attached application-thread Binder.
///
/// `findAppProcessLOSP` accepts the attach-to-`makeActive` interval, so this deliberately does
/// not require `ProcessRecord.attached`; a non-null current application thread and the complete
/// PID/start-sequence/Binder generation identity are the source-equivalent guard.
fn managed_crash_receipt_matches_current_record(
    record: &ProcessRecord,
    receipt: &ProcessListManagedCrashReceipt,
) -> bool {
    let Some(application_thread) = receipt.process().application_thread.as_ref() else {
        return false;
    };
    managed_crash_receipt_is_current(record, receipt, application_thread)
}

/// Source-level liveness predicate for an API-34 `BroadcastRecord.resultToApp` candidate.
///
/// `ActivityManagerService.getRecordForAppLOSP` accepts a record in the narrow interval after
/// `attachApplication` linked its non-null application thread and before `makeActive` completes.
/// Native must preserve that attach-to-finish-attach acceptance, but must not retain an app Binder
/// after ProcessList has removed its PID mapping, marked it for AMS kill, or detached/replaced its
/// generation.  `startSeq == 0` remains valid for the already-running system ProcessRecord; its
/// PID, canonical key, and Binder are still revalidated below.
fn broadcast_result_application_thread_matches(
    state: &ProcessListState,
    record: &ProcessRecord,
    application_thread: &SpIBinder,
) -> bool {
    record.pid() > 0
        && (record.attached || record.thread.pending_finish_attach.load(Ordering::Acquire))
        && !record.thread.is_killed_by_am()
        && !record.thread.is_killed()
        && !record.is_removed()
        && state.pids.key(&record.pid()).as_ref() == Some(&record.spec.key)
        && record.application_thread().as_ref() == Some(application_thread)
}

/// Tests whether the exact result-to receipt still denotes the current ProcessRecord generation.
///
/// This is intentionally stronger than a Binder-only lookup: the PID map, ProcessRecord key,
/// start sequence, attachment window and application-thread Binder must all still agree under the
/// same ProcessList lock.  That rejects PID reuse, persistent-process restart, application death,
/// a replacement `attachApplication`, and a stale receipt held by an ordered broadcast.
fn broadcast_result_receipt_matches_current_record(
    state: &ProcessListState,
    record: &ProcessRecord,
    receipt: &ProcessListBroadcastResultReceipt,
) -> bool {
    let expected = receipt.process();
    let Some(application_thread) = expected.application_thread.as_ref() else {
        return false;
    };
    record.spec.key == expected.key
        && record.pid() == expected.pid
        && record.thread.start_seq() == expected.start_seq
        && record.application_thread() == expected.application_thread
        && broadcast_result_application_thread_matches(state, record, application_thread)
}

/// NativeCrashListener holds a ProcessRecord reference across debuggerd's dump read in API 34.
/// The Native implementation represents that same lifetime with this opaque generation check;
/// no application-thread/attach gate belongs on the native-crash path.
fn native_crash_receipt_matches_current_record(
    record: &ProcessRecord,
    receipt: &ProcessListNativeCrashReceipt,
) -> bool {
    record.spec.key == receipt.key
        && record.pid() == receipt.pid
        && record.thread.start_seq() == receipt.start_seq
        && record.thread.is_persistent() == receipt.persistent
}

fn native_crash_receipt(record: &ProcessRecord) -> Option<ProcessListNativeCrashReceipt> {
    (record.pid() > 0 && record.thread.start_seq() > 0).then(|| ProcessListNativeCrashReceipt {
        key: record.spec.key.clone(),
        pid: record.pid(),
        start_seq: record.thread.start_seq(),
        persistent: record.thread.is_persistent(),
    })
}

/// The sole zero-start-sequence record is created by `setSystemProcess`. It needs the same
/// ProviderMap/publication path as an attached app process, but cannot reuse an ordinary
/// `startSeq` capability. Keep this recognition beside ProcessRecord construction rather than
/// making a zero generation generally valid for ContentProvider callers.
fn is_system_process_content_provider_record(record: &ProcessRecord) -> bool {
    let Some(spec) = record.launch_spec.as_ref() else { return false; };
    record.thread.start_seq() == 0
        && record.pid() > 0
        && record.attached
        && record.application_thread().is_some()
        && record.launch_package_generation != 0
        && spec.key.process_name == "system"
        && spec.key.uid == SYSTEM_PROCESS_UID
        && spec.start_uid == SYSTEM_PROCESS_UID
        && spec.package_uid == SYSTEM_PROCESS_UID
        && spec.package_name == "android"
        && spec.memory_safety_uid == SYSTEM_PROCESS_UID
        && spec.memory_safety_package_name == "android"
        && spec.runtime_path == "/system/lib64/libnative_system_server_image.so"
        && spec.user_id == SYSTEM_PROCESS_USER_ID
        && spec.persistent
        && !spec.isolated
        && !spec.sdk_sandbox
        && spec.system_app
        && spec.mount_external == 0
        && spec.disabled_compat_changes.is_empty()
}

fn is_content_provider_attached_record(record: &ProcessRecord) -> bool {
    record.pid() > 0
        && (record.attached || record.thread.pending_finish_attach.load(Ordering::Acquire))
        && record.application_thread().is_some()
        && (record.thread.start_seq() != 0 || is_system_process_content_provider_record(record))
}

struct ApplicationDeathLink {
    thread: SpIBinder,
    recipient: BinderDeathRecipient,
    callback: Arc<ApplicationDeathRecipient>,
}

impl ApplicationDeathLink {
    fn unlink_original(&self) -> Result<bool, CallbackFailure> {
        let outcome = self.recipient.unlink_registration(&self.thread).map_err(|error|
            native_framework::native_binder_death::failure::status_to_callback_failure(
                error.unlink_exception_status()))?;
        if outcome.registration_cleared() { self.callback.release_registration_root(); }
        Ok(outcome.unlinked())
    }
    fn unlink(&self) {
        let _ = self.unlink_original();
    }
}

/// AppDeathRecipient's same captured app and AMS. The registration roots both
/// until clearReference or obituary; its inward member bindings cannot retain
/// that root after the original registration ends.
struct ApplicationDeathRecipient {
    owner: Weak<ProcessListInner>,
    record: Weak<ProcessRecordReference>,
    registered_root: Mutex<Option<(Arc<ProcessListInner>, Arc<ProcessRecordReference>)>>,
}
impl ApplicationDeathRecipient {
    fn release_registration_root(&self) {
        let previous = lock_unpoisoned(&self.registered_root).take();
        drop(previous);
    }
    fn deliver(&self, pid: i32, start_seq: u64, thread: &SpIBinder)
        -> Result<(), CallbackFailure> {
        let rooted = lock_unpoisoned(&self.registered_root).as_ref()
            .map(|(owner, app)| (Arc::clone(owner), Arc::clone(app)));
        let result = match rooted {
            Some((owner, app)) => owner.handle_application_thread_death(&app, pid, start_seq, thread),
            None => match (self.owner.upgrade(), self.record.upgrade()) {
                (Some(owner), Some(app)) => owner.handle_application_thread_death(&app, pid, start_seq, thread),
                _ => Err(native_throwable_sdk::null_pointer_failure()),
            },
        };
        self.release_registration_root();
        result
    }
}

struct ApplicationAttachmentCleanup {
    death_link: Option<Arc<ApplicationDeathLink>>,
    publication_registration: Option<Box<dyn ProcessProviderPublicationRegistration>>,
}

impl ApplicationAttachmentCleanup {
    fn unlink(mut self) {
        // Invalidate publication before unlinking the superseded application-thread death link.
        self.publication_registration.take();
        if let Some(death_link) = self.death_link.take() {
            death_link.unlink();
        }
    }

    fn binder_died(mut self) {
        // This is already the matching Binder death callback. Dropping the recipient, rather than
        // issuing another unlink transaction, preserves ProcessList's existing death ordering.
        self.publication_registration.take();
        self.death_link.take();
    }
}

type AttachCommit = (
    ProcessAttachResult,
    Vec<ApplicationAttachmentCleanup>,
);
type AttachRejection = (
    AttachError,
    Vec<ApplicationAttachmentCleanup>,
);

struct IsolatedUidRange {
    next_app_id: u32,
    used: BTreeSet<u32>,
}

impl Default for IsolatedUidRange {
    fn default() -> Self {
        Self {
            next_app_id: FIRST_ISOLATED_APP_ID,
            used: BTreeSet::new(),
        }
    }
}

impl IsolatedUidRange {
    fn allocate(&mut self, user_id: u32) -> Option<u32> {
        let count = LAST_ISOLATED_APP_ID - FIRST_ISOLATED_APP_ID + 1;
        for _ in 0..count {
            if !(FIRST_ISOLATED_APP_ID..=LAST_ISOLATED_APP_ID).contains(&self.next_app_id) {
                self.next_app_id = FIRST_ISOLATED_APP_ID;
            }
            let app_id = self.next_app_id;
            self.next_app_id += 1;
            let uid = user_id.checked_mul(PER_USER_RANGE)?.checked_add(app_id)?;
            if self.used.insert(uid) {
                return Some(uid);
            }
        }
        None
    }

    fn free(&mut self, uid: u32) {
        self.used.remove(&uid);
    }
}

impl Default for ProcessListState {
    fn default() -> Self {
        Self::with_process_lock(Arc::new(parking_lot::ReentrantMutex::new(())))
    }
}

pub(crate) struct ProcessListState {
    records: ProcessRecordMap,
    pids: ProcessPidMap,
    pending_starts: BTreeMap<u64, ProcessKey>,
    // Original ProcessList.mDyingProcesses. Values retain the same killed record,
    // not a PID tombstone or the current mProcessNames replacement.
    dying_processes: BTreeMap<ProcessKey, ProcessServiceReference>,
    /// API-34 ActivityManagerService.mProcessesOnHold, retaining first-request insertion order.
    processes_on_hold: Vec<ProcessKey>,
    /// AMS.mPersistentStartingProcesses retains ProcessRecord identity, not a process-name key.
    persistent_starting_processes: Vec<Arc<ProcessRecordReference>>,
    /// Original ProcessList.mRemovedProcesses, retaining the complete same
    /// records after their name mapping is removed; not a list of process keys.
    // Same removed private row and canonical ProcessRecordReference. A local app
    // must retain the complete row across reentrant cleanup/list mutation.
    removed_processes: Vec<Arc<Mutex<ProcessRecord>>>,
    next_start_seq: u64,
    /// Android's `mLruProcesses`, ordered least-recently-used to most-recently-used.
    lru: Arc<ProcessLru>,
    /// First process in the activity/client-activity/treated-like-activity segment.
    lru_process_activity_start: usize,
    /// First process in the service segment. Android 14 leaves `hasService` disabled, so D03
    /// advances this together with the activity boundary for ordinary processes.
    lru_process_service_start: usize,
    lru_seq: u64,
    isolated_uids: IsolatedUidRange,
    isolated_uid_source: Option<Arc<dyn ProcessIsolatedUidSource>>,
    // Original ProcessList.mSdkSandboxes, populated at addProcessNameLocked and
    // removed with the same record. This is not inferred from incoming provider counts.
    sdk_sandboxes: BTreeMap<u32, Vec<ProcessServiceReference>>,
}

struct ProcessLruMovement {
    next_index: isize,
    next_activity_index: isize,
    lru_seq: u64,
    now: u64,
}

impl ProcessListState {
    // ProcessList.getNumForegroundServices: captured count, forward live LRU
    // objects, and each same PSR's forward live service membership.
    pub(crate) fn num_foreground_services(&self) -> (i32, i32) {
        let count = lock_unpoisoned(&self.lru.entries).len();
        let mut services = 0i32;
        let mut processes = 0i32;
        for index in 0..count {
            let app = Arc::clone(&lock_unpoisoned(&self.lru.entries)[index]);
            let count = lock_unpoisoned(&app.services).running_services.len();
            let mut foreground = 0i32;
            for index in 0..count {
                let service = Arc::clone(&lock_unpoisoned(&app.services).running_services[index]);
                if service.is_foreground() { foreground = foreground.wrapping_add(1); }
            }
            if foreground > 0 {
                services = services.wrapping_add(foreground);
                processes = processes.wrapping_add(1);
            }
        }
        (services, processes)
    }

    // Original getOrCreateProcessQueue's getProcessRecordLocked at queue
    // creation. Later attach receives the retained original record directly.
    pub(crate) fn receiver_record_for_broadcast_key(&self, key: &ProcessKey)
        -> Option<ProcessRecordReportReference> {
        self.records.get(key)
            .map(|record| ProcessRecordReportReference { record: Arc::clone(&record.thread) })
    }
    /// Converts an already selected record row to that exact retained allocation while
    /// the selecting AMS interval is still held. This is not a later PID/name resolution.
    pub(crate) fn retained_record_for_snapshot(&self, expected: &ProcessSnapshot)
        -> Option<ProcessServiceReference> {
        self.records.get(&expected.key).filter(|record|
            record.pid() == expected.pid && record.thread.start_seq() == expected.start_seq
                && record.application_thread() == expected.application_thread)
            .map(|record| ProcessServiceReference {
                record: ProcessRecordReportReference { record: Arc::clone(&record.thread) },
                window: Arc::clone(&record.window_process),
            })
    }

    #[allow(dead_code)] // Service death/timeout identity readers pair in the recovery cohort.
    pub(crate) fn has_same_service_record(&self, expected: &ProcessServiceReference) -> bool {
        self.records.get(expected.key()).map_or(false, |record|
            Arc::ptr_eq(&record.thread, &expected.record.record))
    }

    /// Original OomAdjuster writes mOptRecord under mProcLock before computing each live app.
    pub(crate) fn set_last_oom_adj_change_reason_if_running(&self, key: &ProcessKey, reason: i32) {
        let Some(record) = self.records.get(key) else { return; };
        if record.thread.is_killed_by_am() { return; }
        let mut fields = lock_unpoisoned(&record.thread.fields);
        if fields.thread.is_some() {
            fields.cached_optimizer.last_oom_adj_change_reason = reason;
        }
    }

    /// OomAdjuster's in-place service connection traversal, under the caller's existing
    /// AMS/process locks. The record map remains private to this ProcessList owner.
    pub(crate) fn set_pending_ui_clean_for(&self, key: &ProcessKey)
        -> Result<(), CallbackFailure> {
        if let Some(record) = self.records.get(key) {
            record.set_pending_ui_clean(true)?;
        }
        Ok(())
    }

    pub(crate) fn with_process_lock(process_lock: Arc<parking_lot::ReentrantMutex<()>>) -> Self {
        Self {
            records: ProcessRecordMap::new(Arc::clone(&process_lock)),
            pids: ProcessPidMap::default(), pending_starts: BTreeMap::new(), processes_on_hold: Vec::new(),
            persistent_starting_processes: Vec::new(),
            removed_processes: Vec::new(),
            dying_processes: BTreeMap::new(),
            next_start_seq: 0, lru: Arc::new(ProcessLru::new(process_lock)),
            lru_process_activity_start: 0, lru_process_service_start: 0, lru_seq: 0,
            isolated_uids: IsolatedUidRange::default(), isolated_uid_source: None,
            sdk_sandboxes: BTreeMap::new(),
        }
    }

    pub(crate) fn hosting_backup(&self, process: &ProcessSnapshot) -> bool {
        self.records
            .get(&process.key)
            .map(|record| {
                record.pid() == process.pid
                    && record.thread.start_seq() == process.start_seq
                    && record.hosting_backup
            })
            .unwrap_or(false)
    }

    fn allocate_isolated_uid(
        &mut self,
        user_id: u32,
        owner_uid: u32,
        exit_info: &AppExitInfoAuthority,
    ) -> Result<u32, ProcessStartError> {
        let source = self
            .isolated_uid_source
            .clone()
            .ok_or(ProcessStartError::IsolatedUidSourceUnavailable)?;
        let uid = self
            .isolated_uids
            .allocate(user_id)
            .ok_or(ProcessStartError::IsolatedUidExhausted(user_id))?;
        exit_info.add_isolated_uid(uid, owner_uid);
        if let Err(message) = source.isolated_uid_mapped(uid, owner_uid) {
            self.isolated_uids.free(uid);
            return Err(ProcessStartError::IsolatedUidMapping(message));
        }
        Ok(uid)
    }

    fn release_isolated_uid(&mut self, uid: u32) {
        if !self.isolated_uids.used.contains(&uid) {
            return;
        }
        self.isolated_uid_source
            .as_ref()
            .expect("allocated isolated UID lost its Package projection")
            .isolated_uid_unmapped(uid);
        self.isolated_uids.free(uid);
    }

    fn map_pid(
        &mut self,
        pid: i32,
        record: Arc<ProcessRecordReference>,
        denied_permissions: &[String],
        permissions: &dyn ProcessPermissionProjection,
    ) -> Option<ProcessKey> {
        // AMS.addPidLocked: PID publication, then the independent sActiveProcessInfoSelfLocked.
        // Never merge the original PID and permission-state monitors.
        record.set_pid(pid);
        let previous = self.pids.insert(pid, record);
        permissions.process_mapped(pid, denied_permissions);
        previous
    }

    fn unmap_pid(
        &mut self,
        pid: i32,
        permissions: &dyn ProcessPermissionProjection,
    ) -> Option<ProcessKey> {
        let removed = self.pids.remove(&pid);
        if removed.is_some() {
            // Original removePidLocked releases the PID monitor before updating permission state.
            permissions.process_unmapped(pid);
        }
        removed
    }

    pub(crate) fn snapshot(&self, key: &ProcessKey) -> Option<ProcessSnapshot> {
        self.records.get(key).map(ProcessRecord::snapshot)
    }

    /// Shared-lock validation used only by ActiveServices at AppErrors' managed-crash boundary.
    /// `getThread() != null` remains the source acceptance condition; do not add the unrelated
    /// full-attachment/component-readiness predicate used by ordinary service callbacks.
    #[cfg(not(target_os = "android"))]
    pub(crate) fn managed_crash_snapshot(
        &self,
        receipt: &ProcessListManagedCrashReceipt,
    ) -> Option<ProcessSnapshot> {
        let record = self.records.get(&receipt.process().key)?;
        managed_crash_receipt_matches_current_record(record, receipt).then(|| record.snapshot())
    }

    /// Mirrors `ProcessList.getSharedIsolatedProcess`: shared isolated processes are scoped by
    /// their effective process name, owning application UID, and owning package. The record may
    /// still be waiting for attach; ActiveServices must reuse that same isolation host too.
    pub(crate) fn shared_isolated_snapshot(
        &self,
        process_name: &str,
        package_uid: u32,
        package_name: &str,
    ) -> Option<ProcessSnapshot> {
        self.records
            .values()
            .find(|record| {
                record.spec.isolated
                    && !record.spec.sdk_sandbox
                    && record.spec.key.process_name == process_name
                    && record.spec.package_uid == package_uid
                    && record.spec.package_name == package_name
            })
            .map(ProcessRecord::snapshot)
    }

    pub(crate) fn snapshot_for_pid(&self, pid: i32) -> Option<ProcessSnapshot> {
        let key = self.pids.key(&pid)?;
        self.records.get(&key).map(ProcessRecord::snapshot)
    }

    /// Returns a fresh snapshot only when `expected` still names the attached ProcessRecord
    /// generation that owns a receiver timeout. This is deliberately narrower than a PID lookup:
    /// the raw `/proc` read occurs outside the AMS lock and therefore must be rejected if a
    /// process exits, reattaches, or loses its PID mapping while it is in flight.
    fn cpu_delay_snapshot_if_current(&self, expected: &ProcessSnapshot) -> Option<ProcessSnapshot> {
        if expected.pid <= 0 || !expected.attached || expected.application_thread.is_none() {
            return None;
        }
        if self.pids.key(&expected.pid).as_ref() != Some(&expected.key) {
            return None;
        }
        let record = self.records.get(&expected.key)?;
        if record.pid() != expected.pid
            || record.thread.start_seq() != expected.start_seq
            || !record.attached
            || record.thread.is_killed_by_am()
            || record.application_thread() != expected.application_thread
        {
            return None;
        }
        Some(record.snapshot())
    }

    pub(crate) fn snapshots(&self) -> Vec<ProcessSnapshot> {
        self.records.values().map(ProcessRecord::snapshot).collect()
    }

    pub(crate) fn lru_snapshots(&self) -> Vec<ProcessSnapshot> {
        lock_unpoisoned(&self.lru.entries)
            .iter()
            .filter_map(|entry| {
                self.records
                    .get(&entry.key)
                    .filter(|record| !record.thread.is_killed_by_am())
                    .map(ProcessRecord::snapshot)
            })
            .collect()
    }

    pub(crate) fn lru_size(&self) -> usize {
        lock_unpoisoned(&self.lru.entries).len()
    }

    pub(crate) fn last_activity_uptime_millis(&self, key: &ProcessKey) -> Option<u64> {
        self.records
            .get(key)
            .map(|record| record.lru_fields.0.last_activity_uptime_millis.load(Ordering::Relaxed))
    }

    pub(crate) fn package_uid(&self, key: &ProcessKey) -> Option<u32> {
        self.records.get(key).map(|record| record.spec.package_uid)
    }

    /// Returns only live exact client generations from ProcessProviderRecord. ProviderMap owns
    /// connection identity/refcounts; this is its ProcessRecord projection for OomAdjuster.
    pub(crate) fn content_provider_oom_facts(
        &self,
        provider: &ProcessKey,
    ) -> ContentProviderOomFacts {
        let Some(record) = self.records.get(provider) else {
            return ContentProviderOomFacts::default();
        };
        let clients = record
            .providers
            .oom_clients
            .keys()
            .filter_map(|generation| {
                self.records.get(&generation.key).and_then(|client| {
                    (client.pid() == generation.pid
                        && client.thread.start_seq() == generation.start_seq
                        && client.attached
                        && client.application_thread().is_some())
                    .then(|| client.snapshot())
                })
            })
            .collect();
        ContentProviderOomFacts {
            clients,
            external_handles: record.providers.external_oom_handles,
            last_provider_time_uptime_millis: record.thread.last_provider_time_uptime_millis.load(Ordering::Relaxed),
        }
    }

    pub(crate) fn mark_killed_by_am_if_current(&mut self, expected: &ProcessSnapshot) -> bool {
        let Some(record) = self.records.get_mut(&expected.key) else {
            return false;
        };
        if record.thread.is_killed_by_am()
            || record.pid() != expected.pid
            || record.thread.start_seq() != expected.start_seq
            || record.application_thread() != expected.application_thread
        {
            return false;
        }
        record.thread.reset_freezer_state_for_kill();
        record.thread.set_killed_by_am(true);
        true
    }

    /// D03 form of `ProcessList.updateLruProcessLSP`: without D04 activity facts and with
    /// Android 14's `hasService = false`, a touched process moves to the newest end.
    pub(crate) fn touch_lru_process(&mut self, key: &ProcessKey) -> bool {
        self.update_lru_process(key, false, false, None, &[])
    }

    pub(crate) fn update_lru_process(
        &mut self,
        key: &ProcessKey,
        activity_change: bool,
        treated_like_activity: bool,
        client: Option<&ProcessKey>,
        dependencies: &[ProcessServiceReference],
    ) -> bool {
        let Some(movement) = self.update_lru_process_position(key, activity_change,
            treated_like_activity, client) else { return false; };
        self.update_lru_dependencies(dependencies, movement);
        true
    }

    fn update_lru_process_position(&mut self, key: &ProcessKey,
        activity_change: bool, treated_like_activity: bool, client: Option<&ProcessKey>)
        -> Option<ProcessLruMovement> {
        let app = Arc::clone(&self.records.get(key)?.thread);
        let client = client.and_then(|key| self.records.get(key))
            .map(|record| Arc::clone(&record.thread));
        self.update_lru_record_position(&app, activity_change, treated_like_activity, client.as_ref())
    }

    // Original callers retain ProcessRecord across synchronous callbacks. Its
    // presence in the name map is not a precondition for updating this object.
    pub(crate) fn update_lru_service_record(&mut self, app: &ProcessServiceReference,
        activity_change: bool, client: Option<&ProcessServiceReference>,
        dependencies: &[ProcessServiceReference]) -> bool {
        let Some(movement) = self.update_lru_record_position(&app.record.record,
            activity_change, false, client.map(|client| &client.record.record)) else { return false; };
        self.update_lru_dependencies(dependencies, movement);
        true
    }

    fn update_lru_record_position(&mut self, source: &Arc<ProcessRecordReference>,
        activity_change: bool, treated_like_activity: bool,
        client: Option<&Arc<ProcessRecordReference>>) -> Option<ProcessLruMovement> {
        let app = Arc::clone(source);
        let (has_clients, treated, _, _) = app.service_lru_fields();
        let has_activity = app.has_activities_or_recent_tasks() || has_clients
            || treated || treated_like_activity;
        if !activity_change && has_activity { return None; }
        if app.pid() == 0 && !app.pending_start() { return None; }
        let persistent = app.is_persistent();
        let lru = self.lru.clone();
        let _process = lru.process_lock.lock();
        self.lru_seq = self.lru_seq.wrapping_add(1);
        let now = uptime_millis();
        app.last_activity_uptime_millis.store(now, Ordering::Relaxed);
        let mut entries = lock_unpoisoned(&lru.entries);
        if has_activity && entries.last().map_or(false, |entry| Arc::ptr_eq(entry, &app)) {
            return None;
        }
        if !has_activity && self.lru_process_service_start > 0
            && Arc::ptr_eq(&entries[self.lru_process_service_start - 1], &app) {
            return None;
        }
        let old_index = entries.iter().rposition(|entry| Arc::ptr_eq(entry, &app));
        if persistent && old_index.is_some() { return None; }
        if let Some(index) = old_index {
            if index < self.lru_process_activity_start { self.lru_process_activity_start -= 1; }
            if index < self.lru_process_service_start { self.lru_process_service_start -= 1; }
            entries.remove(index);
        }
        let next_index;
        let mut next_activity_index = -1;
        if has_activity {
            let length = entries.len();
            next_index = self.lru_process_service_start as isize;
            if !app.has_activities_or_recent_tasks() && !app.service_lru_fields().1
                && self.lru_process_activity_start < length.saturating_sub(1) {
                let mut position = length - 1;
                while position > self.lru_process_activity_start {
                    if entries[position].application_uid == app.application_uid { break; }
                    position -= 1;
                }
                entries.insert(position, Arc::clone(&app));
                let end = position.saturating_sub(1).max(self.lru_process_activity_start);
                next_activity_index = end as isize;
                Self::update_client_activities_ordering(&mut entries, &app, position,
                    self.lru_process_activity_start, end as isize);
            } else {
                entries.push(Arc::clone(&app));
                next_activity_index = entries.len() as isize - 1;
            }
        } else {
            let mut index = self.lru_process_service_start;
            if let Some(client) = client {
                let mut client_index = entries.iter().rposition(|entry| Arc::ptr_eq(entry, client))
                    .map_or(-1, |index| index as isize);
                let old_index = old_index.map_or(-1, |index| index as isize);
                if client_index <= old_index { client_index = old_index; }
                if client_index >= 0 { index = index.min(client_index as usize); }
            }
            entries.insert(index, Arc::clone(&app));
            next_index = index as isize - 1;
            self.lru_process_activity_start += 1;
            self.lru_process_service_start += 1;
            if index > 1 {
                Self::update_client_activities_ordering(&mut entries, &app,
                    self.lru_process_service_start - 1, 0, index as isize - 1);
            }
        }
        app.lru_seq.store(self.lru_seq, Ordering::Relaxed);
        drop(entries);
        Some(ProcessLruMovement { next_index, next_activity_index, lru_seq: self.lru_seq, now })
    }

    // ProcessList.updateClientActivitiesOrderingLSP, over the same mLruProcesses objects.
    fn update_client_activities_ordering(entries: &mut Vec<Arc<ProcessRecordReference>>,
        app: &Arc<ProcessRecordReference>, top: usize, bottom: usize, mut end: isize) {
        let (clients, treated, group, importance) = app.service_lru_fields();
        if app.has_activities_or_recent_tasks() || treated || !clients { return; }
        let uid = app.application_uid;
        if group > 0 {
            let mut end_importance = importance;
            let mut index = end;
            while index >= bottom as isize {
                let sub = Arc::clone(&entries[index as usize]);
                let (_, _, sub_group, sub_importance) = sub.service_lru_fields();
                if sub.application_uid == uid && sub_group == group {
                    if index == end && sub_importance >= end_importance {
                        end -= 1;
                        end_importance = sub_importance;
                    } else {
                        let mut moved = false;
                        let mut position = top as isize;
                        while position > end {
                            if sub_importance <= entries[position as usize].service_lru_fields().3 {
                                entries.remove(index as usize);
                                entries.insert(position as usize, Arc::clone(&sub));
                                moved = true;
                                end -= 1;
                                break;
                            }
                            position -= 1;
                        }
                        if !moved {
                            entries.remove(index as usize);
                            entries.insert(end as usize, sub);
                            end -= 1;
                            end_importance = sub_importance;
                        }
                    }
                }
                index -= 1;
            }
        }
        let mut index = end;
        while index >= bottom as isize {
            let mut sub = Arc::clone(&entries[index as usize]);
            // Original Java keeps this subPsr while the inner loop advances subProc.
            let (sub_clients, sub_treated, sub_group, _) = sub.service_lru_fields();
            if sub.application_uid != uid {
                if index < end {
                    let mut has_activity = false;
                    let mut connection_uid = 0;
                    let mut connection_group = 0;
                    while index >= bottom as isize {
                        entries.remove(index as usize);
                        entries.insert(end as usize, sub);
                        index -= 1;
                        if index < bottom as isize { break; }
                        sub = Arc::clone(&entries[index as usize]);
                        if sub.has_activities_or_recent_tasks() || sub_treated {
                            if has_activity { break; }
                            has_activity = true;
                        } else if sub_clients {
                            if has_activity {
                                if connection_uid == 0 || connection_uid != sub.application_uid
                                    || connection_group == 0 || connection_group != sub_group {
                                    break;
                                }
                            } else {
                                has_activity = true;
                                connection_uid = sub.application_uid;
                                connection_group = sub_group;
                            }
                        }
                        end -= 1;
                    }
                }
                end -= 1;
                while end >= bottom as isize {
                    if entries[end as usize].application_uid == uid { break; }
                    end -= 1;
                }
                if end >= bottom as isize {
                    let group = entries[end as usize].service_lru_fields().2;
                    end -= 1;
                    while end >= bottom as isize {
                        let next = &entries[end as usize];
                        if next.application_uid != uid || next.service_lru_fields().2 != group {
                            break;
                        }
                        end -= 1;
                    }
                }
                index = end;
            } else {
                index -= 1;
            }
        }
    }

    fn update_lru_dependencies(
        &mut self,
        dependencies: &[ProcessServiceReference],
        movement: ProcessLruMovement,
    ) {
        let ProcessLruMovement { mut next_index, mut next_activity_index, lru_seq, now } = movement;
        for dependency in dependencies {
            let clients = dependency.has_client_activities();
            if clients {
                if next_activity_index >= 0 {
                    if let Some(index) = self.update_lru_dependency(dependency,
                        next_activity_index, lru_seq, now) { next_activity_index = index; }
                }
            } else if let Some(index) = self.update_lru_dependency(dependency,
                next_index, lru_seq, now) {
                next_index = index;
            }
        }
    }

    fn update_lru_dependency(
        &mut self,
        dependency: &ProcessServiceReference,
        mut index: isize,
        lru_seq: u64,
        now: u64,
    ) -> Option<isize> {
        let lru = self.lru.clone();
        let _process = lru.process_lock.lock();
        let mut entries = lock_unpoisoned(&lru.entries);
        let record = &dependency.record.record;
        if dependency.is_persistent() || record.lru_seq.load(Ordering::Relaxed) == lru_seq {
            return Some(index);
        }
        record.last_activity_uptime_millis.store(now, Ordering::Relaxed);
        if dependency.has_activities_or_recent_tasks() {
            return Some(index);
        }
        let Some(lru_index) = entries
            .iter()
            .rposition(|candidate| Arc::ptr_eq(candidate, record))
        else {
            // The actual typed caller logs Slog.wtf after ending this Rust data borrow,
            // while retaining the original AMS/mProcLock monitors and dependency object.
            return None;
        };
        if lru_index as isize >= index {
            return Some(index);
        }
        if lru_index >= self.lru_process_activity_start
            && index < self.lru_process_activity_start as isize
        {
            return Some(index);
        }
        entries.remove(lru_index);
        if index > 0 {
            index -= 1;
        }
        entries.insert(index as usize, Arc::clone(record));
        record.lru_seq.store(lru_seq, Ordering::Relaxed);
        Some(index)
    }

    fn remove_lru_process(&mut self, key: &ProcessKey) {
        let lru = self.lru.clone();
        let _process = lru.process_lock.lock();
        let mut entries = lock_unpoisoned(&lru.entries);
        if let Some(index) = entries
            .iter()
            .rposition(|candidate| &candidate.key == key)
        {
            if index < self.lru_process_activity_start {
                self.lru_process_activity_start -= 1;
            }
            if index < self.lru_process_service_start {
                self.lru_process_service_start -= 1;
            }
            entries.remove(index);
        }
    }

    fn remove_lru_record(&mut self, app: &Arc<ProcessRecordReference>) {
        let lru = self.lru.clone();
        let _process = lru.process_lock.lock();
        let removed = {
            let mut entries = lock_unpoisoned(&lru.entries);
            entries.iter().rposition(|candidate| Arc::ptr_eq(candidate, app)).map(|index| {
                if index < self.lru_process_activity_start { self.lru_process_activity_start -= 1; }
                if index < self.lru_process_service_start { self.lru_process_service_start -= 1; }
                entries.remove(index)
            })
        };
        drop(removed);
    }

    fn remove_record(&mut self, key: &ProcessKey) -> Option<ProcessRecord> {
        self.remove_lru_process(key);
        self.processes_on_hold.retain(|candidate| candidate != key);
        let record = self.records.remove(key)?;
        if record.spec.isolated {
            self.release_isolated_uid(record.spec.start_uid);
        }
        Some(record)
    }

    pub(crate) fn update_process_state_if_current(
        &mut self,
        expected: &ProcessSnapshot,
        update: impl FnOnce(&mut ProcessStateSnapshot),
    ) -> Option<ProcessSnapshot> {
        let record = self.records.get_mut(&expected.key)?;
        if record.pid() != expected.pid
            || record.thread.start_seq() != expected.start_seq
            || record.application_thread() != expected.application_thread
        {
            return None;
        }
        let mut state = record.process_state.snapshot(&record.thread);
        update(&mut state);
        record.process_state = ProcessStateRecord::from_snapshot(&record.thread, state);
        Some(record.snapshot())
    }

    /// ProcessStateRecord.setReportedProcState writes AMS's field before entering the same WPC.
    /// Return that retained controller so the caller can end the Rust data borrow before calling
    /// it, without dropping the original AMS/mProcLock monitors.
    pub(crate) fn set_reported_proc_state_if_current(
        &mut self,
        expected: &ProcessSnapshot,
        state: i32,
    ) -> Option<Arc<dyn ProcessWindowController>> {
        let record = self.records.get_mut(&expected.key)?;
        if record.pid() != expected.pid
            || record.thread.start_seq() != expected.start_seq
            || record.application_thread() != expected.application_thread
        {
            return None;
        }
        record.process_state.update(|fields| fields.reported_proc_state = state);
        Some(Arc::clone(&record.window_process))
    }

    pub(crate) fn add_or_update_background_start_privileges(
        &mut self,
        key: &ProcessKey,
        entity: BackgroundStartPrivilegeEntity,
        privileges: BackgroundStartPrivileges,
    ) -> bool {
        if !privileges.allows_any() {
            return false;
        }
        let Some(process) = self.records.get_mut(key) else {
            return false;
        };
        let retired = lock_unpoisoned(&process.thread.fields)
            .background_start_privileges
            .insert(entity, privileges);
        drop(retired);
        true
    }

    pub(crate) fn remove_background_start_privileges(
        &mut self,
        key: &ProcessKey,
        entity: BackgroundStartPrivilegeEntity,
    ) -> bool {
        let Some(process) = self.records.get(key) else { return false; };
        let removed = lock_unpoisoned(&process.thread.fields)
            .background_start_privileges.remove_entry(&entity);
        let changed = removed.is_some();
        drop(removed);
        changed
    }
}

struct StartWork {
    request: ProcessSpawnRequest,
    app: ProcessServiceReference,
    // Original ProcStartHandler Runnable captures this ProcessList and the same app.
    // This outward message root is never stored back in the resident Handler field.
    _process_list: Arc<ProcessListInner>,
}

// Original handleProcessStart's SECOND Runnable. Its resident capture deliberately
// excludes a strong ProcessList backedge; outward messages retain that original owner.
struct SuccessorStart {
    request: ProcessSpawnRequest,
    app: ProcessServiceReference,
}

struct PredecessorEvent {
    app: ProcessServiceReference,
    is_kill_timeout: bool,
    _process_list: Arc<ProcessListInner>,
}

#[derive(Clone)]
struct StartTimeout {
    key: ProcessKey,
    start_uid: u32,
    start_seq: u64,
    pid: i32,
}

pub(crate) struct ProcessListInner {
    #[cfg(target_os = "android")]
    pub(crate) oom_levels: Arc<Mutex<super::process_oom::OomLevels>>,
    // Original ProcessList.mProcStateSeqCounter, shared by full and target OOM updates.
    proc_state_sequence: AtomicI64,
    process_changes: process_changes::ProcessChanges,
    state: SharedActivityManagerState,
    pids: ProcessPidMap,
    lru: Arc<ProcessLru>,
    process_names: Arc<ProcessNames>,
    spawner: Arc<dyn ProcessSpawner>,
    start_events: Mutex<Option<TypedHandler<Arc<StartWork>>>>,
    predecessor_events: Mutex<Option<TypedHandler<Arc<PredecessorEvent>>>>,
    process_kill_timeout_source: Mutex<Option<Weak<dyn ProcessKillTimeoutSource>>>,
    timeout_events: Mutex<Option<TypedHandler<StartTimeout>>>,
    start_timeout_millis: u64,
    wrapper_start_timeout_millis: u64,
    lifecycle_hooks: Mutex<Option<Arc<dyn ProcessLifecycleHooks>>>,
    activity_task: Mutex<Option<ActivityTaskProcessBinding>>,
    uid_state: Mutex<Option<Arc<UidStateAuthority>>>,
    uid_effects: Mutex<Option<(Arc<dyn ProcessUidBatteryEffects>,
        Arc<dyn ProcessUidAppOpsEffects>)>>,
    uid_allowlists: Mutex<Option<(ActivityManagerDeviceIdleAuthority, PendingTempAllowlists)>>,
    compat: Mutex<Option<Arc<dyn ProcessCompatSource>>>,
    storage: Mutex<Option<Arc<dyn ProcessStorageSource>>>,
    kernel: Mutex<Option<Arc<dyn ProcessKernelSource>>>,
    permission_projection: Mutex<Option<Arc<dyn ProcessPermissionProjection>>>,
    package: Mutex<Option<Arc<dyn ProcessPackageVisibilitySource>>>,
    package_startability: Mutex<Option<Arc<dyn ProcessPackageStartabilitySource>>>,
    start_failure_cleanup: Mutex<Option<Weak<dyn ProcessStartFailureCleanup>>>,
    // Original ProcessList.mService.mServices inward member reference. AMS owns
    // the strong ActiveServices root; this is not a second AppStateTracker cache.
    active_services: Mutex<Option<Weak<super::services::ActiveServicesInner>>>,
    // Original mAppsInBackgroundRestricted ArraySet, retaining the same records
    // in signed identity-hash order (equal hashes retain their insertion order).
    apps_in_background_restricted: Mutex<Vec<ProcessServiceReference>>,
    app_exit_info: Mutex<Option<Arc<dyn AppExitInfoSink>>>,
    /// Concrete AppExitInfoTracker authority for ProcessList's zygote unsolicited-message path.
    /// The generic sink above remains only for existing kill producers and local test fixtures;
    /// SIGCHLD must never be delivered through a replaceable trait implementation.
    app_exit_info_authority: Mutex<Option<AppExitInfoAuthority>>,
    #[cfg(target_os="android")]
    error_dialog_handler: Mutex<Option<Handler>>,
    cpu_profiler: Mutex<Option<Weak<super::app_profiler::AppProfiler>>>,
    diagnostics: Mutex<Vec<ProcessDiagnostic>>,
}

impl ProcessListInner {
    fn run_start_runnable(self: &Arc<Self>, request: &ProcessSpawnRequest,
        app: &ProcessServiceReference) -> Result<(), CallbackFailure> {
            let result = self.prepare_background_restriction_for_start(app)
                .map_err(ProcessStartError::SpawnFailed)
                .and_then(|_| self.spawner.spawn(request)).and_then(|result|
                self.handle_spawn_result(request, result).map_err(ProcessStartError::SpawnFailed));
            if let Err(error) = result {
                if !error.caught_by_start_runtime_exception() {
                    return Err(error.into_callback_failure());
                }
                let _owner = self.state.lock_owner();
                self.log_start_failure(app, &error)?;
                self.state.lock().processes.pending_starts.remove(&request.start_seq);
                app.record.record.set_pending_start(false);
                self.force_stop_start_failure(app)?;
            }
        Ok(())
    }

    fn wait_for_predecessor(self: &Arc<Self>, predecessor: &ProcessServiceReference,
        start: Arc<SuccessorStart>) -> Result<(), CallbackFailure> {
        if lock_unpoisoned(&predecessor.record.record.successor_start).is_some() {
            native_framework::native_log_wtf::wtf_message(
                native_framework::native_log_wtf::SYSTEM, "ActivityManager",
                &format!("We've been watching for the death of {}", predecessor.original_description()))
                .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            return Ok(());
        }
        *lock_unpoisoned(&predecessor.record.record.successor_start) = Some(start);
        let constants = lock_unpoisoned(&self.process_kill_timeout_source)
            .as_ref().and_then(Weak::upgrade).ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "ProcessList lost its original kill-timeout Constants source")))?;
        self.send_predecessor_message(predecessor, true,
            constants.process_kill_timeout_millis().max(0) as u64)
    }

    fn send_predecessor_message(self: &Arc<Self>, app: &ProcessServiceReference,
        is_kill_timeout: bool, delay: u64) -> Result<(), CallbackFailure> {
        let handler = lock_unpoisoned(&self.predecessor_events).clone().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "ProcessList ProcStartHandler is unavailable")))?;
        let event = Arc::new(PredecessorEvent { app: app.clone(), is_kill_timeout,
            _process_list: Arc::clone(self) });
        // The source remains with the original Message until recycle, including failure.
        let owned = unsafe { native_framework::native_handler_runtime_owner::handler_with_source_lease(
            handler.handler().clone().into_owned_native_handle(),
            native_framework::native_application_abi::SourceLease::Rust(event.clone())) };
        let handler = unsafe { Handler::from_owned_native_handle(owned) }
            .typed(Arc::new(PredecessorDispatcher { inner: Arc::downgrade(self) }));
        match handler.send_delayed(event, delay, MessageOptions {
            what: if is_kill_timeout { 2 } else { 1 },
            object_token: Some(app.record.record.message_object_token), ..MessageOptions::default()
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    fn handle_preceding_app_died(self: &Arc<Self>, app: &ProcessServiceReference)
        -> Result<bool, CallbackFailure> {
        let successor = lock_unpoisoned(&app.record.record.successor).clone();
        let Some(successor) = successor else { return Ok(true); };
        if app.is_persistent() && !app.record.is_removed() {
            let mut global = self.state.lock();
            if !global.processes.persistent_starting_processes.iter().any(|pending|
                Arc::ptr_eq(pending, &successor.record.record)) {
                global.processes.persistent_starting_processes.push(Arc::clone(&successor.record.record));
            }
        }
        let old_predecessor = lock_unpoisoned(&successor.record.record.predecessor).take();
        let old_successor = lock_unpoisoned(&app.record.record.successor).take();
        drop((old_predecessor, old_successor));
        if let Some(handler) = lock_unpoisoned(&self.predecessor_events).clone() {
            handler.handler().remove_messages_with_token(2, Some(app.record.record.message_object_token))
                .map_err(CallbackFailure::new)?;
        }
        self.send_predecessor_message(app, false, 0)?;
        Ok(false)
    }

    fn clear_waiting_predecessor(&self, app: &ProcessServiceReference) {
        let predecessor = lock_unpoisoned(&app.record.record.predecessor)
            .as_ref().map(ProcessServiceBinding::retain);
        if let Some(predecessor) = predecessor {
            let successor = lock_unpoisoned(&predecessor.record.record.successor).take();
            let start = lock_unpoisoned(&predecessor.record.record.successor_start).take();
            let previous = lock_unpoisoned(&app.record.record.predecessor).take();
            drop((successor, start, previous));
        }
    }

    fn handle_predecessor_kill_timeout(self: &Arc<Self>, predecessor: &ProcessServiceReference)
        -> Result<(), CallbackFailure> {
        let _owner = self.state.lock_owner();
        let successor = lock_unpoisoned(&predecessor.record.record.successor).clone();
        let Some(successor) = successor else { return Ok(()); };
        native_framework::native_log_wtf::wtf_message(
            native_framework::native_log_wtf::SYSTEM, "ActivityManager",
            &format!("{} {} refused to die while trying to launch {}, cancelling the process start",
                predecessor.original_description(),
                predecessor.record.record.dying_pid.load(Ordering::Relaxed),
                successor.original_description()))
            .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
        let start = lock_unpoisoned(&predecessor.record.record.successor_start).take();
        let previous_successor = lock_unpoisoned(&predecessor.record.record.successor).take();
        let previous_predecessor = lock_unpoisoned(&successor.record.record.predecessor).take();
        drop((start, previous_successor, previous_predecessor));
        let _process = successor.record.record.process_lock.lock();
        let mut removed = None;
        let result = {
            let mut global = self.state.lock();
            self.remove_process_name_retaining_locked(&mut global.processes, successor.key(), &mut removed)
        };
        result.map_err(ProcessStartError::into_callback_failure)?;
        self.activity_task_internal().map_err(ProcessStartError::into_callback_failure)?
            .clear_heavy_weight_process_if_equals(&successor.window.handle())?;
        let hooks = self.lifecycle_hooks().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "ProcessList kill-timeout lifecycle owners are unavailable")))?;
        // Original AMS statements are CPH -> Services -> Broadcast. The
        // preexisting hook registration order is not that execution order.
        for phase in [ProcessStartTimeoutPhase::Providers, ProcessStartTimeoutPhase::Services,
            ProcessStartTimeoutPhase::Broadcast] {
            let action = {
                let mut global = self.state.lock();
                hooks.process_start_timed_out_locked(&mut global,
                    ProcessStartTimeoutTarget::PredecessorSuccessor(&successor, phase))
            };
            if let Some(action) = action { action()?; }
        }
        Ok(())
    }

    fn add_background_restricted_record(&self, app: &ProcessServiceReference) {
        let mut apps = lock_unpoisoned(&self.apps_in_background_restricted);
        if apps.iter().any(|current| current == app) { return; }
        let hash = app.service_identity_hash();
        let index = apps.iter().position(|current|
            current.service_identity_hash() > hash).unwrap_or(apps.len());
        apps.insert(index, app.clone());
    }

    fn remove_background_restricted_record(&self, app: &Arc<ProcessRecordReference>) {
        let removed = {
            let mut apps = lock_unpoisoned(&self.apps_in_background_restricted);
            apps.iter().position(|current| Arc::ptr_eq(&current.record.record, app))
                .map(|index| apps.remove(index))
        };
        drop(removed);
    }

    // The AppStateTracker query occurs in original startProcess, immediately
    // before the Zygote owner call. A real absent mServices tracker changes no field.
    fn prepare_background_restriction_for_start(&self, app: &ProcessServiceReference)
        -> Result<(), CallbackFailure> {
        let services = lock_unpoisoned(&self.active_services).as_ref()
            .and_then(Weak::upgrade).ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "ProcessList lost its original AMS ActiveServices member root")))?;
        if let Some(tracker) = services.cached_app_state_tracker_for_process_start() {
            let info = app.record.record.creation();
            let restricted = tracker.is_app_background_restricted(
                info.package_uid as i32, &info.package_name);
            if restricted {
                let _ams = self.state.lock_owner();
                self.add_background_restricted_record(app);
            }
            app.set_background_restricted(restricted);
        }
        Ok(())
    }

    fn log_start_failure(&self, app: &ProcessServiceReference, error: &ProcessStartError)
        -> Result<(), CallbackFailure> {
        let failure = error.start_try_failure().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "start-process catch has no original producer exception")))?;
        let readout = native_framework::native_throwable_sdk::borrowed_readout(failure)
            .ok_or_else(|| failure.clone())?;
        unsafe { native_framework::native_log_output::write_exception_utf16(
            native_framework::native_log_output::SYSTEM, 6,
            &"ActivityManager".to_utf16_vec(),
            &format!("Failure starting process {}", app.record.record.key.process_name)
                .to_utf16_vec(),
            readout) }
            .map(|_| ())
            .map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)
    }

    fn force_stop_start_failure(&self, app: &ProcessServiceReference)
        -> Result<(), CallbackFailure> {
        let cleanup = lock_unpoisoned(&self.start_failure_cleanup).as_ref()
            .and_then(Weak::upgrade).ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "AMS start-process forceStop endpoint is not attached")))?;
        let info = app.record.record.creation();
        cleanup.force_stop_after_start_failure(&info.package_name,
            app.record.record.key.uid % PER_USER_RANGE, info.user_id)
    }

    #[cfg(target_os="android")]
    fn clear_record_error_dialogs(&self,record:&Arc<ProcessRecordReference>)->Result<(),CallbackFailure>{
        let handler=lock_unpoisoned(&self.error_dialog_handler).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        record.error_dialogs.clear_all_error_dialogs(&handler)
    }
    fn app_profiler(&self) -> Option<Arc<super::app_profiler::AppProfiler>> {
        lock_unpoisoned(&self.cpu_profiler).as_ref().and_then(Weak::upgrade)
    }
    /// ProcessRecord.killLocked's selected REASON_OTHER/SUBREASON_KILL_PID overload.
    /// The queued receiver is the actual retained record, even after PID/name removal.
    fn kill_surface_candidate_locked(&self, record: &Arc<ProcessRecordReference>, reason: &str)
        -> Result<(), CallbackFailure> {
        self.kill_other_record_locked(record, reason, reason, 12)
    }

    // Original OTHER overload shared by the real retained OOM and killPids consumers.
    // Killing does not synchronously remove the record or run appDiedLocked.
    fn kill_other_record_locked(&self, record: &Arc<ProcessRecordReference>,
        reason: &str, description: &str, subreason: i32) -> Result<(), CallbackFailure> {
        self.kill_record_locked(record, reason, description, subreason, false)
    }

    fn kill_record_locked(&self, record: &Arc<ProcessRecordReference>,
        reason: &str, description: &str, subreason: i32, remove_task: bool) -> Result<(), CallbackFailure> {
        self.kill_classified_record_locked(record, reason, &description.to_utf16_vec(), subreason,
            if remove_task { ProcessKillClassification::RemoveTask } else { ProcessKillClassification::Other })
    }

    fn kill_classified_record_locked(&self, record: &Arc<ProcessRecordReference>,
        reason: &str, description: &[u16], subreason: i32,
        classification: ProcessKillClassification) -> Result<(), CallbackFailure> {
        if record.is_killed_by_am() { return Ok(()); }
        native_framework::native_trace_client::trace_begin(
            native_framework::native_trace_client::TAG_ACTIVITY_MANAGER, Some("kill"));
        // Original ProcessRecord.killLocked adds the same annotation for ALL
        // REASON_ANR routes, after the killed guard/Trace begin and before logging.
        let annotation=if matches!(classification,ProcessKillClassification::Anr) {
            lock_unpoisoned(&record.error_state).anr_annotation.clone()
        } else {None};
        let annotated=annotation.map(|annotation|{
            let mut text=description.to_vec();text.extend(": ".encode_utf16());
            text.extend_from_slice(&annotation);text
        });
        let description=annotated.as_deref().unwrap_or(description);
        let info = record.creation();
        let pid = record.pid();
        let adjustment = lock_unpoisoned(&record.process_state).set_adj;
        let short = process_short_name_fields(pid, info.package_uid, record.key.uid,
            info.user_id, &record.key.process_name);
        self.state.report_uid_info_message_locked(
            format!("Killing {short} (adj {adjustment}): {reason}"), info.package_uid as i32)?;
        {
            // ProcessRecord.killLocked changes exactly these two optimizer fields.
            let mut fields = lock_unpoisoned(&record.fields);
            fields.cached_optimizer.pending_freeze = false;
            fields.cached_optimizer.frozen = false;
        }
        if record.pid() > 0 {
            if !record.isolated && record.death_link().is_some() {
                let dying = ProcessRecordReportReference { record: Arc::clone(record) }
                    .retained_service_reference()?;
                let previous = self.state.lock().processes.dying_processes
                    .insert(record.key.clone(), dying);
                drop(previous);
                record.dying_pid.store(record.pid(), Ordering::Relaxed);
            }
            let tracker = lock_unpoisoned(&self.app_exit_info_authority).clone().ok_or_else(||
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                    "ProcessList AppExitInfoTracker is not attached")))?;
            let app = ProcessRecordReportReference { record: Arc::clone(record) };
            match classification {
                ProcessKillClassification::Other => tracker.schedule_note_app_kill(&app, description, subreason)?,
                ProcessKillClassification::RemoveTask => tracker.schedule_note_remove_task_kill(&app, description)?,
                ProcessKillClassification::Anr => tracker.schedule_note_anr_kill(&app, description)?,
                ProcessKillClassification::Optimizer(reason) => {
                    tracker.schedule_note_optimizer_kill(&app, description, reason, subreason)?;
                }

            }
            use native_framework::native_event_log_client::EventItem;
            let _ = native_framework::native_event_log_client::write_event_array(30_023, Some(&[
                EventItem::Int32(info.user_id as i32), EventItem::Int32(record.pid()),
                EventItem::String(&record.key.process_name),
                EventItem::Int32(lock_unpoisoned(&record.process_state).set_adj), EventItem::String(reason)]));
            native_framework::native_process_signal_client::kill_process_quiet(record.pid());
            // This Home cohort is launched by the original regular-Zygote path;
            // its HostingRecord constructor has no app/WebView-Zygote producer.
            // The actual AMS:kill Handler, not a new worker, owns asynchronous KPG.
            let kernel = lock_unpoisoned(&self.kernel).clone().ok_or_else(||
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                    "ProcessRecord.killLocked process-group owner is not attached")))?;
            kernel.schedule_kill_process_group(record.key.uid, record.pid())?;
        } else { record.set_pending_start(false); }
        if !record.is_persistent() {
            let _process = record.process_lock.lock();
            record.killed.store(true, Ordering::Release);
            record.killed_by_am.store(true, Ordering::Release);
            record.kill_uptime_millis.store(uptime_millis(), Ordering::Release);
        }
        native_framework::native_trace_client::trace_end(
            native_framework::native_trace_client::TAG_ACTIVITY_MANAGER);
        Ok(())
    }
}

#[derive(Clone, Copy)]
enum ProcessKillClassification { Other, RemoveTask, Anr, Optimizer(i32) }

struct StartDispatcher {
    inner: Weak<ProcessListInner>,
}

impl TypedEventDispatcher<Arc<StartWork>> for StartDispatcher {
    fn dispatch(&self, work: Arc<StartWork>) {
        self.try_dispatch(work).unwrap_or_else(|error| std::panic::panic_any(error));
    }

    fn try_dispatch(&self, work: Arc<StartWork>) -> Result<(), CallbackFailure> {
        let mut predecessor_root = None;
        let result = (|| {
            let inner = self.inner.upgrade().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "queued procStart lost its original ProcessList root")))?;
            predecessor_root = lock_unpoisoned(&work.app.record.record.predecessor)
                .as_ref().map(ProcessServiceBinding::retain);
            if let Some(predecessor) = predecessor_root.as_ref() {
                if predecessor.record.record.dying_pid.load(Ordering::Relaxed) > 0 {
                    return inner.wait_for_predecessor(predecessor, Arc::new(SuccessorStart {
                        request: work.request.clone(), app: work.app.clone() }));
                }
            }
            inner.run_start_runnable(&work.request, &work.app)?;
            Ok(())
        })();
        result
    }
}

struct PredecessorDispatcher { inner: Weak<ProcessListInner> }
impl TypedEventDispatcher<Arc<PredecessorEvent>> for PredecessorDispatcher {
    fn dispatch(&self, event: Arc<PredecessorEvent>) {
        if let Err(error) = self.try_dispatch(event) { std::panic::panic_any(error); }
    }
    fn try_dispatch(&self, event: Arc<PredecessorEvent>) -> Result<(), CallbackFailure> {
        let inner = self.inner.upgrade().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "queued ProcStart predecessor message lost its ProcessList source")))?;
        if event.is_kill_timeout { inner.handle_predecessor_kill_timeout(&event.app) }
        else {
            let start = lock_unpoisoned(&event.app.record.record.successor_start).take();
            if let Some(start) = start {
                inner.run_start_runnable(&start.request, &start.app)?;
            }
            Ok(())
        }
    }
}

struct TimeoutDispatcher {
    inner: Weak<ProcessListInner>,
}

impl TypedEventDispatcher<StartTimeout> for TimeoutDispatcher {
    fn dispatch(&self, timeout: StartTimeout) {
        if let Some(inner) = self.inner.upgrade() {
            inner.handle_start_timeout(timeout);
        }
    }
}

impl ProcessListInner {
    // AMS.addPidLocked publishes its own PID and process-info projections before calling the
    // already-cached mAtmInternal. ATMS keeps a separate PID/UID map of the same WPC object.
    fn map_pid(&self, state: &mut ProcessListState, pid: i32,
        record: Arc<ProcessRecordReference>, denied_permissions: &[String],
        permissions: &dyn ProcessPermissionProjection) -> Option<ProcessKey> {
        let previous = state.map_pid(pid, record, denied_permissions, permissions);
        let key = state.pids.key(&pid).expect("newly mapped AMS PID disappeared");
        let controller = state.records.get(&key)
            .expect("newly mapped AMS PID has no ProcessRecord")
            .window_process.handle();
        self.activity_task_internal().unwrap_or_else(|error| panic!(
            "AMS.addPidLocked mAtmInternal: {error}"))
            .on_process_mapped(pid, &controller)
            .unwrap_or_else(|error| panic!("AMS.addPidLocked onProcessMapped: {error}"));
        previous
    }

    // AMS.removePidLocked calls ATMS only when its expected-record PID removal succeeded.
    // The caller's exact-generation guard remains at each original removal site.
    fn unmap_pid(&self, state: &mut ProcessListState, pid: i32,
        permissions: &dyn ProcessPermissionProjection) -> Option<ProcessKey> {
        let removed = state.unmap_pid(pid, permissions);
        if removed.is_some() {
            self.activity_task_internal().unwrap_or_else(|error| panic!(
                "AMS.removePidLocked mAtmInternal: {error}"))
                .on_process_unmapped(pid)
                .unwrap_or_else(|error| panic!(
                    "AMS.removePidLocked onProcessUnMapped: {error}"));
        }
        removed
    }

    // Preserve PID removal before ATMS and propagate its original callback carrier.
    fn try_unmap_pid(&self, state: &mut ProcessListState, pid: i32,
        permissions: &dyn ProcessPermissionProjection) -> Result<Option<ProcessKey>, CallbackFailure> {
        let removed = state.unmap_pid(pid, permissions);
        if removed.is_some() {
            self.activity_task_internal().map_err(ProcessStartError::into_callback_failure)?
                .on_process_unmapped(pid)?;
        }
        Ok(removed)
    }

    fn activity_task_binding(&self) -> Result<ActivityTaskProcessBinding, ProcessStartError> {
        lock_unpoisoned(&self.activity_task).clone().ok_or_else(||
            ProcessStartError::InvalidProcessStart(
                "AMS mAtmInternal/WPC factory is unavailable before ProcessRecord construction".to_owned()))
    }

    fn construct_window_process(self: &Arc<Self>, spec: &ProcessRecordCreationInfo,
        record: &Arc<ProcessRecordReference>)
        -> Result<Arc<dyn ProcessWindowController>, ProcessStartError> {
        let binding = self.activity_task_binding()?;
        let window = binding.factory.construct(spec,
            ProcessRecordReportReference { record: Arc::clone(record) },
            ProcessListAuthority { inner: Arc::clone(self) })
            .map_err(ProcessStartError::WindowProcess)?;
        record.attach_window_process(&window);
        Ok(window)
    }

    fn activity_task_internal(&self) -> Result<ActivityTaskManagerInternal, ProcessStartError> {
        self.activity_task_binding()?.internal.ok_or_else(||
            ProcessStartError::InvalidProcessStart(
                "NullPointerException: AMS.mAtmInternal".to_owned()))
    }

    fn uid_state(&self) -> Result<Arc<UidStateAuthority>, ProcessStartError> {
        lock_unpoisoned(&self.uid_state).clone().ok_or_else(||
            ProcessStartError::InvalidProcessStart(
                "AMS UidStateAuthority is unavailable before ProcessRecord construction".to_owned()))
    }

    fn initial_uid_allowlisted(&self, uid: i32) -> Result<bool, ProcessStartError> {
        let sources = lock_unpoisoned(&self.uid_allowlists).clone().ok_or_else(||
            ProcessStartError::InvalidProcessStart(
                "AMS DeviceIdle/PendingTempAllowlists unavailable at UidRecord construction".to_owned()))?;
        Ok(sources.0.is_temporary_app_id_allowlisted(uid) || sources.1.contains_uid(uid))
    }

    fn note_uid_process_state(&self, uid: i32, state: i32, capability: i32)
        -> Result<(), ProcessStartError> {
        let effects = lock_unpoisoned(&self.uid_effects).clone().ok_or_else(||
            ProcessStartError::InvalidProcessStart(
                "AMS BatteryStats/AppOps UID process effects are unavailable".to_owned()))?;
        effects.0.note_uid_process_state(uid, state)
            .map_err(ProcessStartError::UidProcessEffect)?;
        effects.1.update_uid_proc_state(uid, state, capability)
            .map_err(ProcessStartError::UidProcessEffect)
    }

    // Caller owns AMS and mProcLock. This is ProcessList.MyProcessMap.remove's semantic site;
    // ProcessRecordMap::remove itself also serves temporary Rust borrow-management operations.
    fn notify_watchdog_process(&self, name: &str, pid: i32, started: bool)
        -> Result<(), CallbackFailure> {
        let storage = lock_unpoisoned(&self.storage).clone().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other, "ProcessList StorageManagerInternal is not attached")))?;
        let media = storage.media_store_authority_process_name()?;
        let watchdog = crate::native_watchdog::Watchdog::process_shared().map_err(CallbackFailure::new)?;
        if started { watchdog.process_started(name, pid, media.as_deref()); }
        else { watchdog.process_died(name, pid, media.as_deref()); }
        Ok(())
    }

    fn remove_process_name_locked(&self, state: &mut ProcessListState, key: &ProcessKey)
        -> Result<Option<ProcessRecord>, ProcessStartError> {
        let mut old = None;
        self.remove_process_name_retaining_locked(state, key, &mut old)?;
        Ok(old)
    }

    // AOSP's caller still owns its ProcessRecord if MyProcessMap/UID callbacks throw.
    // Return the removed value through the caller's lease even on partial failure.
    fn remove_process_name_retaining_locked(&self, state: &mut ProcessListState,
        key: &ProcessKey, old: &mut Option<ProcessRecord>) -> Result<(), ProcessStartError> {
        let process_lock = Arc::clone(&state.records.names.process_lock);
        let _process = process_lock.lock();
        *old = state.records.remove(key);
        let uid = i32::try_from(key.uid).map_err(|error|
            ProcessStartError::InvalidProcessStart(error.to_string()))?;
        self.activity_task_internal()?.on_process_removed(&key.process_name, uid)
            .map_err(ProcessStartError::WindowProcess)?;
        if let Some(record) = old.as_mut() {
            state.persistent_starting_processes.retain(|candidate|
                !Arc::ptr_eq(candidate, &record.thread));
            self.remove_process_uid_record(record, uid)?;
            if record.spec.sdk_sandbox {
                let app_uid = key.uid.wrapping_sub(10_000);
                if let Some(sandboxes) = state.sdk_sandboxes.get_mut(&app_uid) {
                    sandboxes.retain(|candidate| !Arc::ptr_eq(
                        &candidate.record.record, &record.thread));
                    if sandboxes.is_empty() { state.sdk_sandboxes.remove(&app_uid); }
                }
            }
            self.remove_background_restricted_record(&record.thread);
        }
        Ok(())
    }

    // Same removeProcessNameLocked UID tail for both old callers and the
    // retained removed-record path. No caller-created UID or state copy.
    fn remove_process_uid_record(&self, record: &ProcessRecord, uid: i32)
        -> Result<(), ProcessStartError> {
        self.remove_process_uid_reference(&record.thread, uid)
    }

    // The removed private row remains rooted by mRemovedProcesses/the local app;
    // its storage guard must not cross these original UID/ATMS owner calls.
    fn remove_process_uid_reference(&self, app: &Arc<ProcessRecordReference>, uid: i32)
        -> Result<(), ProcessStartError> {
        if let Some(uid_record) = app.uid_record().map_err(ProcessStartError::UidRecord)? {
            let reference = ProcessRecordReportReference { record: Arc::clone(app) };
            if uid_record.remove_process(&reference) == 0 {
                let uid_state = self.uid_state()?;
                uid_state.enqueue_process_uid_gone(uid, &uid_record).map_err(ProcessStartError::UidState)?;
                unsafe { native_activity_manager_log_uid_stopped(uid); }
                uid_state.remove_process_uid_record(uid, &uid_record).map_err(ProcessStartError::UidState)?;
                self.activity_task_internal()?.on_uid_inactive(uid);
                let allowlists = lock_unpoisoned(&self.uid_allowlists).clone()
                    .ok_or_else(|| ProcessStartError::InvalidProcessStart(
                        "AMS FGS temporary allowlist is unavailable".to_owned()))?;
                allowlists.0.remove_fgs_start_temp_allowlist_uid(
                    i32::try_from(app.application_uid).map_err(|error|
                        ProcessStartError::InvalidProcessStart(error.to_string()))?);
                self.note_uid_process_state(uid, PROCESS_STATE_NONEXISTENT, 0)?;
            }
            app.set_uid_record(None);
        }
        Ok(())
    }

    // Caller owns AMS; this function takes mProcLock over the complete original remove-before-
    // put, UidRecord, EventLog, BatteryStats/AppOps, and ATMS ProcessMap callback interval.
    fn add_process_name_locked(&self, state: &mut ProcessListState,
        record: ProcessRecord) -> Result<(), ProcessStartError> {
        self.add_process_name_with_predecessor_locked(state, record, None)
    }

    fn add_process_name_with_predecessor_locked(&self, state: &mut ProcessListState,
        record: ProcessRecord, predecessor: Option<&ProcessServiceReference>)
        -> Result<(), ProcessStartError> {
        let process_lock = Arc::clone(&state.records.names.process_lock);
        let _process = process_lock.lock();
        let key = record.spec.key.clone();
        let uid = i32::try_from(key.uid).map_err(|error|
            ProcessStartError::InvalidProcessStart(error.to_string()))?;
        if let Some(predecessor) = predecessor {
            let mut retained = self.pids.removed_record_lease(predecessor.pid(), &predecessor.record.record);
            let mut removed = None;
            let result = self.remove_process_name_retaining_locked(state, &key, &mut removed);
            retained.record = removed.map(Box::new);
            // Preserve the actual old row on its existing PID owner even if ATMS/UID removal
            // throws. The successor has never replaced this PID's ProcessRecord identity.
            result?;
            if let Some(old) = retained.record.as_ref() {
                if !Arc::ptr_eq(&old.thread, &predecessor.record.record) {
                    return Err(ProcessStartError::InvalidProcessStart(format!(
                        "ProcessList existing process replacement diagnostics unfinished for {} / {}",
                        key.process_name, uid)));
                }
                let message = format!("Existing proc {} was killed {}ms ago when adding {}",
                    old.service_reference().original_description(),
                    uptime_millis().wrapping_sub(old.thread.kill_uptime_millis()),
                    record.service_reference().original_description());
                native_framework::native_log_output::warning_record(3, "ActivityManager", &message);
            }
        } else {
            let old = self.remove_process_name_locked(state, &key)?;
            if old.is_some() {
                return Err(ProcessStartError::InvalidProcessStart(format!(
                    "ProcessList existing process replacement diagnostics unfinished for {} / {}",
                    key.process_name, uid)));
            }
        }
        let uid_state = self.uid_state()?;
        let uid_record = match uid_state.active_uid_record(uid)
            .map_err(ProcessStartError::UidState)? {
            Some(record) => record,
            None => {
                let allowlisted = self.initial_uid_allowlisted(uid)?;
                let has_internet = self.activity_task_binding()?.uid_permission
                    .check_uid_permission("android.permission.INTERNET", uid)
                    .map_err(ProcessStartError::UidPermission)?;
                let record = uid_state.create_process_uid_record(uid, allowlisted, has_internet)
                    .map_err(ProcessStartError::UidState)?;
                self.activity_task_internal()?.on_uid_active(uid, record.current_process_state());
                unsafe { native_activity_manager_log_uid_running(uid); }
                self.note_uid_process_state(uid, record.current_process_state(),
                    record.current_capability())?;
                record
            }
        };
        record.thread.set_uid_record(Some(&uid_record));
        uid_record.add_process(ProcessRecordReportReference { record: Arc::clone(&record.thread) });
        // ProcessList.addProcessNameLocked resets this same record on every
        // registration, including reuse after an earlier process lifetime.
        lock_unpoisoned(&record.thread.fields).render_thread_tid = 0;
        let controller = record.window_process.handle();
        let sandbox = record.spec.sdk_sandbox.then(|| ProcessServiceReference {
            record: ProcessRecordReportReference { record: Arc::clone(&record.thread) },
            window: Arc::clone(&record.window_process),
        });
        state.records.insert(key.clone(), record);
        self.activity_task_internal()?.on_process_added(&controller)
            .map_err(ProcessStartError::WindowProcess)?;
        if let Some(sandbox) = sandbox {
            // Preserve the API-34 source's get(proc.uid) followed by put(appUid),
            // including its existing asymmetric lookup; do not silently redesign it.
            let mut sandboxes = state.sdk_sandboxes.get(&key.uid).cloned().unwrap_or_default();
            sandboxes.push(sandbox);
            state.sdk_sandboxes.insert(key.uid.wrapping_sub(10_000), sandboxes);
        }
        Ok(())
    }

    fn permission_projection(&self) -> Option<Arc<dyn ProcessPermissionProjection>> {
        lock_unpoisoned(&self.permission_projection).clone()
    }

    fn lifecycle_hooks(&self) -> Option<Arc<dyn ProcessLifecycleHooks>> {
        lock_unpoisoned(&self.lifecycle_hooks).clone()
    }

    /// Runs API-34's first `checkPackageStartable` before ProcessList allocates `startSeq`.
    ///
    /// `request_start_locked` holds AMS's existing global lock. Package performs its original
    /// StorageManager Framework query; no AMS-side key snapshot/readiness precedes Package.
    fn check_package_startability(
        &self,
        package_name: &str,
        user_id: u32,
    ) -> Result<Arc<dyn ProcessPackageStartabilityReceipt>, ProcessStartError> {
        let source = lock_unpoisoned(&self.package_startability)
            .clone()
            .ok_or_else(|| {
                ProcessStartError::PackageStartabilityUnavailable(
                    "source is not attached".to_owned(),
                )
            })?;
        let receipt = source
            .check_process_package_startable(package_name, user_id)
            .map_err(ProcessStartError::PackageStartabilityFailed)?;
        Ok(receipt)
    }

    fn update_cpu_stats_before_start(&self) {
        // API-34 does not wait for ProcessCpuTracker's collector before the Package call.
        let profiler = lock_unpoisoned(&self.cpu_profiler)
            .as_ref().and_then(Weak::upgrade);
        if let Some(profiler) = profiler {
            profiler.update_cpu_stats();
        }
    }

    /// Repeats the complete Package check under AMS's existing lock immediately before this
    /// pending ProcessRecord generation receives a PID.
    ///
    /// This is used by both `handleProcessStartedLocked` equivalents: the async procStart result
    /// and the attach-wins path. Package repeats its original live Storage query internally;
    /// ProcessList never supplies or caches that state.
    fn revalidate_pending_package_startability(
        &self,
        state: &ProcessListState,
        key: &ProcessKey,
        uid: u32,
        start_seq: u64,
    ) -> Result<(), CallbackFailure> {
        let invariant = |message: &str| CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, message.to_owned()));
        // handleProcessStartedLocked removes mPendingStarts before this call. Its original
        // ProcessRecord remains the validation authority even when a Throwable escapes.
        let receipt = state
            .records
            .get(key)
            .filter(|record| {
                record.spec.start_uid == uid
                    && record.thread.start_seq() == start_seq
                    && record.thread.pending_start()
            })
            .map(|record| record.package_startability_receipt.clone())
            .ok_or_else(|| invariant("pending ProcessRecord is no longer current"))?;
        let receipt = receipt.ok_or_else(|| {
            invariant("pending ProcessRecord has no Package checkPackageStartable receipt")
        })?;
        match receipt.revalidate() {
            Err(failure) if native_framework::native_binder_death::is_remote_callback_failure(
                &failure) => Ok(()), // Original isProcStartValidLocked ignores RemoteException.
            result => result,
        }
    }


    // The two original handleProcessStartedLocked readers share this invalid-start suffix.
    // It does not remove the ProcessRecord; attachApplication's app==null path follows separately.
    fn reject_package_startability_locked(&self, global: &mut ActivityManagerState,
        key: &ProcessKey, pid: i32, uid: u32, start_seq: u64) -> String {
        let state = &mut global.processes;
        let message = "Package is frozen;".to_owned();
        // This is `isProcStartValidLocked`'s Package rejection after an asynchronous
        // spawn. API-34 removes mPendingStarts and clears mPendingStart but does NOT
        // remove the ProcessRecord from mProcessNames, its UidRecord, or ATMS's WPC map.
        // API-34 killProcessQuiet and noteAppKill both run under AMS's monitor, in
        // that order. The spawned child PID is not published as ProcessRecord.pid.
        state.records.get_mut(key)
            .expect("validated pending ProcessRecord disappeared")
            .thread.set_pending_start(false);
        let (app_pid, app_uid) = {
            let record = state.records.get(key)
                .expect("validated pending ProcessRecord disappeared");
            (record.pid(), record.spec.start_uid)
        };
        self.kill_process_generation_only_and_record(
            pid, uid, start_seq,
            "Package rejected process start",
        );
        if app_pid > 0 {
            if let Some(kernel) = lock_unpoisoned(&self.kernel).clone() {
                if let Err(group_error) = kernel.kill_process_group(
                    app_uid, app_pid,
                ) {
                    lock_unpoisoned(&self.diagnostics).push(
                        ProcessDiagnostic::KillProcessGroupFailed {
                            pid: app_pid,
                            uid: app_uid,
                            message: group_error,
                        },
                    );
                }
            }
        }
        let (record_key, mut raw_exit_info) = {
            let record = state.records.get(key)
                .expect("validated pending ProcessRecord disappeared");
            (record.spec.key.clone(), record.app_exit_info_raw(
                Some(message.clone()), 0,
            ))
        };
        raw_exit_info.connection_group = global.services
            .oom_facts_for_process(&record_key, uptime_millis())
            .connection_group;
        // The unadmitted child has `pid`, but API-34 noteAppKill snapshots the
        // still-canonical ProcessRecord (usually PID 0) under AMS's monitor. It queues
        // MSG_APP_KILL on AppExitInfo's existing Handler before we release this lock.
        self.note_invalid_start(raw_exit_info);

        message
    }

    fn handle_spawn_result(self: &Arc<Self>, request: &ProcessSpawnRequest, result: ProcessSpawnResult)
        -> Result<(), CallbackFailure> {
        let _owner = self.state.lock_owner();
        if result.pid <= 0 {
            lock_unpoisoned(&self.diagnostics).push(ProcessDiagnostic::InvalidSpawnPid {
                key: request.spec.key.clone(),
                start_seq: request.start_seq,
                pid: result.pid,
            });
            return Err(CallbackFailure::new(ProcessStartError::InvalidPid(result.pid)));
        }
        let hooks = self.lifecycle_hooks();
        let permissions = self
            .permission_projection()
            .expect("accepted process start lost its PID-permission projection");
        let outcome = {
            let mut global = self.state.lock();
            let state = &mut global.processes;
            let pending_current =
                state.pending_starts.get(&request.start_seq) == Some(&request.spec.key);
            if pending_current {
                state.pending_starts.remove(&request.start_seq);
            }
            if !pending_current {
                if let Some(record) = state.records.get_mut(&request.spec.key) {
                    if record.thread.start_seq() == request.start_seq && record.pid() == result.pid {
                        // `attachApplicationLocked` can win the async procStart race.  Its
                        // `handleProcessStartedLocked(..., procAttached=true)` already owns PID
                        // publication and deliberately does not enqueue PROC_START_TIMEOUT.
                        // The delayed spawn completion may only supply the final wrapper bit.
                        record.using_wrapper = result.using_wrapper;
                        record.window_process.set_using_wrapper(result.using_wrapper);
                        SpawnOutcome::AlreadyHandled
                    } else {
                        SpawnOutcome::Stale
                    }
                } else {
                    SpawnOutcome::Stale
                }
            } else if !state
                .records
                .get(&request.spec.key)
                .map(|record| record.thread.start_seq() == request.start_seq && record.thread.pending_start())
                .unwrap_or(false)
            {
                SpawnOutcome::Stale
            } else if let Err(failure) = self.revalidate_pending_package_startability(
                state,
                &request.spec.key,
                request.spec.start_uid,
                request.start_seq,
            ) {
                if !native_framework::native_throwable_sdk::has_catch_membership(&failure,
                    native_framework::native_throwable_sdk::CatchMembership::Security) {
                    return Err(failure);
                }
                let message = self.reject_package_startability_locked(
                    &mut global, &request.spec.key, result.pid,
                    request.spec.start_uid, request.start_seq);
                SpawnOutcome::PackageStartabilityRejected { message }
            } else {
                let replaced = state
                    .pids
                    .key(&result.pid)
                    .filter(|occupied_by| {
                        occupied_by != &request.spec.key && !request.spec.isolated
                    })
                    .and_then(|occupied_by| {
                        state.records.get(&occupied_by).map(|record| {
                            Box::new(ReplacedPidGeneration {
                                occupied_by,
                                record: record.service_reference(),
                            })
                        })
                    });
                {
                    let record = state.records.get_mut(&request.spec.key)
                        .expect("pending process record disappeared");
                    // ProcessList.handleProcessStartedLocked sets ProcessRecord/WPC PID before
                    // AMS.addPidLocked publishes it to ATMS's independent process map.
                    record.set_pid(result.pid);
                    record.thread.set_pending_start(false);
                    record.package_startability_receipt = None;
                    record.using_wrapper = result.using_wrapper;
                    record.window_process.set_using_wrapper(result.using_wrapper);
                    record.thread.set_killed_by_am(false);
                    record.set_removed(false);
                }
                let record = state
                    .records
                    .get_mut(&request.spec.key)
                    .expect("pending process record disappeared");
                let timeout_token = record.timeout_token;
                let process = record.snapshot();
                let app = record.service_reference();
                SpawnOutcome::Accepted {
                    timeout_token,
                    replaced,
                    process: Box::new(process),
                    app,
                }
            }
        };
        match outcome {
            SpawnOutcome::AlreadyHandled => {}
            SpawnOutcome::Stale => {
                self.kill_and_record(
                    result.pid,
                    request.spec.start_uid,
                    request.start_seq,
                    "stale process start",
                    None,
                );
                lock_unpoisoned(&self.diagnostics).push(ProcessDiagnostic::StaleSpawnKilled {
                    key: request.spec.key.clone(),
                    start_seq: request.start_seq,
                    pid: result.pid,
                });
            }
            SpawnOutcome::PackageStartabilityRejected { message } => {
                lock_unpoisoned(&self.diagnostics).push(ProcessDiagnostic::SpawnFailed {
                    key: request.spec.key.clone(),
                    start_seq: request.start_seq,
                    message,
                });
            }
            SpawnOutcome::Accepted {
                timeout_token,
                replaced,
                process,
                app,
            } => {
                if let Some(replaced) = replaced {
                    let ReplacedPidGeneration {
                        occupied_by,
                        record,
                    } = *replaced;
                    self.clean_up_replaced_application(&record.record.record, result.pid,
                        ReplacementCleanup { restarting: false, allow_restart: false,
                            replacing_pid: true })?;
                    lock_unpoisoned(&self.diagnostics).push(
                        ProcessDiagnostic::PidCollisionReplaced {
                            key: request.spec.key.clone(),
                            occupied_by,
                            pid: result.pid,
                        },
                    );
                }
                // The old app's complete cleanup (including any original restart)
                // precedes addPidLocked. No field borrow spans its callbacks.
                let post_action = {
                    let mut global = self.state.lock();
                    self.notify_watchdog_process(&process.key.process_name, result.pid, true)?;
                    self.map_pid(&mut global.processes, result.pid,
                        Arc::clone(&app.record.record), &request.spec.denied_permissions,
                        permissions.as_ref());
                    hooks.as_ref().and_then(|hooks|
                        hooks.process_started_locked(&mut global, &process))
                };
                if let Some(post_action) = post_action { post_action()?; }
                let timeout = StartTimeout {
                    key: request.spec.key.clone(),
                    start_uid: request.spec.start_uid,
                    start_seq: request.start_seq,
                    pid: result.pid,
                };
                let options = MessageOptions {
                    object_token: Some(timeout_token),
                    ..MessageOptions::default()
                };
                let accepted = lock_unpoisoned(&self.timeout_events)
                    .as_ref()
                    .map(|handler| {
                        let delay_millis = if result.using_wrapper {
                            self.wrapper_start_timeout_millis
                        } else {
                            self.start_timeout_millis
                        };
                        handler
                            .send_delayed(timeout.clone(), delay_millis, options)
                            .is_ok()
                    })
                    .unwrap_or(false);
                if !accepted {
                    lock_unpoisoned(&self.diagnostics).push(
                        ProcessDiagnostic::TimeoutQueueClosed {
                            key: request.spec.key.clone(),
                            start_seq: request.start_seq,
                        },
                    );
                    self.handle_start_timeout(timeout);
                }
            }
        }
        Ok(())
    }

    fn handle_start_timeout(&self, timeout: StartTimeout) {
        let hooks = self.lifecycle_hooks();
        let permissions = self
            .permission_projection()
            .expect("accepted process start lost its PID-permission projection");
        let (timed_out_process, death_link, post_action, app_exit_info) = {
            let mut global = self.state.lock();
            let state = &mut global.processes;
            let valid = state
                .records
                .get(&timeout.key)
                .map(|record| {
                    record.pid() == timeout.pid
                        && record.thread.start_seq() == timeout.start_seq
                        && (!record.attached || record.thread.pending_finish_attach.load(Ordering::Acquire))
                })
                .unwrap_or(false);
            let timed_out_process = if valid {
                self.unmap_pid(state, timeout.pid, permissions.as_ref());
                state.pending_starts.remove(&timeout.start_seq);
                self.remove_process_name_locked(state, &timeout.key)
                    .unwrap_or_else(|error| panic!(
                        "ProcessList.removeProcessNameLocked at start timeout: {error}"))
                    .map(|mut record| {
                        state.remove_lru_process(&timeout.key);
                        state.processes_on_hold.retain(|key| key != &timeout.key);
                        if record.spec.isolated {
                            state.release_isolated_uid(record.spec.start_uid);
                        }
                        let death_link = record.take_application_attachment_cleanup(true);
                        (record, death_link)
                    })
            } else {
                None
            };
            let app_exit_info = timed_out_process.as_ref().and_then(|(record, _)| {
                let connection_group = global
                    .services
                    .oom_facts_for_process(&record.spec.key, uptime_millis())
                    .connection_group;
                record.app_exit_info_kill("start timeout", connection_group)
            });
            let post_action = timed_out_process.as_ref().and_then(|(record, _)| {
                let process = record.snapshot();
                let retained = record.service_reference();
                hooks
                    .as_ref()
                    .and_then(|hooks| hooks.process_start_timed_out_locked(
                        &mut global, ProcessStartTimeoutTarget::Start(&process, &retained)))
            });
            let (timed_out_process, death_link) = timed_out_process
                .map(|(record, death_link)| (Some(record.snapshot()), death_link))
                .unwrap_or((None, None));
            (timed_out_process, death_link, post_action, app_exit_info)
        };
        if let Some(death_link) = death_link {
            death_link.unlink();
        }
        if timed_out_process.is_some() {
            self.kill_and_record(
                timeout.pid,
                timeout.start_uid,
                timeout.start_seq,
                "start timeout",
                app_exit_info,
            );
            lock_unpoisoned(&self.diagnostics).push(ProcessDiagnostic::StartTimedOut {
                key: timeout.key,
                start_seq: timeout.start_seq,
                pid: timeout.pid,
            });
        }
        if let Some(post_action) = post_action {
            if let Err(error) = post_action() {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "ActivityManager",
                    &format!("Process start timeout cleanup callback: {error}"));
            }
        }
    }

    fn handle_application_thread_death(
        self: &Arc<Self>,
        expected_app: &Arc<ProcessRecordReference>,
        pid: i32,
        _start_seq: u64,
        expected_thread: &SpIBinder,
    ) -> Result<(), CallbackFailure> {
        self.handle_application_death(expected_app, pid, Some(expected_thread), true, None)
    }

    fn handle_application_death(self: &Arc<Self>, expected_app: &Arc<ProcessRecordReference>,
        pid: i32, expected_thread: Option<&SpIBinder>, from_binder_died: bool,
        reason: Option<&str>) -> Result<(), CallbackFailure> {
        // AppDeathRecipient synchronizes on AMS for the whole appDiedLocked call, including
        // component fanout and restart. Reentrant callbacks keep that same monitor/identity.
        let _owner = self.state.lock_owner();
        let current = self.pids.with_locked_record(pid, |record| record);
        if !current.as_ref().map_or(false, |record| Arc::ptr_eq(record, expected_app)) {
            let dying = if from_binder_died {
                let global = self.state.lock();
                if global.processes.records.get(&expected_app.key)
                    .map_or(false, |record| Arc::ptr_eq(&record.thread, expected_app)) { None }
                else {
                    global.processes.dying_processes.get(&expected_app.key)
                        .filter(|record| Arc::ptr_eq(&record.record.record, expected_app)).cloned()
                }
            } else { None };
            if let Some(dying) = dying {
                native_framework::native_log_println::println_buffer(3, 2,
                    &"ActivityManager".to_utf16_vec(),
                    &format!("Got obituary of {pid}:{}", expected_app.key.process_name)
                        .to_utf16_vec());
                if let Some(link) = expected_app.death_link() { link.unlink_original()?; }
                expected_app.set_death_link(None);
                let removed = self.state.lock().processes.dying_processes.remove(&expected_app.key);
                expected_app.dying_pid.store(0, Ordering::Relaxed);
                self.handle_preceding_app_died(&dying)?;
                self.state.lock().processes.remove_lru_record(expected_app);
                drop(removed);
            } else {
                let describe = |record: &Arc<ProcessRecordReference>| {
                    let info = record.creation();
                    format!("ProcessRecord{{{:x} {}}}", Arc::as_ptr(record) as usize as u32,
                        process_short_name_fields(record.pid(), info.package_uid,
                            record.key.uid, info.user_id, &record.key.process_name))
                };
                native_framework::native_log_output::warning_record(3, "ActivityManager",
                    &format!("Spurious death for {}, curProc for {pid}: {}", describe(expected_app),
                        current.as_ref().map(describe).unwrap_or_else(|| "null".to_owned())));
            }
            return Ok(());
        }
        // appDiedLocked performs the same app's asynchronous process-group kill before
        // cleanup, under AMS, including persistent apps whose killLocked kept mKilled false.
        if !expected_app.is_killed() {
            if !from_binder_died {
                native_framework::native_process_signal_client::kill_process_quiet(pid);
                let tracker = lock_unpoisoned(&self.app_exit_info_authority).clone()
                    .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                        "ProcessList AppExitInfoTracker is not attached")))?;
                tracker.schedule_note_app_kill(&ProcessRecordReportReference {
                    record: Arc::clone(expected_app) }, &reason.unwrap_or("").to_utf16_vec(), 0)?;
            }
            let kernel = lock_unpoisoned(&self.kernel).clone().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "appDiedLocked process-group owner is not attached")))?;
            kernel.schedule_kill_process_group(expected_app.key.uid, expected_app.pid())?;
            let _process = expected_app.process_lock.lock();
            expected_app.killed.store(true, Ordering::Release);
        }
        // Binder death uses the captured app and its current mPid/mThread. Neither
        // Native startSeq nor a subsequent name-map lookup chooses another actor.
        if expected_app.pid() != pid || {
            let thread = expected_app.get();
            thread.is_none() || thread.as_ref() != expected_thread
        } {
            // The pre-existing restarted/spurious-thread diagnostic tail is still unpaired.
            // Do not silently substitute a name/generation match for this original test.
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "appDiedLocked restarted/spurious-thread tail is not paired")));
        }
        let hooks = self.lifecycle_hooks();
        let permissions = self.permission_projection().ok_or_else(||
            ProcessStartError::PermissionProjectionUnavailable.into_callback_failure())?;
        let mut detached = self.pids.removed_record_lease(pid, expected_app);
        let (dead_process, window, persistent_restart_required) = {
            let mut global = self.state.lock();
            let record = Self::original_death_row(&mut global.processes, &mut detached, expected_app)?;
            (record.snapshot(), Arc::clone(&record.window_process),
                expected_app.is_persistent() && !record.spec.isolated)
        };
        let result = ProcessDeathResult {
            record: ProcessServiceReference {
                record: ProcessRecordReportReference { record: Arc::clone(expected_app) },
                window: Arc::clone(&window),
            },
            dead_process, persistent_restart_required,
            allow_lower_mem_level_update: Some(!expected_app.is_killed_by_am()),
        };
        // appDiedLocked samples instrumentation before handleAppDiedLocked;
        // cleanup must not turn that original no-OOM branch into an update.
        let do_oom_adj = !result.record.has_active_instrumentation_for_oom();
        let unlink_death = from_binder_died || expected_app.isolated;
        self.execute_process_death_phase(hooks.as_ref(), &result, ProcessDeathPhase::BeforeCleanup)?;
        let provider_restart = {
            let _process = expected_app.process_lock.lock();
            #[cfg(target_os="android")]
            self.clear_record_error_dialogs(expected_app)?;
            {
                let mut global = self.state.lock();
                let record = Self::original_death_row(&mut global.processes, &mut detached, expected_app)?;
                record.error_state().crashing = false;
                record.error_state().not_responding = false;
            }
            window.set_crashing(false);
            window.set_not_responding(false);
            if let Some(profiler) = self.app_profiler() {
                profiler.process_stats_reset_packages(&ProcessPssProfile(Arc::clone(expected_app)))?;
            }
            expected_app.reset_package_list();
            // No AMS field borrow crosses Binder unlink, WPC or ProcessStats callbacks.
            if unlink_death {
                if let Some(link) = expected_app.death_link() { link.unlink_original()?; }
                expected_app.set_death_link(None);
            }
            expected_app.make_inactive_window_process(&window, self.app_profiler().as_deref())?;
            self.execute_process_death_phase(hooks.as_ref(), &result, ProcessDeathPhase::Receivers)?;
            let restart = self.clean_up_process_providers(hooks.as_ref(), &result)?;
            self.execute_process_death_phase(hooks.as_ref(), &result, ProcessDeathPhase::Optimizer)?;
            restart
        };
        detached.refresh();
        {
            let mut global = self.state.lock();
            let state = &mut global.processes;
            let removed_dying = if state.dying_processes.get(&expected_app.key)
                .map_or(false, |record| Arc::ptr_eq(&record.record.record, expected_app))
                && expected_app.death_link().is_none() {
                expected_app.dying_pid.store(0, Ordering::Relaxed);
                state.dying_processes.remove(&expected_app.key)
            } else { None };
            drop(removed_dying);
        };
        let (timeout_token, attachment_cleanup) = {
            let mut global = self.state.lock();
            let state = &mut global.processes;
            // Validate only that the private storage row is this retained object. A detached
            // row is borrowed from the original PID entry, not restored into ProcessNames.
            Self::original_death_row(state, &mut detached, expected_app)?;
            // AMS.killServicesLocked runs before removeProcessNameLocked. The actual
            // private row and its WPC remain in the original name map when a service
            // callback throws; no remove/restore borrow-management interval is needed.
            let record = Self::original_death_row(state, &mut detached, expected_app)?;
            let timeout_token = record.timeout_token;
            let attachment_cleanup = record.take_application_attachment_cleanup(unlink_death);
            record.attached = false;
            record.thread.pending_finish_attach.store(false, Ordering::Release);
            (timeout_token, attachment_cleanup)
        };
        if let Some(attachment_cleanup) = attachment_cleanup { attachment_cleanup.binder_died(); }
        if let Some(profiler) = self.app_profiler() {
            profiler.on_cleanup_application_record(&ProcessPssProfile(Arc::clone(expected_app)));
        }
        self.execute_process_death_phase(hooks.as_ref(), &result, ProcessDeathPhase::Broadcast)?;
        ProcessListAuthority { inner: Arc::clone(self) }
            .update_process_foreground_locked(&result.record, false, 0, false)?;
        self.execute_process_death_phase(hooks.as_ref(), &result, ProcessDeathPhase::Services)?;
        self.execute_process_death_phase(hooks.as_ref(), &result, ProcessDeathPhase::Backup)?;
        let restarted = self.finish_service_death_cleanup(&result, timeout_token,
            permissions.as_ref(), provider_restart)?;
        if result.persistent_restart_required && !restarted {
            ProcessListAuthority { inner: Arc::clone(self) }
                .restart_persistent_process(&result.dead_process.key)
                .map_err(ProcessStartError::into_callback_failure)?;
        }
        self.finish_app_death_activities(&result, false)?;
        if do_oom_adj {
            self.execute_process_death_phase(hooks.as_ref(), &result, ProcessDeathPhase::AfterCleanup)?;
        }
        Ok(())
    }

    /// Original handleAppDiedLocked tail, after cleanUpApplicationRecord and any persistent
    /// restart, but before appDiedLocked's final OOM pass. No PID/name lookup selects a WPC.
    fn finish_app_death_activities(&self, death: &ProcessDeathResult, restarting: bool)
        -> Result<(), CallbackFailure> {
        let internal = lock_unpoisoned(&self.activity_task).as_ref()
            .and_then(|binding| binding.internal.clone());
        self.app_profiler().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?
            .on_app_died_locked(&death.record.report_reference(), internal.as_ref())?;
        let internal = internal.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        // ATMS calls this synchronously only for its real instrumenting WPC, after leaving
        // mGlobalLock. The selected ordinary process has no instrumentation; do not fake
        // finishInstrumentation's Bundle/result/callback when that positive owner is absent.
        let mut finish_instrumentation = || Err(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "AMS app-death active Instrumentation finish callback is not paired")));
        internal.handle_app_died(&death.record.window.handle(), restarting, &mut finish_instrumentation)
    }

    fn original_death_row<'a>(state: &'a mut ProcessListState,
        detached: &'a mut RemovedRecordLease, app: &Arc<ProcessRecordReference>)
        -> Result<&'a mut ProcessRecord, CallbackFailure> {
        if state.records.get(&app.key)
            .map_or(false, |record| Arc::ptr_eq(&record.thread, app)) {
            return Ok(state.records.get_mut(&app.key).expect("same ProcessRecord row disappeared"));
        }
        detached.record.as_deref_mut().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "retained ProcessRecord death has no original private storage row")))
    }

    // Preparation borrows AMS's storage only. Every original component operation
    // runs under the same reentrant AMS monitor, with no mutable storage guard
    // crossing its synchronous Binder/WPC/ProcessStats callbacks.
    fn execute_process_death_phase(&self, hooks: Option<&Arc<dyn ProcessLifecycleHooks>>,
        death: &ProcessDeathResult, phase: ProcessDeathPhase) -> Result<(), CallbackFailure> {
        self.execute_cleanup_phase(hooks, death, true, phase)
    }

    fn execute_cleanup_phase(&self, hooks: Option<&Arc<dyn ProcessLifecycleHooks>>,
        death: &ProcessDeathResult, allow_restart: bool, phase: ProcessDeathPhase)
        -> Result<(), CallbackFailure> {
        let action = {
            let mut global = self.state.lock();
            hooks.and_then(|hooks| hooks.process_died_locked(
                &mut global, death, allow_restart, phase))
        };
        if let Some(action) = action { action()?; }
        Ok(())
    }

    // PPR's boolean is an AMS cleanup local. Do not turn it into a launch while
    // mThread is inactive but Services/Backup and the process-name tail have not run.
    fn clean_up_process_providers(&self, hooks: Option<&Arc<dyn ProcessLifecycleHooks>>,
        death: &ProcessDeathResult) -> Result<bool, CallbackFailure> {
        self.clean_up_process_providers_with_restart(hooks, death, true)
    }

    fn clean_up_process_providers_with_restart(&self,
        hooks: Option<&Arc<dyn ProcessLifecycleHooks>>, death: &ProcessDeathResult,
        allow_restart: bool) -> Result<bool, CallbackFailure> {
        let action = {
            let mut global = self.state.lock();
            hooks.and_then(|hooks| hooks.process_provider_cleanup_locked(
                &mut global, death, allow_restart))
        };
        match action { Some(action) => action(), None => Ok(false) }
    }

    // AMS.attachApplicationLocked/ProcessList.handleProcessStartedLocked retain
    // this exact old app and finish cleanup BEFORE replacing its PID or thread.
    // In particular, handleAppDied(restarting=true) is not ordinary appDied: it
    // keeps the name/PID/LRU and must not relaunch the provider's restart request.
    fn clean_up_replaced_application(self: &Arc<Self>, app: &Arc<ProcessRecordReference>,
        pid: i32, mode: ReplacementCleanup) -> Result<bool, CallbackFailure> {
        let _owner = self.state.lock_owner();
        let hooks = self.lifecycle_hooks();
        let permissions = self.permission_projection().ok_or_else(||
            ProcessStartError::PermissionProjectionUnavailable.into_callback_failure())?;
        let mut retained = self.pids.removed_record_lease(pid, app);
        let (death, timeout_token) = {
            let mut global = self.state.lock();
            let record = Self::original_death_row(&mut global.processes, &mut retained, app)?;
            let process = record.snapshot();
            (ProcessDeathResult { record: record.service_reference(),
                persistent_restart_required: process.persistent && !process.isolated,
                dead_process: process, allow_lower_mem_level_update: None }, record.timeout_token)
        };
        let restart = {
            let _process = app.process_lock.lock();
            #[cfg(target_os="android")]
            self.clear_record_error_dialogs(app)?;
            {
                let mut global = self.state.lock();
                let record = Self::original_death_row(&mut global.processes, &mut retained, app)?;
                record.error_state().crashing = false;
                record.error_state().not_responding = false;
            }
            death.record.window.set_crashing(false);
            death.record.window.set_not_responding(false);
            if let Some(profiler) = self.app_profiler() {
                profiler.process_stats_reset_packages(&ProcessPssProfile(Arc::clone(app)))?;
            }
            app.reset_package_list();
            // These original callers are not Binder obituaries. Only an isolated
            // ProcessRecord unlinks here; the replacement is not its death signal.
            if app.creation().isolated {
                if let Some(link) = app.death_link() { link.unlink_original()?; }
                app.set_death_link(None);
            }
            app.make_inactive_window_process(&death.record.window, self.app_profiler().as_deref())?;
            self.execute_cleanup_phase(hooks.as_ref(), &death, mode.allow_restart,
                ProcessDeathPhase::Receivers)?;
            let restart = self.clean_up_process_providers_with_restart(
                hooks.as_ref(), &death, mode.allow_restart)?;
            self.execute_cleanup_phase(hooks.as_ref(), &death, mode.allow_restart,
                ProcessDeathPhase::Optimizer)?;
            restart
        };
        retained.refresh();
        let registration = {
            let mut global = self.state.lock();
            let record = Self::original_death_row(&mut global.processes, &mut retained, app)?;
            record.attached = false;
            record.thread.pending_finish_attach.store(false, Ordering::Release);
            record.providers.publication_registration.take()
        };
        drop(registration);
        if let Some(profiler) = self.app_profiler() {
            profiler.on_cleanup_application_record(&ProcessPssProfile(Arc::clone(app)));
        }
        self.execute_cleanup_phase(hooks.as_ref(), &death, mode.allow_restart,
            ProcessDeathPhase::Broadcast)?;
        ProcessListAuthority { inner: Arc::clone(self) }
            .update_process_foreground_locked(&death.record, false, 0, false)?;
        self.execute_cleanup_phase(hooks.as_ref(), &death, mode.allow_restart,
            ProcessDeathPhase::Services)?;
        self.execute_cleanup_phase(hooks.as_ref(), &death, mode.allow_restart,
            ProcessDeathPhase::Backup)?;
        let kept = self.finish_application_cleanup(&death, timeout_token,
            permissions.as_ref(), restart, Some(mode))?;
        if mode.restarting {
            // handleAppDied's original !kept&&!restarting LRU gate is false.
            self.finish_app_death_activities(&death, true)?;
        }
        Ok(kept)
    }

    // The two ordinary app-death callers enter this tail only after the original
    // component cleanup returned normally. A service failure leaves ProcessNames,
    // its exact WPC and UID membership untouched, as AMS.cleanUpApplicationRecord.
    fn finish_service_death_cleanup(self: &Arc<Self>, death: &ProcessDeathResult,
        timeout_token: ObjectToken, permissions: &dyn ProcessPermissionProjection,
        provider_restart: bool) -> Result<bool, CallbackFailure> {
        self.finish_application_cleanup(death, timeout_token, permissions, provider_restart, None)
    }

    fn finish_application_cleanup(self: &Arc<Self>, death: &ProcessDeathResult,
        timeout_token: ObjectToken, permissions: &dyn ProcessPermissionProjection,
        mut provider_restart: bool, replacement: Option<ReplacementCleanup>)
        -> Result<bool, CallbackFailure> {
        let app = &death.record.record.record;
        self.process_changes.schedule_died(self, death.dead_process.pid,
            app.application_uid as i32)?;
        let allow_restart = self.handle_preceding_app_died(&death.record)?;
        self.clear_waiting_predecessor(&death.record);
        if replacement.map_or(false, |mode| mode.restarting) { return Ok(false); }
        // Keep the exact removed private row alive through ATMS/PID callbacks. This is
        // the original app local, not restored ProcessNames routing or a new root table.
        let mut removed_lease = self.pids.removed_record_lease(death.dead_process.pid, app);
        if !death.persistent_restart_required {
            if !replacement.map_or(false, |mode| mode.replacing_pid) {
                let mut global = self.state.lock();
                let state = &mut global.processes;
                if state.records.get(&app.key).map_or(false, |record| Arc::ptr_eq(&record.thread, app)) {
                    let mut removed = None;
                    let result = self.remove_process_name_retaining_locked(state, &app.key, &mut removed);
                    // The original PID table still owns app on any later throwing
                    // callback, not only an exception thrown by removeProcessName.
                    removed_lease.record = removed.map(Box::new);
                    result.map_err(ProcessStartError::into_callback_failure)?;
                }
            }
            self.activity_task_internal().map_err(ProcessStartError::into_callback_failure)?
                .clear_heavy_weight_process_if_equals(&death.record.window.handle())?;
        } else if replacement.is_some() && !app.removed.load(Ordering::SeqCst) {
            let mut global = self.state.lock();
            if !global.processes.persistent_starting_processes.iter()
                .any(|candidate| Arc::ptr_eq(candidate, app)) {
                global.processes.persistent_starting_processes.push(Arc::clone(app));
                provider_restart = true;
            }
        }
        self.state.lock().processes.processes_on_hold.retain(|key| key != &app.key);
        self.activity_task_internal().map_err(ProcessStartError::into_callback_failure)?
            .on_clean_up_application_record(&death.record.window.handle())?;
        self.note_process_died_reference_locked(app)?;

        // Native's existing persistent restart consumer still removes its stale PID
        // before starting again. Both branches are now after killServices/ATMS cleanup,
        // not an index>=0 cleanup prefix hidden in handleAppDied(index=-1).
        let pid = death.dead_process.pid;
        let clear_pid = || -> Result<(), CallbackFailure> {
            if pid > 0 && pid != std::process::id() as i32 {
                {
                    let mut global = self.state.lock();
                    let state = &mut global.processes;
                    if state.pids.with_locked_record(pid, |record| record)
                        .as_ref().map_or(false, |record| Arc::ptr_eq(record, app)) {
                        self.try_unmap_pid(state, pid, permissions)?;
                    }
                }
                if let Some(handler) = lock_unpoisoned(&self.timeout_events).clone() {
                    handler.handler().remove_callbacks_and_messages(Some(timeout_token))
                        .map_err(CallbackFailure::new)?;
                }
                app.set_pid(0);
                death.record.window.set_pid(0);
            }
            Ok(())
        };
        if provider_restart && allow_restart && !app.creation().isolated {
            if pid > 0 { self.remove_from_lmkd_and_record(pid); }
            if let Some(hooks) = self.lifecycle_hooks() {
                hooks.process_provider_restart(&death.record)?;
            }
            // cleanUpApplicationRecordLocked re-adds the SAME app only after
            // onCleanUpApplicationRecord/noteProcessDied. The retained private row is
            // the original allocation, not a ProcessStartSpec-created replacement.
            let (spec, generation) = {
                let mut global = self.state.lock();
                let state = &mut global.processes;
                if state.records.get(&app.key).map_or(false, |record|
                    !Arc::ptr_eq(&record.thread, app)) {
                    return Err(ProcessStartError::InvalidProcessStart(
                        "provider cleanup restart found a different ProcessRecord".to_owned())
                        .into_callback_failure());
                }
                if !state.records.contains_key(&app.key) {
                    let record = removed_lease.record.take().ok_or_else(||
                        ProcessStartError::InvalidProcessStart(
                            "provider cleanup restart lost its retained ProcessRecord".to_owned())
                            .into_callback_failure())?;
                    self.add_process_name_locked(state, *record)
                        .map_err(ProcessStartError::into_callback_failure)?;
                } else if replacement.is_some() {
                    // addProcessNameLocked removes/re-adds even this retained
                    // persistent/replacingPid app. Keep its exact private row on
                    // the PID lease if the original removal throws.
                    let mut removed = None;
                    let result = self.remove_process_name_retaining_locked(
                        state, &app.key, &mut removed);
                    removed_lease.record = removed.map(Box::new);
                    result.map_err(ProcessStartError::into_callback_failure)?;
                    let record = removed_lease.record.take().ok_or_else(||
                        ProcessStartError::InvalidProcessStart(
                            "replacement restart lost its retained ProcessRecord".to_owned())
                            .into_callback_failure())?;
                    self.add_process_name_locked(state, *record)
                        .map_err(ProcessStartError::into_callback_failure)?;
                }
                let record = state.records.get(&app.key).expect("re-added same provider app");
                (record.launch_spec.clone().ok_or_else(||
                    ProcessStartError::InvalidProcessStart(
                        "provider cleanup restart has no original launch inputs".to_owned())
                        .into_callback_failure())?, record.launch_package_generation)
            };
            app.set_pending_start(false);
            // ProcessList.startProcessLocked(app): remove old PID/start timeout only
            // after the original addProcessNameLocked and pendingStart=false prefix.
            clear_pid()?;
            self.release_generation(&death.dead_process);
            app.set_start_seq(0);
            if let Some(link) = app.death_link() { link.unlink_original()?; }
            app.set_death_link(None);
            app.dying_pid.store(0, Ordering::Relaxed);
            let authority = ProcessListAuthority { inner: Arc::clone(self) };
            let (result, retained) = {
                let mut global = self.state.lock();
                // This is the original direct startProcessLocked(app), not its
                // outer get-or-create/boot-hold overload.
                let result = authority.request_start_locked(&mut global.processes, true,
                    spec, generation, HostingRecord::new(HostingType::Restart,
                        Some(app.key.process_name.clone())), None);
                let retained = global.processes.records.get(&app.key)
                    .map(ProcessRecord::service_reference);
                (result, retained)
            };
            authority.complete_start_attempt(result, retained.as_ref())
                .map_err(ProcessStartError::into_callback_failure)?;
            return Ok(true);
        }
        clear_pid()?;
        // Generation bookkeeping is downstream of successful component cleanup.
        self.release_generation(&death.dead_process);
        if replacement.is_none() && !death.persistent_restart_required {
            self.state.lock().processes.remove_lru_record(app);
        }
        if replacement.is_none() && pid > 0 { self.remove_from_lmkd_and_record(pid); }
        drop(removed_lease);
        Ok(false)
    }

    fn note_other_kill(&self, kill: Option<AppExitInfoKill>) {
        let Some(kill) = kill else {
            return;
        };
        let Some(sink) = lock_unpoisoned(&self.app_exit_info).clone() else {
            lock_unpoisoned(&self.diagnostics).push(ProcessDiagnostic::AppExitInfoFailed {
                pid: kill.pid,
                start_seq: kill.start_seq,
                message: "AppExitInfo sink is not attached".to_owned(),
            });
            return;
        };
        if let Err(error) = sink.note_other_kill(kill.clone()) {
            lock_unpoisoned(&self.diagnostics).push(ProcessDiagnostic::AppExitInfoFailed {
                pid: kill.pid,
                start_seq: kill.start_seq,
                message: error.to_string(),
            });
        }
    }

    fn note_invalid_start(&self, raw: AppExitInfoKill) {
        let pid = raw.pid;
        let start_seq = raw.start_seq;
        let sink = lock_unpoisoned(&self.app_exit_info).clone();
        let result = AppExitInfoInvalidStart::from_process_list(raw).and_then(|note| {
            sink
                .ok_or_else(|| AppExitInfoError::InvalidEvent(
                    "AppExitInfo sink is not attached".to_owned(),
                ))?
                .note_invalid_start(note)
        });
        if let Err(error) = result {
            lock_unpoisoned(&self.diagnostics).push(ProcessDiagnostic::AppExitInfoFailed {
                pid,
                start_seq,
                message: error.to_string(),
            });
        }
    }

    /// Enqueues API-34's raw ProcessRecord-death note before canonical cleanup removes it.
    ///
    /// The caller holds the shared AMS state lock. Revalidate the complete process generation
    /// against that still-live canonical record; neither a bare PID nor an earlier snapshot may
    /// be used to reconstruct the AppExitInfo input after removal. The initial death note carries
    /// no inferred wait status: only AppExitInfo's real external-source receipt may refine it.
    #[allow(dead_code)] // Legacy diagnostic reader; canonical cleanup notes the same retained app.
    fn note_process_died_locked(&self, state: &ActivityManagerState, expected: &ProcessSnapshot) {
        let note = (|| {
            if expected.pid <= 0 || expected.start_seq == 0 {
                return Err("ProcessRecord death has no live process generation".to_owned());
            }
            let key = state
                .processes
                .pids
                .key(&expected.pid)
                .ok_or_else(|| "ProcessRecord death PID is no longer mapped".to_owned())?;
            if key != expected.key {
                return Err("ProcessRecord death PID belongs to another process".to_owned());
            }
            let record = state
                .processes
                .records
                .get(&key)
                .ok_or_else(|| "ProcessRecord death record is no longer live".to_owned())?;
            if record.pid() != expected.pid
                || record.thread.start_seq() != expected.start_seq
                || record.application_thread() != expected.application_thread
                || record.spec.start_uid != expected.key.uid
            {
                return Err("ProcessRecord death generation is stale or mismatched".to_owned());
            }
            let connection_group = state
                .services
                .oom_facts_for_process(&record.spec.key, uptime_millis())
                .connection_group;
            record
                .app_exit_info_process_died(connection_group)
                .map_err(|error| error.to_string())
        })();
        let note = match note {
            Ok(note) => note,
            Err(message) => {
                lock_unpoisoned(&self.diagnostics).push(ProcessDiagnostic::AppExitInfoFailed {
                    pid: expected.pid,
                    start_seq: expected.start_seq,
                    message,
                });
                return;
            }
        };
        let Some(sink) = lock_unpoisoned(&self.app_exit_info).clone() else {
            lock_unpoisoned(&self.diagnostics).push(ProcessDiagnostic::AppExitInfoFailed {
                pid: expected.pid,
                start_seq: expected.start_seq,
                message: "AppExitInfo sink is not attached".to_owned(),
            });
            return;
        };
        if let Err(error) = sink.note_process_died(note) {
            lock_unpoisoned(&self.diagnostics).push(ProcessDiagnostic::AppExitInfoFailed {
                pid: expected.pid,
                start_seq: expected.start_seq,
                message: error.to_string(),
            });
        }
    }

    /// The captured AppDeathRecipient app, not a reconstructed PID/name actor.
    /// The original raw fields are read after unlink/makeInactive and before
    /// this app's cleanup clears its process generation.
    fn note_process_died_reference_locked(&self, app: &Arc<ProcessRecordReference>)
        -> Result<(), CallbackFailure> {
        self.notify_watchdog_process(&app.key.process_name, app.pid(), false)?;
        let tracker = lock_unpoisoned(&self.app_exit_info_authority).clone().ok_or_else(||
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "ProcessList AppExitInfoTracker is not attached")))?;
        tracker.schedule_note_process_died(&ProcessRecordReportReference {
            record: Arc::clone(app) })
    }

    /// Queues the AppErrors-selected crash note for one ProcessList-captured generation.
    ///
    /// API-34's `scheduleNoteAppKill` is best-effort with respect to the exit-info ledger: an
    /// unavailable/not-yet-restored tracker does not change the crash policy or process-removal
    /// decision.  Keep that behavior here by recording a ProcessList diagnostic but not turning
    /// a ledger failure into a crash-path mutation or error return.
    fn note_managed_crash_kill(
        &self,
        classification: ProcessListManagedCrashExitClassification,
        kill: AppExitInfoKill,
    ) {
        let Some(sink) = lock_unpoisoned(&self.app_exit_info).clone() else {
            lock_unpoisoned(&self.diagnostics).push(ProcessDiagnostic::AppExitInfoFailed {
                pid: kill.pid,
                start_seq: kill.start_seq,
                message: "AppExitInfo sink is not attached".to_owned(),
            });
            return;
        };
        let result = match classification {
            ProcessListManagedCrashExitClassification::Managed => {
                AppExitInfoManagedCrash::from_process_list(kill.clone())
                    .and_then(|crash| sink.note_managed_crash(crash))
            }
            ProcessListManagedCrashExitClassification::Native => {
                AppExitInfoNativeCrash::from_process_list(kill.clone())
                    .and_then(|crash| sink.note_native_crash(crash))
            }
        };
        if let Err(error) = result {
            lock_unpoisoned(&self.diagnostics).push(ProcessDiagnostic::AppExitInfoFailed {
                pid: kill.pid,
                start_seq: kill.start_seq,
                message: error.to_string(),
            });
        }
    }

    fn kill_and_record(
        &self,
        pid: i32,
        uid: u32,
        start_seq: u64,
        reason: &str,
        app_exit_info: Option<AppExitInfoKill>,
    ) {
        self.kill_and_record_with_process_group(pid, uid, start_seq, reason, app_exit_info, true);
    }

    /// API-34 `ProcessRecord.killLocked(..., asyncKPG=true)` side effects for a ProcessList
    /// removal. The ProcessRecord has already been detached under the AMS lock; only the
    /// ProcessList-owned OS kill/group work remains here.
    fn kill_and_record_async_group(
        &self,
        pid: i32,
        uid: u32,
        start_seq: u64,
        reason: &str,
        app_exit_info: Option<AppExitInfoKill>,
    ) {
        self.kill_and_record_with_process_group(pid, uid, start_seq, reason, app_exit_info, false);
    }

    fn kill_and_record_with_process_group(
        &self,
        pid: i32,
        uid: u32,
        start_seq: u64,
        reason: &str,
        app_exit_info: Option<AppExitInfoKill>,
        synchronous_group: bool,
    ) {
        if pid <= 0 || u32::try_from(pid).ok() == Some(std::process::id()) {
            return;
        }
        // API-34 noteAppKill snapshots and queues the exit record before signalling the process.
        // AppExitInfo and process-group work share ActivityManager:kill, preserving that FIFO.
        self.note_other_kill(app_exit_info);
        self.kill_process_generation_only_and_record(pid, uid, start_seq, reason);
        if let Some(kernel) = lock_unpoisoned(&self.kernel).clone() {
            let result = if synchronous_group {
                kernel.kill_process_group_synchronously(uid, pid)
            } else {
                kernel.kill_process_group(uid, pid)
            };
            if let Err(message) = result {
                lock_unpoisoned(&self.diagnostics)
                    .push(ProcessDiagnostic::KillProcessGroupFailed { pid, uid, message });
            }
        }
    }

    fn kill_process_generation_only_and_record(
        &self,
        pid: i32,
        uid: u32,
        start_seq: u64,
        reason: &str,
    ) {
        if pid <= 0 || u32::try_from(pid).ok() == Some(std::process::id()) {
            return;
        }
        // ProcessRecord.killLocked and isProcStartValidLocked expose the reason at the
        // AMS process boundary. A stored diagnostic is not observable when the main
        // thread is synchronously waiting for this app to bind during systemReady.
        native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager", &format!(
            "Killing process pid={pid} uid={uid} startSeq={start_seq}: {reason}"
        ));
        if let Err(message) = self.spawner.kill_generation(pid, uid, start_seq, reason) {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "ActivityManager", &format!(
                "Failed to signal process pid={pid} uid={uid} startSeq={start_seq}: {message}"
            ));
            lock_unpoisoned(&self.diagnostics).push(ProcessDiagnostic::KillFailed {
                pid,
                uid,
                message,
            });
        }
    }

    fn kill_untracked_process_only_and_record(&self, pid: i32, uid: u32, reason: &str) {
        if pid <= 0 || u32::try_from(pid).ok() == Some(std::process::id()) {
            return;
        }
        if let Err(message) = self.spawner.kill(pid, uid, reason) {
            lock_unpoisoned(&self.diagnostics).push(ProcessDiagnostic::KillFailed {
                pid,
                uid,
                message,
            });
        }
    }

    /// Kills an inbound process which has no trustworthy ProcessRecord generation, preserving
    /// `finishAttachApplicationInner`'s caller-PID/UID rejection path.  Unlike a stored
    /// generation, this uses the production launcher's UID-checked PID signal before removing
    /// the caller's UID/PID process group, so PID reuse cannot redirect a stale-record cleanup
    /// onto an unrelated UID.
    fn kill_untracked_process_and_group_and_record(&self, pid: i32, uid: u32, reason: &str) {
        if pid <= 0 || u32::try_from(pid).ok() == Some(std::process::id()) {
            return;
        }
        self.kill_untracked_process_only_and_record(pid, uid, reason);
        if let Some(kernel) = lock_unpoisoned(&self.kernel).clone() {
            if let Err(message) = kernel.kill_process_group_synchronously(uid, pid) {
                lock_unpoisoned(&self.diagnostics)
                    .push(ProcessDiagnostic::KillProcessGroupFailed { pid, uid, message });
            }
        }
    }

    fn release_generation(&self, process: &ProcessSnapshot) {
        if process.pid > 0 && u32::try_from(process.pid).ok() != Some(std::process::id()) {
            self.spawner
                .release_generation(process.pid, process.key.uid, process.start_seq);
        }
    }

    fn remove_from_lmkd_and_record(&self, pid: i32) {
        let Some(kernel) = lock_unpoisoned(&self.kernel).clone() else {
            return;
        };
        if let Err(message) = kernel.remove_process_from_lmkd(pid) {
            lock_unpoisoned(&self.diagnostics)
                .push(ProcessDiagnostic::LmkdRemoveFailed { pid, message });
        }
    }
}

enum SpawnOutcome {
    AlreadyHandled,
    Stale,
    PackageStartabilityRejected {
        message: String,
    },
    Accepted {
        timeout_token: ObjectToken,
        replaced: Option<Box<ReplacedPidGeneration>>,
        process: Box<ProcessSnapshot>,
        app: ProcessServiceReference,
    },
}

struct ReplacedPidGeneration {
    occupied_by: ProcessKey,
    record: ProcessServiceReference,
}

/// ProcessList authority driven by AMS's exact `procStart` and main Handler locations.
#[derive(Clone)]
pub struct ProcessListAuthority {
    pub(crate) inner: Arc<ProcessListInner>,
}

/// Original inward owner link; escaped work upgrades it before enqueue and retains the lease.
#[derive(Clone)]
pub struct ProcessListBinding(Weak<ProcessListInner>);

impl ProcessListBinding {
    /// Retains the same ProcessList owner, without resolving a PID or allocating a replacement.
    pub fn retain(&self) -> Option<ProcessListAuthority> {
        self.0.upgrade().map(|inner| ProcessListAuthority { inner })
    }
}

/// The two distinct AMS boot gates consulted by broadcast ProcessList startup.
#[derive(Clone, Copy)]
pub(crate) struct BroadcastBootStartState {
    pub(crate) processes_ready: bool,
    pub(crate) allow_while_booting: bool,
}

impl ProcessListAuthority {
    /// Captures original inward error-dialog fields while the caller holds their real roots.
    /// Promotion never consults ProcessMap, a PID generation or a current-process authority.
    #[cfg(target_os = "android")]
    pub fn anr_dialog_binding(&self, process: &ProcessAnrReference) -> ProcessAnrBinding {
        ProcessAnrBinding(Arc::new(ProcessAnrInwardFields {
            record: Arc::downgrade(&process.record.record),
            window: process._window.binding(), owner: ProcessListBinding(Arc::downgrade(&self.inner)) }))
    }

    /// Original updateCoreSettingsLOSP: reverse live LRU, every non-null
    /// mThread, same mProcLock across each one-way Binder call. Only the
    /// original RemoteException family is ignored, not a Bundle writer failure.
    pub fn update_core_settings(&self,
        mut update: impl FnMut(&SpIBinder) -> Result<(), CoreSettingsCallbackError>)
        -> Result<(), CallbackFailure> {
        let _process = self.inner.lru.process_lock.lock();
        let mut index = lock_unpoisoned(&self.inner.lru.entries).len();
        while index != 0 {
            index -= 1;
            let entry = lock_unpoisoned(&self.inner.lru.entries)[index].clone();
            if let Some(thread) = entry.get() {
                match update(&thread) {
                    Ok(()) => (),
                    Err(CoreSettingsCallbackError::Binder(status)) if status.is_remote_transport_failure() => (),
                    Err(CoreSettingsCallbackError::Binder(status)) => return Err(
                        native_framework::native_binder_death::failure::status_to_callback_failure(status)),
                    Err(CoreSettingsCallbackError::Original(failure)) => return Err(failure),
                }
            }
        }
        Ok(())
    }
    /// Same AMS.killPids candidate/H path. The facade performs its SYSTEM_UID
    /// check before this owner call; the return value denotes selected candidates,
    /// not completion of the later Runnable or successful kernel signals.
    pub fn kill_pids_for_surface(&self, pids: &[i32], reason: Option<&str>, secure: bool)
        -> Result<bool, CallbackFailure> {
        let reason = reason.unwrap_or("Unknown");
        let candidates = self.inner.pids.kill_candidates(pids, secure, reason);
        let selected = !candidates.is_empty();
        if selected {
            let handler = lock_unpoisoned(&self.inner.timeout_events).as_ref()
                .map(|typed| typed.handler().clone()).ok_or_else(|| CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Other, "AMS MainHandler is not attached")))?;
            let inner = Arc::clone(&self.inner);
            let reason = reason.to_owned();
            match HandlerExecutor::new(&handler).execute_fallible(move || {
                let _owner = inner.state.lock_owner();
                let count = candidates.len();
                for record in candidates.iter().take(count) {
                    inner.kill_surface_candidate_locked(record, &reason)?;
                }
                Ok(())
            }) {
                // Handler.post's false is ignored by AMS.killPids. An original
                // unchecked failure is not that Boolean outcome.
                Ok(()) | Err(HandlerError::QueueClosed) => {},
                Err(HandlerError::CallbackFailed(failure)) => return Err(failure),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        Ok(selected)
    }
    /// Creates an inward member binding, never a weak replacement for an escaped consumer.
    pub fn binding(&self) -> ProcessListBinding {
        ProcessListBinding(Arc::downgrade(&self.inner))
    }
    fn app_profiler(&self) -> Option<Arc<super::app_profiler::AppProfiler>> {
        self.inner.app_profiler()
    }
    /// WindowProcessListener.getCpuTime reads this retained ProcessRecord's live mPid,
    /// without a PID-map lookup or an additional AMS/mProcLock interval.
    pub fn cpu_time_for_process(&self, record: &ProcessRecordReportReference)
        -> Result<i64, CallbackFailure> {
        let profiler = self.app_profiler().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Unsupported,
                "ProcessRecord AppProfiler owner is not attached")))?;
        profiler.cpu_time_for_pid(record.record.pid())
    }

    /// Original ProcessRecord.clearProfilerIfNeeded uses the same AMS AppProfiler and
    /// constructor-captured nullable ATMI, without a record/PID-map lookup.
    pub fn clear_profiler_for_window(&self) -> Result<(), CallbackFailure> {
        let profiler = self.app_profiler().ok_or_else(|| CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::Other,
                "ProcessRecord lost its original AMS AppProfiler member root")))?;
        let internal = self.cached_activity_task_internal();
        profiler.clear_profiler_from_window(internal.as_ref())
    }

    pub fn attach_cpu_profiler(&self, profiler: &Arc<super::app_profiler::AppProfiler>)
        -> Result<(), String> {
        let mut current = lock_unpoisoned(&self.inner.cpu_profiler);
        if current.is_some() { return Err("ProcessList CPU profiler already attached".into()); }
        *current = Some(Arc::downgrade(profiler));
        Ok(())
    }
    pub(crate) fn account_cpu_sample(&self, pid: i32, user_ms: i32, system_ms: i32)
        -> Option<(u32, String)> {
        self.inner.pids.account_cpu_sample(pid, user_ms, system_ms)
    }
    /// Original mServices member binding; the same AMS owner retains the strong Services root.
    pub(crate) fn attach_active_services_for_process_start(
        &self, services: &Arc<super::services::ActiveServicesInner>) {
        let mut member = lock_unpoisoned(&self.inner.active_services);
        assert!(member.is_none(), "ProcessList ActiveServices member already initialized");
        *member = Some(Arc::downgrade(services));
    }

    /// Original mAppsInBackgroundRestricted.size(), not a filtered LRU traversal.
    pub(crate) fn background_restricted_count(&self) -> usize {
        lock_unpoisoned(&self.inner.apps_in_background_restricted).len()
    }

    /// Original ArraySet.valueAt, returning the same escaping ProcessRecord lease.
    pub(crate) fn background_restricted_record_at(&self, index: usize)
        -> Result<ProcessServiceReference, CallbackFailure> {
        let app = lock_unpoisoned(&self.inner.apps_in_background_restricted)
            .get(index).cloned();
        app.ok_or_else(|| native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("Array index out of range: {index}").to_utf16_vec())))
    }

    /// Original AppStateTracker callback consumer. The UID member lifecycle must be ported
    /// here before this runtime branch can execute; OOM's aggregate is not a substitute.
    pub(crate) fn update_background_restricted_for_uid_package_locked(
        &self, _uid: i32, _package: Option<&str>, _restricted: bool,
    ) -> Result<(), String> {
        Err("ProcessList UID member/background-restriction update path unfinished".to_owned())
    }

    /// Original UPDATE_TIME_ZONE walk: reverse LRU, including every non-null mThread.
    /// Only mProcLock spans callbacks; no AMS lock, process snapshot, readiness or killed filter.
    pub(crate) fn update_time_zones(
        &self, mut update: impl FnMut(&SpIBinder) -> binder::Result<()>,
    ) -> binder::Result<()> {
        let _process = self.inner.lru.process_lock.lock();
        let mut index = lock_unpoisoned(&self.inner.lru.entries).len();
        while index != 0 {
            index -= 1;
            let entry = lock_unpoisoned(&self.inner.lru.entries)[index].clone();
            if let Some(thread) = entry.get() {
                if let Err(status) = update(&thread) {
                    if status.exception_code() != binder::ExceptionCode::TRANSACTION_FAILED {
                        return Err(status);
                    }
                    native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager",
                        &format!("Failed to update time zone for: {}", entry.key.process_name));
                }
            }
        }
        Ok(())
    }

    /// AMS MainHandler message 49: mProcLock, then mPidsSelfLocked in ascending PID order.
    /// The outbound call happens while both monitors remain held. Only RemoteException is
    /// ignored for one app; a local Binder/service failure aborts the Handler callback.
    pub fn notify_cleartext_network(&self, uid: i32,
        mut notify: impl FnMut(&SpIBinder) -> binder::Result<()>) -> binder::Result<()> {
        let _process = self.inner.lru.process_lock.lock();
        self.inner.pids.for_each_cleartext_thread(uid, |thread| {
            match notify(thread) {
                Ok(()) => Ok(()),
                Err(status) if status.is_remote_transport_failure() => Ok(()),
                Err(status) => Err(status),
            }
        })
    }

    pub(crate) fn same_authority(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }

    pub fn new(
        proc_start_handler: &Handler,
        activity_manager_main_handler: &Handler,
        spawner: Arc<dyn ProcessSpawner>,
        process_lock: Arc<parking_lot::ReentrantMutex<()>>,
    ) -> Self {
        Self::new_with_shared_state(
            proc_start_handler,
            activity_manager_main_handler,
            spawner,
            PROCESS_START_TIMEOUT_MILLIS,
            PROCESS_START_TIMEOUT_MILLIS,
            SharedActivityManagerState::with_process_lock(process_lock),
        )
    }

    #[doc(hidden)]
    pub fn new_with_timeout(
        proc_start_handler: &Handler,
        activity_manager_main_handler: &Handler,
        spawner: Arc<dyn ProcessSpawner>,
        start_timeout_millis: u64,
    ) -> Self {
        Self::new_with_timeouts(
            proc_start_handler,
            activity_manager_main_handler,
            spawner,
            start_timeout_millis,
            start_timeout_millis,
        )
    }

    #[doc(hidden)]
    pub fn new_with_timeouts(
        proc_start_handler: &Handler,
        activity_manager_main_handler: &Handler,
        spawner: Arc<dyn ProcessSpawner>,
        start_timeout_millis: u64,
        wrapper_start_timeout_millis: u64,
    ) -> Self {
        Self::new_with_shared_state(
            proc_start_handler,
            activity_manager_main_handler,
            spawner,
            start_timeout_millis,
            wrapper_start_timeout_millis,
            SharedActivityManagerState::default(),
        )
    }

    fn new_with_shared_state(
        proc_start_handler: &Handler,
        activity_manager_main_handler: &Handler,
        spawner: Arc<dyn ProcessSpawner>,
        start_timeout_millis: u64,
        wrapper_start_timeout_millis: u64,
        state: SharedActivityManagerState,
    ) -> Self {
        let (lru, process_names, pids) = {
            let global = state.lock();
            (global.processes.lru.clone(), Arc::clone(&global.processes.records.names),
                global.processes.pids.clone())
        };
        let inner = Arc::new(ProcessListInner {
            #[cfg(target_os = "android")]
            oom_levels: Arc::new(Mutex::new(super::process_oom::OomLevels::default())),
            proc_state_sequence: AtomicI64::new(0),
            process_changes: process_changes::ProcessChanges::new(),
            state,
            pids,
            lru,
            process_names,
            spawner,
            start_events: Mutex::new(None),
            predecessor_events: Mutex::new(None),
            process_kill_timeout_source: Mutex::new(None),
            timeout_events: Mutex::new(None),
            start_timeout_millis,
            wrapper_start_timeout_millis,
            lifecycle_hooks: Mutex::new(None),
            activity_task: Mutex::new(None),
            uid_state: Mutex::new(None),
            uid_effects: Mutex::new(None),
            uid_allowlists: Mutex::new(None),
            compat: Mutex::new(None),
            storage: Mutex::new(None),
            kernel: Mutex::new(None),
            permission_projection: Mutex::new(None),
            package: Mutex::new(None),
            package_startability: Mutex::new(None),
            start_failure_cleanup: Mutex::new(None),
            active_services: Mutex::new(None),
            apps_in_background_restricted: Mutex::new(Vec::new()),
            app_exit_info: Mutex::new(None),
            cpu_profiler: Mutex::new(None),
            app_exit_info_authority: Mutex::new(None),
            #[cfg(target_os="android")]
            error_dialog_handler: Mutex::new(None),
            diagnostics: Mutex::new(Vec::new()),
        });
        *lock_unpoisoned(&inner.start_events) =
            Some(proc_start_handler.typed(Arc::new(StartDispatcher {
                inner: Arc::downgrade(&inner),
            })));
        *lock_unpoisoned(&inner.predecessor_events) = Some(proc_start_handler.typed(
            Arc::new(PredecessorDispatcher { inner: Arc::downgrade(&inner) })));
        *lock_unpoisoned(&inner.timeout_events) = Some(activity_manager_main_handler.typed(
            Arc::new(TimeoutDispatcher {
                inner: Arc::downgrade(&inner),
            }),
        ));
        Self { inner }
    }

    pub fn attach_process_kill_timeout_source(&self, source: Arc<dyn ProcessKillTimeoutSource>)
        -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.process_kill_timeout_source);
        if slot.is_some() { return Err("ProcessList kill-timeout Constants already attached".into()); }
        *slot = Some(Arc::downgrade(&source));
        Ok(())
    }

    /// Same original AMS asynchronous UiHandler, not another handler/Looper allocation.
    pub fn attach_process_change_ui_handler(&self, handler: &Handler) -> Result<(), String> {
        self.inner.process_changes.attach_handler(handler)
    }

    /// Original ProcessList.enqueueProcessChangeItemLocked followed by OOM's field updates.
    pub(crate) fn enqueue_foreground_activities_change(&self, pid: i32, application_uid: i32,
        foreground: bool) -> Result<(), CallbackFailure> {
        self.inner.process_changes.enqueue_foreground_activities(&self.inner,
            pid, application_uid, foreground)
    }

    /// Original AMS.updateProcessForegroundLocked, using AMS's same monitor and fields.
    /// Each internal callback precedes the PSR write; no Rust field borrow crosses it.
    pub(crate) fn update_process_foreground_locked(&self, app: &ProcessServiceReference,
        foreground: bool, types: u32, has_none: bool) -> Result<(), CallbackFailure> {
        let state = &self.inner.state;
        let _ams = state.lock_owner();
        let changed = foreground != app.oom_has_foreground_services();
        if !changed && app.are_foreground_service_types_same(types, has_none) { return Ok(()); }
        if changed {
            let count = state.lock().foreground_services.listeners.len();
            for index in (0..count).rev() {
                let listener = state.lock().foreground_services.listeners[index].clone();
                listener.on_foreground_service_state_changed(&app.base_package_for_oom(),
                    app.application_uid() as i32, app.pid(), foreground)?;
            }
        }
        app.set_oom_foreground_services(foreground, types, has_none);
        let package = app.base_package_for_oom();
        let uid = app.application_uid();
        let key = (package.clone(), uid);
        let mut records = state.lock().foreground_services.packages.get(&key).cloned();
        if foreground {
            if records.is_none() {
                let list = Arc::new(Mutex::new(Vec::new()));
                state.lock().foreground_services.packages.insert(key, list.clone());
                records = Some(list);
            }
            let records = records.expect("foreground list allocated");
            let added = {
                let mut records = lock_unpoisoned(&records);
                if records.iter().any(|record| record.same_record(app)) { false }
                else { records.push(app.clone()); true }
            };
            if added {
                let battery = lock_unpoisoned(&self.inner.uid_effects).as_ref()
                    .map(|(battery, _)| battery.clone())
                    .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
                battery.note_foreground_event(0x8000 | 2, &package, uid as i32)?;
            }
        } else if let Some(records) = records {
            // Keep the original ArrayList allocation alive across BatteryStats: a
            // reentrant callback must be observed by the post-call size/remove test.
            let removed = {
                let mut records = lock_unpoisoned(&records);
                records.iter().position(|record| record.same_record(app))
                    .map(|index| records.remove(index))
            };
            if let Some(removed) = removed {
                let battery = lock_unpoisoned(&self.inner.uid_effects).as_ref()
                    .map(|(battery, _)| battery.clone())
                    .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
                battery.note_foreground_event(0x4000 | 2, &package, uid as i32)?;
                let retired = if lock_unpoisoned(&records).is_empty() {
                    state.lock().foreground_services.packages.remove(&key)
                } else { None };
                drop(retired);
                drop(removed);
            }
        }
        app.set_reported_foreground_service_types(types);
        self.inner.process_changes.enqueue_foreground_services(&self.inner,
            app.pid(), app.application_uid() as i32, types as i32)
    }

    /// Original ProcessList callback collection; outer AMS permission checks remain at its
    /// actual registerProcessObserver entry, not on this internal list operation.
    pub fn register_process_observer(&self, observer: binder::Strong<dyn
        native_activity_manager_compat_aidl::aidl::android::app::IProcessObserver::IProcessObserver>)
        -> binder::Result<bool> {
        self.inner.process_changes.register(observer)
    }

    pub fn unregister_process_observer(&self, observer: &binder::SpIBinder)
        -> binder::Result<bool> {
        self.inner.process_changes.unregister(observer)
    }

    #[allow(dead_code)] // Original ProcessList observer dispatcher; no fabricated caller.
    pub(crate) fn schedule_dispatch_process_died(&self, pid: i32, uid: i32)
        -> Result<(), CallbackFailure> {
        self.inner.process_changes.schedule_died(&self.inner, pid, uid)
    }

    /// Attaches the early-constructed PlatformCompat owner before any application start.
    pub fn attach_compat_source(&self, source: Arc<dyn ProcessCompatSource>) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.compat);
        if slot.is_some() {
            return Err("ProcessList PlatformCompat source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    pub(crate) fn oom_compat_source(&self) -> Result<Arc<dyn ProcessCompatSource>, CallbackFailure> {
        lock_unpoisoned(&self.inner.compat).clone()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)
    }

    /// Caches AMS.mAtmInternal's one live LocalService lease at its original constructor slot.
    /// The factory retains the same ATMS instance and constructs each WPC in ProcessRecord's
    /// original constructor, under the caller's AMS monitor.
    pub fn attach_activity_task_processes(&self, internal: Option<ActivityTaskManagerInternal>,
        factory: Arc<dyn ProcessWindowControllerFactory>,
        uid_permission: Arc<dyn ProcessUidPermissionQuery>) -> Result<(), String> {
        if !self.inner.state.lock().processes.records.is_empty() {
            return Err("AMS ProcessRecords already exist before mAtmInternal attachment".to_owned());
        }
        let mut slot = lock_unpoisoned(&self.inner.activity_task);
        if slot.is_some() {
            return Err("AMS mAtmInternal was already attached".to_owned());
        }
        *slot = Some(ActivityTaskProcessBinding { internal, factory, uid_permission });
        Ok(())
    }

    /// Shares AMS.mActiveUids with ProcessList at its original constructor boundary.
    pub fn attach_uid_state(&self, uid_state: Arc<UidStateAuthority>) -> Result<(), String> {
        if !self.inner.state.lock().processes.records.is_empty() {
            return Err("AMS ProcessRecords already exist before UID-state attachment".to_owned());
        }
        let mut slot = lock_unpoisoned(&self.inner.uid_state);
        if slot.is_some() { return Err("AMS UID state already attached".to_owned()); }
        *slot = Some(uid_state);
        Ok(())
    }

    /// Retains the same BatteryStats and AppOps owner instances used by AMS elsewhere.
    pub fn attach_uid_process_effects(&self, battery: Arc<dyn ProcessUidBatteryEffects>,
        app_ops: Arc<dyn ProcessUidAppOpsEffects>) -> Result<(), String> {
        if !self.inner.state.lock().processes.records.is_empty() {
            return Err("AMS ProcessRecords already exist before UID effects attachment".to_owned());
        }
        let mut slot = lock_unpoisoned(&self.inner.uid_effects);
        if slot.is_some() { return Err("AMS UID effects already attached".to_owned()); }
        *slot = Some((battery, app_ops));
        Ok(())
    }

    /// Binds the two distinct AMS allowlist sources before setSystemProcess's first UidRecord.
    pub fn attach_uid_allowlists(&self, device_idle: ActivityManagerDeviceIdleAuthority,
        pending: PendingTempAllowlists) -> Result<(), String> {
        if !self.inner.state.lock().processes.records.is_empty() {
            return Err("AMS ProcessRecords already exist before UID allowlist attachment".to_owned());
        }
        let mut slot = lock_unpoisoned(&self.inner.uid_allowlists);
        if slot.is_some() { return Err("AMS UID allowlists already attached".to_owned()); }
        *slot = Some((device_idle, pending));
        Ok(())
    }

    /// Attaches StorageManager's lock-free process-start projection exactly once.
    pub fn attach_storage_source(
        &self,
        source: Arc<dyn ProcessStorageSource>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.storage);
        if slot.is_some() {
            return Err("ProcessList Storage source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    /// Attaches ProcessList's one lmkd/process-group authority during AMS construction.
    pub fn attach_kernel_source(&self, source: Arc<dyn ProcessKernelSource>) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.kernel);
        if slot.is_some() {
            return Err("ProcessList kernel source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    /// Attaches the one AMS PID-permission projection before system_server or an app is mapped.
    pub fn attach_permission_projection(
        &self,
        projection: Arc<dyn ProcessPermissionProjection>,
    ) -> Result<(), String> {
        if !self.inner.state.lock().processes.pids.is_empty() {
            return Err("ProcessList already contains live PIDs".to_owned());
        }
        let mut slot = lock_unpoisoned(&self.inner.permission_projection);
        if slot.is_some() {
            return Err("ProcessList PID-permission projection is already attached".to_owned());
        }
        *slot = Some(projection);
        Ok(())
    }

    /// Attaches PackageManager's lock-free snapshot projection before the first process record.
    /// It supplies both `addPackageDependency` visibility and PackageFreezer state used while
    /// killing dependency-only processes.
    pub fn attach_package_source(
        &self,
        source: Arc<dyn ProcessPackageVisibilitySource>,
    ) -> Result<(), String> {
        if !self.inner.state.lock().processes.records.is_empty() {
            return Err("ProcessList already contains process records".to_owned());
        }
        let mut slot = lock_unpoisoned(&self.inner.package);
        if slot.is_some() {
            return Err("ProcessList Package source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    /// Attaches D02's one `checkPackageStartable` source before the first app start sequence.
    ///
    /// The source returns only an opaque, generation-bound receipt; it cannot inspect or mutate
    /// ProcessList.  The receipt stays on the pending ProcessRecord until the one final
    /// revalidation directly before PID publication.
    pub fn attach_package_startability_source(
        &self,
        source: Arc<dyn ProcessPackageStartabilitySource>,
    ) -> Result<(), String> {
        if self
            .inner
            .state
            .lock()
            .processes
            .records
            .values()
            .any(|record| record.thread.start_seq() != 0)
        {
            return Err(
                "ProcessList already contains an application process generation".to_owned(),
            );
        }
        let mut slot = lock_unpoisoned(&self.inner.package_startability);
        if slot.is_some() {
            return Err("ProcessList Package startability source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    /// Attaches ProcessList's one AppExitInfoTracker sink before application processes start.
    pub fn attach_app_exit_info_sink(&self, sink: Arc<dyn AppExitInfoSink>) -> Result<(), String> {
        if self
            .inner
            .state
            .lock()
            .processes
            .records
            .values()
            .any(|record| record.thread.start_seq() != 0)
        {
            return Err(
                "ProcessList already contains an application process generation".to_owned(),
            );
        }
        let mut slot = lock_unpoisoned(&self.inner.app_exit_info);
        if slot.is_some() || lock_unpoisoned(&self.inner.app_exit_info_authority).is_some() {
            return Err("ProcessList AppExitInfo sink is already attached".to_owned());
        }
        *slot = Some(sink);
        Ok(())
    }

    /// Attaches the real AppExitInfoTracker authority for both ProcessList kill notes and the
    /// API-34 zygote unsolicited SIGCHLD path.
    ///
    /// This concrete attachment is the production path. It atomically installs clones of the
    /// same authority in the existing kill sink and the non-replaceable zygote consumer slot, so
    /// those paths cannot drift to distinct exit-info state owners.
    pub fn attach_app_exit_info_authority(
        &self,
        authority: AppExitInfoAuthority,
    ) -> Result<(), String> {
        if self
            .inner
            .state
            .lock()
            .processes
            .records
            .values()
            .any(|record| record.thread.start_seq() != 0)
        {
            return Err(
                "ProcessList already contains an application process generation".to_owned(),
            );
        }
        let mut sink = lock_unpoisoned(&self.inner.app_exit_info);
        let mut concrete = lock_unpoisoned(&self.inner.app_exit_info_authority);
        if sink.is_some() || concrete.is_some() {
            return Err("ProcessList AppExitInfo authority is already attached".to_owned());
        }
        *sink = Some(Arc::new(authority.clone()));
        *concrete = Some(authority);
        Ok(())
    }

    /// Attaches PackageManager's isolated-UID ownership map before the first isolated process.
    pub fn attach_isolated_uid_source(
        &self,
        source: Arc<dyn ProcessIsolatedUidSource>,
    ) -> Result<(), String> {
        let mut global = self.inner.state.lock();
        let state = &mut global.processes;
        if state.records.values().any(|record| record.spec.isolated) {
            return Err("ProcessList already contains an isolated process".to_owned());
        }
        if state.isolated_uid_source.is_some() {
            return Err("ProcessList Package isolated-UID source is already attached".to_owned());
        }
        state.isolated_uid_source = Some(source);
        Ok(())
    }

    pub fn reset_compat_reporting(&self, uid: u32) -> Result<(), String> {
        lock_unpoisoned(&self.inner.compat)
            .clone()
            .ok_or_else(|| "ProcessList PlatformCompat source is not attached".to_owned())?
            .reset_reporting(uid).map_err(|error| error.to_string())
    }

    /// Original systemReady PID selection followed by its separate AMS cleanup interval.
    /// Only the real empty selection can currently complete. The old local removal algorithm
    /// omitted BatteryStats/ATMS/kill ordering, so it must not mutate records as a substitute.
    pub fn complete_pre_ready_process_cleanup(&self) -> Result<usize, String> {
        let selected = self.inner.pids.boot_update_processes();
        let _ams = self.inner.state.lock_owner();
        if !selected.is_empty() {
            return Err(format!(
                "AMS removeProcessLocked(true,false,OTHER,SYSTEM_UPDATE_DONE) is unfinished for {} selected update processes",
                selected.len()));
        }
        // Original mProcessesReady assignment remains in the same AMS cleanup interval. This
        // is not Android boot completion; later ATMS/settings/goingCallback work is still required.
        self.inner.state.lock().processes_ready = true;
        Ok(0)
    }

    /// Installs system_server's already-running process record before other owners start.
    pub fn install_system_process(
        &self,
        spec: ProcessStartSpec,
        launch_package_generation: u64,
        hosting: HostingRecord,
        pid: i32,
        application_thread: SpIBinder,
    ) -> Result<(), ProcessStartError> {
        self.commit_system_process(
            spec,
            launch_package_generation,
            hosting,
            pid,
            application_thread,
            || (),
        )
    }

    /// Installs the already-running system process and executes its first OOM pass under the same
    /// AMS monitor, matching `ActivityManagerService.setSystemProcess`. The Rust data borrow
    /// ends before the OOM callback so original in-process callbacks can reenter that monitor.
    pub(crate) fn commit_system_process<T>(
        &self,
        spec: ProcessStartSpec,
        launch_package_generation: u64,
        hosting: HostingRecord,
        pid: i32,
        application_thread: SpIBinder,
        commit: impl FnOnce() -> T,
    ) -> Result<T, ProcessStartError> {
        if pid <= 0 {
            return Err(ProcessStartError::InvalidPid(pid));
        }
        validate_process_start_spec(&spec)?;
        if launch_package_generation == 0 {
            return Err(ProcessStartError::InvalidProcessStart(
                "system process launch Package generation is zero".to_owned(),
            ));
        }
        let permissions = self
            .inner
            .permission_projection()
            .ok_or(ProcessStartError::PermissionProjectionUnavailable)?;
        let _owner = self.inner.state.lock_owner();
        let mut global = self.inner.state.lock();
        let state = &mut global.processes;
        if state.pids.contains_key(&pid) {
            return Err(ProcessStartError::DuplicatePid(pid));
        }
        let key = spec.key.clone();
        let denied_permissions = spec.denied_permissions.clone();
        if state.records.contains_key(&key) {
            return Err(ProcessStartError::InvalidProcessStart(format!(
                "process {} with UID {} is already installed",
                key.process_name, key.uid
            )));
        }
        let reference = ProcessRecordReference::new(key.clone(), spec.package_uid, spec.sdk_sandbox, spec.isolated,
            state.lru.process_lock.clone(),
            None, 0, spec.application_info_flags,
            spec.package_name.clone(), spec.long_version_code,
            vec![spec.package_name.clone()]);
        let creation = ProcessRecordCreationInfo::from_launch(&spec);
        let window_process = self.inner.construct_window_process(&creation, &reference)?;
        if spec.persistent { window_process.set_persistent(true); }
        self.inner.add_process_name_locked(state, ProcessRecord {
                thread: {
                    reference.set_hosting(hosting);
                    reference.set_start_seq(0);
                    reference.set_pending_start(false);
                    reference.set_death_link(None);
                    Arc::clone(&reference)
                },
                window_process,
                spec: reference.initialize_creation(creation),
                launch_spec: Some(spec),
                persistent_application: None,
                broadcast_launch: None,
                launch_package_generation,
                package_startability_receipt: None,
                attached: true,
                providers: ProcessProviderRecord::default(),
                using_wrapper: false,
                in_full_backup: false,
                hosting_backup: false,
                lru_fields: ProcessLruReference::new(&reference, uptime_millis()),
                process_state: ProcessStateRecord::from_snapshot(&reference, ProcessStateSnapshot {
                    max_adj: SYSTEM_ADJ,
                    current_scheduling_group: SCHED_GROUP_DEFAULT,
                    set_sched_group: SCHED_GROUP_DEFAULT,
                    ..ProcessStateSnapshot::default()
                }),
                timeout_token: ObjectToken::new(),
            })?;
        let record = state.records.get_mut(&key).expect("addProcessNameLocked lost system record");
        // AMS.setSystemProcess performs these on the same ProcessRecord after addProcessName.
        record.window_process.set_persistent(true);
        record.set_pid(pid);
        let same_process_handler = if pid == std::process::id() as i32 {
            Some(crate::native_fg_thread::FgThread::process_shared()
                .map_err(|error| ProcessStartError::InvalidProcessStart(
                    format!("creating SameProcessApplicationThread FgThread failed: {error}")))?
                .handler())
        } else { None };
        lock_unpoisoned(&record.thread.fields).same_process_handler = same_process_handler;
        if let Some(profiler) = self.app_profiler() {
            profiler.process_stats_active(&ProcessPssProfile(Arc::clone(&record.thread)),
                &application_thread)
                .map_err(|error| ProcessStartError::InvalidProcessStart(
                    format!("system ProcessStats tracker activation failed: {error}")))?;
        }
        record.thread.set(Some(application_thread.clone()));
        record.window_process.set_thread(Some(application_thread))
            .map_err(ProcessStartError::WindowProcess)?;
        let reference = Arc::clone(&record.thread);
        self.inner.map_pid(state, pid, reference, &denied_permissions, permissions.as_ref());
        state.touch_lru_process(&key);
        drop(global);
        Ok(commit())
    }

    pub fn request_start(
        &self,
        spec: ProcessStartSpec,
        launch_package_generation: u64,
        hosting: HostingRecord,
    ) -> Result<ProcessStartDisposition, ProcessStartError> {
        let _owner = self.inner.state.lock_owner();
        let key = spec.key.clone();
        let (result, app) = {
            let mut global = self.inner.state.lock();
            let processes_ready = global.processes_ready;
            let result = self.request_start_locked(&mut global.processes, processes_ready,
                spec, launch_package_generation, hosting, None);
            let app = global.processes.records.get(&key).map(ProcessRecord::service_reference);
            (result, app)
        };
        self.complete_start_attempt(result, app.as_ref())
    }

    pub(crate) fn complete_start_attempt(&self, result: Result<ProcessStartDisposition, ProcessStartError>,
        app: Option<&ProcessServiceReference>) -> Result<ProcessStartDisposition, ProcessStartError> {
        let Err(error) = result else { return result; };
        if !error.caught_by_start_runtime_exception() { return Err(error); }
        let app = app.ok_or_else(|| ProcessStartError::InvalidProcessStart(
            "start-process catch lost its original ProcessRecord".to_owned()))?;
        self.inner.log_start_failure(app, &error).map_err(ProcessStartError::StartFailureCleanup)?;
        self.inner.force_stop_start_failure(app).map_err(ProcessStartError::StartFailureCleanup)?;
        Ok(ProcessStartDisposition::StartFailed)
    }

    /// ActiveServices' original outer startProcessLocked return: a recovered
    /// RuntimeException is null, not a process waiting for attach. The same AMS
    /// monitor remains held while only the short mutable-state borrow is ended.
    pub(crate) fn request_service_start(&self, mut spec: ProcessStartSpec,
        generation: u64, hosting: HostingRecord) -> Result<Option<ProcessKey>, ProcessStartError> {
        let _ams = self.inner.state.lock_owner();
        let isolated = spec.isolated;
        let (result, app, key) = {
            let mut global = self.inner.state.lock();
            let processes_ready = global.processes_ready;
            if isolated {
                self.allocate_isolated_start_spec(&mut global.processes, &mut spec)?;
            }
            let key = spec.key.clone();
            let result = self.request_start_locked(&mut global.processes, processes_ready,
                spec, generation, hosting, None);
            let app = global.processes.records.get(&key).map(ProcessRecord::service_reference);
            if isolated && result.is_err() && app.is_none() {
                global.processes.release_isolated_uid(key.uid);
            }
            (result, app, key)
        };
        let disposition = self.complete_start_attempt(result, app.as_ref())?;
        Ok((disposition != ProcessStartDisposition::StartFailed).then_some(key))
    }

    /// Binds AMS's existing lifecycle endpoint without retaining an authority cycle.
    pub fn attach_start_failure_cleanup(&self, cleanup: &Arc<dyn ProcessStartFailureCleanup>)
        -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.start_failure_cleanup);
        if slot.as_ref().and_then(Weak::upgrade).is_some() {
            return Err("ProcessList start-failure cleanup is already attached".to_owned());
        }
        *slot = Some(Arc::downgrade(cleanup));
        Ok(())
    }

    /// API-34 ActivityManagerInternal.startProcess from ATMS.mH. The activity's `isTop`
    /// argument and hosting string are selected from the same original condition; keep both
    /// inputs explicit at this boundary before the canonical ProcessList start path.
    pub fn request_activity_start(&self, spec: ProcessStartSpec,
        launch_package_generation: u64, hosting: HostingRecord,
        known_to_be_dead: bool, is_top: bool)
        -> Result<ProcessStartDisposition, ProcessStartError> {
        let hosting_is_top = match hosting.hosting_type {
            HostingType::Activity | HostingType::NextActivity => Some(false),
            HostingType::TopActivity | HostingType::NextTopActivity => Some(true),
            _ => None,
        };
        if hosting_is_top != Some(is_top) {
            return Err(ProcessStartError::InvalidProcessStart(
                "ATMS activity hosting type and isTop are inconsistent".to_owned()));
        }
        if known_to_be_dead {
            let global = self.inner.state.lock();
            if let Some(record) = global.processes.records.get(&spec.key) {
                if record.pid() > 0 && record.application_thread().is_some() {
                    // Original ProcessList kills this attached predecessor and creates a new
                    // ProcessRecord. Never return AlreadyRunning for a known-dead app until
                    // that predecessor/successor cleanup is paired with the same WPC.
                    return Err(ProcessStartError::InvalidProcessStart(
                        "known-dead Activity predecessor restart is unfinished".to_owned()));
                }
            }
        }
        self.request_start(spec, launch_package_generation, hosting)
    }

    /// The `newProcessRecordLocked` half of `addAppLocked` for a persistent ApplicationInfo.
    /// No Native image, Permission GIDs, ISA or launch compatibility state is selected here.
    /// The caller still holds AMS's original monitor through LRU/OOM and the later per-app
    /// UsageStats, Package unstop and start gate; the returned bool distinguishes an already
    /// retained ProcessRecord, whose original ApplicationInfo must not be replaced.
    pub fn get_or_create_persistent_application_record(
        &self,
        creation: ProcessRecordCreationInfo,
        package_generation: u64,
        application: Arc<dyn ProcessPersistentApplicationSource>,
    ) -> Result<(ProcessRecordReportReference, bool), ProcessStartError> {
        if package_generation == 0 {
            return Err(ProcessStartError::InvalidProcessStart(
                "persistent ApplicationInfo Package generation is zero".to_owned()));
        }
        let mut global = self.inner.state.lock();
        let state = &mut global.processes;
        if let Some(record) = state.records.get(&creation.key) {
            return Ok((ProcessRecordReportReference { record: Arc::clone(&record.thread) }, false));
        }
        let key = creation.key.clone();
        let persistent = creation.persistent;
        let reference = ProcessRecordReference::new(key.clone(), creation.package_uid, creation.sdk_sandbox, creation.isolated,
            state.lru.process_lock.clone(), None, 0, creation.application_info_flags,
            creation.package_name.clone(), creation.long_version_code,
            vec![creation.package_name.clone()]);
        let window_process = self.inner.construct_window_process(&creation, &reference)?;
        if persistent { window_process.set_persistent(true); }
        self.inner.add_process_name_locked(state, ProcessRecord {
            thread: {
                    reference.set_hosting(HostingRecord::new(HostingType::AddedApplication,
                Some(key.process_name.clone())));
                    reference.set_start_seq(0);
                    reference.set_pending_start(false);
                    reference.set_death_link(None);
                    Arc::clone(&reference)
                },
            window_process,
            spec: reference.initialize_creation(creation),
            launch_spec: None,
            persistent_application: Some(application),
            broadcast_launch: None,
            launch_package_generation: package_generation,
            package_startability_receipt: None,
            attached: false,
            providers: ProcessProviderRecord::default(),
            using_wrapper: false,
            in_full_backup: false,
            hosting_backup: false,
            lru_fields: ProcessLruReference::new(&reference, uptime_millis()),
            process_state: ProcessStateRecord::from_snapshot(&reference, if persistent {
                ProcessStateSnapshot {
                    max_adj: PERSISTENT_PROC_ADJ,
                    current_scheduling_group: SCHED_GROUP_DEFAULT,
                    set_sched_group: SCHED_GROUP_DEFAULT,
                    ..ProcessStateSnapshot::default()
                }
            } else {
                ProcessStateSnapshot::default()
            }),
            timeout_token: ObjectToken::new(),
        })?;
        // addAppLocked immediately calls updateLruProcessLocked on a newly created record.
        // API-34's PID-zero/non-pending guard makes that call a no-op, but keep the same call
        // boundary before the caller's OomAdjuster pass.
        state.touch_lru_process(&key);
        let record = state.records.get(&key).expect("new persistent ProcessRecord disappeared");
        Ok((ProcessRecordReportReference { record: Arc::clone(&record.thread) }, true))
    }

    /// The post-UsageStats/Package-unstop half of AMS.addAppLocked for the exact retained record.
    /// The caller owns the AMS monitor. Package launch facts are resolved only after the original
    /// persistent-starting-list insertion, and a failed start leaves that record on the list.
    pub fn start_persistent_application_record(
        &self,
        key: &ProcessKey,
        application_info_flags: ProcessApplicationInfoFlags,
    ) -> Result<Option<ProcessStartDisposition>, ProcessStartError> {
        let _owner = self.inner.state.lock_owner();
        let result = self.start_persistent_application_record_inner(key, application_info_flags);
        let app = self.inner.state.lock().processes.records.get(key)
            .map(ProcessRecord::service_reference);
        match result {
            Ok(None) => Ok(None),
            result => self.complete_start_attempt(result.map(|value|
                value.expect("nonempty persistent start result")), app.as_ref()).map(Some),
        }
    }

    fn start_persistent_application_record_inner(
        &self,
        key: &ProcessKey,
        application_info_flags: ProcessApplicationInfoFlags,
    ) -> Result<Option<ProcessStartDisposition>, ProcessStartError> {
        let mut global = self.inner.state.lock();
        let processes_ready = global.processes_ready;
        let state = &mut global.processes;
        let (reference, source, creation, generation) = {
            let record = state.records.get_mut(key).ok_or_else(||
                ProcessStartError::InvalidProcessStart(format!(
                    "persistent addApp ProcessRecord {}/{} disappeared",
                    key.process_name, key.uid)))?;
            // addAppLocked applies PERSISTENT_MASK to even an existing ProcessRecord, after
            // Package unstop and before the application-thread/start-list condition.
            if application_info_flags.public & 0x9 == 0x9 {
                record.thread.set_persistent(true);
                record.process_state.update(|state| state.max_adj = PERSISTENT_PROC_ADJ);
                record.window_process.set_persistent(true);
            }
            if record.application_thread().is_some() {
                return Ok(None);
            }
            (Arc::clone(&record.thread), record.persistent_application.clone(),
                record.creation_info(), record.launch_package_generation)
        };
        if state.persistent_starting_processes.iter().any(|candidate|
            Arc::ptr_eq(candidate, &reference)) {
            return Ok(None);
        }
        state.persistent_starting_processes.push(reference);
        // ProcessList.startProcessLocked checks isPendingStart before any Package lookup.
        // An addApp call can meet its own earlier asynchronous spawn here.
        let record = state.records.get(key).expect("retained persistent ProcessRecord disappeared");
        if record.thread.pending_start() {
            return Ok(Some(ProcessStartDisposition::AlreadyPending {
                start_seq: record.thread.start_seq(),
            }));
        }
        if record.pid() > 0 && u32::try_from(record.pid()).ok() != Some(std::process::id()) {
            // ProcessList.startProcessLocked(app) removes an old PID with no mThread before
            // resolving Package launch facts. Keep the same record and hosting identity; do
            // not report AlreadyRunning or allocate a second ProcessRecord for the restart.
            let stale = record.snapshot();
            let permissions = self.inner.permission_projection()
                .ok_or(ProcessStartError::PermissionProjectionUnavailable)?;
            self.inner.try_unmap_pid(state, stale.pid, permissions.as_ref())
                .map_err(ProcessStartError::WindowProcess)?;
            if let Some(handler) = lock_unpoisoned(&self.inner.timeout_events).as_ref() {
                let _ = handler.handler().remove_callbacks_and_messages(
                    Some(state.records.get(key).expect("persistent record vanished").timeout_token));
            }
            let record = state.records.get_mut(key).expect("persistent record vanished");
            if let Some(cleanup) = record.take_application_attachment_cleanup(true) {
                cleanup.unlink();
            }
            record.set_pid(0);
            record.thread.set_start_seq(0);
            self.inner.release_generation(&stale);
        }
        // The original ProcessList try begins with PackageManager.checkPackageStartable,
        // before getPackageGids. The retained Package launch source obtains GIDs only when
        // resolving below, so take one receipt now and pass that same decision into the
        // remaining start path instead of issuing a second Package query after the GIDs.
        self.inner.update_cpu_stats_before_start();
        let package_startability_receipt = self.inner.check_package_startability(
            &creation.package_name, creation.user_id)?;
        let mut spec = if let Some(source) = source {
            source.resolve_start_spec().map_err(|error| match error {
                PersistentApplicationStartError::NativeArtifactOrInvariant(message) => {
                    ProcessStartError::InvalidProcessStart(message)
                }
                PersistentApplicationStartError::PermissionGidsProducer(message) => {
                    ProcessStartError::PersistentPermissionGidsFailed(message)
                }
            })?
        } else {
            state.records.get(key).and_then(|record| record.launch_spec.clone())
                .ok_or_else(|| ProcessStartError::InvalidProcessStart(
                    "persistent ProcessRecord has no retained ApplicationInfo or launch facts"
                        .to_owned()))?
        };
        if spec.key != creation.key || spec.start_uid != creation.start_uid
            || spec.package_uid != creation.package_uid
            || spec.package_name != creation.package_name
            || spec.user_id != creation.user_id
            || spec.target_sdk_version != creation.target_sdk_version
            || spec.application_info_flags != creation.application_info_flags
        {
            return Err(ProcessStartError::InvalidProcessStart(
                "persistent launch facts changed the retained ProcessRecord ApplicationInfo"
                    .to_owned()));
        }
        // Package only projects ApplicationInfo.FLAG_PERSISTENT; AMS owns the post-addAppLocked
        // mPersistent value, including PERSISTENT_MASK and the existing-record branch.
        spec.persistent = creation.persistent;
        self.request_start_locked(state, processes_ready, spec, generation,
            HostingRecord::new(HostingType::AddedApplication,
                Some(key.process_name.clone())), Some(package_startability_receipt)).map(Some)
    }

    /// startPersistentApps records ProcessProfileRecord's persistent hosting type after
    /// addAppLocked returns the same ProcessRecord, including its already-running branch.
    pub fn note_persistent_hosting_component(&self, key: &ProcessKey) -> Result<(), ProcessStartError> {
        let global = self.inner.state.lock();
        let record = global.processes.records.get(key).ok_or_else(||
            ProcessStartError::InvalidProcessStart(format!(
                "persistent hosting ProcessRecord {}/{} disappeared",
                key.process_name, key.uid)))?;
        record.thread.add_persistent_hosting_component_type();
        Ok(())
    }

    /// Advances API-34's one AMS `mProcessesReady` field at the end of `systemReady()`.
    /// `finishBooting()` drains held starts separately, after phase 1000 succeeds.
    pub fn mark_processes_ready(&self) -> Result<(), String> {
        let mut global = self.inner.state.lock();
        global.processes_ready = true;
        Ok(())
    }

    pub fn processes_ready(&self) -> bool {
        self.inner.state.lock().processes_ready
    }

    /// Mirrors the `mProcessesOnHold` loop after `PHASE_BOOT_COMPLETED` in `finishBooting()`.
    pub fn start_processes_on_hold(&self) -> Result<usize, CallbackFailure> {
        // finishBooting retains AMS and a copy of mProcessesOnHold; startProcess
        // itself removes each on-hold entry. A caught failure may reenter AMS.
        let _ams = self.inner.state.lock_owner();
        let held = {
            let global = self.inner.state.lock();
            if !global.processes_ready {
                return Err(ProcessStartError::InvalidProcessStart(
                    "ActivityManager cannot start held processes before systemReady".to_owned())
                    .into_callback_failure());
            }
            global.processes.processes_on_hold.clone()
        };
        let mut started = 0usize;
        for key in held {
            let facts = {
                let global = self.inner.state.lock();
                global.processes.records.get(&key).and_then(|record| {
                    (record.pid() == 0 && !record.thread.pending_start()).then(|| (
                        record.launch_spec.clone(), record.broadcast_launch.clone(),
                        record.creation_info(), record.launch_package_generation,
                        record.service_reference()))
                })
            };
            let Some((cached_spec, broadcast_launch, creation, generation, app)) = facts
                else { continue; };
            let spec = match cached_spec {
                Some(spec) => spec,
                None => {
                    let Some(launch) = broadcast_launch else { continue; };
                    match launch.process_start_spec() {
                        Ok(spec) => spec,
                        Err(error) => {
                            if let Some(record) = self.inner.state.lock().processes.records.get_mut(&key) {
                                record.broadcast_launch = None;
                            }
                            return Err(ProcessStartError::PackageLaunch(error).into_callback_failure());
                        }
                    }
                }
            };
            if spec.key != key || spec.package_uid != creation.package_uid
                || spec.package_name != creation.package_name {
                if let Some(record) = self.inner.state.lock().processes.records.get_mut(&key) {
                    record.broadcast_launch = None;
                }
                return Err(ProcessStartError::InvalidProcessStart(format!(
                    "held broadcast process {}/{} changed ApplicationInfo identity at launch",
                    key.process_name, key.uid)).into_callback_failure());
            }
            let result = {
                let mut global = self.inner.state.lock();
                let result = self.request_start_locked(&mut global.processes, true, spec,
                    generation, HostingRecord::new(HostingType::OnHold, None), None);
                if let Some(record) = global.processes.records.get_mut(&key) {
                    record.broadcast_launch = None;
                }
                result
            };
            match self.complete_start_attempt(result, Some(&app))
                .map_err(ProcessStartError::into_callback_failure)? {
                ProcessStartDisposition::Enqueued { .. }
                | ProcessStartDisposition::AlreadyPending { .. }
                | ProcessStartDisposition::AlreadyRunning { .. } => {
                    let mut global = self.inner.state.lock();
                    // BackupRecord still denotes this same ProcessRecord across startSeq.
                    if let Some(process) = global.processes.snapshot(&key) {
                        for target in global.backup_records.targets.values_mut() {
                            if target.process.key == key && target.process.pid == 0
                                && target.process.start_seq == 0
                                && target.process.launch_package_generation
                                    == process.launch_package_generation {
                                target.process = process.clone();
                            }
                        }
                    }
                    started += 1;
                }
                ProcessStartDisposition::StartFailed => {}
                ProcessStartDisposition::Held => return Err(
                    ProcessStartError::InvalidProcessStart(format!(
                        "held process {} unexpectedly remained gated", key.process_name))
                        .into_callback_failure()),
            }
        }
        Ok(started)
    }

    /// Allocates and publishes an AOSP global isolated UID, then enqueues the process start.
    // Original isolated-start entry retained for its direct ProcessList callers; the selected
    // Service start path now uses request_service_start's original outer recovery boundary.
    #[allow(dead_code)]
    pub(crate) fn request_isolated_start_locked(
        &self,
        state: &mut ProcessListState,
        processes_ready: bool,
        mut spec: ProcessStartSpec,
        launch_package_generation: u64,
        hosting: HostingRecord,
    ) -> Result<(ProcessStartDisposition, ProcessKey), ProcessStartError> {
        self.allocate_isolated_start_spec(state, &mut spec)?;
        let isolated_uid = spec.key.uid;
        let key = spec.key.clone();
        match self.request_start_locked(
            state,
            processes_ready,
            spec,
            launch_package_generation,
            hosting,
            None,
        ) {
            Ok(disposition) => Ok((disposition, key)),
            Err(error) => {
                if !state.records.contains_key(&key) {
                    state.release_isolated_uid(isolated_uid);
                }
                Err(error)
            }
        }
    }

    fn allocate_isolated_start_spec(&self, state: &mut ProcessListState,
        spec: &mut ProcessStartSpec) -> Result<(), ProcessStartError> {
        if !spec.isolated || spec.sdk_sandbox {
            return Err(ProcessStartError::InvalidIsolatedProcess(
                "start is not a non-SDK isolated process".to_owned(),
            ));
        }
        if spec.key.uid != spec.package_uid || spec.start_uid != spec.package_uid {
            return Err(ProcessStartError::InvalidIsolatedProcess(
                "unallocated start identity does not match the package UID".to_owned(),
            ));
        }
        if spec.user_id != spec.package_uid / PER_USER_RANGE {
            return Err(ProcessStartError::InvalidIsolatedProcess(
                "package UID belongs to a different Android user".to_owned(),
            ));
        }
        let exit_info = lock_unpoisoned(&self.inner.app_exit_info_authority).clone()
            .ok_or_else(|| ProcessStartError::InvalidIsolatedProcess(
                "ProcessList original AppExitInfoTracker is not attached".to_owned()))?;
        let isolated_uid = state.allocate_isolated_uid(spec.user_id, spec.package_uid, &exit_info)?;
        spec.key.uid = isolated_uid;
        spec.start_uid = isolated_uid;
        spec.gids.clear();
        spec.mount_external = 0;
        spec.persistent = false;
        Ok(())
    }

    /// BroadcastQueueModernImpl's selected-receiver half of startProcessLocked.  The original
    /// ProcessList first reuses or constructs its ProcessRecord and may put it on hold; none of
    /// those branches require a Zygote/Native executable.  Keep Package's query-time receipt on
    /// that canonical record and resolve launch-only facts only when startProcessLocked(app)
    /// actually runs.  The caller holds the same AMS owner monitor as the broadcast queue.
    pub(crate) fn request_broadcast_start_locked(
        &self,
        state: &mut ProcessListState,
        boot: BroadcastBootStartState,
        creation: ProcessRecordCreationInfo,
        launch_package_generation: u64,
        launch: Arc<dyn BroadcastReceiverLaunchSource>,
        hosting: HostingRecord,
    ) -> Result<(ProcessStartDisposition, ProcessRecordReportReference), ProcessStartError> {
        if launch_package_generation == 0 {
            return Err(ProcessStartError::InvalidProcessStart(
                "broadcast receiver Package generation is zero".to_owned()));
        }
        let key = creation.key.clone();
        if let Some(record) = state.records.get_mut(&key) {
            if record.spec.package_name == creation.package_name
                && record.launch_package_generation != launch_package_generation
            {
                return Err(ProcessStartError::InvalidProcessStart(format!(
                    "process {} Package generation changed from {} to {} without lifecycle cleanup",
                    key.process_name, record.launch_package_generation,
                    launch_package_generation)));
            }
            if record.spec.package_uid == creation.package_uid
                && !record.package_names().contains(&creation.package_name)
            {
                record.add_package(creation.package_name.clone(), creation.long_version_code);
            }
            if record.thread.pending_start() {
                return Ok((ProcessStartDisposition::AlreadyPending { start_seq: record.thread.start_seq() },
                    ProcessRecordReportReference { record: Arc::clone(&record.thread) }));
            }
            if record.pid() > 0 {
                return Ok((ProcessStartDisposition::AlreadyRunning { pid: record.pid() },
                    ProcessRecordReportReference { record: Arc::clone(&record.thread) }));
            }
            // An earlier held broadcast retains its original ApplicationInfo/Package snapshot.
            // A later receiver sharing the process cannot replace that source before boot drains
            // mProcessesOnHold, just as ProcessRecord.info is not replaced in AOSP.
            if record.broadcast_launch.is_none() && record.launch_spec.is_none() {
                record.broadcast_launch = Some(Arc::clone(&launch));
            }
        } else {
            let reference = ProcessRecordReference::new(key.clone(), creation.package_uid, creation.sdk_sandbox, creation.isolated,
                state.lru.process_lock.clone(), None, 0, creation.application_info_flags,
                creation.package_name.clone(), creation.long_version_code,
                vec![creation.package_name.clone()]);
            let window_process = self.inner.construct_window_process(&creation, &reference)?;
            if creation.persistent { window_process.set_persistent(true); }
            self.inner.add_process_name_locked(state, ProcessRecord {
                thread: {
                    reference.set_hosting(hosting.clone());
                    reference.set_start_seq(0);
                    reference.set_pending_start(false);
                    reference.set_death_link(None);
                    Arc::clone(&reference)
                },
                window_process,
                spec: reference.initialize_creation(creation),
                launch_spec: None,
                persistent_application: None,
                broadcast_launch: Some(Arc::clone(&launch)),
                launch_package_generation,
                package_startability_receipt: None,
                attached: false,
                providers: ProcessProviderRecord::default(),
                using_wrapper: false,
                in_full_backup: false,
                hosting_backup: false,
                lru_fields: ProcessLruReference::new(&reference, uptime_millis()),
                process_state: ProcessStateRecord::from_snapshot(&reference, ProcessStateSnapshot::default()),
                timeout_token: ObjectToken::new(),
            })?;
        }
        let record = state.records.get(&key).expect("broadcast ProcessRecord disappeared");
        // Original startProcessLocked returns this very ProcessRecord, including
        // its held/pending branches. BroadcastQueue assigns queue.app at that
        // return point, not by a later name lookup or only when attach arrives.
        let receiver_record = ProcessRecordReportReference { record: Arc::clone(&record.thread) };
        if !boot.processes_ready && !record.thread.is_persistent() && !boot.allow_while_booting {
            if !state.processes_on_hold.contains(&key) {
                state.processes_on_hold.push(key);
            }
            return Ok((ProcessStartDisposition::Held, receiver_record));
        }
        let cached_spec = record.launch_spec.clone();
        let persistent_application = record.persistent_application.clone();
        let source = record.broadcast_launch.clone().unwrap_or(launch);
        let record_package_uid = record.spec.package_uid;
        let record_package_name = record.spec.package_name.clone();
        let record_generation = record.launch_package_generation;
        let resolved = if let Some(spec) = cached_spec {
            Ok(spec)
        } else if let Some(application) = persistent_application {
            application.resolve_start_spec().map_err(|error| error.to_string())
        } else {
            source.process_start_spec()
        };
        let spec = match resolved {
            Ok(spec) => spec,
            Err(error) => {
                // No automatic held retry remains after this actual launch attempt.  Keep the
                // narrow ApplicationInfo on ProcessRecord, not the entire old Computer snapshot.
                if let Some(record) = state.records.get_mut(&key) {
                    record.broadcast_launch = None;
                }
                return Err(ProcessStartError::PackageLaunch(error));
            }
        };
        if spec.key != key || spec.package_uid != record_package_uid
            || spec.package_name != record_package_name
        {
            if let Some(record) = state.records.get_mut(&key) {
                record.broadcast_launch = None;
            }
            return Err(ProcessStartError::InvalidProcessStart(
                "broadcast launch receipt changed ProcessRecord identity".to_owned()));
        }
        let result = self.request_start_locked(
            state,
            boot.processes_ready || boot.allow_while_booting,
            spec,
            record_generation,
            hosting,
            None,
        );
        if let Some(record) = state.records.get_mut(&key) {
            record.broadcast_launch = None;
        }
        result.map(|disposition| (disposition, receiver_record))
    }

    pub(crate) fn request_start_locked(
        &self,
        state: &mut ProcessListState,
        processes_ready: bool,
        mut spec: ProcessStartSpec,
        launch_package_generation: u64,
        hosting: HostingRecord,
        package_startability_receipt: Option<Arc<dyn ProcessPackageStartabilityReceipt>>,
    ) -> Result<ProcessStartDisposition, ProcessStartError> {
        validate_process_start_spec(&spec)?;
        if launch_package_generation == 0 {
            return Err(ProcessStartError::InvalidProcessStart(
                "process launch Package generation is zero".to_owned(),
            ));
        }
        let provider_recovery = hosting.hosting_type == HostingType::ContentProvider;
        let mut predecessor = None;
        let mut create_successor = false;
        if let Some(record) = state.records.get_mut(&spec.key) {
            if record.spec.package_name == spec.package_name
                && record.launch_package_generation != launch_package_generation
            {
                return Err(ProcessStartError::InvalidProcessStart(format!(
                    "process {} Package generation changed from {} to {} without lifecycle cleanup",
                    spec.key.process_name,
                    record.launch_package_generation,
                    launch_package_generation
                )));
            }
            // `ProcessRecord.addPackage` runs even when startProcessLocked finds an existing
            // attached/pending process. Shared-UID components therefore remain attributable to
            // every package actually hosted by the process.
            if record.spec.package_uid == spec.package_uid
                && !record.package_names().contains(&spec.package_name)
            {
                record.add_package(spec.package_name.clone(), spec.long_version_code);
            }
            if record.thread.pending_start() {
                return Ok(ProcessStartDisposition::AlreadyPending {
                    start_seq: record.thread.start_seq(),
                });
            }
            if record.pid() > 0 {
                if record.thread.is_killed() && record.application_thread().is_some() {
                    if !provider_recovery {
                        return Err(ProcessStartError::InvalidProcessStart(format!(
                            "ProcessList killed predecessor restart is unfinished: {} was killed {}ms ago",
                            record.spec.key.process_name,
                            uptime_millis().wrapping_sub(record.thread.kill_uptime_millis()))));
                    }
                    let kernel = lock_unpoisoned(&self.inner.kernel).clone().ok_or_else(||
                        ProcessStartError::InvalidProcessStart("ProcessList process-group owner missing".into()))?;
                    kernel.schedule_kill_process_group(record.spec.key.uid, record.pid())
                        .map_err(ProcessStartError::SpawnFailed)?;
                    native_framework::native_log_output::warning_record(3, "ActivityManager",
                        &format!("{} is attached to a previous process", record.service_reference().original_description()));
                    predecessor = Some(record.service_reference());
                    create_successor = true;
                }
                if !create_successor {
                    return Ok(ProcessStartDisposition::AlreadyRunning { pid: record.pid() });
                }
            }
        }
        if provider_recovery && predecessor.is_none() && !spec.isolated {
            if let Some(dying) = state.dying_processes.get(&spec.key).cloned() {
                if let Some(current) = state.records.get(&spec.key) {
                    if current.service_reference().same_record(&dying) { create_successor = true; }
                } else { create_successor = true; }
                native_framework::native_log_output::warning_record(3, "ActivityManager",
                    &format!("{} is attached to a previous process {}", dying.original_description(),
                        dying.record.record.dying_pid.load(Ordering::Relaxed)));
                predecessor = Some(dying);
            }
        }
        if create_successor || !state.records.contains_key(&spec.key) {
            let reference = ProcessRecordReference::new(spec.key.clone(), spec.package_uid, spec.sdk_sandbox, spec.isolated,
                state.lru.process_lock.clone(), None, 0, spec.application_info_flags,
                spec.package_name.clone(), spec.long_version_code,
                vec![spec.package_name.clone()]);
            let creation = ProcessRecordCreationInfo::from_launch(&spec);
            let window_process = self.inner.construct_window_process(&creation, &reference)?;
            if spec.persistent { window_process.set_persistent(true); }
            let successor = ProcessServiceReference {
                record: ProcessRecordReportReference { record: Arc::clone(&reference) },
                window: Arc::clone(&window_process),
            };
            self.inner.add_process_name_with_predecessor_locked(state, ProcessRecord {
                thread: {
                    reference.set_hosting(hosting.clone());
                    reference.set_start_seq(0);
                    reference.set_pending_start(false);
                    reference.set_death_link(None);
                    Arc::clone(&reference)
                },
                window_process,
                spec: reference.initialize_creation(creation),
                launch_spec: Some(spec.clone()),
                persistent_application: None,
                broadcast_launch: None,
                launch_package_generation,
                package_startability_receipt: None,
                attached: false,
                providers: ProcessProviderRecord::default(),
                using_wrapper: false,
                in_full_backup: false,
                hosting_backup: false,
                lru_fields: ProcessLruReference::new(&reference, uptime_millis()),
                process_state: ProcessStateRecord::from_snapshot(&reference, ProcessStateSnapshot::default()),
                timeout_token: ObjectToken::new(),
            }, predecessor.as_ref())?;
            // Original newProcessRecordLocked/addProcessNameLocked returns before either
            // predecessor link is published. A construction/removal failure leaves both unset.
            if let Some(predecessor) = predecessor.as_ref() {
                *lock_unpoisoned(&reference.predecessor) = Some(predecessor.resident_binding());
                *lock_unpoisoned(&predecessor.record.record.successor) = Some(successor);
            }
        }
        if !create_successor {
            if let Some(predecessor) = predecessor.as_ref() {
                if let Some(current) = state.records.get(&spec.key) {
                    let successor = current.service_reference();
                    *lock_unpoisoned(&successor.record.record.predecessor) = Some(predecessor.resident_binding());
                    *lock_unpoisoned(&predecessor.record.record.successor) = Some(successor);
                }
            }
        }
        // ProcessList creates the ProcessRecord before this API-34 gate. Persistent processes are
        // `isAllowedWhileBooting`; every other start is retained in AMS.mProcessesOnHold without
        // allocating a start sequence or entering the procStart Handler.
        if !processes_ready && !spec.persistent {
            if !state.processes_on_hold.contains(&spec.key) {
                state.processes_on_hold.push(spec.key);
            }
            return Ok(ProcessStartDisposition::Held);
        }
        state
            .processes_on_hold
            .retain(|candidate| candidate != &spec.key);
        if self.inner.permission_projection().is_none() {
            return Err(ProcessStartError::PermissionProjectionUnavailable);
        }
        // Persistent addAppLocked took this one receipt before its GID producer call. All
        // other starts reach CPU/Package here as before. No duplicate Package query may move
        // the original RuntimeException boundary behind Permission GIDs.
        let package_startability_receipt = match package_startability_receipt {
            Some(receipt) => receipt,
            None => {
                self.inner.update_cpu_stats_before_start();
                self.inner.check_package_startability(
                    &spec.package_name, spec.user_id)?
            }
        };
        if !spec.isolated {
            let storage = lock_unpoisoned(&self.inner.storage)
                .clone()
                .ok_or_else(|| {
                    ProcessStartError::StorageUnavailable("source is not attached".to_owned())
                })?;
            let profile = storage
                .storage_profile(&spec)
                .map_err(ProcessStartError::StorageProfileFailed)?;
            apply_storage_profile(&mut spec, profile)?;
        }
        let compat = lock_unpoisoned(&self.inner.compat).clone().ok_or_else(|| {
            ProcessStartError::CompatUnavailable("source is not attached".to_owned())
        })?;
        spec.disabled_compat_changes = compat
            .disabled_changes_for_process(&spec)
            .map_err(ProcessStartError::CompatQueryFailed)?;
        spec.native_memory_safety_flags = compat
            .native_memory_safety_flags(&spec)
            .map_err(ProcessStartError::CompatQueryFailed)?;
        state.next_start_seq = state
            .next_start_seq
            .checked_add(1)
            .filter(|start_seq| *start_seq != SYSTEM_PROCESS_CONTENT_PROVIDER_TOKEN_ID)
            .ok_or(ProcessStartError::StartSequenceExhausted)?;
        let start_seq = state.next_start_seq;
        let (old_timeout, reference, window_process,
                creation,
                persistent_application,
                in_full_backup, hosting_backup) =
            state
                .records
                .get(&spec.key)
                .map(|record| {
                    let preserve_backup_state = record.thread.is_persistent() && spec.persistent;
                    (
                        Some(record.timeout_token),
                        Some(Arc::clone(&record.thread)),
                        Some(Arc::clone(&record.window_process)),
                        Some(record.creation_info()),
                        record.persistent_application.clone(),
                        preserve_backup_state && record.in_full_backup,
                        preserve_backup_state && record.hosting_backup,
                    )
                })
                .unwrap_or_else(|| (None, None, None, None, None, false, false));
        // Starting an existing zero-PID/on-hold ProcessRecord must not replace its ApplicationInfo
        // or invalidate a reference retained by an AMS report/LRU traversal.
        let reference = reference.unwrap_or_else(|| ProcessRecordReference::new(spec.key.clone(),
            spec.package_uid, spec.sdk_sandbox, spec.isolated, state.lru.process_lock.clone(), None, 0,
            spec.application_info_flags, spec.package_name.clone(), spec.long_version_code,
            Vec::new()));
        let window_process = match window_process {
            Some(window_process) => window_process,
            None => self.inner.construct_window_process(
                &ProcessRecordCreationInfo::from_launch(&spec), &reference)?,
        };
        if !reference.package_names().contains(&spec.package_name) {
            reference.add_package(spec.package_name.clone(), spec.long_version_code);
        }
        reference.reset_killed();
        state.pending_starts.insert(start_seq, spec.key.clone());
        state.remove_lru_process(&spec.key);
        state.records.insert(
            spec.key.clone(),
            ProcessRecord {
                thread: {
                    reference.set_hosting(hosting.clone());
                    reference.start_uptime_millis.store(uptime_millis(), Ordering::Relaxed);
                    reference.set_start_seq(start_seq);
                    reference.set_pending_start(true);
                    reference.set_death_link(None);
                    // This constructor can reuse the same zero-PID ProcessRecord. Its
                    // original row initializer reset mRemoved even in that reuse branch.
                    reference.removed.store(false, Ordering::SeqCst);
                    Arc::clone(&reference)
                },
                window_process,
                spec: reference.initialize_creation(creation.unwrap_or_else(|| ProcessRecordCreationInfo::from_launch(&spec))),
                launch_spec: Some(spec.clone()),
                persistent_application,
                // Once actual launch facts exist, the full Package Computer query receipt is no
                // longer needed on this ProcessRecord. BroadcastRecord itself retains its own
                // receiver receipt only until delivery becomes terminal.
                broadcast_launch: None,
                launch_package_generation,
                package_startability_receipt: Some(package_startability_receipt),
                attached: false,
                providers: ProcessProviderRecord::default(),
                using_wrapper: false,
                in_full_backup,
                hosting_backup,
                lru_fields: ProcessLruReference::new(&reference, uptime_millis()),
                process_state: ProcessStateRecord::from_snapshot(&reference, ProcessStateSnapshot::default()),
                timeout_token: ObjectToken::new(),
            },
        );
        state.touch_lru_process(&spec.key);
        let request = ProcessSpawnRequest {
            spec,
            hosting,
            start_seq,
        };
        if let Some(old_timeout) = old_timeout {
            if let Some(handler) = lock_unpoisoned(&self.inner.timeout_events).as_ref() {
                let _ = handler
                    .handler()
                    .remove_callbacks_and_messages(Some(old_timeout));
            }
        }
        let start_handler = lock_unpoisoned(&self.inner.start_events)
            .as_ref().map(|handler| handler.handler().clone());
        let accepted = start_handler
            .as_ref()
            .map(|handler| {
                let work = Arc::new(StartWork {
                    request: request.clone(),
                    app: state.records.get(&request.spec.key)
                        .expect("queued start has no original ProcessRecord")
                        .service_reference(),
                    _process_list: Arc::clone(&self.inner),
                });
                // Typed dispatch consumes its event before returning. The original
                // Runnable remains Message.callback until recycle, so the same-H
                // view also stores this same work in MessageRecord.handler_source.
                // The owned handle is transferred once; queue/callback identity is unchanged.
                let owned_handler = unsafe {
                    native_framework::native_handler_runtime_owner::handler_with_source_lease(
                        handler.clone().into_owned_native_handle(),
                        native_framework::native_application_abi::SourceLease::Rust(work.clone()))
                };
                let handler = unsafe { Handler::from_owned_native_handle(owned_handler) }
                    .typed(Arc::new(StartDispatcher { inner: Arc::downgrade(&self.inner) }));
                handler.send(work, MessageOptions::default())
                    // API-34 ignores Handler.post's false return when its Looper quits.
                    // The pending record remains published even though no work was queued.
                    .map_or_else(
                        |error| matches!(error, native_framework::native_handler_runtime::HandlerError::QueueClosed),
                        |_| true,
                    )
            })
            .unwrap_or(false);
        if !accepted {
            state.pending_starts.remove(&request.start_seq);
            let remove = state
                .records
                .get(&request.spec.key)
                .map(|record| record.thread.start_seq() == request.start_seq)
                .unwrap_or(false);
            if remove {
                state.remove_record(&request.spec.key);
            }
            return Err(ProcessStartError::ProcStartQueueClosed);
        }
        Ok(ProcessStartDisposition::Enqueued {
            start_seq: request.start_seq,
        })
    }

    /// Mirrors `ProcessRecord.addPackage` while a component owner already holds AMS's lock.
    pub(crate) fn note_package_locked(
        &self,
        state: &mut ProcessListState,
        process: &ProcessKey,
        package_uid: u32,
        package_name: &str,
    ) -> bool {
        let Some(record) = state.records.get_mut(process) else {
            return false;
        };
        if record.spec.package_uid != package_uid {
            return false;
        }
        if record
            .package_names()
            .iter()
            .any(|existing| existing == package_name)
        {
            false
        } else {
            record.add_package(package_name.to_owned(), None);
            true
        }
    }

    /// Records API-34 `addPackageDependency` after Package visibility has been checked by AMS.
    pub fn add_visible_package_dependency(
        &self,
        caller_pid: i32,
        caller_uid: u32,
        package_name: &str,
    ) -> bool {
        if caller_pid <= 0
            || package_name.is_empty()
            || u32::try_from(caller_pid).ok() == Some(std::process::id())
        {
            return false;
        }
        let mut global = self.inner.state.lock();
        let Some(key) = global.processes.pids.key(&caller_pid) else {
            return false;
        };
        if key.uid != caller_uid {
            return false;
        }
        global
            .processes
            .records
            .get_mut(&key)
            .map(|record| {
                let _process = record.thread.process_lock.lock();
                lock_unpoisoned(&record.thread.package_dependencies).insert(package_name.to_owned())
            })
            .unwrap_or(false)
    }

    pub fn shared_state(&self) -> SharedActivityManagerState {
        self.inner.state.clone()
    }

    /// Original mBackupTargets.get(app.userId), then BackupRecord.app == app.
    /// The retained app field must not be replaced by a PID/startSeq or hosting-bit test.
    pub(crate) fn is_backup_target_for_oom(&self, process: &ProcessServiceReference) -> bool {
        self.inner.state.lock().backup_records.targets.get(&(process.user_id_for_oom() as u32))
            .map_or(false, |target| target.process_root.same_record(process))
    }

    /// Original ProcessList.getNextProcStateSeq shared atomic, including pending-top callers.
    pub fn next_process_state_sequence(&self) -> i64 {
        self.inner.proc_state_sequence.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
    }

    // Original ProcessList.incrementProcStateSeqAndNotifyAppsLOSP. This must precede
    // UID set-state commits; no snapshot or filtered target list substitutes for its LRU.
    #[cfg(target_os = "android")]
    pub(crate) fn increment_oom_uid_sequences(&self, uids: &[UidRecordHandle], timeout: i64,
        activity: &dyn super::oom_adjuster::OomAdjusterActivitySource)
        -> Result<(), CallbackFailure> {
        use super::oom_adjuster::{PROCESS_CAPABILITY_POWER_RESTRICTED_NETWORK,
            PROCESS_CAPABILITY_USER_RESTRICTED_NETWORK};
        for uid in uids.iter().rev() {
            uid.set_oom_process_state_sequence(self.next_process_state_sequence());
        }
        if timeout <= 0 { return Ok(()); }
        let allowed = |state: i32, capability: i32| state != -1
            && (state <= PROCESS_STATE_BOUND_FOREGROUND_SERVICE
                || capability & PROCESS_CAPABILITY_POWER_RESTRICTED_NETWORK != 0
                || (state <= PROCESS_STATE_IMPORTANT_FOREGROUND
                    && capability & PROCESS_CAPABILITY_USER_RESTRICTED_NETWORK != 0));
        let mut blocking_uids = Vec::new();
        for uid in uids.iter().rev() {
            if !activity.is_network_restricted_for_uid(uid.uid()) { continue; }
            let app_id = uid.uid() % 100_000;
            if !(10_000..20_000).contains(&app_id) || !uid.has_internet_permission() { continue; }
            let state = uid.current_oom_state();
            if state.set_proc_state == state.cur_proc_state
                && state.set_capability == state.cur_capability { continue; }
            let is_allowed = allowed(state.cur_proc_state, state.cur_capability);
            let was_allowed = allowed(state.set_proc_state, state.set_capability);
            if !was_allowed && is_allowed { uid.apply_oom_network_transition(true, &mut blocking_uids); }
            else if was_allowed && !is_allowed { uid.apply_oom_network_transition(false, &mut blocking_uids); }
        }
        if blocking_uids.is_empty() { return Ok(()); }
        let uids_owner = lock_unpoisoned(&self.inner.uid_state).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let lru = self.retained_lru_processes_for_oom()?;
        for process in lru.iter().rev() {
            let uid = process.key().uid as i32;
            if !blocking_uids.contains(&uid) || process.is_killed_by_am() { continue; }
            let Some(thread) = process.application_thread_for_oom() else { continue; };
            let record = uids_owner.active_uid_record(uid).map_err(CallbackFailure::new)?;
            if let Some(record) = record {
                match activity.notify_application_network_block(&thread,
                    record.current_oom_state().cur_proc_state_seq) {
                    Ok(()) => {},
                    Err(status) if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) => {},
                    Err(status) => return Err(native_framework::native_binder_death::failure::status_to_callback_failure(status)),
                }
            }
        }
        Ok(())
    }

    /// Original AMS.noteUidProcessState: BatteryStats first, then AppOps. A failure
    /// preserves the UidRecord state already committed by the OomAdjuster caller.
    pub(crate) fn note_oom_uid_process_state(&self, uid: i32, state: i32,
        capability: i32) -> Result<(), CallbackFailure> {
        self.inner.note_uid_process_state(uid, state, capability).map_err(|error| match error {
            ProcessStartError::UidProcessEffect(failure) => failure,
            other => CallbackFailure::new(other),
        })
    }

    // Original ProcessList overload used only by enqueueUidChangeLocked. Its fresh elapsed
    // sample is outside the reverse live UidRecord membership visit, not the OOM pass's sample.
    #[cfg(target_os = "android")]
    pub(crate) fn kill_uid_bg_restricted_cached_idle_for_oom(&self, uid: &UidRecordHandle,
        policy: &dyn super::oom_adjuster::OomAdjusterContentProviderPolicySource)
        -> Result<(), CallbackFailure> {
        let now = native_framework::native_handler_runtime::elapsed_realtime_millis();
        for index in (0..uid.process_count_for_oom()).rev() {
            let process = uid.process_for_oom_at(index).ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "UidRecord membership changed during cached-idle kill visit")))?;
            self.kill_bg_restricted_cached_idle_for_oom(
                &process.retained_service_reference()?, now, policy)?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    pub(crate) fn kill_bg_restricted_cached_idle_for_oom(&self,
        process: &ProcessServiceReference, now_elapsed: u64,
        policy: &dyn super::oom_adjuster::OomAdjusterContentProviderPolicySource)
        -> Result<i64, CallbackFailure> {
        // Preserve the original member getter order before evaluating the kill gate.
        let uid = process.uid_record_for_oom()?;
        let last_can_kill = process.oom_last_can_kill_on_bg_restricted_and_idle_time();
        if !policy.kill_bg_restricted_cached_idle()
            || process.record.record.is_killed()
            || process.application_thread_for_oom().is_none()
            || uid.is_none()
            || !uid.as_ref().unwrap().current_oom_state().idle
            || !process.oom_state().cached
            || process.oom_no_kill_on_bg_restricted_and_idle()
            || !process.oom_state().background_restricted
            || last_can_kill == 0 {
            return Ok(0);
        }
        let future = (last_can_kill as i64).wrapping_add(
            policy.kill_bg_restricted_cached_idle_settle_time_millis());
        if future <= now_elapsed as i64 {
            self.inner.kill_other_record_locked(&process.record.record,
                "cached idle & background restricted", "cached idle & background restricted", 18)?;
            return Ok(0);
        }
        Ok(future)
    }

    #[cfg(target_os = "android")]
    pub(crate) fn kill_other_process_for_oom(&self, process: &ProcessServiceReference,
        reason: &str, description: &str, subreason: i32) -> Result<(), CallbackFailure> {
        self.inner.kill_other_record_locked(&process.record.record, reason, description, subreason)
    }

    #[cfg(target_os = "android")]
    pub(crate) fn freeze_binder_for_optimizer(&self, pid: i32, frozen: bool)
        -> Result<i32, CallbackFailure> {
        let kernel = lock_unpoisoned(&self.inner.kernel).clone()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        kernel.freeze_binder(pid, frozen, 100)
    }

    #[cfg(target_os = "android")]
    pub(crate) fn kill_process_for_freezer(&self, process: &ProcessServiceReference,
        description: &str, reason: i32, subreason: i32) -> Result<(), CallbackFailure> {
        self.inner.kill_classified_record_locked(&process.record.record, description,
            &description.to_utf16_vec(), subreason, ProcessKillClassification::Optimizer(reason))
    }

    #[cfg(target_os = "android")]
    pub(crate) fn kill_remove_task_process_for_oom(&self, process: &ProcessServiceReference,
        reason: &str) -> Result<(), CallbackFailure> {
        self.inner.kill_record_locked(&process.record.record, reason, reason, 22, true)
    }

    /// Original AMS LocalService process-removal loop runs under the same AMS monitor.
    #[cfg(target_os = "android")]
    pub fn kill_processes_for_removed_task(&self, processes: &[ProcessRecordReportReference])
        -> Result<(), CallbackFailure> {
        self.with_activity_manager_monitor(|| {
            for process in processes {
                if process.broadcast_set_proc_state() >= PROCESS_STATE_TRANSIENT_BACKGROUND
                    && process.number_of_cur_receivers() == 0 {
                    self.inner.kill_record_locked(&process.record, "remove task", "remove task", 22, true)?;
                } else {
                    process.set_waiting_to_kill(Some("remove task".to_owned()));
                }
            }
            Ok(())
        })
    }

    // Capture the selected ProcessRecord at the original provider constructor/publish
    // point. The association subsequently retains that object, not a PID/name lookup.
    #[cfg(target_os = "android")]
    pub(crate) fn provider_record_reference(&self, expected: &ProcessSnapshot)
        -> Option<ProcessServiceReference> {
        self.inner.state.lock().processes.retained_record_for_snapshot(expected)
    }

    // Original getSdkSandboxProcessesForAppLocked reads the actual association list
    // written by ProcessList, not a search of current process names or default-empty receipt.
    pub(crate) fn sdk_sandboxes_for_oom(&self, uid: u32) -> Vec<ProcessServiceReference> {
        self.inner.state.lock().processes.sdk_sandboxes.get(&uid).cloned().unwrap_or_default()
    }

    /// Original ProcessRecord.updateProcessInfo on the retained listener record.
    /// AMS.mOomAdjuster is supplied by the same AMS adapter, not re-created by ProcessList.
    #[cfg(target_os = "android")]
    pub fn update_process_info_for_window(&self, source: &ProcessRecordReportReference,
        update_service_connection_activities: bool, activity_change: bool, update_oom_adj: bool,
        oom: &super::oom_adjuster::OomAdjusterAuthority) -> Result<(), CallbackFailure> {
        let _owner = self.inner.state.lock_owner();
        let process = source.retained_service_reference()?;
        if update_service_connection_activities {
            self.inner.state.lock().services.update_service_connection_activities_locked(&process);
        }
        // This is the same mThread, including dead-record cleanup. Do not use PID,
        // map membership, finished-attach or a replacement process's live thread.
        if process.application_thread_for_service().is_none() { return Ok(()); }
        self.update_lru_for_window_listener(source, activity_change)?;
        if update_oom_adj { oom.update_target_typed(&process, 1)?; }
        Ok(())
    }

    /// Original ProcessRecord listener updates its animation state and reruns the AMS adjustment.
    #[cfg(target_os = "android")]
    pub fn set_running_remote_animation_for_window(&self, source: &ProcessRecordReportReference,
        running: bool, oom: &super::oom_adjuster::OomAdjusterAuthority) -> Result<(), CallbackFailure> {
        if source.pid() == std::process::id() as i32 {
            native_framework::native_log_wtf::wtf_message(
                native_framework::native_log_wtf::SYSTEM, "ActivityManager",
                "system can't run remote animation")
                .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            return Ok(());
        }
        let _owner = self.inner.state.lock_owner();
        {
            let mut state = lock_unpoisoned(&source.record.process_state);
            if state.running_remote_animation == running {
                return Ok(());
            }
            state.running_remote_animation = running;
        }
        oom.update_target_typed(&source.retained_service_reference()?, 9)?;
        Ok(())
    }

    /// Original onStartActivity runs on the same retained ProcessRecord, under AMS.
    #[cfg(target_os = "android")]
    pub fn on_start_activity_for_window(&self, source: &ProcessRecordReportReference,
        top_state: i32, set_profile_proc: bool, package_name: Option<&str>, version_code: i64,
        oom: &super::oom_adjuster::OomAdjusterAuthority) -> Result<(), CallbackFailure> {
        let _owner = self.inner.state.lock_owner();
        let waiting = lock_unpoisoned(&source.record.waiting_to_kill).take();
        drop(waiting);
        if set_profile_proc {
            let profiler = self.app_profiler().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "ProcessRecord lost its original AMS AppProfiler member root")))?;
            let process = source.retained_service_reference()?;
            let internal = self.cached_activity_task_internal();
            profiler.set_profile_proc_from_window(&process, internal.as_ref())?;
        }
        if let Some(package) = package_name {
            let profiler = self.app_profiler().ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "ProcessRecord lost its original AMS ProcessStats member root")))?;
            profiler.add_provider_package(source, package, version_code)?;
        }
        self.update_process_info_for_window(source, false, true, true, oom)?;
        source.set_pending_ui_clean(true)?;
        lock_unpoisoned(&source.record.process_state).has_shown_ui = true;
        if lock_unpoisoned(&source.record.process_state).reported_proc_state > top_state {
            let _process = self.inner.lru.process_lock.lock();
            let process = source.retained_service_reference()?;
            lock_unpoisoned(&source.record.process_state).reported_proc_state = top_state;
            process.window.set_reported_proc_state(top_state)?;
            lock_unpoisoned(&source.record.process_state).cur_proc_state = top_state;
            process.window.set_current_proc_state(top_state);
            lock_unpoisoned(&source.record.process_state).cur_raw_proc_state = top_state;
        }
        Ok(())
    }

    /// Original listener service update on its same ProcessServiceRecord, without a name lookup.
    pub fn update_service_connection_activities_for_window(&self, source: &ProcessRecordReportReference)
        -> Result<(), CallbackFailure> {
        let _owner = self.inner.state.lock_owner();
        let process = source.retained_service_reference()?;
        self.inner.state.lock().services.update_service_connection_activities_locked(&process);
        Ok(())
    }

    /// Original ProcessRecord.appDied overload captures this Record's live pid/thread.
    pub fn app_died_for_window(&self, source: &ProcessRecordReportReference, reason: &str)
        -> Result<(), CallbackFailure> {
        let _owner = self.inner.state.lock_owner();
        let pid = source.record.pid();
        let thread = source.record.get();
        self.inner.handle_application_death(&source.record, pid, thread.as_ref(), false, Some(reason))
    }

    // ProcessRecord.updateProcessInfo's original LRU interval. The caller retains its
    // actual ProcessRecord/WPC, and every external WTF executes without a Rust data guard.
    #[cfg(target_os = "android")]
    pub(crate) fn update_lru_for_window_listener(&self,
        source: &ProcessRecordReportReference, activity_change: bool)
        -> Result<(), CallbackFailure> {
        let _owner = self.inner.state.lock_owner();
        let _process = self.inner.lru.process_lock.lock();
        let movement = {
            let mut global = self.inner.state.lock();
            let current = global.processes.records.get(&source.record.key)
                .filter(|row| Arc::ptr_eq(&row.thread, &source.record))
                .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    "live WindowProcessListener retained record is no longer on the native process map")))?;
            let key = current.spec.key.clone();
            global.processes.update_lru_process_position(&key, activity_change, false, None)
        };
        let Some(mut movement) = movement else { return Ok(()); };
        for index in (0..source.service_connection_count()).rev() {
            let connection = source.service_connection_at(index).ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "ProcessServiceRecord connection changed during original LRU traversal")))?;
            let dependency = self.inner.state.lock().services.lru_dependency_for_connection(&connection);
            let Some((server, diagnostic)) = dependency else { continue; };
            if server.has_client_activities() {
                if movement.next_activity_index >= 0 {
                    movement.next_activity_index = self.move_lru_dependency_for_listener(
                        &server, source, movement.next_activity_index, movement.lru_seq,
                        movement.now, "service connection", &diagnostic)?;
                }
            } else {
                movement.next_index = self.move_lru_dependency_for_listener(&server, source,
                    movement.next_index, movement.lru_seq, movement.now,
                    "service connection", &diagnostic)?;
            }
        }
        // This is the actual PPR outbound list populated/removed by ProviderMap, not
        // its incoming OOM counts and not a fabricated empty provider projection.
        for index in (0..source.provider_connection_count()).rev() {
            let connection = source.provider_connection_at(index)?;
            let Some(server) = connection.server() else { continue; };
            movement.next_index = self.move_lru_dependency_for_listener(&server, source,
                movement.next_index, movement.lru_seq, movement.now,
                "provider reference", &connection.diagnostic())?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)] // Original updateLruProcessInternalLSP parameters.
    fn move_lru_dependency_for_listener(&self, server: &ProcessServiceReference,
        source: &ProcessRecordReportReference, index: isize, lru_seq: u64, now: u64,
        what: &str, object: &str) -> Result<isize, CallbackFailure> {
        let result = self.inner.state.lock().processes
            .update_lru_dependency(server, index, lru_seq, now);
        if let Some(index) = result { return Ok(index); }
        // Native owner diagnostics identify the actual objects; they do not synthesize
        // Java class names, ART cast text or Java identityHashCode formatting.
        let message = format!("Adding dependent process {} uid {} not on LRU list: {what} \
            {object} from {} uid {}", server.process_name(), server.application_uid(),
            source.process_name(), source.application_uid());
        native_framework::native_log_wtf::wtf_message(
            native_framework::native_log_wtf::SYSTEM, "ActivityManager", &message)
            .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
        Ok(index)
    }

    /// The nullable ATMI lease captured once at the original AMS constructor slot. AppProfiler
    /// reads this same field for `isSleeping`, never performing another LocalServices lookup.
    pub(crate) fn cached_activity_task_internal(&self)
        -> Option<ActivityTaskManagerInternal> {
        // AMS stores one nullable LocalServices lookup. A null mAtmInternal explicitly means
        // screen-on to ProcessStats; it is not a new readiness failure or a fresh lookup.
        lock_unpoisoned(&self.inner.activity_task).as_ref()
            .and_then(|binding| binding.internal.clone())
    }

    /// AppProfiler's cached-app snapshot reads the canonical LRU and each ProcessRecord's
    /// mOptRecord under mProcLock. A frozen record without its actual transition timestamp
    /// is an unfinished producer, not a zero-duration frozen app.
    pub(crate) fn cached_watermark_frozen_durations(&self, now: u64)
        -> Result<Vec<i64>, String> {
        let _process = self.inner.lru.process_lock.lock();
        // forEachLruProcessesLOSP(true) reads these same retained ProcessRecords
        // under mProcLock alone; it neither enters AMS nor re-resolves their keys.
        let entries = lock_unpoisoned(&self.inner.lru.entries);
        let mut durations = Vec::new();
        for entry in entries.iter() {
            let fields = lock_unpoisoned(&entry.fields);
            if fields.cached_optimizer.frozen {
                let frozen_at = fields.cached_optimizer.freeze_unfreeze_time
                    .ok_or_else(|| "frozen ProcessRecord lacks original freeze timestamp".to_owned())?;
                durations.push(now.wrapping_sub(frozen_at) as i64);
            }
        }
        Ok(durations)
    }

    /// Original mLruProcesses.contains(proc), comparing the held allocation, not its key.
    pub(crate) fn anr_record_is_in_lru(&self, root:&ProcessAnrReference)->bool {
        let _process=self.inner.lru.process_lock.lock();
        lock_unpoisoned(&self.inner.lru.entries).iter().any(|record|
            Arc::ptr_eq(record,&root.record.record))
    }

    /// ProcessErrorStateRecord's original reverse-LRU PID selection under AMS/mProcLock.
    /// The exposed Service/Broadcast/Job/Provider callers have no parent ProcessRecord.
    pub fn anr_trace_pids(&self, process: &ProcessAnrFields, silent: bool, only_self: bool, parent: Option<&ProcessAnrReference>)
        -> (Vec<i32>, BTreeSet<i32>) {
        let _ams = self.inner.state.lock_owner();
        let mut first = vec![process.pid];
        let mut last = BTreeSet::new();
        if silent || only_self { return (first, last); }
        let mut parent_pid = process.pid;
        if let Some(parent) = parent {
            if parent.window().pid() > 0 { parent_pid = parent.window().pid(); }
        }
        if parent_pid != process.pid { first.push(parent_pid); }
        let system_pid = std::process::id() as i32;
        if system_pid != process.pid && system_pid != parent_pid { first.push(system_pid); }
        let _proc = self.inner.lru.process_lock.lock();
        let records = lock_unpoisoned(&self.inner.lru.entries).clone();
        for record in records.into_iter().rev() {
            let pid = record.pid();
            if record.retained_attachment_thread().is_some() && pid > 0 && pid != process.pid && pid != parent_pid && pid != system_pid {
                if record.is_persistent() || lock_unpoisoned(&record.services).treated_like_activity {
                    first.push(pid);
                } else { last.insert(pid); }
            }
        }
        (first, last)
    }

    /// AppProfiler.requestPssAllProcsLPr uses the existing forward LRU and retains the
    /// ProcessProfileRecord identities after dropping mProcLock, not a copied PID list.
    pub(crate) fn pss_profiles_in_lru_order(&self) -> Vec<ProcessPssProfile> {
        let _process = self.inner.lru.process_lock.lock();
        lock_unpoisoned(&self.inner.lru.entries).iter()
            .cloned().map(ProcessPssProfile).collect()
    }

    #[cfg(target_os = "android")]
    pub(crate) fn retained_lru_processes_for_oom(&self)
        -> Result<Vec<ProcessServiceReference>, CallbackFailure> {
        let _process = self.inner.lru.process_lock.lock();
        let records = lock_unpoisoned(&self.inner.lru.entries).clone();
        records.into_iter().map(|record| ProcessRecordReportReference { record }
            .retained_service_reference()).collect()
    }

    #[cfg(target_os = "android")]
    pub(crate) fn lru_service_start_for_oom(&self) -> usize {
        self.inner.state.lock().processes.lru_process_service_start
    }
    #[cfg(target_os = "android")]
    pub(crate) fn lru_record_for_oom(&self, index: usize) -> ProcessRecordReportReference {
        let record = Arc::clone(&lock_unpoisoned(&self.inner.lru.entries)[index]);
        ProcessRecordReportReference { record }
    }
    #[cfg(target_os = "android")]
    pub(crate) fn lru_record_for_oom_checked(&self, index: usize)
        -> Result<ProcessRecordReportReference, CallbackFailure> {
        let (record, size) = {
            let entries = lock_unpoisoned(&self.inner.lru.entries);
            (entries.get(index).cloned(), entries.len())
        };
        // Original ArrayList.get uses Objects.checkIndex; construct its exact
        // exception only after the storage borrow has ended. The successful
        // local retains the same whole ProcessRecord across original callbacks.
        match record {
            Some(record) => Ok(ProcessRecordReportReference { record }),
            None => Err(native_throwable_sdk::index_out_of_bounds_message(Some(
                &format!("Index {index} out of bounds for length {size}")
                    .to_utf16_vec()))),
        }
    }
    #[cfg(target_os = "android")]
    pub(crate) fn lru_record_count_for_oom(&self) -> usize {
        lock_unpoisoned(&self.inner.lru.entries).len()
    }
    #[cfg(target_os = "android")]
    pub(crate) fn replace_lru_record_for_oom(&self, index: usize,
        record: &ProcessRecordReportReference) {
        // Caller holds the original AMS/mProcLock. ArrayList.set replaces this
        // member, not a ProcessMap row. Release the old strong outside its storage borrow.
        let previous = std::mem::replace(&mut lock_unpoisoned(&self.inner.lru.entries)[index],
            Arc::clone(&record.record));
        drop(previous);
    }

    /// Resolve one current record without changing its generation; OOM's state writer and
    /// AppProfiler share this ProcessRecord's ProcessProfileRecord fields.
    pub(crate) fn pss_profile_for_current(&self, expected: &ProcessSnapshot)
        -> Option<ProcessPssProfile> {
        let global = self.inner.state.lock();
        global.processes.records.get(&expected.key)
            .filter(|record| record.thread.start_seq() == expected.start_seq
                && record.pid() == expected.pid)
            .map(|record| ProcessPssProfile(Arc::clone(&record.thread)))
    }

    /// Original mPidsSelfLocked membership check for native PSS attribution.
    pub(crate) fn has_managed_pid(&self, pid: i32) -> bool {
        let global = self.inner.state.lock();
        global.processes.pids.key(&pid).is_some()
    }

    /// Original ProcessList.getUidRecordLOSP over the already-shared mActiveUids authority.
    pub(crate) fn has_active_uid_record(&self, uid: i32) -> Result<bool, String> {
        let _process = self.inner.lru.process_lock.lock();
        self.inner.uid_state().map_err(|error| error.to_string())?
            .active_uid_record(uid).map(|record| record.is_some())
            .map_err(|error| error.to_string())
    }

    /// AppProfiler's forEachLruProcessesLOSP(true) one-index read. Clearing
    /// mProcStateChanged precedes the UI_HIDDEN test and Binder call for this exact record.
    pub(crate) fn modern_trim_record_at(&self, index: usize)
        -> Result<ModernTrimRecord, String> {
        let _process = self.inner.lru.process_lock.lock();
        let record = lock_unpoisoned(&self.inner.lru.entries)
            .get(index).cloned()
            .ok_or_else(|| "AppProfiler LRU changed during modern trim iteration".to_owned())?;
        let proc_state = {
            let mut state = lock_unpoisoned(&record.process_state);
            state.proc_state_changed = false;
            state.cur_proc_state
        };
        Ok(ModernTrimRecord {
            proc_state,
            record: ProcessRecordReportReference { record }.retained_service_reference()
                .map_err(|error| error.to_string())?,
        })
    }


    /// WindowProcessListener.setPendingUiCleanAndForceProcessStateUpTo on the exact retained
    /// ProcessRecord generation. The listener first sets Profile/WPC pendingUiClean, then
    /// conditionally writes reported, current and raw states in the Java order.
    pub fn set_pending_ui_clean_and_force_process_state_up_to(
        &self, reference: &ProcessRecordReportReference, new_state: i32,
    ) -> Result<(), CallbackFailure> {
        let _ams = self.inner.state.lock_owner();
        let _process = self.inner.lru.process_lock.lock();
        // The listener is the WPC's own ProcessRecord object. A record already removed by
        // removeProcessLocked (e.g. a crash) still takes pendingUiClean; its process-state row
        // is gone and has no further reader, so the force-state writes end there.
        reference.record.set_pending_ui_clean(true)?;
        let window = {
            let mut global = self.inner.state.lock();
            let Some(record) = global.processes.records.get_mut(&reference.record.key)
                .filter(|record| Arc::ptr_eq(&record.thread, &reference.record)) else { return Ok(()); };
            if record.process_state.values(|state| state.reported_proc_state) <= new_state {
                return Ok(());
            }
            record.process_state.update(|state| state.reported_proc_state = new_state);
            Arc::clone(&record.window_process)
        };
        window.set_reported_proc_state(new_state)?;
        let mut global = self.inner.state.lock();
        let Some(record) = global.processes.records.get_mut(&reference.record.key)
            .filter(|record| Arc::ptr_eq(&record.thread, &reference.record)) else { return Ok(()); };
        record.process_state.update(|state| state.cur_proc_state = new_state);
        window.set_current_proc_state(new_state);
        record.process_state.update(|state| state.cur_raw_proc_state = new_state);
        Ok(())
    }

    pub(crate) fn process_monitor(&self) -> &parking_lot::ReentrantMutex<()> {
        &self.inner.lru.process_lock
    }

    /// Original AMS.setRenderThread and current-state scheduling on the same retained record.
    pub fn set_render_thread(&self, calling_pid: i32, tid: i32) -> Result<(), CallbackFailure> {
        let _process = self.inner.lru.process_lock.lock();
        let priority = |priority| native_framework::native_process_priority::set_thread_priority(
            tid, priority).map_err(|error| unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) });
        if calling_pid == std::process::id() as i32 { return priority(10); }
        let Some(record) = self.inner.pids.record_for_render_thread(calling_pid) else { return Ok(()); };
        if lock_unpoisoned(&record.fields).render_thread_tid != 0 || tid <= 0 { return Ok(()); }
        if !native_framework::native_process_thread_membership::is_thread_in_process(calling_pid, tid)? {
            return Err(native_framework::native_throwable_sdk::illegal_argument_message(Some(
                &"Render thread does not belong to process".to_utf16_vec())));
        }
        lock_unpoisoned(&record.fields).render_thread_tid = tid;
        let is_top = lock_unpoisoned(&record.process_state).current_scheduling_group == SCHED_GROUP_TOP_APP;
        if is_top {
            if self.inner.state.use_fifo_ui_scheduling() {
                // setRenderThread propagates the original Process exception; it
                // does not use scheduleAsFifoPriority's two selected catches.
                native_framework::native_process_priority::set_thread_scheduler(
                    tid, 1 | 0x4000_0000, 1)
                    .map_err(|error| unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) })?;
            } else { priority(-10)?; }
        }
        Ok(())
    }

    /// AMS.getPackageProcessState visits its actual LRU backwards under mProcLock. The
    /// PROCESS_STATE_NONEXISTENT result follows from this owner's records, not a package/UID
    /// heuristic; killed/removed flags do not add a filter absent from the original visitor.
    pub fn package_process_state(&self, package: &str) -> i32 {
        let _process = self.inner.lru.process_lock.lock();
        let lru = lock_unpoisoned(&self.inner.lru.entries);
        let mut result = PROCESS_STATE_NONEXISTENT;
        for record in lru.iter().rev() {
            let candidate = record.set_proc_state.load(Ordering::Acquire);
            if result > candidate && (record.package_names().iter().any(|name| name == package)
                || lock_unpoisoned(&record.package_dependencies).contains(package)) {
                result = candidate;
            }
        }
        result
    }

    /// FreezeHandler.onBlockingFileLock copies the actual mPidsSelfLocked entry,
    /// releases only that monitor, then reads curAdj while AMS/mProcLock remain held.
    pub(crate) fn file_lock_process_for_pid(&self, pid: i32) -> Option<ProcessRecordReportReference> {
        let pids = self.inner.state.lock().processes.pids.clone();
        pids.with_locked_record(pid, |record|
            record.map(|record| ProcessRecordReportReference { record }))
    }

    /// Original AMS.mProcLock for a same-process result receiver that arrives from android.fg.
    /// The callback is invoked while the shared monitor remains held, including failure paths.
    pub fn with_process_monitor<R>(&self, operation: impl FnOnce() -> R) -> R {
        let _process = self.inner.lru.process_lock.lock();
        operation()
    }

    /// Enters the original AMS monitor shared with ProcessList, ActiveServices and broadcasts.
    /// No mutable state borrow is held across `operation`, so same-thread owner reentry is safe.
    pub fn with_activity_manager_monitor<T>(&self, operation: impl FnOnce() -> T) -> T {
        let _owner = self.inner.state.lock_owner();
        operation()
    }

    /// IActivityManager.setHasTopUi after the AMS caller permission check and identity clear.
    /// The PID map and ProcessStateRecord are observed under the original monitor order.
    #[cfg(target_os = "android")]
    pub fn set_has_top_ui(&self, pid: i32, shown: bool,
        oom: &super::oom_adjuster::OomAdjusterAuthority) -> Result<(), CallbackFailure> {
        let _owner = self.inner.state.lock_owner();
        let pids = self.inner.state.lock().processes.pids.clone();
        let changed = pids.with_locked_record(pid, |record| {
            let Some(record) = record else {
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::SYSTEM, "ActivityManager",
                    &format!("setHasTopUi called on unknown pid: {pid}"));
                return Ok::<_, CallbackFailure>(None);
            };
            let mut state = lock_unpoisoned(&record.process_state);
            if state.has_top_ui == shown {
                return Ok(None);
            }
            let process = ProcessRecordReportReference { record: record.clone() }.retained_service_reference()?;
            state.has_top_ui = shown;
            process.window.set_has_top_ui(shown);
            Ok(Some(process))
        })?;
        if let Some(process) = changed {
            oom.update_target_typed(&process, 9)?; // OOM_ADJ_REASON_UI_VISIBILITY
        }
        Ok(())
    }

    /// AMS LocalService.setHasOverlayUi: AMS monitor, original PID-map lookup, mState
    /// equality/write, same WPC mirror and target OOM update with UI_VISIBILITY reason.
    /// No Binder identity is changed, and an OOM failure does not undo the field write.
    #[cfg(target_os = "android")]
    pub fn set_has_overlay_ui(&self, pid: i32, shown: bool,
        oom: &super::oom_adjuster::OomAdjusterAuthority) -> Result<(), CallbackFailure> {
        let _owner = self.inner.state.lock_owner();
        // Only the map handle is copied while borrowing AMS fields. The original PID
        // owner retains its monitor during selection and the null-record warning.
        let pids = self.inner.state.lock().processes.pids.clone();
        let process = pids.with_locked_record(pid, |record|
            -> Result<Option<ProcessServiceReference>, CallbackFailure> {
            let Some(record) = record else {
                native_framework::native_log_output::warning(
                    native_framework::native_log_output::SYSTEM, "ActivityManager",
                    &format!("setHasOverlayUi called on unknown pid: {pid}"));
                return Ok(None);
            };
            // Retain both original members before leaving mPidsSelfLocked, including
            // when its removed_record owns a row no longer present in mProcessNames.
            ProcessRecordReportReference { record }.retained_service_reference().map(Some)
        })?;
        let Some(process) = process else { return Ok(()); };
        {
            let mut state = lock_unpoisoned(&process.record.record.process_state);
            if state.has_overlay_ui == shown { return Ok(()); }
            state.has_overlay_ui = shown;
        }
        process.window.set_has_overlay_ui(shown);
        // Original OOM_ADJ_REASON_UI_VISIBILITY; its boolean result is ignored.
        oom.update_target_typed(&process, 9)?;
        Ok(())
    }

    /// Original AMS.updateForceBackgroundCheck, under AMS then mProcLock.
    /// The enabled transition must enter ProcessList's unfinished ActiveUids stop path; no
    /// empty UID projection or successful no-op is substituted for that operation.
    pub fn update_force_background_check(&self, enabled: bool) -> Result<(), String> {
        let _owner = self.inner.state.lock_owner();
        let _process = self.inner.lru.process_lock.lock();
        {
            let mut state = self.inner.state.lock();
            if state.force_background_check == enabled { return Ok(()); }
            state.force_background_check = enabled;
        }
        if enabled {
            return Err("ProcessList.doStopUidForIdleUidsLocked ActiveUids/AMS.doStopUidLocked unfinished".to_owned());
        }
        Ok(())
    }

    pub(crate) fn install_lifecycle_hooks(&self, hooks: Arc<dyn ProcessLifecycleHooks>) {
        let mut installed = lock_unpoisoned(&self.inner.lifecycle_hooks);
        *installed = Some(match installed.take() {
            Some(first) => Arc::new(ChainedProcessLifecycleHooks {
                first,
                second: hooks,
            }),
            None => hooks,
        });
    }

    /// Adds ContentProviderHelper to ProcessList's one lifecycle fan-out. Hook callbacks only
    /// capture the exact generation while the AMS state lock is held; provider mutation and all
    /// resulting process/Binder effects run from the returned post action after that lock drops.
    #[cfg(target_os = "android")]
    pub fn attach_content_provider_lifecycle(
        &self,
        authority: Weak<ActivityManagerContentProviderAuthority>,
    ) {
        self.install_lifecycle_hooks(Arc::new(ContentProviderProcessLifecycleHooks { authority }));
    }

    /// Adds the sole AMS BackupRecord lifecycle consumer to ProcessList's existing fan-out.
    pub fn attach_backup_record_lifecycle(
        &self,
        source: Arc<dyn BackupRecordProcessLifecycleSource>,
    ) {
        self.install_lifecycle_hooks(Arc::new(BackupRecordProcessLifecycleHooks { source }));
    }

    pub(crate) fn publish_backup_record_locked(
        &self,
        global: &mut ActivityManagerState,
        request: BackupRecordRequest,
        hosting: HostingRecord,
    ) -> Result<BackupRecordPublication, String> {
        let process_start = request.package.process_start.clone();
        if hosting.hosting_type != HostingType::Backup {
            return Err("BackupRecord process start requires backup hosting".to_owned());
        }
        if request.package.package_generation == 0
            || request.package.process_start.package_name.is_empty()
            || request.package.process_start.key.process_name.is_empty()
            || request.package.process_start.package_uid != process_start.key.uid
            || request.package.app_id != process_start.package_uid % PER_USER_RANGE
            || request.package.instantiated_user_id != process_start.user_id
            || request.restricted_mode_if_new_process != matches!(request.backup_mode, 1 | 3)
        {
            return Err("BackupRecord Package/process projection is inconsistent".to_owned());
        }
        let next_generation = global
            .backup_records
            .next_connection_generation
            .checked_add(1)
            .filter(|generation| *generation <= i64::MAX as u64)
            .ok_or_else(|| "BackupRecord connection generation exhausted".to_owned())?;

        let processes_ready = global.processes_ready;
        let disposition = self
            .request_start_locked(
                &mut global.processes,
                processes_ready,
                process_start.clone(),
                request.package.package_generation,
                hosting,
                None,
            )
            .map_err(|error| error.to_string())?;
        let process_record = global
            .processes
            .records
            .get_mut(&process_start.key)
            .ok_or_else(|| "BackupRecord process disappeared during publication".to_owned())?;
        if process_record.spec.package_uid != request.package.process_start.package_uid
            || process_record.spec.user_id != request.package.instantiated_user_id
            || process_record.launch_package_generation != request.package.package_generation
        {
            return Err(
                "BackupRecord selected a process owned by another package generation".to_owned(),
            );
        }

        // API 34 only sets this bit for a regular-app full backup. It deliberately does not clear
        // a pre-existing true bit when another mode replaces the target.
        if (FIRST_APPLICATION_APP_ID..=LAST_APPLICATION_APP_ID).contains(&request.package.app_id)
            && request.backup_mode == 1
        {
            process_record.in_full_backup = true;
        }
        process_record.hosting_backup = true;
        let process = process_record.snapshot();
        let process_root = ProcessServiceReference {
            record: ProcessRecordReportReference { record: Arc::clone(&process_record.thread) },
            window: Arc::clone(&process_record.window_process),
        };

        global.backup_records.next_connection_generation = next_generation;
        let target_user_id = request.package.target_user_id;
        let record = BackupRecordSnapshot {
            connection_generation: next_generation,
            package: request.package,
            backup_mode: request.backup_mode,
            backup_destination: request.backup_destination,
            restricted_mode_if_new_process: request.restricted_mode_if_new_process,
            platform_or_system_ui_singleton: request.platform_or_system_ui_singleton,
            target_user_running: request.target_user_running,
            target_user_unlocked: request.target_user_unlocked,
            device_encrypted_storage_ready: request.device_encrypted_storage_ready,
            credential_encrypted_storage_ready: request.credential_encrypted_storage_ready,
            process,
            process_root,
            connection_callback: request.connection_callback,
        };
        let replaced_backup_uid = global
            .backup_records
            .targets
            .insert(target_user_id, record.clone())
            .map(|old| old.package_uid());
        let backing_up_uid = record
            .process
            .in_full_backup
            .then_some(record.package_uid());

        // Keep the exact ProcessList observable disposition live for diagnostics without adding a
        // second state bit to BackupRecord.
        let _ = disposition;
        Ok(BackupRecordPublication {
            record,
            replaced_backup_uid,
            backing_up_uid,
        })
    }

    /// Returns API-34's restricted bindApplication decision for this exact attaching process.
    pub fn restricted_backup_mode_for_attach(
        &self,
        process: &ProcessSnapshot,
    ) -> Option<(bool, BackupRecordSnapshot)> {
        let global = self.inner.state.lock();
        let target = global.backup_records.targets.get(&process.user_id)?;
        let exact_launch = target.process.key == process.key
            && target.process.pid == process.pid
            && target.process.start_seq == process.start_seq
            && target.process.launch_package_generation == process.launch_package_generation;
        let restricted = exact_launch
            && target.package_name() == process.key.process_name
            && target.package_uid() >= FIRST_APPLICATION_APP_ID
            && matches!(target.backup_mode, 1 | 3);
        Some((restricted, target.clone()))
    }

    /// Validates ActivityThread's asynchronous create result against both current AMS records.
    /// The returned Backup capability is invoked only after this lock has been released.
    pub fn route_backup_agent_created(
        &self,
        connection_generation: u64,
        target_user_id: u32,
        package_name: &str,
        caller_pid: i32,
        caller_uid: u32,
    ) -> Option<BackupRecordSnapshot> {
        let global = self.inner.state.lock();
        let target = global.backup_records.targets.get(&target_user_id)?;
        if target.connection_generation != connection_generation
            || target.package_name() != package_name
            || target.process.pid != caller_pid
            || target.process.key.uid != caller_uid
        {
            return None;
        }
        let process = global.processes.records.get(&target.process.key)?;
        if process.pid() != target.process.pid
            || process.thread.start_seq() != target.process.start_seq
            || process.application_thread() != target.process.application_thread
            || !process.attached
        {
            return None;
        }
        Some(target.clone())
    }

    /// API-34 `clearPendingBackup`: clear only hosting and the target; retain inFullBackup.
    pub fn clear_pending_backup_record(&self, target_user_id: u32) -> Option<BackupRecordSnapshot> {
        let mut global = self.inner.state.lock();
        let target = global.backup_records.targets.remove(&target_user_id)?;
        if let Some(process) = global.processes.records.get_mut(&target.process.key) {
            if process.thread.start_seq() == target.process.start_seq
                || target.process.persistent && process.thread.is_persistent() && process.hosting_backup
            {
                process.hosting_backup = false;
            }
        }
        Some(target)
    }

    pub(crate) fn unbind_backup_record_locked(
        global: &mut ActivityManagerState,
        target_user_id: u32,
        package_name: &str,
        expected_connection_generation: Option<u64>,
    ) -> Option<BackupRecordUnbind> {
        let target = global.backup_records.targets.get(&target_user_id)?;
        if target.package_name() != package_name
            || expected_connection_generation
                .map(|generation| generation != target.connection_generation)
                .unwrap_or(false)
        {
            return None;
        }
        let target = global.backup_records.targets.remove(&target_user_id)?;
        let application_thread = global
            .processes
            .records
            .get_mut(&target.process.key)
            .and_then(|process| {
                if process.thread.start_seq() != target.process.start_seq
                    && !(target.process.persistent
                        && process.thread.is_persistent()
                        && process.hosting_backup)
                {
                    return None;
                }
                process.in_full_backup = false;
                process.hosting_backup = false;
                process.application_thread()
            });
        Some(BackupRecordUnbind {
            record: target,
            application_thread,
        })
    }

    pub fn backup_record(&self, target_user_id: u32) -> Option<BackupRecordSnapshot> {
        self.inner
            .state
            .lock()
            .backup_records
            .targets
            .get(&target_user_id)
            .cloned()
    }

    /// Atomically claims the AMS ContentProvider Binder handoff for one spawned app generation.
    ///
    /// This runs before `attachApplication`, matching the Native app-process bootstrap order. The
    /// caller PID/UID come only from the Binder driver. The first locked read prevents arbitrary
    /// callers from creating pidfd pins for guessed start sequences; the pidfd check then pins the
    /// exact kernel generation, and the second locked read closes death/PID-reuse races before the
    /// one-shot bit is committed on the same ProcessRecord.
    pub fn claim_content_provider_app_process_handoff(
        &self,
        pid: i32,
        uid: u32,
        start_seq: u64,
    ) -> Result<(), ContentProviderAppProcessHandoffError> {
        if pid <= 0 || start_seq == 0 || u32::try_from(pid).ok() == Some(std::process::id()) {
            return Err(ContentProviderAppProcessHandoffError::InvalidIdentity {
                pid,
                uid,
                start_seq,
            });
        }

        let validate = |state: &ProcessListState| {
            let mapped_key = state.pids.key(&pid);
            let mapped_matches = mapped_key.as_ref().filter(|key| {
                state
                    .records
                    .get(key)
                    .map(|record| {
                        record.pid() == pid
                            && !record.thread.pending_start()
                            && record.spec.start_uid == uid
                            && record.thread.start_seq() == start_seq
                            && key.uid == uid
                    })
                    .unwrap_or(false)
            });
            // API 34 permits attachApplication to beat ProcessList's async spawn-result update.
            // The Native handoff precedes attach, so it must recognize the identical pending-start
            // generation without prematurely publishing its PID or consuming mPendingStarts.
            let pending_key = state.pending_starts.get(&start_seq).filter(|key| {
                state
                    .records
                    .get(key)
                    .map(|record| {
                        record.pid() == 0
                            && record.thread.pending_start()
                            && record.spec.start_uid == uid
                            && record.thread.start_seq() == start_seq
                            && key.uid == uid
                    })
                    .unwrap_or(false)
            });
            let key = mapped_matches.or(pending_key).cloned().ok_or_else(|| {
                mapped_key
                    .as_ref()
                    .and_then(|key| state.records.get(key))
                    .map(
                        |record| ContentProviderAppProcessHandoffError::MismatchedProcess {
                            pid,
                            expected_uid: record.spec.start_uid,
                            actual_uid: uid,
                            expected_start_seq: record.thread.start_seq(),
                            actual_start_seq: start_seq,
                        },
                    )
                    .unwrap_or(ContentProviderAppProcessHandoffError::MissingProcess {
                        pid,
                        uid,
                        start_seq,
                    })
            })?;
            let record = state
                .records
                .get(&key)
                .expect("validated handoff key has no ProcessRecord");
            if record.attached
                || record.thread.pending_finish_attach.load(Ordering::Acquire)
                || record.application_thread().is_some()
                || record.thread.is_killed_by_am()
            {
                return Err(ContentProviderAppProcessHandoffError::InvalidProcessState {
                    pid,
                    uid,
                    start_seq,
                    pending_start: record.thread.pending_start(),
                    attached: record.attached,
                });
            }
            if record.providers.app_process_handoff_claimed {
                return Err(ContentProviderAppProcessHandoffError::AlreadyClaimed {
                    pid,
                    uid,
                    start_seq,
                });
            }
            Ok(key)
        };

        {
            let global = self.inner.state.lock();
            validate(&global.processes)?;
        }
        self.inner
            .spawner
            .pin_generation(pid, uid, start_seq)
            .map_err(|message| {
                ContentProviderAppProcessHandoffError::ProcessGenerationPinFailed {
                    pid,
                    uid,
                    start_seq,
                    message,
                }
            })?;

        let mut global = self.inner.state.lock();
        let key = match validate(&global.processes) {
            Ok(key) => key,
            Err(error) => {
                // The first validation may race normal ProcessList removal. If removal released
                // its generation before `pin_generation` installed this pidfd, no later owner
                // will see or release the new entry. Missing/mismatched state proves that this
                // exact start sequence no longer owns a ProcessRecord, so close that stale pin.
                // An already-claimed or attaching exact generation still owns the shared pin.
                let release_stale_pin = matches!(
                    &error,
                    ContentProviderAppProcessHandoffError::MissingProcess { .. }
                        | ContentProviderAppProcessHandoffError::MismatchedProcess { .. }
                );
                drop(global);
                if release_stale_pin {
                    self.inner.spawner.release_generation(pid, uid, start_seq);
                }
                return Err(error);
            }
        };
        global
            .processes
            .records
            .get_mut(&key)
            .expect("validated ContentProvider handoff ProcessRecord disappeared")
            .providers
            .app_process_handoff_claimed = true;
        Ok(())
    }

    // attachApplicationLocked's RemoteException catch is a resetPackageList +
    // direct restart of the SAME app. It is not removeProcess/appDied and must
    // not run a second PhaseAll cleanup after replacing an old attachment.
    fn restart_link_failed_application(&self, app: &Arc<ProcessRecordReference>)
        -> Result<(), CallbackFailure> {
        if let Some(profiler) = self.app_profiler() {
            profiler.process_stats_reset_packages(&ProcessPssProfile(Arc::clone(app)))?;
        }
        app.reset_package_list();
        if app.pending_start() { return Ok(()); }
        let (process, timeout_token, window, spec, generation) = {
            let global = self.inner.state.lock();
            let record = global.processes.records.get(&app.key)
                .filter(|record| Arc::ptr_eq(&record.thread, app)).ok_or_else(||
                    ProcessStartError::InvalidProcessStart(
                        "link-failure restart lost its original ProcessRecord".to_owned())
                        .into_callback_failure())?;
            (record.snapshot(), record.timeout_token, Arc::clone(&record.window_process),
                record.launch_spec.clone().ok_or_else(||
                    ProcessStartError::InvalidProcessStart(
                        "link-failure restart has no original launch inputs".to_owned())
                        .into_callback_failure())?, record.launch_package_generation)
        };
        if process.pid > 0 && process.pid != std::process::id() as i32 {
            let permissions = self.inner.permission_projection().ok_or_else(||
                ProcessStartError::PermissionProjectionUnavailable.into_callback_failure())?;
            {
                let mut global = self.inner.state.lock();
                if global.processes.pids.with_locked_record(process.pid, |record| record)
                    .as_ref().map_or(false, |record| Arc::ptr_eq(record, app)) {
                    self.inner.try_unmap_pid(&mut global.processes,
                        process.pid, permissions.as_ref())?;
                }
            }
            if let Some(handler) = lock_unpoisoned(&self.inner.timeout_events).clone() {
                handler.handler().remove_callbacks_and_messages(Some(timeout_token))
                    .map_err(CallbackFailure::new)?;
            }
            app.set_pid(0);
            window.set_pid(0);
            app.set_start_seq(0);
            self.inner.release_generation(&process);
        }
        if let Some(link) = app.death_link() { link.unlink_original()?; }
        app.set_death_link(None);
        app.dying_pid.store(0, Ordering::Relaxed);
        let (result, retained) = {
            let mut global = self.inner.state.lock();
            global.processes.processes_on_hold.retain(|key| key != &app.key);
            let result = self.request_start_locked(&mut global.processes, true,
                spec, generation, HostingRecord::new(HostingType::LinkFail,
                    Some(app.key.process_name.clone())), None);
            let retained = global.processes.records.get(&app.key)
                .map(ProcessRecord::service_reference);
            (result, retained)
        };
        self.complete_start_attempt(result, retained.as_ref())
            .map_err(ProcessStartError::into_callback_failure)?;
        Ok(())
    }

    /// Validates the inbound Binder PID/UID/startSeq before publishing the app thread.
    pub fn attach_application(
        &self,
        pid: i32,
        uid: u32,
        start_seq: u64,
        application_thread: SpIBinder,
        _wait_for_finish_attach: bool,
    ) -> Result<ProcessAttachResult, AttachError> {
        // API 34 explicitly excludes MY_PID from app-record lookup; accepting it here would let
        // a local system-UID call replace system_server's canonical ApplicationThread. Ordinary
        // remote `startSeq == 0` calls continue through the rejection path below so the invalid
        // app process is dropped as in attachApplicationLocked.
        if pid <= 0 || u32::try_from(pid).ok() == Some(std::process::id()) {
            return Err(AttachError::MissingProcess {
                pid,
                uid,
                start_seq,
            });
        }

        let _owner = self.inner.state.lock_owner();
        let permissions = self.inner.permission_projection()
            .expect("accepted process start lost its PID-permission projection");
        // The original stale-PID branch cleans the retained old app before it
        // looks up mPendingStarts, links the inbound Binder or publishes any new
        // attachment. Failure leaves precisely that cleanup prefix in place.
        let replaced = {
            let global = self.inner.state.lock();
            global.processes.pids.key(&pid).and_then(|key|
                global.processes.records.get(&key)).filter(|record|
                    record.spec.start_uid != uid || record.thread.start_seq() != start_seq)
                .map(|record| (record.service_reference(), record.snapshot()))
        };
        let replaced_process = if let Some((old, process)) = replaced {
            self.inner.clean_up_replaced_application(&old.record.record, pid,
                ReplacementCleanup { restarting: false, allow_restart: false,
                    replacing_pid: true }).map_err(AttachError::ReplacementCleanup)?;
            let mut global = self.inner.state.lock();
            if global.processes.pids.with_locked_record(pid, |record| record)
                .as_ref().map_or(false, |record| Arc::ptr_eq(record, &old.record.record)) {
                self.inner.try_unmap_pid(&mut global.processes, pid, permissions.as_ref())
                    .map_err(AttachError::ReplacementCleanup)?;
            }
            Some(process)
        } else { None };

        // Validate against the canonical ProcessList before opening a pidfd. Binder callers can
        // choose `startSeq`; pinning first would let one live process consume an unbounded number
        // of descriptors under invented sequence keys. This is only a preflight: the complete
        // PID/UID/startSeq state is checked again after pinning to close removal and PID-reuse
        // races. A mismatched PID mapping is still admitted when the exact pending start exists,
        // preserving API 34's stale-PID cleanup followed by the attach-wins path.
        let candidate = {
            let global = self.inner.state.lock();
            let state = &global.processes;
            let mapped = state.pids.key(&pid).and_then(|key| {
                state.records.get(&key).filter(|record| {
                    record.pid() == pid
                        && record.spec.start_uid == uid
                        && record.thread.start_seq() == start_seq
                }).map(|record| Arc::clone(&record.thread))
            });
            mapped.or_else(|| state.pending_starts.get(&start_seq).and_then(|key| {
                state.records.get(key).filter(|record| {
                    record.thread.pending_start()
                        && record.spec.start_uid == uid
                        && record.thread.start_seq() == start_seq
                }).map(|record| Arc::clone(&record.thread))
            }))
        };
        let Some(candidate) = candidate else {
            return self.reject_attach(
                pid,
                uid,
                start_seq,
                false,
                AttachError::MissingProcess {
                    pid,
                    uid,
                    start_seq,
                },
            );
        };

        self.inner
            .spawner
            .pin_generation(pid, uid, start_seq)
            .map_err(|message| AttachError::ProcessGenerationPinFailed {
                pid,
                uid,
                start_seq,
                message,
            })?;
        let hooks = self.inner.lifecycle_hooks();
        // attach may win procStart. Its original handleProcessStartedLocked
        // publication and callbacks precede the previous-thread cleanup/link.
        let early_started = {
            let mut global = self.inner.state.lock();
            let state = &mut global.processes;
            if state.pids.key(&pid).is_none() {
                let key = candidate.key.clone();
                state.pending_starts.remove(&start_seq);
                if let Err(failure) = self.inner.revalidate_pending_package_startability(
                    state, &key, uid, start_seq) {
                    if native_framework::native_throwable_sdk::has_catch_membership(&failure,
                        native_framework::native_throwable_sdk::CatchMembership::Security) {
                        self.inner.reject_package_startability_locked(
                            &mut global, &key, pid, uid, start_seq);
                        drop(global);
                        return self.reject_attach(pid, uid, start_seq, true,
                            AttachError::PackageStartabilityRejected { pid, uid, start_seq,
                                message: "Package is frozen;".to_owned() });
                    }
                    return Err(AttachError::ProcessStartValidation(failure));
                }
                let record = state.records.get_mut(&key)
                    .expect("pending start references missing ProcessRecord");
                record.set_pid(pid);
                record.thread.set_pending_start(false);
                record.package_startability_receipt = None;
                let denied_permissions = record.launch_spec.as_ref()
                    .expect("pending ProcessRecord has no resolved launch spec")
                    .denied_permissions.clone();
                self.inner.notify_watchdog_process(&key.process_name, pid, true)
                    .map_err(AttachError::ReplacementCleanup)?;
                self.inner.map_pid(state, pid, Arc::clone(&candidate),
                    &denied_permissions, permissions.as_ref());
                let process = state.records.get(&key)
                    .expect("mapped PID references missing ProcessRecord").snapshot();
                hooks.as_ref().and_then(|hooks|
                    hooks.process_started_locked(&mut global, &process))
            } else { None }
        };
        if let Some(action) = early_started { action().map_err(AttachError::ReplacementCleanup)?; }
        let replaced_attachment = candidate.get().is_some();
        if replaced_attachment {
            self.inner.clean_up_replaced_application(&candidate, pid,
                ReplacementCleanup { restarting: true, allow_restart: true,
                    replacing_pid: false }).map_err(AttachError::ReplacementCleanup)?;
        }
        let mut linked_death_recipient = if application_thread.is_remote() {
            let callback = Arc::new(ApplicationDeathRecipient {
                owner: Arc::downgrade(&self.inner), record: Arc::downgrade(&candidate),
                registered_root: Mutex::new(Some((Arc::clone(&self.inner), Arc::clone(&candidate)))),
            });
            let delivery = Arc::clone(&callback);
            let attached_thread = application_thread.clone();
            let recipient = BinderDeathRecipient::new_fallible(move |_| {
                // The original recipient enters the same AMS monitor. Do not
                // sample a pre-monitor death flag and invent an extra attach
                // rejection before bindApplication's original catch boundary.
                delivery.deliver(pid, start_seq, &attached_thread)
            });
            if let Err(status) = recipient.link(&application_thread) {
                callback.release_registration_root();
                // attachApplicationLocked catches RemoteException only. Error and other
                // runtime failures retain the original shared Binder producer carrier.
                if !status.is_remote_failure() {
                    return Err(AttachError::ReplacementCleanup(
                        native_framework::native_binder_death::failure::status_to_callback_failure(
                            status.original_link_exception_status())));
                }
                self.restart_link_failed_application(&candidate)
                    .map_err(AttachError::ReplacementCleanup)?;
                return Err(AttachError::ApplicationThreadLinkFailed {
                        pid,
                        uid,
                        start_seq,
                        message: format!("{status:?}"),
                    });
            }
            Some((recipient, callback))
        } else {
            None
        };
        let result: Result<AttachCommit, AttachRejection> = (|| {
            let mut global = self.inner.state.lock();
            let state = &mut global.processes;
            let mut death_links = Vec::new();
            let Some(key) = state.pids.key(&pid) else {
                return Err((
                    AttachError::MissingProcess {
                        pid,
                        uid,
                        start_seq,
                    },
                    death_links,
                ));
            };
            let record = state
                .records
                .get_mut(&key)
                .expect("PID map references missing ProcessRecord");
            if !Arc::ptr_eq(&record.thread, &candidate) {
                return Err((AttachError::MissingProcess { pid, uid, start_seq }, death_links));
            }
            if let Some(death_link) = record.take_application_attachment_cleanup(true) {
                death_links.push(death_link);
            }
            // AOSP does not make the ApplicationThread active until bindApplication returns.
            // Retain the linked Binder while the bind payload is assembled, but do not expose
            // this ProcessRecord as an attached caller or component target yet.
            record.attached = false;
            record.thread.set_killed_by_am(false);
            record.thread.reset_killed();
            record.set_removed(false);
            record.thread.debugging.store(false, Ordering::Relaxed);
            *record.error_state() = ProcessErrorStateSnapshot::default();
            record.window_process.set_crashing(false);
            record.window_process.set_not_responding(false);
            // attachApplicationLocked samples StorageManager under mProcLock after resetting
            // the ProcessRecord state and before generating its direct-boot provider list.
            // The saved value is intentionally not refreshed when the user later unlocks.
            let _process = self.inner.lru.process_lock.lock();
            #[cfg(target_os = "android")]
            let unlocked = match native_framework::native_storage_manager_client::is_user_key_unlocked(
                i32::try_from(record.spec.user_id).expect("Android user ID exceeds int"),
            ) {
                Ok(unlocked) => unlocked,
                Err(error) => return Err((AttachError::UserKeyState(error), death_links)),
            };
            #[cfg(not(target_os = "android"))]
            let unlocked = false;
            record.thread.set_unlocked_at_attach(unlocked);
            // OomAdjuster.setAttachingSchedGroupLSP initializes an attaching process to the
            // default group (or top-app when ATMS has already marked foreground activities).
            // D04 may promote it to TOP_APP before this boundary; DEFAULT is the D03-only case.
            record.process_state.update(|state| {
                if state.set_sched_group == SCHED_GROUP_BACKGROUND {
                    state.set_sched_group = SCHED_GROUP_DEFAULT;
                    state.current_scheduling_group = SCHED_GROUP_DEFAULT;
                }
            });
            // The process is not component-ready until bindApplication returns and the matching
            // finish phase runs. With the API-34 gate disabled BinderService invokes that phase
            // immediately; with it enabled the application main thread invokes it later.
            record.thread.pending_finish_attach.store(true, Ordering::Release);
            record.thread.retain_attaching_thread(application_thread.clone());
            record.thread.set_death_link(linked_death_recipient.take().map(|(recipient, callback)|
                Arc::new(ApplicationDeathLink { thread: application_thread.clone(), recipient, callback })));
            let result = ProcessAttachResult {
                process: record.snapshot(),
                replaced_process,
                replaced_attachment,
            };
            state.touch_lru_process(&key);
            Ok((result, death_links))
        })();
        let result = match result {
            Ok(result) => result,
            Err((error, death_links)) => {
                if let Some((recipient, callback)) = linked_death_recipient.take() {
                    ApplicationDeathLink {
                        thread: application_thread,
                        recipient,
                        callback,
                    }
                    .unlink();
                }
                for death_link in death_links {
                    death_link.unlink();
                }
                // A validation Throwable does not mean app==null. Preserve replaced-PID
                // cleanup above, then escape without the reject-attach removal/kill branch.
                if matches!(error, AttachError::UserKeyState(_) |
                    AttachError::ProcessStartValidation(_)) {
                    return Err(error);
                }
                return self.reject_attach(pid, uid, start_seq, true, error);
            }
        };
        let (attach, death_links) = result;
        for death_link in death_links {
            death_link.unlink();
        }
        Ok(attach)
    }

    /// Commits API-34's `ProcessRecord.makeActive` point after `bindApplication` returns.
    ///
    /// The caller retains the original AMS monitor through bind and this commit. Revalidate the
    /// complete process generation and retained Binder before publishing it to the same WPC;
    /// ATMS's independent global monitor does not serialize with the AMS attach interval.
    pub fn complete_bind_application(
        &self,
        pid: i32,
        uid: u32,
        start_seq: u64,
        application_thread: &SpIBinder,
    ) -> Result<ProcessSnapshot, AttachError> {
        let mut global = self.inner.state.lock();
        let Some(key) = global.processes.pids.key(&pid) else {
            return Err(AttachError::MissingProcess {
                pid,
                uid,
                start_seq,
            });
        };
        let record = global
            .processes
            .records
            .get_mut(&key)
            .expect("PID map references missing ProcessRecord");
        if record.spec.start_uid != uid || record.thread.start_seq() != start_seq {
            return Err(AttachError::MismatchedProcess {
                pid,
                expected_uid: record.spec.start_uid,
                actual_uid: uid,
                expected_start_seq: record.thread.start_seq(),
                actual_start_seq: start_seq,
            });
        }
        if record.attached
            || !record.thread.pending_finish_attach.load(Ordering::Acquire)
            || record.application_thread().as_ref() != Some(application_thread)
        {
            return Err(AttachError::InvalidFinishAttachState {
                pid,
                uid,
                start_seq,
                attached: record.attached,
                pending: record.thread.pending_finish_attach.load(Ordering::Acquire),
            });
        }
        let _process = self.inner.lru.process_lock.lock();
        if let Some(profiler) = self.app_profiler() {
            profiler.process_stats_active(&ProcessPssProfile(Arc::clone(&record.thread)),
                application_thread)
                .map_err(AttachError::ProcessStats)?;
        }
        // Original makeActive assigns the canonical mThread/mOnewayThread after
        // profile activation and before WPC.setThread, including failure prefixes.
        record.thread.set(Some(application_thread.clone()));
        // Original makeActive publishes WPC.mThread only after bindApplication and the
        // profile activation. An ATMS Home launch must not see the private attaching Binder.
        record.window_process.set_thread(Some(application_thread.clone()))
            .map_err(AttachError::WindowProcess)?;
        record.attached = true;
        let reference = Arc::clone(&record.thread);
        let process = record.snapshot();
        // AMS.attachApplicationLocked removes the same ProcessRecord after makeActive and the
        // bind-side LRU update, not when a PID first appears or a thread merely links to death.
        global.processes.persistent_starting_processes.retain(|candidate|
            !Arc::ptr_eq(candidate, &reference));
        Ok(process)
    }

    pub fn finish_attach_application(
        &self,
        pid: i32,
        uid: u32,
        start_seq: u64,
    ) -> Result<ProcessSnapshot, AttachError> {
        let hooks = self.inner.lifecycle_hooks();
        let mut global = self.inner.state.lock();
        let processes_ready = global.processes_ready;
        let state = &mut global.processes;
        let Some(key) = state.pids.key(&pid) else {
            drop(global);
            return self.reject_attach(
                pid,
                uid,
                start_seq,
                false,
                AttachError::MissingProcess {
                    pid,
                    uid,
                    start_seq,
                },
            );
        };
        let record = state
            .records
            .get_mut(&key)
            .expect("PID map references missing ProcessRecord");
        if record.spec.start_uid != uid || record.thread.start_seq() != start_seq {
            let error = AttachError::MismatchedProcess {
                pid,
                expected_uid: record.spec.start_uid,
                actual_uid: uid,
                expected_start_seq: record.thread.start_seq(),
                actual_start_seq: start_seq,
            };
            drop(global);
            return self.reject_attach(pid, uid, start_seq, false, error);
        }
        if !record.attached || record.application_thread().is_none() {
            let error = AttachError::InvalidFinishAttachState {
                pid,
                uid,
                start_seq,
                attached: record.attached,
                pending: record.thread.pending_finish_attach.load(Ordering::Acquire),
            };
            drop(global);
            return self.reject_attach(pid, uid, start_seq, false, error);
        }
        if !record.thread.pending_finish_attach.load(Ordering::Acquire) {
            return Err(AttachError::InvalidFinishAttachState {
                pid,
                uid,
                start_seq,
                attached: true,
                pending: false,
            });
        }
        record.thread.pending_finish_attach.store(false, Ordering::Release);
        let timeout_token = record.timeout_token;
        let process = record.snapshot();
        // Retain the actual original ProcessRecord/WPC pair before ATMS or any
        // component can synchronously remove its name/PID mapping. Component
        // attach receives this object, never a subsequent map lookup.
        let retained_record = ProcessServiceReference {
            record: ProcessRecordReportReference { record: Arc::clone(&record.thread) },
            window: Arc::clone(&record.window_process),
        };
        let normal_mode = processes_ready || process.persistent;
        let window_process = record.window_process.handle();
        // Retain the same owner monitor as the data guard while allowing each
        // synchronous owner callback to take short, reentrant data borrows.
        let _owner = self.inner.state.lock_owner();
        drop(global);
        if let Some(handler) = lock_unpoisoned(&self.inner.timeout_events).as_ref() {
            let _ = handler
                .handler()
                .remove_callbacks_and_messages(Some(timeout_token));
        }
        // API-34 finishAttachApplicationInner: the same ProcessRecord's WPC is passed to ATMS
        // first, only in normal mode, after pendingFinishAttach is cleared and before Services.
        // A returned bool is merely didSomething, never Activity idle or Home readiness.
        let mut did_something = false;
        if normal_mode {
            let internal = self.cached_activity_task_internal().ok_or_else(||
                AttachError::FinishAttachFailure(CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::NotConnected,
                        "ATMS LocalService absent at original finishAttachApplication point"))))?;
            match internal.attach_application(&window_process) {
                Ok(attached) => did_something = attached,
                Err(cause) => {
                    Self::log_caught_exception(&format!(
                        "Exception thrown launching activities in {} pid={}",
                        process.key.process_name, process.pid), cause)
                        .map_err(AttachError::FinishAttachFailure)?;
                    self.kill_and_note_process_died(process.pid, process.key.uid,
                        "error during init").map_err(AttachError::FinishAttachFailure)?;
                    return Ok(process);
                }
            }
        }
        if let Some(hooks) = hooks {
            match hooks.process_finished_attach(&self.inner.state, &process, &retained_record) {
                Ok(attached) => did_something |= attached,
                Err(cause) => {
                    Self::log_caught_exception(&format!(
                        "Exception thrown attaching components in {} pid={}",
                        process.key.process_name, process.pid), cause)
                        .map_err(AttachError::FinishAttachFailure)?;
                    self.kill_and_note_process_died(process.pid, process.key.uid,
                        "error during init").map_err(AttachError::FinishAttachFailure)?;
                    return Ok(process);
                }
            }
            hooks.process_finished_attach_post(did_something);
        }
        Ok(process)
    }

    pub fn note_process_died(&self, pid: i32)
        -> Result<Option<ProcessDeathResult>, CallbackFailure> {
        self.note_process_died_if_current(pid, None, false)
    }

    // PPR's launching-provider loop notes this exact app before its return value
    // reaches AMS.cleanUpApplicationRecordLocked. It is not a second appDied.
    pub(crate) fn note_provider_cleanup_process_died(&self, app: &ProcessServiceReference)
        -> Result<(), CallbackFailure> {
        self.inner.note_process_died_reference_locked(&app.record.record)
    }

    /// AMS.appDiedLocked after a dead-object failure from the captured app thread.
    /// A failed small Binder transaction need not deliver a later death callback;
    /// use the same canonical cleanup, but never act on a replacement generation.
    pub(crate) fn application_thread_call_died(
        &self,
        expected: &ProcessSnapshot,
    ) -> Result<Option<ProcessDeathResult>, CallbackFailure> {
        self.note_process_died_if_current(expected.pid, Some(expected), false)
    }

    fn note_process_died_if_current(
        &self,
        pid: i32,
        expected: Option<&ProcessSnapshot>,
        process_group_already_scheduled: bool,
    ) -> Result<Option<ProcessDeathResult>, CallbackFailure> {
        // AMS.appDiedLocked owns synchronized(this) across the generation check, memory-level
        // permission to lower, component cleanup and the subsequent OOM recomputation.
        let _owner = self.inner.state.lock_owner();
        let hooks = self.inner.lifecycle_hooks();
        let permissions = self
            .inner
            .permission_projection()
            .expect("live process lost its PID-permission projection");
        let (dead_record, window, dead_process, persistent_restart_required) = {
            let global = self.inner.state.lock();
            let Some(key) = global.processes.pids.key(&pid) else { return Ok(None); };
            let Some(current) = global.processes.records.get(&key) else { return Ok(None); };
            let dead_record = Arc::clone(&current.thread);
            let dead_process = current.snapshot();
            if let Some(expected) = expected {
                if key != expected.key
                    || dead_process.pid != expected.pid
                    || dead_process.start_seq != expected.start_seq
                    || dead_process.application_thread != expected.application_thread
                {
                    return Ok(None);
                }
            }
            (dead_record, Arc::clone(&current.window_process), dead_process,
                current.thread.is_persistent() && !current.spec.isolated)
        };
        // appDied's process-group request is before cleanUpApplicationRecord. No
        // AMS storage borrow crosses the real queue operation or WPC/stats calls.
        if !process_group_already_scheduled && !dead_record.is_killed() {
            let kernel = lock_unpoisoned(&self.inner.kernel).clone().ok_or_else(||
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                    "appDiedLocked process-group owner is not attached")))?;
            kernel.schedule_kill_process_group(dead_process.key.uid, dead_process.pid)?;
        }
        {
            let _process = dead_record.process_lock.lock();
            dead_record.killed.store(true, Ordering::Release);
        }
        let mut detached = self.inner.pids.removed_record_lease(pid, &dead_record);
        let result = ProcessDeathResult {
            record: ProcessServiceReference {
                record: ProcessRecordReportReference { record: Arc::clone(&dead_record) },
                window: Arc::clone(&window),
            },
            allow_lower_mem_level_update: dead_process.application_thread.as_ref()
                .map(|_| !dead_record.is_killed_by_am()),
            dead_process, persistent_restart_required,
        };
        let do_oom_adj = !result.record.has_active_instrumentation_for_oom();
        self.inner.execute_process_death_phase(hooks.as_ref(), &result, ProcessDeathPhase::BeforeCleanup)?;
        let provider_restart = {
            let _process = dead_record.process_lock.lock();
            #[cfg(target_os="android")]
            self.inner.clear_record_error_dialogs(&dead_record)?;
            {
                let mut global = self.inner.state.lock();
                let record = ProcessListInner::original_death_row(
                    &mut global.processes, &mut detached, &dead_record)?;
                record.error_state().crashing = false;
                record.error_state().not_responding = false;
            }
            window.set_crashing(false);
            window.set_not_responding(false);
            if let Some(profiler) = self.app_profiler() {
                profiler.process_stats_reset_packages(&ProcessPssProfile(Arc::clone(&dead_record)))?;
            }
            dead_record.reset_package_list();
            // This entry is not from Binder death: original cleanup only unlinks
            // an isolated app. A non-isolated recipient remains for its obituary.
            if dead_record.creation().isolated {
                if let Some(link) = dead_record.death_link() { link.unlink_original()?; }
                dead_record.set_death_link(None);
            }
            dead_record.make_inactive_window_process(&window, self.app_profiler().as_deref())?;
            self.inner.execute_process_death_phase(hooks.as_ref(), &result, ProcessDeathPhase::Receivers)?;
            let restart = self.inner.clean_up_process_providers(hooks.as_ref(), &result)?;
            self.inner.execute_process_death_phase(hooks.as_ref(), &result, ProcessDeathPhase::Optimizer)?;
            restart
        };
        detached.refresh();
        let (timeout_token, publication_registration) = {
            let mut global = self.inner.state.lock();
            let record = ProcessListInner::original_death_row(
                &mut global.processes, &mut detached, &dead_record)?;
            let timeout_token = record.timeout_token;
            record.attached = false;
            record.thread.pending_finish_attach.store(false, Ordering::Release);
            let publication_registration = record.providers.publication_registration.take();
            (timeout_token, publication_registration)
        };
        drop(publication_registration);
        if let Some(profiler) = self.app_profiler() {
            profiler.on_cleanup_application_record(&ProcessPssProfile(Arc::clone(&dead_record)));
        }
        self.inner.execute_process_death_phase(hooks.as_ref(), &result, ProcessDeathPhase::Broadcast)?;
        self.update_process_foreground_locked(&result.record, false, 0, false)?;
        self.inner.execute_process_death_phase(hooks.as_ref(), &result, ProcessDeathPhase::Services)?;
        self.inner.execute_process_death_phase(hooks.as_ref(), &result, ProcessDeathPhase::Backup)?;
        let restarted = self.inner.finish_service_death_cleanup(&result, timeout_token,
            permissions.as_ref(), provider_restart)?;
        if result.persistent_restart_required && !restarted {
            self.restart_persistent_and_record(&result.dead_process.key);
        }
        self.inner.finish_app_death_activities(&result, false)?;
        if do_oom_adj {
            self.inner.execute_process_death_phase(hooks.as_ref(), &result, ProcessDeathPhase::AfterCleanup)?;
        }
        Ok(Some(result))
    }

    /// API-34 attachApplicationLocked catch(Exception): retain the original Throwable's
    /// readout through Slog.wtf before resetting/killing the selected ProcessRecord. A Native
    /// opaque failure without a Throwable readout is not silently converted to message-only WTF.
    pub fn report_bind_initialization_failure(&self, pid: i32, uid: u32, start_seq: u64,
        application_thread: &SpIBinder, cause: CallbackFailure)
        -> Result<bool, CallbackFailure> {
        // attachApplicationLocked's try/catch remains inside synchronized(AMS). Its monitor
        // spans report, reset, unlink, kill and appDied; no replacement generation can enter
        // between the original catch and cleanup.
        let _owner = self.inner.state.lock_owner();
        let message = {
            let global = self.inner.state.lock();
            let record = global.processes.pids.key(&pid).and_then(|key|
                global.processes.records.get(&key)).filter(|record|
                    record.spec.start_uid == uid && record.thread.start_seq() == start_seq
                    && record.application_thread().as_ref() == Some(application_thread));
            match record {
                Some(record) => format!("Exception thrown during bind of ProcessRecord{{{:x} {}:{}/{}}}",
                    Arc::as_ptr(&record.thread) as usize, pid,
                    record.spec.key.process_name, record.spec.package_uid),
                None => format!("Exception thrown during bind of stale pid={pid} uid={uid} startSeq={start_seq}"),
            }
        };
        Self::log_caught_exception(&message, cause)?;
        self.cleanup_bind_initialization_failure(pid, uid, start_seq,
            application_thread)
    }

    fn log_caught_exception(message: &str, cause: CallbackFailure)
        -> Result<(), CallbackFailure> {
        let Some(original) = cause.uncaught() else { return Err(cause); };
        let readout = original.readout;
        // Java catch(Exception) does not catch Error/ThreadDeath. The original producer's
        // typed readout, never the text description, decides this branch.
        if readout.operations.java_error || readout.operations.thread_death
            || original.thread_death || readout.context.is_null()
            || readout.operations.print_stack.is_none()
            || (readout.operations.root_view.is_none()
                && readout.operations.leaf_view.is_none()) {
            unsafe { (original.error.destroy.expect("original Throwable lease release"))(
                original.error.payload) };
            return Err(cause);
        }
        let retained = native_throwable_print_abi::Cause {
            context: original.error.payload, release: original.error.destroy,
            describe: original.error.describe, print_stack: original.print_stack,
            readout: original.readout,
        };
        unsafe { native_framework::native_log_wtf::wtf_exception(native_framework::native_log_wtf::SYSTEM,
            "ActivityManager", message, retained) }
            .map_err(CallbackFailure::new)?;
        Ok(())
    }

    /// API-34 attachApplicationLocked catch(Exception) after bindApplication/makeActive.
    /// Reset the exact ProcessRecord package list, unlink its death recipient, kill only that
    /// pinned generation, then enter the canonical app-died cleanup. A death or PID replacement
    /// which won before this call must not redirect the kill to the replacement process.
    pub fn cleanup_bind_initialization_failure(&self, pid: i32, uid: u32,
        start_seq: u64, application_thread: &SpIBinder)
        -> Result<bool, CallbackFailure> {
        let _owner = self.inner.state.lock_owner();
        let (expected, cleanup, exit_info) = {
            let mut global = self.inner.state.lock();
            let Some(key) = global.processes.pids.key(&pid) else { return Ok(false); };
            let connection_group = global.services.oom_facts_for_process(&key,
                uptime_millis()).connection_group;
            let Some(record) = global.processes.records.get_mut(&key) else { return Ok(false); };
            if record.spec.start_uid != uid || record.thread.start_seq() != start_seq
                || record.application_thread().as_ref() != Some(application_thread) {
                return Ok(false);
            }
            if let Some(profiler) = self.app_profiler() {
                profiler.process_stats_reset_packages(&ProcessPssProfile(
                    Arc::clone(&record.thread)))?;
            }
            record.thread.reset_package_list();
            let exit_info = record.app_exit_info_kill("error during bind", connection_group);
            (record.snapshot(), record.take_application_attachment_cleanup(true), exit_info)
        };
        if let Some(cleanup) = cleanup { cleanup.unlink(); }
        self.inner.kill_and_record(pid, uid, start_seq, "error during bind", exit_info);
        Ok(self.note_process_died_if_current(pid, Some(&expected), true)?.is_some())
    }

    /// Kills a process whose application-thread bind failed, then performs normal death cleanup.
    pub fn kill_and_note_process_died(
        &self,
        pid: i32,
        uid: u32,
        reason: &str,
    ) -> Result<Option<ProcessDeathResult>, CallbackFailure> {
        let expected = {
            let global = self.inner.state.lock();
            global.processes.pids.key(&pid).and_then(|key| {
                global.processes.records.get(&key).and_then(|record| {
                    (key.uid == uid || record.spec.package_uid == uid).then(|| {
                        let connection_group = global
                            .services
                            .oom_facts_for_process(&record.spec.key, uptime_millis())
                            .connection_group;
                        (
                            record.snapshot(),
                            record.app_exit_info_kill(reason, connection_group),
                        )
                    })
                })
            })
        };
        if let Some((expected, app_exit_info)) = expected.as_ref() {
            self.inner.kill_and_record(
                expected.pid,
                expected.key.uid,
                expected.start_seq,
                reason,
                app_exit_info.clone(),
            );
        } else {
            self.inner
                .kill_untracked_process_only_and_record(pid, uid, reason);
        }
        match expected.as_ref() {
            Some((expected, _)) => self.note_process_died_if_current(pid, Some(expected), true),
            None => Ok(None),
        }
    }

    /// Implements the ProcessList portion of API-34 `killUidForPermissionChange`.
    ///
    /// Permission has already committed its grant state and cleared the inbound Binder identity
    /// before invoking this process-local capability. Live records take the normal app-death path
    /// so Service/Broadcast/OomAdjuster hooks observe one death and persistent processes restart
    /// only after cleanup. A start which has not produced a PID is removed by start sequence; its
    /// eventual child is rejected as stale, and a persistent record receives a fresh start.
    pub fn kill_uid_for_permission_change(
        &self,
        app_id: u32,
        user_id: i32,
        reason: &str,
    ) -> Result<usize, CallbackFailure> {
        if app_id >= PER_USER_RANGE {
            return Err(permission_change_kill_diagnostic(format!("invalid Android appId {app_id}")));
        }
        if user_id < USER_ALL {
            return Err(permission_change_kill_diagnostic(format!("invalid Android user ID {user_id}")));
        }
        let uid = if user_id == USER_ALL {
            None
        } else {
            let user_id =
                u32::try_from(user_id).map_err(|_| permission_change_kill_diagnostic(
                    format!("invalid Android user ID {user_id}")))?;
            Some(
                user_id
                    .checked_mul(PER_USER_RANGE)
                    .and_then(|base| base.checked_add(app_id))
                    .ok_or_else(|| {
                        permission_change_kill_diagnostic(format!(
                            "Android UID overflows for appId {app_id} user {user_id}"))
                    })?,
            )
        };
        let hooks = self.inner.lifecycle_hooks();
        let permissions = self
            .inner
            .permission_projection()
            .ok_or_else(|| permission_change_kill_diagnostic(
                "AMS PID-permission projection is not attached".to_owned()))?;
        let kernel = lock_unpoisoned(&self.inner.kernel).clone();
        let synchronous_kill = (FIRST_APPLICATION_APP_ID..=LAST_APPLICATION_APP_ID)
            .contains(&app_id)
            && kernel.is_some();
        // API-34 still selects every user for USER_ALL, but its single composed package UID is
        // negative and cannot name a real cgroup. Preserve synchronous process-group removal while
        // restricting Binder/cgroup freezing to one concrete Android UID.
        let freeze_uid = synchronous_kill.then_some(uid).flatten();
        let removals = {
            // API-34 holds the AMS/ProcessList locks across the bounded Binder-freeze ioctl and
            // removal. That prevents a process with the old permission/GID state from entering
            // between process selection and the parent UID-cgroup freeze.
            let mut global = self.inner.state.lock();
            let keys = global
                .processes
                .records
                .iter()
                .filter_map(|(key, record)| {
                    let record_uid = record.spec.key.uid;
                    let matches_uid = uid.map_or_else(
                        || record_uid % PER_USER_RANGE == app_id,
                        |uid| record_uid == uid,
                    );
                    (matches_uid
                        && (record.pid() > 0 || record.thread.pending_start())
                        && u32::try_from(record.pid()).ok() != Some(std::process::id()))
                    .then(|| key.clone())
                })
                .collect::<Vec<_>>();

            if let Some(uid) = freeze_uid {
                let kernel = kernel.as_ref().expect("freeze gate lost its kernel");
                for key in &keys {
                    let Some(record) = global.processes.records.get(key) else {
                        continue;
                    };
                    if record.pid() <= 0 || record.spec.key.uid != uid {
                        continue;
                    }
                    let mut retries = 0;
                    let status = loop {
                        let status = match kernel.freeze_binder(
                            record.pid(), true, BINDER_FREEZE_TIMEOUT_MILLIS) {
                            Ok(status) => status,
                            Err(failure) => {
                                self.log_freeze_runtime_failure(
                                    &format!("Unable to freeze binder for {}: ", record.pid()), failure)?;
                                break 0;
                            }
                        };
                        if status == -EAGAIN && retries < 1 {
                            retries += 1;
                            continue;
                        }
                        break status;
                    };
                    if status != 0 {
                        lock_unpoisoned(&self.inner.diagnostics).push(
                            ProcessDiagnostic::BinderFreezeFailed {
                                pid: record.pid(),
                                status,
                            },
                        );
                    }
                }
                if let Err(message) = kernel.freeze_uid_cgroup(uid, true) {
                    lock_unpoisoned(&self.inner.diagnostics).push(
                        ProcessDiagnostic::UidCgroupFreezeFailed {
                            uid,
                            freeze: true,
                            message: message.to_string(),
                        },
                    );
                }
            }

            let mut removals = Vec::with_capacity(keys.len());
            for key in keys {
                let Some(mut record) = global.processes.remove_record(&key) else {
                    continue;
                };
                global.processes.pending_starts.remove(&record.thread.start_seq());
                if record.pid() > 0 {
                    self.inner.try_unmap_pid(
                        &mut global.processes, record.pid(), permissions.as_ref())?;
                }
                let dead_process = record.snapshot();
                let connection_group = global
                    .services
                    .oom_facts_for_process(&record.spec.key, uptime_millis())
                    .connection_group;
                let app_exit_info = record.app_exit_info_kill(reason, connection_group);
                let persistent_restart_required = record.thread.is_persistent() && !record.spec.isolated;
                let timeout_token = record.timeout_token;
                record.set_pid(0);
                record.thread.set_start_seq(0);
                record.thread.set_pending_start(false);
                record.attached = false;
                record.thread.pending_finish_attach.store(false, Ordering::Release);
                let death_link = record.take_application_attachment_cleanup(true);
                record.thread.set(None);
                record.using_wrapper = false;
                record.thread.set_killed_by_am(false);
                record.set_removed(false);
                record.thread.debugging.store(false, Ordering::Relaxed);
                record.process_state = ProcessStateRecord::from_snapshot(&record.thread, ProcessStateSnapshot::default());
                *record.error_state() = ProcessErrorStateSnapshot::default();
                record.window_process.set_crashing(false);
                record.window_process.set_not_responding(false);
                let death_record = record.service_reference();
                if persistent_restart_required {
                    global.processes.records.insert(key, record);
                }
                let result = ProcessDeathResult {
                    record: death_record,
                    dead_process,
                    persistent_restart_required,
                    allow_lower_mem_level_update: None,
                };
                let post_action = hooks
                    .as_ref()
                    .and_then(|hooks| hooks.process_died_locked(&mut global, &result, true, ProcessDeathPhase::All));
                removals.push((
                    result,
                    timeout_token,
                    post_action,
                    death_link,
                    app_exit_info,
                ));
            }
            removals
        };

        let affected = removals.len();
        for (result, timeout_token, post_action, death_link, app_exit_info) in removals {
            if let Some(death_link) = death_link {
                death_link.unlink();
            }
            if let Some(handler) = lock_unpoisoned(&self.inner.timeout_events).as_ref() {
                let _ = handler
                    .handler()
                    .remove_callbacks_and_messages(Some(timeout_token));
            }
            let process = &result.dead_process;
            if process.pid > 0 {
                self.inner.note_other_kill(app_exit_info);
                self.inner.kill_process_generation_only_and_record(
                    process.pid,
                    process.key.uid,
                    process.start_seq,
                    reason,
                );
                self.inner.remove_from_lmkd_and_record(process.pid);
                if let Some(kernel) = kernel.as_ref() {
                    let group_result = if synchronous_kill {
                        kernel.kill_process_group_synchronously(process.key.uid, process.pid)
                    } else {
                        kernel.kill_process_group(process.key.uid, process.pid)
                    };
                    if let Err(message) = group_result {
                        lock_unpoisoned(&self.inner.diagnostics).push(
                            ProcessDiagnostic::KillProcessGroupFailed {
                                pid: process.pid,
                                uid: process.key.uid,
                                message,
                            },
                        );
                    }
                }
            }
            if let Some(post_action) = post_action {
                post_action()?;
            }
            if result.persistent_restart_required {
                self.restart_persistent_and_record(&process.key);
            }
        }

        if let Some(uid) = freeze_uid {
            let kernel = kernel.as_ref().expect("freeze gate lost its kernel");
            if let Err(message) = kernel.freeze_uid_cgroup(uid, false) {
                lock_unpoisoned(&self.inner.diagnostics).push(
                    ProcessDiagnostic::UidCgroupFreezeFailed {
                        uid,
                        freeze: false,
                        message: message.to_string(),
                    },
                );
            }
        }
        Ok(affected)
    }

    pub(crate) fn kill_marked_process(
        &self,
        expected: &ProcessSnapshot,
        reason: &str,
    ) -> Result<Option<ProcessDeathResult>, CallbackFailure> {
        let app_exit_info = {
            let global = self.inner.state.lock();
            global
                .processes
                .records
                .get(&expected.key)
                .filter(|record| {
                    record.thread.is_killed_by_am()
                        && record.pid() == expected.pid
                        && record.thread.start_seq() == expected.start_seq
                        && record.application_thread() == expected.application_thread
                })
                .and_then(|record| {
                    let connection_group = global
                        .services
                        .oom_facts_for_process(&record.spec.key, uptime_millis())
                        .connection_group;
                    record.app_exit_info_kill(reason, connection_group)
                })
        };
        if app_exit_info.is_none() { return Ok(None); }
        self.inner.kill_and_record(
            expected.pid,
            expected.key.uid,
            expected.start_seq,
            reason,
            app_exit_info,
        );
        self.note_process_died_if_current(expected.pid, Some(expected), true)
    }

    /// Restarts a retained persistent record after AMS component cleanup has completed.
    pub fn restart_persistent_process(
        &self,
        key: &ProcessKey,
    ) -> Result<Option<ProcessStartDisposition>, ProcessStartError> {
        let restart = {
            let mut global = self.inner.state.lock();
            let state = &mut global.processes;
            let restart = state.records.get(key).and_then(|record| {
                (record.thread.is_persistent()
                    && !record.spec.isolated
                    && record.pid() == 0
                    && !record.thread.pending_start())
                    .then(|| {
                        record.launch_spec.clone().map(|spec| (
                            Arc::clone(&record.thread), spec,
                            record.launch_package_generation,
                            HostingRecord::new(
                                HostingType::Restart,
                                Some(record.spec.key.process_name.clone()),
                            ),
                        ))
                    })
                    .flatten()
            });
            if let Some((reference, _, _, _)) = &restart {
                if !state.persistent_starting_processes.iter().any(|candidate|
                    Arc::ptr_eq(candidate, reference)) {
                    state.persistent_starting_processes.push(Arc::clone(reference));
                }
            }
            restart
        };
        restart
            .map(|(_, spec, launch_package_generation, hosting)| {
                self.request_start(spec, launch_package_generation, hosting)
            })
            .transpose()
    }

    fn restart_persistent_and_record(&self, key: &ProcessKey) {
        if let Err(error) = self.restart_persistent_process(key) {
            lock_unpoisoned(&self.inner.diagnostics).push(
                ProcessDiagnostic::PersistentRestartFailed {
                    key: key.clone(),
                    message: error.to_string(),
                },
            );
        }
    }

    /// Original AMS trimApplicationsLocked, under the same AMS monitor. The
    /// removed-list count is fixed, each reverse entry is read live, and original
    /// WPC/receiver/service predicates are evaluated in their original order.
    #[cfg(target_os = "android")]
    pub fn trim_applications(&self, force_full_oom_adj: bool, reason: i32,
        oom: &super::oom_adjuster::OomAdjusterAuthority) -> Result<(), CallbackFailure> {
        let _ams = self.inner.state.lock_owner();
        let mut did_something = false;
        let count = self.inner.state.lock().processes.removed_processes.len();
        for index in (0..count).rev() {
            // Java's local app retains the whole removed row even if a callback
            // mutates mRemovedProcesses. No storage borrow crosses that callback.
            let removed = self.inner.state.lock().processes.removed_processes.get(index)
                .cloned().ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            let (reference, window) = {
                let record = lock_unpoisoned(&removed);
                (ProcessRecordReportReference { record: Arc::clone(&record.thread) },
                    Arc::clone(&record.window_process))
            };
            if window.has_activities_or_recent_tasks() { continue; }
            if reference.number_of_cur_receivers() != 0 { continue; }
            if !lock_unpoisoned(&reference.record.services).running_services.is_empty() { continue; }
            let thread = reference.record.get();
            let pid = reference.record.pid();
            if pid != 0 || thread.is_some() || reference.record.pending_start() {
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "AMS selected running/pending mRemovedProcesses kill/scheduleExit tail is not paired")));
            }
            let short = {
                let record = lock_unpoisoned(&removed);
                process_short_name(&record.snapshot())
            };
            native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM,
                "ActivityManager", &format!("Exiting empty application process {short} (null)\n"));
            did_something = true;
            self.clean_up_removed_application(&removed)?;
            // ArrayList.remove(i) occurs only after cleanup returns normally.
            let retired = {
                let mut global = self.inner.state.lock();
                if index < global.processes.removed_processes.len() {
                    Some(global.processes.removed_processes.remove(index))
                } else { None }
            }.ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)?;
            drop(retired);
            if reference.record.is_persistent() {
                return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "AMS trimApplications addAppLocked persistent restart tail is not paired")));
            }
        }
        if did_something || force_full_oom_adj { oom.update_all_typed(reason) }
        else { oom.update_pending_targets_typed(reason) }
    }

    // Original cleanUpApplicationRecord(false,true,-1,false,false), currently
    // reached for a zero-PID, never-attached startup failure. Running/PID and
    // component-requested restart tails remain explicit, not simulated deaths.
    #[cfg(target_os = "android")]
    fn clean_up_removed_application(&self, removed: &Arc<Mutex<ProcessRecord>>)
        -> Result<(), CallbackFailure> {
        let (app, window, snapshot, removed_flag) = {
            let record = lock_unpoisoned(removed);
            (Arc::clone(&record.thread), Arc::clone(&record.window_process),
                record.snapshot(), record.is_removed())
        };
        let hooks = self.inner.lifecycle_hooks();
        let death = ProcessDeathResult {
            record: ProcessServiceReference {
                record: ProcessRecordReportReference { record: Arc::clone(&app) },
                window: Arc::clone(&window),
            },
            persistent_restart_required: app.is_persistent() && !app.creation().isolated,
            dead_process: snapshot, allow_lower_mem_level_update: None,
        };
        let restart = {
            let _process = app.process_lock.lock();
            #[cfg(target_os="android")]
            self.inner.clear_record_error_dialogs(&app)?;
            {
                let record = lock_unpoisoned(removed);
                record.error_state().crashing = false;
                record.error_state().not_responding = false;
            }
            window.set_crashing(false);
            window.set_not_responding(false);
            if let Some(profiler) = self.app_profiler() {
                profiler.process_stats_reset_packages(&ProcessPssProfile(Arc::clone(&app)))?;
            }
            app.reset_package_list();
            if app.creation().isolated {
                if let Some(link) = app.death_link() { link.unlink_original()?; }
                app.set_death_link(None);
            }
            app.make_inactive_window_process(&window, self.app_profiler().as_deref())?;
            self.inner.execute_process_death_phase(hooks.as_ref(), &death, ProcessDeathPhase::Receivers)?;
            let action = {
                let mut global = self.inner.state.lock();
                hooks.as_ref().and_then(|hooks|
                    hooks.process_provider_cleanup_locked(&mut global, &death, true))
            }.ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, "AMS original PPR cleanup owner is not attached")))?;
            let restart = action()?;
            self.inner.execute_process_death_phase(hooks.as_ref(), &death, ProcessDeathPhase::Optimizer)?;
            restart
        };
        let publication = {
            let mut record = lock_unpoisoned(removed);
            record.attached = false;
            record.thread.pending_finish_attach.store(false, Ordering::Release);
            record.providers.publication_registration.take()
        };
        drop(publication);
        if let Some(profiler) = self.app_profiler() {
            profiler.on_cleanup_application_record(&ProcessPssProfile(Arc::clone(&app)));
        }
        self.inner.execute_process_death_phase(hooks.as_ref(), &death, ProcessDeathPhase::Broadcast)?;
        self.update_process_foreground_locked(&death.record, false, 0, false)?;
        self.inner.execute_process_death_phase(hooks.as_ref(), &death, ProcessDeathPhase::Services)?;
        // PhantomProcessList's cgroup FD cache is populated only by real PID-map
        // entries. This never-started PID 0 has no entry to close in onAppDied(0).
        self.inner.execute_process_death_phase(hooks.as_ref(), &death, ProcessDeathPhase::Backup)?;
        self.inner.process_changes.schedule_died(&self.inner, death.dead_process.pid,
            app.application_uid as i32)?;
        let allow_restart = self.inner.handle_preceding_app_died(&death.record)?;
        self.inner.clear_waiting_predecessor(&death.record);
        let mut persistent_restart = restart;
        if !app.is_persistent() || app.creation().isolated {
            let _process = app.process_lock.lock();
            let old = {
                let mut global = self.inner.state.lock();
                if global.processes.records.get(&app.key)
                    .map_or(false, |record| Arc::ptr_eq(&record.thread, &app)) {
                    global.processes.records.remove(&app.key)
                } else { None }
            };
            if old.is_some() {
                self.inner.activity_task_internal().map_err(ProcessStartError::into_callback_failure)?
                    .on_process_removed(&app.key.process_name, app.key.uid as i32)?;
            }
            self.inner.remove_process_uid_reference(&app, app.key.uid as i32)
                .map_err(ProcessStartError::into_callback_failure)?;
            if app.creation().isolated {
                // removeProcessName frees the allocator slot. The separate
                // Package/Battery isolated mapping removal belongs to the
                // positive-PID removeProcess tail, not this PID-zero branch.
                self.inner.state.lock().processes.isolated_uids.free(app.key.uid);
            }
            if app.sdk_sandbox {
                let owner_uid = app.key.uid.wrapping_sub(10_000);
                let mut global = self.inner.state.lock();
                if let Some(sandboxes) = global.processes.sdk_sandboxes.get_mut(&owner_uid) {
                    sandboxes.retain(|candidate| !Arc::ptr_eq(&candidate.record.record, &app));
                    if sandboxes.is_empty() { global.processes.sdk_sandboxes.remove(&owner_uid); }
                }
            }
            drop(old);
            self.inner.activity_task_internal().map_err(ProcessStartError::into_callback_failure)?
                .clear_heavy_weight_process_if_equals(&window.handle())?;
        } else if !removed_flag {
            let mut global = self.inner.state.lock();
            if !global.processes.persistent_starting_processes.iter()
                .any(|candidate| Arc::ptr_eq(candidate, &app)) {
                global.processes.persistent_starting_processes.push(Arc::clone(&app));
                persistent_restart = true;
            }
        }
        self.inner.state.lock().processes.processes_on_hold.retain(|key| key != &app.key);
        self.inner.activity_task_internal().map_err(ProcessStartError::into_callback_failure)?
            .on_clean_up_application_record(&window.handle())?;
        self.inner.note_process_died_reference_locked(&app)?;
        if persistent_restart && allow_restart && !app.creation().isolated {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "AMS removed app component-requested cleanUp restart tail is not paired")));
        }
        Ok(())
    }

    // Original removeProcessLocked else branch. The actual running/pending-start
    // kill/AppDied/restart body remains unpaired; never use legacy remove_process
    // to pretend that branch populated mRemovedProcesses.
    fn remove_process_for_trim(&self, reference: &Arc<ProcessRecordReference>)
        -> Result<bool, ProcessStartError> {
        let _ams = self.inner.state.lock_owner();
        let _process = self.inner.lru.process_lock.lock();
        let key = &reference.key;
        let (window, pid, pending_start) = {
            let global = self.inner.state.lock();
            let record = global.processes.records.get(key)
                .filter(|record| Arc::ptr_eq(&record.thread, reference));
            let Some(record) = record else {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM,
                    "ActivityManager", &format!("Ignoring remove of inactive process: {}/{}",
                        key.process_name, key.uid));
                return Ok(false);
            };
            (Arc::clone(&record.window_process), record.pid(), record.thread.pending_start())
        };
        if (pid > 0 && pid != std::process::id() as i32) || (pid == 0 && pending_start) {
            return Err(ProcessStartError::InvalidProcessStart(
                "ProcessList.removeProcessLocked running/pending kill/AppDied/restart branch is unfinished".to_owned()));
        }
        // MyProcessMap.remove then original onProcessRemoved. No Rust shared-state
        // borrow remains across the synchronous ATMS or UID owner callbacks.
        let record = self.inner.state.lock().processes.records.remove(key)
            .expect("same AMS interval lost its selected ProcessRecord");
        let uid = i32::try_from(key.uid).map_err(|error|
            ProcessStartError::InvalidProcessStart(error.to_string()))?;
        self.inner.activity_task_internal()?.on_process_removed(&key.process_name, uid)
            .map_err(ProcessStartError::WindowProcess)?;
        self.inner.state.lock().processes.persistent_starting_processes.retain(|candidate|
            !Arc::ptr_eq(candidate, &record.thread));
        self.inner.remove_process_uid_record(&record, uid)?;
        if record.spec.isolated {
            // Original removeProcessNameLocked frees mGlobalIsolatedUids even
            // without a live PID; do not add the positive-PID PMI/Battery tail.
            self.inner.state.lock().processes.isolated_uids.free(record.spec.start_uid);
        }
        if record.spec.sdk_sandbox {
            let app_uid = key.uid.wrapping_sub(10_000);
            let mut global = self.inner.state.lock();
            if let Some(sandboxes) = global.processes.sdk_sandboxes.get_mut(&app_uid) {
                sandboxes.retain(|candidate| !Arc::ptr_eq(&candidate.record.record, &record.thread));
                if sandboxes.is_empty() { global.processes.sdk_sandboxes.remove(&app_uid); }
            }
        }
        self.inner.activity_task_internal()?.clear_heavy_weight_process_if_equals(&window.handle())
            .map_err(ProcessStartError::WindowProcess)?;
        self.inner.state.lock().processes.removed_processes.push(Arc::new(Mutex::new(record)));
        // This else branch does not set needRestart even for a persistent record.
        Ok(false)
    }

    /// ProcessList.killAllBackgroundProcessesExceptLSP uses the actual ProcessMap, not LRU
    /// or a synthesized startup process set. The selected-record removal branch is not yet
    /// equivalent to the original removeProcessLocked and must not use remove_process below.
    pub fn kill_all_background_processes_except(&self, min_target_sdk: i32,
        max_proc_state: i32) -> Result<(), String> {
        let _ams = self.inner.state.lock_owner();
        let _process = self.inner.lru.process_lock.lock();
        let selected: Vec<_> = {
            let global = self.inner.state.lock();
            global.processes.records.values().filter(|record| {
                record.is_removed() || ((min_target_sdk < 0
                    || record.spec.target_sdk_version < min_target_sdk)
                    && (max_proc_state < 0
                        || record.thread.set_proc_state.load(Ordering::Acquire) > max_proc_state))
            }).map(|record| Arc::clone(&record.thread)).collect()
        };
        for reference in selected { self.remove_process_for_trim(&reference).map_err(|error| error.to_string())?; }
        Ok(())
    }

    pub fn remove_process(&self, key: &ProcessKey, kill: bool) -> Option<ProcessSnapshot> {
        let hooks = self.inner.lifecycle_hooks();
        let permissions = self
            .inner
            .permission_projection()
            .expect("live process lost its PID-permission projection");
        let (mut record, post_action, app_exit_info) = {
            let mut global = self.inner.state.lock();
            let state = &mut global.processes;
            let record = self.inner.remove_process_name_locked(state, key)
                .unwrap_or_else(|error| panic!(
                    "ProcessList.removeProcessNameLocked during removeProcess: {error}"))?;
            state.remove_lru_process(key);
            state.processes_on_hold.retain(|candidate| candidate != key);
            if record.spec.isolated {
                state.release_isolated_uid(record.spec.start_uid);
            }
            {
                let process_lock = Arc::clone(&state.records.names.process_lock);
                let _process = process_lock.lock();
                record.make_inactive_window_process(self.app_profiler().as_deref())
                    .unwrap_or_else(|error| panic!(
                    "ProcessRecord.makeInactive during removeProcess: {error}"));
            }
            state.pending_starts.remove(&record.thread.start_seq());
            if record.pid() > 0 {
                self.inner.unmap_pid(state, record.pid(), permissions.as_ref());
            }
            let process = record.snapshot();
            let death = ProcessDeathResult {
                record: record.service_reference(),
                persistent_restart_required: process.persistent && !process.isolated,
                dead_process: process,
                allow_lower_mem_level_update: None,
            };
            let connection_group = global
                .services
                .oom_facts_for_process(&record.spec.key, uptime_millis())
                .connection_group;
            let app_exit_info = record.app_exit_info_kill("remove process", connection_group);
            let post_action = hooks
                .as_ref()
                .and_then(|hooks| hooks.process_died_locked(&mut global, &death, false, ProcessDeathPhase::All));
            (record, post_action, app_exit_info)
        };
        if let Some(death_link) = record.take_application_attachment_cleanup(true) {
            death_link.unlink();
        }
        if let Some(handler) = lock_unpoisoned(&self.inner.timeout_events).as_ref() {
            let _ = handler
                .handler()
                .remove_callbacks_and_messages(Some(record.timeout_token));
        }
        if kill && record.pid() > 0 {
            self.inner.kill_and_record(
                record.pid(),
                record.spec.start_uid,
                record.thread.start_seq(),
                "remove process",
                app_exit_info,
            );
        }
        if record.pid() > 0 {
            self.inner.remove_from_lmkd_and_record(record.pid());
        }
        self.inner.release_generation(&record.snapshot());
        if let Some(post_action) = post_action {
            if let Err(error) = post_action() {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "ActivityManager",
                    &format!("Process removal callback: {error}"));
            }
        }
        Some(record.snapshot())
    }

    /// API-34 `killPackageProcessesLSP(..., doit=false)` over the canonical mProcessNames.
    /// The caller holds AMS then mProcLock. In particular, a removed record is skipped, an
    /// isolated process compares its runtime UID, and package dependencies may match even when
    /// PackageManagerInternal returned the unknown appId (-1). No record is marked or killed.
    pub fn query_package_processes_for_force_stop(
        &self,
        package_name: Option<&str>,
        app_id: i32,
        user_id: i32,
        even_persistent: bool,
    ) -> bool {
        let global = self.inner.state.lock();
        let found = global.processes.records.values().any(|record| {
            if (record.thread.is_persistent() && !even_persistent)
                || record.is_removed()
                || record.process_state.values(|state| state.set_adj) < -10_000 // ProcessList.INVALID_ADJ
            {
                return false;
            }
            if user_id != -1 && record.spec.user_id != user_id as u32 {
                return false;
            }
            let process_app_id = (record.spec.key.uid % PER_USER_RANGE) as i32;
            match package_name {
                None => app_id < 0 || process_app_id == app_id,
                Some(package_name) => {
                    let depends = lock_unpoisoned(&record.thread.package_dependencies).contains(package_name);
                    if !depends && process_app_id != app_id {
                        return false;
                    }
                    record.package_names().iter().any(|name| name == package_name) || depends
                }
            }
        });
        found
    }

    /// Removes the ProcessList portion of API-34 `killPackageProcessesLSP` under one AMS lock.
    /// `package_name == None` selects a user stop; `user_id == -1` selects every user.
    /// Original appId matching uses each live record's runtime UID, including isolated
    /// and SDK-sandbox records; package ownership/dependency tests remain distinct.
    #[allow(clippy::too_many_arguments)]
    pub fn remove_package_processes(
        &self,
        package_name: Option<&str>,
        app_id: Option<u32>,
        user_id: i32,
        do_it: bool,
        even_persistent: bool,
        uninstalling: bool,
        kill: bool,
        reason: &str,
        oom: &super::oom_adjuster::OomAdjusterAuthority,
    ) -> Result<Vec<ProcessSnapshot>, CallbackFailure> {
        let _ams = self.inner.state.lock_owner();
        let _process = self.inner.lru.process_lock.lock();
        if do_it && !kill {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "killPackageProcessesLSP has no non-killing removal branch")));
        }
        let package_source = lock_unpoisoned(&self.inner.package).clone();
        let mut selected = Vec::new();
        let groups = self.inner.process_names.group_count();
        for group_index in 0..groups {
            let group = self.inner.process_names.group_at(group_index).ok_or_else(||
                native_throwable_sdk::array_index_out_of_bounds_message(Some(
                    &format!("index={group_index}").to_utf16_vec())))?;
            let count = group.size();
            for index in 0..count {
                let reference = group.record_at(index).ok_or_else(||
                    native_throwable_sdk::array_index_out_of_bounds_message(Some(
                        &format!("index={index}").to_utf16_vec())))?;
                let (removed, info, package_names, snapshot) = {
                    let global = self.inner.state.lock();
                    let row = global.processes.records.get(&reference.key)
                        .filter(|row| Arc::ptr_eq(&row.thread, &reference))
                        .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                            std::io::ErrorKind::Other,
                            "ProcessMap group lost its same private ProcessRecord")))?;
                    (row.is_removed(), row.creation_info(), row.package_names(), row.snapshot())
                };
                if reference.is_persistent() && !even_persistent { continue; }
                let mut dependency_restart = false;
                if removed {
                    if !do_it { continue; }
                    if !uninstalling {
                        if let Some(package) = package_name {
                            if !package_names.iter().any(|name| name == package)
                                && lock_unpoisoned(&reference.package_dependencies).contains(package) {
                                let source = package_source.as_ref().ok_or_else(|| CallbackFailure::new(
                                    std::io::Error::new(std::io::ErrorKind::Other,
                                        "ProcessList Package source is not attached")))?;
                                dependency_restart = !source.is_package_frozen(
                                    &info.package_name, reference.key.uid, info.user_id);
                            }
                        }
                    }
                } else {
                    if lock_unpoisoned(&reference.process_state).set_adj < -10_000 { continue; }
                    match package_name {
                        None => {
                            if user_id != USER_ALL && info.user_id as i32 != user_id { continue; }
                            if app_id.map_or(false, |id| reference.key.uid % PER_USER_RANGE != id) {
                                continue;
                            }
                        }
                        Some(package) => {
                            let depends = lock_unpoisoned(&reference.package_dependencies).contains(package);
                            if !depends && app_id.map_or(true, |id|
                                reference.key.uid % PER_USER_RANGE != id) { continue; }
                            if user_id != USER_ALL && info.user_id as i32 != user_id { continue; }
                            let owns = package_names.iter().any(|name| name == package);
                            if !owns && !depends { continue; }
                            if !owns && depends && !uninstalling {
                                let source = package_source.as_ref().ok_or_else(|| CallbackFailure::new(
                                    std::io::Error::new(std::io::ErrorKind::Other,
                                        "ProcessList Package source is not attached")))?;
                                dependency_restart = !source.is_package_frozen(
                                    &info.package_name, reference.key.uid, info.user_id);
                            }
                        }
                    }
                    if !do_it { return Ok(vec![snapshot]); }
                    let mut global = self.inner.state.lock();
                    let row = global.processes.records.get_mut(&reference.key)
                        .filter(|row| Arc::ptr_eq(&row.thread, &reference))
                        .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                            std::io::ErrorKind::Other,
                            "killPackage selection lost its same ProcessRecord")))?;
                    row.set_removed(true);
                }
                selected.push((reference, dependency_restart, snapshot));
            }
        }
        let id = app_id.map_or(-1, |id| id as i32);
        // UserHandle.getUid uses primitive int arithmetic, including USER_ALL.
        let package_uid = user_id.wrapping_mul(PER_USER_RANGE as i32)
            .wrapping_add(id.wrapping_rem(PER_USER_RANGE as i32)) as u32;
        let do_freeze = app_id.map_or(false, |id|
            (FIRST_APPLICATION_APP_ID..=LAST_APPLICATION_APP_ID).contains(&id));
        let kernel = if do_freeze {
            Some(lock_unpoisoned(&self.inner.kernel).clone().ok_or_else(||
                CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                    "killPackageProcessesLSP kernel owner is not attached")))?)
        } else { None };
        if let Some(kernel) = &kernel {
            for (record, _, _) in &selected {
                let pid = record.pid();
                if pid > 0 && record.key.uid == package_uid {
                    let mut retries = 0;
                    loop {
                        match kernel.freeze_binder(pid, true, BINDER_FREEZE_TIMEOUT_MILLIS) {
                            Ok(status) if status == -EAGAIN && retries < 1 => { retries += 1; }
                            Ok(status) => {
                                if status != 0 {
                                    native_framework::native_log_output::error(
                                        native_framework::native_log_output::SYSTEM, "ActivityManager",
                                        &format!("Unable to freeze binder for {pid}: {status}"));
                                }
                                break;
                            }
                            Err(failure) => {
                                self.log_freeze_runtime_failure(
                                    &format!("Unable to freeze binder for {pid}: "), failure)?;
                                break;
                            }
                        }
                    }
                }
            }
            self.freeze_package_cgroup(kernel.as_ref(), package_uid, true)?;
        }
        for (reference, allow_restart, _) in &selected {
            self.remove_process_for_force_stop(reference, *allow_restart, !do_freeze, reason)?;
        }
        // This actual regular-Zygote Home cohort has no AppZygote allocation
        // producer. An AppZygote hosting branch remains unpaired at process start.
        oom.update_all_typed(12)?; // OOM_ADJ_REASON_PROCESS_END
        if let Some(kernel) = &kernel {
            self.freeze_package_cgroup(kernel.as_ref(), package_uid, false)?;
        }
        Ok(selected.into_iter().map(|(_, _, snapshot)| snapshot).collect())
    }

    fn log_freeze_runtime_failure(&self, prefix: &str, failure: CallbackFailure)
        -> Result<(), CallbackFailure> {
        let caught = native_throwable_sdk::borrowed_readout(&failure)
            .map_or(false, |readout| !readout.context.is_null()
                && readout.operations.runtime_exception);
        if !caught { return Err(failure); }
        let mut text: Vec<u16> = prefix.to_utf16_vec();
        text.extend(native_throwable_sdk::callback_failure_to_string(&failure)?);
        native_framework::native_log_println::println_buffer(
            native_framework::native_log_output::SYSTEM, 6,
            &"ActivityManager".to_utf16_vec(), &text);
        Ok(())
    }

    fn freeze_package_cgroup(&self, kernel: &dyn ProcessKernelSource, uid: u32, freeze: bool)
        -> Result<(), CallbackFailure> {
        if let Err(failure) = kernel.freeze_uid_cgroup(uid, freeze) {
            let operation = if freeze { "freeze" } else { "unfreeze" };
            self.log_freeze_runtime_failure(
                &format!("Unable to {operation} cgroup uid: {}: ", uid as i32), failure)?;
        }
        Ok(())
    }

    fn remove_process_for_force_stop(&self, reference: &Arc<ProcessRecordReference>,
        _allow_restart: bool, _async: bool, _reason: &str) -> Result<(), CallbackFailure> {
        self.remove_process_for_trim(reference)
            .map(|_| ()).map_err(ProcessStartError::into_callback_failure)
    }

    pub fn snapshot(&self, key: &ProcessKey) -> Option<ProcessSnapshot> {
        self.inner.state.lock().processes.snapshot(key)
    }

    /// ProcessList.updateApplicationInfoLOSP delivers the fresh Package asset paths in LRU order.
    #[cfg(target_os = "android")]
    pub fn schedule_application_resources_changed(&self, package: &native_framework::native_package_client::NativePackageClient,
        names: &BTreeSet<String>, user_id: u32) -> Result<(), CallbackFailure> {
        use native_application_thread_aidl::aidl::android::app::nativeactivitythread::INativeApplicationThread::INativeApplicationThread;
        let update_framework = names.contains("android");
        let mut processes = self.inner.state.lock().processes.lru_snapshots();
        // As in the API-34 traversal, bind to the captured thread rather than looking it up by PID.
        for process in processes.drain(..).rev().filter(|process| process.user_id == user_id) {
            let Some(thread) = process.application_thread.as_ref() else { continue; };
            let thread = match thread.clone().into_interface::<dyn INativeApplicationThread>() {
                Ok(thread) => thread,
                Err(binder::StatusCode::DEAD_OBJECT) => continue,
                Err(error) => return Err(native_framework::native_binder_death::failure::status_to_callback_failure(error.into())),
            };
            for name in process.package_names.iter().filter(|name| update_framework || names.contains(*name)) {
                let updated = (|| -> binder::Result<()> {
                    // STOCK_PM_FLAGS is GET_SHARED_LIBRARY_FILES. The uncached original Package
                    // call sees the paths just committed by OverlayManager.
                    let info = package.application_info_original(name, 0x0000_0400, user_id as i32)?;
                    if let Some(resources) = info.and_then(|info| info.resources) {
                        thread.scheduleApplicationInfoChanged(&resources)?;
                    }
                    Ok(())
                })();
                if let Err(error) = updated {
                    if !native_framework::native_binder_death::is_remote_aidl_exception_status(&error) {
                        return Err(native_framework::native_binder_death::failure::status_to_callback_failure(error));
                    }
                    native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM,
                        "ActivityManager", &format!("Failed to update {name} ApplicationInfo for {}: {error}", process.pid));
                }
            }
        }
        Ok(())
    }

    /// Original ProcessList.getProcessRecordLocked. The caller keeps the AMS
    /// monitor through its subsequent AnrHelper call, without a field loan.
    pub fn get_process_record_locked(&self, process_name: &str, uid: i32)
        -> Option<ProcessAnrReference> {
        let global = self.inner.state.lock();
        if uid == SYSTEM_PROCESS_UID as i32 {
            // ProcessMap already preserves SparseArray's signed UID ordering.
            let record = global.processes.records.iter().find(|(key, _)|
                key.process_name == process_name
                    && native_framework::native_user_handle::is_core(key.uid as i32)
                    && native_framework::native_user_handle::get_user_id(key.uid as i32)
                        == native_framework::native_user_handle::get_user_id(uid));
            if let Some((_, record)) = record { return Some(ProcessAnrReference::from_service(&record.service_reference())); }
        }
        global.processes.records.get(&ProcessKey::new(process_name, uid as u32))
            .map(|record| ProcessAnrReference::from_service(&record.service_reference()))
    }

    /// Original ProcessRecord.setCompat with the generated ApplicationInfo and same ATMS.
    /// AMS's monitor remains held while the original global-lock compatibility call executes.
    pub fn prepare_bind_application_compatibility(&self, expected: &ProcessSnapshot,
        thread: &SpIBinder,
        info: native_framework::native_default_compatibility_info_client::ApplicationScreenInfo,
    ) -> Option<Result<native_framework::native_default_compatibility_info_client::CompatibilityInfo,
        CallbackFailure>> {
        let _owner = self.inner.state.lock_owner();
        let global = self.inner.state.lock();
        let record = global.processes.records.get(&expected.key)?;
        if record.pid() != expected.pid || record.thread.start_seq() != expected.start_seq
            || record.application_thread().as_ref() != Some(thread) {
            return None;
        }
        // Clone the same controller to end the RefCell data borrow before synchronous
        // ATMS/Package calls; this is not a replacement controller or config snapshot.
        let controller = record.window_process.clone();
        let reference = record.thread.clone();
        drop(global);
        Some(controller.compatibility_info(&expected.package_name, expected.package_uid as i32, info)
            .map(|compatibility| {
                lock_unpoisoned(&reference.fields).compatibility = Some(compatibility);
                compatibility
            }))
    }

    /// Original final bindApplication arguments: new Configuration(same WPC), app.getCompat().
    /// No mutable state borrow survives the WPC call; the original AMS monitor does.
    pub fn bind_application_configuration(&self, expected: &ProcessSnapshot, thread: &SpIBinder)
        -> Option<native_framework::native_activity_thread_runtime::configuration_transport::BindConfiguration> {
        let _owner = self.inner.state.lock_owner();
        let global = self.inner.state.lock();
        let record = global.processes.records.get(&expected.key)?;
        if record.pid() != expected.pid || record.thread.start_seq() != expected.start_seq
            || record.application_thread().as_ref() != Some(thread) { return None; }
        let controller = record.window_process.clone();
        let compatibility = lock_unpoisoned(&record.thread.fields).compatibility?;
        drop(global);
        Some(native_framework::native_activity_thread_runtime::configuration_transport::BindConfiguration {
            configuration: controller.configuration(), compatibility,
        })
    }

    /// Iterates the original mProcessNames order while retaining mProcLock across each
    /// synchronous Package query and ApplicationThread scheduleInstallProvider call. The
    /// saved `mUnlocked` value is the one sampled at this ProcessRecord's attach boundary.
    pub fn for_each_encryption_unaware_provider_process(
        &self,
        user_id: i32,
        mut visit: impl FnMut(&ProcessSnapshot) -> Result<(), CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        // AMS then mProcLock is the only acquisition order used by ProcessList. Release AMS
        // before callbacks, just as ContentProviderHelper's original traversal does.
        let global = self.inner.state.lock();
        let _process = self.inner.lru.process_lock.lock();
        let candidates: Vec<_> = global.processes.records.values()
            .filter(|record| {
                i32::try_from(record.spec.user_id).ok() == Some(user_id)
                    && record.application_thread().is_some()
                    && !record.thread.unlocked_at_attach()
            })
            .map(ProcessRecord::snapshot)
            .collect();
        drop(global);
        for process in &candidates {
            visit(process)?;
        }
        Ok(())
    }

    pub fn snapshot_for_pid(&self, pid: i32) -> Option<ProcessSnapshot> {
        self.inner.state.lock().processes.snapshot_for_pid(pid)
    }

    /// AMS.getRecordForAppLOSP: original thread Binder, reverse LRU then reverse name map.
    /// The returned root retains the selected record while registration consults Package/User;
    /// this lookup adds no IPC-UID, PID-map or attachment/readiness substitution.
    pub fn receiver_registration_process(&self, application_thread: Option<&SpIBinder>)
        -> Result<Option<ProcessRecordReportReference>, CallbackFailure> {
        let Some(application_thread) = application_thread else { return Ok(None); };
        let _owner = self.inner.state.lock_owner();
        let global = self.inner.state.lock();
        let state = &global.processes;
        let in_lru = lock_unpoisoned(&state.lru.entries).iter().rev()
            .find(|entry| entry.get().as_ref() == Some(application_thread))
            .cloned();
        if let Some(record) = in_lru {
            return Ok(Some(ProcessRecordReportReference { record }));
        }
        let selected = state.records.values().rev()
            .find(|record| record.thread.get().as_ref() == Some(application_thread))
            .map(|record| ProcessRecordReportReference {
                record: Arc::clone(&record.thread) });
        drop(global);
        if let Some(root) = &selected {
            if !root.record.pending_finish_attach.load(Ordering::Acquire) {
                let message = format!("getRecordForApp: exists in name list but not in LRU list: {}",
                    process_record_description(&root.record));
                native_framework::native_log_wtf::wtf_message(
                    native_framework::native_log_wtf::SYSTEM, "ActivityManager", &message)
                    .map_err(native_framework::native_log_wtf::LogPrintFailure::into_callback_failure)?;
            }
        }
        Ok(selected)
    }

    /// ContentProviderHelper reads r.toString() inside mPidsSelfLocked, then releases
    /// that monitor before UserController/permission/UGM calls. Use the PID map's actual
    /// retained record even if mProcessNames no longer contains it; add no AMS/readiness gate.
    pub(crate) fn content_provider_process_description(&self, pid: i32) -> Option<String> {
        self.inner.pids.with_locked_record(pid, |record|
            record.map(|record| process_record_description(&record)))
    }

    /// Samples API-34 `ProcessRecord.getCpuDelayTime()` for one exact attached ProcessRecord.
    ///
    /// The kernel read runs without AMS's shared lock, just as `ProcessCpuTracker`'s direct
    /// per-PID method does. ProcessList therefore validates the PID mapping, start sequence and
    /// application-thread Binder before the read and again afterward. A missing, malformed, or
    /// stale observation is an error rather than Android's historical zero fallback: callers
    /// that need the soft-to-hard broadcast timeout calculation must fail closed instead of
    /// manufacturing an ANR timing fact.
    pub fn sample_cpu_delay_time(
        &self,
        expected: &ProcessSnapshot,
    ) -> Result<ProcessCpuDelayTime, ProcessCpuDelayTimeError> {
        if expected.pid <= 0 {
            return Err(ProcessCpuDelayTimeError::InvalidPid(expected.pid));
        }
        let before = self
            .inner
            .state
            .lock()
            .processes
            .cpu_delay_snapshot_if_current(expected)
            .ok_or(ProcessCpuDelayTimeError::StaleProcessGeneration {
                pid: expected.pid,
                start_seq: expected.start_seq,
            })?;
        let milliseconds = read_cpu_delay_time_millis(before.pid)?;
        let process = self
            .inner
            .state
            .lock()
            .processes
            .cpu_delay_snapshot_if_current(&before)
            .ok_or(ProcessCpuDelayTimeError::StaleProcessGeneration {
                pid: before.pid,
                start_seq: before.start_seq,
            })?;
        Ok(ProcessCpuDelayTime {
            process,
            milliseconds,
        })
    }

    /// Performs NativeCrashListener's API-34 `mPidsSelfLocked.get(pid)` lookup without exposing
    /// the generic PID map or a ProcessSnapshot.
    ///
    /// Persistent processes are deliberately returned so the listener can apply its source-level
    /// pre-dump rejection and diagnostic. PID reuse cannot transfer this capability because every
    /// later operation also checks the ProcessRecord key and monotonic start sequence.
    pub fn find_native_crash_process(&self, pid: i32) -> Option<ProcessListNativeCrashReceipt> {
        if pid <= 0 {
            return None;
        }
        let global = self.inner.state.lock();
        let key = global.processes.pids.key(&pid)?;
        let record = global.processes.records.get(&key)?;
        if record.pid() != pid {
            return None;
        }
        native_crash_receipt(record)
    }

    /// Revalidates the NativeCrashListener ProcessRecord after the complete debuggerd dump read.
    ///
    /// This is the recoverable-crash path and performs no error-state or AppExitInfo mutation.
    pub fn revalidate_native_crash_process(
        &self,
        receipt: &ProcessListNativeCrashReceipt,
    ) -> Option<ProcessListNativeCrashReceipt> {
        let global = self.inner.state.lock();
        if global.processes.pids.key(&receipt.pid).as_ref() != Some(&receipt.key) {
            return None;
        }
        let record = global.processes.records.get(&receipt.key)?;
        if !native_crash_receipt_matches_current_record(record, receipt) {
            return None;
        }
        native_crash_receipt(record)
    }

    /// Revalidates and prepares one non-recoverable NativeCrashListener report under the shared
    /// AMS state lock.
    ///
    /// This is the exact owner-local portion of the API-34 `mService`/`mProcLock` transition after
    /// the full tombstone is read: persistent/stale generations are rejected, then `crashing` and
    /// `forceCrashReport` become true together. Initial `REASON_CRASH_NATIVE` AppExitInfo remains
    /// at the later AppErrors `noteAppKill` point; this method never creates an early duplicate.
    pub fn prepare_nonrecoverable_native_crash_report(
        &self,
        receipt: &ProcessListNativeCrashReceipt,
    ) -> Option<ProcessListNativeCrashReceipt> {
        let mut global = self.inner.state.lock();
        if global.processes.pids.key(&receipt.pid).as_ref() != Some(&receipt.key) {
            return None;
        }
        let record = global.processes.records.get_mut(&receipt.key)?;
        if record.thread.is_persistent() || !native_crash_receipt_matches_current_record(record, receipt) {
            return None;
        }
        record.error_state().crashing = true;
        record.window_process.set_crashing(true);
        record.error_state().force_crash_report = true;
        native_crash_receipt(record)
    }

    /// Captures the current ProcessRecord facts AppErrors consumes for one prepared,
    /// non-recoverable NativeCrashListener report.
    ///
    /// This is deliberately a direct ProcessList operation rather than an injectable
    /// ProcessRecord-effect source. The opaque receipt is revalidated under the shared AMS
    /// process lock, and the returned AppErrors carrier embeds a fresh receipt for every later
    /// ProcessList mutation. It does not disclose a ProcessSnapshot, look up a PID again, or
    /// copy Package state outside the current ProcessRecord generation.
    ///
    /// API-34 checks `ProcessRecord.mInstr`, starts the application-problem route, and posts an
    /// optional ProcessErrorStateRecord crash handler at separate original-owner boundaries.
    /// Those state/effects are intentionally not inferred from these facts.
    pub(crate) fn capture_nonrecoverable_native_crash_process(
        &self,
        receipt: &ProcessListNativeCrashReceipt,
    ) -> Result<AppErrorsNativeCrashProcessFacts, String> {
        let global = self.inner.state.lock();
        if global.processes.pids.key(&receipt.pid).as_ref() != Some(&receipt.key) {
            return Err("native-crash ProcessList PID generation is stale".to_owned());
        }
        let record = global
            .processes
            .records
            .get(&receipt.key)
            .ok_or_else(|| "native-crash ProcessRecord is absent".to_owned())?;
        if record.thread.is_persistent()
            || !native_crash_receipt_matches_current_record(record, receipt)
            || !record.is_crashing()
            || !record.force_crash_report()
        {
            return Err(
                "native-crash receipt is stale or lacks non-recoverable preparation".to_owned(),
            );
        }
        let fresh_receipt = native_crash_receipt(record)
            .ok_or_else(|| "native-crash ProcessRecord generation is invalid".to_owned())?;
        Ok(AppErrorsNativeCrashProcessFacts::from_process_list(
            fresh_receipt,
            record.spec.key.process_name.clone(),
            record.pid(),
            record.spec.start_uid,
            record.spec.package_uid,
            record.spec.user_id,
            record.spec.package_name.clone(),
            record.package_names(),
            record.spec.isolated,
            record.thread.is_persistent(),
        ))
    }

    /// Performs ProcessList's API-34 `noteAppKill(..., REASON_CRASH_NATIVE, "crash")` at the
    /// AppErrors boundary for one non-recoverable NativeCrashListener report.
    ///
    /// This is intentionally later than NativeCrashListener's dump/read preparation. The method
    /// revalidates the same opaque native receipt under the shared process lock, requires the
    /// non-recoverable `crashing`/`forceCrashReport` preparation, captures the current AppExitInfo
    /// facts, then queues exactly one typed native-crash note outside that lock. Tracker failure
    /// remains diagnostic-only, matching ProcessList's asynchronous noteAppKill behavior.
    pub fn note_nonrecoverable_native_crash_exit_info_from_receipt(
        &self,
        receipt: &ProcessListNativeCrashReceipt,
    ) -> Result<ProcessListNativeCrashReceipt, String> {
        let (fresh_receipt, kill) = {
            let global = self.inner.state.lock();
            if global.processes.pids.key(&receipt.pid).as_ref() != Some(&receipt.key) {
                return Err("native-crash ProcessList PID generation is stale".to_owned());
            }
            let record = global
                .processes
                .records
                .get(&receipt.key)
                .ok_or_else(|| "native-crash ProcessRecord is absent".to_owned())?;
            if record.thread.is_persistent()
                || !native_crash_receipt_matches_current_record(record, receipt)
                || !record.is_crashing()
                || !record.force_crash_report()
            {
                return Err(
                    "native-crash receipt is stale or lacks non-recoverable preparation".to_owned(),
                );
            }
            let connection_group = global
                .services
                .oom_facts_for_process(&record.spec.key, uptime_millis())
                .connection_group;
            let kill = record
                .app_exit_info_kill("crash", connection_group)
                .ok_or_else(|| {
                    "native-crash ProcessRecord cannot produce noteAppKill".to_owned()
                })?;
            let fresh_receipt = native_crash_receipt(record)
                .ok_or_else(|| "native-crash ProcessRecord generation is invalid".to_owned())?;
            (fresh_receipt, kill)
        };
        self.inner
            .note_managed_crash_kill(ProcessListManagedCrashExitClassification::Native, kill);
        Ok(fresh_receipt)
    }

    /// Applies ProcessRecord/ProcessErrorStateRecord's owner-local part of
    /// `AppErrors.makeAppCrashingLocked` without exposing a ProcessSnapshot.
    ///
    /// AppErrors supplies only its composed error report. WPC, BroadcastQueue application-
    /// problem callbacks, D04 stop-freezing and ActiveServices policy remain at their original
    /// boundaries and are not executed or inferred here.
    pub fn mark_nonrecoverable_native_crash_from_receipt(
        &self,
        receipt: &ProcessListNativeCrashReceipt,
        report: ProcessCrashReport,
    ) -> Result<ProcessListNativeCrashReceipt, String> {
        let mut global = self.inner.state.lock();
        if global.processes.pids.key(&receipt.pid).as_ref() != Some(&receipt.key) {
            return Err("native-crash ProcessList PID generation is stale".to_owned());
        }
        let record = global
            .processes
            .records
            .get_mut(&receipt.key)
            .ok_or_else(|| "native-crash ProcessRecord is absent".to_owned())?;
        if record.thread.is_persistent()
            || !native_crash_receipt_matches_current_record(record, receipt)
            || !record.is_crashing()
            || !record.force_crash_report()
        {
            return Err(
                "native-crash receipt is stale or lacks non-recoverable preparation".to_owned(),
            );
        }
        record.error_state().short_message = report.short_message.clone();
        record.error_state().long_message = report.long_message.clone();
        record.error_state().crashing_report = Some(report);
        native_crash_receipt(record)
            .ok_or_else(|| "native-crash ProcessRecord generation is invalid".to_owned())
    }

    /// Applies ProcessRecord's exact owner-local bad/removed transition after AppErrors has made
    /// its quick-crash/over-limit decision. AppErrors retains the bad-process maps and timing;
    /// AppStandby and D04 effects remain external and must complete before final removal.
    pub fn mark_nonrecoverable_native_crash_bad_and_removed_from_receipt(
        &self,
        receipt: &ProcessListNativeCrashReceipt,
    ) -> Result<ProcessListNativeCrashReceipt, String> {
        let mut global = self.inner.state.lock();
        if global.processes.pids.key(&receipt.pid).as_ref() != Some(&receipt.key) {
            return Err("native-crash ProcessList PID generation is stale".to_owned());
        }
        let record = global
            .processes
            .records
            .get_mut(&receipt.key)
            .ok_or_else(|| "native-crash ProcessRecord is absent".to_owned())?;
        if record.thread.is_persistent()
            || !native_crash_receipt_matches_current_record(record, receipt)
            || !record.is_crashing()
            || !record.force_crash_report()
            || !record.has_crashing_report()
        {
            return Err("native-crash receipt is stale or crash state is incomplete".to_owned());
        }
        record.error_state().bad = true;
        record.set_removed(true);
        native_crash_receipt(record)
            .ok_or_else(|| "native-crash ProcessRecord generation is invalid".to_owned())
    }

    /// Captures ProcessList's complete API-34 `noteAppRecoverableCrash` raw fact without
    /// assigning AppExitInfo storage semantics or mutating the live process.
    ///
    /// AppErrors invokes this only after AMS has completed the recoverable native-crash prelude.
    /// The receipt is revalidated under the shared process lock; a receipt which entered the
    /// non-recoverable `forceCrashReport` preparation is rejected. The returned owner-signed fact
    /// retains that fresh receipt and can be unwrapped only by the in-crate AppExitInfo owner.
    pub fn obtain_recoverable_native_crash_exit_info_facts_from_receipt(
        &self,
        receipt: &ProcessListNativeCrashReceipt,
    ) -> Result<ProcessListRecoverableNativeCrashExitInfoFacts, String> {
        let global = self.inner.state.lock();
        if global.processes.pids.key(&receipt.pid).as_ref() != Some(&receipt.key) {
            return Err("recoverable native-crash ProcessList PID generation is stale".to_owned());
        }
        let record = global
            .processes
            .records
            .get(&receipt.key)
            .ok_or_else(|| "recoverable native-crash ProcessRecord is absent".to_owned())?;
        if record.thread.is_persistent()
            || !native_crash_receipt_matches_current_record(record, receipt)
            || record.force_crash_report()
        {
            return Err(
                "native-crash receipt is stale, persistent, or marked non-recoverable".to_owned(),
            );
        }
        let connection_group = global
            .services
            .oom_facts_for_process(&record.spec.key, uptime_millis())
            .connection_group;
        let raw = record
            .app_exit_info_kill("recoverable_crash", connection_group)
            .ok_or_else(|| {
                "recoverable native-crash ProcessRecord cannot produce AppExitInfo facts".to_owned()
            })?;
        let receipt = native_crash_receipt(record).ok_or_else(|| {
            "recoverable native-crash ProcessRecord generation is invalid".to_owned()
        })?;
        Ok(ProcessListRecoverableNativeCrashExitInfoFacts { receipt, raw })
    }

    /// Returns a weak, consumption-only endpoint for the Native Zygote exit fd listener.
    pub fn zygote_exit_sink(&self) -> Arc<dyn ProcessZygoteExitSink> {
        Arc::new(ProcessListZygoteExitSink {
            inner: Arc::downgrade(&self.inner),
        })
    }

    /// Consumes one authenticated direct-parent waitpid result on AMS's existing main Looper.
    /// The raw status is queued before ProcessRecord cleanup, matching API-34 external-source
    /// ordering. A child which exits before PID publication is converted into an exact
    /// ProcessRecord death note and removed without ever advertising attach readiness.
    pub fn handle_native_zygote_exit(
        &self,
        pid: i32,
        uid: u32,
        start_seq: u64,
        zygote_generation: u64,
        wait_status: i32,
    ) -> Result<(), CallbackFailure> {
        if pid <= 0 || start_seq == 0 || zygote_generation == 0 || wait_status < 0 {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidInput, "invalid Native Zygote exit generation")));
        }
        let authority = lock_unpoisoned(&self.inner.app_exit_info_authority)
            .clone()
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotConnected, "ProcessList AppExitInfo authority is not attached")))?;
        authority
            .note_process_list_zygote_sigchld(ProcessListZygoteSigChldEvent {
                pid,
                real_uid: uid,
                start_seq,
                zygote_generation,
                wait_status,
            })
            .map_err(CallbackFailure::new)?;

        let current = {
            let global = self.inner.state.lock();
            global.processes.pids.key(&pid).and_then(|key| {
                global.processes.records.get(&key).and_then(|record| {
                    (record.pid() == pid
                        && record.spec.start_uid == uid
                        && record.thread.start_seq() == start_seq)
                        .then(|| record.snapshot())
                })
            })
        };
        if let Some(current) = current {
            self.note_process_died_if_current(pid, Some(&current), false)?;
            return Ok(());
        }

        let hooks = self.inner.lifecycle_hooks();
        let (note, result, timeout_token, post_action, death_link) = {
            let mut global = self.inner.state.lock();
            let key = global
                .processes
                .pending_starts
                .get(&start_seq)
                .filter(|key| key.uid == uid)
                .cloned();
            let Some(key) = key else {
                // Binder death or another exact cleanup may have won. AppExitInfo still consumes
                // the generation-bound raw status above, so this is a successful duplicate order.
                return Ok(());
            };
            let connection_group = global
                .services
                .oom_facts_for_process(&key, uptime_millis())
                .connection_group;
            let (note, dead_process, persistent_restart_required, timeout_token) = {
                let state = &mut global.processes;
                let Some(record) = state.records.get_mut(&key) else {
                    return Ok(());
                };
                if record.thread.start_seq() != start_seq
                    || record.spec.start_uid != uid
                    || !record.thread.pending_start()
                    || record.pid() != 0
                {
                    return Err(CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "Native Zygote exit does not match the pending ProcessRecord")));
                }
                // Give the never-published record its kernel identity only long enough to emit
                // the same generation-bound death facts as an ordinarily published process.
                record.set_pid(pid);
                (
                    record
                        .app_exit_info_process_died(connection_group)
                        .map_err(CallbackFailure::new)?,
                    record.snapshot(),
                    record.thread.is_persistent() && !record.spec.isolated,
                    record.timeout_token,
                )
            };
            let state = &mut global.processes;
            state.pending_starts.remove(&start_seq);
            {
                let process_lock = Arc::clone(&state.records.names.process_lock);
                let _process = process_lock.lock();
                state.records.get(&key)
                    .expect("validated pending ProcessRecord disappeared")
                    .make_inactive_window_process(self.app_profiler().as_deref())
                    ?;
            }
            let mut record = if persistent_restart_required {
                state.remove_record(&key)
            } else {
                self.inner.remove_process_name_locked(state, &key)
                    .map_err(ProcessStartError::into_callback_failure)?
            }.expect("validated pending ProcessRecord disappeared");
            if !persistent_restart_required {
                state.remove_lru_process(&key);
                state.processes_on_hold.retain(|candidate| candidate != &key);
                if record.spec.isolated {
                    state.release_isolated_uid(record.spec.start_uid);
                }
            }
            record.set_pid(0);
            record.thread.set_start_seq(0);
            record.thread.set_pending_start(false);
            record.attached = false;
            record.thread.pending_finish_attach.store(false, Ordering::Release);
            let death_link = record.take_application_attachment_cleanup(true);
            record.using_wrapper = false;
            record.thread.set_killed_by_am(false);
            record.set_removed(false);
            record.thread.debugging.store(false, Ordering::Relaxed);
            record.process_state = ProcessStateRecord::from_snapshot(&record.thread, ProcessStateSnapshot::default());
            *record.error_state() = ProcessErrorStateSnapshot::default();
            record.window_process.set_crashing(false);
            record.window_process.set_not_responding(false);
            let death_record = record.service_reference();
            if persistent_restart_required {
                state.records.insert(key.clone(), record);
            }
            let result = ProcessDeathResult {
                record: death_record,
                dead_process,
                persistent_restart_required,
                allow_lower_mem_level_update: None,
            };
            let post_action = hooks
                .as_ref()
                .and_then(|hooks| hooks.process_died_locked(&mut global, &result, true, ProcessDeathPhase::All));
            (note, result, timeout_token, post_action, death_link)
        };
        let sink = lock_unpoisoned(&self.inner.app_exit_info)
            .clone()
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotConnected, "ProcessList AppExitInfo sink is not attached")))?;
        sink.note_process_died(note)
            .map_err(CallbackFailure::new)?;
        if let Some(death_link) = death_link {
            death_link.unlink();
        }
        if let Some(handler) = lock_unpoisoned(&self.inner.timeout_events).as_ref() {
            let _ = handler
                .handler()
                .remove_callbacks_and_messages(Some(timeout_token));
        }
        self.inner.release_generation(&result.dead_process);
        if let Some(post_action) = post_action {
            post_action()?;
        }
        if result.persistent_restart_required {
            self.restart_persistent_and_record(&result.dead_process.key);
        }
        Ok(())
    }

    /// Converts one parsed zygote unsolicited SIGCHLD tuple into a generation-bound ProcessList
    /// event for AppExitInfoTracker.
    ///
    /// The raw UID is used only to authenticate the canonical current ProcessRecord selected by
    /// PID. The event carries that record's real start UID and start sequence; it does not infer a
    /// package, timestamp, crash classification, or AppExitInfo reason. A stale/removed/recycled
    /// PID and malformed wait status fail closed.
    pub fn produce_zygote_sigchld_event(
        &self,
        pid: i32,
        uid: u32,
        zygote_generation: u64,
        wait_status: i32,
    ) -> Option<ProcessListZygoteSigChldEvent> {
        if pid <= 0 || zygote_generation == 0 || wait_status < 0 {
            return None;
        }
        let global = self.inner.state.lock();
        let key = global.processes.pids.key(&pid)?;
        let record = global.processes.records.get(&key)?;
        if record.pid() != pid || record.thread.start_seq() == 0 || record.spec.start_uid != uid {
            return None;
        }
        Some(ProcessListZygoteSigChldEvent {
            pid: record.pid(),
            real_uid: record.spec.start_uid,
            start_seq: record.thread.start_seq(),
            zygote_generation,
            wait_status,
        })
    }

    /// Completes API-34 `ProcessList.handleZygoteMessages` to
    /// `AppExitInfoTracker.handleZygoteSigChld` for one already-parsed child-death tuple.
    ///
    /// The concrete AppExitInfo authority is cloned before ProcessList takes its shared state
    /// lock, and the Handler enqueue occurs after that lock is released. Missing authority,
    /// stale/removed generations, malformed input and queue failure are explicit failures; this
    /// method never buffers the tuple or reconstructs a generation from AppExitInfo history.
    pub fn handle_zygote_sigchld(
        &self,
        pid: i32,
        uid: u32,
        zygote_generation: u64,
        wait_status: i32,
    ) -> Result<bool, String> {
        let app_exit_info = lock_unpoisoned(&self.inner.app_exit_info_authority)
            .clone()
            .ok_or_else(|| {
                let message =
                    "ProcessList zygote SIGCHLD AppExitInfo authority is not attached".to_owned();
                lock_unpoisoned(&self.inner.diagnostics).push(
                    ProcessDiagnostic::ZygoteSigChldDropped {
                        pid,
                        uid,
                        wait_status,
                        message: message.clone(),
                    },
                );
                message
            })?;
        let event = self
            .produce_zygote_sigchld_event(pid, uid, zygote_generation, wait_status)
            .ok_or_else(|| {
                let message =
                    "zygote SIGCHLD does not match a live ProcessList generation".to_owned();
                lock_unpoisoned(&self.inner.diagnostics).push(
                    ProcessDiagnostic::ZygoteSigChldDropped {
                        pid,
                        uid,
                        wait_status,
                        message: message.clone(),
                    },
                );
                message
            })?;
        app_exit_info
            .note_process_list_zygote_sigchld(event)
            .map_err(|error| {
                let message = error.to_string();
                lock_unpoisoned(&self.inner.diagnostics).push(
                    ProcessDiagnostic::ZygoteSigChldDropped {
                        pid,
                        uid,
                        wait_status,
                        message: message.clone(),
                    },
                );
                message
            })
    }

    /// Retains API-34 findAppProcess's original object for a report which composes headers later.
    /// Null is accepted without taking AMS's lock; there is no UID/readiness check or PID lookup.
    pub fn find_application_thread_process_for_report(
        &self, application_thread: Option<&SpIBinder>,
    ) -> Option<ProcessRecordReportReference> {
        let application_thread = application_thread?;
        let _process = self.inner.process_names.process_lock.lock();
        let record = self.inner.process_names.find_application_thread(application_thread);
        if record.is_none() {
            let caller = native_framework::native_binder_process::BinderTransactionContext::capture();
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "ActivityManager", &format!(
                "Can't find mystery application for StrictMode from pid={} uid={}: {:?}",
                caller.calling_pid(), caller.calling_uid(), application_thread));
        }
        record.map(|record| ProcessRecordReportReference { record })
    }

    /// Resolves API-34 `findAppProcess(app, "Crash")` from the canonical ProcessList state.
    ///
    /// This takes the shared AMS process lock for the authoritative `mProcessNames`-equivalent
    /// record walk and returns the first ProcessRecord whose non-null application-thread Binder
    /// equals `application_thread`.  It intentionally accepts the attach-to-`makeActive` window:
    /// `ProcessRecord.getThread()` is the AOSP acceptance condition, not full attachment/readiness.
    /// No SDK-sandbox attribution, package/UID check, process mutation, kill, or start occurs.
    pub fn find_application_thread_process_for_managed_crash(
        &self,
        application_thread: &SpIBinder,
    ) -> Option<ProcessListManagedCrashReceipt> {
        let global = self.inner.state.lock();
        let receipt = global
            .processes
            .records
            .values()
            .find(|record| managed_crash_application_thread_matches(record, application_thread))
            .map(|record| ProcessListManagedCrashReceipt {
                process: record.snapshot(),
            });
        receipt
    }

    /// Revalidates a managed-crash ProcessList receipt and returns a fresh immutable snapshot.
    ///
    /// The receipt is rejected if its ProcessRecord disappeared or any generation identity used
    /// by the application-thread attachment changed.  That covers Binder death/detach, PID reuse,
    /// persistent-process restart, and replacement by a new application-thread Binder without
    /// imposing an AOSP-absent `attached`/component-readiness requirement.
    pub fn revalidate_application_thread_process_for_managed_crash(
        &self,
        receipt: &ProcessListManagedCrashReceipt,
        application_thread: &SpIBinder,
    ) -> Option<ProcessListManagedCrashReceipt> {
        let global = self.inner.state.lock();
        let record = global.processes.records.get(&receipt.process().key)?;
        managed_crash_receipt_is_current(record, receipt, application_thread).then(|| {
            ProcessListManagedCrashReceipt {
                process: record.snapshot(),
            }
        })
    }

    /// Refreshes an already-issued managed-crash receipt without accepting a new Binder token.
    /// AppErrors uses this after D04/controller calls which execute outside the shared AMS lock.
    pub fn revalidate_managed_crash_receipt(
        &self,
        receipt: &ProcessListManagedCrashReceipt,
    ) -> Option<ProcessListManagedCrashReceipt> {
        let global = self.inner.state.lock();
        let record = global.processes.records.get(&receipt.process().key)?;
        managed_crash_receipt_matches_current_record(record, receipt).then(|| {
            ProcessListManagedCrashReceipt {
                process: record.snapshot(),
            }
        })
    }

    /// Resolves API-34 `ActivityManagerService.getRecordForAppLOSP(resultToThread)` for an
    /// ordered-broadcast finished receiver.
    ///
    /// The exact raw `IApplicationThread` Binder is resolved while ProcessList holds its shared
    /// AMS process lock.  Like the source, the most-recent LRU match wins; the canonical process
    /// map is then the defensive fallback for the legal attach-to-`makeActive` interval before a
    /// record is fully represented in LRU state.  A selected record must have the same live PID
    /// mapping and non-null application-thread Binder, and may be either attached or pending its
    /// finish-attach phase.  No package/UID or SDK-sandbox lookup, process mutation, start, kill,
    /// or receiver dispatch occurs here.
    ///
    /// The returned receipt is the only ProcessList-owned form that BroadcastQueue may retain as
    /// `resultToApp`; it must be revalidated immediately before final-result dispatch.
    pub fn find_application_thread_process_for_broadcast_result(
        &self,
        application_thread: &SpIBinder,
    ) -> Option<ProcessListBroadcastResultReceipt> {
        let global = self.inner.state.lock();
        let state = &global.processes;
        let entries = lock_unpoisoned(&state.lru.entries);
        let record = entries
            .iter()
            .rev()
            .find_map(|entry| {
                state.records.get(&entry.key).filter(|record| {
                    broadcast_result_application_thread_matches(state, record, application_thread)
                })
            })
            .or_else(|| {
                state.records.values().rev().find(|record| {
                    broadcast_result_application_thread_matches(state, record, application_thread)
                })
            })?;
        Some(record.broadcast_result_receipt())
    }

    /// AMS.broadcastIntentLocked splices in getProcessRecordLocked("system", SYSTEM_UID)
    /// for a locally allocated result IIntentReceiver. No PID-based substitute is created.
    pub(crate) fn system_process_for_broadcast_result(&self)
        -> Option<ProcessListBroadcastResultReceipt> {
        let global = self.inner.state.lock();
        let record = global.processes.records.get(&ProcessKey {
            process_name: "system".to_owned(), uid: SYSTEM_PROCESS_UID,
        })?;
        let thread = record.application_thread()?;
        broadcast_result_application_thread_matches(&global.processes, record, &thread)
            .then(|| record.broadcast_result_receipt())
    }

    pub(crate) fn oneway_thread_for_broadcast_result(&self,
        receipt: &ProcessListBroadcastResultReceipt) -> Option<ProcessOnewayApplicationThread> {
        receipt.root.record.record.oneway_thread()
    }

    pub(crate) fn oneway_thread_for_broadcast_delivery(&self, process: &ProcessSnapshot)
        -> Option<(ProcessOnewayApplicationThread, ProcessServiceReference)> {
        let global = self.inner.state.lock();
        let record = global.processes.records.get(&process.key)?;
        if record.pid() != process.pid || record.thread.start_seq() != process.start_seq
            || record.application_thread() != process.application_thread { return None; }
        Some((record.thread.oneway_thread()?, record.service_reference()))
    }

    /// Revalidates an ordered-broadcast `resultToApp` receipt immediately before final delivery.
    ///
    /// Final results can be dispatched well after `broadcastIntentInPackage` returned.  Under the
    /// shared ProcessList lock this rejects a receipt if the canonical key disappeared, the PID
    /// was unmapped or recycled, the start sequence changed across restart, the app left the
    /// attach/finish-attach interval, or its remote application-thread Binder was replaced or
    /// died.  A successful result is a fresh immutable receipt; this method never substitutes a
    /// different ProcessRecord or dispatches the `IIntentReceiver` itself.
    pub fn revalidate_application_thread_process_for_broadcast_result(
        &self,
        receipt: &ProcessListBroadcastResultReceipt,
    ) -> Option<ProcessListBroadcastResultReceipt> {
        let global = self.inner.state.lock();
        let state = &global.processes;
        let record = state.records.get(&receipt.process().key)?;
        broadcast_result_receipt_matches_current_record(state, record, receipt)
            .then(|| record.broadcast_result_receipt())
    }

    /// BroadcastQueueModernImpl's RemoteException-only ProcessRecord.killLocked branch.
    /// Keep the live ProcessRecord/thread membership until actual death; this is not
    /// removeProcessLocked and must not synthesize its lifecycle callbacks or restart.
    pub(crate) fn kill_undelivered_broadcast_result(&self,
        receipt: &ProcessListBroadcastResultReceipt) -> Result<(), CallbackFailure> {
        self.kill_undelivered_broadcast(&receipt.root)
    }

    /// The selected queue.app remains the same ProcessRecord across the schedule call.
    /// killLocked marks/kills it; Binder/process death performs removal separately.
    pub(crate) fn kill_undelivered_broadcast(&self,
        process: &ProcessServiceReference) -> Result<(), CallbackFailure> {
        let _owner = self.inner.state.lock_owner();
        self.inner.kill_other_record_locked(&process.record.record,
            "Can't deliver broadcast", "Can't deliver broadcast", SUBREASON_UNDELIVERED_BROADCAST)
    }

    pub(crate) fn broadcast_result_process_description(&self,
        receipt: &ProcessListBroadcastResultReceipt) -> Option<String> {
        Some(process_record_description(&receipt.root.record.record))
    }

    #[cfg(target_os = "android")]
    pub(crate) fn broadcast_result_record(&self, receipt: &ProcessListBroadcastResultReceipt)
        -> ProcessRecordReportReference {
        receipt.root.report_reference()
    }

    /// Performs ProcessList's API-34 `noteAppKill` production for an AppErrors crash.
    ///
    /// AppErrors has already selected the semantic managed/native classification from its real
    /// `CrashInfo`; this owner never accepts an integer reason or infers a native crash.  Under
    /// the shared AMS process lock, this revalidates the application-thread receipt and captures
    /// the current PID, UID, start sequence, package/process membership, timestamp, connection
    /// group, and source-fixed `"crash"` description.  It then queues the existing typed
    /// AppExitInfo event before returning the fresh receipt that AppErrors may use for its later
    /// ProcessRecord transition or removal.
    ///
    /// This is deliberately the pre-cleanup AppErrors `noteAppKill` point.  A stale/dead/replaced
    /// generation yields `None`; AppExitInfo queue/ledger failure is diagnostic-only, like AOSP's
    /// asynchronous tracker scheduling, and does not alter ProcessList or AppErrors policy.
    pub fn note_managed_crash_exit_info_from_receipt(
        &self,
        receipt: &ProcessListManagedCrashReceipt,
        classification: ProcessListManagedCrashExitClassification,
    ) -> Option<ProcessListManagedCrashReceipt> {
        let (fresh_receipt, kill) = {
            let global = self.inner.state.lock();
            let record = global.processes.records.get(&receipt.process().key)?;
            if !managed_crash_receipt_matches_current_record(record, receipt) {
                return None;
            }
            let connection_group = global
                .services
                .oom_facts_for_process(&record.spec.key, uptime_millis())
                .connection_group;
            let kill = record.app_exit_info_kill("crash", connection_group)?;
            (
                ProcessListManagedCrashReceipt {
                    process: record.snapshot(),
                },
                kill,
            )
        };
        self.inner.note_managed_crash_kill(classification, kill);
        Some(fresh_receipt)
    }

    /// Applies ProcessRecord's portion of API-34 `AppErrors.makeAppCrashingLocked`.
    ///
    /// The receipt is rechecked under the shared AMS process lock, rather than trusting a prior
    /// lookup, and a fresh receipt is returned for the next owner boundary. This matches
    /// `findAppProcessLOSP`'s acceptance of an application thread between `attachApplication`
    /// and `makeActive`: no full-attachment/readiness gate is added. The caller supplies the
    /// already-composed AppErrors report; ProcessList does not evaluate crash policy, bad-process
    /// maps, error-report receivers, or any WindowProcessController effect.
    pub fn mark_managed_crash_from_receipt(
        &self,
        receipt: &ProcessListManagedCrashReceipt,
        report: ProcessCrashReport,
    ) -> Option<ProcessListManagedCrashReceipt> {
        let mut global = self.inner.state.lock();
        let record = global.processes.records.get_mut(&receipt.process().key)?;
        if !managed_crash_receipt_matches_current_record(record, receipt) {
            return None;
        }
        record.error_state().crashing = true;
        record.window_process.set_crashing(true);
        record.error_state().short_message = report.short_message.clone();
        record.error_state().long_message = report.long_message.clone();
        record.error_state().crashing_report = Some(report);
        Some(ProcessListManagedCrashReceipt {
            process: record.snapshot(),
        })
    }

    /// Applies ProcessRecord's API-34 bad/removed transition for the exact managed-crash
    /// application-thread generation selected by AppErrors.
    ///
    /// AppErrors retains crash-time/bad-process policy; AppStandby and D04 effects remain at
    /// their typed external gates. This method mutates only the canonical ProcessRecord under the
    /// shared AMS lock and returns a fresh receipt for the later removal boundary.
    pub fn mark_managed_crash_bad_and_removed_from_receipt(
        &self,
        receipt: &ProcessListManagedCrashReceipt,
    ) -> Option<ProcessListManagedCrashReceipt> {
        let mut global = self.inner.state.lock();
        let record = global.processes.records.get_mut(&receipt.process().key)?;
        if !managed_crash_receipt_matches_current_record(record, receipt)
            || !record.is_crashing()
            || !record.has_crashing_report()
        {
            return None;
        }
        record.error_state().bad = true;
        record.set_removed(true);
        Some(ProcessListManagedCrashReceipt {
            process: record.snapshot(),
        })
    }

    /// Performs the ProcessList portion of API-34
    /// `removeProcessLocked(app, false, allowRestart, REASON_CRASH, "crash")`.
    ///
    /// AppErrors has already made the policy decision and supplies only `allow_restart` (its
    /// `tryAgain` result, including ActiveServices' independently-owned crash-count decision).
    /// Under the shared AMS lock this revalidates the receipt, removes the exact live generation,
    /// and gives lifecycle owners that unmodified restart allowance. AppErrors must first call
    /// [`Self::note_managed_crash_exit_info_from_receipt`] at its original `noteAppKill` boundary;
    /// this cleanup path must not turn that crash into a generic `REASON_OTHER` record. Outside
    /// the lock it preserves the remaining ProcessRecord ordering: generation-bound signal,
    /// asynchronous process-group cleanup, lmkd removal, lifecycle post-actions, then
    /// non-isolated persistent restart. It never computes AppErrors bad-process policy or mutates
    /// ActiveServices state.
    pub fn remove_managed_crash_process_from_receipt(
        &self,
        receipt: &ProcessListManagedCrashReceipt,
        allow_restart: bool,
    ) -> Option<ProcessDeathResult> {
        self.remove_crashed_process(&receipt.process().key,
            |current| managed_crash_receipt_matches_current_record(current, receipt), allow_restart)
    }

    /// ProcessList.removeProcessLocked(app, false, allowRestart, REASON_CRASH, "crash") for the
    /// exact current ProcessRecord generation selected by `matches`.
    fn remove_crashed_process(
        &self,
        key: &ProcessKey,
        matches: impl FnOnce(&ProcessRecord) -> bool,
        allow_restart: bool,
    ) -> Option<ProcessDeathResult> {
        let hooks = self.inner.lifecycle_hooks();
        let permissions = self
            .inner
            .permission_projection()
            .expect("live process lost its PID-permission projection");
        let (result, runtime_uid, timeout_token, attachment_cleanup, post_action) = {
            let mut global = self.inner.state.lock();
            let state = &mut global.processes;
            let key = key.clone();
            let current = state.records.get(&key)?;
            // `handleApplicationCrash(null, ...)` represents system_server and never has this
            // receipt. Do not turn a malformed application-thread report into self-removal.
            if !matches(current)
                || current.pid() <= 0
                || u32::try_from(current.pid()).ok() == Some(std::process::id())
            {
                return None;
            }
            let pid = current.pid();
            // `removePidLocked(pid, app)` retains a mapping that belongs to a replacement
            // generation. The ProcessRecord name entry is still removed below, but this crash
            // path must never unmap another process merely because its PID was reused.
            if state.pids.key(&pid).as_ref() == Some(&key) {
                self.inner.unmap_pid(state, pid, permissions.as_ref());
            }
            let mut record = state.remove_record(&key)?;
            state.pending_starts.remove(&record.thread.start_seq());
            let dead_process = record.snapshot();
            let persistent_restart_required = record.thread.is_persistent() && !record.spec.isolated;
            let runtime_uid = record.spec.start_uid;
            let timeout_token = record.timeout_token;
            let attachment_cleanup = record.take_application_attachment_cleanup(true);
            record.set_pid(0);
            record.thread.set_start_seq(0);
            record.thread.set_pending_start(false);
            record.attached = false;
            record.thread.pending_finish_attach.store(false, Ordering::Release);
            record.thread.set(None);
            record.using_wrapper = false;
            record.thread.set_killed_by_am(false);
            record.set_removed(false);
            record.thread.debugging.store(false, Ordering::Relaxed);
            record.process_state = ProcessStateRecord::from_snapshot(&record.thread, ProcessStateSnapshot::default());
            *record.error_state() = ProcessErrorStateSnapshot::default();
            record.window_process.set_crashing(false);
            record.window_process.set_not_responding(false);
            let death_record = record.service_reference();
            if persistent_restart_required {
                state.records.insert(key, record);
            }
            let result = ProcessDeathResult {
                record: death_record,
                dead_process,
                persistent_restart_required,
                allow_lower_mem_level_update: None,
            };
            let post_action = hooks
                .as_ref()
                .and_then(|hooks| hooks.process_died_locked(&mut global, &result, allow_restart, ProcessDeathPhase::All));
            (
                result,
                runtime_uid,
                timeout_token,
                attachment_cleanup,
                post_action,
            )
        };
        if let Some(attachment_cleanup) = attachment_cleanup {
            attachment_cleanup.unlink();
        }
        if let Some(handler) = lock_unpoisoned(&self.inner.timeout_events).as_ref() {
            let _ = handler
                .handler()
                .remove_callbacks_and_messages(Some(timeout_token));
        }
        let process = &result.dead_process;
        // removeProcessNameLocked: ATMS.onProcessRemoved drops the WPC from its process map, so
        // a following resume starts a new process instead of reusing the crashed one.
        if !result.persistent_restart_required {
            let removed = self.inner.activity_task_internal().map_err(|error| error.to_string())
                .and_then(|internal| internal.on_process_removed(&process.key.process_name,
                    process.key.uid as i32).map_err(|error| error.to_string()));
            if let Err(error) = removed {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                    "ActivityManager", &format!("Managed crash onProcessRemoved: {error}"));
            }
        }
        self.inner.kill_and_record_async_group(
            process.pid,
            runtime_uid,
            process.start_seq,
            "crash",
            None,
        );
        self.inner.release_generation(process);
        self.inner.remove_from_lmkd_and_record(process.pid);
        if let Some(post_action) = post_action {
            if let Err(error) = post_action() {
                native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "ActivityManager",
                    &format!("Managed crash process removal callback: {error}"));
            }
        }
        if result.persistent_restart_required {
            self.restart_persistent_and_record(&process.key);
        }
        // handleAppDiedLocked: cleanUpApplicationRecordLocked's ATMS.onCleanUpApplicationRecord,
        // then ATMS.handleAppDied on the same WPC, so its activities are cleaned and a visible
        // top (e.g. a re-resumed Home) is restarted.
        let cleaned = self.inner.activity_task_internal().map_err(|error| error.to_string())
            .and_then(|internal| internal.on_clean_up_application_record(&result.record.window.handle())
                .map_err(|error| error.to_string()));
        if let Err(error) = cleaned {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM,
                "ActivityManager", &format!("Managed crash onCleanUpApplicationRecord: {error}"));
        }
        if let Err(error) = self.inner.finish_app_death_activities(&result, false) {
            native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "ActivityManager",
                &format!("Managed crash handleAppDied: {error}"));
        }
        Some(result)
    }

    /// Performs ProcessList's final API-34 removal for one non-recoverable native-crash receipt.
    ///
    /// AppErrors supplies only its already-decided ActiveServices restart allowance. The opaque
    /// native receipt is revalidated under the shared process lock and is never exposed as a
    /// managed receipt, ProcessSnapshot or boolean success fact. Existing lifecycle hooks receive
    /// the normal internal ProcessDeathResult; signal/process-group cleanup, lmkd removal and
    /// generation release keep their ProcessList order outside the lock. No second AppExitInfo
    /// note is produced here because AppErrors must first call
    /// [`Self::note_nonrecoverable_native_crash_exit_info_from_receipt`].
    pub fn remove_nonrecoverable_native_crash_process_from_receipt(
        &self,
        receipt: &ProcessListNativeCrashReceipt,
        allow_restart: bool,
    ) -> Result<(), String> {
        let hooks = self
            .inner
            .lifecycle_hooks()
            .ok_or_else(|| "ProcessList lifecycle hooks are not attached".to_owned())?;
        let permissions = self
            .inner
            .permission_projection()
            .ok_or_else(|| "ProcessList PID-permission projection is not attached".to_owned())?;
        let (result, runtime_uid, timeout_token, attachment_cleanup, post_action) = {
            let mut global = self.inner.state.lock();
            if global.processes.pids.key(&receipt.pid).as_ref() != Some(&receipt.key) {
                return Err("native-crash ProcessList PID generation is stale".to_owned());
            }
            let state = &mut global.processes;
            let current = state
                .records
                .get(&receipt.key)
                .ok_or_else(|| "native-crash ProcessRecord is absent".to_owned())?;
            if current.thread.is_persistent()
                || !native_crash_receipt_matches_current_record(current, receipt)
                || !current.is_crashing()
                || !current.force_crash_report()
                || !current.has_crashing_report()
                || current.pid() <= 0
                || u32::try_from(current.pid()).ok() == Some(std::process::id())
            {
                return Err(
                    "native-crash receipt is stale, protected, or crash state is incomplete"
                        .to_owned(),
                );
            }
            let pid = current.pid();
            if state.pids.key(&pid).as_ref() == Some(&receipt.key) {
                self.inner.unmap_pid(state, pid, permissions.as_ref());
            }
            let mut record = state
                .remove_record(&receipt.key)
                .ok_or_else(|| "native-crash ProcessRecord disappeared".to_owned())?;
            state.pending_starts.remove(&record.thread.start_seq());
            let dead_process = record.snapshot();
            let runtime_uid = record.spec.start_uid;
            let timeout_token = record.timeout_token;
            let attachment_cleanup = record.take_application_attachment_cleanup(true);
            record.set_pid(0);
            record.thread.set_start_seq(0);
            record.thread.set_pending_start(false);
            record.attached = false;
            record.thread.pending_finish_attach.store(false, Ordering::Release);
            record.thread.set(None);
            record.using_wrapper = false;
            record.thread.set_killed_by_am(false);
            record.set_removed(false);
            record.thread.debugging.store(false, Ordering::Relaxed);
            record.process_state = ProcessStateRecord::from_snapshot(&record.thread, ProcessStateSnapshot::default());
            *record.error_state() = ProcessErrorStateSnapshot::default();
            record.window_process.set_crashing(false);
            record.window_process.set_not_responding(false);
            let result = ProcessDeathResult {
                record: record.service_reference(),
                dead_process,
                persistent_restart_required: false,
                allow_lower_mem_level_update: None,
            };
            let post_action = hooks.process_died_locked(&mut global, &result, allow_restart, ProcessDeathPhase::All);
            (
                result,
                runtime_uid,
                timeout_token,
                attachment_cleanup,
                post_action,
            )
        };
        if let Some(attachment_cleanup) = attachment_cleanup {
            attachment_cleanup.unlink();
        }
        if let Some(handler) = lock_unpoisoned(&self.inner.timeout_events).as_ref() {
            let _ = handler
                .handler()
                .remove_callbacks_and_messages(Some(timeout_token));
        }
        let process = &result.dead_process;
        self.inner.kill_and_record_async_group(
            process.pid,
            runtime_uid,
            process.start_seq,
            "crash",
            None,
        );
        self.inner.release_generation(process);
        self.inner.remove_from_lmkd_and_record(process.pid);
        if let Some(post_action) = post_action {
            post_action().map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    /// Returns the stored process-start facts only when `expected` still names the exact attached
    /// ProcessRecord generation.
    /// Provider composition uses the returned primary-package spec only as a process-lifecycle
    /// capability; a shared-UID provider's launch fields still come from that provider's own
    /// generation-bound Package seed.
    pub fn content_provider_start_spec_for_attached_generation(
        &self,
        expected: &ProcessSnapshot,
    ) -> Option<ProcessStartSpec> {
        if expected.pid <= 0
            || (!expected.attached && !expected.pending_finish_attach)
            || expected.application_thread.is_none()
        {
            return None;
        }
        let global = self.inner.state.lock();
        let record = global.processes.records.get(&expected.key)?;
        if record.pid() != expected.pid
            || record.thread.start_seq() != expected.start_seq
            || (!record.attached && !record.thread.pending_finish_attach.load(Ordering::Acquire))
            || record.application_thread().is_none()
            || record.application_thread() != expected.application_thread
            || record.spec.key != expected.key
            || record.spec.package_uid != expected.package_uid
            || record.spec.user_id != expected.user_id
            || record.package_names() != expected.package_names
            || !is_content_provider_attached_record(record)
        {
            return None;
        }
        record.launch_spec.clone()
    }

    /// Adds the ProcessProviderRecord side of one already-published provider connection.
    /// ProviderMap remains the connection/refcount authority; this projection exists solely for
    /// the canonical LRU and OomAdjuster graph and is generation-checked at every mutation.
    pub fn content_provider_connection_started(
        &self,
        client: &ProcessSnapshot,
        provider: &ProcessSnapshot,
    ) -> bool {
        let mut global = self.inner.state.lock();
        let client_current = global
            .processes
            .records
            .get(&client.key)
            .filter(|record| {
                record.pid() == client.pid
                    && record.thread.start_seq() == client.start_seq
                    && record.attached
                    && record.application_thread() == client.application_thread
            })
            .map(|record| record.snapshot());
        let provider_current = global
            .processes
            .records
            .get(&provider.key)
            .filter(|record| {
                record.pid() == provider.pid
                    && record.thread.start_seq() == provider.start_seq
                    && record.attached
                    && record.application_thread() == provider.application_thread
            })
            .map(|record| record.snapshot());
        let (Some(client), Some(provider)) = (client_current, provider_current) else {
            return false;
        };
        if client.key != provider.key && client.process_state.set_adj <= PERCEPTIBLE_LOW_APP_ADJ {
            global.processes.touch_lru_process(&provider.key);
        }
        let generation = ProviderClientGeneration::from(&client);
        let record = global
            .processes
            .records
            .get_mut(&provider.key)
            .expect("validated provider ProcessRecord disappeared");
        let count = record.providers.oom_clients.entry(generation).or_default();
        let Some(next) = count.checked_add(1) else {
            return false;
        };
        *count = next;
        true
    }

    /// Removes one exact provider-client projection. A dead client generation is intentionally
    /// still removable after ProcessList cleanup, while the provider host must remain current.
    pub fn content_provider_connection_stopped(
        &self,
        client: &ProcessSnapshot,
        provider: &ProcessSnapshot,
    ) -> bool {
        let mut global = self.inner.state.lock();
        let provider_current =
            global
                .processes
                .records
                .get(&provider.key)
                .map_or(false, |record| {
                    record.pid() == provider.pid
                        && record.thread.start_seq() == provider.start_seq
                        && record.attached
                        && record.application_thread() == provider.application_thread
                });
        if !provider_current {
            return false;
        }
        let generation = ProviderClientGeneration::from(client);
        let record = global
            .processes
            .records
            .get_mut(&provider.key)
            .expect("validated provider ProcessRecord disappeared");
        let Some(count) = record.providers.oom_clients.get_mut(&generation) else {
            return false;
        };
        *count -= 1;
        if *count == 0 {
            record.providers.oom_clients.remove(&generation);
        }
        true
    }

    /// Adds one external provider handle to the exact hosting ProcessRecord generation.
    pub fn content_provider_external_started(&self, provider: &ProcessSnapshot) -> bool {
        let mut global = self.inner.state.lock();
        let Some(record) = global.processes.records.get_mut(&provider.key) else {
            return false;
        };
        if record.pid() != provider.pid
            || record.thread.start_seq() != provider.start_seq
            || !record.attached
            || record.application_thread() != provider.application_thread
        {
            return false;
        }
        let Some(next) = record.providers.external_oom_handles.checked_add(1) else {
            return false;
        };
        record.providers.external_oom_handles = next;
        true
    }

    /// Removes one external provider handle from the exact hosting ProcessRecord generation.
    pub fn content_provider_external_stopped(&self, provider: &ProcessSnapshot) -> bool {
        let mut global = self.inner.state.lock();
        let Some(record) = global.processes.records.get_mut(&provider.key) else {
            return false;
        };
        if record.pid() != provider.pid
            || record.thread.start_seq() != provider.start_seq
            || record.application_thread() != provider.application_thread
            || record.providers.external_oom_handles == 0
        {
            return false;
        }
        record.providers.external_oom_handles -= 1;
        true
    }

    /// Kills and cleans up only the exact provider/client ProcessRecord generation. This is the
    /// shared ProcessList path for stable-provider dependency death and publication timeout.
    pub fn kill_content_provider_generation(
        &self,
        expected: &ProcessSnapshot,
        reason: &str,
    ) -> Result<bool, CallbackFailure> {
        if expected.pid <= 0 || u32::try_from(expected.pid).ok() == Some(std::process::id()) {
            return Ok(false);
        }
        let current = {
            let mut global = self.inner.state.lock();
            if !global.processes.mark_killed_by_am_if_current(expected) {
                return Ok(false);
            }
            global
                .processes
                .records
                .get(&expected.key)
                .expect("marked provider ProcessRecord disappeared")
                .snapshot()
        };
        Ok(self.kill_marked_process(&current, reason)?.is_some())
    }

    /// Resolves the exact attached ProcessRecord generation used as a ContentProvider
    /// publication capability. Ordinary start sequences are nonzero and globally monotonic
    /// within this ProcessList. The one `setSystemProcess` record uses a reserved private token
    /// identity because its API-34 `startSeq` is zero; it can resolve only to the precise live
    /// `system` ProcessRecord, never to a replacement or ordinary process.
    pub fn attached_snapshot_for_content_provider_token(
        &self,
        token_identity: u64,
    ) -> Option<ProcessSnapshot> {
        if token_identity == 0 {
            return None;
        }
        self.inner
            .state
            .lock()
            .processes
            .records
            .values()
            .find(|record| {
                if token_identity == SYSTEM_PROCESS_CONTENT_PROVIDER_TOKEN_ID {
                    is_system_process_content_provider_record(record)
                } else {
                    record.thread.start_seq() == token_identity
                        // Provider bind facts are generated between linkToDeath and makeActive
                        // in AOSP attachApplicationLocked. This token is private to that bind
                        // path; all app-originated provider calls continue to require the live
                        // attachment below.
                        && is_content_provider_attached_record(record)
                }
            })
            .map(ProcessRecord::snapshot)
    }

    /// Installs D05's publication registration into the exact live ProcessRecord attachment.
    /// The guard is never stored in a Binder facade map: replacement, detach, timeout and death
    /// all remove it through `take_application_attachment_cleanup` before the old generation can
    /// publish again.
    pub fn install_content_provider_publication_registration(
        &self,
        pid: i32,
        uid: u32,
        start_seq: u64,
        application_thread: &SpIBinder,
        registration: Box<dyn ProcessProviderPublicationRegistration>,
    ) -> Result<(), String> {
        let mut global = self.inner.state.lock();
        let key = global
            .processes
            .pids
            .key(&pid)
            .ok_or_else(|| "publication registration has no ProcessRecord PID".to_owned())?;
        let record = global
            .processes
            .records
            .get_mut(&key)
            .ok_or_else(|| "publication registration ProcessRecord disappeared".to_owned())?;
        if key.uid != uid
            || record.thread.start_seq() != start_seq
            || (!record.attached && !record.thread.pending_finish_attach.load(Ordering::Acquire))
            || record.application_thread().as_ref() != Some(application_thread)
        {
            return Err(
                "publication registration does not match the live ProcessRecord generation"
                    .to_owned(),
            );
        }
        if record.providers.publication_registration.is_some() {
            return Err(
                "ProcessRecord generation already owns a publication registration".to_owned(),
            );
        }
        record.providers.publication_registration = Some(registration);
        Ok(())
    }

    /// Resolves `Context.getProcessToken()` exactly as API-34 `getRecordForAppLOSP` does.
    ///
    /// A missing token is an ordinary app-death race. A token owned by another package UID is an
    /// authorization error and is never accepted as SDK-sandbox attribution.
    pub fn sdk_sandbox_client_for_application_thread(
        &self,
        application_thread: &SpIBinder,
        expected_package_uid: u32,
    ) -> Result<Option<SdkSandboxClientProcess>, String> {
        let global = self.inner.state.lock();
        let Some(record) = global.processes.records.values().find(|record| {
            record.attached
                && record.application_thread().as_ref() == Some(application_thread)
                && record.pid() > 0
        }) else {
            return Ok(None);
        };
        if record.spec.package_uid != expected_package_uid {
            return Err(format!(
                "application process token belongs to package UID {}, expected {}",
                record.spec.package_uid, expected_package_uid
            ));
        }
        Ok(Some(SdkSandboxClientProcess {
            process: record.snapshot(),
            debuggable: record.spec.debuggable,
            profileable_from_shell: record.spec.profileable_from_shell,
        }))
    }

    /// Kills only the process generation owning the supplied application-thread token.
    pub fn kill_application_thread_process(
        &self,
        application_thread: &SpIBinder,
        reason: &str,
    ) -> Result<bool, CallbackFailure> {
        let expected = {
            let mut global = self.inner.state.lock();
            let Some(key) = global.processes.records.values().find(|record| {
                record.attached
                    && record.application_thread().as_ref() == Some(application_thread)
                    && record.pid() > 0
            }).map(|record| record.spec.key.clone()) else {
                return Ok(false);
            };
            let record = global.processes.records.get_mut(&key).expect("selected record disappeared");
            record.thread.reset_freezer_state_for_kill();
            record.thread.set_killed_by_am(true);
            record.snapshot()
        };
        Ok(self.kill_marked_process(&expected, reason)?.is_some())
    }

    /// Force-stops every exact runtime ProcessRecord for one SDK-sandbox UID.
    pub fn kill_sdk_sandbox_uid(&self, uid: u32, reason: &str,
        oom: &super::oom_adjuster::OomAdjusterAuthority) -> Result<usize, CallbackFailure> {
        let app_id = uid % PER_USER_RANGE;
        if !(FIRST_SDK_SANDBOX_APP_ID..=LAST_SDK_SANDBOX_APP_ID).contains(&app_id) {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                format!("UID {uid} is not an SDK-sandbox UID"))));
        }
        let user_id = i32::try_from(uid / PER_USER_RANGE)
            .map_err(|_| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                format!("SDK-sandbox UID {uid} has an invalid user"))))?;
        Ok(self
            .remove_package_processes(None, Some(app_id), user_id, true, true, false,
                true, reason, oom)?
            .len())
    }

    /// Updates the debugger attachment bit consulted by Android's component timeout policy.
    pub fn set_debugging(&self, key: &ProcessKey, debugging: bool) -> bool {
        let mut global = self.inner.state.lock();
        let Some(record) = global.processes.records.get_mut(key) else {
            return false;
        };
        record.thread.debugging.store(debugging, Ordering::Relaxed);
        record.window_process.set_debugging(debugging);
        true
    }

    pub fn mark_process_crashing(
        &self,
        expected: &ProcessSnapshot,
        short_message: String,
        long_message: Option<String>,
    ) -> Option<ProcessSnapshot> {
        // Preserve `findAppProcessLOSP`'s current-thread acceptance for the legacy local
        // convenience entry point as well. In particular, a managed crash may arrive after
        // `attachApplication` supplied the thread but before `makeActive` marks the record
        // attached; routing it through the receipt guard avoids the unrelated readiness
        // requirement in `update_error_state_if_current`.
        let receipt = ProcessListManagedCrashReceipt {
            process: expected.clone(),
        };
        self.mark_managed_crash_from_receipt(
            &receipt,
            ProcessCrashReport {
                short_message: Some(short_message),
                long_message,
                stack_trace: None,
            },
        )
        .map(|fresh| fresh.process().clone())
    }

    #[cfg(target_os="android")]
    pub(crate) fn attach_error_dialog_handler(&self,handler:Handler){
        let retired=lock_unpoisoned(&self.inner.error_dialog_handler).replace(handler);drop(retired);
    }
    /// Same receiver after the caller's original mPid check; this kill does not
    /// synchronously pretend that its Binder death/cleanup has already happened.
    #[cfg(target_os="android")]
    pub(crate) fn kill_at_user_request(&self,root:&ProcessAnrReference,debug_wait:bool)
        ->Result<(),CallbackFailure>{
        self.inner.kill_classified_record_locked(&root.record.record,
            "user request after error",&"user request after error".to_utf16_vec(),if debug_wait{1}else{0},
            if debug_wait{ProcessKillClassification::Other}else{ProcessKillClassification::Anr})
    }
    /// Legacy crash ingress still selects under its original current-app gate.
    /// After this transfer, rear policy owns the same original Record/WPC root.
    #[cfg(target_os="android")]
    /// The same current ProcessRecord named by a managed-crash receipt, for AppErrors and
    /// its D03/D04 effects; a recycled generation returns None.
    pub fn retained_managed_crash_process(&self,receipt:&ProcessListManagedCrashReceipt)
        ->Option<ProcessAnrReference>{
        let global=self.inner.state.lock();
        let record=global.processes.records.get(&receipt.process.key)?;
        if !managed_crash_receipt_matches_current_record(record,receipt){return None;}
        Some(ProcessAnrReference::from_service(&record.service_reference()))
    }
    /// The same current ProcessRecord generation as a crash-path ProcessSnapshot.
    pub fn retained_process_for_snapshot(&self,expected:&ProcessSnapshot)->Option<ProcessAnrReference>{
        let global=self.inner.state.lock();
        global.processes.retained_record_for_snapshot(expected)
            .map(|record|ProcessAnrReference::from_service(&record))
    }
    #[cfg(target_os="android")]
    pub(crate) fn remove_process_after_crash(&self,root:&ProcessAnrReference,allow_restart:bool)
        ->Result<(),CallbackFailure>{
        // The same removeProcessLocked(..., "crash") as the dialog/force-quit route, on the
        // ProcessErrorStateRecord's own held record; a record already removed is a no-op.
        let _ = self.remove_crashed_process(&root.record.record.key,
            |current| Arc::ptr_eq(&current.thread, &root.record.record), allow_restart);
        Ok(())
    }
    /// Original ProcessErrorStateRecord operates on its held mApp, including after
    /// ProcessMap removal. Only skipAnr's own predicates may skip the common body.
    pub(crate) fn begin_anr(&self, root:&ProcessAnrReference, pid:i32,
        annotation:&[u16], shutdown:bool,
        latency:&native_framework::native_timeout_record::AnrLatencyTracker)->Option<ProcessAnrFields> {
        let record=&root.record.record;
        {
            let mut errors=lock_unpoisoned(&record.error_state);
            errors.anr_annotation=Some(annotation.to_owned());
            if shutdown || errors.not_responding || errors.crashing
                || record.is_killed_by_am() || record.is_killed() {return None;}
        }
        latency.waiting_on_proc_lock_started();
        let _process=record.process_lock.lock();
        latency.waiting_on_proc_lock_ended();
        lock_unpoisoned(&record.error_state).not_responding=true;
        root._window.set_not_responding(true);
        let mut marked=root.anr_fields();
        marked.pid=pid; // Original ProcessErrorStateRecord's earlier final pid local.
        Some(marked)
    }

    /// Same original receiver is killed; removing a map row is not a kill veto.
    pub(crate) fn kill_anr_process(&self, root:&ProcessAnrReference)->Result<(),CallbackFailure> {
        self.inner.kill_classified_record_locked(&root.record.record,
            "bg anr", &"bg anr".to_utf16_vec(), SUBREASON_UNKNOWN,
            ProcessKillClassification::Anr)
    }

    pub fn clear_process_error_state(&self, expected: &ProcessSnapshot) -> bool {
        self.update_error_state_if_current(expected, |state| {
            *state = ProcessErrorStateSnapshot::default();
        })
        .is_some()
    }

    fn update_error_state_if_current(
        &self,
        expected: &ProcessSnapshot,
        update: impl FnOnce(&mut ProcessErrorStateSnapshot),
    ) -> Option<ProcessSnapshot> {
        let mut global = self.inner.state.lock();
        let record = global.processes.records.get_mut(&expected.key)?;
        if record.pid() != expected.pid
            || record.thread.start_seq() != expected.start_seq
            || !record.attached
            || record.application_thread() != expected.application_thread
        {
            return None;
        }
        update(&mut record.error_state());
        record.window_process.set_crashing(record.is_crashing());
        record.window_process.set_not_responding(record.error_state().not_responding);
        Some(record.snapshot())
    }

    pub fn drain_diagnostics(&self) -> Vec<ProcessDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.inner.diagnostics))
    }

    fn reject_attach<T>(
        &self,
        pid: i32,
        uid: u32,
        start_seq: u64,
        pinned_generation: bool,
        error: AttachError,
    ) -> Result<T, AttachError> {
        let hooks = self.inner.lifecycle_hooks();
        let permissions = self
            .inner
            .permission_projection()
            .expect("accepted process start lost its PID-permission projection");
        if !pinned_generation {
            // API-34 `finishAttachApplicationInner` rejects a missing/mismatched record by
            // killing the inbound caller PID and its caller-UID process group first.  A stale
            // ProcessRecord may describe a prior PID generation, so it must not supply either
            // identity for this operation.
            self.inner.kill_untracked_process_and_group_and_record(
                pid,
                uid,
                "unexpected process attach",
            );
        }
        let cleanup = {
            let mut global = self.inner.state.lock();
            let key = global
                .processes
                .unmap_pid(pid, permissions.as_ref())
                .or_else(|| {
                    global
                        .processes
                        .pending_starts
                        .get(&start_seq)
                        .cloned()
                        .filter(|key| {
                            global
                                .processes
                                .records
                                .get(key)
                                .map(|record| {
                                    record.spec.start_uid == uid
                                        && record.thread.start_seq() == start_seq
                                        && record.thread.pending_start()
                                })
                                .unwrap_or(false)
                        })
                });
            key.and_then(|key| {
                let mut record = global.processes.remove_record(&key)?;
                global.processes.pending_starts.remove(&record.thread.start_seq());
                let death_link = record.take_application_attachment_cleanup(true);
                let process = record.snapshot();
                let death = ProcessDeathResult {
                    record: record.service_reference(),
                    persistent_restart_required: process.persistent && !process.isolated,
                    dead_process: process,
                    allow_lower_mem_level_update: None,
                };
                let post_action = hooks
                    .as_ref()
                    .and_then(|hooks| hooks.process_died_locked(&mut global, &death, false, ProcessDeathPhase::All));
                Some((
                    record.timeout_token,
                    post_action,
                    record.snapshot(),
                    death_link,
                ))
            })
        };
        let cleanup_generation = cleanup.as_ref().map(|cleanup| cleanup.2.clone());
        if let Some((timeout_token, post_action, _, death_link)) = cleanup {
            if let Some(handler) = lock_unpoisoned(&self.inner.timeout_events).as_ref() {
                let _ = handler
                    .handler()
                    .remove_callbacks_and_messages(Some(timeout_token));
            }
            if let Some(death_link) = death_link {
                death_link.unlink();
            }
            if let Some(post_action) = post_action {
                post_action().map_err(AttachError::WindowProcess)?;
            }
        }
        let killed_generation = if pinned_generation {
            self.inner
                .kill_and_record(pid, uid, start_seq, "unexpected process attach", None);
            Some((pid, uid, start_seq))
        } else {
            None
        };
        if let Some(process) = cleanup_generation.as_ref() {
            if killed_generation != Some((process.pid, process.key.uid, process.start_seq)) {
                self.inner.release_generation(process);
            }
        }
        Err(error)
    }
}

fn validate_process_start_spec(spec: &ProcessStartSpec) -> Result<(), ProcessStartError> {
    let invalid = |message: &str| ProcessStartError::InvalidProcessStart(message.to_owned());
    if spec.key.process_name.is_empty()
        || spec.package_name.is_empty()
        || spec.memory_safety_package_name.is_empty()
        || spec.runtime_path.is_empty()
        || spec.se_info.is_empty()
    {
        return Err(invalid(
            "process name, package identities, runtime path and seInfo must be nonempty",
        ));
    }
    if spec.target_sdk_version < 0 || !(0..=4).contains(&spec.mount_external) {
        return Err(invalid(
            "target SDK or external-storage mount mode is invalid",
        ));
    }
    match spec.target_instruction_set.kind() {
        PackageProcessInstructionSetKind::SystemDefault => {
            if spec.target_instruction_set.instruction_set().is_empty() {
                return Err(invalid(
                    "system-default process instruction set must retain Package's preferred ISA",
                ));
            }
        }
        PackageProcessInstructionSetKind::Arm64 => {
            if spec.target_instruction_set.instruction_set() != "arm64"
                || spec.target_instruction_set.bitness() != AbiBitness::Bit64
            {
                return Err(invalid(
                    "arm64 process instruction set does not match its exact ISA or bitness",
                ));
            }
        }
        PackageProcessInstructionSetKind::Other => {
            if spec.target_instruction_set.instruction_set().is_empty()
                || spec.target_instruction_set.instruction_set() == "arm64"
            {
                return Err(invalid(
                    "non-arm64 process instruction set is empty or misclassified",
                ));
            }
        }
    }
    if spec.key.uid != spec.start_uid {
        return Err(invalid(
            "ProcessKey UID does not match the specialization UID",
        ));
    }
    if spec.user_id != spec.start_uid / PER_USER_RANGE
        || spec.user_id != spec.package_uid / PER_USER_RANGE
        || spec.user_id != spec.memory_safety_uid / PER_USER_RANGE
    {
        return Err(invalid(
            "specialization, package and memory-safety UIDs do not belong to the requested user",
        ));
    }
    if spec.isolated && spec.sdk_sandbox {
        return Err(invalid(
            "an SDK-sandbox process may not also be an isolated process",
        ));
    }
    if spec.isolated {
        let app_id = spec.start_uid % PER_USER_RANGE;
        if !(FIRST_ISOLATED_APP_ID..=LAST_ISOLATED_APP_ID).contains(&app_id)
            || spec.persistent
            || !spec.gids.is_empty()
            || spec.mount_external != 0
        {
            return Err(invalid(
                "isolated UID, persistence, supplementary GIDs or mount mode is invalid",
            ));
        }
    } else if spec.sdk_sandbox {
        let app_id = spec.start_uid % PER_USER_RANGE;
        if !(FIRST_SDK_SANDBOX_APP_ID..=LAST_SDK_SANDBOX_APP_ID).contains(&app_id)
            || spec.persistent
        {
            return Err(invalid("SDK-sandbox UID or persistence is invalid"));
        }
    } else if spec.start_uid != spec.package_uid {
        return Err(invalid(
            "ordinary process specialization UID does not match its package UID",
        ));
    }
    Ok(())
}

fn apply_storage_profile(
    spec: &mut ProcessStartSpec,
    profile: ProcessStorageProfile,
) -> Result<(), ProcessStartError> {
    fn add_gid(gids: &mut Vec<u32>, gid: u32) {
        if !gids.contains(&gid) {
            gids.push(gid);
        }
    }

    if !(0..=4).contains(&profile.mount_external) {
        return Err(ProcessStartError::StorageUnavailable(format!(
            "invalid external-storage mount mode {}",
            profile.mount_external
        )));
    }
    spec.mount_external = profile.mount_external;
    match profile.mount_external {
        3 | 4 => {
            let sdcard_rw = spec
                .user_id
                .checked_mul(PER_USER_RANGE)
                .and_then(|base| base.checked_add(AID_SDCARD_RW))
                .ok_or_else(|| {
                    ProcessStartError::StorageUnavailable(
                        "external-storage user GID overflow".to_owned(),
                    )
                })?;
            add_gid(&mut spec.gids, sdcard_rw);
            add_gid(&mut spec.gids, AID_EXT_DATA_RW);
            add_gid(&mut spec.gids, AID_EXT_OBB_RW);
            if profile.mount_external == 3 {
                add_gid(&mut spec.gids, AID_MEDIA_RW);
            }
        }
        2 => add_gid(&mut spec.gids, AID_EXT_OBB_RW),
        _ => {}
    }
    if profile.external_storage_access {
        add_gid(&mut spec.gids, AID_EXTERNAL_STORAGE);
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    #[allow(unused_imports)]
use native_utf16::EncodeUtf16 as _;
use super::*;
    use binder::{binder_impl::Binder as RawBinder, Interface};
    use native_handler_runtime::{HandlerThread, THREAD_PRIORITY_DEFAULT};
    use crate::native_package_state::abi::PackageAbiEnvironment;
    #[cfg(not(target_os = "android"))]
    use crate::native_package_state::abi::SupportedAbi;
    use std::collections::VecDeque;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;
    use std::thread;
    use std::time::{Duration, Instant};

    #[test]
    fn start_catch_does_not_infer_runtime_exception_from_producer_or_message() {
        for error in [
            ProcessStartError::PersistentPermissionGidsFailed("permission GIDs".to_owned()),
            ProcessStartError::PackageStartabilityFailed(CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, "SecurityException: frozen"))),
            ProcessStartError::StorageProfileFailed(CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, "storage call"))),
            ProcessStartError::CompatQueryFailed(CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, "compat call"))),
        ] {
            assert!(!error.caught_by_start_runtime_exception());
        }
        for error in [
            ProcessStartError::InvalidProcessStart("Native artifact missing".to_owned()),
            ProcessStartError::PackageStartabilityUnavailable("source not attached".to_owned()),
            ProcessStartError::StorageUnavailable("source not attached".to_owned()),
            ProcessStartError::CompatUnavailable("source not attached".to_owned()),
            ProcessStartError::ProcStartQueueClosed,
        ] {
            assert!(!error.caught_by_start_runtime_exception());
        }
    }

    fn test_binder() -> SpIBinder {
        RawBinder::new(()).as_binder()
    }

    #[cfg(target_os = "android")]
    pub(crate) fn test_instruction_set() -> PackageProcessInstructionSet {
        PackageAbiEnvironment::android(native_runtime_abi::boot_runtime_abi_facts().unwrap())
            .unwrap().process_instruction_set(None).unwrap()
    }

    #[cfg(not(target_os = "android"))]
    pub(crate) fn test_instruction_set() -> PackageProcessInstructionSet {
        PackageAbiEnvironment::new_for_test(
            vec![SupportedAbi::new("x86_64", "x86_64", AbiBitness::Bit64)],
            "/data/app-lib",
            vec![std::path::PathBuf::from("/system")],
        )
        .unwrap()
        .process_instruction_set(Some("x86_64"))
        .unwrap()
    }

    struct PublicationGuardProbe(Arc<AtomicUsize>);

    impl Drop for PublicationGuardProbe {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::AcqRel);
        }
    }

    struct ScriptedSpawner {
        results: Mutex<VecDeque<Result<ProcessSpawnResult, String>>>,
        starts: Mutex<Vec<(ProcessSpawnRequest, String)>>,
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
            lock_unpoisoned(&self.starts).push((
                request.clone(),
                thread::current().name().unwrap_or("").to_owned(),
            ));
            lock_unpoisoned(&self.results)
                .pop_front()
                .unwrap_or_else(|| Err("no scripted start result".to_owned()))
                .map_err(ProcessStartError::NativeSpawnFailed)
        }

        fn kill(&self, pid: i32, uid: u32, reason: &str) -> Result<(), String> {
            lock_unpoisoned(&self.kills).push((pid, uid, reason.to_owned()));
            Ok(())
        }
    }

    #[derive(Default)]
    struct RecordingAppExitInfoSink {
        kills: Mutex<Vec<AppExitInfoKill>>,
    }

    impl AppExitInfoSink for RecordingAppExitInfoSink {
        fn note_other_kill(
            &self,
            kill: AppExitInfoKill,
        ) -> Result<bool, super::super::app_exit_info::AppExitInfoError> {
            lock_unpoisoned(&self.kills).push(kill);
            Ok(true)
        }
    }

    struct BlockingSpawner {
        started: Mutex<Option<mpsc::Sender<()>>>,
        release: Mutex<mpsc::Receiver<()>>,
        result: ProcessSpawnResult,
        kills: Mutex<Vec<(i32, u32, String)>>,
    }

    impl ProcessSpawner for BlockingSpawner {
        fn spawn(&self, _request: &ProcessSpawnRequest) -> Result<ProcessSpawnResult, ProcessStartError> {
            if let Some(started) = lock_unpoisoned(&self.started).take() {
                started.send(()).unwrap();
            }
            lock_unpoisoned(&self.release).recv().unwrap();
            Ok(self.result)
        }

        fn kill(&self, pid: i32, uid: u32, reason: &str) -> Result<(), String> {
            lock_unpoisoned(&self.kills).push((pid, uid, reason.to_owned()));
            Ok(())
        }
    }

    // Storage mount-policy facts shared by the existing ProcessList and ActiveServices fixtures.
    pub(crate) struct TestStorage;

    impl ProcessStorageSource for TestStorage {
        fn storage_profile(&self, _: &ProcessStartSpec) -> Result<ProcessStorageProfile, CallbackFailure> {
            Ok(ProcessStorageProfile { mount_external: 0, external_storage_access: false })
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

        fn authority(
            &self,
            spawner: Arc<dyn ProcessSpawner>,
            timeout_millis: u64,
        ) -> ProcessListAuthority {
            let authority = self.authority_before_ready(spawner, timeout_millis);
            // These ProcessList-only tests exercise post-systemReady start/attach behavior.
            authority.mark_processes_ready().unwrap();
            authority
        }

        fn authority_before_ready(
            &self,
            spawner: Arc<dyn ProcessSpawner>,
            timeout_millis: u64,
        ) -> ProcessListAuthority {
            let authority = ProcessListAuthority::new_with_timeout(
                &self.proc_start.thread_handler().unwrap(),
                &self.main.thread_handler().unwrap(),
                spawner,
                timeout_millis,
            );
            authority
                .attach_compat_source(Arc::new(|_: &ProcessStartSpec| Ok(Vec::new())))
                .unwrap();
            authority
                .attach_permission_projection(Arc::new(
                    super::super::permission::ActivityManagerPermissionAuthority::new(i32::MIN),
                ))
                .unwrap();
            authority
                .attach_storage_source(Arc::new(TestStorage))
                .unwrap();
            authority.attach_package_startability_source(Arc::new(StartablePackage("example.package")))
                .unwrap();
            authority
        }

        fn authority_with_timeouts(
            &self,
            spawner: Arc<dyn ProcessSpawner>,
            timeout_millis: u64,
            wrapper_timeout_millis: u64,
        ) -> ProcessListAuthority {
            let authority = ProcessListAuthority::new_with_timeouts(
                &self.proc_start.thread_handler().unwrap(),
                &self.main.thread_handler().unwrap(),
                spawner,
                timeout_millis,
                wrapper_timeout_millis,
            );
            authority
                .attach_compat_source(Arc::new(|_: &ProcessStartSpec| Ok(Vec::new())))
                .unwrap();
            authority
                .attach_permission_projection(Arc::new(
                    super::super::permission::ActivityManagerPermissionAuthority::new(i32::MIN),
                ))
                .unwrap();
            authority
                .attach_storage_source(Arc::new(TestStorage))
                .unwrap();
            authority.attach_package_startability_source(Arc::new(StartablePackage("example.package")))
                .unwrap();
            // These ProcessList-only tests exercise post-systemReady start/attach behavior.
            authority.mark_processes_ready().unwrap();
            authority
        }

        fn shutdown(self) {
            self.proc_start.quit(false).unwrap();
            self.main.quit(false).unwrap();
            self.proc_start.join().unwrap().unwrap();
            self.main.join().unwrap().unwrap();
        }
    }

    pub(crate) fn spec(name: &str, uid: u32) -> ProcessStartSpec {
        ProcessStartSpec {
            application_code_path: None,
            application_label_fields: Default::default(),
            application_info_flags: ProcessApplicationInfoFlags { public: 0, private: 0 },
            key: ProcessKey::new(name, uid),
            start_uid: uid,
            package_uid: uid,
            package_name: "example.package".to_owned(),
            memory_safety_package_name: "example.package".to_owned(),
            memory_safety_uid: uid,
            runtime_path: "/system/bin/native-app/example.package".to_owned(),
            user_id: uid / 100_000,
            target_sdk_version: 34,
            long_version_code: Some(1),
            disabled_compat_changes: Vec::new(),
            gids: vec![uid],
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
        }
    }

    #[test]
    #[cfg(not(target_os = "android"))]
    fn process_start_rejects_arm64_isa_with_non_64_bit_package_fact() {
        let mut process = spec("example", 10_123);
        process.target_instruction_set =
            PackageAbiEnvironment::new_for_test(
                vec![SupportedAbi::new("invalid-arm64", "arm64", AbiBitness::Bit32)],
                "/data/app-lib",
                vec![std::path::PathBuf::from("/system")],
            )
            .unwrap()
            .process_instruction_set(Some("invalid-arm64"))
            .unwrap();
        assert!(matches!(
            validate_process_start_spec(&process),
            Err(ProcessStartError::InvalidProcessStart(_))
        ));
    }

    fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + timeout;
        while !condition() {
            assert!(Instant::now() < deadline, "condition timed out");
            thread::yield_now();
        }
    }

    #[test]
    fn processes_ready_does_not_drain_held_start_and_finish_uses_on_hold_hosting() {
        let runtime = Runtime::new();
        let spawner = ScriptedSpawner::new([Ok(ProcessSpawnResult {
            pid: 4319,
            using_wrapper: false,
        })]);
        let authority = runtime.authority_before_ready(spawner.clone(), 1_000);
        let process = spec("held", 10_119);

        assert_eq!(
            authority
                .request_start(
                    process.clone(),
                    1,
                    HostingRecord::new(HostingType::Service, Some("example.Held".to_owned())),
                )
                .unwrap(),
            ProcessStartDisposition::Held
        );
        assert!(lock_unpoisoned(&spawner.starts).is_empty());

        // This is the sole mProcessesReady transition performed by systemReady. It must not
        // perform finishBooting's later mProcessesOnHold loop as a side effect.
        authority.mark_processes_ready().unwrap();
        assert!(lock_unpoisoned(&spawner.starts).is_empty());

        assert_eq!(authority.start_processes_on_hold().unwrap(), 1);
        wait_until(Duration::from_secs(1), || {
            !lock_unpoisoned(&spawner.starts).is_empty()
        });
        assert_eq!(
            lock_unpoisoned(&spawner.starts)[0].0.hosting.hosting_type,
            HostingType::OnHold
        );

        authority.remove_process(&process.key, true);
        runtime.shutdown();
    }

    // Existing post-unlock Package receipt shared with the ActiveServices start fixtures.
    pub(crate) struct StartablePackage(pub(crate) &'static str);
    impl ProcessPackageStartabilityReceipt for StartablePackage {
        fn package_generation(&self) -> u64 { 1 }
        fn revalidate(&self) -> Result<(), CallbackFailure> { Ok(()) }
    }
    impl ProcessPackageStartabilitySource for StartablePackage {
        fn check_process_package_startable(
            &self, package_name: &str, user_id: u32,
        ) -> Result<Arc<dyn ProcessPackageStartabilityReceipt>, CallbackFailure> {
            assert_eq!(package_name, self.0);
            assert_eq!(user_id, 0);
            Ok(Arc::new(Self(self.0)))
        }
    }
    #[test]
    fn async_start_uses_proc_start_and_duplicate_request_reuses_pending_record() {
        let runtime = Runtime::new();
        let spawner = ScriptedSpawner::new([
            Ok(ProcessSpawnResult { pid: 4321, using_wrapper: false }),
            Ok(ProcessSpawnResult { pid: 4323, using_wrapper: false }),
            Ok(ProcessSpawnResult { pid: 4324, using_wrapper: false }),
            Ok(ProcessSpawnResult { pid: 4322, using_wrapper: false }),
        ]);
        let authority = runtime.authority(spawner.clone(), 1_000);
        let mut process = spec("example", 10_123);
        process.application_info_flags = ProcessApplicationInfoFlags {
            public: 1 << 23, private: 0,
        };
        let first = authority
            .request_start(
                process.clone(),
                1,
                HostingRecord::new(HostingType::Service, Some("example.Service".to_owned())),
            )
            .unwrap();
        let start_seq = match first {
            ProcessStartDisposition::Enqueued { start_seq } => start_seq,
            other => panic!("unexpected disposition {other:?}"),
        };
        let retained = {
            let global = authority.inner.state.lock();
            ProcessRecordReportReference {
                record: Arc::clone(&global.processes.records[&process.key].thread),
            }
        };
        let retained_weak = Arc::downgrade(&retained.record);
        retained.with_fields(|fields| assert!(!fields.frozen));
        {
            let _process = retained.record.process_lock.lock();
            let mut fields = lock_unpoisoned(&retained.record.fields);
            fields.cached_optimizer.frozen = true;
            fields.cached_optimizer.pending_freeze = true;
        }
        retained.with_fields(|fields| assert!(fields.frozen));
        retained.record.reset_freezer_state_for_kill();
        retained.with_fields(|fields| assert!(!fields.frozen));
        assert!(!lock_unpoisoned(&retained.record.fields).cached_optimizer.pending_freeze);
        let application_thread = test_binder();
        {
            let _ams = authority.inner.state.lock_owner();
            retained.record.set(Some(application_thread.clone()));
        }
        // findAppProcess must work on another thread while AMS itself is unavailable, including
        // the getThread()!=null but !attached window. Only mProcLock protects this lookup.
        let ams = authority.inner.state.lock_owner();
        let lookup = authority.clone();
        let expected = Arc::clone(&retained.record);
        let (sender, receiver) = mpsc::channel();
        let reader = thread::spawn(move || {
            let found = lookup.find_application_thread_process_for_report(Some(&application_thread));
            sender.send(found.map_or(false, |found| Arc::ptr_eq(&found.record, &expected))).unwrap();
        });
        let lookup_result = receiver.recv_timeout(Duration::from_secs(1));
        drop(ams);
        reader.join().unwrap();
        assert!(lookup_result.unwrap());
        assert!(
            matches!(
                authority
                    .request_start(
                        process.clone(),
                        1,
                        HostingRecord::new(HostingType::Service, None),
                    )
                    .unwrap(),
                ProcessStartDisposition::AlreadyPending { start_seq: observed }
                    if observed == start_seq
            ) || matches!(
                authority.snapshot(&process.key),
                Some(ProcessSnapshot { pid: 4321, .. })
            )
        );
        wait_until(Duration::from_secs(1), || {
            authority
                .snapshot(&process.key)
                .map(|snapshot| snapshot.pid == 4321)
                .unwrap_or(false)
        });
        assert_eq!(
            lock_unpoisoned(&spawner.starts)[0].1,
            "ActivityManager:procStart"
        );
        assert_eq!(
            authority
                .request_start(
                    process.clone(),
                    1,
                    HostingRecord::new(HostingType::Service, None),
                )
                .unwrap(),
            ProcessStartDisposition::AlreadyRunning { pid: 4321 }
        );
        let mut shared_package = process.clone();
        shared_package.package_name = "example.shared".to_owned();
        shared_package.application_info_flags = ProcessApplicationInfoFlags {
            public: (1 << 23) | 1, private: 0,
        };
        assert_eq!(
            authority
                .request_start(
                    shared_package,
                    2,
                    HostingRecord::new(HostingType::ContentProvider, None),
                )
                .unwrap(),
            ProcessStartDisposition::AlreadyRunning { pid: 4321 }
        );
        assert_eq!(
            authority.snapshot(&process.key).unwrap().package_names,
            vec!["example.package".to_owned(), "example.shared".to_owned()]
        );
        // addPackage must not replace the first ProcessRecord's ApplicationInfo.
        assert_eq!(authority.snapshot(&process.key).unwrap().application_info_flags,
            Some(process.application_info_flags));
        retained.with_fields(|fields| {
            assert_eq!(fields.pid, 4321);
            assert_eq!(fields.application_info_flags, process.application_info_flags);
            assert_eq!(fields.package_names, ["example.package", "example.shared"]);
            // Header composition may re-enter without retaining the Rust storage borrow.
            assert_eq!(retained.record.pid(), fields.pid);
        });
        // Equal String hashes retain ArrayMap insertion order, not lexical name or LRU order.
        let mut bb = process.clone();
        bb.key.process_name = "BB".to_owned();
        let mut aa = process.clone();
        aa.key.process_name = "Aa".to_owned();
        for candidate in [&bb, &aa] {
            authority.request_start(candidate.clone(), 1,
                HostingRecord::new(HostingType::Service, None)).unwrap();
        }
        let shared_thread = test_binder();
        {
            let global = authority.inner.state.lock();
            global.processes.records[&bb.key].thread.set(Some(shared_thread.clone()));
            global.processes.records[&aa.key].thread.set(Some(shared_thread.clone()));
        }
        assert_eq!(authority.find_application_thread_process_for_report(Some(&shared_thread))
            .unwrap().with_fields(|fields| fields.key.process_name.clone()), "BB");
        wait_until(Duration::from_secs(1), || authority.snapshot(&bb.key).unwrap().pid == 4323
            && authority.snapshot(&aa.key).unwrap().pid == 4324);
        authority.remove_process(&bb.key, true);
        authority.remove_process(&aa.key, true);
        authority.remove_process(&process.key, true);
        // A later ProcessRecord using the same key must not substitute for the retained object.
        authority.request_start(process.clone(), 1,
            HostingRecord::new(HostingType::Service, None)).unwrap();
        wait_until(Duration::from_secs(1), || authority.snapshot(&process.key)
            .map_or(false, |snapshot| snapshot.pid == 4322));
        retained.with_fields(|fields| {
            assert_eq!(fields.pid, 4321);
            assert_eq!(fields.package_names, ["example.package", "example.shared"]);
        });
        assert_eq!(authority.snapshot(&process.key).unwrap().package_names, ["example.package"]);
        assert!(authority.find_application_thread_process_for_report(None).is_none());
        drop(retained);
        assert!(retained_weak.upgrade().is_none());
        authority.remove_process(&process.key, true);
        runtime.shutdown();
    }

    #[test]
    fn attach_requires_exact_pid_uid_and_start_sequence_and_cancels_timeout() {
        let runtime = Runtime::new();
        let spawner = ScriptedSpawner::new([Ok(ProcessSpawnResult {
            pid: 4322,
            using_wrapper: true,
        })]);
        let authority = runtime.authority(spawner.clone(), 40);
        let process = spec("example", 10_124);
        let start_seq = match authority
            .request_start(
                process.clone(),
                1,
                HostingRecord::new(HostingType::Broadcast, None),
            )
            .unwrap()
        {
            ProcessStartDisposition::Enqueued { start_seq } => start_seq,
            other => panic!("unexpected disposition {other:?}"),
        };
        wait_until(Duration::from_secs(1), || {
            authority.snapshot_for_pid(4322).is_some()
        });
        let application_thread = test_binder();
        let attached = authority
            .attach_application(4322, 10_124, start_seq, application_thread.clone(), true)
            .unwrap();
        assert!(!attached.process.attached);
        assert!(attached.process.pending_finish_attach);
        assert!(attached.process.using_wrapper);
        assert!(!attached.replaced_attachment);
        assert!(attached.replaced_process.is_none());
        // The private bind carrier still has the exact Binder for generation checks,
        // but original mProcLock-only findAppProcess must not see it before makeActive.
        assert_eq!(attached.process.application_thread.as_ref(), Some(&application_thread));
        assert!(authority.find_application_thread_process_for_report(Some(&application_thread)).is_none());
        assert!(
            authority
                .complete_bind_application(4322, 10_124, start_seq, &application_thread)
                .unwrap()
                .attached
        );
        let published = authority.find_application_thread_process_for_report(Some(&application_thread))
            .expect("makeActive publishes the same original mThread");
        assert_eq!(published.record.get().as_ref(), Some(&application_thread));
        assert!(lock_unpoisoned(&published.record.fields).attaching_thread.is_none());
        assert!(
            !authority
                .finish_attach_application(4322, 10_124, start_seq)
                .unwrap()
                .pending_finish_attach
        );
        thread::sleep(Duration::from_millis(70));
        assert!(lock_unpoisoned(&spawner.kills).is_empty());

        // P0 regression for AMS.UPDATE_TIME_ZONE using this existing real ProcessList fixture:
        // retain the same mThread, exclude mProcLock contenders, but do not hold AMS or a Rust
        // data borrow while invoking the callback. No additional process/queue model is used.
        let mut updated = 0;
        authority.update_time_zones(|thread| {
            assert_eq!(thread, &application_thread);
            updated += 1;
            let contender = authority.clone();
            let key = process.key.clone();
            let (sender, receiver) = mpsc::channel();
            let worker = std::thread::spawn(move || {
                let excluded = contender.inner.lru.process_lock.try_lock().is_none();
                let current = contender.snapshot(&key).unwrap().application_thread;
                sender.send((excluded, current)).unwrap();
            });
            let (excluded, current) = receiver.recv_timeout(Duration::from_secs(1)).unwrap();
            assert!(excluded);
            assert_eq!(current.as_ref(), Some(thread));
            worker.join().unwrap();
            Ok(())
        }).unwrap();
        assert_eq!(updated, 1);
        // The original catch continues after RemoteException, but propagates runtime failures.
        authority.update_time_zones(|_| Err(binder::Status::from(binder::StatusCode::DEAD_OBJECT)))
            .unwrap();
        let failure = authority.update_time_zones(|_| Err(binder::Status::new_exception(
            binder::ExceptionCode::SECURITY, None))).unwrap_err();
        assert_eq!(failure.exception_code(), binder::ExceptionCode::SECURITY);

        let bad = authority.attach_application(9999, 10_124, start_seq, test_binder(), false);
        assert!(matches!(bad, Err(AttachError::MissingProcess { .. })));
        assert_eq!(lock_unpoisoned(&spawner.kills)[0].0, 9999);
        authority.remove_process(&process.key, true);
        runtime.shutdown();
    }

    #[test]
    fn publication_registration_is_owned_by_exact_attachment_generation() {
        let runtime = Runtime::new();
        let spawner = ScriptedSpawner::new([Ok(ProcessSpawnResult {
            pid: 4_334,
            using_wrapper: false,
        })]);
        let authority = runtime.authority(spawner, 1_000);
        let process = spec("provider", 10_134);
        let start_seq = match authority
            .request_start(
                process.clone(),
                1,
                HostingRecord::new(HostingType::ContentProvider, None),
            )
            .unwrap()
        {
            ProcessStartDisposition::Enqueued { start_seq } => start_seq,
            other => panic!("unexpected disposition {other:?}"),
        };
        wait_until(Duration::from_secs(1), || {
            authority.snapshot_for_pid(4_334).is_some()
        });
        let first_thread = test_binder();
        authority
            .attach_application(4_334, 10_134, start_seq, first_thread.clone(), false)
            .unwrap();

        let dropped = Arc::new(AtomicUsize::new(0));
        authority
            .install_content_provider_publication_registration(
                4_334,
                10_134,
                start_seq,
                &first_thread,
                Box::new(PublicationGuardProbe(Arc::clone(&dropped))),
            )
            .unwrap();
        assert!(authority
            .install_content_provider_publication_registration(
                4_334,
                10_134,
                start_seq,
                &first_thread,
                Box::new(PublicationGuardProbe(Arc::clone(&dropped))),
            )
            .is_err());
        assert_eq!(dropped.load(Ordering::Acquire), 1);

        let second_thread = test_binder();
        authority
            .attach_application(4_334, 10_134, start_seq, second_thread.clone(), false)
            .unwrap();
        assert_eq!(dropped.load(Ordering::Acquire), 2);
        assert!(authority.find_application_thread_process_for_report(Some(&first_thread)).is_none());
        assert!(authority.find_application_thread_process_for_report(Some(&second_thread)).is_none());
        // A stale bind failure may not clear/kill the replacement's private attachment.
        assert!(!authority.cleanup_bind_initialization_failure(
            4_334, 10_134, start_seq, &first_thread).unwrap());
        assert!(authority.complete_bind_application(
            4_334, 10_134, start_seq, &second_thread).unwrap().attached);
        assert!(authority.find_application_thread_process_for_report(Some(&second_thread)).is_some());
        authority.remove_process(&process.key, true);
        runtime.shutdown();
    }

    #[test]
    fn unattached_process_is_killed_at_main_handler_timeout() {
        let runtime = Runtime::new();
        let spawner = ScriptedSpawner::new([Ok(ProcessSpawnResult {
            pid: 4323,
            using_wrapper: false,
        })]);
        let authority = runtime.authority(spawner.clone(), 20);
        let process = spec("timeout", 10_125);
        authority
            .request_start(
                process.clone(),
                1,
                HostingRecord::new(HostingType::ContentProvider, None),
            )
            .unwrap();
        wait_until(Duration::from_secs(1), || {
            !lock_unpoisoned(&spawner.kills).is_empty()
        });
        assert_eq!(
            lock_unpoisoned(&spawner.kills)[0],
            (4323, 10_125, "start timeout".to_owned())
        );
        assert!(authority.snapshot(&process.key).is_none());
        assert!(authority.drain_diagnostics().iter().any(|diagnostic| {
            matches!(
                diagnostic,
                ProcessDiagnostic::StartTimedOut { pid: 4323, .. }
            )
        }));
        runtime.shutdown();
    }

    #[test]
    fn attach_can_win_the_async_spawn_result_race_without_killing_the_live_process() {
        let runtime = Runtime::new();
        let (started_sender, started_receiver) = mpsc::channel();
        let (release_sender, release_receiver) = mpsc::channel();
        let spawner = Arc::new(BlockingSpawner {
            started: Mutex::new(Some(started_sender)),
            release: Mutex::new(release_receiver),
            result: ProcessSpawnResult {
                pid: 4324,
                using_wrapper: true,
            },
            kills: Mutex::new(Vec::new()),
        });
        let authority = runtime.authority(spawner.clone(), 1_000);
        let process = spec("early-attach", 10_126);
        let start_seq = match authority
            .request_start(
                process.clone(),
                1,
                HostingRecord::new(HostingType::Service, None),
            )
            .unwrap()
        {
            ProcessStartDisposition::Enqueued { start_seq } => start_seq,
            other => panic!("unexpected disposition {other:?}"),
        };
        started_receiver
            .recv_timeout(Duration::from_secs(1))
            .unwrap();
        let application_thread = test_binder();
        let attached = authority
            .attach_application(4324, 10_126, start_seq, application_thread.clone(), false)
            .unwrap();
        assert_eq!(attached.process.pid, 4324);
        assert!(!attached.process.attached);
        assert!(
            authority
                .complete_bind_application(4324, 10_126, start_seq, &application_thread)
                .unwrap()
                .attached
        );
        release_sender.send(()).unwrap();
        wait_until(Duration::from_secs(1), || {
            authority
                .snapshot(&process.key)
                .map(|snapshot| snapshot.using_wrapper)
                .unwrap_or(false)
        });
        assert!(lock_unpoisoned(&spawner.kills).is_empty());
        authority.remove_process(&process.key, true);
        runtime.shutdown();
    }

    #[test]
    fn wrapper_uses_androids_distinct_extended_attach_timeout() {
        let runtime = Runtime::new();
        let spawner = ScriptedSpawner::new([
            Ok(ProcessSpawnResult {
                pid: 4325,
                using_wrapper: true,
            }),
            Ok(ProcessSpawnResult {
                pid: 4326,
                using_wrapper: false,
            }),
        ]);
        let authority = runtime.authority_with_timeouts(spawner.clone(), 20, 200);
        let wrapped = spec("wrapped", 10_127);
        let wrapped_seq = match authority
            .request_start(
                wrapped.clone(),
                1,
                HostingRecord::new(HostingType::Instrumentation, None),
            )
            .unwrap()
        {
            ProcessStartDisposition::Enqueued { start_seq } => start_seq,
            other => panic!("unexpected disposition {other:?}"),
        };
        wait_until(Duration::from_secs(1), || {
            authority.snapshot_for_pid(4325).is_some()
        });
        thread::sleep(Duration::from_millis(60));
        assert!(lock_unpoisoned(&spawner.kills).is_empty());
        let wrapped_thread = test_binder();
        authority
            .attach_application(4325, 10_127, wrapped_seq, wrapped_thread.clone(), false)
            .unwrap();
        authority
            .complete_bind_application(4325, 10_127, wrapped_seq, &wrapped_thread)
            .unwrap();

        let normal = spec("normal", 10_128);
        authority
            .request_start(normal, 1, HostingRecord::new(HostingType::Service, None))
            .unwrap();
        wait_until(Duration::from_secs(1), || {
            lock_unpoisoned(&spawner.kills)
                .iter()
                .any(|(pid, _, reason)| *pid == 4326 && reason == "start timeout")
        });
        authority.remove_process(&wrapped.key, true);
        runtime.shutdown();
    }

    #[test]
    fn spawned_pid_collision_replaces_stale_record_instead_of_killing_new_process() {
        let runtime = Runtime::new();
        let spawner = ScriptedSpawner::new([
            Ok(ProcessSpawnResult {
                pid: 4327,
                using_wrapper: false,
            }),
            Ok(ProcessSpawnResult {
                pid: 4327,
                using_wrapper: false,
            }),
        ]);
        let authority = runtime.authority(spawner.clone(), 1_000);
        let stale = spec("stale", 10_129);
        let stale_seq = match authority
            .request_start(
                stale.clone(),
                1,
                HostingRecord::new(HostingType::Service, None),
            )
            .unwrap()
        {
            ProcessStartDisposition::Enqueued { start_seq } => start_seq,
            other => panic!("unexpected disposition {other:?}"),
        };
        wait_until(Duration::from_secs(1), || {
            authority.snapshot_for_pid(4327).is_some()
        });
        let stale_thread = test_binder();
        authority
            .attach_application(4327, 10_129, stale_seq, stale_thread.clone(), false)
            .unwrap();
        authority
            .complete_bind_application(4327, 10_129, stale_seq, &stale_thread)
            .unwrap();
        authority
            .finish_attach_application(4327, 10_129, stale_seq)
            .unwrap();

        let replacement = spec("replacement", 10_130);
        authority
            .request_start(
                replacement.clone(),
                1,
                HostingRecord::new(HostingType::Broadcast, None),
            )
            .unwrap();
        wait_until(Duration::from_secs(1), || {
            authority
                .snapshot_for_pid(4327)
                .map(|snapshot| snapshot.key == replacement.key)
                .unwrap_or(false)
        });
        // cleanUpApplicationRecord(replacingPid=true) intentionally retains the
        // old name entry. Only its PID/thread is inactive; the new PID belongs
        // to the replacement app and must not be killed or removed by that tail.
        let old = authority.snapshot(&stale.key).unwrap();
        assert_eq!(old.pid, 0);
        assert!(old.application_thread.is_none());
        assert!(lock_unpoisoned(&spawner.kills).is_empty());
        let mut diagnostics = Vec::new();
        wait_until(Duration::from_secs(1), || {
            diagnostics.extend(authority.drain_diagnostics());
            diagnostics.iter().any(|diagnostic| {
                matches!(
                    diagnostic,
                    ProcessDiagnostic::PidCollisionReplaced {
                        key,
                        occupied_by,
                        pid: 4327,
                    } if key == &replacement.key && occupied_by == &stale.key
                )
            })
        });
        authority.remove_process(&replacement.key, true);
        authority.remove_process(&stale.key, false);
        runtime.shutdown();
    }

    #[test]
    fn persistent_death_retains_record_and_restarts_only_after_cleanup_gate() {
        let runtime = Runtime::new();
        let spawner = ScriptedSpawner::new([
            Ok(ProcessSpawnResult {
                pid: 4328,
                using_wrapper: false,
            }),
            Ok(ProcessSpawnResult {
                pid: 4329,
                using_wrapper: false,
            }),
        ]);
        let authority = runtime.authority(spawner.clone(), 1_000);
        let mut persistent = spec("persistent", 10_131);
        persistent.persistent = true;
        let start_seq = match authority
            .request_start(
                persistent.clone(),
                1,
                HostingRecord::new(HostingType::AddedApplication, None),
            )
            .unwrap()
        {
            ProcessStartDisposition::Enqueued { start_seq } => start_seq,
            other => panic!("unexpected disposition {other:?}"),
        };
        wait_until(Duration::from_secs(1), || {
            authority.snapshot_for_pid(4328).is_some()
        });
        let application_thread = test_binder();
        authority
            .attach_application(4328, 10_131, start_seq, application_thread.clone(), false)
            .unwrap();
        authority
            .complete_bind_application(4328, 10_131, start_seq, &application_thread)
            .unwrap();
        authority
            .finish_attach_application(4328, 10_131, start_seq)
            .unwrap();

        let death = authority.note_process_died(4328).unwrap().unwrap();
        assert_eq!(death.dead_process.pid, 4328);
        assert!(death.persistent_restart_required);
        // API-34 cleanUpApplicationRecordLocked completes all component cleanup before it
        // automatically calls startProcessLocked(HOSTING_TYPE_RESTART). A second cleanup-gate
        // request must therefore be idempotent while that start is pending or already running.
        assert!(authority
            .restart_persistent_process(&persistent.key)
            .unwrap()
            .is_none());
        wait_until(Duration::from_secs(1), || {
            authority.snapshot_for_pid(4329).is_some()
        });
        assert_eq!(lock_unpoisoned(&spawner.starts).len(), 2);
        let restarted = authority.snapshot(&persistent.key).unwrap();
        assert_eq!(restarted.hosting.hosting_type, HostingType::Restart);
        assert_eq!(restarted.hosting.name.as_deref(), Some("persistent"));
        authority.remove_process(&persistent.key, true);
        runtime.shutdown();
    }

    #[test]
    fn sdk_sandbox_kill_snapshots_exact_generation_before_removal() {
        let runtime = Runtime::new();
        let spawner = ScriptedSpawner::new([Ok(ProcessSpawnResult {
            pid: 4_330,
            using_wrapper: false,
        })]);
        let authority = runtime.authority(spawner, 1_000);
        let exit_info = Arc::new(RecordingAppExitInfoSink::default());
        let sink: Arc<dyn AppExitInfoSink> = exit_info.clone();
        authority.attach_app_exit_info_sink(sink).unwrap();

        let mut sandbox = spec("sdk-sandbox", 20_123);
        sandbox.package_uid = 10_123;
        sandbox.sdk_sandbox = true;
        let start_seq = match authority
            .request_start(
                sandbox.clone(),
                1,
                HostingRecord::new(HostingType::Service, Some("sdk sandbox".to_owned())),
            )
            .unwrap()
        {
            ProcessStartDisposition::Enqueued { start_seq } => start_seq,
            other => panic!("unexpected disposition {other:?}"),
        };
        wait_until(Duration::from_secs(1), || {
            authority.snapshot_for_pid(4_330).is_some()
        });

        let removed = authority.remove_process(&sandbox.key, true).unwrap();
        assert_eq!(removed.start_seq, start_seq);
        let kills = lock_unpoisoned(&exit_info.kills);
        assert_eq!(kills.len(), 1);
        assert_eq!(kills[0].pid, 4_330);
        assert_eq!(kills[0].real_uid, 20_123);
        assert_eq!(kills[0].package_uid, 10_123);
        assert_eq!(kills[0].start_seq, start_seq);
        assert_eq!(kills[0].package_list, ["example.package"]);
        assert_eq!(kills[0].description.as_deref(), Some("remove process".to_utf16_vec().as_slice()));
        drop(kills);
        runtime.shutdown();
    }
}

#[cfg(target_os="android")]
impl ProcessListAuthority {
    /// Original PID lookup; the returned Record/WPC is promoted at this same
    /// owner while the PID row remains rooted, independently of mProcessNames.
    pub fn input_anr_record(&self,pid:i32,acquired:impl FnOnce())
        -> Result<Option<ProcessAnrReference>,CallbackFailure> {
        self.inner.pids.with_input_anr_record(pid,acquired,|record|
            record.map(|record|ProcessRecordReportReference{record}.anr_reference()).transpose())
    }
}
