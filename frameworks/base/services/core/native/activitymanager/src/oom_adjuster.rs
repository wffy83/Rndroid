// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/am/OomAdjuster.java
// Copyright (C) 2019 The Android Open Source Project

//! Android 14 OomAdjuster core for process, broadcast and service lifecycle state.
//!
//! The authority computes while holding AMS's shared state lock, then performs LMKD,
//! process-group and application-thread calls after releasing that lock. D04 activities, D05
//! providers and D06 job/power facts enter through their own owners as those domains land; this
//! module does not manufacture substitute authority for them.

#![allow(missing_docs)]

#[cfg(native_services_image)]
use crate::native_power as power_manager_internal;
#[cfg(not(native_services_image))]
use crate::native_power_manager_internal_client as power_manager_internal;
use super::broadcast::BroadcastOomAdjusterSource;
use super::app_profiler::AppProfiler;
use super::oom_adj_profiler::OomAdjProfiler;
use super::process::{
    BackupRecordPublication, BackupRecordRequest, BackupRecordSnapshot, BackupRecordUnbind,
    ContentProviderOomFacts, HostingRecord, ProcessDeathPhase, ProcessDeathResult, ProcessKey, ProcessLifecycleHooks,
    ProcessLifecyclePostAction, ProcessListAuthority, ProcessListState, ProcessSnapshot,
    ProcessStartError, ProcessStartSpec, ProcessStateSnapshot, BACKUP_APP_ADJ, CACHED_APP_MAX_ADJ,
    ProcessTopAppReference, ProcessServiceReference, ProcessActivityOomAdjustment,
    ProcessComputeOomAdjCallback, SYSTEM_ADJ, INVALID_ADJ,
    CACHED_APP_MIN_ADJ, FOREGROUND_APP_ADJ, PERCEPTIBLE_APP_ADJ, PERCEPTIBLE_LOW_APP_ADJ,
    PERCEPTIBLE_MEDIUM_APP_ADJ, PERSISTENT_PROC_ADJ, PERSISTENT_SERVICE_ADJ, PREVIOUS_APP_ADJ,
    PROCESS_STATE_BOUND_FOREGROUND_SERVICE, PROCESS_STATE_BOUND_TOP, PROCESS_STATE_CACHED_ACTIVITY,
    PROCESS_STATE_CACHED_ACTIVITY_CLIENT, PROCESS_STATE_CACHED_EMPTY, PROCESS_STATE_CACHED_RECENT,
    PROCESS_STATE_FOREGROUND_SERVICE, PROCESS_STATE_IMPORTANT_FOREGROUND,
    PROCESS_STATE_HOME, PROCESS_STATE_LAST_ACTIVITY, PROCESS_STATE_NONEXISTENT, PROCESS_STATE_PERSISTENT,
    PROCESS_STATE_PERSISTENT_UI, PROCESS_STATE_RECEIVER, PROCESS_STATE_SERVICE, PROCESS_STATE_TOP,
    PROCESS_STATE_TRANSIENT_BACKGROUND, SCHED_GROUP_BACKGROUND, SCHED_GROUP_DEFAULT,
    SCHED_GROUP_TOP_APP, SERVICE_ADJ, UNKNOWN_ADJ, VISIBLE_APP_ADJ,
};
use super::services::{
    ServiceOomAdjusterSource, ServiceOomFacts, BIND_ABOVE_CLIENT, BIND_ALLOW_OOM_MANAGEMENT,
    BIND_ALMOST_PERCEPTIBLE, BIND_BYPASS_POWER_NETWORK_RESTRICTIONS,
    BIND_BYPASS_USER_NETWORK_RESTRICTIONS, BIND_FOREGROUND_SERVICE, BIND_IMPORTANT,
    BIND_IMPORTANT_BACKGROUND, BIND_INCLUDE_CAPABILITIES, BIND_NOT_FOREGROUND,
    BIND_NOT_PERCEPTIBLE, BIND_NOT_VISIBLE, BIND_SCHEDULE_LIKE_TOP_APP,
    BIND_SHOWING_UI, BIND_TREAT_LIKE_VISIBLE_FOREGROUND_SERVICE, BIND_WAIVE_PRIORITY,
    BIND_TREAT_LIKE_ACTIVITY, BIND_ADJUST_WITH_ACTIVITY, BIND_FOREGROUND_SERVICE_WHILE_AWAKE,
    FOREGROUND_SERVICE_TYPE_CAMERA, FOREGROUND_SERVICE_TYPE_LOCATION,
    FOREGROUND_SERVICE_TYPE_MICROPHONE,
};
use super::state::{ActivityManagerState, SharedActivityManagerState};
use super::uid_observer::{
    UidRecordHandle, UidState, UidStateAuthority, CHANGE_CACHED, CHANGE_CAPABILITY, CHANGE_PROCADJ,
    CHANGE_PROCSTATE, CHANGE_UNCACHED, CHANGE_ACTIVE, CHANGE_IDLE,
};
use binder::SpIBinder;
use native_framework::native_handler_runtime::uptime_millis;
use native_framework::native_handler_runtime::CallbackFailure;
use std::cmp::Ordering as Comparison;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub const PROCESS_CAPABILITY_NONE: i32 = 0;
pub const PROCESS_CAPABILITY_FOREGROUND_LOCATION: i32 = 1 << 0;
pub const PROCESS_CAPABILITY_FOREGROUND_CAMERA: i32 = 1 << 1;
pub const PROCESS_CAPABILITY_FOREGROUND_MICROPHONE: i32 = 1 << 2;
pub const PROCESS_CAPABILITY_POWER_RESTRICTED_NETWORK: i32 = 1 << 3;
pub const PROCESS_CAPABILITY_BFSL: i32 = 1 << 4;
pub const PROCESS_CAPABILITY_USER_RESTRICTED_NETWORK: i32 = 1 << 5;
pub const PROCESS_CAPABILITY_ALL: i32 = (1 << 6) - 1;

const CAMERA_MICROPHONE_CAPABILITY_CHANGE_ID: i64 = 136_219_221;
const PROCESS_CAPABILITY_CHANGE_ID: i64 = 136_274_596;
const DEFAULT_MAX_SERVICE_INACTIVITY_MILLIS: u64 = 30 * 60_000;
const CACHED_APP_IMPORTANCE_LEVELS: i32 = 5;
const CACHED_ADJ_NUM_SLOTS: usize =
    (((CACHED_APP_MAX_ADJ - CACHED_APP_MIN_ADJ + 1) >> 1) / CACHED_APP_IMPORTANCE_LEVELS) as usize;
const DEFAULT_MAX_EMPTY_TIME_MILLIS: u64 = 1_000 * 60 * 60 * 1_000;
const VISIBLE_APP_LAYER_MAX: i32 = 99;

// Original AMS.scheduleAsFifoPriority. Both OOM consumers belong to this
// original AMS runtime; Binder ingress neither owns nor reimplements this policy.
#[cfg(target_os = "android")]
fn schedule_as_fifo_priority(tid: i32, suppress_logs: bool) -> Result<bool, CallbackFailure> {
    let failure = match native_framework::native_process_priority::set_thread_scheduler(
        tid, 1 | 0x4000_0000, 1) {
        Ok(()) => return Ok(true),
        Err(error) => unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) },
    };
    let message = match native_framework::native_throwable_sdk::catch_membership(&failure) {
        Some(native_framework::native_throwable_sdk::CatchMembership::IllegalArgument) =>
            "Failed to set scheduling policy, thread does not exist:\n",
        Some(native_framework::native_throwable_sdk::CatchMembership::Security) =>
            "Failed to set scheduling policy, not allowed:\n",
        _ => return Err(failure),
    };
    if !suppress_logs {
        native_framework::native_log_output::warning_record(3, "ActivityManager",
            &format!("{message}{failure}"));
    }
    Ok(false)
}

// Original ActivityManager.procStateToString, used by ProcessList.makeProcStateString.
fn proc_state_name(state: i32) -> &'static str {
    native_framework::native_activity_manager_framework::proc_state_to_string(state)
}

/// Original OomAdjuster.oomAdjReasonToString; this is a trace label, not new policy.
fn oom_reason_name(reason: i32) -> &'static str {
    match reason {
        0 => "updateOomAdj_meh",
        1 => "updateOomAdj_activityChange",
        2 => "updateOomAdj_finishReceiver",
        3 => "updateOomAdj_startReceiver",
        4 => "updateOomAdj_bindService",
        5 => "updateOomAdj_unbindService",
        6 => "updateOomAdj_startService",
        7 => "updateOomAdj_getProvider",
        8 => "updateOomAdj_removeProvider",
        9 => "updateOomAdj_uiVisibility",
        10 => "updateOomAdj_allowlistChange",
        11 => "updateOomAdj_processBegin",
        12 => "updateOomAdj_processEnd",
        13 => "updateOomAdj_shortFgs",
        14 => "updateOomAdj_systemInit",
        15 => "updateOomAdj_backup",
        16 => "updateOomAdj_shell",
        17 => "updateOomAdj_removeTask",
        18 => "updateOomAdj_uidIdle",
        19 => "updateOomAdj_stopService",
        20 => "updateOomAdj_executingService",
        21 => "updateOomAdj_restrictionChange",
        22 => "updateOomAdj_componentDisabled",
        _ => "_unknown",
    }
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub trait OomAdjusterKernelSource: Send + Sync + 'static {
    fn set_oom_adj(&self, pid: i32, uid: u32, adjustment: i32) -> Result<(), String>;

    /// Enqueues the potentially expensive process-group operation on OomAdjuster's Handler.
    fn schedule_process_group(
        &self,
        pid: i32,
        process_name: &str,
        scheduling_group: i32,
    ) -> Result<(), String>;

    fn schedule_process_group_for_oom(&self, pid: i32, process_name: &str,
        scheduling_group: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.schedule_process_group(pid, process_name, scheduling_group)
            .map_err(|message| native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other, message)))
    }
}

pub trait OomAdjusterApplicationThreadSource: Send + Sync + 'static {
    fn set_process_state(
        &self,
        application_thread: &SpIBinder,
        process_state: i32,
    ) -> Result<(), String>;

    /// applyOomAdjLSP catches RemoteException only. Keep the original Binder status
    /// until that catch instead of turning every local exception into a log string.
    fn set_process_state_for_oom(&self, application_thread: &SpIBinder,
        process_state: i32) -> binder::Result<()>;

    /// API-34 `IApplicationThread.scheduleLowMemory`, dispatched after AMS releases its lock.
    fn schedule_low_memory(&self, application_thread: &SpIBinder) -> Result<(), String>;

    /// API-34 `IApplicationThread.scheduleTrimMemory`; modern AppProfiler invokes this while
    /// retaining the original AMS/process monitors during its LRU sweep.
    fn schedule_trim_memory(
        &self,
        application_thread: &SpIBinder,
        level: i32,
    ) -> binder::Result<()>;
}

/// UserController's boot/unlock timestamp consumed by Android's cached-process kill gate.
pub trait OomAdjusterProcessLimitSource: Send + Sync + 'static {
    fn last_user_unlocking_uptime_millis(&self) -> u64;
}

/// D06 ProcessStats projection for `ContentProviderConnection.trackProcState`.
/// Association identity/lifetime remains in ProcessStats; OomAdjuster supplies only the exact
/// ProcessRecord generations and the adjustment sequence produced by its canonical traversal.
pub trait OomAdjusterContentProviderAssociationSource: Send + Sync + 'static {
    /// Tracks the client-derived state for one exact provider association generation.
    fn track_content_provider_process_state(
        &self,
        client: &ProcessSnapshot,
        provider: &ProcessSnapshot,
        process_state: i32,
        adjustment_sequence: i64,
    );
}

/// AMS `ActivityManagerConstants` projection consumed by provider OOM retention. D06 delivers
/// DeviceConfig changes into that canonical owner; OomAdjuster never owns a second setting.
pub trait OomAdjusterContentProviderPolicySource: Send + Sync + 'static {
    /// Returns the live API-34 provider-retention duration.
    fn content_provider_retain_time_millis(&self) -> i64;
    /// ActivityManagerConstants.CUR_MAX_CACHED_PROCESSES at the trim traversal.
    fn cur_max_cached_processes(&self) -> i32;
    /// ActivityManagerConstants.CUR_MAX_EMPTY_PROCESSES at the trim traversal.
    fn cur_max_empty_processes(&self) -> i32;
    /// ActivityManagerConstants.CUR_TRIM_EMPTY_PROCESSES at the age-kill check.
    fn cur_trim_empty_processes(&self) -> i32;
    /// AppProfiler's live fallback threshold, read at the original decision point.
    fn cur_trim_cached_processes(&self) -> i32;
    /// AppProfiler's live modern/legacy trim selection.
    fn use_modern_trim(&self) -> bool;
    /// Original live OOMADJ_UPDATE_QUICK from this AMS's ActivityManagerConstants.
    fn oomadj_update_quick(&self) -> bool;
    /// Original mMaxEmptyTimeMillis, updated by the same namespace listener.
    fn max_empty_time_millis(&self) -> i64;
    /// Original cached-adj algorithm gate; a missing live override uses its real default.
    fn use_tiered_cached_adj(&self) -> bool;
    /// Original live tier decay, read only by the selected tiered branch.
    fn tiered_cached_adj_decay_time_millis(&self) -> i64;
    /// Original live network-rule synchronization timeout, including the <= 0 disable gate.
    fn network_access_timeout_millis(&self) -> i64;
    fn top_to_fgs_grace_duration_millis(&self) -> i64;
    fn top_to_almost_perceptible_grace_duration_millis(&self) -> i64;
    fn service_bind_almost_perceptible_timeout_millis(&self) -> i64;
    fn max_service_inactivity_millis(&self) -> i64;
    fn max_previous_time_millis(&self) -> i64;
    fn service_usage_interaction_time_millis(&self, post_s: bool) -> i64;
    fn usage_stats_interaction_interval_millis(&self, post_s: bool) -> i64;
    /// Original boot-time kill suppression, not an OomAdjuster-local default.
    fn no_kill_cached_processes_until_boot_completed(&self) -> bool;
    /// Original live post-unlock holdoff, added with Java long wraparound.
    fn no_kill_cached_processes_post_boot_completed_duration_millis(&self) -> i64;
    fn kill_bg_restricted_cached_idle(&self) -> bool;
    fn kill_bg_restricted_cached_idle_settle_time_millis(&self) -> i64;
    fn background_settle_time_millis(&self) -> i64;
    fn proactive_kills_enabled(&self) -> bool;
    fn low_swap_threshold_percent(&self) -> f32;
}

/// Original AMS.getTopApp, including its same BatteryStats TOP event side effects.
pub trait OomAdjusterActivitySource: Send + Sync + 'static {
    /// Original AMS field, allocated false before the later Settings/lifecycle attachment.
    fn always_finish_activities(&self) -> bool;
    /// The original nullable AMS field, including its live setUsageStatsManager assignment.
    fn get_usage_stats_service(&self) -> Option<crate::native_usage_stats_internal_client::UsageStatsInternal>;
    /// The original mOwner ProcessRecord paired with the same escaped WPC root.
    fn get_top_app(&self) -> Result<Option<ProcessTopAppReference>,
        native_framework::native_handler_runtime::CallbackFailure>;
    /// Original ATMS LocalService reads, performed at the computeOomAdj decision point.
    fn get_top_process_state(&self) -> Result<i32,
        native_framework::native_handler_runtime::CallbackFailure>;
    fn use_top_sched_group_for_top_process(&self) -> Result<bool,
        native_framework::native_handler_runtime::CallbackFailure>;
    /// Original ATM mirror before observer enqueue and BatteryStats/AppOps effects.
    fn on_uid_process_state_changed(&self, uid: i32, state: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    /// AMS.enqueueUidChangeLocked's direct Power suffix uses AMS's own current field.
    fn on_uid_change_enqueued(&self, uid: i32, state: i32, change: u32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    fn is_network_restricted_for_uid(&self, uid: i32) -> bool;
    fn notify_application_network_block(&self, thread: &SpIBinder, sequence: i64)
        -> binder::Result<()>;
    /// Original same AMS MainHandler IDLE_UIDS_MSG gate and enqueue.
    fn schedule_idle_uids(&self, delay_millis: i64, check_queued: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    /// Original ActiveServices consumers, on the same service maps and retained UID.
    fn foreground_service_uid_state_changed(&self, uid: &UidRecordHandle)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    fn stop_uid_services_in_background(&self, uid: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    /// Original AMS.onProcessFreezableChangedLocked -> same modern BroadcastQueue.
    fn on_process_freezable_changed(&self, process: &super::process::ProcessRecordReportReference)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    fn stop_all_foreground_services(&self, uid: i32, package: &str)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum OomAdjusterDiagnostic {
    SetOomAdjFailed {
        pid: i32,
        adjustment: i32,
        message: String,
    },
    SetProcessGroupFailed {
        pid: i32,
        scheduling_group: i32,
        message: String,
    },
    SetProcessStateFailed {
        pid: i32,
        process_state: i32,
        message: String,
    },
    UidPublicationFailed {
        uid: i32,
        message: String,
    },
}

#[derive(Clone)]
struct ComputedProcessState {
    raw_adj: i32,
    adj: i32,
    proc_state: i32,
    capability: i32,
    scheduling_group: i32,
    cached: bool,
    empty: bool,
    has_started_services: bool,
    bound_by_non_bg_restricted_app: bool,
    adj_type: &'static str,
}

// Original ComputeOomAdjWindowCallback is synchronous and never escapes its WM call.
// Keep the working scalars in that invocation, while all side effects target the one
// retained ProcessRecord.mState. No field guard is held across the WPC callback.
struct ComputeOomAdjWindowCallback<'a> {
    process: &'a ProcessServiceReference,
    value: ProcessActivityOomAdjustment,
    process_state_cur_top: i32,
}

// The local scalars carried from computeOomAdjLSP's ordered base predicates to its
// service/provider/finalization suffix. This is one invocation, not stored graph state.
#[cfg(target_os = "android")]
struct AttachedRecordCalculation {
    value: ProcessActivityOomAdjustment,
    capability: i32,
    capability_from_fgs: i32,
    bound_by_non_bg_restricted: bool,
    schedule_like_top_app: bool,
    cached_adj: i32,
    previous_adj: i32,
    previous_proc_state: i32,
    previous_capability: i32,
}

impl ProcessComputeOomAdjCallback for ComputeOomAdjWindowCallback<'_> {
    fn on_visible_activity(&mut self) {
        if self.value.adj > VISIBLE_APP_ADJ {
            self.value.adj = VISIBLE_APP_ADJ;
            self.process.set_activity_oom_adj_type("vis-activity");
        }
        if self.value.proc_state > self.process_state_cur_top {
            self.value.proc_state = self.process_state_cur_top;
            self.process.set_activity_oom_adj_type("vis-activity");
        }
        self.value.scheduling_group = self.value.scheduling_group.max(SCHED_GROUP_DEFAULT);
        self.process.mark_activity_oom_non_cached();
        self.value.foreground_activities = true;
        self.value.visible_activities = true;
    }

    fn on_paused_activity(&mut self) {
        if self.value.adj > PERCEPTIBLE_APP_ADJ {
            self.value.adj = PERCEPTIBLE_APP_ADJ;
            self.process.set_activity_oom_adj_type("pause-activity");
        }
        if self.value.proc_state > self.process_state_cur_top {
            self.value.proc_state = self.process_state_cur_top;
            self.process.set_activity_oom_adj_type("pause-activity");
        }
        self.value.scheduling_group = self.value.scheduling_group.max(SCHED_GROUP_DEFAULT);
        self.process.mark_activity_oom_non_cached();
        self.value.foreground_activities = true;
        self.value.visible_activities = false;
    }

    fn on_stopping_activity(&mut self, finishing: bool) {
        if self.value.adj > PERCEPTIBLE_APP_ADJ {
            self.value.adj = PERCEPTIBLE_APP_ADJ;
            self.process.set_activity_oom_adj_type("stop-activity");
        }
        if !finishing && self.value.proc_state > PROCESS_STATE_LAST_ACTIVITY {
            self.value.proc_state = PROCESS_STATE_LAST_ACTIVITY;
            self.process.set_activity_oom_adj_type("stop-activity");
        }
        self.process.mark_activity_oom_non_cached();
        self.value.foreground_activities = true;
        self.value.visible_activities = false;
    }

    fn on_other_activity(&mut self) {
        if self.value.proc_state > PROCESS_STATE_CACHED_ACTIVITY {
            self.value.proc_state = PROCESS_STATE_CACHED_ACTIVITY;
            self.process.set_activity_oom_adj_type("cch-act");
        }
        self.value.visible_activities = false;
    }
}

impl ComputedProcessState {
    fn cached_empty() -> Self {
        Self {
            // Android computes cached processes with UNKNOWN_ADJ, then assigns the final
            // cached/empty ladder in LRU order after the dependency graph is complete.
            raw_adj: UNKNOWN_ADJ,
            adj: UNKNOWN_ADJ,
            proc_state: PROCESS_STATE_CACHED_EMPTY,
            capability: PROCESS_CAPABILITY_NONE,
            scheduling_group: SCHED_GROUP_BACKGROUND,
            cached: true,
            empty: true,
            has_started_services: false,
            bound_by_non_bg_restricted_app: false,
            adj_type: "cch-empty",
        }
    }
}

struct ApplyAction {
    process: ProcessSnapshot,
    computed: ComputedProcessState,
    kill_reason: Option<String>,
}

#[derive(Default)]
struct UpdateState {
    ongoing: bool,
    pending: bool,
    // Original mPendingProcessSet retains the actual target ProcessRecords. Keys
    // cannot stand in for this identity when the same name is removed/replaced.
    #[cfg(target_os = "android")]
    pending_processes: Vec<ProcessServiceReference>,
}

#[derive(Clone, Copy, Default)]
struct CachedAdjCounts {
    non_cached: usize,
    cached_hidden: usize,
}

#[derive(Default)]
struct ServiceAdjCounts {
    service_processes: i32,
    new_service_processes: i32,
    new_a_service_processes: i32,
}

// A reached positive dependency remains explicitly unimplemented; this is a Native wiring
// failure, not an Android Throwable or a successful replacement for its original effect.
#[cfg(target_os = "android")]
#[derive(Debug)]
struct OomAdjUnpairedBranch(&'static str);
#[cfg(target_os = "android")]
impl std::fmt::Display for OomAdjUnpairedBranch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.0)
    }
}
#[cfg(target_os = "android")]
impl std::error::Error for OomAdjUnpairedBranch {}

/// Values produced by updateAndTrimProcessLSP's reverse LRU traversal. These are distinct from
/// the cached-adj placement counts: empty processes killed for age are not counted as numEmpty,
/// while cached processes killed for excess still contributed to numCached before their kill.
// The retained Host snapshot pass reads this DTO. Android's original full traversal instead
// passes its live counters directly to AppProfiler; do not add an Android snapshot consumer.
#[cfg_attr(target_os = "android", allow(dead_code))]
#[derive(Clone, Copy, Default)]
struct LowMemProcessCounts {
    cached: usize,
    empty: usize,
    trimming: usize,
}

struct OomAdjusterInner {
    processes: ProcessListAuthority,
    app_profiler: Arc<AppProfiler>,
    oom_adj_profiler: Arc<OomAdjProfiler>,
    uid_state: Arc<UidStateAuthority>,
    kernel: Arc<dyn OomAdjusterKernelSource>,
    application_threads: Arc<dyn OomAdjusterApplicationThreadSource>,
    // OomAdjuster captures LocalServices once in its constructor, independently
    // of AMS's later initPowerManagement assignment. A real null remains null.
    #[cfg(target_os = "android")]
    local_power_manager: Option<power_manager_internal::PowerManagerInternal>,
    #[cfg(target_os = "android")]
    cache_oom_ranker: Arc<super::cache_oom_ranker::CacheOomRanker>,
    #[cfg(target_os = "android")]
    cached_app_optimizer: Arc<super::cached_app_optimizer::CachedAppOptimizer>,
    #[cfg(target_os = "android")]
    am_handler: native_framework::native_handler_runtime::Handler,
    process_limit_source: Mutex<Option<Arc<dyn OomAdjusterProcessLimitSource>>>,
    content_provider_associations:
        Mutex<Option<Arc<dyn OomAdjusterContentProviderAssociationSource>>>,
    content_provider_policy: Arc<dyn OomAdjusterContentProviderPolicySource>,
    activity_source: Mutex<Option<Weak<dyn OomAdjusterActivitySource>>>,
    updates: Mutex<UpdateState>,
    cached_adj_counts: Mutex<CachedAdjCounts>,
    service_adj_counts: Mutex<ServiceAdjCounts>,
    // Original OomAdjuster trim traversal state, under the same AMS/mProcLock.
    next_no_kill_debug_message_time: AtomicI64,
    last_free_swap_percent: Mutex<f64>,
    adjustment_sequence: AtomicI64,
    // Original mProcessesInCycle retains the actual records participating in this
    // invocation. It is not a process-key approximation of the recursive graph.
    #[cfg(target_os = "android")]
    processes_in_cycle: Mutex<Vec<ProcessServiceReference>>,
    diagnostics: Mutex<Vec<OomAdjusterDiagnostic>>,
}

// Java updateOomAdjLSP clears mOomAdjUpdateOngoing in finally. A local Binder exception
// currently escapes this Native callback boundary as a retained CallbackFailure panic;
// this guard prevents a second OOM update from permanently observing a stale ongoing bit.
struct OomUpdateInFlight<'a>(&'a Mutex<UpdateState>);
impl Drop for OomUpdateInFlight<'_> {
    fn drop(&mut self) {
        lock_unpoisoned(self.0).ongoing = false;
    }
}

#[derive(Clone)]
pub struct OomAdjusterAuthority {
    inner: Arc<OomAdjusterInner>,
}

struct OomAdjusterProcessLifecycleHooks {
    inner: Weak<OomAdjusterInner>,
}

impl OomAdjusterAuthority {
    // Original AMS constructor supplies these distinct owners; do not bundle their state.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        processes: ProcessListAuthority,
        app_profiler: Arc<AppProfiler>,
        oom_adj_profiler: Arc<OomAdjProfiler>,
        uid_state: Arc<UidStateAuthority>,
        kernel: Arc<dyn OomAdjusterKernelSource>,
        application_threads: Arc<dyn OomAdjusterApplicationThreadSource>,
        content_provider_policy: Arc<dyn OomAdjusterContentProviderPolicySource>,
        #[cfg(target_os = "android")] am_handler: &native_framework::native_handler_runtime::Handler,
    ) -> Self {
        let inner = Arc::new(OomAdjusterInner {
            processes: processes.clone(),
            app_profiler,
            oom_adj_profiler,
            uid_state,
            kernel,
            application_threads: application_threads.clone(),
            #[cfg(target_os = "android")]
            local_power_manager: power_manager_internal::PowerManagerInternal::get(),
            #[cfg(target_os = "android")]
            cache_oom_ranker: super::cache_oom_ranker::CacheOomRanker::new(
                Arc::new(super::cache_oom_ranker::NativeProcessDependencies)),
            #[cfg(target_os = "android")]
            cached_app_optimizer: super::cached_app_optimizer::CachedAppOptimizer::new(
                processes.clone(), am_handler, application_threads, content_provider_policy.clone()),
            #[cfg(target_os = "android")]
            am_handler: am_handler.clone(),
            process_limit_source: Mutex::new(None),
            content_provider_associations: Mutex::new(None),
            content_provider_policy,
            activity_source: Mutex::new(None),
            updates: Mutex::new(UpdateState::default()),
            cached_adj_counts: Mutex::new(CachedAdjCounts::default()),
            service_adj_counts: Mutex::new(ServiceAdjCounts::default()),
            next_no_kill_debug_message_time: AtomicI64::new(0),
            last_free_swap_percent: Mutex::new(1.0),
            adjustment_sequence: AtomicI64::new(0),
            #[cfg(target_os = "android")]
            processes_in_cycle: Mutex::new(Vec::new()),
            diagnostics: Mutex::new(Vec::new()),
        });
        processes.install_lifecycle_hooks(Arc::new(OomAdjusterProcessLifecycleHooks {
            inner: Arc::downgrade(&inner),
        }));
        Self { inner }
    }

    pub fn attach_process_limit_source(
        &self,
        source: Arc<dyn OomAdjusterProcessLimitSource>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.process_limit_source);
        if slot.is_some() {
            return Err("OomAdjuster process-limit source is already attached".to_owned());
        }
        *slot = Some(source);
        Ok(())
    }

    /// The original AMS LocalService installs its same fields, not a second activity owner.
    /// The inward binding avoids LocalService -> OomAdjuster -> LocalService membership cycles.
    pub fn attach_activity_source(&self, source: Weak<dyn OomAdjusterActivitySource>) {
        #[cfg(target_os = "android")]
        self.inner.cached_app_optimizer.attach_activity_source(source.clone());
        let previous = lock_unpoisoned(&self.inner.activity_source).replace(source);
        assert!(previous.is_none(), "AMS OomAdjuster activity source already attached");
    }

    /// Original immediate pending-top workaround takes only the optimizer freezer monitor.
    #[cfg(target_os = "android")]
    pub fn unfreeze_process_for_pending_top(&self, pid: i32, reason: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.inner.cached_app_optimizer.unfreeze_process(pid, reason)
    }

    /// ContentProviderHelper.installSystemProviders' original initSettings order.
    #[cfg(target_os = "android")]
    pub fn init_settings(&self, config: &native_device_config_system_server::SystemServerDeviceConfig,
        executor: native_framework::native_handler_runtime::HandlerExecutor,
        settings: crate::native_activity_manager_runtime::NativeActivityManagerSettingsClient,
        content: Arc<dyn native_framework::native_content_runtime::ContentObserverServiceEndpoint>,
        target_sdk: i32) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.inner.cached_app_optimizer.init(config, executor.clone(), settings, content, target_sdk)?;
        self.inner.cache_oom_ranker.init(config, executor)
    }

    /// Attaches ProcessStats' association tracker once to this OomAdjuster instance.
    pub fn attach_content_provider_association_source(
        &self,
        source: Arc<dyn OomAdjusterContentProviderAssociationSource>,
    ) -> Result<(), String> {
        let mut slot = lock_unpoisoned(&self.inner.content_provider_associations);
        if slot.is_some() {
            return Err(
                "OomAdjuster ContentProvider association source is already attached".to_owned(),
            );
        }
        *slot = Some(source);
        Ok(())
    }

    pub fn update_all(&self) {
        // Keep pre-existing callers' unchecked boundary unchanged. The actual new ATMS
        // Handler caller consumes the typed path below instead of translating the failure.
        if let Err(error) = self.update_all_with_reason(None) {
            std::panic::panic_any(error);
        }
    }

    /// Original profiler and cache optimizer notifications for the same wakefulness change.
    pub fn on_wakefulness_changed(&self, wakefulness: i32) {
        self.inner.oom_adj_profiler.on_wakefulness_changed(wakefulness);
        #[cfg(target_os = "android")]
        self.inner.cached_app_optimizer.on_wakefulness_changed(wakefulness);
    }

    /// Original full update entry for LocalService.updateOomAdj(reason), on this same graph.
    /// CachedAppOptimizer/freezer and other existing unported graph branches remain separate
    /// limitations; this entry does not manufacture successful implementations for them.
    pub fn update_all_typed(&self, reason: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.update_all_with_reason(Some(reason))
    }

    /// ContentProviderHelper.handleProviderRemoval's original nullable CPR.proc.
    /// The caller retains that exact app/WPC while this report is borrowed; no
    /// ProcessMap selection can replace the local object after provider removal.
    #[cfg(target_os = "android")]
    pub fn update_removed_provider_typed(&self,
        process: Option<&super::process::ProcessRecordReportReference>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        match process {
            Some(process) => self.update_target_typed(&process.retained_service_reference()?, 8)
                .map(|_| ()),
            None => self.update_all_typed(8),
        }
    }

    /// Original target update used by ProcessRecord's actual activity listener.
    /// A live Constants false selects the original full entry, not a filtered wrapper.
    #[cfg(target_os = "android")]
    pub fn update_target_typed(&self, process: &ProcessServiceReference, reason: i32)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        let shared = self.inner.processes.shared_state();
        let _owner = shared.lock_owner();
        let _process = self.inner.processes.process_monitor().lock();
        if !self.inner.content_provider_policy.oomadj_update_quick() {
            self.update_all_typed(reason)?;
            return Ok(true);
        }
        {
            let mut updates = lock_unpoisoned(&self.inner.updates);
            if updates.ongoing {
                if !updates.pending_processes.iter().any(|pending| pending.same_record(process)) {
                    updates.pending_processes.push(process.clone());
                }
                return Ok(true);
            }
            updates.ongoing = true;
        }
        let result = self.inner.perform_target_update(process, reason);
        lock_unpoisoned(&self.inner.updates).ongoing = false;
        // Original finally drains pending targets even if the body threw. A later
        // tail failure replaces that exception, with no Rust field guard held.
        self.update_pending_targets_typed(reason)?;
        result
    }

    #[cfg(target_os = "android")]
    pub(crate) fn update_pending_targets_typed(&self, reason: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let (full, discarded) = {
            let mut updates = lock_unpoisoned(&self.inner.updates);
            if updates.pending {
                updates.pending = false;
                (true, std::mem::take(&mut updates.pending_processes))
            } else {
                if updates.ongoing || updates.pending_processes.is_empty() { return Ok(()); }
                updates.ongoing = true;
                // performUpdateOomAdjPendingTargets reads getTopApp first. That
                // call may enqueue more actual targets on this same AMS thread.
                (false, Vec::new())
            }
        };
        if full {
            drop(discarded);
            return self.update_all_typed(reason);
        }
        let result = self.inner.perform_pending_target_update(reason);
        lock_unpoisoned(&self.inner.updates).ongoing = false;
        self.update_pending_targets_typed(reason)?;
        result
    }

    /// Original full OOM entry, also called by the same AMS service's construction owner.
    pub fn update_all_with_reason(&self, reason: Option<i32>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // OomAdjuster.updateOomAdjLocked is guarded by the same AMS monitor as
        // broadcast scheduling. Only same-thread recursion may observe ongoing;
        // a concurrent caller must wait for the original update to finish.
        let state = self.inner.processes.shared_state();
        let _owner = state.lock_owner();
        let _process = self.inner.processes.process_monitor().lock();
        {
            let mut updates = lock_unpoisoned(&self.inner.updates);
            if updates.ongoing {
                updates.pending = true;
                return Ok(());
            }
            updates.ongoing = true;
        }
        let _in_flight = OomUpdateInFlight(&self.inner.updates);
        let result = self.inner.perform_update(reason);
        lock_unpoisoned(&self.inner.updates).ongoing = false;
        // Original finally clears ongoing before entering pending-full/target handling.
        // It runs after a body failure too; a failure in this tail replaces that failure.
        #[cfg(target_os = "android")]
        self.update_pending_targets_typed(reason.unwrap_or(0))?;
        #[cfg(not(target_os = "android"))]
        {
            let pending = std::mem::take(&mut lock_unpoisoned(&self.inner.updates).pending);
            if pending { self.update_all_with_reason(reason)?; }
        }
        result
    }

    /// Original AMS MainHandler IDLE_UIDS_MSG receiver under the same AMS monitor.
    #[cfg(target_os = "android")]
    pub fn idle_uids(&self, handler: &native_framework::native_handler_runtime::Handler)
        -> Result<(), CallbackFailure> {
        self.inner.idle_uids(handler)
    }

    pub fn update_process(&self, _process: &ProcessKey) {
        // A target update can propagate through bound-service cycles and changes the aggregate UID
        // record. Recompute the D03 graph as OomAdjuster's bounded traversal does.
        self.update_all();
    }

    /// Original full-UID temporary grant: curAllowlisted first, then the same OOM pass.
    pub fn set_uid_temp_allowlist_state(&self, uid: i32, allowlisted: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if self.inner.uid_state.set_uid_cur_allowlisted(uid, allowlisted) {
            self.update_all_typed(10)?;
        }
        Ok(())
    }

    /// API-34 setAppIdTempAllowlistStateLSP matches exact UID even in its original loop.
    /// Both LocalService expiry and the immediate pending grant use the same OOM reason.
    pub fn set_app_id_temp_allowlist_state(&self, uid: i32, allowlisted: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.set_uid_temp_allowlist_state(uid, allowlisted)
    }

    /// ContentProviderHelper's exact retained CPR.proc, never selected through a PID lookup.
    pub fn update_content_provider_process(&self, provider: &ProcessServiceReference, reason: i32)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        #[cfg(target_os = "android")]
        { self.update_target_typed(provider, reason) }
        #[cfg(not(target_os = "android"))]
        { let _ = provider; self.update_all_typed(reason)?; Ok(true) }
    }

    /// Atomically publishes system_server's ProcessRecord and completes the API-34 initial OOM
    /// adjustment before another AMS transaction can observe the new PID/LRU entry.
    pub fn install_system_process(
        &self,
        spec: ProcessStartSpec,
        launch_package_generation: u64,
        hosting: HostingRecord,
        pid: i32,
        application_thread: SpIBinder,
    ) -> Result<(), CallbackFailure> {
        #[cfg(target_os = "android")]
        {
            // Original setSystemProcess2017 enters the same full update only after
            // makeActive/addPid/updateLru. In particular no clock or previous cached
            // count is sampled before committing that original system ProcessRecord.
            self.inner.processes.commit_system_process(spec, launch_package_generation,
                hosting, pid, application_thread, || {
                    self.update_all_with_reason(Some(14))
                }).map_err(ProcessStartError::into_callback_failure)?
        }
        #[cfg(not(target_os = "android"))]
        {
            let previous_counts = *lock_unpoisoned(&self.inner.cached_adj_counts);
            let now = uptime_millis();
            let do_kill_excessive_processes = self.inner.should_kill_excessive_processes(now);
            self.inner.processes.commit_system_process(
                spec,
                launch_package_generation,
                hosting,
                pid,
                application_thread,
                || {
                    let _process = self.inner.processes.process_monitor().lock();
                    let (actions, next_counts, _) = {
                        let state = self.inner.processes.shared_state();
                        let mut global = state.lock();
                        self.inner.prepare_update_locked(&mut global, previous_counts, now,
                            false, do_kill_excessive_processes, None)
                    };
                    self.inner.apply_actions(&actions, now, false)?;
                    self.inner.publish_uid_states();
                    *lock_unpoisoned(&self.inner.cached_adj_counts) = next_counts;
                    Ok(())
                },
            ).map_err(ProcessStartError::into_callback_failure)?
        }
    }

    /// Publishes BackupRecord/ProcessRecord, recomputes its OOM graph, and issues the attached
    /// canonical create call as one uninterrupted AMS-lock transaction, including kernel/UID
    /// effects. JobScheduler remains the caller's first action after this guard is released.
    pub fn commit_backup_record<T>(
        &self,
        prepare: impl FnOnce() -> Result<(BackupRecordRequest, HostingRecord, T), String>,
        schedule_attached: impl FnOnce(&BackupRecordSnapshot, &ProcessSnapshot),
    ) -> Result<(BackupRecordPublication, T), String> {
        let previous_counts = *lock_unpoisoned(&self.inner.cached_adj_counts);
        let now = uptime_millis();
        let do_kill_excessive_processes = self.inner.should_kill_excessive_processes(now);
        let state = self.inner.processes.shared_state();
        let _owner = state.lock_owner();
        let (request, hosting, prepared) = prepare()?;
        let publication = {
            let mut global = state.lock();
            self.inner.processes.publish_backup_record_locked(&mut global, request, hosting)?
        };
        let process = self.inner.processes.process_monitor().lock();
        let (actions, next_counts, _) = {
            let mut global = state.lock();
            self.inner.prepare_update_locked(
                &mut global,
                previous_counts,
                now,
                false,
                do_kill_excessive_processes,
                None,
            )
        };
        self.inner.apply_actions(&actions, now, false)
            .unwrap_or_else(|error| std::panic::panic_any(error));
        self.inner.publish_uid_states();
        *lock_unpoisoned(&self.inner.cached_adj_counts) = next_counts;
        drop(process);
        if publication.record.process.application_thread.is_some() {
            schedule_attached(&publication.record, &publication.record.process);
        }
        Ok((publication, prepared))
    }

    /// Preserves API-34 unbind ordering under one AMS-lock transaction: OOM recomputation while
    /// the target is still current, then bookkeeping clear/delete and canonical destroy routing.
    pub fn commit_unbind_backup_record(
        &self,
        target_user_id: u32,
        package_name: &str,
        expected_connection_generation: Option<u64>,
        schedule_destroy: impl FnOnce(&BackupRecordUnbind),
    ) -> Option<BackupRecordUnbind> {
        let previous_counts = *lock_unpoisoned(&self.inner.cached_adj_counts);
        let now = uptime_millis();
        let do_kill_excessive_processes = self.inner.should_kill_excessive_processes(now);
        let state = self.inner.processes.shared_state();
        let _owner = state.lock_owner();
        {
            let global = state.lock();
            if !global.backup_records.matches_target(
                target_user_id,
                package_name,
                expected_connection_generation,
            ) {
                return None;
            }
        }
        let process = self.inner.processes.process_monitor().lock();
        let (actions, next_counts, _) = {
            let mut global = state.lock();
            self.inner.prepare_update_locked(
                &mut global,
                previous_counts,
                now,
                false,
                do_kill_excessive_processes,
                None,
            )
        };
        self.inner.apply_actions(&actions, now, false)
            .unwrap_or_else(|error| std::panic::panic_any(error));
        self.inner.publish_uid_states();
        *lock_unpoisoned(&self.inner.cached_adj_counts) = next_counts;
        drop(process);
        let unbound = {
            let mut global = state.lock();
            ProcessListAuthority::unbind_backup_record_locked(
                &mut global,
                target_user_id,
                package_name,
                expected_connection_generation,
            )?
        };
        schedule_destroy(&unbound);
        Some(unbound)
    }

    pub fn drain_diagnostics(&self) -> Vec<OomAdjusterDiagnostic> {
        std::mem::take(&mut lock_unpoisoned(&self.inner.diagnostics))
    }
}

impl OomAdjusterInner {
    #[cfg(target_os = "android")]
    fn idle_uids(&self, handler: &native_framework::native_handler_runtime::Handler)
        -> Result<(), CallbackFailure> {
        let count = self.uid_state.active_uid_count();
        handler.remove_messages(58);
        if count == 0 { return Ok(()); }
        let now = native_framework::native_handler_runtime::elapsed_realtime_millis();
        let settle = self.content_provider_policy.background_settle_time_millis();
        let max_background = (now as i64).wrapping_sub(settle);
        let mut next = 0_i64;
        if let Some(power) = self.local_power_manager.as_ref() { power.start_uid_changes()?; }
        for index in (0..count).rev() {
            let uid = self.uid_state.active_uid_at(index).ok_or_else(|| CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "ActiveUids changed during idleUids live visit")))?;
            let background = uid.last_background_time() as i64;
            if background > 0 && !uid.current_oom_state().idle {
                if background <= max_background {
                    let _ = native_framework::native_event_log_client::write_event_int32(30_055, uid.uid());
                    { let _process = self.processes.process_monitor().lock();
                        uid.mark_idle_and_set_idle(); }
                    let activity = self.activity_for_oom()?;
                    activity.stop_uid_services_in_background(uid.uid())?;
                    // Original doStopUidLocked -> enqueueUidChangeLocked uses the arguments
                    // captured after stopInBackground and before its cached-idle kill prefix.
                    let captured = uid.current_oom_state();
                    self.processes.kill_uid_bg_restricted_cached_idle_for_oom(
                        &uid, self.content_provider_policy.as_ref())?;
                    let change = self.uid_state.enqueue_oom_uid_change_captured(&uid, captured,
                        CHANGE_IDLE | CHANGE_PROCSTATE).map_err(CallbackFailure::new)?;
                    activity.on_uid_change_enqueued(uid.uid(), captured.set_proc_state, change)?;
                } else if next == 0 || next > background { next = background; }
            }
        }
        if let Some(power) = self.local_power_manager.as_ref() { power.finish_uid_changes()?; }
        if self.content_provider_policy.kill_bg_restricted_cached_idle() {
            let count = self.processes.background_restricted_count();
            for index in 0..count {
                let app = self.processes.background_restricted_record_at(index)?;
                let background = self.processes.kill_bg_restricted_cached_idle_for_oom(
                    &app, now, self.content_provider_policy.as_ref())?.wrapping_sub(settle);
                if background > 0 && (next == 0 || next > background) { next = background; }
            }
        }
        if next > 0 {
            self.activity_for_oom()?.schedule_idle_uids(
                next.wrapping_add(settle).wrapping_sub(now as i64), false)?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn maybe_rerank_lru_cached_apps(&self)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if self.cache_oom_ranker.use_oom_re_ranking() {
            self.cache_oom_ranker.re_rank_lru_cached_apps(&self.processes, &self.app_profiler)?;
        }
        Ok(())
    }
    #[cfg(target_os = "android")]
    fn top_app_for_target(&self) -> Result<Option<ProcessTopAppReference>,
        native_framework::native_handler_runtime::CallbackFailure> {
        self.activity_for_oom()?.get_top_app()
    }

    #[cfg(target_os = "android")]
    fn activity_for_oom(&self) -> Result<Arc<dyn OomAdjusterActivitySource>, CallbackFailure> {
        let binding = lock_unpoisoned(&self.activity_source).clone();
        binding.and_then(|binding| binding.upgrade()).ok_or_else(||
            native_framework::native_handler_runtime::CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "OomAdjuster lost its original AMS activity-source publication root")))
    }

    #[cfg(target_os = "android")]
    fn clear_process_cycles(&self) {
        let previous = std::mem::take(&mut *lock_unpoisoned(&self.processes_in_cycle));
        drop(previous);
    }

    #[cfg(target_os = "android")]
    fn mark_process_in_cycle(&self, process: &ProcessServiceReference) {
        process.set_oom_contains_cycle(true);
        let mut cycles = lock_unpoisoned(&self.processes_in_cycle);
        if !cycles.iter().any(|entry| entry.same_record(process)) {
            cycles.push(process.clone());
        }
    }

    #[cfg(target_os = "android")]
    fn should_skip_due_to_cycle(&self, process: &ProcessServiceReference,
        client: &ProcessServiceReference, proc_state: i32, adj: i32, cycle_re_eval: bool) -> bool {
        if client.oom_contains_cycle() {
            self.mark_process_in_cycle(process);
            if client.oom_computation_sequences().1 < self.adjustment_sequence.load(Ordering::Relaxed) {
                if !cycle_re_eval { return true; }
                let state = client.oom_state();
                if state.cur_raw_proc_state >= proc_state && state.cur_raw_adj >= adj {
                    return true;
                }
            }
        }
        false
    }

    // Original target update: a first calculation/application decides whether to
    // propagate downstream. The retained records, not a filtered full-graph pass,
    // drive the second calculation and its UID aggregation.
    #[cfg(target_os = "android")]
    fn perform_target_update(&self, process: &ProcessServiceReference, reason: i32)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        let top_app = self.top_app_for_target()?;
        native_framework::native_trace_client::trace_begin(1 << 6, Some(oom_reason_name(reason)));
        self.oom_adj_profiler.oom_adj_started();
        self.adjustment_sequence.fetch_add(1, Ordering::Relaxed);
        let previous = process.oom_state();
        let was_background = previous.set_proc_state >= PROCESS_STATE_TRANSIENT_BACKGROUND;
        let cached_adj = if previous.cur_raw_adj >= CACHED_APP_MIN_ADJ {
            previous.cur_raw_adj
        } else { UNKNOWN_ADJ };
        process.reset_oom_target_info();
        self.remove_pending_record(process);
        process.set_last_oom_adj_change_reason(reason);
        let success = self.perform_single_record_update(process, cached_adj,
            top_app.as_ref(), uptime_millis(), reason)?;
        let current = process.oom_state();
        let cycles_empty = lock_unpoisoned(&self.processes_in_cycle).is_empty();
        if !success || (previous.cached == current.cached && previous.cur_raw_adj != INVALID_ADJ
            && cycles_empty && previous.set_capability == current.cur_capability
            && was_background == (current.set_proc_state >= PROCESS_STATE_TRANSIENT_BACKGROUND)) {
            self.clear_process_cycles();
            self.oom_adj_profiler.oom_adj_ended();
            native_framework::native_trace_client::trace_end(1 << 6);
            return Ok(success);
        }
        self.add_pending_record(process.clone());
        let cycles = std::mem::take(&mut *lock_unpoisoned(&self.processes_in_cycle));
        for process in cycles.into_iter().rev() { self.add_pending_record(process); }
        let targets = lock_unpoisoned(&self.updates).pending_processes.clone();
        let (mut processes, uids, contains_cycle) = self.collect_reachable_processes(&targets)?;
        let previous_pending = std::mem::take(&mut lock_unpoisoned(&self.updates).pending_processes);
        drop(previous_pending);
        drop(targets);
        if !contains_cycle {
            process.set_reachable_for_oom(false);
            processes.retain(|entry| !entry.same_record(process));
        }
        if !processes.is_empty() {
            self.adjustment_sequence.fetch_sub(1, Ordering::Relaxed);
            self.update_reachable_records(reason, top_app.as_ref(), &processes, &uids, contains_cycle)?;
        } else if process.oom_state().cur_raw_adj == UNKNOWN_ADJ {
            self.assign_cached_adjustments_for_records(std::slice::from_ref(process))?;
            self.apply_target_adjustment(process, false, uptime_millis(),
                native_framework::native_handler_runtime::elapsed_realtime_millis(), reason)?;
        }
        // These original temporary collections cease rooting their records before
        // profiler completion. An exception skips the normal-only trace suffix.
        drop(processes);
        drop(uids);
        self.oom_adj_profiler.oom_adj_ended();
        native_framework::native_trace_client::trace_end(1 << 6);
        Ok(true)
    }

    #[cfg(target_os = "android")]
    fn add_pending_record(&self, process: ProcessServiceReference) {
        let mut updates = lock_unpoisoned(&self.updates);
        if !updates.pending_processes.iter().any(|entry| entry.same_record(&process)) {
            updates.pending_processes.push(process);
        }
    }

    #[cfg(target_os = "android")]
    fn remove_pending_record(&self, process: &ProcessServiceReference) {
        // Partition instead of dropping an outward WPC root inside the storage borrow.
        let previous = std::mem::take(&mut lock_unpoisoned(&self.updates).pending_processes);
        let (removed, remaining): (Vec<_>, Vec<_>) = previous.into_iter()
            .partition(|entry| entry.same_record(process));
        lock_unpoisoned(&self.updates).pending_processes = remaining;
        drop(removed);
    }

    #[cfg(target_os = "android")]
    fn perform_single_record_update(&self, process: &ProcessServiceReference, cached_adj: i32,
        top_app: Option<&ProcessTopAppReference>, now: u64, reason: i32)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        if process.application_thread_for_oom().is_none() { return Ok(false); }
        process.reset_oom_cached_info();
        process.clear_oom_bound_by_non_bg_restricted_app();
        let uid = process.uid_record_for_oom()?;
        if let Some(uid) = uid.as_ref() { uid.reset_oom_state(); }
        self.remove_pending_record(process);
        self.clear_process_cycles();
        self.compute_record_adjustment(process, cached_adj, top_app, false, now, false, true)?;
        let cycles = lock_unpoisoned(&self.processes_in_cycle).clone();
        if !cycles.is_empty() {
            let sequence = self.adjustment_sequence.load(Ordering::Relaxed);
            for process in cycles.into_iter().rev() { process.set_completed_oom_adj_sequence(sequence - 1); }
            return Ok(true);
        }
        if let Some(uid) = uid {
            for index in (0..uid.process_count_for_oom()).rev() {
                let member = uid.process_for_oom_at(index).ok_or_else(||
                    native_framework::native_handler_runtime::CallbackFailure::new(
                        std::io::Error::new(std::io::ErrorKind::Other,
                            "UidRecord membership changed during original reverse OOM visit")))?;
                if !member.is_killed_by_am() && member.application_thread_for_oom().is_some() {
                    self.aggregate_process_uid(&member.retained_service_reference()?, now)?;
                }
            }
            let state = uid.current_oom_state();
            if state.cur_proc_state != PROCESS_STATE_NONEXISTENT
                && (state.set_proc_state != state.cur_proc_state
                    || state.set_capability != state.cur_capability
                    || state.set_allowlisted != state.cur_allowlisted) {
                self.update_uid_records_for_oom(std::slice::from_ref(&uid),
                    native_framework::native_handler_runtime::elapsed_realtime_millis())?;
            }
        }
        self.apply_target_adjustment(process, false, now,
            native_framework::native_handler_runtime::elapsed_realtime_millis(), reason)
    }

    #[cfg(target_os = "android")]
    fn aggregate_process_uid(&self, process: &ProcessServiceReference, now: u64)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let running_services = process.running_services().len();
        if process.is_isolated_for_oom() && running_services == 0
            && !process.has_isolated_entry_point_for_oom() {
            return Ok(());
        }
        if let Some(uid) = process.uid_record_for_oom()? {
            let state = process.oom_state();
            let flags = process.application_info_flags_for_oom();
            let service_facts = {
                let shared = self.processes.shared_state();
                let state = shared.lock();
                state.services.oom_facts_for_record(process, now)?
            };
            let has_foreground_services = service_facts.values.has_foreground_services;
            drop(service_facts);
            uid.aggregate_oom_state(flags.private & 0x80 != 0, state.cur_proc_state,
                has_foreground_services, state.cur_capability);
        }
        Ok(())
    }

    // Original updateUidsLSP: sequence/network notification precedes set-state commits.
    // This is neither a snapshot publisher nor an ActiveUids relookup after a callback.
    #[cfg(target_os = "android")]
    fn update_uid_records_for_oom(&self, uids: &[UidRecordHandle], now_elapsed: u64)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let activity = self.activity_for_oom()?;
        self.processes.increment_oom_uid_sequences(uids,
            self.content_provider_policy.network_access_timeout_millis(), activity.as_ref())?;
        let mut became_idle = Vec::new();
        if let Some(power) = self.local_power_manager.as_ref() { power.start_uid_changes()?; }
        for uid in uids.iter().rev() {
            let state = uid.current_oom_state();
            if state.cur_proc_state != PROCESS_STATE_NONEXISTENT
                && (state.set_proc_state != state.cur_proc_state
                    || state.set_capability != state.cur_capability
                    || state.set_allowlisted != state.cur_allowlisted
                    || uid.proc_adj_changed()) {
                let mut change = 0;
                if state.cur_proc_state >= PROCESS_STATE_TRANSIENT_BACKGROUND
                    && !state.cur_allowlisted {
                    if state.set_proc_state < PROCESS_STATE_TRANSIENT_BACKGROUND
                        || state.set_allowlisted {
                        uid.set_last_background_time(now_elapsed);
                        activity.schedule_idle_uids(self.content_provider_policy
                            .background_settle_time_millis(), true)?;
                    }
                    if state.idle && !state.set_idle {
                        change |= CHANGE_IDLE;
                        if state.set_proc_state != PROCESS_STATE_NONEXISTENT {
                            became_idle.push(uid.clone());
                        }
                    }
                } else {
                    if state.idle {
                        change |= CHANGE_ACTIVE;
                        let _ = native_framework::native_event_log_client::write_event_int32(
                            30_054, uid.uid());
                        uid.set_oom_idle(false);
                    }
                    uid.set_last_background_time(0);
                }
                let was_cached = state.set_proc_state > PROCESS_STATE_RECEIVER;
                let is_cached = state.cur_proc_state > PROCESS_STATE_RECEIVER;
                if was_cached != is_cached || state.set_proc_state == PROCESS_STATE_NONEXISTENT {
                    change |= if is_cached { CHANGE_CACHED } else { CHANGE_UNCACHED };
                }
                if state.set_capability != state.cur_capability { change |= CHANGE_CAPABILITY; }
                if state.set_proc_state != state.cur_proc_state { change |= CHANGE_PROCSTATE; }
                if uid.proc_adj_changed() { change |= CHANGE_PROCADJ; }
                uid.commit_oom_uid_state();
                if change & (CHANGE_PROCSTATE | CHANGE_CAPABILITY) != 0 {
                    activity.on_uid_process_state_changed(uid.uid(),
                        uid.current_oom_state().set_proc_state)?;
                }
                if change != 0 {
                    // enqueueUidChangeLocked captures arguments before the real cached-idle
                    // kill prefix, then queues, records enqueuedChange and calls AMS's own PMS.
                    let captured = uid.current_oom_state();
                    if captured.idle && change & CHANGE_IDLE != 0 {
                        self.processes.kill_uid_bg_restricted_cached_idle_for_oom(
                            uid, self.content_provider_policy.as_ref())?;
                    }
                    let enqueued = self.uid_state.enqueue_oom_uid_change_captured(
                        uid, captured, change).map_err(CallbackFailure::new)?;
                    activity.on_uid_change_enqueued(uid.uid(), captured.set_proc_state, enqueued)?;
                }
                if change & (CHANGE_PROCSTATE | CHANGE_CAPABILITY) != 0 {
                    let current = uid.current_oom_state();
                    self.processes.note_oom_uid_process_state(uid.uid(),
                        current.cur_proc_state, current.cur_capability)?;
                }
                if uid.has_foreground_services() {
                    activity.foreground_service_uid_state_changed(uid)?;
                }
            }
            self.uid_state.delete_pending_top(uid.uid(), now_elapsed)
                .map_err(CallbackFailure::new)?;
        }
        // Original finish is a normal-only suffix, not a Rust finally/Drop action.
        if let Some(power) = self.local_power_manager.as_ref() { power.finish_uid_changes()?; }
        for uid in became_idle.iter().rev() {
            activity.stop_uid_services_in_background(uid.uid())?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn perform_pending_target_update(&self, reason: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let top_app = self.top_app_for_target()?;
        native_framework::native_trace_client::trace_begin(1 << 6, Some(oom_reason_name(reason)));
        self.oom_adj_profiler.oom_adj_started();
        let targets = lock_unpoisoned(&self.updates).pending_processes.clone();
        let (processes, uids, _) = self.collect_reachable_processes(&targets)?;
        let previous = std::mem::take(&mut lock_unpoisoned(&self.updates).pending_processes);
        drop(previous);
        drop(targets);
        self.update_reachable_records(reason, top_app.as_ref(), &processes, &uids, true)?;
        drop(processes);
        drop(uids);
        self.oom_adj_profiler.oom_adj_ended();
        native_framework::native_trace_client::trace_end(1 << 6);
        Ok(())
    }

    // The original recursive entry's completed/current-sequence distinction is
    // essential: a record already computed is not a cycle, while an in-progress
    // record must enter the actual cycle set before returning to its caller.
    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)]
    fn compute_record_adjustment(&self, process: &ProcessServiceReference, cached_adj: i32,
        top_app: Option<&ProcessTopAppReference>, doing_all: bool, now: u64,
        cycle_re_eval: bool, compute_clients: bool)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        let sequence = self.adjustment_sequence.load(Ordering::Relaxed);
        let (current, completed) = process.oom_computation_sequences();
        if sequence == current {
            if current != completed {
                self.mark_process_in_cycle(process);
            }
            return Ok(false);
        }
        if process.application_thread_for_oom().is_none() {
            process.set_oom_adj_sequence(sequence);
            process.set_oom_current_scheduling_group(SCHED_GROUP_BACKGROUND);
            process.set_oom_current_process_state(PROCESS_STATE_CACHED_EMPTY);
            process.set_oom_current_adj(CACHED_APP_MAX_ADJ);
            process.set_oom_raw_adjustment(CACHED_APP_MAX_ADJ);
            process.set_completed_oom_adj_sequence(sequence);
            process.set_oom_capability(PROCESS_CAPABILITY_NONE);
            return Ok(false);
        }
        self.compute_attached_record_adjustment(process, cached_adj, top_app, doing_all,
            now, cycle_re_eval, compute_clients)
    }

    // Original applyOomAdjLSP on the retained Record/WPC, not a scalar ApplyAction.
    #[cfg(target_os = "android")]
    fn apply_target_adjustment(&self, process: &ProcessServiceReference,
        doing_all: bool, now: u64, now_elapsed: u64, reason: i32)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_handler_runtime::{HandlerError, HandlerExecutor};
        let mut success = true;
        let uid = process.uid_record_for_oom()?;
        if process.oom_state().cur_raw_adj != process.oom_set_raw_adjustment() {
            process.set_oom_set_raw_adjustment(process.oom_state().cur_raw_adj);
        }
        let state = process.oom_state();
        if state.cur_adj != state.set_adj {
            self.cached_app_optimizer.on_oom_adjust_changed(state.set_adj, state.cur_adj, process);
        }
        let state = process.oom_state();
        if state.cur_adj != state.set_adj {
            // Original ProcessList.setOomAdj is void: a writeLmkd transport failure
            // does not skip the following ProcessState/UidRecord field writes.
            if let Err(message) = self.kernel.set_oom_adj(process.pid(), process.key().uid,
                process.oom_state().cur_adj) {
                lock_unpoisoned(&self.diagnostics).push(OomAdjusterDiagnostic::SetOomAdjFailed {
                    pid: process.pid(), adjustment: process.oom_state().cur_adj, message });
            }
            let shared = self.processes.shared_state();
            if shared.current_oom_debug_uid() == process.application_uid() as i32 {
                shared.report_oom_adj_message_locked("ActivityManager", format!(
                    "Set {} {} adj {}: {}", process.pid(), process.process_name(),
                    process.oom_state().cur_adj, process.oom_state().adj_type))?;
            }
            process.set_oom_applied_adjustment(process.oom_state().cur_adj);
            if let Some(uid) = &uid { uid.note_proc_adj_changed(); }
            process.set_oom_verified_adjustment(INVALID_ADJ);
        }
        let current_group = process.oom_state().current_scheduling_group;
        if process.oom_state().set_sched_group != current_group {
            let old_group = process.oom_state().set_sched_group;
            process.set_oom_applied_scheduling_group(current_group);
            let shared = self.processes.shared_state();
            if shared.current_oom_debug_uid() == process.key().uid as i32 {
                shared.report_oom_adj_message_locked("ActivityManager", format!(
                    "Setting sched group of {} to {current_group}: {}", process.process_name(),
                    process.oom_state().adj_type))?;
            }
            if process.waiting_to_kill().is_some() && process.number_of_cur_receivers() == 0
                && process.oom_state().set_proc_state >= PROCESS_STATE_TRANSIENT_BACKGROUND {
                let reason = process.waiting_to_kill().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                self.processes.kill_remove_task_process_for_oom(process, &reason)?;
                success = false;
            } else {
                self.kernel.schedule_process_group_for_oom(process.pid(), process.process_name(), current_group)?;
                self.apply_target_thread_scheduling(process, current_group, old_group)?;
            }
        }
        let mut changes = false;
        if process.oom_reported_foreground_activities() != process.oom_foreground_activities() {
            process.set_oom_reported_foreground_activities(process.oom_foreground_activities());
            changes = true;
        }
        self.update_app_freeze_state(process, reason)?;
        self.apply_profile_and_process_state(process, doing_all, now, now_elapsed)?;
        let bound = process.oom_state().cur_bound_by_non_bg_restricted_app;
        if bound != process.oom_state().set_bound_by_non_bg_restricted_app {
            process.set_oom_applied_bound_by_non_bg_restricted_app(bound);
            if !bound && process.oom_state().background_restricted {
                let activity = self.activity_for_oom()?;
                let process = process.clone();
                let processes = self.processes.clone();
                match HandlerExecutor::new(&self.am_handler).execute_fallible(move || {
                    processes.with_activity_manager_monitor(|| activity.stop_all_foreground_services(
                        process.key().uid as i32, &process.base_package_for_oom()))
                }) {
                    Ok(()) | Err(HandlerError::QueueClosed) => {},
                    Err(HandlerError::CallbackFailed(failure)) => return Err(failure),
                    Err(error) => return Err(CallbackFailure::new(error)),
                }
            }
        }
        if changes {
            self.processes.enqueue_foreground_activities_change(process.pid(), process.application_uid() as i32,
                process.oom_reported_foreground_activities())?;
        }
        if process.oom_state().cached && !process.oom_no_kill_on_bg_restricted_and_idle()
            && (!process.oom_applied_cached() || process.oom_applied_no_kill_on_bg_restricted_and_idle()) {
            process.set_oom_last_can_kill_on_bg_restricted_and_idle_time(now_elapsed);
            let activity = self.activity_for_oom()?;
            activity.schedule_idle_uids(self.content_provider_policy.kill_bg_restricted_cached_idle_settle_time_millis(), true)?;
        }
        process.set_oom_applied_cached(process.oom_state().cached);
        process.set_oom_applied_no_kill_on_bg_restricted_and_idle(process.oom_no_kill_on_bg_restricted_and_idle());
        Ok(success)
    }

    #[cfg(target_os = "android")]
    fn update_app_freeze_state(&self, process: &ProcessServiceReference, reason: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if !self.cached_app_optimizer.use_freezer() || process.oom_freeze_exempt() { return Ok(()); }
        if process.oom_frozen_for_optimizer() && process.oom_should_not_freeze() {
            return self.cached_app_optimizer.unfreeze_app_with_reason(process, unfreeze_reason(reason));
        }
        if process.oom_state().cur_adj >= CACHED_APP_MIN_ADJ && !process.oom_frozen_for_optimizer()
            && !process.oom_should_not_freeze() {
            self.cached_app_optimizer.freeze_app_async(process)?;
        } else if process.oom_state().set_adj < CACHED_APP_MIN_ADJ {
            self.cached_app_optimizer.unfreeze_app_with_reason(process, unfreeze_reason(reason))?;
        }
        Ok(())
    }

    // Original applyOomAdjLSP's Profile/process-state/Usage suffix. All reads keep
    // the caller's actual ProcessRecord and WPC root; no ProcessMap relookup or
    // scalar ApplyAction is used across the application-thread/Usage callbacks.
    #[cfg(target_os = "android")]
    fn apply_profile_and_process_state(&self, process: &ProcessServiceReference,
        doing_all: bool, now: u64, now_elapsed: u64)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let state = process.oom_state();
        if state.reported_proc_state != state.cur_proc_state {
            process.set_oom_reported_process_state(process.oom_current_process_state())?;
            if let Some(thread) = process.application_thread_for_oom() {
                let reported = process.oom_state().reported_proc_state;
                match self.application_threads.set_process_state_for_oom(&thread, reported) {
                    Ok(()) => {},
                    Err(status) if status.is_remote_transport_failure() => {},
                    Err(status) => return Err(native_framework::native_binder_death::failure::
                        status_to_callback_failure(status)),
                }
            }
        }
        let mut force_update = false;
        let state = process.oom_state();
        if state.set_proc_state == PROCESS_STATE_NONEXISTENT
            || super::process::proc_states_differ_for_mem(state.cur_proc_state, state.set_proc_state) {
            process.set_oom_last_state_time(now);
            force_update = true;
        }
        self.app_profiler.apply_oom_profile_state(process, now, force_update)?;
        let state = process.oom_state();
        if state.set_proc_state != state.cur_proc_state {
            let shared = self.processes.shared_state();
            if shared.current_oom_debug_uid() == process.key().uid as i32 {
                let state = process.oom_state();
                shared.report_oom_adj_message_locked("ActivityManager", format!(
                    "Proc state change of {} to {} ({}): {}", process.process_name(),
                    proc_state_name(state.cur_proc_state), state.cur_proc_state, state.adj_type))?;
            }
            if state.set_proc_state < PROCESS_STATE_SERVICE
                && state.cur_proc_state >= PROCESS_STATE_SERVICE {
                process.set_oom_when_unimportant(now);
                process.clear_oom_last_cpu_time();
            }
            // UsageStats must observe the old setProcState until the original next setter.
            self.maybe_update_usage_stats(process, now_elapsed as i64)?;
            let state = process.oom_state();
            if state.set_proc_state <= PROCESS_STATE_TOP && state.cur_proc_state > PROCESS_STATE_TOP {
                process.set_oom_last_top_time(now);
            }
            process.set_oom_applied_process_state(process.oom_current_process_state());
            if process.oom_state().set_proc_state >= PROCESS_STATE_HOME {
                process.set_oom_not_cached_since_idle(false);
            }
            if !doing_all {
                self.app_profiler.process_stats_state_for_oom(process)?;
            } else { process.set_oom_proc_state_changed(true); }
        } else if process.oom_reported_interaction() {
            let source = self.processes.oom_compat_source()?;
            let post_s = process.cached_oom_compat_change(2, &source)?;
            let interval = self.content_provider_policy.usage_stats_interaction_interval_millis(post_s);
            if (now_elapsed as i64).wrapping_sub(process.oom_interaction_event_time()) > interval {
                self.maybe_update_usage_stats(process, now_elapsed as i64)?;
            }
        } else {
            let source = self.processes.oom_compat_source()?;
            let post_s = process.cached_oom_compat_change(2, &source)?;
            let interval = self.content_provider_policy.service_usage_interaction_time_millis(post_s);
            if (now_elapsed as i64).wrapping_sub(process.oom_fg_interaction_time()) > interval {
                self.maybe_update_usage_stats(process, now_elapsed as i64)?;
            }
        }
        let state = process.oom_state();
        if state.cur_capability != state.set_capability {
            process.set_oom_applied_capability(process.oom_state().cur_capability);
        }
        Ok(())
    }

    /// Original applyOomAdj's try/catch around UI/RenderThread scheduling, after
    /// the same process-group message has already been enqueued.
    #[cfg(target_os = "android")]
    fn apply_target_thread_scheduling(&self, process: &ProcessServiceReference,
        current_group: i32, old_group: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        use native_framework::native_process_priority as priority;
        let set_priority = |tid, value| priority::set_thread_priority(tid, value)
            .map_err(|error| unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) });
        let set_scheduler = |tid, policy, value|
            native_framework::native_process_priority::set_thread_scheduler(tid, policy, value)
                .map_err(|error| unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) });
        let scheduling = (|| -> Result<(), CallbackFailure> {
            let render_tid = process.oom_render_thread_tid();
            if current_group == SCHED_GROUP_TOP_APP {
                if old_group != SCHED_GROUP_TOP_APP {
                    process.on_top_proc_changed_for_oom()?;
                    if self.processes.shared_state().use_fifo_ui_scheduling() {
                        let saved = priority::get_thread_priority(process.pid()).map_err(|error|
                            unsafe { CallbackFailure::from_uncaught(error.into_uncaught()) })?;
                        process.set_oom_saved_priority(saved);
                        let _ = schedule_as_fifo_priority(process.pid(), true)?;
                        if render_tid != 0 {
                            let _ = schedule_as_fifo_priority(render_tid, true)?;
                        }
                    } else {
                        set_priority(process.pid(), -10)?;
                        if render_tid != 0 {
                            match set_priority(render_tid, -10) {
                                Ok(()) => {},
                                Err(error) if native_throwable_sdk::catch_membership(&error)
                                    == Some(native_throwable_sdk::CatchMembership::IllegalArgument) => {},
                                Err(error) => return Err(error),
                            }
                        }
                    }
                }
            } else if old_group == SCHED_GROUP_TOP_APP {
                process.on_top_proc_changed_for_oom()?;
                if self.processes.shared_state().use_fifo_ui_scheduling() {
                    let reset = (|| -> Result<(), CallbackFailure> {
                        set_scheduler(process.pid(), 0, 0)?;
                        set_priority(process.pid(), process.oom_saved_priority())?;
                        if render_tid != 0 { set_scheduler(render_tid, 0, 0)?; }
                        Ok(())
                    })();
                    if let Err(error) = reset {
                        let text = match native_throwable_sdk::catch_membership(&error) {
                            Some(native_throwable_sdk::CatchMembership::IllegalArgument) =>
                                "Failed to set scheduling policy, thread does not exist:\n",
                            Some(native_throwable_sdk::CatchMembership::Security) =>
                                "Failed to set scheduling policy, not allowed:\n",
                            _ => return Err(error),
                        };
                        native_framework::native_log_output::warning_record(3, "OomAdjuster",
                            &format!("{text}{error}"));
                    }
                } else { set_priority(process.pid(), 0)?; }
                if render_tid != 0 { set_priority(render_tid, -4)?; }
            }
            Ok(())
        })();
        match scheduling {
            // The actual Process priority producer declares RuntimeException;
            // original catch(Exception) does not swallow Error/unknown failures.
            Err(error) if native_throwable_sdk::borrowed_readout(&error).map_or(false,
                |readout| readout.operations.runtime_exception && !readout.operations.java_error
                    && !readout.operations.thread_death) => Ok(()),
            other => other,
        }
    }

    #[cfg(target_os = "android")]
    fn maybe_update_usage_stats(&self, process: &ProcessServiceReference, now_elapsed: i64)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let activity = lock_unpoisoned(&self.activity_source).clone()
            .and_then(|source| source.upgrade())
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other,
                "OomAdjuster lost its original AMS activity-source publication root")))?;
        // Read the actual nullable AMS field before any cached-compat query or field write.
        if activity.get_usage_stats_service().is_none() { return Ok(()); }
        let source = self.processes.oom_compat_source()?;
        let post_s = process.cached_oom_compat_change(2, &source)?;
        let state = process.oom_current_process_state();
        let interaction = if state <= PROCESS_STATE_TOP || state == PROCESS_STATE_BOUND_TOP {
            process.set_oom_fg_interaction_time(0);
            true
        } else if process.oom_current_process_state() <= PROCESS_STATE_FOREGROUND_SERVICE {
            if process.oom_fg_interaction_time() == 0 {
                process.set_oom_fg_interaction_time(now_elapsed);
                false
            } else {
                let interval = self.content_provider_policy.service_usage_interaction_time_millis(post_s);
                now_elapsed > process.oom_fg_interaction_time().wrapping_add(interval)
            }
        } else {
            let interaction = process.oom_current_process_state() <= PROCESS_STATE_IMPORTANT_FOREGROUND;
            process.set_oom_fg_interaction_time(0);
            interaction
        };
        let interval = self.content_provider_policy.usage_stats_interaction_interval_millis(post_s);
        if interaction && (!process.oom_reported_interaction()
            || now_elapsed.wrapping_sub(process.oom_interaction_event_time()) > interval) {
            process.set_oom_interaction_event_time(now_elapsed);
            for package in process.package_names_for_oom() {
                activity.get_usage_stats_service()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .report_package_event(&package, process.user_id_for_oom(), 6)?;
            }
        }
        process.set_oom_reported_interaction(interaction);
        if !interaction { process.set_oom_interaction_event_time(0); }
        Ok(())
    }

    // Original attached-record prefix. Predicates execute in Java order on the retained
    // Record/WPC; neither persistent nor top records eagerly query broadcast/service owners.
    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)]
    fn compute_attached_record_adjustment(&self, process: &ProcessServiceReference, cached_adj: i32,
        top_app: Option<&ProcessTopAppReference>, doing_all: bool, now: u64,
        cycle_re_eval: bool, compute_clients: bool)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        process.clear_oom_adjustment_reason();
        process.set_oom_cached_and_empty(false, false);
        if !cycle_re_eval {
            process.set_oom_no_kill_on_bg_restricted_and_idle(false);
            let uid = process.uid_record_for_oom()?;
            process.set_oom_should_not_freeze(uid.as_ref()
                .map_or(false, |uid| uid.current_oom_state().cur_allowlisted));
        }
        let previous = process.oom_state();
        if previous.max_adj <= FOREGROUND_APP_ADJ {
            process.set_activity_oom_adj_type("fixed");
            process.set_oom_adj_sequence(self.adjustment_sequence.load(Ordering::Relaxed));
            process.set_oom_raw_adjustment(process.max_adj_for_oom());
            process.set_oom_foreground_activities(false);
            process.set_oom_current_scheduling_group(SCHED_GROUP_DEFAULT);
            process.set_oom_capability(PROCESS_CAPABILITY_ALL);
            process.set_oom_current_process_state(PROCESS_STATE_PERSISTENT);
            process.set_oom_system_no_ui(true);
            if top_app.map_or(false, |top| process.is_top_app_for_oom(top)) {
                process.set_oom_system_no_ui(false);
                process.set_oom_current_scheduling_group(SCHED_GROUP_TOP_APP);
                process.set_activity_oom_adj_type("pers-top-activity");
            } else if process.oom_has_top_ui() {
                process.set_oom_system_no_ui(false);
                process.set_activity_oom_adj_type("pers-top-ui");
            } else if process.cached_has_visible_activities() {
                process.set_oom_system_no_ui(false);
            }
            if !process.oom_state().system_no_ui.expect("the original fixed branch setSystemNoUi") {
                if self.processes.shared_state().wakefulness() == 1
                    || process.oom_running_remote_animation() {
                    process.set_oom_current_process_state(PROCESS_STATE_PERSISTENT_UI);
                    process.set_oom_current_scheduling_group(SCHED_GROUP_TOP_APP);
                } else {
                    process.set_oom_current_process_state(PROCESS_STATE_BOUND_FOREGROUND_SERVICE);
                    process.set_oom_current_scheduling_group(super::process::SCHED_GROUP_RESTRICTED);
                }
            }
            process.set_oom_raw_process_state(process.oom_state().cur_proc_state);
            process.set_oom_current_adj(process.max_adj_for_oom());
            process.set_completed_oom_adj_sequence(process.oom_computation_sequences().0);
            let state = process.oom_state();
            return Ok(state.cur_adj < previous.cur_adj || state.cur_proc_state < previous.cur_proc_state);
        }
        process.set_oom_system_no_ui(false);
        let activity = self.activity_for_oom()?;
        let cur_top = activity.get_top_process_state()?;
        let mut capability = if cycle_re_eval { process.oom_state().cur_capability } else { 0 };
        let mut foreground_activities = false;
        let mut visible_activities = false;
        let (adj, scheduling_group, proc_state) =
            if top_app.map_or(false, |top| process.is_top_app_for_oom(top)) && cur_top == PROCESS_STATE_TOP {
                let group = if activity.use_top_sched_group_for_top_process()? {
                    process.set_activity_oom_adj_type("top-activity");
                    SCHED_GROUP_TOP_APP
                } else {
                    process.set_activity_oom_adj_type("intermediate-top-activity");
                    SCHED_GROUP_DEFAULT
                };
                foreground_activities = true;
                visible_activities = true;
                (FOREGROUND_APP_ADJ, group, PROCESS_STATE_TOP)
            } else if process.oom_running_remote_animation() {
                process.set_activity_oom_adj_type("running-remote-anim");
                (VISIBLE_APP_ADJ, SCHED_GROUP_TOP_APP, cur_top)
            } else if process.has_active_instrumentation_for_oom() {
                process.set_activity_oom_adj_type("instrumentation");
                capability |= PROCESS_CAPABILITY_BFSL;
                (FOREGROUND_APP_ADJ, SCHED_GROUP_DEFAULT, PROCESS_STATE_FOREGROUND_SERVICE)
            } else {
                let (receiving, group) = process.cached_receiving_broadcast(&self.processes.shared_state());
                if receiving {
                    process.set_activity_oom_adj_type("broadcast");
                    (FOREGROUND_APP_ADJ, group, PROCESS_STATE_RECEIVER)
                } else if process.executing_service_count() > 0 {
                    process.set_activity_oom_adj_type("exec-service");
                    (FOREGROUND_APP_ADJ, if process.should_execute_services_foreground() {
                        SCHED_GROUP_DEFAULT
                    } else { SCHED_GROUP_BACKGROUND }, PROCESS_STATE_SERVICE)
                } else if top_app.map_or(false, |top| process.is_top_app_for_oom(top)) {
                    process.set_activity_oom_adj_type("top-sleeping");
                    foreground_activities = true;
                    (FOREGROUND_APP_ADJ, SCHED_GROUP_BACKGROUND, cur_top)
                } else {
                    if !process.oom_contains_cycle() {
                        process.set_oom_cached_and_empty(true, true);
                        process.set_activity_oom_adj_type("cch-empty");
                    }
                    (cached_adj, SCHED_GROUP_BACKGROUND, PROCESS_STATE_CACHED_EMPTY)
                }
            };
        let mut value = ProcessActivityOomAdjustment { adj, scheduling_group, proc_state,
            foreground_activities, visible_activities };
        if !foreground_activities && process.cached_has_activities() {
            value = self.compute_activity_adjustment(process, value, cur_top);
        }
        if value.proc_state > PROCESS_STATE_CACHED_RECENT && process.cached_has_recent_tasks() {
            value.proc_state = PROCESS_STATE_CACHED_RECENT;
            process.set_activity_oom_adj_type("cch-rec");
        }
        self.finish_attached_record_adjustment(process, top_app, doing_all, now, cycle_re_eval,
            compute_clients, AttachedRecordCalculation { value, capability,
                capability_from_fgs: 0, bound_by_non_bg_restricted: false,
                schedule_like_top_app: false, cached_adj,
                previous_adj: previous.cur_adj, previous_proc_state: previous.cur_proc_state,
                previous_capability: previous.cur_capability })
    }

    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)]
    fn finish_attached_record_adjustment(&self, process: &ProcessServiceReference,
        top_app: Option<&ProcessTopAppReference>, doing_all: bool, now: u64,
        cycle_re_eval: bool, compute_clients: bool, mut calculation: AttachedRecordCalculation)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        use super::process::{HEAVY_WEIGHT_APP_ADJ, HOME_APP_ADJ,
            PERCEPTIBLE_RECENT_FOREGROUND_APP_ADJ, PROCESS_STATE_HEAVY_WEIGHT,
            SERVICE_B_ADJ, SCHED_GROUP_RESTRICTED};
        let value = &mut calculation.value;
        // These are original ProcessServiceRecord predicates, in their original order.
        let foreground = process.oom_has_foreground_services();
        let non_short = process.oom_has_non_short_foreground_services();
        let short = foreground && !{
            let shared = self.processes.shared_state();
            let state = shared.lock();
            state.services.all_short_foreground_services_procstate_timed_out(process, now)?
        };
        if value.adj > PERCEPTIBLE_APP_ADJ || value.proc_state > PROCESS_STATE_FOREGROUND_SERVICE {
            let promotion = if foreground && non_short {
                calculation.capability_from_fgs |= PROCESS_CAPABILITY_BFSL;
                Some((PERCEPTIBLE_APP_ADJ, PROCESS_STATE_FOREGROUND_SERVICE, "fg-service"))
            } else if short {
                Some((PERCEPTIBLE_MEDIUM_APP_ADJ + 1, PROCESS_STATE_FOREGROUND_SERVICE,
                    "fg-service-short"))
            } else if process.oom_state().has_overlay_ui {
                Some((PERCEPTIBLE_APP_ADJ, PROCESS_STATE_IMPORTANT_FOREGROUND, "has-overlay-ui"))
            } else { None };
            if let Some((adj, state, kind)) = promotion {
                value.adj = adj;
                value.proc_state = state;
                process.set_activity_oom_adj_type(kind);
                process.set_oom_cached(false);
                value.scheduling_group = SCHED_GROUP_DEFAULT;
            }
        }
        if process.oom_has_foreground_services()
            && value.adj > PERCEPTIBLE_RECENT_FOREGROUND_APP_ADJ
            && ((process.oom_last_top_time() as i64).wrapping_add(
                self.content_provider_policy.top_to_fgs_grace_duration_millis()) > now as i64
                || process.oom_state().set_proc_state <= PROCESS_STATE_TOP) {
            if process.oom_has_non_short_foreground_services() {
                value.adj = PERCEPTIBLE_RECENT_FOREGROUND_APP_ADJ;
                process.set_activity_oom_adj_type("fg-service-act");
            } else {
                value.adj = PERCEPTIBLE_RECENT_FOREGROUND_APP_ADJ + 1;
                process.set_activity_oom_adj_type("fg-service-short-act");
            }
        }
        if process.oom_has_top_started_almost_perceptible_services(
                self.content_provider_policy.service_bind_almost_perceptible_timeout_millis())
            && value.adj > PERCEPTIBLE_RECENT_FOREGROUND_APP_ADJ + 2
            && ((process.oom_last_top_time() as i64).wrapping_add(
                self.content_provider_policy.top_to_almost_perceptible_grace_duration_millis())
                > now as i64 || process.oom_state().set_proc_state <= PROCESS_STATE_TOP) {
            value.adj = PERCEPTIBLE_RECENT_FOREGROUND_APP_ADJ + 2;
            process.set_activity_oom_adj_type("top-ej-act");
        }
        if (value.adj > PERCEPTIBLE_APP_ADJ || value.proc_state > PROCESS_STATE_TRANSIENT_BACKGROUND)
            && process.oom_forcing_to_important().is_some() {
            value.adj = PERCEPTIBLE_APP_ADJ;
            value.proc_state = PROCESS_STATE_TRANSIENT_BACKGROUND;
            process.set_oom_cached(false);
            process.set_activity_oom_adj_type("force-imp");
            process.set_oom_importance_adjustment_source(process.oom_forcing_to_important()
                .expect("force-imp branch has the original importance token"));
            value.scheduling_group = SCHED_GROUP_DEFAULT;
        }
        if process.cached_is_heavy_weight() {
            if value.adj > HEAVY_WEIGHT_APP_ADJ {
                value.adj = HEAVY_WEIGHT_APP_ADJ;
                value.scheduling_group = SCHED_GROUP_BACKGROUND;
                process.set_oom_cached(false);
                process.set_activity_oom_adj_type("heavy");
            }
            if value.proc_state > PROCESS_STATE_HEAVY_WEIGHT {
                value.proc_state = PROCESS_STATE_HEAVY_WEIGHT;
                process.set_activity_oom_adj_type("heavy");
            }
        }
        if process.cached_is_home_process(&self.app_profiler) {
            if value.adj > HOME_APP_ADJ {
                value.adj = HOME_APP_ADJ;
                value.scheduling_group = SCHED_GROUP_BACKGROUND;
                process.set_oom_cached(false);
                process.set_activity_oom_adj_type("home");
            }
            if value.proc_state > PROCESS_STATE_HOME {
                value.proc_state = PROCESS_STATE_HOME;
                process.set_activity_oom_adj_type("home");
            }
        }
        if process.cached_is_previous_process(&self.app_profiler)? && process.cached_has_activities() {
            if value.proc_state >= PROCESS_STATE_LAST_ACTIVITY
                && process.oom_state().set_proc_state == PROCESS_STATE_LAST_ACTIVITY
                && (process.oom_last_state_time() as i64).wrapping_add(
                    self.content_provider_policy.max_previous_time_millis()) < now as i64 {
                value.proc_state = PROCESS_STATE_LAST_ACTIVITY;
                value.scheduling_group = SCHED_GROUP_BACKGROUND;
                process.set_activity_oom_adj_type("previous-expired");
                value.adj = CACHED_APP_MIN_ADJ;
            } else {
                if value.adj > PREVIOUS_APP_ADJ {
                    value.adj = PREVIOUS_APP_ADJ;
                    value.scheduling_group = SCHED_GROUP_BACKGROUND;
                    process.set_oom_cached(false);
                    process.set_activity_oom_adj_type("previous");
                }
                if value.proc_state > PROCESS_STATE_LAST_ACTIVITY {
                    value.proc_state = PROCESS_STATE_LAST_ACTIVITY;
                    process.set_activity_oom_adj_type("previous");
                }
            }
        }
        if cycle_re_eval {
            value.proc_state = value.proc_state.min(process.oom_state().cur_raw_proc_state);
            value.adj = value.adj.min(process.oom_state().cur_raw_adj);
            value.scheduling_group = value.scheduling_group.max(
                process.oom_state().current_scheduling_group);
        }
        process.set_oom_raw_adjustment(value.adj);
        process.set_oom_raw_process_state(value.proc_state);
        process.set_oom_has_started_services(false);
        process.set_oom_adj_sequence(self.adjustment_sequence.load(Ordering::Relaxed));
        calculation.bound_by_non_bg_restricted = process.oom_state().cur_bound_by_non_bg_restricted_app;
        self.compute_attached_record_dependencies(process, top_app, doing_all, now,
            cycle_re_eval, compute_clients, &mut calculation)?;
        let value = &mut calculation.value;
        if value.adj == SERVICE_ADJ {
            if doing_all && !cycle_re_eval {
                let service_b = {
                    let mut counts = lock_unpoisoned(&self.service_adj_counts);
                    let service_b = counts.new_a_service_processes > counts.service_processes / 3;
                    counts.new_service_processes = counts.new_service_processes.wrapping_add(1);
                    service_b
                };
                process.set_oom_service_b(service_b);
                if !process.oom_is_service_b() {
                    if !self.app_profiler.is_last_memory_level_normal()
                        && process.oom_pss_profile().last_pss()
                            >= self.processes.cached_restore_threshold_kb() {
                        process.set_oom_service_high_ram(true);
                        process.set_oom_service_b(true);
                    } else {
                        let mut counts = lock_unpoisoned(&self.service_adj_counts);
                        counts.new_a_service_processes = counts.new_a_service_processes.wrapping_add(1);
                    }
                } else { process.set_oom_service_high_ram(false); }
            }
            if process.oom_is_service_b() { value.adj = SERVICE_B_ADJ; }
        }
        process.set_oom_raw_adjustment(value.adj);
        value.adj = process.modify_raw_oom_adj(value.adj);
        if value.adj > process.max_adj_for_oom() {
            value.adj = process.max_adj_for_oom();
            if value.adj <= PERCEPTIBLE_LOW_APP_ADJ { value.scheduling_group = SCHED_GROUP_DEFAULT; }
        }
        if value.proc_state >= PROCESS_STATE_BOUND_FOREGROUND_SERVICE
            && self.processes.shared_state().wakefulness() != 1 && !calculation.schedule_like_top_app
            && value.scheduling_group > SCHED_GROUP_RESTRICTED {
            value.scheduling_group = SCHED_GROUP_RESTRICTED;
        }
        if process.oom_has_foreground_services() {
            calculation.capability |= calculation.capability_from_fgs;
        }
        calculation.capability |= default_record_capability(process, value.proc_state);
        if value.proc_state > PROCESS_STATE_BOUND_FOREGROUND_SERVICE {
            calculation.capability &= !PROCESS_CAPABILITY_BFSL;
        }
        process.set_oom_current_adj(value.adj);
        process.set_oom_capability(calculation.capability);
        process.set_oom_current_scheduling_group(value.scheduling_group);
        process.set_oom_current_process_state(value.proc_state);
        process.set_oom_raw_process_state(value.proc_state);
        process.update_oom_last_invisible_time(value.visible_activities);
        process.set_oom_foreground_activities(value.foreground_activities);
        process.set_completed_oom_adj_sequence(self.adjustment_sequence.load(Ordering::Relaxed));
        process.set_oom_bound_by_non_bg_restricted_app(calculation.bound_by_non_bg_restricted);
        Ok(process.oom_state().cur_adj < calculation.previous_adj
            || process.oom_state().cur_proc_state < calculation.previous_proc_state
            || process.oom_state().cur_capability != calculation.previous_capability)
    }

    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)]
    fn compute_service_connection_adjustment(&self, process: &ProcessServiceReference,
        service: &super::services::ServiceRecordOomReference,
        connection: &super::services::ConnectionRecord, top_app: Option<&ProcessTopAppReference>,
        doing_all: bool, now: u64, cycle_re_eval: bool, compute_clients: bool,
        calculation: &mut AttachedRecordCalculation)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let binding_client = connection.client_for_oom();
        if binding_client.same_record(process) { return Ok(()); }
        let client = if process.is_sdk_sandbox_for_oom() {
            connection.attributed_client_for_oom().unwrap_or(binding_client)
        } else { binding_client };
        if compute_clients {
            self.compute_record_adjustment(&client, calculation.cached_adj, top_app,
                doing_all, now, cycle_re_eval, true)?;
        } else {
            client.set_oom_raw_adjustment(client.oom_state().cur_adj);
            client.set_oom_raw_process_state(client.oom_state().cur_proc_state);
        }
        let mut client_adj = client.oom_state().cur_raw_adj;
        let mut client_proc = client.oom_state().cur_raw_proc_state;
        let client_is_system = client_proc < PROCESS_STATE_TOP;
        calculation.bound_by_non_bg_restricted |= client.oom_state().cur_bound_by_non_bg_restricted_app
            || client_proc <= PROCESS_STATE_BOUND_TOP
            || (client_proc == PROCESS_STATE_FOREGROUND_SERVICE && !client.oom_state().background_restricted);
        if client.oom_should_not_freeze() { process.set_oom_should_not_freeze(true); }
        calculation.capability |= bfsl_record_capability(&client);
        let flags = connection.flags_for_oom();
        let has = |flag: u64| flags & flag != 0;
        let mut tracked_proc_state = false;
        if !has(BIND_WAIVE_PRIORITY) {
            if has(BIND_INCLUDE_CAPABILITIES) { calculation.capability |= client.oom_state().cur_capability; }
            if client.oom_state().cur_capability & PROCESS_CAPABILITY_POWER_RESTRICTED_NETWORK != 0
                && (client_proc > PROCESS_STATE_BOUND_FOREGROUND_SERVICE
                    || has(BIND_BYPASS_POWER_NETWORK_RESTRICTIONS)) {
                calculation.capability |= PROCESS_CAPABILITY_POWER_RESTRICTED_NETWORK;
            }
            if client.oom_state().cur_capability & PROCESS_CAPABILITY_USER_RESTRICTED_NETWORK != 0
                && client_proc <= PROCESS_STATE_IMPORTANT_FOREGROUND
                && has(BIND_BYPASS_USER_NETWORK_RESTRICTIONS) {
                calculation.capability |= PROCESS_CAPABILITY_USER_RESTRICTED_NETWORK;
            }
            if self.should_skip_due_to_cycle(process, &client, calculation.value.proc_state,
                calculation.value.adj, cycle_re_eval) { return Ok(()); }
            if client_proc >= PROCESS_STATE_CACHED_ACTIVITY { client_proc = PROCESS_STATE_CACHED_EMPTY; }
            let mut kind = None;
            if has(BIND_ALLOW_OOM_MANAGEMENT) {
                if client_adj < CACHED_APP_MIN_ADJ { process.set_oom_should_not_freeze(true); }
                if process.oom_has_shown_ui() && !process.cached_is_home_process(&self.app_profiler) {
                    if calculation.value.adj > client_adj { kind = Some("cch-bound-ui-services"); }
                    process.set_oom_cached(false);
                    client_adj = calculation.value.adj;
                    client_proc = calculation.value.proc_state;
                } else if now as i64 >= (service.last_activity() as i64).wrapping_add(
                    self.content_provider_policy.max_service_inactivity_millis()) {
                    if calculation.value.adj > client_adj { kind = Some("cch-bound-services"); }
                    client_adj = calculation.value.adj;
                }
            }
            if calculation.value.adj > client_adj {
                if process.oom_has_shown_ui() && !process.cached_is_home_process(&self.app_profiler)
                    && client_adj > PERCEPTIBLE_APP_ADJ {
                    if calculation.value.adj >= CACHED_APP_MIN_ADJ { kind = Some("cch-bound-ui-services"); }
                } else {
                    let mut lower_bound = VISIBLE_APP_ADJ;
                    let new_adj = if has(BIND_ABOVE_CLIENT | BIND_IMPORTANT) {
                        if client_adj >= PERSISTENT_SERVICE_ADJ { client_adj }
                        else {
                            calculation.value.scheduling_group = SCHED_GROUP_DEFAULT;
                            calculation.value.proc_state = PROCESS_STATE_PERSISTENT;
                            connection.track_proc_state(calculation.value.proc_state,
                                self.adjustment_sequence.load(Ordering::Relaxed))?;
                            tracked_proc_state = true;
                            PERSISTENT_SERVICE_ADJ
                        }
                    } else if has(BIND_NOT_PERCEPTIBLE) && client_adj <= PERCEPTIBLE_APP_ADJ
                        && { lower_bound = PERCEPTIBLE_LOW_APP_ADJ; calculation.value.adj >= lower_bound } {
                        PERCEPTIBLE_LOW_APP_ADJ
                    } else if has(BIND_ALMOST_PERCEPTIBLE) && !has(BIND_NOT_FOREGROUND)
                        && client_adj < PERCEPTIBLE_APP_ADJ
                        && { lower_bound = PERCEPTIBLE_APP_ADJ; calculation.value.adj >= lower_bound } {
                        PERCEPTIBLE_APP_ADJ + 1
                    } else if has(BIND_ALMOST_PERCEPTIBLE) && has(BIND_NOT_FOREGROUND)
                        && client_adj < PERCEPTIBLE_APP_ADJ
                        && { lower_bound = PERCEPTIBLE_MEDIUM_APP_ADJ + 2; calculation.value.adj >= lower_bound } {
                        PERCEPTIBLE_MEDIUM_APP_ADJ + 2
                    } else if has(BIND_NOT_VISIBLE) && client_adj < PERCEPTIBLE_APP_ADJ
                        && { lower_bound = PERCEPTIBLE_APP_ADJ; calculation.value.adj >= lower_bound } {
                        PERCEPTIBLE_APP_ADJ
                    } else if client_adj >= PERCEPTIBLE_APP_ADJ { client_adj }
                    else if has(BIND_TREAT_LIKE_VISIBLE_FOREGROUND_SERVICE) && client_adj <= VISIBLE_APP_ADJ
                        && calculation.value.adj > VISIBLE_APP_ADJ { VISIBLE_APP_ADJ }
                    else if calculation.value.adj > VISIBLE_APP_ADJ { client_adj.max(lower_bound) }
                    else { calculation.value.adj };
                    if !client.oom_state().cached { process.set_oom_cached(false); }
                    if calculation.value.adj > new_adj {
                        calculation.value.adj = new_adj;
                        process.set_oom_raw_adjustment(new_adj);
                        kind = Some("service");
                    }
                }
            }
            if !has(BIND_NOT_FOREGROUND | BIND_IMPORTANT_BACKGROUND) {
                let current_group = client.oom_state().current_scheduling_group;
                if current_group > calculation.value.scheduling_group {
                    calculation.value.scheduling_group = if has(BIND_IMPORTANT) { current_group }
                        else { SCHED_GROUP_DEFAULT };
                }
                match client_proc.cmp(&PROCESS_STATE_TOP) {
                    std::cmp::Ordering::Less => {
                        client_proc = if has(BIND_TREAT_LIKE_VISIBLE_FOREGROUND_SERVICE) { PROCESS_STATE_FOREGROUND_SERVICE }
                            else if has(BIND_FOREGROUND_SERVICE)
                                || (self.processes.shared_state().wakefulness() == 1
                                    && has(BIND_FOREGROUND_SERVICE_WHILE_AWAKE)) { PROCESS_STATE_BOUND_FOREGROUND_SERVICE }
                            else { PROCESS_STATE_IMPORTANT_FOREGROUND };
                    }
                    std::cmp::Ordering::Equal => {
                        client_proc = PROCESS_STATE_BOUND_TOP;
                        let source = self.processes.oom_compat_source()?;
                        if !client.cached_oom_compat_change(0, &source)? || has(BIND_INCLUDE_CAPABILITIES) {
                            calculation.capability |= client.oom_state().cur_capability;
                        }
                    }
                    std::cmp::Ordering::Greater => {}
                }
            } else if !has(BIND_IMPORTANT_BACKGROUND) {
                if client_proc < PROCESS_STATE_TRANSIENT_BACKGROUND { client_proc = PROCESS_STATE_TRANSIENT_BACKGROUND; }
            } else if client_proc < super::process::PROCESS_STATE_IMPORTANT_BACKGROUND {
                client_proc = super::process::PROCESS_STATE_IMPORTANT_BACKGROUND;
            }
            if calculation.value.scheduling_group < SCHED_GROUP_TOP_APP
                && has(BIND_SCHEDULE_LIKE_TOP_APP) && client_is_system {
                calculation.value.scheduling_group = SCHED_GROUP_TOP_APP;
                calculation.schedule_like_top_app = true;
            }
            if !tracked_proc_state {
                connection.track_proc_state(client_proc, self.adjustment_sequence.load(Ordering::Relaxed))?;
            }
            if calculation.value.proc_state > client_proc {
                calculation.value.proc_state = client_proc;
                process.set_oom_raw_process_state(client_proc);
                if kind.is_none() { kind = Some("service"); }
            }
            if calculation.value.proc_state < super::process::PROCESS_STATE_IMPORTANT_BACKGROUND
                && has(BIND_SHOWING_UI) {
                process.set_pending_ui_clean(true)?;
            }
            if let Some(kind) = kind {
                process.set_activity_oom_adj_type(kind);
                process.set_oom_service_adjustment_source(&client, client_proc, service);
            }
        } else if client_adj < CACHED_APP_MIN_ADJ { process.set_oom_should_not_freeze(true); }
        if has(BIND_TREAT_LIKE_ACTIVITY) { process.set_treated_like_activity(true); }
        let activity = connection.activity_for_oom();
        if has(BIND_ADJUST_WITH_ACTIVITY) {
            if let Some(activity) = activity {
                if calculation.value.adj > FOREGROUND_APP_ADJ && activity.is_activity_visible() {
                    calculation.value.adj = FOREGROUND_APP_ADJ;
                    process.set_oom_raw_adjustment(FOREGROUND_APP_ADJ);
                    if !has(BIND_NOT_FOREGROUND) {
                        calculation.value.scheduling_group = if has(BIND_IMPORTANT) {
                            super::process::SCHED_GROUP_TOP_APP_BOUND
                        } else { SCHED_GROUP_DEFAULT };
                    }
                    process.set_oom_cached(false);
                    process.set_activity_oom_adj_type("service");
                    process.set_oom_service_activity_adjustment_source(activity, calculation.value.proc_state, service);
                }
            }
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)]
    fn compute_attached_record_dependencies(&self, process: &ProcessServiceReference,
        top_app: Option<&ProcessTopAppReference>, doing_all: bool, now: u64,
        cycle_re_eval: bool, compute_clients: bool, calculation: &mut AttachedRecordCalculation)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if self.processes.is_backup_target_for_oom(process) {
            if calculation.value.adj > BACKUP_APP_ADJ {
                calculation.value.adj = BACKUP_APP_ADJ;
                if calculation.value.proc_state > PROCESS_STATE_TRANSIENT_BACKGROUND {
                    calculation.value.proc_state = PROCESS_STATE_TRANSIENT_BACKGROUND;
                }
                process.set_activity_oom_adj_type("backup");
                process.set_oom_cached(false);
            }
            if calculation.value.proc_state > super::process::PROCESS_STATE_BACKUP {
                calculation.value.proc_state = super::process::PROCESS_STATE_BACKUP;
                process.set_activity_oom_adj_type("backup");
            }
        }
        let service_count = process.running_service_count_for_oom();
        for index in (0..service_count).rev() {
            if !attached_dependency_can_improve(calculation.value) { break; }
            // killServicesLocked retains these members for a persistent process
            // while ServiceRecord.app is clear and restart is pending.
            let service = process.running_service_at(index);
            if service.start_requested() {
                process.set_oom_has_started_services(true);
                if calculation.value.proc_state > PROCESS_STATE_SERVICE {
                    calculation.value.proc_state = PROCESS_STATE_SERVICE;
                    process.set_activity_oom_adj_type("started-services");
                }
                if !service.keep_warming() && process.oom_has_shown_ui()
                    && !process.cached_is_home_process(&self.app_profiler) {
                    if calculation.value.adj > SERVICE_ADJ {
                        process.set_activity_oom_adj_type("cch-started-ui-services");
                    }
                } else {
                    if (service.keep_warming() || (now as i64)
                        < (service.last_activity() as i64).wrapping_add(
                            self.content_provider_policy.max_service_inactivity_millis()))
                        && calculation.value.adj > SERVICE_ADJ {
                        calculation.value.adj = SERVICE_ADJ;
                        process.set_activity_oom_adj_type("started-services");
                        process.set_oom_cached(false);
                    }
                    if calculation.value.adj > SERVICE_ADJ {
                        process.set_activity_oom_adj_type("cch-started-services");
                    }
                }
            }
            if service.is_foreground() {
                let types = service.foreground_service_type();
                if service.allow_while_in_use_permission_in_fgs() {
                    if types & FOREGROUND_SERVICE_TYPE_LOCATION != 0 {
                        calculation.capability_from_fgs |= PROCESS_CAPABILITY_FOREGROUND_LOCATION;
                    }
                    let source = self.processes.oom_compat_source()?;
                    if process.cached_oom_compat_change(1, &source)? {
                        if types & FOREGROUND_SERVICE_TYPE_CAMERA != 0 {
                            calculation.capability_from_fgs |= PROCESS_CAPABILITY_FOREGROUND_CAMERA;
                        }
                        if types & FOREGROUND_SERVICE_TYPE_MICROPHONE != 0 {
                            calculation.capability_from_fgs |= PROCESS_CAPABILITY_FOREGROUND_MICROPHONE;
                        }
                    } else {
                        calculation.capability_from_fgs |= PROCESS_CAPABILITY_FOREGROUND_CAMERA
                            | PROCESS_CAPABILITY_FOREGROUND_MICROPHONE;
                    }
                }
            }
            let group_count = service.connection_group_count();
            for group in (0..group_count).rev() {
                if !attached_dependency_can_improve(calculation.value) { break; }
                let connections = service.connections_at(group);
                let mut index = 0;
                while index < connections.len() && attached_dependency_can_improve(calculation.value) {
                    let connection = connections.get(index);
                    self.compute_service_connection_adjustment(process, &service, &connection,
                        top_app, doing_all, now, cycle_re_eval, compute_clients, calculation)?;
                    index += 1;
                }
            }
        }
        let provider_count = process.published_provider_count_for_oom();
        for index in (0..provider_count).rev() {
            if !attached_dependency_can_improve(calculation.value) { break; }
            let provider = process.published_provider_for_oom_at(index)?;
            for index in (0..provider.connection_count()).rev() {
                if !attached_dependency_can_improve(calculation.value) { break; }
                let connection = provider.connection_at(index)?;
                let client = connection.client_for_oom();
                if client.same_record(process) { continue; }
                if compute_clients {
                    self.compute_record_adjustment(&client, calculation.cached_adj, top_app,
                        doing_all, now, cycle_re_eval, true)?;
                } else {
                    client.set_oom_raw_adjustment(client.oom_state().cur_adj);
                    client.set_oom_raw_process_state(client.oom_state().cur_proc_state);
                }
                if self.should_skip_due_to_cycle(process, &client, calculation.value.proc_state,
                    calculation.value.adj, cycle_re_eval) { continue; }
                let client_adj = client.oom_state().cur_raw_adj;
                let mut client_proc = client.oom_state().cur_raw_proc_state;
                calculation.capability |= bfsl_record_capability(&client);
                if client_proc >= PROCESS_STATE_CACHED_ACTIVITY { client_proc = PROCESS_STATE_CACHED_EMPTY; }
                if client.oom_should_not_freeze() { process.set_oom_should_not_freeze(true); }
                calculation.bound_by_non_bg_restricted |= client.oom_state().cur_bound_by_non_bg_restricted_app
                    || client_proc <= PROCESS_STATE_BOUND_TOP
                    || (client_proc == PROCESS_STATE_FOREGROUND_SERVICE && !client.oom_state().background_restricted);
                let mut kind = None;
                if calculation.value.adj > client_adj {
                    if process.oom_has_shown_ui() && !process.cached_is_home_process(&self.app_profiler)
                        && client_adj > PERCEPTIBLE_APP_ADJ {
                        kind = Some("cch-ui-provider");
                    } else {
                        calculation.value.adj = client_adj.max(FOREGROUND_APP_ADJ);
                        process.set_oom_raw_adjustment(calculation.value.adj);
                        kind = Some("provider");
                    }
                    process.set_oom_cached(process.oom_state().cached & client.oom_state().cached);
                }
                if client_proc <= PROCESS_STATE_FOREGROUND_SERVICE {
                    if kind.is_none() { kind = Some("provider"); }
                    client_proc = if client_proc == PROCESS_STATE_TOP { PROCESS_STATE_BOUND_TOP }
                        else { PROCESS_STATE_BOUND_FOREGROUND_SERVICE };
                }
                connection.track_proc_state(client_proc, self.adjustment_sequence.load(Ordering::Relaxed))?;
                if calculation.value.proc_state > client_proc {
                    calculation.value.proc_state = client_proc;
                    process.set_oom_raw_process_state(client_proc);
                }
                if client.oom_state().current_scheduling_group > calculation.value.scheduling_group {
                    calculation.value.scheduling_group = SCHED_GROUP_DEFAULT;
                }
                if let Some(kind) = kind {
                    process.set_activity_oom_adj_type(kind);
                    process.set_oom_provider_adjustment_source(&client, client_proc, &provider);
                }
            }
            if provider.has_external_process_handles() {
                if calculation.value.adj > FOREGROUND_APP_ADJ {
                    calculation.value.adj = FOREGROUND_APP_ADJ;
                    process.set_oom_raw_adjustment(calculation.value.adj);
                    calculation.value.scheduling_group = SCHED_GROUP_DEFAULT;
                    process.set_oom_cached(false);
                    process.set_activity_oom_adj_type("ext-provider");
                    process.set_oom_provider_adjustment_target(&provider);
                }
                if calculation.value.proc_state > PROCESS_STATE_IMPORTANT_FOREGROUND {
                    calculation.value.proc_state = PROCESS_STATE_IMPORTANT_FOREGROUND;
                    process.set_oom_raw_process_state(calculation.value.proc_state);
                }
            }
        }
        if process.oom_last_provider_time() > 0
            && (process.oom_last_provider_time() as i64).wrapping_add(
                self.content_provider_policy.content_provider_retain_time_millis()) > now as i64 {
            if calculation.value.adj > PREVIOUS_APP_ADJ {
                calculation.value.adj = PREVIOUS_APP_ADJ;
                calculation.value.scheduling_group = SCHED_GROUP_BACKGROUND;
                process.set_oom_cached(false);
                process.set_activity_oom_adj_type("recent-provider");
            }
            if calculation.value.proc_state > PROCESS_STATE_LAST_ACTIVITY {
                calculation.value.proc_state = PROCESS_STATE_LAST_ACTIVITY;
                process.set_activity_oom_adj_type("recent-provider");
            }
        }
        if calculation.value.proc_state >= PROCESS_STATE_CACHED_EMPTY {
            if process.oom_has_client_activities() {
                calculation.value.proc_state = PROCESS_STATE_CACHED_ACTIVITY_CLIENT;
                process.set_activity_oom_adj_type("cch-client-act");
            } else if process.oom_service_fields().treat_like_activity {
                calculation.value.proc_state = PROCESS_STATE_CACHED_ACTIVITY;
                process.set_activity_oom_adj_type("cch-as-act");
            }
        }
        Ok(())
    }

    // Original partial invocation passes its directed list. A null list in the same
    // updateOomAdjInnerLSP body selects the real live full LRU, not a snapshot graph.
    #[cfg(target_os = "android")]
    fn update_reachable_records(&self, reason: i32, top_app: Option<&ProcessTopAppReference>,
        processes: &[ProcessServiceReference], uids: &[UidRecordHandle], potential_cycles: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        self.update_records(reason, top_app, Some(processes), Some(uids), potential_cycles, false)
    }

    #[cfg(target_os = "android")]
    fn record_for_update(&self, processes: Option<&[ProcessServiceReference]>, index: usize)
        -> Result<ProcessServiceReference, CallbackFailure> {
        match processes {
            Some(processes) => Ok(processes[index].clone()),
            None => self.processes.lru_record_for_oom_checked(index)?.retained_service_reference(),
        }
    }

    #[cfg(target_os = "android")]
    #[allow(clippy::too_many_arguments)] // Original updateOomAdjInnerLSP's nullable lists/flags.
    fn update_records(&self, reason: i32, top_app: Option<&ProcessTopAppReference>,
        processes: Option<&[ProcessServiceReference]>, uids: Option<&[UidRecordHandle]>,
        potential_cycles: bool, start_profiling: bool) -> Result<(), CallbackFailure> {
        if start_profiling {
            native_framework::native_trace_client::trace_begin(1 << 6, Some(oom_reason_name(reason)));
            self.oom_adj_profiler.oom_adj_started();
        }
        let now = uptime_millis();
        let now_elapsed = native_framework::native_handler_runtime::elapsed_realtime_millis();
        let old_time = (now as i64).wrapping_sub(self.content_provider_policy.max_empty_time_millis());
        let full_update = processes.is_none();
        let num_processes = processes.map_or_else(|| self.processes.lru_record_count_for_oom(),
            <[ProcessServiceReference]>::len);
        let active_uids;
        let uids = match uids {
            Some(uids) => uids,
            None => {
                // Original mActiveUids -> mTmpUidRecords copies the UidRecord references
                // before reset/compute. Reentrant removal cannot replace these objects.
                active_uids = self.uid_state.retained_active_uid_records_for_oom();
                &active_uids
            }
        };
        for uid in uids.iter().rev() { uid.reset_oom_state(); }
        let sequence = self.adjustment_sequence.fetch_add(1, Ordering::Relaxed) + 1;
        if full_update {
            let mut counts = lock_unpoisoned(&self.service_adj_counts);
            counts.new_service_processes = 0;
            counts.new_a_service_processes = 0;
        }
        let compute_clients = full_update || potential_cycles;
        for index in (0..num_processes).rev() {
            let process = self.record_for_update(processes, index)?;
            process.set_reachable_for_oom(false);
            if process.oom_computation_sequences().0 != sequence {
                process.reset_oom_reachable_info();
            }
        }
        self.clear_process_cycles();
        let mut retry_cycles = false;
        for index in (0..num_processes).rev() {
            let process = self.record_for_update(processes, index)?;
            if !process.is_killed_by_am() && process.application_thread_for_oom().is_some() {
                process.clear_oom_proc_state_changed();
                process.set_last_oom_adj_change_reason(reason);
                self.compute_record_adjustment(&process, UNKNOWN_ADJ, top_app, full_update,
                    now, false, compute_clients)?;
                retry_cycles |= process.oom_contains_cycle();
                process.set_completed_oom_adj_sequence(sequence);
            }
        }
        self.maybe_rerank_lru_cached_apps()?;
        if compute_clients {
            let mut cycle_count = 0;
            while retry_cycles && cycle_count < 10 {
                cycle_count += 1;
                retry_cycles = false;
                for index in 0..num_processes {
                    let process = self.record_for_update(processes, index)?;
                    if !process.is_killed_by_am() && process.application_thread_for_oom().is_some()
                        && process.oom_contains_cycle() {
                        let (adj, completed) = process.oom_computation_sequences();
                        process.set_oom_adj_sequence(adj - 1);
                        process.set_completed_oom_adj_sequence(completed - 1);
                    }
                }
                for index in 0..num_processes {
                    let process = self.record_for_update(processes, index)?;
                    if !process.is_killed_by_am() && process.application_thread_for_oom().is_some()
                        && process.oom_contains_cycle()
                        && self.compute_record_adjustment(&process, UNKNOWN_ADJ, top_app, true,
                            now, true, true)? {
                        retry_cycles = true;
                    }
                }
            }
        }
        self.clear_process_cycles();
        let lru = self.processes.retained_lru_processes_for_oom()?;
        self.assign_cached_adjustments_for_records(&lru)?;
        drop(lru);
        *lock_unpoisoned(&self.cached_adj_counts) = CachedAdjCounts::default();
        let all_changed = self.update_and_trim_records(now, now_elapsed, old_time, uids, reason)?;
        self.finish_updated_process_records(all_changed, now)?;
        self.update_uid_records_for_oom(uids, now_elapsed)?;
        self.update_process_tracking_associations(sequence)?;
        if start_profiling {
            self.oom_adj_profiler.oom_adj_ended();
            native_framework::native_trace_client::trace_end(1 << 6);
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn finish_updated_process_records(&self, all_changed: bool, now: u64)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        {
            let mut counts = lock_unpoisoned(&self.service_adj_counts);
            counts.service_processes = counts.new_service_processes;
        }
        let activity = self.activity_for_oom()?;
        if activity.always_finish_activities() {
            // The original positive scheduleDestroyAllActivities consumer is not admitted by
            // a constructor-false Home run. Do not silently discard its actual live true value.
            return Err(CallbackFailure::new(OomAdjUnpairedBranch(
                "ATMI.scheduleDestroyAllActivities(always-finish) is unpaired")));
        }
        if all_changed {
            let lowered = self.app_profiler.process_stats_lease()?.is_mem_factor_lowered();
            // Modern trim returns false; the actual legacy/non-forced policy stays in its
            // existing AppProfiler owner and remains unimplemented, not fixed to false here.
            self.app_profiler.request_pss_all_procs_lpr(now, false, lowered)?;
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn update_process_tracking_associations(&self, sequence: i64)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let stats = self.app_profiler.process_stats_lease()?;
        stats.with_lock(&|| {
            let now = uptime_millis();
            if stats.should_write_now(now) {
                // Original ProcStatsRunnable runs on AMS's MainHandler. Its strong lease
                // retains this same ProcessStats owner until dispatch/message retirement.
                let stats_for_write = stats.clone();
                use native_framework::native_handler_runtime::{HandlerError, HandlerExecutor};
                match HandlerExecutor::new(&self.am_handler).execute_fallible(move ||
                    stats_for_write.write_state_async()) {
                    Ok(()) | Err(HandlerError::QueueClosed) => {}, // Handler.post's ignored false.
                    Err(HandlerError::CallbackFailed(failure)) => return Err(failure),
                    Err(error) => return Err(CallbackFailure::new(error)),
                }
            }
            stats.update_tracking_associations(sequence, now)
        })
    }

    // Original updateAndTrimProcessLSP: captured size with reverse live LRU indexing.
    // A synchronous application-thread call cannot substitute a replacement ProcessMap row
    // for this visit's retained original record, or turn the remaining LRU into a snapshot.
    #[cfg(target_os = "android")]
    fn update_and_trim_records(&self, now: u64, now_elapsed: u64, old_time: i64,
        _uids: &[UidRecordHandle], reason: i32)
        -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        let num_lru = self.processes.lru_record_count_for_oom();
        let do_kill = self.should_kill_excessive_processes(now);
        if !do_kill && self.next_no_kill_debug_message_time.load(Ordering::Relaxed) < now as i64 {
            native_framework::native_log_output::debug_record(
                native_framework::native_log_output::SYSTEM, "OomAdjuster",
                "Not killing cached processes");
            self.next_no_kill_debug_message_time.store((now as i64).wrapping_add(5_000),
                Ordering::Relaxed);
        }
        let empty_limit = if do_kill { self.content_provider_policy.cur_max_empty_processes() }
            else { i32::MAX };
        let cached_limit = if do_kill {
            self.content_provider_policy.cur_max_cached_processes().wrapping_sub(empty_limit)
        } else { i32::MAX };
        let mut last_cached_group = 0;
        let mut last_cached_group_uid = 0;
        let mut num_cached = 0_i32;
        let mut extra_group = 0_i32;
        let mut num_empty = 0_i32;
        let mut num_trimming = 0_i32;
        let proactive = self.content_provider_policy.proactive_kills_enabled();
        let low_swap_threshold = f64::from(self.content_provider_policy.low_swap_threshold_percent());
        let free_swap = if proactive { super::cached_app_optimizer::get_free_swap_percent() }
            else { 1.0 };
        let mut lru_cached_app = None;
        for index in (0..num_lru).rev() {
            let process = self.processes.lru_record_for_oom_checked(index)?.retained_service_reference()?;
            if process.is_killed_by_am() || process.application_thread_for_oom().is_none()
                || process.pending_finish_attach_for_oom() { continue; }
            if process.oom_computation_sequences().1 == self.adjustment_sequence.load(Ordering::Relaxed) {
                self.apply_target_adjustment(&process, true, now, now_elapsed, reason)?;
            }
            match process.oom_state().cur_proc_state {
                PROCESS_STATE_CACHED_ACTIVITY | PROCESS_STATE_CACHED_ACTIVITY_CLIENT => {
                    lock_unpoisoned(&self.cached_adj_counts).cached_hidden += 1;
                    num_cached = num_cached.wrapping_add(1);
                    let group = process.oom_service_fields().connection_group;
                    if group != 0 {
                        if last_cached_group_uid == process.application_uid()
                            && last_cached_group == group {
                            extra_group = extra_group.wrapping_add(1);
                        } else {
                            last_cached_group_uid = process.application_uid();
                            last_cached_group = group;
                        }
                    } else { last_cached_group_uid = 0; last_cached_group = 0; }
                    if num_cached.wrapping_sub(extra_group) > cached_limit {
                        self.processes.kill_other_process_for_oom(&process,
                            &format!("cached #{num_cached}"), "too many cached", 2)?;
                    } else if proactive { lru_cached_app = Some(process.clone()); }
                }
                PROCESS_STATE_CACHED_EMPTY => {
                    if num_empty > self.content_provider_policy.cur_trim_empty_processes()
                        && process.last_activity_time_for_oom() < old_time {
                        let seconds = (now as i64)
                            .wrapping_sub(process.last_activity_time_for_oom()) / 1_000;
                        self.processes.kill_other_process_for_oom(&process,
                            &format!("empty for {seconds}s"), "empty for too long", 4)?;
                    } else {
                        num_empty = num_empty.wrapping_add(1);
                        if num_empty > empty_limit {
                            self.processes.kill_other_process_for_oom(&process,
                                &format!("empty #{num_empty}"), "too many empty", 3)?;
                        } else if proactive { lru_cached_app = Some(process.clone()); }
                    }
                }
                _ => lock_unpoisoned(&self.cached_adj_counts).non_cached += 1,
            }
            if process.is_isolated_for_oom() && process.running_services().is_empty()
                && !process.has_isolated_entry_point_for_oom() {
                self.processes.kill_other_process_for_oom(&process,
                    "isolated not needed", "isolated not needed", 17)?;
            } else if process.is_sdk_sandbox_for_oom() && process.running_services().is_empty()
                && !process.has_active_instrumentation_for_oom() {
                self.processes.kill_other_process_for_oom(&process,
                    "sandbox not needed", "sandbox not needed", 28)?;
            } else {
                // Original aggregation here does not re-test killedByAm after the excess kill.
                self.aggregate_process_uid(&process, now)?;
            }
            if process.oom_state().cur_proc_state >= PROCESS_STATE_HOME && !process.is_killed_by_am() {
                num_trimming = num_trimming.wrapping_add(1);
            }
        }
        if proactive && do_kill && free_swap < low_swap_threshold {
            if let Some(process) = lru_cached_app {
                if free_swap < *lock_unpoisoned(&self.last_free_swap_percent) {
                    self.processes.kill_other_process_for_oom(&process,
                        "swap low and too many cached", "swap low and too many cached", 2)?;
                }
            }
        }
        *lock_unpoisoned(&self.last_free_swap_percent) = free_swap;
        self.app_profiler.update_low_mem_state_lsp(num_cached, num_empty, num_trimming, now,
            self.content_provider_policy.as_ref(), self.application_threads.as_ref())
    }

    #[cfg(target_os = "android")]
    fn assign_tiered_cached_adjustments(&self, lru: &[ProcessServiceReference])
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // API-34 assignCachedAdjIfNecessary takes a fresh uptime sample here,
        // independently of the enclosing compute/update invocation's timestamp.
        let now = uptime_millis() as i64;
        for process in lru.iter().rev() {
            if process.is_killed_by_am() || process.application_thread_for_oom().is_none()
                || process.oom_state().cur_adj < UNKNOWN_ADJ {
                continue;
            }
            let increment = if process.oom_freeze_exempt() {
                0
            } else if process.oom_state().set_adj >= CACHED_APP_MIN_ADJ
                && (process.oom_last_state_time() as i64).wrapping_add(
                    self.content_provider_policy.tiered_cached_adj_decay_time_millis()) < now {
                50
            } else {
                10
            };
            let raw_adj = CACHED_APP_MIN_ADJ + increment;
            process.set_oom_raw_adjustment(raw_adj);
            process.set_oom_current_adj(process.modify_raw_oom_adj(raw_adj));
        }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn assign_cached_adjustments_for_records(&self, lru: &[ProcessServiceReference])
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if self.content_provider_policy.use_tiered_cached_adj() {
            return self.assign_tiered_cached_adjustments(lru);
        }
        let mut cur_cached_adj = CACHED_APP_MIN_ADJ;
        let mut next_cached_adj = cur_cached_adj + CACHED_APP_IMPORTANCE_LEVELS * 2;
        let mut cur_cached_importance_adj = 0;
        let mut cur_empty_adj = CACHED_APP_MIN_ADJ + CACHED_APP_IMPORTANCE_LEVELS;
        let mut next_empty_adj = cur_empty_adj + CACHED_APP_IMPORTANCE_LEVELS * 2;
        let empty_limit = self.content_provider_policy.cur_max_empty_processes();
        let cached_limit = self.content_provider_policy.cur_max_cached_processes()
            .wrapping_sub(empty_limit);
        let previous_counts = *lock_unpoisoned(&self.cached_adj_counts);
        let cached_hidden = previous_counts.cached_hidden as i32;
        let mut num_empty = (lru.len() as i32).wrapping_sub(previous_counts.non_cached as i32)
            .wrapping_sub(cached_hidden);
        if num_empty > cached_limit { num_empty = cached_limit; }
        let slots = CACHED_ADJ_NUM_SLOTS as i32;
        let cached_factor = ((if cached_hidden > 0 {
            cached_hidden.wrapping_add(slots - 1)
        } else { 1 }) / slots).max(1);
        let empty_factor = (num_empty.wrapping_add(slots - 1) / slots).max(1);
        let mut step_cached = -1;
        let mut step_empty = -1;
        let mut last_cached_group = 0;
        let mut last_cached_group_importance = 0;
        let mut last_cached_group_uid = 0;
        for process in lru.iter().rev() {
            if process.is_killed_by_am() || process.application_thread_for_oom().is_none() {
                continue;
            }
            let state = process.oom_state();
            if state.cur_adj < UNKNOWN_ADJ { continue; }
            let raw_adj = match state.cur_proc_state {
                PROCESS_STATE_CACHED_ACTIVITY | PROCESS_STATE_CACHED_ACTIVITY_CLIENT
                    | PROCESS_STATE_CACHED_RECENT => {
                    let mut in_group = false;
                    let services = process.oom_service_fields();
                    if services.connection_group != 0 {
                        if last_cached_group_uid == process.key().uid
                            && last_cached_group == services.connection_group {
                            if services.connection_importance > last_cached_group_importance {
                                last_cached_group_importance = services.connection_importance;
                                if cur_cached_adj < next_cached_adj && cur_cached_adj < CACHED_APP_MAX_ADJ {
                                    cur_cached_importance_adj += 1;
                                }
                            }
                            in_group = true;
                        } else {
                            last_cached_group_uid = process.key().uid;
                            last_cached_group = services.connection_group;
                            last_cached_group_importance = services.connection_importance;
                        }
                    }
                    if !in_group && cur_cached_adj != next_cached_adj {
                        step_cached += 1;
                        cur_cached_importance_adj = 0;
                        if step_cached >= cached_factor {
                            step_cached = 0;
                            cur_cached_adj = next_cached_adj;
                            next_cached_adj = (next_cached_adj + CACHED_APP_IMPORTANCE_LEVELS * 2)
                                .min(CACHED_APP_MAX_ADJ);
                        }
                    }
                    cur_cached_adj + cur_cached_importance_adj
                }
                _ => {
                    if cur_empty_adj != next_empty_adj {
                        step_empty += 1;
                        if step_empty >= empty_factor {
                            step_empty = 0;
                            cur_empty_adj = next_empty_adj;
                            next_empty_adj = (next_empty_adj + CACHED_APP_IMPORTANCE_LEVELS * 2)
                                .min(CACHED_APP_MAX_ADJ);
                        }
                    }
                    cur_empty_adj
                }
            };
            process.set_oom_raw_adjustment(raw_adj);
            process.set_oom_current_adj(process.modify_raw_oom_adj(raw_adj));
        }
        Ok(())
    }

    // Original ProcessStateRecord.computeOomAdjFromActivitiesIfNecessary. A later
    // use within the same calculation reads the actual mState cache, not WM again.
    fn compute_activity_adjustment(&self, process: &ProcessServiceReference,
        value: ProcessActivityOomAdjustment, process_state_cur_top: i32)
        -> ProcessActivityOomAdjustment {
        if let Some(cached) = process.cached_activity_adjustment() { return cached; }
        let mut callback = ComputeOomAdjWindowCallback {
            process, value, process_state_cur_top,
        };
        let min_layer = process.compute_oom_adj_from_activities(&mut callback)
            .min(VISIBLE_APP_LAYER_MAX);
        if callback.value.adj == VISIBLE_APP_ADJ { callback.value.adj += min_layer; }
        process.cache_activity_adjustment(callback.value);
        callback.value
    }

    // Original downstream BFS. ProcessRecord.mState supplies the one reachable flag;
    // the queue/list root actual records, never substitute process-name map entries.
    #[cfg(target_os = "android")]
    fn collect_reachable_processes(&self, targets: &[ProcessServiceReference])
        -> Result<(Vec<ProcessServiceReference>, Vec<UidRecordHandle>, bool),
            native_framework::native_handler_runtime::CallbackFailure> {
        let mut queue = VecDeque::new();
        let mut processes = Vec::new();
        let mut uids = BTreeMap::new();
        for process in targets {
            process.set_reachable_for_oom(true);
            queue.push_back(process.clone());
        }
        let mut contains_cycle = false;
        while let Some(process) = queue.pop_front() {
            processes.push(process.clone());
            if let Some(uid) = process.uid_record_for_oom()? { uids.insert(uid.uid(), uid); }
            for index in (0..process.service_connection_count()).rev() {
                let connection = process.service_connection_at(index).ok_or_else(||
                    native_framework::native_handler_runtime::CallbackFailure::new(
                        std::io::Error::new(std::io::ErrorKind::Other,
                            "PSR changed during original reachable traversal")))?;
                let dependency = self.processes.shared_state().lock().services
                    .reachable_dependency_for_connection(&connection)?;
                let Some((server, flags)) = dependency else { continue; };
                let max_adj = server.max_adj_for_oom();
                if server.same_record(&process)
                    || (SYSTEM_ADJ..FOREGROUND_APP_ADJ).contains(&max_adj) {
                    continue;
                }
                let reachable = server.reachable_for_oom();
                contains_cycle |= reachable;
                if reachable { continue; }
                // The cycle observation precedes waive-priority filtering in AOSP.
                if flags & BIND_WAIVE_PRIORITY != 0
                    && flags & (BIND_TREAT_LIKE_ACTIVITY | BIND_ADJUST_WITH_ACTIVITY) == 0 {
                    continue;
                }
                queue.push_back(server.clone());
                server.set_reachable_for_oom(true);
            }
            for index in (0..process.provider_connection_count()).rev() {
                let connection = process.provider_connection_at(index)?;
                let Some(provider) = connection.server() else { continue; };
                let max_adj = provider.max_adj_for_oom();
                if provider.same_record(&process)
                    || (SYSTEM_ADJ..FOREGROUND_APP_ADJ).contains(&max_adj) {
                    continue;
                }
                let reachable = provider.reachable_for_oom();
                contains_cycle |= reachable;
                if reachable { continue; }
                queue.push_back(provider.clone());
                provider.set_reachable_for_oom(true);
            }
            let sandboxes = self.processes.sdk_sandboxes_for_oom(process.key().uid);
            for sandbox in sandboxes.into_iter().rev() {
                let reachable = sandbox.reachable_for_oom();
                contains_cycle |= reachable;
                if reachable { continue; }
                queue.push_back(sandbox.clone());
                sandbox.set_reachable_for_oom(true);
            }
            if process.is_sdk_sandbox() {
                // AppBindRecord.attributedClient is distinct from both incoming count
                // and binding.client. Its actual retained association must be paired
                // before this non-Home branch can be called; it is never fake empty.
                return Err(native_framework::native_handler_runtime::CallbackFailure::new(
                    std::io::Error::new(std::io::ErrorKind::Unsupported,
                        "SDK sandbox attributed-client reachable suffix is not paired")));
            }
        }
        processes.reverse();
        Ok((processes, uids.into_values().collect(), contains_cycle))
    }

    #[cfg(target_os = "android")]
    fn perform_update(&self, reason: Option<i32>) -> Result<(), CallbackFailure> {
        // API-34 performUpdateOomAdjLSP: getTopApp (including its original BatteryStats
        // observation) precedes clear and the two AppProfiler writes. No Rust field guard
        // is held during that call or while the removed targets release their source leases.
        let top_app = self.top_app_for_target()?;
        let previous = std::mem::take(&mut lock_unpoisoned(&self.updates).pending_processes);
        drop(previous);
        self.app_profiler.reset_activity_process_observations();
        self.update_records(reason.unwrap_or(0), top_app.as_ref(), None, None, true, true)
    }

    #[cfg(not(target_os = "android"))]
    fn perform_update(&self, reason: Option<i32>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if let Some(reason) = reason {
            native_framework::native_trace_client::trace_begin(1 << 6, Some(oom_reason_name(reason)));
        }
        // The Native graph has one aggregate update pass. Profile that pass at the original
        // OomAdjuster boundary; target and pending callers share this same AMS instance.
        self.oom_adj_profiler.oom_adj_started();
        let previous_counts = *lock_unpoisoned(&self.cached_adj_counts);
        let now = uptime_millis();
        let do_kill_excessive_processes = self.should_kill_excessive_processes(now);
        let (actions, next_counts, low_mem_counts) = {
            let state = self.processes.shared_state();
            let mut global = state.lock();
            self.prepare_update_locked(
                &mut global,
                previous_counts,
                now,
                true,
                do_kill_excessive_processes,
                reason,
            )
        };

        *lock_unpoisoned(&self.cached_adj_counts) = next_counts;

        self.apply_actions(&actions, now, true)?;
        let low_mem_counts = low_mem_counts.expect("full OOM update has low-memory counts");
        self.app_profiler.update_low_mem_state_lsp(
            low_mem_counts.cached as i32,
            low_mem_counts.empty as i32,
            low_mem_counts.trimming as i32,
            now,
            self.content_provider_policy.as_ref(),
            self.application_threads.as_ref(),
        )?;
        self.publish_uid_states();
        self.oom_adj_profiler.oom_adj_ended();
        // Original traceEnd follows successful profiler completion, not a Rust finally on error.
        if reason.is_some() { native_framework::native_trace_client::trace_end(1 << 6); }
        Ok(())
    }

    fn prepare_update_locked(
        &self,
        global: &mut ActivityManagerState,
        previous_counts: CachedAdjCounts,
        now: u64,
        select_kills: bool,
        do_kill_excessive_processes: bool,
        oom_reason: Option<i32>,
    ) -> (Vec<ApplyAction>, CachedAdjCounts, Option<LowMemProcessCounts>) {
        let adjustment_sequence = self.adjustment_sequence.fetch_add(1, Ordering::Relaxed) + 1;
        let content_provider_retain_time_millis = self.content_provider_policy
            .content_provider_retain_time_millis();
        let snapshots = global.processes.lru_snapshots();
        let mut service_facts = BTreeMap::new();
        let mut provider_facts = BTreeMap::new();
        let mut computed = BTreeMap::new();
        // Match the original newest-to-oldest LRU walk for the per-record reason write.
        for process in snapshots.iter().rev() {
            if let Some(reason) = oom_reason {
                global.processes.set_last_oom_adj_change_reason_if_running(&process.key, reason);
            }
            let services = global.services.oom_facts_for_process(&process.key, now);
            let broadcast = global.broadcasts.oom_facts_for_process(&process.key);
            let backing_up = global
                .backup_records
                .is_target_process(process, global.processes.hosting_backup(process));
            let mut process_state = compute_base_process_state(
                process,
                &services,
                broadcast.receiving,
                broadcast.scheduling_group,
                now,
            );
            if backing_up {
                apply_backup_state(&mut process_state);
            }
            computed.insert(process.key.clone(), process_state);
            service_facts.insert(process.key.clone(), services);
            provider_facts.insert(
                process.key.clone(),
                global.processes.content_provider_oom_facts(&process.key),
            );
        }
        // Services and providers form one ProcessRecord dependency graph. Alternate their
        // monotonic traversals so a service->provider (or provider->service) cycle converges in
        // the same update rather than requiring a later unrelated AMS event.
        for _ in 0..snapshots.len().max(1) {
            let mut showing_ui = BTreeSet::new();
            propagate_bound_services(&snapshots, &service_facts, &mut computed, now,
                &mut showing_ui);
            // ProcessProfileRecord.setPendingUiClean is an in-process field/WPC write during
            // the original connection traversal, before provider propagation and apply.
            for key in showing_ui {
                global.processes.set_pending_ui_clean_for(&key).unwrap_or_else(|error|
                    panic!("ProcessRecord.setPendingUiClean: {error}"));
            }
            propagate_content_providers(
                &snapshots,
                &provider_facts,
                &mut computed,
                now,
                content_provider_retain_time_millis,
            );
        }
        finalize_process_states(&snapshots, &service_facts, &mut computed);
        if let Some(associations) = lock_unpoisoned(&self.content_provider_associations).clone() {
            for provider in &snapshots {
                let Some(facts) = provider_facts.get(&provider.key) else {
                    continue;
                };
                for client in &facts.clients {
                    let Some(client_state) = computed.get(&client.key) else {
                        continue;
                    };
                    let process_state = if client_state.proc_state >= PROCESS_STATE_CACHED_ACTIVITY
                    {
                        PROCESS_STATE_CACHED_EMPTY
                    } else if client_state.proc_state == PROCESS_STATE_TOP {
                        PROCESS_STATE_BOUND_TOP
                    } else if client_state.proc_state <= PROCESS_STATE_FOREGROUND_SERVICE {
                        PROCESS_STATE_BOUND_FOREGROUND_SERVICE
                    } else {
                        client_state.proc_state
                    };
                    associations.track_content_provider_process_state(
                        client,
                        provider,
                        process_state,
                        adjustment_sequence,
                    );
                }
            }
        }
        assign_cached_adj_if_necessary(&snapshots, &service_facts, &mut computed,
            previous_counts, self.content_provider_policy.as_ref());
        apply_service_adj_modifiers(&service_facts, &mut computed);

        let next_counts = count_process_types(&snapshots, &computed);
        let (mut kill_reasons, low_mem_counts) = if select_kills {
            let (reasons, counts) = select_processes_to_trim(
                &snapshots,
                &global.processes,
                &service_facts,
                &computed,
                now,
                do_kill_excessive_processes,
                self.content_provider_policy.as_ref(),
            );
            (reasons, Some(counts))
        } else {
            (BTreeMap::new(), None)
        };
        let mut actions = Vec::new();
        for process in snapshots.into_iter().rev() {
            let Some(next) = computed.remove(&process.key) else {
                continue;
            };
            let expected = process.clone();
            let changed = global
                .processes
                .update_process_state_if_current(&expected, |state| {
                    set_current_state(state, &next);
                    // Nonpersistent computeOomAdjLSP writes false. The persistent branch's
                    // top-UI/visible-activity/wakefulness producers remain a distinct gate.
                    state.system_no_ui = if process.persistent { None } else { Some(false) };
                });
            if changed.is_some() {
                let kill_reason = kill_reasons.remove(&process.key).and_then(|reason| {
                    global
                        .processes
                        .mark_killed_by_am_if_current(&expected)
                        .then_some(reason)
                });
                actions.push(ApplyAction {
                    process,
                    computed: next,
                    kill_reason,
                });
            }
        }
        (actions, next_counts, low_mem_counts)
    }

    fn apply_actions(&self, actions: &[ApplyAction], now: u64, doing_all: bool)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        for action in actions {
            self.apply_process_state(action, now, doing_all)?;
            if let Some(reason) = action.kill_reason.as_deref() {
                self.processes.kill_marked_process(&action.process, reason)?;
            }
        }
        Ok(())
    }

    fn should_kill_excessive_processes(&self, now_uptime_millis: u64) -> bool {
        let process_limit_source = lock_unpoisoned(&self.process_limit_source).clone();
        let last_user_unlocking = process_limit_source.as_ref()
            .map(|source| source.last_user_unlocking_uptime_millis())
            .unwrap_or(0);
        if last_user_unlocking == 0 {
            return !self.content_provider_policy.no_kill_cached_processes_until_boot_completed();
        }
        (last_user_unlocking as i64).wrapping_add(
            self.content_provider_policy.no_kill_cached_processes_post_boot_completed_duration_millis())
            <= now_uptime_millis as i64
    }

    fn apply_process_state(&self, action: &ApplyAction, now: u64, doing_all: bool)
        -> Result<(), CallbackFailure> {
        let old = &action.process.process_state;
        let next = &action.computed;
        if action.process.pid > 0 && old.set_adj != next.adj {
            if let Err(message) =
                self.kernel
                    .set_oom_adj(action.process.pid, action.process.key.uid, next.adj)
            {
                lock_unpoisoned(&self.diagnostics).push(OomAdjusterDiagnostic::SetOomAdjFailed {
                    pid: action.process.pid,
                    adjustment: next.adj,
                    message,
                });
            }
        }
        let process_group_enqueued =
            if action.process.pid > 0 && old.set_sched_group != next.scheduling_group {
                match self.kernel.schedule_process_group(
                    action.process.pid,
                    &action.process.key.process_name,
                    next.scheduling_group,
                ) {
                    Ok(()) => true,
                    Err(message) => {
                        lock_unpoisoned(&self.diagnostics).push(
                            OomAdjusterDiagnostic::SetProcessGroupFailed {
                                pid: action.process.pid,
                                scheduling_group: next.scheduling_group,
                                message,
                            },
                        );
                        false
                    }
                }
            } else {
                true
            };
        if old.reported_proc_state != next.proc_state {
            let controller = {
                let state = self.processes.shared_state();
                let mut global = state.lock();
                global.processes.set_reported_proc_state_if_current(
                    &action.process, next.proc_state)
            };
            let Some(controller) = controller else { return Ok(()); };
            controller.set_reported_proc_state(next.proc_state)?;
            if let Some(application_thread) = action.process.application_thread.as_ref() {
                if let Err(message) = self
                    .application_threads
                    .set_process_state(application_thread, next.proc_state)
                {
                    lock_unpoisoned(&self.diagnostics).push(
                        OomAdjusterDiagnostic::SetProcessStateFailed {
                            pid: action.process.pid,
                            process_state: next.proc_state,
                            message,
                        },
                    );
                }
            }
        }

        let state = self.processes.shared_state();
        let mut global = state.lock();
        let _ = global
            .processes
            .update_process_state_if_current(&action.process, |state| {
                if state.set_proc_state != next.proc_state {
                    state.proc_state_changed = true;
                }
                state.set_adj = next.adj;
                state.set_proc_state = next.proc_state;
                state.set_capability = next.capability;
                state.set_bound_by_non_bg_restricted_app = next.bound_by_non_bg_restricted_app;
                if process_group_enqueued {
                    state.set_sched_group = next.scheduling_group;
                }
            });
        drop(global);
        if next.proc_state >= 0 && next.proc_state < PROCESS_STATE_NONEXISTENT {
            if let Some(profile) = self.processes.pss_profile_for_current(&action.process) {
                let sleeping = self.processes.cached_activity_task_internal()
                    .as_ref().map_or(false, |internal| internal.is_sleeping());
                profile.update_proc_state(next.proc_state, now, sleeping);
                // OomAdjuster.applyOomAdjLSP immediately calls setProcessTrackerStateLOSP
                // only for a targeted pass. In a full pass AppProfiler's later trim sweep owns
                // that decision; the modern-trim path intentionally clears the changed bit.
                if !doing_all && old.set_proc_state != next.proc_state {
                    if let Err(error) = self.app_profiler.process_stats_state(&profile,
                        next.proc_state) {
                        std::panic::panic_any(error);
                    }
                }
            }
        }
        Ok(())
    }

    fn publish_uid_states(&self) {
        let snapshots = {
            let state = self.processes.shared_state();
            let snapshots = state
                .lock()
                .processes
                .snapshots()
                .into_iter()
                .filter(|process| process.pid > 0 && process.attached)
                .collect::<Vec<_>>();
            snapshots
        };
        self.publish_uid_snapshot_states(snapshots);
    }

    fn publish_uid_snapshot_states(&self, snapshots: Vec<ProcessSnapshot>) {
        let mut aggregate: BTreeMap<i32, (i32, i32, i32)> = BTreeMap::new();
        for process in snapshots {
            let Ok(uid) = i32::try_from(process.key.uid) else {
                continue;
            };
            let state = process.process_state;
            let entry = aggregate.entry(uid).or_insert((
                PROCESS_STATE_NONEXISTENT,
                CACHED_APP_MAX_ADJ,
                PROCESS_CAPABILITY_NONE,
            ));
            entry.0 = entry.0.min(state.set_proc_state);
            entry.1 = entry.1.min(state.set_adj);
            entry.2 |= state.set_capability;
        }

        for (uid, (proc_state, min_adj, capability)) in &aggregate {
            let old = match self.uid_state.state(*uid) {
                Ok(old) => old,
                Err(error) => {
                    lock_unpoisoned(&self.diagnostics).push(
                        OomAdjusterDiagnostic::UidPublicationFailed {
                            uid: *uid,
                            message: error.to_string(),
                        },
                    );
                    continue;
                }
            };
            let Some(old) = old else {
                lock_unpoisoned(&self.diagnostics).push(
                    OomAdjusterDiagnostic::UidPublicationFailed {
                        uid: *uid,
                        message: format!("ProcessList has not created UidRecord for {uid}"),
                    },
                );
                continue;
            };
            let cached = *proc_state >= PROCESS_STATE_CACHED_ACTIVITY;
            let mut change = 0;
            if old.set_proc_state != *proc_state {
                change |= CHANGE_PROCSTATE;
            }
            if old.min_proc_adj != *min_adj {
                change |= CHANGE_PROCADJ;
            }
            if old.set_capability != *capability {
                change |= CHANGE_CAPABILITY;
            }
            let old_cached = old.set_proc_state >= PROCESS_STATE_CACHED_ACTIVITY;
            if old_cached != cached {
                change |= if cached { CHANGE_CACHED } else { CHANGE_UNCACHED };
            }
            let sequence = self.processes.next_process_state_sequence();
            let state = UidState {
                cur_proc_state: *proc_state,
                set_proc_state: *proc_state,
                min_proc_adj: *min_adj,
                cur_proc_state_seq: sequence,
                cur_capability: *capability,
                set_capability: *capability,
                ephemeral: old.ephemeral,
                idle: old.idle,
                set_idle: old.set_idle,
                cur_allowlisted: old.cur_allowlisted,
                set_allowlisted: old.cur_allowlisted,
            };
            if change != 0 {
                if let Err(error) = self.uid_state.publish(*uid, state, change) {
                    lock_unpoisoned(&self.diagnostics).push(
                        OomAdjusterDiagnostic::UidPublicationFailed {
                            uid: *uid,
                            message: error.to_string(),
                        },
                    );
                    continue;
                }
            }
        }
    }
}

fn finalize_process_states(
    processes: &[ProcessSnapshot],
    service_facts: &BTreeMap<ProcessKey, ServiceOomFacts>,
    computed: &mut BTreeMap<ProcessKey, ComputedProcessState>,
) {
    for process in processes {
        let Some(state) = computed.get_mut(&process.key) else {
            continue;
        };
        if service_facts
            .get(&process.key)
            .map(|facts| facts.treat_like_activity)
            .unwrap_or(false)
            && state.proc_state >= PROCESS_STATE_CACHED_EMPTY
        {
            state.proc_state = PROCESS_STATE_CACHED_ACTIVITY;
            state.adj_type = "cch-as-act";
        }
        state.capability |= default_capability(process, state.proc_state);
        if state.proc_state > PROCESS_STATE_BOUND_FOREGROUND_SERVICE {
            state.capability &= !PROCESS_CAPABILITY_BFSL;
        }
    }
}

fn propagate_content_providers(
    processes: &[ProcessSnapshot],
    provider_facts: &BTreeMap<ProcessKey, ContentProviderOomFacts>,
    computed: &mut BTreeMap<ProcessKey, ComputedProcessState>,
    now_uptime_millis: u64,
    retain_time_millis: i64,
) {
    let previous = computed.clone();
    for provider in processes {
        let Some(facts) = provider_facts.get(&provider.key) else {
            continue;
        };
        let Some(state) = computed.get_mut(&provider.key) else {
            continue;
        };
        for client in &facts.clients {
            if client.key == provider.key {
                continue;
            }
            let Some(client_state) = previous.get(&client.key) else {
                continue;
            };
            state.capability |= client_state.capability & PROCESS_CAPABILITY_BFSL;
            let mut client_proc_state = client_state.proc_state;
            if client_proc_state >= PROCESS_STATE_CACHED_ACTIVITY {
                client_proc_state = PROCESS_STATE_CACHED_EMPTY;
            }
            state.bound_by_non_bg_restricted_app |=
                client_state.bound_by_non_bg_restricted_app
                || client_proc_state <= PROCESS_STATE_BOUND_TOP
                || (client_proc_state == PROCESS_STATE_FOREGROUND_SERVICE
                    && !client.process_state.background_restricted);
            if state.adj > client_state.raw_adj {
                let adjustment = client_state.raw_adj.max(FOREGROUND_APP_ADJ);
                state.raw_adj = adjustment;
                state.adj = adjustment;
                state.cached &= client_state.cached;
                state.empty &= client_state.empty;
                state.adj_type = "provider";
            }
            if client_proc_state <= PROCESS_STATE_FOREGROUND_SERVICE {
                client_proc_state = if client_proc_state == PROCESS_STATE_TOP {
                    PROCESS_STATE_BOUND_TOP
                } else {
                    PROCESS_STATE_BOUND_FOREGROUND_SERVICE
                };
            }
            if state.proc_state > client_proc_state {
                state.proc_state = client_proc_state;
                state.adj_type = "provider";
            }
            if client_state.scheduling_group > state.scheduling_group {
                state.scheduling_group = SCHED_GROUP_DEFAULT;
            }
        }
        if facts.external_handles > 0 {
            if state.adj > FOREGROUND_APP_ADJ {
                state.raw_adj = FOREGROUND_APP_ADJ;
                state.adj = FOREGROUND_APP_ADJ;
                state.scheduling_group = SCHED_GROUP_DEFAULT;
                state.cached = false;
                state.empty = false;
                state.adj_type = "ext-provider";
            }
            if state.proc_state > PROCESS_STATE_IMPORTANT_FOREGROUND {
                state.proc_state = PROCESS_STATE_IMPORTANT_FOREGROUND;
                state.adj_type = "ext-provider";
            }
        }
        if facts.last_provider_time_uptime_millis > 0
            && (facts.last_provider_time_uptime_millis as i64)
                .wrapping_add(retain_time_millis) > now_uptime_millis as i64
        {
            if state.adj > PREVIOUS_APP_ADJ {
                state.raw_adj = PREVIOUS_APP_ADJ;
                state.adj = PREVIOUS_APP_ADJ;
                state.scheduling_group = SCHED_GROUP_BACKGROUND;
                state.cached = false;
                state.empty = false;
                state.adj_type = "recent-provider";
            }
            if state.proc_state > PROCESS_STATE_LAST_ACTIVITY {
                state.proc_state = PROCESS_STATE_LAST_ACTIVITY;
                state.adj_type = "recent-provider";
            }
        }
    }
}

fn assign_cached_adj_if_necessary(
    lru: &[ProcessSnapshot],
    service_facts: &BTreeMap<ProcessKey, ServiceOomFacts>,
    computed: &mut BTreeMap<ProcessKey, ComputedProcessState>,
    previous_counts: CachedAdjCounts,
    constants: &dyn OomAdjusterContentProviderPolicySource,
) {
    let cached_process_limit = constants.cur_max_cached_processes()
        .wrapping_sub(constants.cur_max_empty_processes());
    let mut num_empty = (lru.len() as i32)
        .wrapping_sub(previous_counts.non_cached as i32)
        .wrapping_sub(previous_counts.cached_hidden as i32);
    if num_empty > cached_process_limit { num_empty = cached_process_limit; }

    let cached_factor = previous_counts
        .cached_hidden
        .max(1)
        .saturating_add(CACHED_ADJ_NUM_SLOTS - 1)
        / CACHED_ADJ_NUM_SLOTS;
    let empty_factor = (num_empty.wrapping_add(CACHED_ADJ_NUM_SLOTS as i32 - 1)
        / CACHED_ADJ_NUM_SLOTS as i32).max(1) as usize;
    let cached_factor = cached_factor.max(1);
    let empty_factor = empty_factor.max(1);

    let mut cur_cached_adj = CACHED_APP_MIN_ADJ;
    let mut next_cached_adj = cur_cached_adj + CACHED_APP_IMPORTANCE_LEVELS * 2;
    let mut cur_cached_importance_adj = 0;
    let mut cur_empty_adj = CACHED_APP_MIN_ADJ + CACHED_APP_IMPORTANCE_LEVELS;
    let mut next_empty_adj = cur_empty_adj + CACHED_APP_IMPORTANCE_LEVELS * 2;
    let mut step_cached: isize = -1;
    let mut step_empty: isize = -1;
    let mut last_cached_group = 0;
    let mut last_cached_group_importance = 0;
    let mut last_cached_group_uid = 0;

    for process in lru.iter().rev() {
        if process.pid <= 0 || !process.attached || process.application_thread.is_none() {
            continue;
        }
        let Some(state) = computed.get_mut(&process.key) else {
            continue;
        };
        if state.adj < UNKNOWN_ADJ {
            continue;
        }
        match state.proc_state {
            PROCESS_STATE_CACHED_ACTIVITY
            | PROCESS_STATE_CACHED_ACTIVITY_CLIENT
            | PROCESS_STATE_CACHED_RECENT => {
                let mut in_group = false;
                if let Some(services) = service_facts.get(&process.key) {
                    if services.connection_group != 0 {
                        if last_cached_group_uid == process.key.uid
                            && last_cached_group == services.connection_group
                        {
                            if services.connection_importance > last_cached_group_importance {
                                last_cached_group_importance = services.connection_importance;
                                if cur_cached_adj < next_cached_adj
                                    && cur_cached_adj < CACHED_APP_MAX_ADJ
                                {
                                    cur_cached_importance_adj += 1;
                                }
                            }
                            in_group = true;
                        } else {
                            last_cached_group_uid = process.key.uid;
                            last_cached_group = services.connection_group;
                            last_cached_group_importance = services.connection_importance;
                        }
                    }
                }
                if !in_group && cur_cached_adj != next_cached_adj {
                    step_cached += 1;
                    cur_cached_importance_adj = 0;
                    if step_cached >= cached_factor as isize {
                        step_cached = 0;
                        cur_cached_adj = next_cached_adj;
                        next_cached_adj = (next_cached_adj + CACHED_APP_IMPORTANCE_LEVELS * 2)
                            .min(CACHED_APP_MAX_ADJ);
                    }
                }
                state.raw_adj = cur_cached_adj + cur_cached_importance_adj;
                state.adj = state.raw_adj;
            }
            _ => {
                if cur_empty_adj != next_empty_adj {
                    step_empty += 1;
                    if step_empty >= empty_factor as isize {
                        step_empty = 0;
                        cur_empty_adj = next_empty_adj;
                        next_empty_adj = (next_empty_adj + CACHED_APP_IMPORTANCE_LEVELS * 2)
                            .min(CACHED_APP_MAX_ADJ);
                    }
                }
                state.raw_adj = cur_empty_adj;
                state.adj = cur_empty_adj;
            }
        }
    }
}

fn apply_service_adj_modifiers(
    service_facts: &BTreeMap<ProcessKey, ServiceOomFacts>,
    computed: &mut BTreeMap<ProcessKey, ComputedProcessState>,
) {
    for (process, state) in computed {
        if !service_facts
            .get(process)
            .map(|facts| facts.has_above_client)
            .unwrap_or(false)
        {
            continue;
        }
        state.adj = if state.raw_adj < FOREGROUND_APP_ADJ {
            state.raw_adj
        } else if state.raw_adj < VISIBLE_APP_ADJ {
            VISIBLE_APP_ADJ
        } else if state.raw_adj < PERCEPTIBLE_APP_ADJ {
            PERCEPTIBLE_APP_ADJ
        } else if state.raw_adj < PERCEPTIBLE_LOW_APP_ADJ {
            PERCEPTIBLE_LOW_APP_ADJ
        } else if state.raw_adj < CACHED_APP_MIN_ADJ {
            CACHED_APP_MIN_ADJ
        } else if state.raw_adj < CACHED_APP_MAX_ADJ {
            state.raw_adj + 1
        } else {
            state.raw_adj
        };
    }
}

fn count_process_types(
    lru: &[ProcessSnapshot],
    computed: &BTreeMap<ProcessKey, ComputedProcessState>,
) -> CachedAdjCounts {
    let mut counts = CachedAdjCounts::default();
    for process in lru {
        if process.pid <= 0
            || !process.attached
            || process.pending_finish_attach
            || process.application_thread.is_none()
        {
            continue;
        }
        let Some(state) = computed.get(&process.key) else {
            continue;
        };
        match state.proc_state {
            PROCESS_STATE_CACHED_ACTIVITY | PROCESS_STATE_CACHED_ACTIVITY_CLIENT => {
                counts.cached_hidden += 1;
            }
            PROCESS_STATE_CACHED_EMPTY => {}
            _ => counts.non_cached += 1,
        }
    }
    counts
}

fn select_processes_to_trim(
    lru: &[ProcessSnapshot],
    process_records: &ProcessListState,
    service_facts: &BTreeMap<ProcessKey, ServiceOomFacts>,
    computed: &BTreeMap<ProcessKey, ComputedProcessState>,
    now_uptime_millis: u64,
    do_kill_excessive_processes: bool,
    constants: &dyn OomAdjusterContentProviderPolicySource,
) -> (BTreeMap<ProcessKey, String>, LowMemProcessCounts) {
    let empty_process_limit = if do_kill_excessive_processes {
        constants.cur_max_empty_processes()
    } else {
        i32::MAX
    };
    let cached_process_limit = if do_kill_excessive_processes {
        constants.cur_max_cached_processes().wrapping_sub(empty_process_limit)
    } else {
        i32::MAX
    };
    let old_time = now_uptime_millis.saturating_sub(DEFAULT_MAX_EMPTY_TIME_MILLIS);
    let mut last_cached_group = 0;
    let mut last_cached_group_uid = 0;
    let mut num_cached = 0usize;
    let mut num_cached_extra_group = 0usize;
    let mut num_empty = 0usize;
    let mut num_trimming = 0usize;
    let mut selected = BTreeMap::new();

    // updateAndTrimProcessLSP walks newest-to-oldest. Grouped cached processes after the first
    // member do not consume the configured cached-process limit.
    for process in lru.iter().rev() {
        if process.pid <= 0
            || !process.attached
            || process.pending_finish_attach
            || process.application_thread.is_none()
        {
            continue;
        }
        let Some(state) = computed.get(&process.key) else {
            continue;
        };
        let services = service_facts.get(&process.key);
        let mut reason = None;
        match state.proc_state {
            PROCESS_STATE_CACHED_ACTIVITY | PROCESS_STATE_CACHED_ACTIVITY_CLIENT => {
                num_cached = num_cached.saturating_add(1);
                let connection_group = services.map_or(0, |facts| facts.connection_group);
                if connection_group != 0 {
                    let package_uid = process_records
                        .package_uid(&process.key)
                        .unwrap_or(process.key.uid);
                    if last_cached_group_uid == package_uid && last_cached_group == connection_group
                    {
                        num_cached_extra_group = num_cached_extra_group.saturating_add(1);
                    } else {
                        last_cached_group_uid = package_uid;
                        last_cached_group = connection_group;
                    }
                } else {
                    last_cached_group_uid = 0;
                    last_cached_group = 0;
                }
                if (num_cached.saturating_sub(num_cached_extra_group) as i32)
                    > cached_process_limit {
                    reason = Some(format!("cached #{num_cached}: too many cached"));
                }
            }
            PROCESS_STATE_CACHED_EMPTY => {
                let last_activity = process_records
                    .last_activity_uptime_millis(&process.key)
                    .unwrap_or(now_uptime_millis);
                if (num_empty as i32) > constants.cur_trim_empty_processes()
                    && last_activity < old_time {
                    reason = Some(format!(
                        "empty for {}s: empty for too long",
                        now_uptime_millis.saturating_sub(last_activity) / 1_000
                    ));
                } else {
                    num_empty = num_empty.saturating_add(1);
                    if (num_empty as i32) > empty_process_limit {
                        reason = Some(format!("empty #{num_empty}: too many empty"));
                    }
                }
            }
            _ => {}
        }

        if reason.is_none() && services.map_or(0, |facts| facts.running_service_count) == 0 {
            if process.isolated {
                // ProcessStartSpec has no custom isolated entry point; such processes are owned by
                // their isolated ServiceRecord and become unreusable as soon as it is gone.
                reason = Some("isolated not needed".to_owned());
            } else if process.sdk_sandbox {
                // D03 has no Java Instrumentation runtime. A Native SDK sandbox without its owner
                // service is therefore the API-34 no-service/no-instrumentation case.
                reason = Some("sandbox not needed".to_owned());
            }
        }
        if reason.is_none() && state.proc_state >= PROCESS_STATE_HOME {
            num_trimming = num_trimming.saturating_add(1);
        }
        if let Some(reason) = reason {
            selected.insert(process.key.clone(), reason);
        }
    }
    (selected, LowMemProcessCounts {
        cached: num_cached, empty: num_empty, trimming: num_trimming,
    })
}

fn compute_base_process_state(
    process: &ProcessSnapshot,
    services: &ServiceOomFacts,
    receiving_broadcast: bool,
    broadcast_scheduling_group: i32,
    now_uptime_millis: u64,
) -> ComputedProcessState {
    if process.pid <= 0 || !process.attached || process.application_thread.is_none() {
        return ComputedProcessState::cached_empty();
    }
    if process.persistent {
        // `setSystemProcess` sets ProcessStateRecord.maxAdj to SYSTEM_ADJ while holding AMS's
        // process lock. Other persistent records retain the existing PERSISTENT_PROC_ADJ
        // fallback until their own AOSP construction path sets a tighter ceiling.
        let adj = if process.process_state.max_adj <= FOREGROUND_APP_ADJ {
            process.process_state.max_adj
        } else {
            PERSISTENT_PROC_ADJ
        };
        return ComputedProcessState {
            raw_adj: adj,
            adj,
            proc_state: PROCESS_STATE_PERSISTENT,
            capability: PROCESS_CAPABILITY_ALL,
            scheduling_group: SCHED_GROUP_DEFAULT,
            cached: false,
            empty: false,
            has_started_services: services.has_started_services,
            bound_by_non_bg_restricted_app: false,
            adj_type: "fixed",
        };
    }

    let mut state = if receiving_broadcast {
        ComputedProcessState {
            raw_adj: FOREGROUND_APP_ADJ,
            adj: FOREGROUND_APP_ADJ,
            proc_state: PROCESS_STATE_RECEIVER,
            capability: PROCESS_CAPABILITY_NONE,
            scheduling_group: broadcast_scheduling_group,
            cached: false,
            empty: false,
            has_started_services: services.has_started_services,
            bound_by_non_bg_restricted_app: false,
            adj_type: "broadcast",
        }
    } else if services.executing {
        ComputedProcessState {
            raw_adj: FOREGROUND_APP_ADJ,
            adj: FOREGROUND_APP_ADJ,
            proc_state: PROCESS_STATE_SERVICE,
            capability: PROCESS_CAPABILITY_NONE,
            scheduling_group: if services.execute_foreground {
                SCHED_GROUP_DEFAULT
            } else {
                SCHED_GROUP_BACKGROUND
            },
            cached: false,
            empty: false,
            has_started_services: services.has_started_services,
            bound_by_non_bg_restricted_app: false,
            adj_type: "exec-service",
        }
    } else {
        ComputedProcessState::cached_empty()
    };

    if state.adj > PERCEPTIBLE_APP_ADJ || state.proc_state > PROCESS_STATE_FOREGROUND_SERVICE {
        if services.has_foreground_services && services.has_non_short_foreground_services {
            state.raw_adj = PERCEPTIBLE_APP_ADJ;
            state.adj = PERCEPTIBLE_APP_ADJ;
            state.proc_state = PROCESS_STATE_FOREGROUND_SERVICE;
            state.scheduling_group = SCHED_GROUP_DEFAULT;
            state.cached = false;
            state.empty = false;
            state.adj_type = "fg-service";
            state.capability |= PROCESS_CAPABILITY_BFSL;
        } else if services.has_short_foreground_service_before_procstate_timeout {
            state.raw_adj = PERCEPTIBLE_MEDIUM_APP_ADJ + 1;
            state.adj = PERCEPTIBLE_MEDIUM_APP_ADJ + 1;
            state.proc_state = PROCESS_STATE_FOREGROUND_SERVICE;
            state.scheduling_group = SCHED_GROUP_DEFAULT;
            state.cached = false;
            state.empty = false;
            state.adj_type = "fg-service-short";
        } else if process.process_state.has_overlay_ui {
            state.raw_adj = PERCEPTIBLE_APP_ADJ;
            state.adj = PERCEPTIBLE_APP_ADJ;
            state.proc_state = PROCESS_STATE_IMPORTANT_FOREGROUND;
            state.scheduling_group = SCHED_GROUP_DEFAULT;
            state.cached = false;
            state.adj_type = "has-overlay-ui";
        }
    }

    state.has_started_services = services.has_started_services;
    if services.has_started_services {
        if state.proc_state > PROCESS_STATE_SERVICE {
            state.proc_state = PROCESS_STATE_SERVICE;
        }
        if state.adj > SERVICE_ADJ
            && now_uptime_millis
                < services
                    .most_recent_service_activity_uptime_millis
                    .saturating_add(DEFAULT_MAX_SERVICE_INACTIVITY_MILLIS)
        {
            state.raw_adj = SERVICE_ADJ;
            state.adj = SERVICE_ADJ;
            state.cached = false;
            state.empty = false;
            state.adj_type = "started-services";
        }
    }

    state.capability |= default_capability(process, state.proc_state);
    let while_in_use = services.while_in_use_foreground_service_types;
    if while_in_use & FOREGROUND_SERVICE_TYPE_LOCATION != 0 {
        state.capability |= PROCESS_CAPABILITY_FOREGROUND_LOCATION;
    }
    if process
        .disabled_compat_changes
        .as_ref()
        .map_or(false, |changes| changes.contains(&CAMERA_MICROPHONE_CAPABILITY_CHANGE_ID))
    {
        if services.has_while_in_use_foreground_service {
            state.capability |=
                PROCESS_CAPABILITY_FOREGROUND_CAMERA | PROCESS_CAPABILITY_FOREGROUND_MICROPHONE;
        }
    } else {
        if while_in_use & FOREGROUND_SERVICE_TYPE_CAMERA != 0 {
            state.capability |= PROCESS_CAPABILITY_FOREGROUND_CAMERA;
        }
        if while_in_use & FOREGROUND_SERVICE_TYPE_MICROPHONE != 0 {
            state.capability |= PROCESS_CAPABILITY_FOREGROUND_MICROPHONE;
        }
    }
    state
}

fn apply_backup_state(state: &mut ComputedProcessState) {
    if state.adj > BACKUP_APP_ADJ {
        state.adj = BACKUP_APP_ADJ;
        if state.proc_state > PROCESS_STATE_TRANSIENT_BACKGROUND {
            state.proc_state = PROCESS_STATE_TRANSIENT_BACKGROUND;
        }
        state.cached = false;
        state.adj_type = "backup";
    }
    if state.proc_state > super::process::PROCESS_STATE_BACKUP {
        state.proc_state = super::process::PROCESS_STATE_BACKUP;
        state.adj_type = "backup";
    }
}

#[cfg(target_os = "android")]
fn default_record_capability(process: &ProcessServiceReference, proc_state: i32) -> i32 {
    let network = native_framework::native_network_policy_manager::
        get_default_process_network_capabilities(proc_state);
    let base = match proc_state {
        PROCESS_STATE_PERSISTENT | PROCESS_STATE_PERSISTENT_UI | PROCESS_STATE_TOP => PROCESS_CAPABILITY_ALL,
        PROCESS_STATE_BOUND_TOP => PROCESS_CAPABILITY_BFSL,
        PROCESS_STATE_FOREGROUND_SERVICE if process.has_active_instrumentation_for_oom() =>
            PROCESS_CAPABILITY_FOREGROUND_CAMERA | PROCESS_CAPABILITY_FOREGROUND_MICROPHONE,
        _ => PROCESS_CAPABILITY_NONE,
    };
    network | base
}

#[cfg(target_os = "android")]
fn attached_dependency_can_improve(value: ProcessActivityOomAdjustment) -> bool {
    value.adj > FOREGROUND_APP_ADJ || value.scheduling_group == SCHED_GROUP_BACKGROUND
        || value.proc_state > PROCESS_STATE_TOP
}

#[cfg(target_os = "android")]
fn bfsl_record_capability(process: &ProcessServiceReference) -> i32 {
    if process.oom_state().cur_proc_state < PROCESS_STATE_FOREGROUND_SERVICE { PROCESS_CAPABILITY_BFSL }
    else { process.oom_state().cur_capability & PROCESS_CAPABILITY_BFSL }
}

fn default_capability(process: &ProcessSnapshot, proc_state: i32) -> i32 {
    let network = if proc_state <= PROCESS_STATE_BOUND_FOREGROUND_SERVICE {
        PROCESS_CAPABILITY_POWER_RESTRICTED_NETWORK | PROCESS_CAPABILITY_USER_RESTRICTED_NETWORK
    } else {
        PROCESS_CAPABILITY_NONE
    };
    let base = match proc_state {
        PROCESS_STATE_PERSISTENT | PROCESS_STATE_PERSISTENT_UI | PROCESS_STATE_TOP => {
            PROCESS_CAPABILITY_ALL
        }
        PROCESS_STATE_BOUND_TOP => PROCESS_CAPABILITY_BFSL,
        PROCESS_STATE_FOREGROUND_SERVICE => {
            if process.persistent {
                PROCESS_CAPABILITY_ALL
            } else {
                PROCESS_CAPABILITY_NONE
            }
        }
        _ => PROCESS_CAPABILITY_NONE,
    };
    base | network
}

fn propagate_bound_services(
    processes: &[ProcessSnapshot],
    service_facts: &BTreeMap<ProcessKey, ServiceOomFacts>,
    computed: &mut BTreeMap<ProcessKey, ComputedProcessState>,
    now_uptime_millis: u64,
    showing_ui: &mut BTreeSet<ProcessKey>,
) {
    // OomAdjuster retries cycles after a monotonic partial traversal. At most N passes are needed
    // for the D03 service graph because each pass can only improve adj/procstate/capability.
    let capability_change_enabled = processes
        .iter()
        .map(|process| {
            (
                process.key.clone(),
                !process
                    .disabled_compat_changes
                    .as_ref()
                    .map_or(false, |changes| changes.contains(&PROCESS_CAPABILITY_CHANGE_ID)),
            )
        })
        .collect::<BTreeMap<_, _>>();
    for _ in 0..processes.len().max(1) {
        let previous = computed.clone();
        let mut changed = false;
        for server in processes {
            let Some(facts) = service_facts.get(&server.key) else {
                continue;
            };
            let Some(state) = computed.get_mut(&server.key) else {
                continue;
            };
            let before = state.clone();
            for binding in &facts.bindings {
                let client_key = if server.sdk_sandbox {
                    binding
                        .attributed_client
                        .as_ref()
                        .unwrap_or(&binding.client)
                } else {
                    &binding.client
                };
                if client_key == &server.key {
                    continue;
                }
                let Some(client) = previous.get(client_key) else {
                    continue;
                };
                // API-34 propagates this before WAIVE_PRIORITY. SDK sandbox attribution
                // selects the same original client record for both the OOM edge and this flag.
                if let Some(client_record) = processes.iter().find(|p| &p.key == client_key) {
                    state.bound_by_non_bg_restricted_app |= client.bound_by_non_bg_restricted_app
                        || client.proc_state <= PROCESS_STATE_BOUND_TOP
                        || (client.proc_state == PROCESS_STATE_FOREGROUND_SERVICE
                            && !client_record.process_state.background_restricted);
                }
                // BFSL is always propagated per-process, including over WAIVE_PRIORITY; the final
                // procstate gate below strips it from states below BFGS.
                state.capability |= client.capability & PROCESS_CAPABILITY_BFSL;
                if binding.flags & BIND_WAIVE_PRIORITY != 0 {
                    continue;
                }

                if binding.flags & BIND_INCLUDE_CAPABILITIES != 0 {
                    state.capability |= client.capability;
                }
                if client.capability & PROCESS_CAPABILITY_POWER_RESTRICTED_NETWORK != 0
                    && (client.proc_state > PROCESS_STATE_BOUND_FOREGROUND_SERVICE
                        || binding.flags & BIND_BYPASS_POWER_NETWORK_RESTRICTIONS != 0)
                {
                    state.capability |= PROCESS_CAPABILITY_POWER_RESTRICTED_NETWORK;
                }
                if client.capability & PROCESS_CAPABILITY_USER_RESTRICTED_NETWORK != 0
                    && client.proc_state <= PROCESS_STATE_IMPORTANT_FOREGROUND
                    && binding.flags & BIND_BYPASS_USER_NETWORK_RESTRICTIONS != 0
                {
                    state.capability |= PROCESS_CAPABILITY_USER_RESTRICTED_NETWORK;
                }

                let client_is_system = client.proc_state < PROCESS_STATE_TOP;
                let mut client_proc_state = if client.proc_state >= PROCESS_STATE_CACHED_ACTIVITY {
                    PROCESS_STATE_CACHED_EMPTY
                } else {
                    client.proc_state
                };
                let stale_allow_oom = binding.flags & BIND_ALLOW_OOM_MANAGEMENT != 0
                    && now_uptime_millis
                        >= binding
                            .service_last_activity_uptime_millis
                            .saturating_add(DEFAULT_MAX_SERVICE_INACTIVITY_MILLIS);
                let client_adj = if stale_allow_oom {
                    state.adj
                } else {
                    client.adj
                };

                if state.adj > client_adj {
                    let new_adj = if binding.flags & (BIND_ABOVE_CLIENT | BIND_IMPORTANT) != 0 {
                        if client_adj >= PERSISTENT_SERVICE_ADJ {
                            client_adj
                        } else {
                            state.scheduling_group = SCHED_GROUP_DEFAULT;
                            state.proc_state = PROCESS_STATE_PERSISTENT;
                            PERSISTENT_SERVICE_ADJ
                        }
                    } else if binding.flags & BIND_NOT_PERCEPTIBLE != 0
                        && client_adj <= PERCEPTIBLE_APP_ADJ
                        && state.adj >= PERCEPTIBLE_LOW_APP_ADJ
                    {
                        PERCEPTIBLE_LOW_APP_ADJ
                    } else if binding.flags & BIND_ALMOST_PERCEPTIBLE != 0
                        && binding.flags & BIND_NOT_FOREGROUND == 0
                        && client_adj < PERCEPTIBLE_APP_ADJ
                        && state.adj >= PERCEPTIBLE_APP_ADJ
                    {
                        PERCEPTIBLE_APP_ADJ + 1
                    } else if binding.flags & BIND_ALMOST_PERCEPTIBLE != 0
                        && binding.flags & BIND_NOT_FOREGROUND != 0
                        && client_adj < PERCEPTIBLE_APP_ADJ
                        && state.adj >= PERCEPTIBLE_MEDIUM_APP_ADJ + 2
                    {
                        PERCEPTIBLE_MEDIUM_APP_ADJ + 2
                    } else if binding.flags & BIND_NOT_VISIBLE != 0
                        && client_adj < PERCEPTIBLE_APP_ADJ
                        && state.adj >= PERCEPTIBLE_APP_ADJ
                    {
                        PERCEPTIBLE_APP_ADJ
                    } else if client_adj >= PERCEPTIBLE_APP_ADJ {
                        client_adj
                    } else if binding.flags & BIND_TREAT_LIKE_VISIBLE_FOREGROUND_SERVICE != 0
                        && client_adj <= VISIBLE_APP_ADJ
                        && state.adj > VISIBLE_APP_ADJ
                    {
                        VISIBLE_APP_ADJ
                    } else {
                        client_adj.max(VISIBLE_APP_ADJ)
                    };
                    if new_adj < state.adj {
                        state.adj = new_adj;
                        state.raw_adj = new_adj;
                        if !client.cached {
                            state.cached = false;
                        }
                        state.adj_type = "service";
                    }
                }

                if binding.flags & (BIND_NOT_FOREGROUND | BIND_IMPORTANT_BACKGROUND) == 0 {
                    if client.scheduling_group > state.scheduling_group {
                        state.scheduling_group = if binding.flags & BIND_IMPORTANT != 0 {
                            client.scheduling_group
                        } else {
                            SCHED_GROUP_DEFAULT
                        };
                    }
                    match client_proc_state.cmp(&PROCESS_STATE_TOP) {
                        Comparison::Less => {
                            client_proc_state = if binding.flags
                                & BIND_TREAT_LIKE_VISIBLE_FOREGROUND_SERVICE
                                != 0
                            {
                                PROCESS_STATE_FOREGROUND_SERVICE
                            } else if binding.flags & BIND_FOREGROUND_SERVICE != 0 {
                                PROCESS_STATE_BOUND_FOREGROUND_SERVICE
                            } else {
                                PROCESS_STATE_IMPORTANT_FOREGROUND
                            };
                        }
                        Comparison::Equal => {
                            client_proc_state = PROCESS_STATE_BOUND_TOP;
                            let change_enabled = capability_change_enabled
                                .get(client_key)
                                .copied()
                                .unwrap_or(true);
                            if !change_enabled || binding.flags & BIND_INCLUDE_CAPABILITIES != 0 {
                                state.capability |= client.capability;
                            }
                        }
                        Comparison::Greater => {}
                    }
                } else if binding.flags & BIND_IMPORTANT_BACKGROUND == 0
                    && client_proc_state < PROCESS_STATE_TRANSIENT_BACKGROUND
                {
                    client_proc_state = PROCESS_STATE_TRANSIENT_BACKGROUND;
                } else if binding.flags & BIND_IMPORTANT_BACKGROUND != 0
                    && client_proc_state < super::process::PROCESS_STATE_IMPORTANT_BACKGROUND
                {
                    client_proc_state = super::process::PROCESS_STATE_IMPORTANT_BACKGROUND;
                }
                if client_proc_state < state.proc_state {
                    state.proc_state = client_proc_state;
                    state.adj_type = "service";
                }
                if state.proc_state < super::process::PROCESS_STATE_IMPORTANT_BACKGROUND
                    && binding.flags & BIND_SHOWING_UI != 0 {
                    showing_ui.insert(server.key.clone());
                }
                if binding.flags & BIND_SCHEDULE_LIKE_TOP_APP != 0
                    && client_is_system
                    && state.scheduling_group < SCHED_GROUP_TOP_APP
                {
                    state.scheduling_group = SCHED_GROUP_TOP_APP;
                }
            }
            if state.raw_adj != before.raw_adj
                || state.adj != before.adj
                || state.proc_state != before.proc_state
                || state.capability != before.capability
                || state.scheduling_group != before.scheduling_group
                || state.cached != before.cached
                || state.bound_by_non_bg_restricted_app != before.bound_by_non_bg_restricted_app
            {
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
}

fn set_current_state(state: &mut ProcessStateSnapshot, computed: &ComputedProcessState) {
    state.cur_raw_adj = computed.raw_adj;
    state.cur_adj = computed.adj;
    state.cur_raw_proc_state = computed.proc_state;
    state.cur_proc_state = computed.proc_state;
    state.cur_capability = computed.capability;
    state.current_scheduling_group = computed.scheduling_group;
    state.cached = computed.cached;
    state.empty = computed.empty;
    state.has_started_services = computed.has_started_services;
    state.cur_bound_by_non_bg_restricted_app = computed.bound_by_non_bg_restricted_app;
    state.adj_type = computed.adj_type.to_owned();
}

impl ProcessLifecycleHooks for OomAdjusterProcessLifecycleHooks {
    fn process_finished_attach(
        &self,
        _state: &SharedActivityManagerState,
        _process: &ProcessSnapshot,
        _record: &ProcessServiceReference,
    ) -> Result<bool, native_framework::native_handler_runtime::CallbackFailure> {
        Ok(false)
    }

    fn process_finished_attach_post(&self, did_something: bool) {
        // AMS.finishAttachApplicationInner only adjusts OOM when no Activity, Service or
        // Broadcast was attached. Running here also keeps it after those owner callbacks.
        if !did_something {
            if let Some(inner) = self.inner.upgrade() {
                OomAdjusterAuthority { inner }.update_all();
            }
        }
    }

    fn process_died_locked(
        &self,
        _state: &mut ActivityManagerState,
        death: &ProcessDeathResult,
        _allow_restart: bool,
        phase: ProcessDeathPhase,
    ) -> Option<ProcessLifecyclePostAction> {
        let inner = self.inner.upgrade()?;
        if matches!(phase, ProcessDeathPhase::All | ProcessDeathPhase::BeforeCleanup) {
            if let Some(allow) = death.allow_lower_mem_level_update {
                inner.app_profiler.set_allow_lower_mem_level_locked(allow);
            }
        }
        if phase == ProcessDeathPhase::Optimizer {
            let process = death.record.clone();
            return Some(Box::new(move || inner.cached_app_optimizer
                .on_cleanup_application_record(&process)));
        }
        if !matches!(phase, ProcessDeathPhase::All | ProcessDeathPhase::AfterCleanup) { return None; }
        // AMS.appDiedLocked performs this after handleAppDiedLocked, with
        // OOM_ADJ_REASON_PROCESS_END. Its real failure escapes the death callback
        // to BinderProxy.sendDeathNotice/JavaDeathRecipient's existing boundary.
        Some(Box::new(move || OomAdjusterAuthority { inner }.update_all_typed(12)))
    }

    fn process_start_timed_out_locked(
        &self,
        _state: &mut ActivityManagerState,
        target: super::process::ProcessStartTimeoutTarget<'_>,
    ) -> Option<ProcessLifecyclePostAction> {
        // Original isKillTimeout cleans provider/service/broadcast waiting only.
        if matches!(target, super::process::ProcessStartTimeoutTarget::PredecessorSuccessor(_, _)) {
            return None;
        }
        let inner = self.inner.upgrade()?;
        Some(Box::new(move || {
            OomAdjusterAuthority { inner }.update_all();
            Ok(())
        }))
    }
}

impl ServiceOomAdjusterSource for OomAdjusterAuthority {
    fn update_process(&self, process: ProcessKey) {
        OomAdjusterAuthority::update_process(self, &process);
    }

    fn update_service_process(&self, process: &ProcessServiceReference, reason: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        #[cfg(target_os = "android")]
        { self.update_target_typed(process, reason).map(|_| ()) }
        #[cfg(not(target_os = "android"))]
        { let _ = reason; OomAdjusterAuthority::update_process(self, process.key()); Ok(()) }
    }

    fn enqueue_service_process(&self, process: &ProcessServiceReference) {
        let mut updates = lock_unpoisoned(&self.inner.updates);
        if !updates.pending_processes.iter().any(|entry| entry.same_record(process)) {
            updates.pending_processes.push(process.clone());
        }
    }

    fn update_pending_service_targets(&self, reason: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        #[cfg(target_os = "android")]
        { self.update_pending_targets_typed(reason) }
        #[cfg(not(target_os = "android"))]
        { let _ = reason; Ok(()) }
    }

    fn demote_short_foreground_service(&self, process: ProcessSnapshot) {
        self.update_process(&process.key);
    }
}

#[cfg(target_os = "android")]
fn unfreeze_reason(oom_reason: i32) -> i32 {
    match oom_reason {
        1..=12 => oom_reason,
        13..=22 => oom_reason + 7,
        _ => 0,
    }
}

impl BroadcastOomAdjusterSource for OomAdjusterAuthority {
    fn enqueue_process(&self, process: &super::process::ProcessRecordReportReference)
        -> Result<(), CallbackFailure> {
        // Original enqueueOomAdjTargetLocked: retain the selected queue.app, never
        // reselect a replacement ProcessRecord by its UID/name/PID.
        if process.max_adj_for_oom() <= FOREGROUND_APP_ADJ { return Ok(()); }
        #[cfg(target_os = "android")]
        self.inner.add_pending_record(process.retained_service_reference()?);
        #[cfg(not(target_os = "android"))]
        { let _ = process; lock_unpoisoned(&self.inner.updates).pending = true; }
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn unfreeze_temporarily(&self, process: &super::process::ProcessRecordReportReference,
        reason: i32) -> Result<(), CallbackFailure> {
        let process = process.retained_service_reference()?;
        let shared = self.inner.processes.shared_state();
        let _owner = shared.lock_owner();
        let _process = self.inner.processes.process_monitor().lock();
        self.inner.cached_app_optimizer.unfreeze_temporarily(&process, reason)
    }

    fn update_pending_targets(&self, reason: i32) -> Result<(), CallbackFailure> {
        let state = self.inner.processes.shared_state();
        let _owner = state.lock_owner();
        let _process = self.inner.processes.process_monitor().lock();
        #[cfg(target_os = "android")]
        { self.update_pending_targets_typed(reason) }
        #[cfg(not(target_os = "android"))]
        {
            let pending = std::mem::take(&mut lock_unpoisoned(&self.inner.updates).pending);
            if pending { self.update_all_typed(reason)?; }
            Ok(())
        }
    }
}
